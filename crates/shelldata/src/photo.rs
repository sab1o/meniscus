//! The small picture of a photo, read small: a JPEG is stored so that an eighth, a quarter or a half of its size
//! comes out of it without the rest being worked out. A PNG is read whole, but a few rows at a time.

use crate::Image;
use windows::Win32::Foundation::GENERIC_READ;
use windows::Win32::Graphics::Imaging::*;
use windows::Win32::Storage::FileSystem::{FILE_ATTRIBUTE_OFFLINE, FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS, FILE_ATTRIBUTE_RECALL_ON_OPEN, GetFileAttributesW, INVALID_FILE_ATTRIBUTES};
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
use windows_core::{HSTRING, Interface, w};

/// Whether a look at the file would have to fetch it first: of those the cloud keeps, Windows has pictures already.
fn away(path: &str) -> bool {
    // SAFETY: the name outlives the call.
    let is = unsafe { GetFileAttributesW(&HSTRING::from(path)) };
    is == INVALID_FILE_ATTRIBUTES || is & (FILE_ATTRIBUTE_OFFLINE.0 | FILE_ATTRIBUTE_RECALL_ON_OPEN.0 | FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS.0) != 0
}

/// With no side longer than `longest`, and upright. None where the file is neither a JPEG nor a PNG, or
/// cannot be read so.
pub fn small(path: &str, longest: u32) -> Option<Image> {
    if away(path) {
        return None;
    }
    // SAFETY: objects of our own; Windows is told how much room there is.
    unsafe {
        let kit: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).ok()?;
        let file = kit.CreateDecoderFromFilename(&HSTRING::from(path), None, GENERIC_READ, WICDecodeMetadataCacheOnDemand).ok()?;
        let kind = file.GetContainerFormat().ok()?;
        let frame = file.GetFrame(0).ok()?;
        if kind == GUID_ContainerFormatPng {
            return in_our_colours(&kit, &frame, shrunk_as_it_comes(&kit, &frame, longest)?);
        } else if kind != GUID_ContainerFormatJpeg {
            return None;
        }
        let (mut w, mut h) = (0, 0);
        frame.GetSize(&mut w, &mut h).ok()?;
        let long = w.max(h);
        // The smallest that is still as large as asked for.
        let part = [8, 4, 2].into_iter().find(|p| long.div_ceil(*p) >= longest.max(1)).unwrap_or(1);
        let read: IWICBitmapSourceTransform = frame.cast().ok()?;
        let (mut w, mut h) = (w.div_ceil(part), h.div_ceil(part));
        read.GetClosestSize(&mut w, &mut h).ok()?;
        let mut format = GUID_WICPixelFormat24bppBGR;
        read.GetClosestPixelFormat(&mut format).ok()?;
        if format != GUID_WICPixelFormat24bppBGR || w == 0 || h == 0 || w.checked_mul(h)? > 1 << 26 {
            return None;
        }
        let row = (w * 3).next_multiple_of(4);
        let mut bgr = vec![0; (row * h) as usize];
        read.CopyPixels(std::ptr::null(), w, h, &format, WICBitmapTransformRotate0, row, &mut bgr).ok()?;
        let mut bgra = Vec::with_capacity((w * h * 4) as usize);
        for line in bgr.chunks_exact(row as usize) {
            bgra.extend(line.as_chunks::<3>().0[..w as usize].iter().flat_map(|&[b, g, r]| [b, g, r, 255]));
        }
        let image = in_our_colours(&kit, &frame, crate::icons::shrunk(Image { width: w, height: h, bgra }, longest))?;
        Some(upright(image, turn_of(&frame)))
    }
}

/// Made smaller while it is read: at no time is all of the picture held.
fn shrunk_as_it_comes(kit: &IWICImagingFactory, frame: &IWICBitmapFrameDecode, longest: u32) -> Option<Image> {
    // SAFETY: objects of our own; Windows is told how much room there is.
    unsafe {
        let mut from = WICConvertBitmapSource(&GUID_WICPixelFormat32bppPBGRA, frame).ok()?;
        let (mut w, mut h) = (0, 0);
        from.GetSize(&mut w, &mut h).ok()?;
        let (long, most) = (w.max(h), longest.max(1));
        if long > most {
            let less = |n: u32| ((u64::from(n) * u64::from(most) + u64::from(long) / 2) / u64::from(long)).max(1) as u32;
            (w, h) = (less(w), less(h));
            let scaler = kit.CreateBitmapScaler().ok()?;
            scaler.Initialize(&from, w, h, WICBitmapInterpolationModeFant).ok()?;
            from = scaler.into();
        }
        let mut bgra = vec![0; (w.checked_mul(4)?.checked_mul(h)?) as usize];
        from.CopyPixels(std::ptr::null(), w * 4, &mut bgra).ok()?;
        crate::icons::straighten(&mut bgra);
        Some(Image { width: w, height: h, bgra })
    }
}

/// As the screen shows them, where the photo says that its colours are others.
fn in_our_colours(kit: &IWICImagingFactory, frame: &IWICBitmapFrameDecode, mut image: Image) -> Option<Image> {
    const SRGB: u32 = 1;
    // SAFETY: objects of our own; the pixels fill the picture they are told to be.
    unsafe {
        let mut n = 0;
        if frame.GetColorContexts(&mut [], &mut n).is_err() || n == 0 {
            return Some(image);
        }
        let mut all = (0..n).map(|_| kit.CreateColorContext().ok()).collect::<Vec<_>>();
        frame.GetColorContexts(&mut all, &mut n).ok()?;
        let all: Vec<_> = all.into_iter().flatten().collect();
        // A profile says more than a tag.
        let from = all.iter().find(|c| c.GetType().is_ok_and(|t| t == WICColorContextProfile));
        let Some(from) = from.or_else(|| all.iter().find(|c| c.GetExifColorSpace().is_ok_and(|s| s == 2))) else { return Some(image) };
        let to = kit.CreateColorContext().ok()?;
        to.InitializeFromExifColorSpace(SRGB).ok()?;
        let (row, whole) = (image.width * 4, Image { width: image.width, height: image.height, bgra: Vec::new() });
        let is = kit.CreateBitmapFromMemory(whole.width, whole.height, &GUID_WICPixelFormat32bppBGRA, row, &image.bgra).ok()?;
        let turned = kit.CreateColorTransformer().ok()?;
        turned.Initialize(&is, from, &to, &GUID_WICPixelFormat32bppBGRA).ok()?;
        turned.CopyPixels(std::ptr::null(), row, &mut image.bgra).ok()?;
        Some(image)
    }
}

/// How a camera was held, 1 to 8 as cameras write it.
fn turn_of(frame: &IWICBitmapFrameDecode) -> u16 {
    // SAFETY: a value of our own, which holds nothing to be freed.
    unsafe {
        let mut value = Default::default();
        let asked = frame.GetMetadataQueryReader().and_then(|m| m.GetMetadataByName(w!("/app1/ifd/{ushort=274}"), &mut value));
        asked.ok().and_then(|()| u16::try_from(&value).ok()).unwrap_or(1)
    }
}

fn upright(image: Image, turn: u16) -> Image {
    if !(2..=8).contains(&turn) {
        return image;
    }
    let (w, h) = (image.width as usize, image.height as usize);
    let from = image.bgra.as_chunks::<4>().0;
    let (wide, high) = if turn >= 5 { (h, w) } else { (w, h) };
    let mut bgra = Vec::with_capacity(image.bgra.len());
    for y in 0..high {
        for x in 0..wide {
            let (sx, sy) = match turn {
                2 => (w - 1 - x, y),
                3 => (w - 1 - x, h - 1 - y),
                4 => (x, h - 1 - y),
                5 => (y, x),
                6 => (y, h - 1 - x),
                7 => (w - 1 - y, h - 1 - x),
                _ => (w - 1 - y, x),
            };
            bgra.extend(from[sy * w + sx]);
        }
    }
    Image { width: wide as u32, height: high as u32, bgra }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
    use std::time::Instant;
    use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx};

    fn com() {
        // SAFETY: COM for the thread of this test, which ends with it.
        let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
    }

    #[test]
    fn a_photo_is_small_and_upright() {
        com();
        let p = std::env::temp_dir().join(format!("meniscus-photo-{}.jpg", std::process::id()));
        for (turn, size) in [(1, (100, 75)), (6, (75, 100))] {
            write(&p, 800, 600, 3, None, turn);
            let i = small(&p.to_string_lossy(), 100).unwrap();
            assert_eq!(((i.width, i.height), i.bgra.len()), (size, 100 * 75 * 4));
            assert!(i.bgra.iter().skip(3).step_by(4).all(|a| *a == 255));
            // No larger than it is.
            assert_eq!(small(&p.to_string_lossy(), 5000).unwrap().width.max(small(&p.to_string_lossy(), 5000).unwrap().height), 800);
        }
        std::fs::write(&p, b"no photo").unwrap();
        assert!(small(&p.to_string_lossy(), 100).is_none());
        std::fs::remove_file(&p).unwrap();
        assert!(small(&p.to_string_lossy(), 100).is_none());
    }

    /// A red pixel and a green one that is half clear.
    #[test]
    fn what_is_half_clear_keeps_its_colour() {
        const PNG: [u8; 72] = [
            137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13, 73, 72, 68, 82, 0, 0, 0, 2, 0, 0, 0, 1, 8, 6, 0, 0, 0, 244, 34, 127, 138, 0, 0, 0, 15, 73, 68, 65, 84, 120, 156, 99, 248, 207, 192, 240, 31, 8,
            27, 0, 16, 121, 3, 126, 125, 99, 206, 215, 0, 0, 0, 0, 73, 69, 78, 68, 174, 66, 96, 130,
        ];
        com();
        let p = std::env::temp_dir().join(format!("meniscus-clear-{}.png", std::process::id()));
        std::fs::write(&p, PNG).unwrap();
        let ours = small(&p.to_string_lossy(), 64).unwrap();
        println!("Windows: {:?}", crate::icons::thumb_for_path(&p.to_string_lossy(), 64).map(|i| i.bgra));
        std::fs::remove_file(&p).unwrap();
        println!("ours {:?}", ours.bgra);
        assert_eq!((ours.width, ours.height, &ours.bgra[..4], ours.bgra[5]), (2, 1, &[0, 0, 255, 255][..], 255));
        assert!(ours.bgra[7].abs_diff(128) < 2);
    }

    #[test]
    fn it_is_turned_as_the_camera_was() {
        let i = || Image { width: 2, height: 1, bgra: vec![1, 1, 1, 1, 2, 2, 2, 2] };
        let of = |turn| { let r = upright(i(), turn); (r.width, r.height, r.bgra[0]) };
        assert_eq!([1, 2, 3, 4, 5, 6, 7, 8, 9].map(of), [(2, 1, 1), (2, 1, 2), (2, 1, 2), (2, 1, 1), (1, 2, 1), (1, 2, 1), (1, 2, 2), (1, 2, 2), (2, 1, 1)]);
    }

    #[test]
    #[ignore = "a measurement"]
    fn like_windows() {
        com();
        let top = std::env::temp_dir().join(format!("meniscus-like-{}", std::process::id()));
        std::fs::create_dir_all(&top).unwrap();
        for (what, space, turn) in [("plain", None, 1), ("srgb tag", Some(1), 1), ("adobe tag", Some(2), 1), ("turned 6", None, 6), ("turned 3", None, 3), ("turned 8", None, 8), ("mirrored 5", None, 5)] {
            let p = top.join(format!("{what}.jpg"));
            write(&p, 1600, 1200, 3, space, turn);
            let p = p.to_string_lossy();
            for size in [32, 128, 256] {
                let (a, b) = (small(&p, size).unwrap(), crate::icons::thumb_for_path(&p, size as i32).unwrap());
                let (mut sum, mut most) = (0u64, 0);
                for (x, y) in a.bgra.iter().zip(&b.bgra) {
                    sum += u64::from(x.abs_diff(*y));
                    most = most.max(x.abs_diff(*y));
                }
                println!("{what} {size}: {}x{} and {}x{}, off by {:.2} on average, {most} at most", a.width, a.height, b.width, b.height, sum as f64 / a.bgra.len() as f64);
            }
        }
        std::fs::remove_dir_all(&top).unwrap();
    }

    /// A picture with large shapes and fine grain, as a photo has them.
    pub fn write(path: &std::path::Path, w: u32, h: u32, seed: u32, space: Option<u32>, turn: u16) {
        let mut s = seed.wrapping_mul(2_654_435_761) | 1;
        let mut bgr = Vec::with_capacity((w * h * 3) as usize);
        for y in 0..h {
            for x in 0..w {
                s ^= s << 13;
                s ^= s >> 17;
                s ^= s << 5;
                let grain = (s % 24) as i32 - 12;
                let round = ((x as f32 / 170.0 + seed as f32).sin() * (y as f32 / 130.0).cos() * 70.0) as i32;
                let c = |v: i32| (v + round + grain).clamp(0, 255) as u8;
                bgr.extend([c((x * 200 / w) as i32), c(110), c((y * 200 / h) as i32)]);
            }
        }
        // SAFETY: objects of our own; the pixels fill the picture.
        unsafe {
            let kit: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).unwrap();
            let to = kit.CreateStream().unwrap();
            to.InitializeFromFilename(&HSTRING::from(path), windows::Win32::Foundation::GENERIC_WRITE.0).unwrap();
            let file = kit.CreateEncoder(&GUID_ContainerFormatJpeg, std::ptr::null()).unwrap();
            file.Initialize(&to, WICBitmapEncoderNoCache).unwrap();
            let mut frame = None;
            file.CreateNewFrame(&mut frame, std::ptr::null_mut()).unwrap();
            let frame = frame.unwrap();
            frame.Initialize(None).unwrap();
            frame.SetSize(w, h).unwrap();
            let mut format = GUID_WICPixelFormat24bppBGR;
            frame.SetPixelFormat(&mut format).unwrap();
            if let Some(space) = space {
                let is = kit.CreateColorContext().unwrap();
                is.InitializeFromExifColorSpace(space).unwrap();
                println!("tagged {:?}", frame.SetColorContexts(&[Some(is)]));
            }
            if turn > 1 {
                frame.GetMetadataQueryWriter().unwrap().SetMetadataByName(w!("/app1/ifd/{ushort=274}"), &windows::Win32::System::Com::StructuredStorage::PROPVARIANT::from(turn)).unwrap();
            }
            frame.WritePixels(h, w * 3, &bgr).unwrap();
            frame.Commit().unwrap();
            file.Commit().unwrap();
        }
    }

    /// MENISCUS_PICTURES: a folder of pictures Windows has not seen. HANDS: threads. BY: ours or Windows.
    #[test]
    #[ignore = "a measurement"]
    fn pictures_of_a_folder() {
        let all: Vec<_> = std::fs::read_dir(std::env::var("MENISCUS_PICTURES").unwrap()).unwrap().flatten().map(|f| f.path().to_string_lossy().into_owned()).collect();
        let (hands, ours) = (std::env::var("HANDS").unwrap().parse().unwrap(), std::env::var("BY").unwrap() == "ours");
        let (next, t, slowest) = (AtomicUsize::new(0), Instant::now(), std::sync::atomic::AtomicU64::new(0));
        std::thread::scope(|s| {
            for _ in 0..hands {
                s.spawn(|| {
                    com();
                    while let Some(p) = all.get(next.fetch_add(1, Relaxed)) {
                        let t = Instant::now();
                        let i = if ours { small(p, 64) } else { crate::icons::thumb_for_path(p, 64) }.unwrap();
                        slowest.fetch_max(t.elapsed().as_millis() as u64, Relaxed);
                        if std::env::var_os("SAME").is_some() {
                            let b = crate::icons::thumb_for_path(p, 64).unwrap();
                            assert_eq!((i.width, i.height), (b.width, b.height));
                            // As they are drawn: the colour of a clear point does not count.
                            let off = i.to_premultiplied_bgra().iter().zip(&b.to_premultiplied_bgra()).map(|(a, b)| a.abs_diff(*b)).max().unwrap();
                            println!("{} by {}: off by {off} at most", i.width, i.height);
                        }
                    }
                });
            }
        });
        let mut m = windows::Win32::System::ProcessStatus::PROCESS_MEMORY_COUNTERS { cb: 72, ..Default::default() };
        // SAFETY: a query into a local of the size told.
        let _ = unsafe { windows::Win32::System::ProcessStatus::GetProcessMemoryInfo(windows::Win32::System::Threading::GetCurrentProcess(), &mut m, m.cb) };
        println!("at most {} MB committed", m.PeakPagefileUsage >> 20);
        println!("{} pictures, {hands} threads: {} ms, one at most {}", all.len(), t.elapsed().as_millis(), slowest.load(Relaxed));
    }

    #[test]
    #[ignore = "a measurement"]
    fn photos_of_a_folder() {
        com();
        let top = std::env::temp_dir().join(format!("meniscus-photos-{}", std::process::id()));
        std::fs::create_dir_all(&top).unwrap();
        let all: Vec<_> = (0..120).map(|i| top.join(format!("{i}.jpg"))).collect();
        // Eight made, the others are copies: each is a file Windows has not seen.
        std::thread::scope(|s| {
            for (i, p) in all[..8].iter().enumerate() {
                s.spawn(move || {
                    com();
                    write(p, 4000, 3000, i as u32 + 1, None, 1);
                });
            }
        });
        for (i, p) in all.iter().enumerate().skip(8) {
            std::fs::copy(&all[i % 8], p).unwrap();
        }
        println!("each {:.1} MB", std::fs::metadata(&all[0]).unwrap().len() as f64 / 1048576.0);
        let round = |hands: usize, what: &str, part: &[std::path::PathBuf], read: &(dyn Fn(&str) -> Option<Image> + Sync)| {
            let (next, t) = (AtomicUsize::new(0), Instant::now());
            std::thread::scope(|s| {
                for _ in 0..hands {
                    s.spawn(|| {
                        com();
                        while let Some(p) = part.get(next.fetch_add(1, Relaxed)) {
                            let i = read(&p.to_string_lossy()).unwrap();
                            assert_eq!(i.width.max(i.height), SIZE as u32);
                        }
                    });
                }
            });
            println!("{what}: {:.1} ms a photo with {hands} threads", t.elapsed().as_secs_f64() * 1000.0 / part.len() as f64);
        };
        const SIZE: i32 = 128;
        for n in 0..3 {
            let part = &all[n * 40..][..40];
            round(3, "ours", part, &|p| small(p, SIZE as u32));
            round(3, "not known, asked", part, &|p| { assert!(crate::icons::known_thumb(p, SIZE).is_none()); Some(Image { width: SIZE as u32, height: 1, bgra: Vec::new() }) });
            round([3, 6, 6][n], "Windows, new to it", part, &|p| crate::icons::thumb_for_path(p, SIZE));
            round(6, "ours", part, &|p| small(p, SIZE as u32));
            round(3, "Windows, known", part, &|p| crate::icons::known_thumb(p, SIZE));
        }
        std::fs::remove_dir_all(&top).unwrap();
    }
}

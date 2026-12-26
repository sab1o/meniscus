//! Reads pictures: upright, no larger than they are needed, and those that move one frame at a time.

use shelldata::Image;
use std::time::{Duration, Instant};
use windows::Win32::Foundation::GENERIC_READ;
use windows::Win32::Graphics::Imaging::*;
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
use windows_core::{HSTRING, Interface, Result, w};

/// The kinds Windows can read, by itself or with one of its free extensions.
pub const KINDS: [&str; 18] = ["png", "jpg", "jpeg", "jfif", "jpe", "gif", "bmp", "dib", "webp", "tif", "tiff", "ico", "heic", "heif", "avif", "jxr", "wdp", "dds"];

pub fn known(ending: &str) -> bool {
    KINDS.contains(&ending)
}

/// The largest picture the graphics card takes.
pub const MOST: u32 = 16384;

pub struct Photo {
    pub image: Image,
    /// How large it is on the disk, upright.
    pub whole: (u32, u32),
    /// Something behind it shows through.
    pub clear: bool,
}

fn factory() -> Result<IWICImagingFactory> {
    // SAFETY: COM of this thread.
    unsafe { CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER) }
}

/// The largest picture in the file, and how it has to be turned (as EXIF counts it).
fn open(wic: &IWICImagingFactory, path: &str) -> Result<(IWICBitmapDecoder, IWICBitmapFrameDecode, u16)> {
    // SAFETY: calls on objects of this thread.
    unsafe {
        let all = wic.CreateDecoderFromFilename(&HSTRING::from(path), None, GENERIC_READ, WICDecodeMetadataCacheOnDemand)?;
        let mut best = all.GetFrame(0)?;
        // An icon holds itself in many sizes.
        if all.GetContainerFormat()? == GUID_ContainerFormatIco {
            let area = |f: &IWICBitmapFrameDecode| {
                let (mut w, mut h) = (0, 0);
                let _ = f.GetSize(&mut w, &mut h);
                w * h
            };
            for i in 1..all.GetFrameCount()? {
                if let Ok(f) = all.GetFrame(i) && area(&f) > area(&best) {
                    best = f;
                }
            }
        }
        let turn = best.GetMetadataQueryReader().and_then(|m| {
            let mut v = Default::default();
            m.GetMetadataByName(w!("System.Photo.Orientation"), &mut v)?;
            u16::try_from(&v)
        });
        Ok((all, best, turn.unwrap_or(1)))
    }
}

fn upright((w, h): (u32, u32), turn: u16) -> (u32, u32) {
    if (5..=8).contains(&turn) { (h, w) } else { (w, h) }
}

/// Its size, without reading the picture itself.
pub fn size(path: &str) -> Option<(u32, u32)> {
    let (_, frame, turn) = open(&factory().ok()?, path).ok()?;
    let (mut w, mut h) = (0, 0);
    // SAFETY: as above.
    unsafe { frame.GetSize(&mut w, &mut h).ok()? };
    (w > 0 && h > 0).then(|| upright((w, h), turn))
}

/// The picture with no side longer than `most`.
pub fn read(path: &str, most: u32) -> Option<Photo> {
    decoded(path, most.min(MOST)).ok().or_else(|| {
        // What only an extension of the Explorer knows: as large as that makes it.
        let image = shelldata::icons::thumb_for_path(path, most.min(2560) as i32)?;
        Some(Photo { whole: (image.width, image.height), clear: false, image })
    })
}

fn decoded(path: &str, most: u32) -> Result<Photo> {
    let wic = factory()?;
    let (_all, frame, turn) = open(&wic, path)?;
    // SAFETY: as above; the pixels go to a buffer of their size.
    unsafe {
        let (mut w, mut h) = (0, 0);
        frame.GetSize(&mut w, &mut h)?;
        let whole = upright((w, h), turn);
        let long = w.max(h).max(1);
        let mut from: IWICBitmapSource = frame.cast()?;
        if long > most {
            let of = |v: u32| ((u64::from(v) * u64::from(most) / u64::from(long)) as u32).max(1);
            (w, h) = (of(w), of(h));
            let small = wic.CreateBitmapScaler()?;
            small.Initialize(&from, w, h, WICBitmapInterpolationModeFant)?;
            from = small.cast()?;
        }
        let pixels = wic.CreateFormatConverter()?;
        pixels.Initialize(&from, &GUID_WICPixelFormat32bppPBGRA, WICBitmapDitherTypeNone, None, 0.0, WICBitmapPaletteTypeCustom)?;
        let mut bgra = vec![0u8; w as usize * h as usize * 4];
        pixels.CopyPixels(std::ptr::null(), w * 4, &mut bgra)?;
        let clear = bgra.chunks_exact(4).any(|p| p[3] < 250);
        Ok(Photo { image: turned(Image { width: w, height: h, bgra }, turn), whole, clear })
    }
}

/// Upright, whichever way the camera was held.
fn turned(i: Image, turn: u16) -> Image {
    let (w, h) = (i.width as usize, i.height as usize);
    if !(2..=8).contains(&turn) {
        return i;
    }
    let (nw, nh) = if turn >= 5 { (h, w) } else { (w, h) };
    let mut out = vec![0u8; i.bgra.len()];
    for y in 0..nh {
        for x in 0..nw {
            let (sx, sy) = match turn {
                2 => (w - 1 - x, y),
                3 => (w - 1 - x, h - 1 - y),
                4 => (x, h - 1 - y),
                5 => (y, x),
                6 => (y, h - 1 - x),
                7 => (w - 1 - y, h - 1 - x),
                _ => (w - 1 - y, x),
            };
            let (to, from) = ((y * nw + x) * 4, (sy * w + sx) * 4);
            out[to..to + 4].copy_from_slice(&i.bgra[from..from + 4]);
        }
    }
    Image { width: nw as u32, height: nh as u32, bgra: out }
}

/// Plays a GIF for as long as `still` says so: gives one whole picture after the other. Nothing is
/// kept, so a long one takes no more memory than a short one. False when it does not move at all.
pub fn play(path: &str, still: &dyn Fn() -> bool, rests: &dyn Fn() -> bool, give: &dyn Fn(Image)) -> bool {
    moving(path, still, rests, give).unwrap_or(false)
}

fn moving(path: &str, still: &dyn Fn() -> bool, rests: &dyn Fn() -> bool, give: &dyn Fn(Image)) -> Result<bool> {
    let wic = factory()?;
    // SAFETY: calls on objects of this thread, pixels into buffers of their size.
    unsafe {
        let all = wic.CreateDecoderFromFilename(&HSTRING::from(path), None, GENERIC_READ, WICDecodeMetadataCacheOnDemand)?;
        let count = all.GetFrameCount()?;
        if count < 2 || all.GetContainerFormat()? != GUID_ContainerFormatGif {
            return Ok(false);
        }
        let number = |m: &IWICMetadataQueryReader, name: windows_core::PCWSTR| {
            let mut v = Default::default();
            m.GetMetadataByName(name, &mut v).and_then(|()| u16::try_from(&v)).map_or(0, usize::from)
        };
        let about = all.GetMetadataQueryReader()?;
        let (w, h) = (number(&about, w!("/logscrdesc/Width")), number(&about, w!("/logscrdesc/Height")));
        if w == 0 || h == 0 || w * h > 64 << 20 {
            return Ok(false);
        }
        let mut page = vec![0u8; w * h * 4];
        loop {
            page.fill(0);
            for n in 0..count {
                let since = Instant::now();
                while rests() && still() {
                    std::thread::sleep(Duration::from_millis(200));
                }
                if !still() {
                    return Ok(true);
                }
                let frame = all.GetFrame(n)?;
                let m = frame.GetMetadataQueryReader()?;
                let (x, y) = (number(&m, w!("/imgdesc/Left")), number(&m, w!("/imgdesc/Top")));
                // A byte in the file, and here a number of another kind.
                let after = {
                    let mut v = Default::default();
                    m.GetMetadataByName(w!("/grctlext/Disposal"), &mut v).and_then(|()| u32::try_from(&v)).unwrap_or(0)
                };
                let (mut fw, mut fh) = (0, 0);
                frame.GetSize(&mut fw, &mut fh)?;
                let pixels = wic.CreateFormatConverter()?;
                pixels.Initialize(&frame, &GUID_WICPixelFormat32bppPBGRA, WICBitmapDitherTypeNone, None, 0.0, WICBitmapPaletteTypeCustom)?;
                let mut part = vec![0u8; fw as usize * fh as usize * 4];
                pixels.CopyPixels(std::ptr::null(), fw * 4, &mut part)?;
                let before = (after == 3).then(|| page.clone());
                let (fw, fh) = (fw as usize, fh as usize);
                let on = |page: &mut [u8], f: &dyn Fn(&mut [u8], &[u8])| {
                    for row in 0..fh.min(h.saturating_sub(y)) {
                        for col in 0..fw.min(w.saturating_sub(x)) {
                            let (to, from) = (((y + row) * w + x + col) * 4, (row * fw + col) * 4);
                            f(&mut page[to..to + 4], &part[from..from + 4]);
                        }
                    }
                };
                on(&mut page, &|to, from| {
                    if from[3] > 0 {
                        to.copy_from_slice(from);
                    }
                });
                give(Image { width: w as u32, height: h as u32, bgra: page.clone() });
                match after {
                    2 => on(&mut page, &|to, _| to.fill(0)),
                    3 => page = before.unwrap_or_default(),
                    _ => {}
                }
                // Hundredths of a second; those that ask for none get what browsers give them.
                let wait = match number(&m, w!("/grctlext/Delay")) {
                    0 | 1 => 100,
                    n => n as u64 * 10,
                };
                std::thread::sleep(Duration::from_millis(wait).saturating_sub(since.elapsed()));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_is_turned_the_way_the_camera_was_held() {
        // Two wide, one high: A B.
        let image = || Image { width: 2, height: 1, bgra: vec![1, 1, 1, 1, 2, 2, 2, 2] };
        let of = |turn| {
            let i = turned(image(), turn);
            (i.width, i.height, i.bgra[0], i.bgra[4])
        };
        assert_eq!(of(1), (2, 1, 1, 2));
        assert_eq!(of(3), (2, 1, 2, 1));
        // A quarter to the right: A on top. To the left: B on top.
        assert_eq!(of(6), (1, 2, 1, 2));
        assert_eq!(of(8), (1, 2, 2, 1));
        assert_eq!(upright((40, 30), 6), (30, 40));
    }

    #[test]
    fn pictures_are_known_by_their_ending() {
        assert!(known("png") && known("heic") && !known("svg") && !known("txt"));
    }
}

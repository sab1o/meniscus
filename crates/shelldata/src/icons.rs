//! Icons and thumbnails, out of a program's file where that will do, else from the shell. None is larger than asked
//! for, though the shell's may be. All of it is slow and meant for worker threads.

use crate::Image;
use std::path::Path;
use std::time::Duration;
use windows::Win32::Foundation::{HMODULE, HRSRC, SIZE};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::LibraryLoader::*;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::{CreateIconFromResourceEx, GetIconInfo, HICON, ICONINFO, LR_DEFAULTCOLOR, RT_GROUP_ICON, RT_ICON};
use windows_core::{BOOL, HSTRING, Interface, Owned, PCWSTR};

/// A quarter of a megabyte stays in this process for every program the shell is asked about, and it loads what
/// other makers hook into it. So programs are read by ourselves as long as the icon is a small one.
const OWN_UP_TO: i32 = 64;

/// The icon of a file, a folder or whatever else has a name the shell can read.
pub fn icon_for_path(path: &str, size: i32) -> Option<Image> {
    if asks_for_admin(path) {
        return shield(size);
    }
    let program = Path::new(path).extension().is_some_and(|e| e.eq_ignore_ascii_case("exe"));
    let own = (program && size <= OWN_UP_TO).then(|| of_program(path, size)).flatten();
    own.or_else(|| icon_for_item(&item(path)?, size))
}

/// The program of Windows' that asks for an administrator.
pub fn asks_for_admin(path: &str) -> bool {
    path.to_lowercase().ends_with(r"\system32\consent.exe")
}

/// Windows' shield in blue and yellow. What asks for an administrator has only an empty window as its icon.
fn shield(size: i32) -> Option<Image> {
    let mut info = SHSTOCKICONINFO { cbSize: size_of::<SHSTOCKICONINFO>() as u32, ..Default::default() };
    // SAFETY: the names and the answers are locals; the icon and its bitmaps are ours to end.
    unsafe {
        SHGetStockIconInfo(SIID_SHIELD, SHGSI_ICONLOCATION, &mut info).ok()?;
        let mut icon = HICON::default();
        SHDefExtractIconW(PCWSTR((&raw const info.szPath).cast()), info.iIcon, 0, Some(&mut icon), None, u32::try_from(size).ok()?).ok().ok()?;
        let icon = Owned::new(icon);
        let mut parts = ICONINFO::default();
        GetIconInfo(*icon, &mut parts).ok()?;
        let (_mask, colour) = (Owned::new(parts.hbmMask), Owned::new(parts.hbmColor));
        pixels(*colour)
    }
}

/// The Recycle Bin, empty or not, as Windows is told to draw it. Which of both it is Windows itself notices late.
pub fn bin(empty: bool, size: i32) -> Option<Image> {
    use windows::Win32::System::Registry::{HKEY_CLASSES_ROOT, HKEY_CURRENT_USER, RRF_RT_REG_SZ, RegGetValueW};
    use windows_core::w;
    let own = w!(r"Software\Microsoft\Windows\CurrentVersion\Explorer\CLSID\{645FF040-5081-101B-9F08-00AA002F954E}\DefaultIcon");
    let all = w!(r"CLSID\{645FF040-5081-101B-9F08-00AA002F954E}\DefaultIcon");
    let told = [(HKEY_CURRENT_USER, own), (HKEY_CLASSES_ROOT, all)].into_iter().find_map(|(root, key)| {
        let mut text = [0u16; 520];
        let mut bytes = size_of_val(&text) as u32;
        // SAFETY: a buffer of the size that is told; names in it come back spelled out.
        let read = unsafe { RegGetValueW(root, key, if empty { w!("empty") } else { w!("full") }, RRF_RT_REG_SZ, None, Some(text.as_mut_ptr().cast()), Some(&mut bytes)) };
        read.is_ok().then(|| String::from_utf16_lossy(&text).trim_end_matches('\0').to_string())
    })?;
    let (file, at) = told.rsplit_once(',').and_then(|(file, at)| Some((file, at.trim().parse().ok()?))).unwrap_or((&told, 0));
    // SAFETY: the name outlives the call; the icon and its bitmaps are ours to end.
    unsafe {
        let mut icon = HICON::default();
        SHDefExtractIconW(&HSTRING::from(file.trim_matches('"')), at, 0, Some(&mut icon), None, u32::try_from(size).ok()?).ok().ok()?;
        let icon = Owned::new(icon);
        let mut parts = ICONINFO::default();
        GetIconInfo(*icon, &mut parts).ok()?;
        let (_mask, colour) = (Owned::new(parts.hbmMask), Owned::new(parts.hbmColor));
        Some(finished(multiplied(pixels(*colour)?), size))
    }
}

/// The picture of what is in a file. None where there is only an icon.
pub fn thumb_for_path(path: &str, size: i32) -> Option<Image> {
    Some(finished(multiplied(drawn(&item(path)?, size, SIIGBF_THUMBNAILONLY)?), size))
}

/// The same, where Windows has it from before.
pub fn known_thumb(path: &str, size: i32) -> Option<Image> {
    Some(finished(multiplied(drawn(&item(path)?, size, SIIGBF_THUMBNAILONLY | SIIGBF_INCACHEONLY)?), size))
}

pub fn icon_for_item(item: &IShellItem, size: i32) -> Option<Image> {
    // Asked by several threads at once, the shell now and then refuses an icon it has.
    let image = [0, 15, 30, 45].into_iter().find_map(|wait| {
        if wait > 0 {
            std::thread::sleep(Duration::from_millis(wait));
        }
        drawn(item, size, SIIGBF_ICONONLY)
    });
    // The frame first: made smaller it would no longer be known.
    Some(finished(unframed(image?), size))
}

/// The icon just as the shell gives it, asked for once.
pub fn plain(item: &IShellItem, size: i32) -> Option<Image> {
    Some(finished(drawn(item, size, SIIGBF_ICONONLY)?, size))
}

fn item(path: &str) -> Option<IShellItem> {
    // SAFETY: the name outlives the call.
    unsafe { SHCreateItemFromParsingName(&HSTRING::from(path), None).ok() }
}

/// Colours still multiplied by alpha, and often larger than asked for: see [`finished`].
fn drawn(item: &IShellItem, size: i32, what: SIIGBF) -> Option<Image> {
    let factory: IShellItemImageFactory = item.cast().ok()?;
    // SAFETY: the bitmap is ours to delete.
    let bitmap = unsafe { Owned::new(factory.GetImage(SIZE { cx: size, cy: size }, what | SIIGBF_BIGGERSIZEOK).ok()?) };
    pixels(*bitmap)
}

/// Pictures of files come from Windows with colours not multiplied by alpha, from some makers they do. A colour
/// that is more than its alpha tells the two apart.
fn multiplied(mut image: Image) -> Image {
    let plain = image.bgra.as_chunks::<4>().0.iter().any(|px| px[..3].iter().any(|c| *c > px[3]));
    if plain {
        image.bgra = image.to_premultiplied_bgra();
    }
    image
}

fn finished(image: Image, size: i32) -> Image {
    let mut image = shrunk(image, u32::try_from(size).unwrap_or(0));
    straighten(&mut image.bgra);
    image
}

/// No side longer than `longest`, each pixel the mean of what it covers. Colours must be multiplied by alpha, or
/// there must be nothing clear.
pub(crate) fn shrunk(image: Image, longest: u32) -> Image {
    let (width, height) = (image.width as usize, image.height as usize);
    let (long, most) = (width.max(height), longest.max(1) as usize);
    if long <= most {
        return image;
    }
    let less = |n: usize| ((n * most + long / 2) / long).max(1);
    let (w, h) = (less(width), less(height));
    let across: Vec<_> = (0..w).map(|x| covered(x, width, w)).collect();
    // A row is made narrow once, also where two rows of the result share it.
    let (mut row, mut row_of) = (vec![0u32; w * 4], usize::MAX);
    let mut sums = vec![0u64; w * 4];
    let all = (width * height) as u64;
    let mut bgra = Vec::with_capacity(w * h * 4);
    for y in 0..h {
        sums.fill(0);
        for (from, share) in covered(y, height, h) {
            if row_of != from {
                row_of = from;
                let wide = image.bgra[from * width * 4..][..width * 4].as_chunks::<4>().0;
                for (to, across) in row.as_chunks_mut::<4>().0.iter_mut().zip(&across) {
                    *to = [0; 4];
                    for (x, share) in across.clone() {
                        for (sum, &c) in to.iter_mut().zip(&wide[x]) {
                            *sum += u32::from(c) * share;
                        }
                    }
                }
            }
            sums.iter_mut().zip(&row).for_each(|(sum, &c)| *sum += u64::from(c) * u64::from(share));
        }
        bgra.extend(sums.iter().map(|s| ((s + all / 2) / all) as u8));
    }
    Image { width: w as u32, height: h as u32, bgra }
}

/// Which of `n` pixels lie under pixel `i` when they become `m`, and how much of each. All shares of one `i` come to
/// `n`.
fn covered(i: usize, n: usize, m: usize) -> impl Iterator<Item = (usize, u32)> + Clone {
    let (from, to) = (i * n, (i + 1) * n);
    (from / m..to.div_ceil(m)).map(move |s| (s, (to.min((s + 1) * m) - from.max(s * m)) as u32))
}

/// The bytes of a bitmap as they are.
fn pixels(bitmap: HBITMAP) -> Option<Image> {
    let mut about = BITMAP::default();
    // SAFETY: the bitmap is the caller's; the answer goes into a local of the size given.
    if unsafe { GetObjectW(bitmap.into(), size_of::<BITMAP>() as i32, Some((&raw mut about).cast())) } == 0 {
        return None;
    }
    let (width, height) = (u32::try_from(about.bmWidth).ok()?, u32::try_from(about.bmHeight).ok()?);
    let mut bgra = vec![0; (width as usize).checked_mul(height as usize)?.checked_mul(4)?];
    if bgra.is_empty() {
        return None;
    }
    let mut info = from_the_top(about.bmWidth, about.bmHeight);
    // SAFETY: the buffer has room for all rows in the form asked for.
    let rows = unsafe {
        let dc = CreateCompatibleDC(None);
        let rows = GetDIBits(dc, bitmap, 0, height, Some(bgra.as_mut_ptr().cast()), &mut info, DIB_RGB_COLORS);
        let _ = DeleteDC(dc);
        rows
    };
    (rows as u32 == height).then_some(Image { width, height, bgra })
}

/// Four bytes a pixel, the top row first.
pub(crate) fn from_the_top(width: i32, height: i32) -> BITMAPINFO {
    let head = BITMAPINFOHEADER {
        biSize: size_of::<BITMAPINFOHEADER>() as u32,
        biWidth: width,
        biHeight: -height,
        biPlanes: 1,
        biBitCount: 32,
        biCompression: BI_RGB.0,
        ..Default::default()
    };
    BITMAPINFO { bmiHeader: head, ..Default::default() }
}

/// Takes alpha out of the colours again.
pub(crate) fn straighten(bgra: &mut [u8]) {
    for px in bgra.as_chunks_mut::<4>().0 {
        let a = u32::from(px[3]);
        if a != 0 && a != 255 {
            for c in &mut px[..3] {
                *c = ((u32::from(*c) * 255 + a / 2) / a).min(255) as u8;
            }
        }
    }
}

/// Where a program has a small icon only, Windows puts it in the middle of an empty picture with a faint
/// outline. Cut down to the icon.
fn unframed(image: Image) -> Image {
    let n = image.width as usize;
    if image.height != image.width || n < 24 {
        return image;
    }
    let alpha = |x: usize, y: usize| image.bgra[(y * n + x) * 4 + 3];
    // The corners may be round.
    let outlined = (n / 8..n - n / 8).all(|i| {
        let sides = |d: usize| [alpha(i, d), alpha(i, n - 1 - d), alpha(d, i), alpha(n - 1 - d, i)];
        sides(0).iter().all(|a| (32..=71).contains(a)) && sides(3) == [0; 4]
    });
    if !outlined {
        return image;
    }
    let inside = 4..n - 4;
    let seen = inside.clone().flat_map(|y| inside.clone().map(move |x| (x, y))).filter(|&(x, y)| alpha(x, y) > 8);
    let Some(cut) = seen.map(|(x, y)| x.min(y).min(n - 1 - x).min(n - 1 - y)).min() else { return image };
    let left = n - 2 * cut;
    if left < 12 {
        return image;
    }
    let rows = image.bgra.chunks_exact(n * 4).skip(cut).take(left);
    let bgra = rows.flat_map(|row| &row[cut * 4..(cut + left) * 4]).copied().collect();
    Image { width: left as u32, height: left as u32, bgra }
}

/// The size of the one picture in a program's file that is used: Windows shows no other the same way.
const LARGE: usize = 256;

/// The icon in a program's own file, without the shell. None where the shell would show something else.
pub fn of_program(path: &str, size: i32) -> Option<Image> {
    let size = usize::try_from(size).ok().filter(|&s| s > 0 && LARGE.is_multiple_of(s))?;
    let large = large(path)?;
    let clear = large.bgra.iter().skip(3).step_by(4).all(|&a| a == 0);
    (!clear).then(|| smaller(&large, size))
}

fn large(path: &str) -> Option<Image> {
    // SAFETY: only read as data, none of its code runs. All handles are ours, the file's is freed last.
    unsafe {
        let file = Owned::new(LoadLibraryExW(&HSTRING::from(path), None, LOAD_LIBRARY_AS_DATAFILE | LOAD_LIBRARY_AS_IMAGE_RESOURCE).ok()?);
        let number = large_one(bytes(*file, first_group(*file)?)?)?;
        let picture = bytes(*file, FindResourceW(Some(*file), by_number(number), RT_ICON))?;
        const VERSION: u32 = 0x0003_0000;
        let icon: Owned<HICON> = Owned::new(CreateIconFromResourceEx(picture, true, VERSION, LARGE as i32, LARGE as i32, LR_DEFAULTCOLOR).ok()?);
        let mut info = ICONINFO::default();
        GetIconInfo(*icon, &mut info).ok()?;
        let (_mask, colour) = (Owned::new(info.hbmMask), Owned::new(info.hbmColor));
        pixels(*colour).filter(|i| (i.width as usize, i.height as usize) == (LARGE, LARGE))
    }
}

/// A small number in the place of a name.
fn by_number(n: u16) -> PCWSTR {
    PCWSTR(std::ptr::without_provenance(usize::from(n)))
}

/// The first group of icons in Windows' order, which is the program's icon.
fn first_group(file: HMODULE) -> Option<HRSRC> {
    // Its name may be gone after this returns, so it is looked up here.
    unsafe extern "system" fn first(file: HMODULE, kind: PCWSTR, name: PCWSTR, to: isize) -> BOOL {
        // SAFETY: `to` is the local below; the names are Windows'.
        unsafe { *(to as *mut HRSRC) = FindResourceW(Some(file), name, kind) };
        false.into()
    }
    let mut found = HRSRC::default();
    // SAFETY: the local outlives the call. That it was stopped early counts as a failure: nothing to look at.
    let _ = unsafe { EnumResourceNamesW(Some(file), RT_GROUP_ICON, Some(first), &raw mut found as isize) };
    (!found.is_invalid()).then_some(found)
}

/// # Safety
/// What it gives is only there as long as the file is loaded.
unsafe fn bytes<'a>(file: HMODULE, what: HRSRC) -> Option<&'a [u8]> {
    if what.is_invalid() {
        return None;
    }
    // SAFETY: the resource is this file's, and Windows says how long it is.
    unsafe {
        let n = SizeofResource(Some(file), what) as usize;
        let at = LockResource(LoadResource(Some(file), what).ok()?);
        (!at.is_null() && n > 0).then(|| std::slice::from_raw_parts(at.cast(), n))
    }
}

/// The number of the large picture with alpha in a group of icons: six bytes, the last two of them the number of
/// pictures, then fourteen for each.
fn large_one(group: &[u8]) -> Option<u16> {
    let two = |b: &[u8], at: usize| u16::from_le_bytes([b[at], b[at + 1]]);
    let (head, all) = group.split_at_checked(6)?;
    // A byte cannot say 256: 0 stands for it.
    all.chunks_exact(14).take(two(head, 4).into()).find(|p| p[0] == 0 && two(p, 6) == 32).map(|p| two(p, 12))
}

/// Each pixel the mean of the square it stands for. `size` divides that of the picture.
fn smaller(from: &Image, size: usize) -> Image {
    let n = from.width as usize;
    let step = n / size;
    let mut bgra = Vec::with_capacity(size * size * 4);
    for y in 0..size {
        for x in 0..size {
            let (mut colours, mut alpha) = ([0u32; 3], 0u32);
            for row in 0..step {
                let at = ((y * step + row) * n + x * step) * 4;
                for px in from.bgra[at..at + step * 4].as_chunks::<4>().0 {
                    let a = u32::from(px[3]);
                    alpha += a;
                    for (sum, &c) in colours.iter_mut().zip(px) {
                        *sum += u32::from(c) * a;
                    }
                }
            }
            let count = (step * step) as u32;
            // What is clear has no say in the colour.
            bgra.extend(colours.map(|c| (c + alpha / 2).checked_div(alpha).unwrap_or(0) as u8));
            bgra.push(((alpha + count / 2) / count) as u8);
        }
    }
    Image { width: size as u32, height: size as u32, bgra }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_question_for_an_administrator_has_the_shield() {
        let i = icon_for_path(r"C:\Windows\System32\consent.exe", 128).unwrap();
        let at = |x: usize, y: usize| <[u8; 4]>::try_from(&i.bgra[(y * 128 + x) * 4..][..4]).unwrap();
        assert_eq!((i.width, i.height, at(2, 126)[3], at(125, 126)[3]), (128, 128, 0, 0));
        let ([b, _, r, a], [b2, _, r2, a2]) = (at(40, 40), at(88, 40));
        assert!(b > 180 && r < 90 && a == 255, "blue: {b} {r} {a}");
        assert!(r2 > 200 && b2 < 90 && a2 == 255, "yellow: {b2} {r2} {a2}");
    }
    use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx};

    fn com() {
        // SAFETY: COM for the thread of this test, which ends with it.
        let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
    }

    #[test]
    fn alpha_comes_out_of_the_colours() {
        let mut px = [50, 25, 0, 128, 7, 8, 9, 0, 7, 8, 9, 255, 200, 0, 0, 100];
        straighten(&mut px);
        assert_eq!(px, [100, 50, 0, 128, 7, 8, 9, 0, 7, 8, 9, 255, 255, 0, 0, 100]);
    }

    #[test]
    fn nothing_is_larger_than_asked_for() {
        let image = |width: u32, height: u32| Image { width, height, bgra: (0..width * height).flat_map(|i| [(i % width) as u8, 10, 200, 255]).collect() };
        for (w, h, most, to) in [(256, 256, 128, (128, 128)), (250, 100, 100, (100, 40)), (3, 200, 50, (1, 50)), (7, 5, 7, (7, 5)), (7, 5, 0, (1, 1))] {
            let small = shrunk(image(w, h), most);
            assert_eq!((small.width, small.height, small.bgra.len()), (to.0, to.1, (to.0 * to.1 * 4) as usize));
            // What is the same everywhere stays so: all of each pixel is counted, and once.
            assert!(small.bgra.as_chunks::<4>().0.iter().all(|px| px[1..] == [10, 200, 255]));
        }
        assert_eq!(shrunk(image(3, 1), 2).bgra[..], [0, 10, 200, 255, 2, 10, 200, 255]);
        // Clear pixels bring no colour in.
        let mut edge = finished(Image { width: 2, height: 1, bgra: vec![0, 0, 255, 255, 0, 0, 0, 0] }, 1);
        assert_eq!(std::mem::take(&mut edge.bgra), [0, 0, 255, 128]);
    }

    #[test]
    fn a_smaller_one_is_the_mean() {
        let image = Image { width: 2, height: 2, bgra: [[0, 0, 255, 255], [255, 0, 0, 0], [255, 0, 0, 0], [255, 0, 0, 0]].concat() };
        assert_eq!(smaller(&image, 1).bgra, [0, 0, 255, 64]);
        assert_eq!(smaller(&image, 2).bgra[..8], [0, 0, 255, 255, 0, 0, 0, 0]);
    }

    /// A square from one place to another, in a picture of 64 with an outline or without.
    fn framed(outline: bool, square: std::ops::Range<usize>) -> Image {
        let alpha = |i: usize| {
            let (x, y) = (i % 64, i / 64);
            if square.contains(&x) && square.contains(&y) {
                255
            } else if outline && (x % 63 == 0 || y % 63 == 0) {
                0x30
            } else {
                0
            }
        };
        Image { width: 64, height: 64, bgra: (0..64 * 64).flat_map(|i| [0, 0, 0, alpha(i)]).collect() }
    }

    #[test]
    fn a_frame_goes() {
        for (outline, square, left) in [(true, 24..40, 16), (false, 24..40, 64), (true, 5..59, 54), (true, 0..0, 64), (true, 28..36, 64)] {
            let image = unframed(framed(outline, square.clone()));
            assert_eq!((image.width, image.height, image.bgra.len()), (left, left, (left * left * 4) as usize), "{square:?}");
            assert!(left == 64 || image.bgra.iter().skip(3).step_by(4).all(|&a| a == 255));
        }
    }

    #[test]
    fn a_group_that_is_cut_short_gives_nothing() {
        let mut group = vec![0, 0, 1, 0, 2, 0];
        group.extend([32, 32, 0, 0, 1, 0, 32, 0, 0, 0, 0, 0, 5, 0]);
        group.extend([0, 0, 0, 0, 1, 0, 32, 0, 0, 0, 0, 0, 7, 1]);
        assert_eq!(large_one(&group), Some(263));
        for n in 0..group.len() {
            assert_eq!(large_one(&group[..n]), None);
        }
    }

    #[test]
    fn a_colour_is_multiplied_once() {
        let of = |px: [u8; 4]| multiplied(Image { width: 1, height: 1, bgra: px.to_vec() }).bgra;
        assert_eq!(of([200, 50, 100, 128]), [100, 25, 50, 128]);
        assert_eq!(of([100, 25, 50, 128]), [100, 25, 50, 128]);
        assert_eq!(of([9, 200, 255, 255]), [9, 200, 255, 255]);
    }

    #[test]
    fn no_program_no_icon() {
        assert!(of_program(r"C:\Windows\win.ini", 32).is_none());
        assert!(of_program(r"C:\no such.exe", 32).is_none());
        assert!(of_program(r"C:\Windows\explorer.exe", 48).is_none());
        assert!(of_program(r"C:\Windows\explorer.exe", 0).is_none());
    }

    #[test]
    fn a_program_has_an_icon() {
        com();
        let icon = icon_for_path(r"C:\Windows\explorer.exe", 32).unwrap();
        assert_eq!((icon.width, icon.height, icon.bgra.len()), (32, 32, 32 * 32 * 4));
        assert!(icon.bgra.iter().skip(3).step_by(4).any(|&a| a > 0));
        assert!(icon_for_path(r"C:\no such.txt", 32).is_none());
        assert!(thumb_for_path(r"C:\Windows\win.ini", 32).is_none());
    }

    #[test]
    #[ignore = "a measurement: MENISCUS_PICTURE names a picture; writes ours and the shell's as raw pixels beside MENISCUS_TO"]
    fn a_thumbnail_to_look_at() {
        com();
        let (path, to) = (std::env::var("MENISCUS_PICTURE").unwrap(), std::env::var("MENISCUS_TO").unwrap());
        for size in [128, 640] {
            let t = std::time::Instant::now();
            let whole = drawn(&item(&path).unwrap(), size, SIIGBF_THUMBNAILONLY).unwrap();
            let asked = t.elapsed();
            let (w, h) = (whole.width, whole.height);
            std::fs::write(format!("{to}-{size}-{w}x{h}.raw"), &whole.bgra).unwrap();
            let t = std::time::Instant::now();
            let small = finished(whole, size);
            println!("{size}: {w} x {h} in {asked:?} -> {} x {} in {:?}", small.width, small.height, t.elapsed());
            std::fs::write(format!("{to}-{size}-{}x{}-ours.raw", small.width, small.height), &small.bgra).unwrap();
        }
    }

    #[test]
    #[ignore = "reads all programs of this PC"]
    fn ours_are_like_the_shells() {
        com();
        fn programs(folder: &Path, deep: usize, to: &mut Vec<String>) {
            for f in std::fs::read_dir(folder).into_iter().flatten().flatten() {
                let path = f.path();
                if path.is_dir() {
                    if deep > 0 {
                        programs(&path, deep - 1, to);
                    }
                } else if path.extension().is_some_and(|e| e.eq_ignore_ascii_case("exe")) {
                    to.push(path.to_string_lossy().into_owned());
                }
            }
        }
        let mut all = Vec::new();
        programs(Path::new(r"C:\Windows\System32"), 0, &mut all);
        programs(Path::new(r"C:\Program Files"), 2, &mut all);
        programs(Path::new(r"C:\Program Files (x86)"), 2, &mut all);
        let (mut own, mut shells, mut both, mut unlike) = (Duration::ZERO, Duration::ZERO, 0u32, Vec::new());
        for path in &all {
            let t = std::time::Instant::now();
            let Some(a) = of_program(path, 64) else { continue };
            own += t.elapsed();
            let t = std::time::Instant::now();
            let Some(b) = item(path).and_then(|i| plain(&i, 64)) else { continue };
            shells += t.elapsed();
            both += 1;
            let pairs = a.bgra.as_chunks::<4>().0.iter().zip(b.bgra.as_chunks::<4>().0);
            let far = |x: u8, y: u8, most: u8| x.abs_diff(y) > most;
            let off = pairs.filter(|(a, b)| far(a[3], b[3], 3) || a[3] == 255 && b[3] == 255 && (0..3).any(|c| far(a[c], b[c], 6))).count();
            if a.width != b.width || off > 11 {
                unlike.push((path, off));
            }
        }
        println!("{} of {both} differ ({} programs): {unlike:?}", unlike.len(), all.len());
        println!("mean: {:?} ours, {:?} the shell's", own / both.max(1), shells / both.max(1));
        assert!(both > 0);
    }
}

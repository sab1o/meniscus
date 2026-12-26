//! The picture behind everything.

use crate::{Image, icons};
use std::path::Path;
use windows::Win32::Foundation::{HWND, LPARAM, RECT};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::Graphics::Imaging::*;
use windows::Win32::Storage::Xps::{PRINT_WINDOW_FLAGS, PrintWindow};
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
use windows::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_SZ, RegGetValueW};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows_core::{BOOL, HSTRING, Owned, w};

/// What the main display shows behind all windows. None where that is one plain colour. Slow, and as large as the
/// picture is.
pub fn now() -> Option<Image> {
    drawn_by_an_app().or_else(|| decoded(&file()?, u32::MAX))
}

/// The same with no side longer than `longest`, never enlarged. A file is made small while it is read: at no time is
/// there all of it.
pub fn small(longest: u32) -> Option<Image> {
    let app = drawn_by_an_app().map(|all| icons::shrunk(all, longest));
    app.or_else(|| decoded(&file()?, longest))
}

/// How Windows lays the picture on a screen.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Fit {
    Centre,
    Tile,
    Stretch,
    /// All of it, with the ground beside it.
    Whole,
    #[default]
    Fill,
}

/// That, and the colour where no picture is, as blue, green and red.
pub fn laid() -> (Fit, [u8; 3]) {
    let word = |name| {
        let (mut text, mut size) = ([0u16; 16], 32);
        // SAFETY: Windows is told how much room there is.
        let got = unsafe { RegGetValueW(HKEY_CURRENT_USER, w!(r"Control Panel\Desktop"), name, RRF_RT_REG_SZ, None, Some(text.as_mut_ptr().cast()), Some(&mut size)) };
        got.is_ok().then(|| String::from_utf16_lossy(&text).trim_end_matches('\0').to_owned())
    };
    // SAFETY: a plain query.
    let c = unsafe { GetSysColor(COLOR_DESKTOP) }.to_le_bytes();
    (fit(word(w!("WallpaperStyle")).as_deref(), word(w!("TileWallpaper")).as_deref()), [c[2], c[1], c[0]])
}

/// 22 is one picture over all screens, which here is one for each.
fn fit(style: Option<&str>, tile: Option<&str>) -> Fit {
    match (style, tile) {
        (Some("0"), Some("1")) => Fit::Tile,
        (Some("0"), _) => Fit::Centre,
        (Some("2"), _) => Fit::Stretch,
        (Some("6"), _) => Fit::Whole,
        _ => Fit::Fill,
    }
}

/// Another one than before: another file, the same one written anew, or laid otherwise. Quick.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Mark(Option<String>, [Option<std::time::SystemTime>; 2], (Fit, [u8; 3]));

pub fn mark() -> Mark {
    let written = |p: &str| std::fs::metadata(p).and_then(|m| m.modified()).ok();
    let file = file();
    let dates = [file.as_deref().and_then(written), kept().as_deref().and_then(written)];
    Mark(file, dates, laid())
}

/// An app for moving wallpapers draws in a window of its own inside the desktop's: no file has that.
fn drawn_by_an_app() -> Option<Image> {
    // SAFETY: plain questions; the desktop may be gone at any time, which they tell.
    unsafe {
        let desktop = FindWindowW(w!("Progman"), None).ok()?;
        if !has_guest(desktop) {
            return None;
        }
        let mut whole = RECT::default();
        GetWindowRect(desktop, &mut whole).ok()?;
        // The main display begins at 0, 0, wherever in the window that is.
        let main = RECT { left: -whole.left, top: -whole.top, right: GetSystemMetrics(SM_CXSCREEN) - whole.left, bottom: GetSystemMetrics(SM_CYSCREEN) - whole.top };
        copied(desktop, (whole.right - whole.left, whole.bottom - whole.top), main)
    }
}

fn process(h: HWND) -> u32 {
    let mut pid = 0;
    // SAFETY: the answer is a local.
    unsafe { GetWindowThreadProcessId(h, Some(&mut pid)) };
    pid
}

fn has_guest(desktop: HWND) -> bool {
    struct Look {
        host: u32,
        found: bool,
    }
    unsafe extern "system" fn each(h: HWND, to: LPARAM) -> BOOL {
        // SAFETY: `to` is the local below, which nobody else uses meanwhile.
        unsafe {
            let look = &mut *(to.0 as *mut Look);
            look.found = IsWindowVisible(h).as_bool() && ![0, look.host].contains(&process(h));
            (!look.found).into()
        }
    }
    let mut look = Look { host: process(desktop), found: false };
    // SAFETY: the local outlives the call.
    let _ = unsafe { EnumChildWindows(Some(desktop), Some(each), LPARAM(&raw mut look as isize)) };
    look.found
}

/// A device context in memory, which lets go of its bitmap when it goes.
struct Memory(HDC);

impl Drop for Memory {
    fn drop(&mut self) {
        // SAFETY: made by `copied`.
        let _ = unsafe { DeleteDC(self.0) };
    }
}

/// A part of a window as the compositor has it.
fn copied(window: HWND, (wide, high): (i32, i32), part: RECT) -> Option<Image> {
    let inside = part.left >= 0 && part.top >= 0 && part.left < part.right && part.top < part.bottom && part.right <= wide && part.bottom <= high;
    if !inside {
        return None;
    }
    /// `PW_RENDERFULLCONTENT`: without it what Direct3D draws is black.
    const ALL: PRINT_WINDOW_FLAGS = PRINT_WINDOW_FLAGS(2);
    let mut at = std::ptr::null_mut();
    // SAFETY: the bitmap has `wide` by `high` pixels of four bytes at `at` as long as it lives, and it goes after
    // the context it is in. GDI is done with it after the flush.
    let (_bitmap, all) = unsafe {
        let bitmap = Owned::new(CreateDIBSection(None, &icons::from_the_top(wide, high), DIB_RGB_COLORS, &mut at, None, 0).ok()?);
        let memory = Memory(CreateCompatibleDC(None));
        SelectObject(memory.0, (*bitmap).into());
        if !PrintWindow(window, memory.0, ALL).as_bool() {
            return None;
        }
        let _ = GdiFlush();
        (bitmap, std::slice::from_raw_parts(at.cast::<u8>(), wide as usize * high as usize * 4))
    };
    let (from, to) = (part.left as usize * 4, part.right as usize * 4);
    let rows = all.chunks_exact(wide as usize * 4).skip(part.top as usize).take((part.bottom - part.top) as usize);
    let mut bgra = Vec::with_capacity(rows.len() * (to - from));
    rows.for_each(|row| bgra.extend_from_slice(&row[from..to]));
    // It says that it worked even where nothing came.
    let black = bgra.as_chunks::<4>().0.iter().all(|px| px[..3] == [0; 3]);
    (!black).then(|| opaque((part.right - part.left) as u32, (part.bottom - part.top) as u32, bgra))
}

fn opaque(width: u32, height: u32, mut bgra: Vec<u8>) -> Image {
    bgra.iter_mut().skip(3).step_by(4).for_each(|a| *a = 255);
    Image { width, height, bgra }
}

/// The file Windows takes the wallpaper from, or its own copy where that is gone.
fn file() -> Option<String> {
    let mut path = [0u16; 1024];
    // SAFETY: Windows is told how much room there is.
    unsafe { SystemParametersInfoW(SPI_GETDESKWALLPAPER, path.len() as u32, Some(path.as_mut_ptr().cast()), Default::default()) }.ok()?;
    let n = path.iter().position(|&c| c == 0).unwrap_or(path.len());
    let path = String::from_utf16_lossy(&path[..n]);
    if path.is_empty() {
        return None;
    }
    if Path::new(&path).exists() { Some(path) } else { kept() }
}

/// Windows' own copy of the last picture.
fn kept() -> Option<String> {
    std::env::var("APPDATA").ok().map(|a| a + r"\Microsoft\Windows\Themes\TranscodedWallpaper").filter(|c| Path::new(c).exists())
}

/// The first picture in a file, whatever its name says it is, with no side longer than `longest`.
fn decoded(path: &str, longest: u32) -> Option<Image> {
    // SAFETY: objects of our own; Windows is told how much room there is.
    unsafe {
        let kit: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).ok()?;
        let file = kit.CreateDecoderFromFilename(&HSTRING::from(path), None, windows::Win32::Foundation::GENERIC_READ, WICDecodeMetadataCacheOnDemand).ok()?;
        let mut picture = WICConvertBitmapSource(&GUID_WICPixelFormat32bppBGR, &file.GetFrame(0).ok()?).ok()?;
        let (mut width, mut height) = (0, 0);
        picture.GetSize(&mut width, &mut height).ok()?;
        let (long, most) = (width.max(height), longest.max(1));
        if long > most {
            let less = |n: u32| ((u64::from(n) * u64::from(most) + u64::from(long) / 2) / u64::from(long)).max(1) as u32;
            (width, height) = (less(width), less(height));
            let scaler = kit.CreateBitmapScaler().ok()?;
            scaler.Initialize(&picture, width, height, WICBitmapInterpolationModeFant).ok()?;
            picture = scaler.into();
        }
        let row = width.checked_mul(4)?;
        let mut bgra = vec![0; row.checked_mul(height)? as usize];
        picture.CopyPixels(std::ptr::null(), row, &mut bgra).ok()?;
        Some(opaque(width, height, bgra))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx};

    /// A red pixel and a green one that is half clear.
    const PNG: [u8; 72] = [
        137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13, 73, 72, 68, 82, 0, 0, 0, 2, 0, 0, 0, 1, 8, 6, 0, 0, 0, 244, 34, 127, 138, 0, 0, 0, 15, 73, 68, 65, 84, 120, 156, 99, 248, 207, 192, 240, 31, 8,
        27, 0, 16, 121, 3, 126, 125, 99, 206, 215, 0, 0, 0, 0, 73, 69, 78, 68, 174, 66, 96, 130,
    ];

    fn read(name: &str, bytes: &[u8], longest: u32) -> Option<Image> {
        // SAFETY: COM for the thread of this test, which ends with it.
        let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
        let path = std::env::temp_dir().join(format!("meniscus-{}-{name}", std::process::id()));
        std::fs::write(&path, bytes).unwrap();
        let image = decoded(&path.to_string_lossy(), longest);
        std::fs::remove_file(&path).unwrap();
        image
    }

    #[test]
    fn a_picture_is_read_and_nothing_is_clear() {
        let image = read("two", &PNG, 2).unwrap();
        assert_eq!((image.width, image.height, image.bgra.len()), (2, 1, 8));
        assert_eq!(image.bgra[..4], [0, 0, 255, 255]);
        assert_eq!(image.bgra[7], 255);
        // Red and green come to half of both.
        let one = read("one", &PNG, 1).unwrap();
        assert_eq!((one.width, one.height, one.bgra.len()), (1, 1, 4));
        assert!(one.bgra[0] == 0 && one.bgra[1].abs_diff(128) <= 1 && one.bgra[2].abs_diff(128) <= 1 && one.bgra[3] == 255, "{:?}", one.bgra);
    }

    #[test]
    fn the_ways_to_lay_it_are_known() {
        let all = [("0", "1", Fit::Tile), ("0", "0", Fit::Centre), ("2", "0", Fit::Stretch), ("6", "0", Fit::Whole), ("10", "0", Fit::Fill), ("22", "0", Fit::Fill)];
        assert!(all.iter().all(|(s, t, is)| fit(Some(s), Some(t)) == *is));
        assert_eq!(fit(None, None), Fit::Fill);
        assert_eq!(mark(), mark());
    }

    #[test]
    fn nonsense_is_no_picture() {
        assert!(read("none", b"no picture", 9).is_none());
        assert!(decoded(r"C:\no such.png", 9).is_none());
    }

    #[test]
    #[ignore = "reads the wallpaper of this PC"]
    fn the_wallpaper_of_this_pc() {
        // SAFETY: as above.
        let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
        for longest in [Some(480), None] {
            let t = std::time::Instant::now();
            let image = longest.map_or_else(now, small).map(|i| (i.width, i.height, i.bgra.len()));
            println!("{image:?} in {:?}, {} MiB at most so far", t.elapsed(), most_memory() >> 20);
        }
    }

    /// The most this process ever had for itself.
    fn most_memory() -> usize {
        use windows::Win32::System::{ProcessStatus::*, Threading::GetCurrentProcess};
        let mut m = PROCESS_MEMORY_COUNTERS::default();
        // SAFETY: a question about the own process, answered into a local of the size given.
        let _ = unsafe { K32GetProcessMemoryInfo(GetCurrentProcess(), &mut m, size_of_val(&m) as u32) };
        m.PeakPagefileUsage
    }
}

//! The picture behind everything.

use crate::{Image, icons};
use std::path::Path;
use std::sync::atomic::{AtomicIsize, AtomicU8, Ordering::Relaxed};
use windows::Win32::Foundation::{HWND, LPARAM, RECT};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::Graphics::Imaging::*;
use windows::Win32::Storage::Xps::{PRINT_WINDOW_FLAGS, PrintWindow};
use windows::Win32::System::Com::{CLSCTX_ALL, CLSCTX_INPROC_SERVER, CoCreateInstance, CoTaskMemFree};
use windows::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_SZ, RegGetValueW};
use windows::Win32::UI::Shell::{DesktopWallpaper, IDesktopWallpaper};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows_core::{BOOL, HSTRING, Owned, PWSTR, w};

/// What the main display shows behind all windows. None where that is one plain colour. Slow, and as large as the
/// picture is.
pub fn now() -> Option<Image> {
    everywhere(&[]).main
}

/// The picture of the main display, and those of others that show something else, by where they begin.
#[derive(Default)]
pub struct Walls {
    pub main: Option<Image>,
    pub others: Vec<((i32, i32), Image)>,
}

/// What every display shows. `displays`: where they are.
pub fn everywhere(displays: &[RECT]) -> Walls {
    drawn_by_an_app(displays).unwrap_or_else(|| {
        let others = if displays.len() > 1 { others(of_each_display()) } else { Vec::new() };
        Walls { main: from_a_file(u32::MAX), others: others.into_iter().filter_map(|(at, file)| Some((at, decoded(&file, u32::MAX)?))).collect() }
    })
}

/// The same with no side longer than `longest`, never enlarged. A file is made small while it is read: at no time is
/// there all of it.
pub fn small(longest: u32) -> Option<Image> {
    let app = drawn_by_an_app(&[]).and_then(|w| w.main).map(|all| icons::shrunk(all, longest));
    app.or_else(|| from_a_file(longest))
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
pub struct Mark(Option<String>, [Option<std::time::SystemTime>; 2], (Fit, [u8; 3]), Vec<((i32, i32), String, Option<std::time::SystemTime>)>);

pub fn mark() -> Mark {
    let written = |p: &str| std::fs::metadata(p).and_then(|m| m.modified()).ok();
    let file = file();
    let dates = [file.as_deref().and_then(written), kept().as_deref().and_then(written)];
    let others = others(of_each_display()).into_iter().map(|(at, file)| (at, written(&file), file)).map(|(at, when, file)| (at, file, when)).collect();
    Mark(file, dates, laid(), others)
}

/// The window of an app whose picture was taken last, and how often in a row that came to nothing.
static SHOWN: AtomicIsize = AtomicIsize::new(0);
static MISSED: AtomicU8 = AtomicU8::new(0);

/// Whether an app that draws the wallpaper came, went, or had nothing to show yet: Windows tells nobody. Quick.
pub fn app_changed() -> bool {
    let guest = hosts().into_iter().find_map(|h| guest(h, process(h))).map_or(0, |g| g.0 as isize);
    guest != SHOWN.load(Relaxed) && (guest == 0 || MISSED.load(Relaxed) < 5)
}

/// Where such an app can be: in the desktop's own window, or, before Windows 11 24H2, in one that Explorer
/// makes behind the icons.
fn hosts() -> Vec<HWND> {
    let mut all = Vec::new();
    // SAFETY: plain questions about windows, which may be gone at any time.
    unsafe {
        let Ok(desktop) = FindWindowW(w!("Progman"), None) else { return all };
        all.push(desktop);
        let (host, mut last) = (process(desktop), None);
        while let Ok(h) = FindWindowExW(None, last, w!("WorkerW"), None) {
            if process(h) == host && IsWindowVisible(h).as_bool() {
                all.push(h);
            }
            last = Some(h);
            if all.len() > 32 {
                break;
            }
        }
    }
    all
}

/// An app for moving wallpapers draws in a window of its own inside the desktop's: no file has that.
fn drawn_by_an_app(displays: &[RECT]) -> Option<Walls> {
    let found = hosts().into_iter().find_map(|h| guest(h, process(h)).map(|g| (h, g)));
    let Some((host, guest)) = found else {
        SHOWN.store(0, Relaxed);
        MISSED.store(0, Relaxed);
        return None;
    };
    // Where the desktop does not give it, the app's own window may.
    let of = |part: RECT| on(host, part).or_else(|| on(guest, part));
    let Some(picture) = of(main_display()) else {
        SHOWN.store(0, Relaxed);
        MISSED.fetch_add(1, Relaxed);
        return None;
    };
    SHOWN.store(guest.0 as isize, Relaxed);
    MISSED.store(0, Relaxed);
    let rest = displays.iter().filter(|r| (r.left, r.top) != (0, 0));
    Some(Walls { main: Some(picture), others: rest.filter_map(|r| Some(((r.left, r.top), of(*r)?))).collect() })
}

fn main_display() -> RECT {
    // SAFETY: plain questions.
    let (right, bottom) = unsafe { (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN)) };
    RECT { left: 0, top: 0, right, bottom }
}

/// What a window shows on a part of the screens.
fn on(window: HWND, r: RECT) -> Option<Image> {
    let mut whole = RECT::default();
    // SAFETY: a plain question.
    unsafe { GetWindowRect(window, &mut whole) }.ok()?;
    let part = RECT { left: r.left - whole.left, top: r.top - whole.top, right: r.right - whole.left, bottom: r.bottom - whole.top };
    copied(window, (whole.right - whole.left, whole.bottom - whole.top), part)
}

fn process(h: HWND) -> u32 {
    let mut pid = 0;
    // SAFETY: the answer is a local.
    unsafe { GetWindowThreadProcessId(h, Some(&mut pid)) };
    pid
}

/// A window in `desktop` that is not of the process `host`, whose desktop it is.
fn guest(desktop: HWND, host: u32) -> Option<HWND> {
    struct Look {
        host: u32,
        found: Option<HWND>,
    }
    unsafe extern "system" fn each(h: HWND, to: LPARAM) -> BOOL {
        // SAFETY: `to` is the local below, which nobody else uses meanwhile.
        unsafe {
            let look = &mut *(to.0 as *mut Look);
            look.found = (IsWindowVisible(h).as_bool() && ![0, look.host].contains(&process(h))).then_some(h);
            look.found.is_none().into()
        }
    }
    let mut look = Look { host, found: None };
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

/// The picture in the file, or in Windows' own copy where that cannot be read.
fn from_a_file(longest: u32) -> Option<Image> {
    let file = file()?;
    decoded(&file, longest).or_else(|| decoded(&kept()?, longest))
}

/// The file Windows takes the wallpaper from, or its own copy where that is gone. Where each display has
/// a picture of its own it is that of the main one.
fn file() -> Option<String> {
    let path = of_the_main_display().or_else(last_set)?;
    if Path::new(&path).exists() { Some(path) } else { kept() }
}

fn of_the_main_display() -> Option<String> {
    of_each_display().into_iter().find(|d| d.0 == (0, 0)).map(|d| d.1)
}

/// Where each display begins, and the file of its picture.
fn of_each_display() -> Vec<((i32, i32), String)> {
    // SAFETY: questions to an object of our own; the texts it gives are freed here.
    unsafe {
        let Ok(all) = CoCreateInstance::<_, IDesktopWallpaper>(&DesktopWallpaper, None, CLSCTX_ALL) else { return Vec::new() };
        let text = |p: PWSTR| {
            let text = p.to_string().ok();
            CoTaskMemFree(Some(p.0.cast()));
            text
        };
        let one = |i| {
            let id = HSTRING::from(text(all.GetMonitorDevicePathAt(i).ok()?)?);
            // One that is not connected has no place.
            let r = all.GetMonitorRECT(&id).ok().filter(|r| r.right > r.left)?;
            all.GetWallpaper(&id).ok().and_then(text).filter(|p| !p.is_empty()).map(|p| ((r.left, r.top), p))
        };
        (0..all.GetMonitorDevicePathCount().unwrap_or(0)).filter_map(one).collect()
    }
}

/// Those that show something else than the main one.
fn others(all: Vec<((i32, i32), String)>) -> Vec<((i32, i32), String)> {
    let main = all.iter().find(|d| d.0 == (0, 0)).map(|d| d.1.clone());
    all.into_iter().filter(|d| main.as_ref().is_some_and(|m| *m != d.1)).collect()
}

fn last_set() -> Option<String> {
    let mut path = [0u16; 1024];
    // SAFETY: Windows is told how much room there is.
    unsafe { SystemParametersInfoW(SPI_GETDESKWALLPAPER, path.len() as u32, Some(path.as_mut_ptr().cast()), Default::default()) }.ok()?;
    let n = path.iter().position(|&c| c == 0).unwrap_or(path.len());
    Some(String::from_utf16_lossy(&path[..n])).filter(|p| !p.is_empty())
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
    fn only_displays_with_another_picture_are_read() {
        let d = |x: i32, p: &str| ((x, 0), p.to_string());
        assert!(others(vec![d(-1920, "a"), d(0, "a")]).is_empty());
        assert_eq!(others(vec![d(-1920, "b"), d(0, "a"), d(1920, "a")]), [d(-1920, "b")]);
        // Without the main one nothing is known to be another.
        assert!(others(vec![d(1920, "b")]).is_empty());
    }

    #[test]
    fn an_app_that_draws_in_the_desktop_is_found() {
        // SAFETY: two windows of this test, off the screen, which go with it.
        unsafe {
            let make = |parent, style| CreateWindowExW(WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE, w!("Static"), None, style | WS_VISIBLE, -9000, -9000, 20, 20, parent, None, None, None).unwrap();
            let desktop = make(None, WS_POPUP);
            assert_eq!(guest(desktop, 1), None);
            let app = make(Some(desktop), WS_CHILD);
            assert_eq!(guest(desktop, 1), Some(app));
            // What the desktop's own process has there is no app.
            assert_eq!(guest(desktop, std::process::id()), None);
            DestroyWindow(desktop).unwrap();
        }
    }

    #[test]
    #[ignore = "reads the wallpaper of this PC"]
    fn the_wallpaper_of_this_pc() {
        // SAFETY: as above.
        let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
        println!("{} places for an app, one there: {}", hosts().len(), app_changed());
        println!("{} displays with a picture, {} with another", of_each_display().len(), others(of_each_display()).len());
        println!("the main display has its own: {}, the same as was last set: {}", of_the_main_display().is_some(), of_the_main_display() == last_set());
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

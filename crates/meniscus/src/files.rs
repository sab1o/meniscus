//! Files: a window for folders in our own design, a process of its own, so that nothing another
//! program puts into a folder's pictures can reach the dock.

pub mod batch;
pub mod beyond;
pub mod bin;
pub mod eject;
mod ages;
pub(crate) mod accessibility;
mod first;
pub mod folder;
mod host;
mod line;
mod look;
mod page;
pub mod picture;
pub mod select;
pub mod theirs;
mod sizes;
pub mod views;
mod within;
pub mod zip;

pub use first::{both, timed};
pub(crate) fn cached_face(key: &str) -> Option<first::Face> {
    first::faces().get(key).and_then(first::Squeezed::face)
}
pub mod standby;
pub use folder::{ending, known};
pub use page::{Do, Files as Page};
pub use page::wish::Ask;
use ::menu::worker::{self, Job, Reply};
use crate::{config, menus};
use page::{Files, Held};
use render::style;
use render::{Device, Surface};
use std::cell::RefCell;
use std::os::windows::io::AsRawHandle;
use std::process::Command;
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, Instant};
use ui::ink::Ink;
use ui::point;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::Com::IDataObject;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Ole::*;
use windows::Win32::System::Threading::{GetCurrentProcess, GetProcessTimes, INFINITE};
use windows::Win32::UI::HiDpi::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows_core::{HSTRING, Result, w};

const MIN: (f32, f32) = (720.0, 460.0);
const WM_MOUSELEAVE: u32 = 0x02A3;
const CARET: usize = 1;
/// "5 min ago" goes on.
const MINUTE: usize = 2;
/// Nothing has moved for a while: memory that is quick to fill again is given back.
const QUIET: usize = 3;

/// The files of a folder in the order it is shown in.
pub fn ordered(folder: &str, by: usize, down: bool) -> Vec<String> {
    let mut rows = folder::list(folder, false).unwrap_or_default();
    rows.retain(|r| !r.dir);
    folder::sort(&mut rows, by, down, false);
    rows.into_iter().map(|r| r.path().to_string()).collect()
}

/// Opens a window of files: a folder, or `--select` and `--rename` with a file.
pub fn open(args: &[&str]) {
    standby::opens(&std::iter::once("--files").chain(args.iter().copied()).collect::<Vec<_>>());
}

/// What is held would be pinned to the sidebar, before the thing of this number.
pub const PIN: &str = "pin:";

pub fn pin(files: &[String], at: usize) {
    with(|w| {
        w.files.pin(files, at);
        w.again();
    });
}

struct Window {
    hwnd: HWND,
    files: Files,
    surface: Surface,
    forced: Option<bool>,
    last: Option<Instant>,
    /// What waits until nothing of this is borrowed.
    todo: Vec<Do>,
    titled: String,
    /// What lies in the folder was on show.
    full: bool,
}

thread_local! {
    /// The window that waits while files are picked for it.
    static OWNER: std::cell::Cell<HWND> = const { std::cell::Cell::new(HWND(std::ptr::null_mut())) };
    static BACK: std::cell::Cell<HWND> = const { std::cell::Cell::new(HWND(std::ptr::null_mut())) };
    /// What the window shows until it can draw itself, and what was done to it by then.
    static PICTURE: RefCell<Option<(Vec<u8>, (i32, i32))>> = const { RefCell::new(None) };
    static LATER: RefCell<Vec<(u32, WPARAM, LPARAM)>> = const { RefCell::new(Vec::new()) };
    static WINDOW: RefCell<Option<Window>> = const { RefCell::new(None) };
}

fn with<R>(f: impl FnOnce(&mut Window) -> R) -> Option<R> {
    WINDOW.with(|w| w.try_borrow_mut().ok()?.as_mut().map(f))
}

/// With MENISCUS_OPEN set to a file: how long after it was asked for (`--since` with a time, else the start of
/// this process) each step of opening was done. The window closes itself again: true.
fn mark(what: &'static str) -> bool {
    static TO: LazyLock<Option<std::ffi::OsString>> = LazyLock::new(|| std::env::var_os("MENISCUS_OPEN"));
    static ALL: Mutex<(u64, Vec<(&str, f64)>)> = Mutex::new((0, Vec::new()));
    let (Some(to), Ok(mut all)) = (TO.as_ref(), ALL.lock()) else { return false };
    let (mut began, mut rest) = (FILETIME::default(), [FILETIME::default(); 3]);
    // SAFETY: queries into locals.
    let now = unsafe {
        let [a, b, c] = &mut rest;
        let _ = GetProcessTimes(GetCurrentProcess(), &mut began, a, b, c);
        windows::Win32::System::SystemInformation::GetSystemTimePreciseAsFileTime()
    };
    let ticks = |t: FILETIME| u64::from(t.dwHighDateTime) << 32 | u64::from(t.dwLowDateTime);
    if let Some(told) = what.strip_prefix("since ").and_then(|t| t.parse().ok()) {
        all.0 = told;
        return false;
    }
    let from = if all.0 == 0 { ticks(began) } else { all.0 };
    all.1.push((what, ticks(now).saturating_sub(from) as f64 / 1e4));
    if what == OPEN {
        let _ = std::fs::write(to, all.1.iter().map(|(w, t)| format!("{t:.1} {w}\n")).collect::<String>());
    }
    what == OPEN
}

const OPEN: &str = "open";

/// Windows gives a drive as "C:\", whose last quote is then taken for a letter, and so is what follows.
fn drive(told: String) -> String {
    match told.trim_end().strip_suffix('"') {
        Some(d) => format!("{}\\", d.trim_end_matches('\\')),
        None => told,
    }
}

#[cfg(test)]
#[test]
fn a_drive_is_known_with_its_quote() {
    for (told, is) in [("C:\"", r"C:\"), ("C:\" ", r"C:\"), (r"C:\", r"C:\"), (r"C:\a b", r"C:\a b")] {
        assert_eq!(drive(told.into()), is);
    }
}

/// Which folder `args` ask for: it, the file to choose in it, whether that gets a new name, and the tabs of
/// last time.
struct Asked {
    path: String,
    marked: Option<String>,
    naming: bool,
    resumed: Option<(Vec<String>, usize)>,
}

fn after(args: &[String], name: &str) -> Option<String> {
    args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).cloned()
}

fn asked(args: &[String], conf: &config::Config) -> Asked {
    let marked = after(args, "--select").or_else(|| after(args, "--rename"));
    let naming = args.iter().any(|a| a == "--rename");
    let folder = marked.as_ref().and_then(|p| Some(std::path::Path::new(p).parent()?.to_string_lossy().into_owned()));
    let asked = after(args, "--files").filter(|a| !a.starts_with("--"));
    let asked = asked.map(drive);
    let folder = folder.or_else(|| asked.filter(|a| a == bin::BIN || std::path::Path::new(a).is_dir() || zip::inside::split(a).is_some()));
    let opens = |p: &str| p == folder::HOME || p == bin::BIN || std::path::Path::new(p).is_dir() || zip::inside::split(p).is_some();
    // Only the first window goes on where the last one stopped.
    let resumed = (conf.resume && folder.is_none() && shown() == 0).then(|| views::last(opens)).flatten();
    let path = folder.or_else(|| resumed.as_ref().map(|(all, now)| all[*now].clone())).unwrap_or_else(|| Files::start(conf.first));
    Asked { path, marked, naming, resumed }
}

/// The drives, asked on a thread of their own: one that sleeps takes seconds to answer.
fn drives_soon() -> std::sync::mpsc::Receiver<Vec<folder::Drive>> {
    let (send, get) = std::sync::mpsc::channel();
    std::thread::spawn(move || send.send(folder::drives()));
    get
}

/// Those that answered by now or do in a moment. The page asks as well, and shows them whenever they come.
fn those(drives: &std::sync::mpsc::Receiver<Vec<folder::Drive>>) -> Vec<folder::Drive> {
    drives.recv_timeout(Duration::from_millis(10)).unwrap_or_default()
}

/// How many windows of files are on the screen or in the dock.
fn shown() -> usize {
    let (mut n, mut after) = (0, None);
    // SAFETY: lookups by class and a plain query.
    unsafe {
        while let Ok(h) = FindWindowExW(None, after, w!("meniscus.Files"), None) {
            n += usize::from(IsWindowVisible(h).as_bool());
            after = Some(h);
        }
    }
    n
}

/// Where a new window goes on the screen the pointer is on, each a little beside the last one.
fn place(screen: RECT, scale: f32, (w, h): (i32, i32)) -> (i32, i32) {
    let step = (shown() % 6) as i32 * (30.0 * scale) as i32;
    (screen.left + (screen.right - screen.left - w) / 2 + step, screen.top + (screen.bottom - screen.top - h) * 2 / 5 + step)
}

/// A window of files, not shown yet.
fn window(how: WINDOW_EX_STYLE, (x, y): (i32, i32), (w, h): (i32, i32)) -> Result<HWND> {
    // SAFETY: the class and a window of this thread.
    unsafe {
        let instance = GetModuleHandleW(None)?;
        let class = WNDCLASSW {
            lpfnWndProc: Some(proc),
            hInstance: instance.into(),
            lpszClassName: w!("meniscus.Files"),
            hCursor: LoadCursorW(None, IDC_ARROW)?,
            ..Default::default()
        };
        RegisterClassW(&class);
        // A frame that is never drawn: with it Windows animates how it opens, shrinks and closes.
        CreateWindowExW(how, class.lpszClassName, w!("Files"), WS_OVERLAPPEDWINDOW, x, y, w, h, None, None, Some(instance.into()), None)
    }
}

/// Whether it has the frame that is never drawn.
fn framed(hwnd: HWND, on: bool) {
    // SAFETY: the style of our own window.
    unsafe {
        let frame = (WS_CAPTION.0 | WS_THICKFRAME.0) as isize;
        let is = GetWindowLongPtrW(hwnd, GWL_STYLE) & !frame;
        SetWindowLongPtrW(hwnd, GWL_STYLE, if on { is | frame } else { is });
        let _ = SetWindowPos(hwnd, None, 0, 0, 0, 0, SWP_FRAMECHANGED | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE);
    }
}

pub fn run(forced: Option<bool>, args: &[String]) -> Result<()> {
    // From another program, as the shell: forward immediately before DPI/font/smooth setup.
    if !args.iter().any(|a| a == standby::READY || a == "--since") {
        let whole: Vec<String> = args
            .iter()
            .map(|a| {
                if a.starts_with("--") || std::path::Path::new(a).is_absolute() {
                    a.clone()
                } else if std::path::Path::new(a).exists() {
                    std::path::absolute(a).map_or_else(|_| a.clone(), |p| p.to_string_lossy().into_owned())
                } else {
                    a.clone()
                }
            })
            .collect();
        if host::hand(&whole) || standby::hand(&whole) {
            return Ok(());
        }
    }
    crate::boot::smooth();
    // SAFETY: before anything of this process asks for sizes.
    let _ = unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
    if args.iter().any(|a| a == standby::READY) {
        let done = standby::run(forced);
        host::finish();
        return done;
    }
    if let Some(t) = after(args, "--since") {
        mark(Box::leak(format!("since {t}").into_boxed_str()));
    }
    mark("run");
    let done = fresh(forced, args);
    host::finish();
    done
}

/// A window with nothing made ready for it but, maybe, this process.
fn fresh(forced: Option<bool>, args: &[String]) -> Result<()> {
    let conf = config::Config::load();
    let Asked { path, marked, naming, resumed } = asked(args, &conf);
    // While the window is made, the folder is read, the fonts are loaded and the card's driver, which takes
    // longest.
    let mut ahead = folder::ahead(&path);
    let dev = std::thread::spawn(Device::new);
    let drives = drives_soon();
    // Its first picture is made by the processor meanwhile.
    let (screen, scale) = crate::float::monitor();
    let (w, h) = ((1080.0 * scale) as i32, (690.0 * scale) as i32);
    let key = first::Key::of(&path, (w as u32, h as u32), scale, forced.unwrap_or_else(style::dark), &conf);
    // It is laid out from the left only: a mirrored window waits for the real one.
    let quick = (zip::inside::split(&path).is_none() && resumed.is_none() && !ui::say::from_the_right()).then(|| {
        let (send, get) = std::sync::mpsc::channel();
        let read = std::mem::replace(&mut ahead, get);
        let (key, conf, whole) = (key.clone(), config::Config::load(), marked.is_none());
        let (show, pictures) = std::sync::mpsc::channel::<(Vec<u8>, bool)>();
        // SAFETY: a number.
        let window = unsafe { windows::Win32::System::Threading::GetCurrentThreadId() };
        std::thread::spawn(move || {
            let since = Instant::now();
            // What needs no folder is made while that is read.
            let mut ready = first::ready(&key, &conf);
            mark("frame there");
            let mut rows = read.recv_timeout(Duration::from_millis(55).saturating_sub(since.elapsed())).ok();
            if rows.is_none() {
                // The window comes without them, and they follow as soon as they are read.
                if let Some(all) = ready.take().and_then(|r| first::frame(r, &key, &conf, None)) {
                    let _ = show.send((all, false));
                    ready = first::ready(&key, &conf);
                }
                rows = read.recv().ok();
            }
            let list = rows.as_ref().filter(|_| whole).and_then(|r| r.0.as_ref().ok());
            if let Some(all) = ready.and_then(|r| first::frame(r, &key, &conf, list.map(Vec::as_slice))) {
                let _ = show.send((all, list.is_some()));
                // SAFETY: wakes that thread, which may be gone.
                let _ = unsafe { PostThreadMessageW(window, WM_NULL, WPARAM(0), LPARAM(0)) };
            }
            if let Some(rows) = rows {
                let _ = send.send(rows);
            }
        });
        pictures
    });
    if quick.is_none() {
        std::thread::spawn(ui::paint::warm);
    }
    // SAFETY: one window of this thread, its class, and its message loop.
    unsafe {
        OleInitialize(None)?;
        let how = if quick.is_some() { WS_EX_LAYERED } else { WS_EX_NOREDIRECTIONBITMAP | WS_EX_LAYERED };
        let hwnd = window(how, place(screen, scale, (w, h)), (w, h))?;
        crate::frame::dress(hwnd, forced.unwrap_or_else(style::dark));
        let _ = SetWindowPos(hwnd, None, 0, 0, 0, 0, SWP_FRAMECHANGED | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE);
        mark("window");
        // Windows would paint its old frame and title over the picture while the window fades in.
        let bare = quick.is_some() && crate::appear::fades();
        if bare {
            framed(hwnd, false);
        }
        // Only where a picture is there to come: without one it opens with its first frame.
        let shown = quick.is_some() && key.kept(&conf) && crate::appear::open_unseen(hwnd);
        mark("unseen");
        let picture = quick.as_ref().and_then(|q| q.recv().ok());
        let mut there = picture.as_ref().map(|p| p.1);
        if let Some((all, _)) = picture {
            PICTURE.set(Some((all, (w, h))));
            mark("picture");
            if shown {
                let _ = InvalidateRect(Some(hwnd), None, false);
                let _ = UpdateWindow(hwnd);
            }
            crate::appear::open_alone(hwnd);
            let _ = UpdateWindow(hwnd);
            mark("picture shown");
            let _ = SetForegroundWindow(hwnd);
            // The window lives while the driver loads.
            let mut msg = MSG::default();
            while !dev.is_finished() {
                MsgWaitForMultipleObjects(Some(&[HANDLE(dev.as_raw_handle())]), false, INFINITE, QS_ALLINPUT);
                while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                    if msg.message == WM_QUIT {
                        OleUninitialize();
                        return Ok(());
                    }
                    let _ = TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
                if let Some((all, rows)) = quick.as_ref().and_then(|q| q.try_recv().ok()) {
                    PICTURE.set(Some((all, (w, h))));
                    there = Some(rows);
                    let _ = InvalidateRect(Some(hwnd), None, false);
                    let _ = UpdateWindow(hwnd);
                    mark("names in it");
                }
            }
        }
        let dev = dev.join().unwrap_or_else(|_| Device::new())?;
        mark("device");
        // It may have been made larger already.
        let mut inner = RECT::default();
        let _ = GetClientRect(hwnd, &mut inner);
        let size = (inner.right.max(1) as u32, inner.bottom.max(1) as u32);
        let surface = crate::frame::surface(&dev, hwnd, size, forced.unwrap_or_else(style::dark))?;
        let mut files = Files::new(&dev, size, scale, forced.unwrap_or_else(style::dark), hwnd.0 as isize, &path, marked, ahead)?;
        // What was seen stays as it is: nothing grows or fades in again.
        files.ui.still = there.is_some() || !style::motion();
        files.there = there == Some(true);
        files.drives = those(&drives);
        files.maximized = IsZoomed(hwnd).as_bool();
        files.name_when_there(naming);
        if let Some((all, now)) = resumed {
            files.beside(all, now);
        }
        if let Some(ratio) = views::split().filter(|_| self::shown() == 0) {
            files.restore_split(ratio);
        }
        WINDOW.with(|slot| *slot.borrow_mut() = Some(Window { hwnd, files, surface, forced, last: None, todo: Vec::new(), titled: String::new(), full: false }));
        crate::drop::accept(hwnd, held_over);
        mark("page");
        with(Window::draw);
        mark("first frame");
        // The page lies over it from here on.
        if bare {
            framed(hwnd, true);
        }
        if there.is_none() {
            crate::appear::open(hwnd);
        }
        PICTURE.take();
        SetTimer(Some(hwnd), MINUTE, 60_000, None);
        for (msg, w, l) in LATER.take() {
            let _ = PostMessageW(Some(hwnd), msg, w, l);
        }
        if mark(OPEN) {
            let _ = PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0));
        }
        if there.is_none() {
            let _ = SetForegroundWindow(hwnd);
        }
        live(&dev, &key, &path, &conf);
        OleUninitialize();
    }
    Ok(())
}

/// The one that waited is taken: the dock is asked to have the next one made ready.
fn another() {
    // SAFETY: a lookup by class and a post without pointers.
    unsafe {
        if let Ok(dock) = FindWindowW(w!("meniscus.Dock"), None) {
            let _ = PostMessageW(Some(dock), crate::window::WM_SPARE, WPARAM(0), LPARAM(0));
        }
    }
}

/// What a window of files does once it is up: it asks for the next one to be made ready, and takes messages
/// until it is closed.
fn live(dev: &Device, key: &first::Key, path: &str, conf: &config::Config) {
    let _seat = host::sit();
    another();
    // SAFETY: the message loop of this thread.
    unsafe {
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        let window = WINDOW.with(|slot| slot.borrow_mut().take());
        // Nobody waits any more: what the next window shows first is kept.
        if let Some(w) = window {
            first::learn(w.files.learned.clone());
        }
        // Of each kind of page, so that only the first window of a new version has none.
        for at in [path, folder::HOME, "C:\\"] {
            let key = first::Key::of(at, key.size, key.scale, key.dark, conf);
            if zip::inside::split(at).is_none() && !key.kept(conf) && let Ok(plate) = Files::plate(dev, &key) {
                first::keep(&key, &plate);
            }
        }
    }
}

/// The one that waited is told a folder.
fn wake(forced: Option<bool>, made: standby::Made, args: &[String], show: bool) -> Result<()> {
    let standby::Made { hwnd, dev, surface, drives: cached_drives } = made;
    let conf = config::Config::load();
    style::refresh();
    let Asked { path, marked, naming, resumed } = asked(args, &conf);
    let ahead = folder::ahead(&path);
    let drives = cached_drives.is_empty().then(drives_soon);
    let (screen, scale) = crate::float::monitor();
    let (w, h) = ((1080.0 * scale) as i32, (690.0 * scale) as i32);
    let dark = forced.unwrap_or_else(style::dark);
    let key = first::Key::of(&path, (w as u32, h as u32), scale, dark, &conf);
    let (x, y) = place(screen, scale, (w, h));
    // SAFETY: our own window, on its own thread.
    unsafe {
        crate::frame::dress(hwnd, dark);
        let _ = SetWindowPos(hwnd, None, x, y, w, h, SWP_FRAMECHANGED | SWP_NOZORDER | SWP_NOACTIVATE);
        let mut inner = RECT::default();
        let _ = GetClientRect(hwnd, &mut inner);
        let size = (inner.right.max(1) as u32, inner.bottom.max(1) as u32);
        surface.resize(size.0, size.1)?;
        crate::frame::rim(&surface, hwnd, dark);
        let mut files = Files::new(&dev, size, scale, dark, hwnd.0 as isize, &path, marked, ahead)?;
        files.ui.still = !style::motion();
        // Rows that are there already come with the window: they would fade in twice.
        files.there = files.filled();
        files.drives = if cached_drives.is_empty() { drives.as_ref().map_or_else(Vec::new, those) } else { cached_drives };
        files.name_when_there(naming);
        if let Some((all, now)) = resumed {
            files.beside(all, now);
        }
        if let Some(ratio) = views::split().filter(|_| self::shown() == 0) {
            files.restore_split(ratio);
        }
        WINDOW.with(|slot| *slot.borrow_mut() = Some(Window { hwnd, files, surface, forced, last: None, todo: Vec::new(), titled: String::new(), full: false }));
        crate::drop::accept(hwnd, held_over);
        with(Window::draw);
        // A measurement ends here, with nothing on the screen.
        if !show {
            return Ok(());
        }
        crate::appear::open(hwnd);
        SetTimer(Some(hwnd), MINUTE, 60_000, None);
        let _ = SetForegroundWindow(hwnd);
    }
    live(&dev, &key, &path, &conf);
    // SAFETY: as it was begun.
    unsafe { OleUninitialize() };
    Ok(())
}

/// The window another program picks its files in. What it asks for comes in here, what was picked goes out:
/// see `page::wish`. With MENISCUS_ANSWER set to a name nothing is shown, and that name is picked; `?yes`
/// after it says yes to the question whether to replace it, and `|id=value` sets a control of the program's.
pub fn pick(forced: Option<bool>) -> Result<()> {
    use std::io::{BufRead, Write};
    // SAFETY: before anything of this process asks for sizes.
    let _ = unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
    let mut lines = std::io::BufReader::new(std::io::stdin()).lines().map_while(std::result::Result::ok);
    let ask = Ask::read(&mut lines);
    // The other side knows now that its own window is not needed.
    let mut out = std::io::stdout();
    if writeln!(out, "here").and_then(|()| out.flush()).is_err() {
        return Ok(());
    }
    let conf = config::Config::load();
    let path = ask.start(conf.first);
    let ahead = folder::ahead(&path);
    let dark = forced.unwrap_or_else(style::dark);
    if let Some(name) = std::env::var_os("MENISCUS_ANSWER") {
        let mut files = Files::new(&Device::new()?, (1080, 690), 1.0, dark, 0, &path, None, ahead)?;
        let mut ask = ask;
        let name = name.to_string_lossy();
        let (name, set) = name.split_once('|').unwrap_or((&name, ""));
        let (name, yes) = name.strip_suffix("?yes").map_or((name, false), |n| (n, true));
        ask.name = name.into();
        files.wishes(ask);
        files.choose_controls(set);
        for _ in 0..20 {
            files.ready();
            files.frame(1.0 / 60.0)?;
            std::thread::sleep(Duration::from_millis(5));
        }
        files.accept();
        if yes {
            files.replace();
        }
        if files.wish.as_ref().is_some_and(|w| w.waits) {
            let _ = lines.next();
        }
        called_off();
        return Ok(());
    }
    let dev = std::thread::spawn(Device::new);
    let drives = drives_soon();
    std::thread::spawn(ui::paint::warm);
    // SAFETY: one window of this thread, its class, and its message loop.
    unsafe {
        OleInitialize(None)?;
        let instance = GetModuleHandleW(None)?;
        let class = WNDCLASSW { lpfnWndProc: Some(proc), hInstance: instance.into(), lpszClassName: w!("meniscus.Pick"), hCursor: LoadCursorW(None, IDC_ARROW)?, ..Default::default() };
        RegisterClassW(&class);
        let owner = HWND(ask.owner as _);
        let owner = Some(owner).filter(|o| !o.is_invalid() && IsWindow(Some(*o)).as_bool());
        // In the middle of the window it is for, on its screen.
        let mut over = RECT::default();
        let at = owner.filter(|o| !IsIconic(*o).as_bool() && GetWindowRect(*o, &mut over).is_ok());
        let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
        let screen = at.map_or_else(|| crate::float::monitor().0, |o| {
            let _ = GetMonitorInfoW(MonitorFromWindow(o, MONITOR_DEFAULTTONEAREST), &mut info);
            info.rcWork
        });
        let over = if at.is_some() { over } else { screen };
        let middle = POINT { x: (over.left + over.right) / 2, y: (over.top + over.bottom) / 2 };
        let (mut dx, mut dy) = (96, 96);
        let _ = GetDpiForMonitor(MonitorFromPoint(middle, MONITOR_DEFAULTTONEAREST), MDT_EFFECTIVE_DPI, &mut dx, &mut dy);
        let scale = dx.max(96) as f32 / 96.0;
        let (w, h) = (((980.0 * scale) as i32).min(screen.right - screen.left), ((640.0 * scale) as i32).min(screen.bottom - screen.top));
        let x = (middle.x - w / 2).clamp(screen.left, screen.right - w);
        let y = (middle.y - h / 2).clamp(screen.top, screen.bottom - h);
        // This modal lives in a different process. Let desktop clients target it independently
        // while retaining the owner for stacking, minimization and focus restoration.
        let how = WS_EX_NOREDIRECTIONBITMAP | WS_EX_LAYERED | WS_EX_APPWINDOW;
        let hwnd = CreateWindowExW(how, class.lpszClassName, w!("Files"), WS_OVERLAPPEDWINDOW & !WS_MINIMIZEBOX, x, y, w, h, owner, None, Some(instance.into()), None)?;
        OWNER.set(owner.unwrap_or_default());
        BACK.set(HWND(ask.back as _));
        crate::frame::dress(hwnd, dark);
        let _ = SetWindowPos(hwnd, None, 0, 0, 0, 0, SWP_FRAMECHANGED | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE);
        let dev = dev.join().unwrap_or_else(|_| Device::new())?;
        let mut inner = RECT::default();
        let _ = GetClientRect(hwnd, &mut inner);
        let size = (inner.right.max(1) as u32, inner.bottom.max(1) as u32);
        let surface = crate::frame::surface(&dev, hwnd, size, dark)?;
        let mut files = Files::new(&dev, size, scale, dark, hwnd.0 as isize, &path, None, ahead)?;
        files.ui.still = !style::motion();
        files.there = files.filled();
        files.drives = those(&drives);
        files.wishes(ask);
        // What the program says to what it got; when it is gone, this goes too.
        let post = files.post();
        std::thread::spawn(move || {
            for line in lines {
                post.give(folder::Got::Told(line == "yes"));
            }
            post.give(folder::Got::Told(true));
        });
        WINDOW.with(|slot| *slot.borrow_mut() = Some(Window { hwnd, files, surface, forced, last: None, todo: Vec::new(), titled: String::new(), full: false }));
        crate::drop::accept(hwnd, held_over);
        with(Window::draw);
        crate::appear::open(hwnd);
        SetTimer(Some(hwnd), MINUTE, 60_000, None);
        let _ = SetForegroundWindow(hwnd);
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        WINDOW.with(|slot| slot.borrow_mut().take());
        OleUninitialize();
    }
    called_off();
    crate::fileops::finish();
    Ok(())
}

/// The end of a question nothing was taken for. Without this word the other side takes us to have
/// failed and shows Windows' own window.
fn called_off() {
    use std::io::Write;
    // Nobody listens any more if something was taken.
    let _ = writeln!(std::io::stdout(), "cancel");
}

/// Takes files along with the pointer, to wherever they are let go of.
pub fn drag(hwnd: HWND, files: &[String]) {
    // SAFETY: shell objects of this thread; the call returns when the button goes up.
    unsafe {
        let ids: Vec<*const Common::ITEMIDLIST> = files.iter().map(|f| ILCreateFromPathW(&HSTRING::from(f)).cast_const()).filter(|p| !p.is_null()).collect();
        if let Ok(all) = SHCreateShellItemArrayFromIDLists(&ids)
            && let Ok(data) = all.BindToHandler::<_, IDataObject>(None, &BHID_DataObject)
        {
            let _ = SHDoDragDrop(Some(hwnd), &data, None, DROPEFFECT_COPY | DROPEFFECT_MOVE | DROPEFFECT_LINK);
        }
        ids.iter().for_each(|p| ILFree(Some(*p)));
    }
}

fn held_over(_: HWND, at: Option<POINT>, files: &[String]) -> Option<String> {
    with(|w| {
        let s = w.files.ui.board.scale;
        let into = at.and_then(|p| w.files.drag_over(point(w.files.ui.across(p.x as f32 / s), p.y as f32 / s), files));
        if at.is_none() {
            w.files.drag_gone();
        }
        w.again();
        into
    })
    .flatten()
}

impl Window {
    fn again(&self) {
        // SAFETY: our own window.
        let _ = unsafe { InvalidateRect(Some(self.hwnd), None, false) };
    }

    fn draw(&mut self) {
        let now = Instant::now();
        let dt = self.last.map_or(1.0 / 120.0, |t| (now - t).as_secs_f32());
        let (moving, act) = self.files.frame(dt).unwrap_or_default();
        let _ = self.files.ui.board.show(&self.surface);
        if self.files.ui.menued.take() {
            menus::tell(self.hwnd);
        }
        if !self.full && self.files.filled() {
            self.full = true;
            mark("rows shown");
        }
        self.last = moving.then_some(now);
        crate::lean::drew(moving);
        crate::blink::next(self.hwnd, CARET);
        if !moving {
            host::at(self.hwnd, self.files.wish.is_none().then(|| self.files.path()));
            // SAFETY: a timer of our own window; each frame puts it off.
            unsafe { SetTimer(Some(self.hwnd), QUIET, 1500, None) };
        }
        if moving {
            self.again();
        }
        self.todo.extend(act);
        // SAFETY: our own window and its timer.
        unsafe {
            let title = self.files.title();
            if title != self.titled {
                let _ = SetWindowTextW(self.hwnd, &HSTRING::from(&title));
                self.titled = title;
            }
        }
        self.theme();
    }

    fn theme(&mut self) {
        let dark = self.forced.unwrap_or_else(style::dark);
        if self.files.ui.turn_to(Ink::page(dark)) {
            self.again();
        }
        crate::ground::lay(&self.files.ui);
        crate::frame::rim(&self.surface, self.hwnd, self.files.ui.dark());
        self.files.ui.still = !style::motion();
    }

    fn pointer(&mut self, lparam: LPARAM, down: Option<bool>) {
        let scale = self.files.ui.board.scale;
        let at = |v: isize| f32::from(v as i16) / scale;
        self.files.held = held();
        let to = Some(point(self.files.ui.across(at(lparam.0)), at(lparam.0 >> 16)));
        let felt = down.is_some() || self.last.is_some() || self.files.ui.pointer.menu || self.files.ui.stirs(to);
        let p = &mut self.files.ui.pointer;
        p.at = to;
        if let Some(down) = down {
            p.down = down;
            if down { p.pressed = true } else { p.released = true }
        }
        if felt {
            self.again();
        }
    }
}

fn held() -> Held {
    // SAFETY: plain queries.
    let down = |k: VIRTUAL_KEY| unsafe { GetKeyState(i32::from(k.0)) } < 0;
    // AltGr is told as Ctrl and Alt: it makes letters, and is no Ctrl.
    Held { ctrl: down(VK_CONTROL) && !down(VK_MENU), shift: down(VK_SHIFT) }
}

/// What a frame asked for, done with nothing borrowed.
fn settle(hwnd: HWND) {
    for act in with(|w| std::mem::take(&mut w.todo)).unwrap_or_default() {
        let command = match act {
            Do::Min => SC_MINIMIZE,
            // SAFETY: a plain query.
            Do::Max if unsafe { IsZoomed(hwnd) }.as_bool() => SC_RESTORE,
            Do::Max => SC_MAXIMIZE,
            Do::Close => {
                crate::frame::close(hwnd);
                continue;
            }
            Do::Ground(gn, path) => {
                worker::send(Job::Ground { gn, path, reply: hwnd.0 as isize });
                continue;
            }
            Do::Ask(gn, path) => {
                worker::send(Job::Item { gn, path, reply: hwnd.0 as isize });
                continue;
            }
            Do::Level(gn, menu, row, serial) => {
                worker::send(Job::Sub { gn, menu, index: row as u32, depth: serial + 2, row, reply: hwnd.0 as isize });
                continue;
            }
            Do::With(path) => {
                let gn = crate::opens::ask(&path, hwnd);
                with(|w| {
                    w.files.open_with(gn);
                    w.again();
                });
                continue;
            }
            Do::Command(gn, id) if crate::opens::run(gn, id) => continue,
            Do::Command(gn, id) => {
                let mut p = POINT::default();
                // SAFETY: a local output point.
                let _ = unsafe { GetCursorPos(&mut p) };
                worker::send(Job::ItemCommand { gn, id, owner: hwnd.0 as isize, at: (p.x, p.y) });
                continue;
            }
            Do::Drag(files) => {
                // SAFETY: our own capture, which the drag takes over.
                let _ = unsafe { ReleaseCapture() };
                drag(hwnd, &files);
                with(|w| {
                    let p = &mut w.files.ui.pointer;
                    (p.down, p.released) = (false, true);
                    w.files.landed();
                    w.again();
                });
                continue;
            }
        };
        // SAFETY: a post to our own window.
        let _ = unsafe { PostMessageW(Some(hwnd), WM_SYSCOMMAND, WPARAM(command as usize), LPARAM(0)) };
    }
}

/// The window files are picked for takes keys again and comes up before this one goes: else some other
/// window would. Before the closing is drawn, which keeps this one for a moment.
fn give_back(hwnd: HWND) {
    let (owner, back) = (OWNER.take(), BACK.take());
    // SAFETY: plain calls; a window that is gone is refused.
    unsafe {
        if !owner.is_invalid() {
            let _ = EnableWindow(owner, true);
        }
        if !back.is_invalid() && GetForegroundWindow() == hwnd {
            let mut id = 0;
            GetWindowThreadProcessId(back, Some(&mut id));
            let _ = AllowSetForegroundWindow(id);
            let _ = SetForegroundWindow(back);
        }
    }
}

extern "system" fn proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if msg == WM_GETOBJECT && let Some(result) = accessibility::object(hwnd, wparam, lparam) {
        return result;
    }
    if let Some(done) = standby::tells(hwnd, msg, lparam) {
        return done;
    }
    if msg == config::changed() && msg != 0 {
        if config::only_glass(wparam) {
            with(|w| w.again());
            return LRESULT(0);
        }
        style::refresh();
        with(|w| {
            w.files.again();
            w.theme();
            w.again();
        });
        return LRESULT(0);
    }
    if msg == worker::reply_msg() && msg != 0 {
        // SAFETY: the message owns this box.
        let reply = *unsafe { Box::from_raw(lparam.0 as *mut Reply) };
        with(|w| {
            match reply {
                Reply::Filled { gn, entries, .. } => w.files.more(gn, entries),
                Reply::Sub { gn, depth, entries, .. } if depth >= 2 => w.files.level(gn, depth - 2, entries),
                Reply::Sub { .. } => {}
            }
            w.again();
        });
        return LRESULT(0);
    }
    if msg == WM_CLOSE {
        give_back(hwnd);
    }
    if menus::dismiss(hwnd, msg, wparam, lparam) {
        with(|w| {
            w.files.left();
            w.again();
        });
        return LRESULT(0);
    }
    if crate::appear::tells(hwnd, msg, wparam) {
        return LRESULT(0);
    }
    if matches!(msg, WM_LBUTTONDOWN | WM_LBUTTONUP | WM_RBUTTONUP | WM_MBUTTONUP | WM_MOUSEWHEEL | WM_KEYDOWN | WM_CHAR) && PICTURE.with_borrow(Option::is_some) {
        LATER.with_borrow_mut(|l| l.push((msg, wparam, lparam)));
        return LRESULT(0);
    }
    // SAFETY: the usual calls of a window procedure on its own window.
    unsafe {
        match msg {
            WM_NCCALCSIZE if wparam.0 != 0 => {
                if IsZoomed(hwnd).as_bool() {
                    let p = &mut *(lparam.0 as *mut NCCALCSIZE_PARAMS);
                    let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
                    let _ = GetMonitorInfoW(MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST), &mut info);
                    p.rgrc[0] = info.rcWork;
                }
                return LRESULT(0);
            }
            WM_NCHITTEST => {
                let mut p = POINT { x: i32::from(lparam.0 as i16), y: i32::from((lparam.0 >> 16) as i16) };
                if !IsZoomed(hwnd).as_bool()
                    && let Some(edge) = edge(hwnd, p)
                {
                    return LRESULT(edge as isize);
                }
                let _ = ScreenToClient(hwnd, &mut p);
                let drags = with(|w| {
                    let s = w.files.ui.board.scale;
                    w.files.handle(w.files.ui.across(p.x as f32 / s), p.y as f32 / s)
                });
                return LRESULT(if drags == Some(true) { HTCAPTION } else { HTCLIENT } as isize);
            }
            // The bare part of the top, which moves the window: a click there is beside what is typed in.
            WM_NCLBUTTONDOWN => {
                with(|w| {
                    w.files.unfocus();
                    w.again();
                });
                return DefWindowProcW(hwnd, msg, wparam, lparam);
            }
            WM_NCACTIVATE => {
                with(|w| w.surface.awake(wparam.0 != 0));
                return crate::frame::activate(hwnd, wparam);
            }
            WM_ACTIVATE if wparam.0 & 0xffff == WA_INACTIVE as usize => {
                with(|w| {
                    w.files.high_unit = None;
                    w.files.left();
                    w.again();
                });
            }
            WM_GETMINMAXINFO => {
                let info = &mut *(lparam.0 as *mut MINMAXINFO);
                let s = GetDpiForWindow(hwnd).max(96) as f32 / 96.0;
                info.ptMinTrackSize = POINT { x: (MIN.0 * s) as i32, y: (MIN.1 * s) as i32 };
            }
            WM_PAINT => {
                let mut ps = PAINTSTRUCT::default();
                let dc = BeginPaint(hwnd, &mut ps);
                PICTURE.with_borrow(|p| {
                    if let Some((all, size)) = p {
                        ui::sketch::put(dc, all, *size);
                    }
                });
                let _ = EndPaint(hwnd, &ps);
                with(Window::draw);
                settle(hwnd);
            }
            WM_TIMER if wparam.0 == MINUTE && IsIconic(hwnd).as_bool() => {}
            WM_TIMER if wparam.0 == QUIET => {
                let _ = KillTimer(Some(hwnd), QUIET);
                // What another window draws with right now stays.
                if !crate::lean::still() {
                    SetTimer(Some(hwnd), QUIET, 1500, None);
                    return LRESULT(0);
                }
                with(|w| {
                    if w.last.is_none() {
                        w.files.ui.rest();
                    }
                });
            }
            WM_TIMER => drop(with(|w| w.again())),
            folder::READY => {
                with(|w| {
                    w.files.ready();
                    w.again();
                });
            }
            folder::CHANGED => drop(with(|w| w.files.changed())),
            WM_DEVICECHANGE if matches!(wparam.0 as u32, 0x8000 | 0x8004) => {
                with(|w| {
                    w.files.devices_changed();
                    w.again();
                });
            }
            WM_SIZE if wparam.0 != SIZE_MINIMIZED as usize => {
                with(|w| {
                    let size = ((lparam.0 & 0xffff).max(1) as u32, (lparam.0 >> 16 & 0xffff).max(1) as u32);
                    let scale = GetDpiForWindow(hwnd).max(96) as f32 / 96.0;
                    w.files.maximized = wparam.0 == SIZE_MAXIMIZED as usize;
                    // As it is told when the window is shown first: that frame is there already.
                    if size == w.files.ui.board.size() && scale == w.files.ui.board.scale {
                        w.again();
                    } else if w.surface.resize(size.0, size.1).and_then(|()| w.files.ui.board.resize(size, scale)).is_ok() {
                        w.draw();
                    }
                });
            }
            WM_DPICHANGED => {
                let r = &*(lparam.0 as *const RECT);
                let _ = SetWindowPos(hwnd, None, r.left, r.top, r.right - r.left, r.bottom - r.top, SWP_NOZORDER | SWP_NOACTIVATE);
            }
            WM_SETTINGCHANGE => {
                style::refresh();
                with(|w| {
                    w.files.changed();
                    w.theme();
                    w.again();
                });
            }
            WM_MOUSEMOVE => {
                let mut track = TRACKMOUSEEVENT { cbSize: size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: hwnd, dwHoverTime: 0 };
                let _ = TrackMouseEvent(&mut track);
                with(|w| w.pointer(lparam, None));
            }
            WM_MOUSELEAVE => {
                with(|w| {
                    w.files.ui.pointer.at = None;
                    w.again();
                });
            }
            WM_LBUTTONDOWN => {
                SetCapture(hwnd);
                with(|w| w.pointer(lparam, Some(true)));
            }
            WM_LBUTTONUP => {
                let _ = ReleaseCapture();
                with(|w| w.pointer(lparam, Some(false)));
            }
            WM_RBUTTONUP => {
                with(|w| {
                    w.files.ui.pointer.menu = true;
                    w.pointer(lparam, None);
                });
            }
            WM_MBUTTONUP => {
                with(|w| {
                    w.pointer(lparam, None);
                    w.files.middle();
                    w.again();
                });
            }
            WM_XBUTTONUP => {
                with(|w| {
                    w.files.key(if wparam.0 >> 16 & 1 != 0 { VK_LEFT.0 } else { VK_RIGHT.0 }, true);
                    w.again();
                });
                return LRESULT(1);
            }
            WM_MOUSEWHEEL => {
                with(|w| {
                    w.files.wheel(f32::from((wparam.0 >> 16) as i16) / 120.0);
                    w.again();
                });
            }
            WM_KEYDOWN | WM_SYSKEYDOWN => {
                let alt = msg == WM_SYSKEYDOWN;
                if alt && !matches!(VIRTUAL_KEY(wparam.0 as u16), VK_LEFT | VK_RIGHT | VK_UP | VK_RETURN) {
                    return DefWindowProcW(hwnd, msg, wparam, lparam);
                }
                with(|w| {
                    w.files.held = held();
                    w.files.key(wparam.0 as u16, alt);
                    w.again();
                });
            }
            WM_CHAR => {
                with(|w| {
                    w.files.held = held();
                    if let Some(c) = crate::field::character(&mut w.files.high_unit, wparam.0 as u16) {
                        w.files.typed(c);
                    }
                    w.again();
                });
            }
            WM_DESTROY => {
                accessibility::disconnect(hwnd);
                crate::drop::refuse(hwnd);
                host::at(hwnd, None);
                if with(|w| w.files.wish.is_none()) == Some(true)
                    && let Some(((all, now), (split_on, ratio))) = with(|w| (w.files.tabs(), w.files.saved_split())) {
                    views::left(&all, now);
                    views::keep_split(split_on, ratio);
                }
                PostQuitMessage(0);
            }
            WM_ERASEBKGND => return LRESULT(1),
            _ => return DefWindowProcW(hwnd, msg, wparam, lparam),
        }
    }
    LRESULT(0)
}

/// The edge of the window the pointer is on.
pub fn edge(hwnd: HWND, p: POINT) -> Option<u32> {
    let mut r = RECT::default();
    // SAFETY: queries into locals.
    let edge = unsafe {
        let _ = GetWindowRect(hwnd, &mut r);
        GetDpiForWindow(hwnd) as i32 * 7 / 96
    };
    let side = |lo: i32, hi: i32, v: i32| if v < lo + edge { 0 } else if v >= hi - edge { 2 } else { 1 };
    match (side(r.top, r.bottom, p.y), side(r.left, r.right, p.x)) {
        (0, 0) => Some(HTTOPLEFT),
        (0, 1) => Some(HTTOP),
        (0, 2) => Some(HTTOPRIGHT),
        (1, 0) => Some(HTLEFT),
        (1, 2) => Some(HTRIGHT),
        (2, 0) => Some(HTBOTTOMLEFT),
        (2, 1) => Some(HTBOTTOM),
        (2, 2) => Some(HTBOTTOMRIGHT),
        _ => None,
    }
}

/// Home without a window, for pictures.
pub fn film(dev: &Device, size: (u32, u32), dark: bool) -> Result<Files> {
    film_of(dev, size, dark, folder::HOME)
}

pub fn film_of(dev: &Device, size: (u32, u32), dark: bool, at: &str) -> Result<Files> {
    Files::new(dev, size, 1.0, dark, 0, at, None, folder::ahead(at))
}

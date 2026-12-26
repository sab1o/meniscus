//! A window of files made ready before it is asked for: a process that has its libraries, the card's
//! driver, the fonts and a hidden window, and waits to be told a folder. It becomes any other window of
//! ours as well: Settings, Notepad, pictures, the task manager. Its memory is handed back while it
//! waits, and it does nothing until it is told something.

use super::*;
use std::os::windows::process::CommandExt;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use windows::Win32::System::DataExchange::COPYDATASTRUCT;
use windows::Win32::System::Memory::{CreateMemoryResourceNotification, LowMemoryResourceNotification};
use windows::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
use windows::Win32::System::Threading::{BELOW_NORMAL_PRIORITY_CLASS, NORMAL_PRIORITY_CLASS, SetPriorityClass, SetProcessWorkingSetSize};
use windows_core::PCWSTR;
use windows::Win32::System::ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS_EX2};

/// Set on the window of the one that waits.
const MARK: PCWSTR = w!("meniscus.ready");
/// The argument that starts it.
pub const READY: &str = "--ready";
/// With less of the memory free than this, in percent, none waits.
const ROOM: u32 = 15;
/// How long its making may go on behind it, in milliseconds.
const SETTLE: u32 = 2000;

thread_local! {
    /// Set while it waits: what it was told, once it was.
    static WAITS: RefCell<Option<Option<Vec<String>>>> = const { RefCell::new(None) };
}

/// Set once this process was the one that waited: it hands nothing on.
static BECAME: AtomicBool = AtomicBool::new(false);

fn find() -> Option<HWND> {
    let mut after = None;
    // SAFETY: lookups by class and of a property's presence.
    unsafe {
        while let Ok(h) = FindWindowExW(None, after, w!("meniscus.Files"), None) {
            if !GetPropW(h, MARK).is_invalid() {
                return Some(h);
            }
            after = Some(h);
        }
    }
    None
}

/// Has one of our windows opened, by the one that waits or by a new process.
pub fn opens(args: &[&str]) {
    let args: Vec<String> = args.iter().map(ToString::to_string).collect();
    if !hand(&args) {
        plain(&args);
    }
}

/// Has the one that waits open what `args` ask for. False when none took it.
pub fn hand(args: &[String]) -> bool {
    if BECAME.load(Relaxed) {
        return false;
    }
    let Some(to) = find() else { return false };
    let told: Vec<u16> = args.join("\0").encode_utf16().collect();
    let data = COPYDATASTRUCT { dwData: 1, cbData: (told.len() * 2) as u32, lpData: told.as_ptr().cast_mut().cast() };
    let mut took = 0;
    // SAFETY: a message with its data alive until it is answered.
    unsafe {
        let mut process = 0;
        GetWindowThreadProcessId(to, Some(&mut process));
        let _ = AllowSetForegroundWindow(process);
        SendMessageTimeoutW(to, WM_COPYDATA, WPARAM(0), LPARAM(&raw const data as isize), SMTO_ABORTIFHUNG, 300, Some(&mut took));
    }
    took == 1
}

fn room() -> bool {
    let mut m = MEMORYSTATUSEX { dwLength: size_of::<MEMORYSTATUSEX>() as u32, ..Default::default() };
    // SAFETY: fills a local of the size told.
    unsafe { GlobalMemoryStatusEx(&mut m) }.is_ok() && m.dwMemoryLoad <= 100 - ROOM
}

/// Starts one, unless one waits already or memory is short. Behind everything else until it is made.
pub fn start() {
    if find().is_none() && room() && let Ok(exe) = std::env::current_exe() {
        let _ = Command::new(exe).args(["--files", READY]).creation_flags(BELOW_NORMAL_PRIORITY_CLASS.0).spawn();
    }
}

/// Ends the one that waits.
pub fn end() {
    if let Some(h) = find() {
        // SAFETY: a post without pointers.
        let _ = unsafe { PostMessageW(Some(h), WM_CLOSE, WPARAM(0), LPARAM(0)) };
    }
}

/// What the window procedure leaves to this while it waits.
pub(super) fn tells(hwnd: HWND, msg: u32, lparam: LPARAM) -> Option<LRESULT> {
    if WAITS.with_borrow(Option::is_none) {
        return None;
    }
    match msg {
        WM_COPYDATA => {
            // SAFETY: the sender's data, alive while it waits for the answer.
            let told = unsafe {
                let data = &*(lparam.0 as *const COPYDATASTRUCT);
                String::from_utf16_lossy(std::slice::from_raw_parts(data.lpData as *const u16, data.cbData as usize / 2))
            };
            // SAFETY: a property of our own window.
            let _ = unsafe { RemovePropW(hwnd, MARK) };
            WAITS.set(Some(Some(told.split('\0').map(str::to_string).collect())));
            Some(LRESULT(1))
        }
        WM_CLOSE => {
            // SAFETY: our own window.
            let _ = unsafe { DestroyWindow(hwnd) };
            Some(LRESULT(0))
        }
        _ => None,
    }
}

/// Everything but the folder.
pub(super) struct Made {
    pub hwnd: HWND,
    pub dev: Device,
    pub surface: Surface,
}

pub(super) fn make(forced: Option<bool>) -> Result<Made> {
    crate::heaps::report("ready: start");
    let dev = Device::new()?;
    crate::heaps::report("ready: device");
    ui::paint::warm();
    crate::heaps::report("ready: letters");
    let (screen, scale) = crate::float::monitor();
    let (w, h) = ((1080.0 * scale) as i32, (690.0 * scale) as i32);
    let hwnd = window(WS_EX_NOREDIRECTIONBITMAP | WS_EX_LAYERED, (screen.left, screen.top), (w, h))?;
    let dark = forced.unwrap_or_else(style::dark);
    crate::frame::dress(hwnd, dark);
    crate::heaps::report("ready: window");
    let surface = Surface::on(&dev, hwnd, w as u32, h as u32, 2)?;
    crate::heaps::report("ready: buffers");
    // Drawn once and not shown: shaders, letters and the usual pictures are made by it.
    let ahead = folder::ahead(folder::HOME);
    let mut files = Files::new(&dev, (w as u32, h as u32), scale, dark, 0, folder::HOME, None, ahead)?;
    crate::heaps::report("ready: files");
    files.ready();
    files.frame(1.0 / 60.0)?;
    files.ui.board.show(&surface)?;
    crate::heaps::report("ready: drawn once");
    Ok(Made { hwnd, dev, surface })
}

/// Hands back what is quick to have again, the pictures of a window nobody sees among it.
pub(super) fn rest(made: &Made) {
    // What is opened gives it the size it needs.
    let _ = made.surface.resize(1, 1);
    made.dev.trim();
    // SAFETY: asks Windows to take the pages of this process until they are touched again.
    let _ = unsafe { SetProcessWorkingSetSize(GetCurrentProcess(), usize::MAX, usize::MAX) };
}

/// Waits until it is told what to open, then lives as any window of files does.
pub(super) fn run(forced: Option<bool>) -> Result<()> {
    if find().is_some() || !room() {
        return Ok(());
    }
    // SAFETY: COM of this thread, and its message loop.
    let (made, args) = unsafe {
        OleInitialize(None)?;
        WAITS.set(Some(None));
        let made = make(forced)?;
        let _ = SetPriorityClass(GetCurrentProcess(), NORMAL_PRIORITY_CLASS);
        let low = CreateMemoryResourceNotification(LowMemoryResourceNotification)?;
        SetPropW(made.hwnd, MARK, Some(HANDLE(1 as _)))?;
        let mut msg = MSG::default();
        // Once what its making set going is over, its memory is handed back.
        let mut settle = SETTLE;
        let args = loop {
            if let Some(args) = WAITS.with_borrow_mut(|w| w.as_mut().and_then(Option::take)) {
                break args;
            }
            // Sleeps until a message is there, or memory runs low.
            let woke = MsgWaitForMultipleObjects(Some(&[low]), false, settle, QS_ALLINPUT);
            if woke == WAIT_OBJECT_0 {
                return Ok(());
            }
            if woke == WAIT_TIMEOUT {
                rest(&made);
                settle = INFINITE;
            }
            while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                if msg.message == WM_QUIT {
                    return Ok(());
                }
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        };
        WAITS.set(None);
        let _ = CloseHandle(low);
        (made, args)
    };
    let again = args.clone();
    BECAME.store(true, Relaxed);
    let done = if args.first().is_some_and(|a| crate::OTHERS.contains(&a.as_str())) { become_other(forced, made, &args) } else { super::wake(forced, made, &args, true) };
    // What cannot be done here, after a graphics driver's update say, is done the usual way.
    if done.is_err() {
        plain(&again);
    }
    Ok(())
}

/// Another window of ours than one of files. The card's driver and the fonts stay for it.
fn become_other(forced: Option<bool>, made: Made, args: &[String]) -> Result<()> {
    let Made { hwnd, dev, surface } = made;
    // SAFETY: our own window, on its own thread, which nobody has seen; and the messages it leaves.
    unsafe {
        drop(surface);
        let _ = DestroyWindow(hwnd);
        let mut msg = MSG::default();
        while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {}
    }
    style::refresh();
    super::another();
    let done = crate::other(forced, args);
    drop(dev);
    done
}

/// A new process that does not look for one that waits.
fn plain(args: &[String]) {
    if let Ok(exe) = std::env::current_exe() {
        let _ = Command::new(exe).args(args).spawn();
    }
}

/// What `--shots .../start` with MENISCUS_STANDBY tells: what it costs to wait, and how long from being
/// told the folder to the first frame. Nothing is shown.
pub fn timed(path: &str, say: &mut dyn FnMut(String)) -> Result<()> {
    let used = || {
        let mut m = PROCESS_MEMORY_COUNTERS_EX2 { cb: size_of::<PROCESS_MEMORY_COUNTERS_EX2>() as u32, ..Default::default() };
        let mut t = [FILETIME::default(); 4];
        // SAFETY: queries into locals of the sizes told.
        unsafe {
            let _ = GetProcessMemoryInfo(GetCurrentProcess(), (&raw mut m).cast(), m.cb);
            let [a, b, c, d] = &mut t;
            let _ = GetProcessTimes(GetCurrentProcess(), a, b, c, d);
        }
        let cpu: u64 = t[2..].iter().map(|t| u64::from(t.dwHighDateTime) << 32 | u64::from(t.dwLowDateTime)).sum();
        (m.PrivateWorkingSetSize as f64 / 1048576.0, m.PrivateUsage as f64 / 1048576.0, cpu as f64 / 1e4)
    };
    // SAFETY: COM of this thread.
    unsafe { OleInitialize(None)? };
    let made = make(Some(true))?;
    std::thread::sleep(Duration::from_millis(u64::from(SETTLE)));
    rest(&made);
    std::thread::sleep(Duration::from_secs(1));
    rest(&made);
    crate::heaps::report("ready: rested");
    let was = used();
    say(format!("waiting: private working set {:.1} MB, commit {:.0} MB, {:.1} MB on the card", was.0, was.1, made.dev.holds().0 as f64 / 1048576.0));
    // MENISCUS_WAIT: how long it is left alone before it is told what to open.
    let wait = std::env::var("MENISCUS_WAIT").ok().and_then(|s| s.parse().ok()).unwrap_or(10);
    std::thread::sleep(Duration::from_secs(wait));
    let now = used();
    say(format!("after {wait} s: private working set {:.1} MB, processor {:.1} ms in them", now.0, now.2 - was.2));
    let args = ["--files".to_string(), path.to_string()];
    let t = Instant::now();
    super::wake(Some(true), made, &args, false)?;
    say(format!("told to first frame: {:.1} ms, private working set then {:.1} MB", t.elapsed().as_secs_f64() * 1000.0, used().0));
    Ok(())
}

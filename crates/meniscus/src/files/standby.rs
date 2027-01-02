//! A window of files made ready before it is asked for: a process that has its libraries, the fonts and a
//! hidden window, and waits to be told a folder. It becomes any other window of ours as well: Settings,
//! Notepad, pictures, the task manager. It does nothing until it is told something.
//!
//! The card's driver alone takes as much memory as nine such processes, 55 MB of an NVIDIA card's, so it is loaded
//! only once the dock says that something may be opened any moment ([`near`]), and a while after that this process
//! makes room for one without it: a driver never quite leaves the process it was loaded in. Told a folder before
//! the driver is there, it shows what a new window of files shows meanwhile (`first`).

use super::*;
use std::os::windows::process::CommandExt;
use std::os::windows::io::AsRawHandle;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};
use windows::Win32::System::DataExchange::COPYDATASTRUCT;
use windows::Win32::System::Memory::{CreateMemoryResourceNotification, LowMemoryResourceNotification};
use windows::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
use windows::Win32::System::Threading::{BELOW_NORMAL_PRIORITY_CLASS, NORMAL_PRIORITY_CLASS, SetPriorityClass, SetProcessWorkingSetSize};
use windows_core::PCWSTR;
use windows::Win32::System::ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS_EX2};

/// Set on the window of the one that waits.
#[cfg(not(test))]
const MARK: PCWSTR = w!("meniscus.ready");
#[cfg(test)]
const MARK: PCWSTR = w!("meniscus.tested");
/// The argument that starts it.
pub const READY: &str = "--ready";
/// With less of the memory free than this, in percent, none waits.
const ROOM: u32 = 15;
/// How long its making may go on behind it, in milliseconds.
const SETTLE: u32 = 2000;
/// How long it keeps the driver after the last likely folder open.
const KEEPS: Duration = Duration::from_secs(if cfg!(test) { 3 } else { 20 });
/// Something may be opened any moment.
const NEAR: u32 = WM_APP + 70;

thread_local! {
    /// Set while it waits: what it was told, once it was.
    static WAITS: RefCell<Option<Option<Vec<String>>>> = const { RefCell::new(None) };
    /// When somebody was near last.
    static CAME: std::cell::Cell<Option<Instant>> = const { std::cell::Cell::new(None) };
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
    if !host::here(&args) && !host::hand(&args) && !hand(&args) {
        plain(&args);
    }
}

/// Has the one that waits open what `args` ask for. False when none took it.
pub fn hand(args: &[String]) -> bool {
    if BECAME.load(Relaxed) {
        return false;
    }
    find().is_some_and(|to| tell(to, args))
}

/// Tells a window of another process of ours what to open. False when it did not take it.
pub(super) fn tell(to: HWND, args: &[String]) -> bool {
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

/// The pointer is over Files or a desktop item. May be said from any thread.
pub fn near() {
    static SAID: AtomicU32 = AtomicU32::new(0);
    // SAFETY: a number.
    let now = unsafe { windows::Win32::System::SystemInformation::GetTickCount() };
    let last = SAID.load(Relaxed);
    if last != 0 && now.wrapping_sub(last) < 2000 {
        return;
    }
    SAID.store(now.max(1), Relaxed);
    crate::helper::soon(|| {
        if let Some(h) = find() {
            // SAFETY: a post without pointers.
            let _ = unsafe { PostMessageW(Some(h), NEAR, WPARAM(0), LPARAM(0)) };
        }
    });
}

/// Ends the one that waits.
pub fn end() {
    if let Some(h) = find() {
        // SAFETY: a post without pointers.
        let _ = unsafe { PostMessageW(Some(h), WM_CLOSE, WPARAM(0), LPARAM(0)) };
    }
}

/// The arguments in a message of [`tell`].
pub(super) fn told(data: &COPYDATASTRUCT) -> Vec<String> {
    if data.lpData.is_null() {
        return Vec::new();
    }
    // SAFETY: Windows brought the bytes over, as many as it says.
    let units = unsafe { std::slice::from_raw_parts(data.lpData as *const u16, data.cbData as usize / 2) };
    String::from_utf16_lossy(units).split('\0').map(str::to_string).collect()
}

/// What the window procedure leaves to this while it waits.
pub(super) fn tells(hwnd: HWND, msg: u32, lparam: LPARAM) -> Option<LRESULT> {
    if WAITS.with_borrow(Option::is_none) {
        return None;
    }
    match msg {
        WM_COPYDATA => {
            // SAFETY: the sender's data, alive while it waits for the answer.
            let args = told(unsafe { &*(lparam.0 as *const COPYDATASTRUCT) });
            // SAFETY: a property of our own window.
            let _ = unsafe { RemovePropW(hwnd, MARK) };
            WAITS.set(Some(Some(args)));
            Some(LRESULT(1))
        }
        NEAR => {
            CAME.set(Some(Instant::now()));
            Some(LRESULT(0))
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
    pub drives: Vec<folder::Drive>,
}

/// What takes no driver.
fn lean(forced: Option<bool>) -> Result<HWND> {
    crate::heaps::report("ready: start");
    ui::paint::warm();
    crate::heaps::report("ready: letters");
    let (screen, scale) = crate::float::monitor();
    let (w, h) = ((1080.0 * scale) as i32, (690.0 * scale) as i32);
    let hwnd = window(WS_EX_NOREDIRECTIONBITMAP | WS_EX_LAYERED, (screen.left, screen.top), (w, h))?;
    crate::frame::dress(hwnd, forced.unwrap_or_else(style::dark));
    crate::heaps::report("ready: window");
    Ok(hwnd)
}

/// The rest, with the driver.
fn make(hwnd: HWND, dev: Device, forced: Option<bool>) -> Result<Made> {
    let scale = crate::float::monitor().1;
    let (w, h) = ((1080.0 * scale) as i32, (690.0 * scale) as i32);
    let dark = forced.unwrap_or_else(style::dark);
    let surface = Surface::window(&dev, hwnd, w as u32, h as u32)?;
    crate::heaps::report("ready: buffers");
    // Drawn once and not shown: shaders, letters and the usual pictures are made by it.
    let ahead = folder::ahead(folder::HOME);
    let drives = folder::drives();
    let mut files = Files::new(&dev, (w as u32, h as u32), scale, dark, 0, folder::HOME, None, ahead)?;
    crate::heaps::report("ready: files");
    files.ready();
    files.frame(1.0 / 60.0)?;
    files.ui.board.show(&surface)?;
    crate::heaps::report("ready: drawn once");
    Ok(Made { hwnd, dev, surface, drives })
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
pub(crate) fn run(forced: Option<bool>) -> Result<()> {
    if find().is_some() || !room() {
        return Ok(());
    }
    // SAFETY: COM of this thread, and its message loop.
    let (hwnd, made, args) = unsafe {
        OleInitialize(None)?;
        WAITS.set(Some(None));
        let hwnd = lean(forced)?;
        let _ = SetPriorityClass(GetCurrentProcess(), NORMAL_PRIORITY_CLASS);
        let low = CreateMemoryResourceNotification(LowMemoryResourceNotification)?;
        SetPropW(hwnd, MARK, Some(HANDLE(1 as _)))?;
        let mut msg = MSG::default();
        let mut made: Option<Made> = None;
        // The driver, on its way.
        let mut comes: Option<std::thread::JoinHandle<Result<Device>>> = None;
        // Once what its making set going is over, its memory is handed back.
        let mut settles = true;
        let args = loop {
            if let Some(args) = WAITS.with_borrow_mut(|w| w.as_mut().and_then(Option::take)) {
                break args;
            }
            if let Some(dev) = comes.take_if(|c| c.is_finished()) {
                // Where it cannot be had now, it is tried again when it is needed.
                made = dev.join().ok().and_then(std::result::Result::ok).and_then(|dev| make(hwnd, dev, forced).ok());
                if made.is_none() {
                    CAME.set(None);
                }
                settles = true;
                continue;
            }
            let came = CAME.get().map(|c| c.elapsed());
            if made.is_none() && comes.is_none() && came.is_some_and(|c| c < KEEPS) {
                comes = Some(std::thread::spawn(Device::new));
            }
            // Nobody came for so long: the next one waits without a driver.
            if !settles && made.is_some() && came.is_none_or(|c| c >= KEEPS) {
                let _ = RemovePropW(hwnd, MARK);
                if !cfg!(test) && FindWindowW(w!("meniscus.Dock"), None).is_ok() {
                    start();
                }
                return Ok(());
            }
            let left = match (settles, &made) {
                (true, _) => SETTLE,
                (_, Some(_)) => KEEPS.saturating_sub(came.unwrap_or_default()).as_millis() as u32 + 10,
                _ => INFINITE,
            };
            // Sleeps until a message is there, the driver is, or memory runs low.
            let both = [low, comes.as_ref().map_or(low, |c| HANDLE(c.as_raw_handle()))];
            let woke = MsgWaitForMultipleObjects(Some(&both[..if comes.is_some() { 2 } else { 1 }]), false, left, QS_ALLINPUT);
            if woke == WAIT_OBJECT_0 {
                return Ok(());
            }
            if woke == WAIT_TIMEOUT && settles {
                match &made {
                    Some(made) => rest(made),
                    None => crate::lean::shed(),
                }
                settles = false;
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
        (hwnd, made, args)
    };
    let again = args.clone();
    BECAME.store(true, Relaxed);
    let other = args.first().is_some_and(|a| crate::OTHERS.contains(&a.as_str()));
    let done = match made {
        Some(made) if !other => super::wake(forced, made, &args, true),
        _ => {
            let (dev, surface) = made.map(|m| (m.dev, m.surface)).unzip();
            leave(hwnd, surface);
            if other { become_other(forced, &args, dev) } else { drop(dev); super::fresh(forced, &args) }
        }
    };
    // What cannot be done here, after a graphics driver's update say, is done the usual way.
    if done.is_err() {
        plain(&again);
    }
    Ok(())
}

/// The window that waited goes, and what is opened has its own.
fn leave(hwnd: HWND, surface: Option<Surface>) {
    // SAFETY: our own window, on its own thread, which nobody has seen; and the messages it leaves.
    unsafe {
        drop(surface);
        let _ = DestroyWindow(hwnd);
        let mut msg = MSG::default();
        while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {}
    }
    style::refresh();
}

/// Another window of ours than one of files. It draws with the driver that is loaded already: a second one would take 3 to 5 MB.
fn become_other(forced: Option<bool>, args: &[String], dev: Option<Device>) -> Result<()> {
    super::another();
    crate::other(forced, args, dev)
}

/// A new process that does not look for one that waits.
pub(super) fn plain(args: &[String]) {
    if let Ok(exe) = std::env::current_exe() {
        let _ = Command::new(exe).args(args).spawn();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Waits without the driver, has it once somebody was near, and goes when nobody came again.
    #[test]
    fn the_driver_is_there_only_while_somebody_is_near() {
        let waits = std::thread::spawn(|| run(Some(true)).is_ok());
        let until = |what: &str, yes: &dyn Fn() -> bool| {
            let t = Instant::now();
            while !yes() {
                assert!(t.elapsed() < Duration::from_secs(20), "{what}");
                std::thread::sleep(Duration::from_millis(5));
            }
            t.elapsed()
        };
        // Without room in the memory none waits, and there is nothing to see.
        until("it waits", &|| find().is_some() || waits.is_finished());
        if waits.is_finished() {
            return;
        }
        let before = crate::lean::commits() >> 20;
        near();
        let gone = until("it goes again", &|| waits.is_finished());
        assert!(waits.join().unwrap());
        assert!(gone >= KEEPS, "too soon: {gone:?}");
        assert!(find().is_none());
        println!("{before} MB before, {} with the driver, gone after {gone:.1?}", crate::lean::commits() >> 20);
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
    let hwnd = lean(Some(true))?;
    crate::lean::shed();
    crate::heaps::report("ready: without the driver");
    // With MENISCUS_OPEN it is told the folder now, before anybody was near: see `mark`.
    if std::env::var_os("MENISCUS_OPEN").is_some() {
        std::thread::sleep(Duration::from_secs(1));
        // SAFETY: a number.
        let now = unsafe { windows::Win32::System::SystemInformation::GetSystemTimePreciseAsFileTime() };
        super::mark(Box::leak(format!("since {}", u64::from(now.dwHighDateTime) << 32 | u64::from(now.dwLowDateTime)).into_boxed_str()));
        leave(hwnd, None);
        return super::fresh(Some(true), &["--files".to_string(), path.to_string()]);
    }
    let t = Instant::now();
    let dev = Device::new()?;
    let driver = t.elapsed();
    crate::heaps::report("ready: device");
    let made = make(hwnd, dev, Some(true))?;
    say(format!("somebody near: the driver {:.0} ms, all ready after {:.0} ms", driver.as_secs_f64() * 1000.0, t.elapsed().as_secs_f64() * 1000.0));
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

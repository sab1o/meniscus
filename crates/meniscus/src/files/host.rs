//! All windows of files live in one process, each on a thread of its own. The first one asks for the card's
//! driver, the fonts and the libraries; one more takes 5 MB of memory instead of 72, and 6 MB of the card's
//! instead of 20. What a window has lies on its thread, so none of them knows of the others. The dock and the
//! recording stay processes of their own.
//!
//! What one process has can take all of it down, such as the extension of another program in a menu. Then the
//! folders that were open are opened once more, which a window that crashed alone never was.

use super::*;
use std::sync::Once;
use windows::Win32::System::DataExchange::COPYDATASTRUCT;
use windows::Win32::System::Diagnostics::Debug::{EXCEPTION_POINTERS, SetUnhandledExceptionFilter};
use windows_core::PCWSTR;

#[cfg(not(test))]
const CLASS: PCWSTR = w!("meniscus.FilesHost");
#[cfg(test)]
const CLASS: PCWSTR = w!("meniscus.FilesHostTested");
/// One that crashes sooner than this after its start is not started again: the folder may be the cause.
const LIVED: Duration = Duration::from_secs(30);

struct State {
    /// Windows that are open or about to be.
    seats: usize,
    /// It is ending: whoever asks now has to look elsewhere.
    over: bool,
    /// The folder of each window.
    at: Vec<(isize, String)>,
}

static STATE: Mutex<State> = Mutex::new(State { seats: 0, over: false, at: Vec::new() });
static BEGAN: LazyLock<Instant> = LazyLock::new(Instant::now);

fn state() -> std::sync::MutexGuard<'static, State> {
    STATE.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Held for as long as a window is there.
pub struct Seat(());

impl Seat {
    fn new() -> Option<Self> {
        let mut s = state();
        if s.over {
            return None;
        }
        s.seats += 1;
        Some(Self(()))
    }
}

impl Drop for Seat {
    fn drop(&mut self) {
        state().seats -= 1;
    }
}

/// A window of this process is up: from now on it takes the next ones too.
pub fn sit() -> Option<Seat> {
    static ONCE: Once = Once::new();
    let seat = Seat::new();
    ONCE.call_once(|| {
        LazyLock::force(&BEGAN);
        guard();
        let _ = std::thread::Builder::new().name("host".into()).spawn(listen);
    });
    seat
}

/// Where a window is now; without a folder it is gone.
pub fn at(hwnd: HWND, folder: Option<String>) {
    let mut s = state();
    s.at.retain(|w| w.0 != hwnd.0 as isize);
    if let Some(f) = folder {
        s.at.push((hwnd.0 as isize, f));
    }
}

/// Whether these arguments ask for a window of files.
fn files(args: &[String]) -> bool {
    args.first().is_some_and(|a| ["--files", "--select", "--rename"].contains(&a.as_str())) && !args.iter().any(|a| a == standby::READY)
}

/// Opens it in this process, if windows of files live here.
pub fn here(args: &[String]) -> bool {
    files(args) && state().seats > 0 && open(args.to_vec())
}

fn open(args: Vec<String>) -> bool {
    let Some(seat) = Seat::new() else { return false };
    std::thread::Builder::new().name("files".into()).spawn(move || {
        let _seat = seat;
        if one(&args).is_err() {
            standby::plain(&args);
        }
    }).is_ok()
}

fn one(args: &[String]) -> Result<()> {
    // SAFETY: COM of this thread; `wake` ends it.
    unsafe { OleInitialize(None)? };
    let dev = Device::new()?;
    let (screen, scale) = crate::float::monitor();
    let (w, h) = ((1080.0 * scale) as i32, (690.0 * scale) as i32);
    let hwnd = window(WS_EX_NOREDIRECTIONBITMAP | WS_EX_LAYERED, (screen.left, screen.top), (w, h))?;
    let made = Surface::window(&dev, hwnd, w as u32, h as u32).and_then(|surface| wake(None, standby::Made { hwnd, dev, surface, drives: Vec::new() }, args, true));
    if made.is_err() {
        // SAFETY: our own window, of which nothing was seen; it may be gone.
        let _ = unsafe { DestroyWindow(hwnd) };
    }
    made
}

/// Has the process where windows of files live open one more. False when there is none.
pub fn hand(args: &[String]) -> bool {
    if !files(args) {
        return false;
    }
    // SAFETY: a lookup by class.
    let Ok(to) = (unsafe { FindWindowExW(Some(HWND_MESSAGE), None, CLASS, None) }) else { return false };
    standby::tell(to, args)
}

/// Takes what other processes ask for. On a thread of its own: a window may be busy, or hold a drag.
fn listen() {
    // SAFETY: a window of this thread that only takes messages, and its loop, for as long as the process runs.
    unsafe {
        let Ok(module) = GetModuleHandleW(None) else { return };
        RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(heard), hInstance: module.into(), lpszClassName: CLASS, ..Default::default() });
        if CreateWindowExW(WINDOW_EX_STYLE(0), CLASS, None, WINDOW_STYLE(0), 0, 0, 0, 0, Some(HWND_MESSAGE), None, Some(module.into()), None).is_err() {
            return;
        }
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            DispatchMessageW(&msg);
        }
    }
}

extern "system" fn heard(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if msg == WM_COPYDATA {
        // SAFETY: the sender's data, alive while it waits for the answer.
        let args = standby::told(unsafe { &*(lparam.0 as *const COPYDATASTRUCT) });
        return LRESULT(isize::from(files(&args) && open(args)));
    }
    // SAFETY: what is not ours goes to Windows as it came.
    unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
}

/// Waits until the last window is closed and all that was begun in one is done, a copy say. One more may be
/// opened until then.
pub fn finish() {
    loop {
        crate::fileops::finish();
        {
            let mut s = state();
            if s.seats == 0 && !crate::fileops::busy() {
                s.over = true;
                return;
            }
        }
        std::thread::sleep(Duration::from_millis(40));
    }
}

/// Has the folders opened again if this process crashes.
fn guard() {
    // SAFETY: a function that lives as long as the program.
    unsafe { SetUnhandledExceptionFilter(Some(broke)) };
    let usual = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |p| {
        usual(p);
        // One that ends only its thread is none of this.
        if p.to_string().contains("cannot unwind") {
            again();
        }
    }));
}

unsafe extern "system" fn broke(_: *const EXCEPTION_POINTERS) -> i32 {
    again();
    // Windows goes on as it would have.
    0
}

fn again() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        // Whoever holds the lock may be the one that crashed.
        let Ok(s) = STATE.try_lock() else { return };
        if BEGAN.elapsed() < LIVED && !cfg!(test) {
            return;
        }
        for (_, folder) in &s.at {
            #[cfg(not(test))]
            standby::plain(&["--files".into(), folder.clone()]);
            #[cfg(test)]
            println!("again: {folder}");
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(all: &[&str]) -> Vec<String> {
        all.iter().map(ToString::to_string).collect()
    }

    #[test]
    fn only_windows_of_files_are_taken() {
        assert!(files(&words(&["--files"])) && files(&words(&["--select", r"C:\a.txt"])));
        assert!(!files(&words(&["--settings"])) && !files(&words(&["--files", "--ready"])) && !files(&[]));
    }

    #[test]
    #[ignore = "crashes; run by the test below"]
    fn crashes() {
        guard();
        at(HWND(1 as _), Some(r"C:\one".into()));
        at(HWND(2 as _), Some(r"C:\two".into()));
        at(HWND(1 as _), Some(r"C:\three".into()));
        at(HWND(3 as _), Some(r"C:\closed".into()));
        at(HWND(3 as _), None);
        // One thread that panics is no crash.
        let _ = std::thread::spawn(|| panic!("alone")).join();
        println!("still here");
        if std::env::var("MENISCUS_CRASH").is_ok_and(|w| w == "panic") {
            extern "system" fn through() {
                panic!("in a window");
            }
            through();
        }
        // SAFETY: none: it is what is tested.
        unsafe { std::ptr::null_mut::<u32>().wrapping_add(1).write_volatile(1) };
    }

    #[test]
    fn folders_come_back_after_a_crash() {
        for how in ["panic", "memory"] {
            let out = Command::new(std::env::current_exe().unwrap())
                .args(["files::host::tests::crashes", "--exact", "--ignored", "--nocapture", "--test-threads=1"])
                .env("MENISCUS_CRASH", how)
                .output()
                .unwrap();
            let said = String::from_utf8_lossy(&out.stdout);
            assert!(!out.status.success(), "{how}");
            let (_, after) = said.split_once("still here").expect("it got that far");
            let back: Vec<&str> = after.lines().filter_map(|l| l.strip_prefix("again: ")).collect();
            assert_eq!(back, [r"C:\two", r"C:\three"], "{how}: {said}");
            assert_eq!(said.matches("again: ").count(), 2);
        }
    }
}

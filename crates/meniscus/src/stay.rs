//! Keeps the desktop up: starts it, starts it again when it ends in a crash or hangs, and brings
//! Windows' own taskbar back when that does not help. Also the shortcut that has all of this start
//! when the user signs in. The dock looks after its watchdog in turn: see [`guard`].

use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::*;
use windows::Win32::System::Com::*;
use windows::Win32::System::Threading::*;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows_core::{HSTRING, Interface, PCWSTR, Result, w};

/// Looked at this often, and hung after this many looks without an answer.
const LOOK: u32 = 4000;
const PATIENCE: u32 = 3;
/// Every so many looks it is seen to what Windows keeps for nobody.
const THEIRS: u32 = 30;
/// This many ends within `SPAN` are too many.
const MOST: usize = 4;
const SPAN: Duration = Duration::from_secs(120);
/// The dock waits this long before it replaces a watchdog: whoever ends all of us is through by then.
const GRACE: Duration = Duration::from_millis(500);
/// Which process of ours the one started belongs to: the dock's watchdog, or the watchdog's dock.
pub const WITH: &str = "--with";

/// Whether the child may start again after an end at `now`, given the ends before it.
fn again(ends: &mut Vec<Instant>, now: Instant) -> bool {
    ends.retain(|e| now - *e < SPAN);
    ends.push(now);
    ends.len() < MOST
}

/// The dock or its watchdog, as the other one of the two sees it.
struct Mate {
    pid: u32,
    life: OwnedHandle,
}

impl Mate {
    /// Starts it as `what`, and tells it which process it belongs to.
    fn start(exe: &Path, what: &[&str]) -> Option<Self> {
        let child = std::process::Command::new(exe).args(what).args([WITH, &std::process::id().to_string()]).spawn().ok()?;
        Some(Self { pid: child.id(), life: child.into() })
    }

    /// The one that runs already, if that number still belongs to one of ours.
    fn of(pid: u32) -> Option<Self> {
        // SAFETY: the handle is owned from here on.
        let life = unsafe { OwnedHandle::from_raw_handle(OpenProcess(PROCESS_SYNCHRONIZE | PROCESS_TERMINATE | PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?.0) };
        let path = crate::ending::path_of(HANDLE(life.as_raw_handle()))?;
        std::env::current_exe().is_ok_and(|own| own.to_string_lossy().eq_ignore_ascii_case(&path)).then_some(Self { pid, life })
    }

    fn handle(&self) -> HANDLE {
        HANDLE(self.life.as_raw_handle())
    }

    /// Whether it ends within `ms`.
    fn ends(&self, ms: u32) -> bool {
        // SAFETY: an open handle.
        unsafe { WaitForSingleObject(self.handle(), ms) == WAIT_OBJECT_0 }
    }

    /// What it ended with.
    fn code(&self) -> u32 {
        let mut code = 0;
        // SAFETY: an open handle, and a local.
        let _ = unsafe { GetExitCodeProcess(self.handle(), &mut code) };
        code
    }

    fn kill(&self) {
        // SAFETY: an open handle.
        let _ = unsafe { TerminateProcess(self.handle(), 1) };
    }
}

/// There while somebody ends Meniscus on purpose: no watchdog is started meanwhile.
pub struct Leaving(HANDLE);

const LEAVING: PCWSTR = w!("Local\\meniscus.leaving");

impl Leaving {
    pub fn begin() -> Option<Self> {
        // SAFETY: an event of ours, closed with it.
        unsafe { CreateEventW(None, true, false, LEAVING) }.ok().map(Self)
    }
}

impl Drop for Leaving {
    fn drop(&mut self) {
        // SAFETY: our own handle.
        let _ = unsafe { CloseHandle(self.0) };
    }
}

/// Whether Meniscus is ended on purpose now, or the user signs out.
fn leaving() -> bool {
    // SAFETY: a look for the event, and a plain query.
    unsafe {
        let there = match OpenEventW(SYNCHRONIZATION_SYNCHRONIZE, false, LEAVING) {
            Ok(h) => CloseHandle(h).is_ok(),
            // One of a run with more rights.
            Err(e) => e.code() == ERROR_ACCESS_DENIED.to_hresult(),
        };
        there || GetSystemMetrics(SM_SHUTTINGDOWN) != 0
    }
}

/// Whether a dock that lost its watchdog has a new one started, given the ends before this one.
fn replaces(leaving: bool, ends: &mut Vec<Instant>, now: Instant) -> bool {
    !leaving && again(ends, now)
}

/// The dock's side: when the watchdog `pid` that started it is ended, a new one takes this dock over.
/// Waits on that process alone, which costs nothing. A dock started without one goes without.
pub fn guard(pid: u32) {
    let _ = std::thread::Builder::new().name("watchdog".into()).spawn(move || {
        let Ok(exe) = std::env::current_exe() else { return };
        let mut dog = Mate::of(pid);
        let mut ends = Vec::new();
        loop {
            if let Some(dog) = &dog {
                dog.ends(INFINITE);
            }
            std::thread::sleep(GRACE);
            let on = replaces(leaving(), &mut ends, Instant::now());
            note(if on { "the watchdog was ended, the dock starts a new one" } else { "the watchdog was ended and is not started again" });
            if !on {
                return;
            }
            dog = Mate::start(&exe, &["--stay"]);
        }
    });
}

/// `with`: a dock that runs already and lost its watchdog.
pub fn run(with: Option<u32>) -> Result<()> {
    // SAFETY: a mutex that lives as long as this program.
    let first = unsafe {
        let _ = CreateMutexW(None, true, w!("Local\\meniscus.stay"))?;
        GetLastError() != ERROR_ALREADY_EXISTS
    };
    if !first {
        return Ok(());
    }
    let exe = std::env::current_exe().map_err(|_| windows_core::Error::from_thread())?;
    std::thread::spawn(|| {
        crate::defaults::leave_words();
        crate::dialogs::mend();
    });
    // What changed on the drives since last time, once the start is over.
    std::thread::spawn(|| {
        std::thread::sleep(Duration::from_secs(20));
        crate::names::write();
        crate::lean::shed();
    });
    let (mut looks, mut theirs) = (0, crate::windows_own::Shrinks::default());
    let mut ends = Vec::new();
    // After a crash the dock does no more in its own process than it must.
    let mut what: &[&str] = &["--dock"];
    let mut found = with.and_then(Mate::of).filter(|dock| answers(dock.pid));
    loop {
        let Some(dock) = found.take().or_else(|| Mate::start(&exe, what)) else { break };
        let mut silent = 0;
        while !dock.ends(LOOK) {
            silent = if answers(dock.pid) { 0 } else { silent + 1 };
            looks += 1;
            if looks % THEIRS == 0 {
                theirs.look();
            }
            if silent >= PATIENCE {
                note("the desktop answered nothing any more");
                dock.kill();
            }
        }
        let code = dock.code();
        if code == 0 {
            break;
        }
        what = &["--dock", crate::replay::ALONE];
        let on = again(&mut ends, Instant::now());
        note(&format!("the desktop ended by itself ({code:#x}), {}", if on { "started again" } else { "Windows' taskbar is back" }));
        if !on {
            crate::window::bars_back();
            break;
        }
    }
    Ok(())
}

/// Has a panic of any thread leave its place in the log: without it nobody learns why it happened.
pub fn log_panics() {
    let usual = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |p| {
        let thread = std::thread::current();
        note(&format!("panicked in {} at {}", thread.name().unwrap_or("a thread"), p.location().map_or_else(String::new, ToString::to_string)));
        usual(p);
    }));
}

/// One line in a file beside the settings.
pub fn note(what: &str) {
    use std::io::Write;
    let at = crate::boot::home().map(|d| d.join("meniscus.log"));
    if let Some(Ok(mut f)) = at.map(|p| std::fs::OpenOptions::new().create(true).append(true).open(p)) {
        let secs = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
        let _ = writeln!(f, "{secs} {what}");
    }
}

/// Whether the dock of process `pid` takes messages. One that has no window yet is given time.
fn answers(pid: u32) -> bool {
    // SAFETY: lookups of windows that may be gone; the message has no pointers and its wait has an end.
    unsafe {
        // Asked for by its class: a walk over every window of the PC, every few seconds, is not needed for it.
        let mut dock = HWND::default();
        let mut after = None;
        while let Ok(h) = FindWindowExW(None, after, w!("meniscus.Dock"), None)
            && !h.is_invalid()
        {
            let mut its = 0;
            GetWindowThreadProcessId(h, Some(&mut its));
            if its == pid {
                dock = h;
                break;
            }
            after = Some(h);
        }
        dock.is_invalid() || SendMessageTimeoutW(dock, WM_NULL, WPARAM(0), LPARAM(0), SMTO_BLOCK, 3000, None).0 != 0
    }
}

fn shortcut() -> Option<PathBuf> {
    let at = crate::files::known(&FOLDERID_Startup)?;
    Some(PathBuf::from(at).join("Meniscus.lnk"))
}

/// Whether it starts when the user signs in.
pub fn starts() -> bool {
    crate::signin::is_on() || shortcut().is_some_and(|p| p.exists())
}

pub fn start_with_windows(on: bool) -> Result<()> {
    let Some(at) = shortcut() else { return Ok(()) };
    if !on {
        let _ = std::fs::remove_file(at);
        return crate::signin::off();
    }
    match crate::signin::on() {
        Ok(()) => {
            let _ = std::fs::remove_file(at);
            return Ok(());
        }
        // The Startup folder is later, but always allowed.
        Err(e) => note(&format!("no task at sign-in: {e}")),
    }
    let exe = std::env::current_exe().map_err(|_| windows_core::Error::from_thread())?;
    // SAFETY: COM objects of this thread, which entered an apartment.
    unsafe {
        let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
        link.SetPath(&HSTRING::from(exe.as_path()))?;
        link.SetArguments(w!("--stay"))?;
        link.SetDescription(w!("Meniscus desktop"))?;
        if let Some(dir) = exe.parent() {
            link.SetWorkingDirectory(&HSTRING::from(dir))?;
        }
        link.cast::<IPersistFile>()?.Save(&HSTRING::from(at.as_path()), true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn many_crashes_in_a_short_time_end_it() {
        let t = Instant::now();
        let mut ends = Vec::new();
        assert!((0..3).all(|i| again(&mut ends, t + Duration::from_secs(i))));
        assert!(!again(&mut ends, t + Duration::from_secs(4)));
        let mut ends = Vec::new();
        assert!((0..9).all(|i| again(&mut ends, t + SPAN * i)));
    }

    #[test]
    fn a_lost_watchdog_is_replaced_but_not_when_all_of_us_go() {
        let t = Instant::now();
        let mut ends = Vec::new();
        assert!(!replaces(true, &mut ends, t));
        // That one was no crash and counts for nothing.
        assert!((0..3).all(|i| replaces(false, &mut ends, t + Duration::from_secs(i))));
        assert!(!replaces(false, &mut ends, t + Duration::from_secs(4)), "one that ends at once is not started for ever");
    }

    #[test]
    fn it_is_seen_that_somebody_ends_us() {
        assert!(!leaving());
        let on = Leaving::begin();
        assert!(on.is_some() && leaving());
        drop(on);
        assert!(!leaving());
    }

    /// One of ours is taken over by its number, seen to end and what it ended with is read.
    #[test]
    fn a_running_one_is_taken_over() {
        let mut child = std::process::Command::new(std::env::current_exe().unwrap()).args(["--list", "nothing is called this"]).stdout(std::process::Stdio::null()).spawn().unwrap();
        let mate = Mate::of(child.id()).unwrap();
        assert!(mate.ends(20_000));
        assert_eq!((mate.pid, mate.code()), (child.id(), 0));
        child.wait().unwrap();
        // The system's own is none of ours.
        assert!(Mate::of(4).is_none());
    }
}

//! The Meniscus that runs: asked to close by message, so that it gives the taskbar and the work area back, and started.

use std::collections::HashSet;
use std::os::windows::process::CommandExt;
use std::path::Path;
use std::process::Command;
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{CloseHandle, HANDLE, HWND, LPARAM, WPARAM};
use windows::Win32::Security::{GetTokenInformation, TOKEN_ELEVATION, TOKEN_QUERY, TokenElevation};
use windows::Win32::System::Diagnostics::ToolHelp::*;
use windows::Win32::System::SystemInformation::GetTickCount;
use windows::Win32::System::Threading::*;
use windows::Win32::UI::Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows_core::{BOOL, PWSTR, w};

const DOCK: &str = "meniscus.Dock";
/// Our other windows. The dock is asked last: while one of them is still at work, it stays.
const OTHERS: [&str; 7] = ["meniscus.Note", "meniscus.View", "meniscus.Play", "meniscus.Tasks", "meniscus.Files", "meniscus.Settings", "meniscus.Pick"];
/// To the dock: 1 while it is in the middle of something. As `update::BUSY` in the program.
const BUSY: u32 = WM_APP + 57;
const LOOK: Duration = Duration::from_millis(100);
/// Nobody is there after so long without a key or the mouse. As `update::AWAY` in the program.
const AWAY: Duration = Duration::from_secs(10 * 60);
/// How long a window may take to close, a dock to be there, and one to show that it stays.
const CLOSES: Duration = Duration::from_secs(20);
const COMES: Duration = Duration::from_secs(30);
const STAYS: Duration = Duration::from_secs(8);

/// All windows of ours of these kinds, with their process.
fn windows(kinds: &[&str]) -> Vec<(HWND, u32)> {
    struct Seen<'a>(&'a [&'a str], Vec<(HWND, u32)>);
    unsafe extern "system" fn each(h: HWND, to: LPARAM) -> BOOL {
        // SAFETY: `to` is the list of the caller, alive while this runs; plain queries besides.
        unsafe {
            let to = &mut *(to.0 as *mut Seen);
            let mut name = [0u16; 32];
            let n = GetClassNameW(h, &mut name).max(0) as usize;
            if to.0.contains(&String::from_utf16_lossy(&name[..n]).as_str()) {
                let mut pid = 0;
                GetWindowThreadProcessId(h, Some(&mut pid));
                to.1.push((h, pid));
            }
        }
        true.into()
    }
    let mut seen = Seen(kinds, Vec::new());
    // SAFETY: the callback has the list for as long as the call takes.
    let _ = unsafe { EnumWindows(Some(each), LPARAM(&raw mut seen as isize)) };
    seen.1
}

fn path_of(pid: u32) -> Option<String> {
    let mut b = [0u16; 1024];
    let mut n = b.len() as u32;
    // SAFETY: a handle closed here, and a buffer of the length told.
    unsafe {
        let p = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let told = QueryFullProcessImageNameW(p, PROCESS_NAME_WIN32, PWSTR(b.as_mut_ptr()), &mut n);
        let _ = CloseHandle(p);
        told.ok()?;
    }
    Some(String::from_utf16_lossy(&b[..n as usize]))
}

/// The processes that run `exe`, by whatever way its folder is reached.
fn processes(exe: &Path) -> HashSet<u32> {
    let mut out = HashSet::new();
    let Ok(exe) = exe.canonicalize() else { return out };
    let is = |path: String| Path::new(&path).canonicalize().is_ok_and(|p| p == exe);
    // SAFETY: a list of processes, closed here, read into a local that knows its size.
    unsafe {
        let Ok(all) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else { return out };
        let mut one = PROCESSENTRY32W { dwSize: size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
        let mut more = Process32FirstW(all, &mut one);
        while more.is_ok() {
            let end = one.szExeFile.iter().position(|c| *c == 0).unwrap_or(one.szExeFile.len());
            if String::from_utf16_lossy(&one.szExeFile[..end]).eq_ignore_ascii_case("Meniscus.exe") && path_of(one.th32ProcessID).is_some_and(is) {
                out.insert(one.th32ProcessID);
            }
            more = Process32NextW(all, &mut one);
        }
        let _ = CloseHandle(all);
    }
    out
}

/// There while Meniscus is ended on purpose: its dock starts no new watchdog meanwhile. As `stay::Leaving` in the program.
struct Leaving(HANDLE);

impl Leaving {
    fn begin() -> Option<Self> {
        // SAFETY: an event of ours, closed with it.
        unsafe { CreateEventW(None, true, false, w!("Local\\meniscus.leaving")) }.ok().map(Self)
    }
}

impl Drop for Leaving {
    fn drop(&mut self) {
        // SAFETY: our own handle.
        let _ = unsafe { CloseHandle(self.0) };
    }
}

/// Whether one of ours copies files or runs an uninstaller, or the dock saves a replay. A Meniscus from before there were
/// updates says no.
fn busy() -> bool {
    // SAFETY: a look for the event of `job.rs` in the program, closed at once.
    let work = unsafe { OpenEventW(SYNCHRONIZATION_SYNCHRONIZE, false, w!("Local\\meniscus.work")).is_ok_and(|h| CloseHandle(h).is_ok()) };
    work || windows(&[DOCK]).iter().any(|(h, _)| {
        let mut is = 0;
        // SAFETY: a message without pointers, whose wait has an end.
        unsafe { SendMessageTimeoutW(*h, BUSY, WPARAM(0), LPARAM(0), SMTO_ABORTIFHUNG, 2000, Some(&mut is)) };
        is == 1
    })
}

/// Waits until they are through with that. False when that took longer than `most`.
pub fn free(most: Duration) -> bool {
    let began = Instant::now();
    while busy() {
        if began.elapsed() > most {
            return false;
        }
        std::thread::sleep(Duration::from_secs(1));
    }
    true
}

/// Asks these windows to close, each once, also those that open meanwhile, until `gone` says so or time is up.
/// With `away` none that somebody has open: with one of those it gives up.
fn close(kinds: &[&str], away: bool, gone: impl Fn() -> bool) -> bool {
    let began = Instant::now();
    let mut asked = HashSet::new();
    loop {
        if away && open() {
            return false;
        }
        for (h, _) in windows(kinds) {
            if asked.insert(h.0 as isize) {
                // SAFETY: a post without pointers. Our windows close with WM_CLOSE.
                let _ = unsafe { PostMessageW(Some(h), WM_CLOSE, WPARAM(0), LPARAM(0)) };
            }
        }
        if gone() {
            return true;
        }
        if began.elapsed() > CLOSES {
            return false;
        }
        std::thread::sleep(LOOK);
    }
}

/// Whether somebody has a window of ours open. As `update::screens` in the program.
pub fn open() -> bool {
    // Task Manager still shows its meter in the tray when it is put away; one of files that is made ready waits unseen.
    // SAFETY: a plain query.
    !windows(&["meniscus.Tasks"]).is_empty() || windows(&[&OTHERS[..], &["meniscus.Snip"]].concat()).iter().any(|(h, _)| unsafe { IsWindowVisible(*h) }.as_bool())
}

/// Whether an update may go in with nobody asked: no key or mouse for a while, nothing open, nothing being done.
pub fn alone() -> bool {
    let mut last = LASTINPUTINFO { cbSize: size_of::<LASTINPUTINFO>() as u32, dwTime: 0 };
    // SAFETY: a query into a local of the size told, and a plain one.
    let idle = unsafe { if GetLastInputInfo(&mut last).as_bool() { GetTickCount().wrapping_sub(last.dwTime) } else { 0 } };
    u128::from(idle) >= AWAY.as_millis() && !open() && !busy()
}

/// Ends the Meniscus that runs, that at `exe` with all it started. Whatever fails, none is ended by force.
/// `away`: nor is a window closed that somebody has open.
pub fn end(exe: &Path, away: bool) -> Result<(), String> {
    let _leaving = Leaving::begin();
    if !close(&OTHERS, away, || windows(&OTHERS).is_empty()) {
        return Err("A window of Meniscus is still at work. Let it finish or close it, then try again.".into());
    }
    // What has no window ends by itself, and holds nothing up: files in use make way.
    let all = [&OTHERS[..], &[DOCK]].concat();
    let shell = || windows(&all).is_empty() && !there(w!("Local\\meniscus.dock")) && !there(w!("Local\\meniscus.stay"));
    if !close(&all, away, || shell() && processes(exe).is_empty()) && !shell() {
        return Err("Meniscus did not close. Sign out and in again, then try once more.".into());
    }
    Ok(())
}

fn there(name: windows_core::PCWSTR) -> bool {
    // SAFETY: a look for a mutex, closed at once.
    unsafe { OpenMutexW(SYNCHRONIZATION_SYNCHRONIZE, false, name).is_ok_and(|h| CloseHandle(h).is_ok()) }
}

/// Whether this setup was run as administrator.
fn raised() -> bool {
    let mut is = TOKEN_ELEVATION::default();
    let mut n = 0;
    // SAFETY: a query into a local of the size told, on a handle closed here.
    unsafe {
        let mut token = HANDLE::default();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token).is_err() {
            return false;
        }
        let _ = GetTokenInformation(token, TokenElevation, Some((&raw mut is).cast()), size_of::<TOKEN_ELEVATION>() as u32, &mut n);
        let _ = CloseHandle(token);
    }
    is.TokenIsElevated != 0
}

/// Starts it. `entry`: its shortcut. Run as administrator, the setup has Explorer open that: a dock with such rights
/// would pass them on to every program it starts.
pub fn start(exe: &Path, entry: Option<&Path>) -> Result<(), String> {
    let mut c = match entry.filter(|e| e.exists() && raised()) {
        Some(entry) => {
            let mut c = Command::new(std::env::var_os("SystemRoot").map_or_else(|| "explorer.exe".into(), |r| Path::new(&r).join("explorer.exe")));
            c.arg(entry);
            c
        }
        None => {
            let mut c = Command::new(exe);
            c.arg("--stay");
            c
        }
    };
    if let Some(dir) = exe.parent() {
        c.current_dir(dir);
    }
    c.creation_flags(NORMAL_PRIORITY_CLASS.0).spawn().map(drop).map_err(|e| format!("Meniscus did not start: {e}"))
}

/// Shows what there is to choose, once, after it was installed for the first time.
pub fn welcome(exe: &Path) {
    let mut c = Command::new(exe);
    if let Some(dir) = exe.parent() {
        c.current_dir(dir);
    }
    let _ = c.args(["--settings", "General"]).spawn();
}

/// Whether the dock comes, and is still there and answers a moment later. The one before it has ended.
pub fn stands() -> bool {
    let dock = || windows(&[DOCK]).into_iter().next();
    let began = Instant::now();
    while began.elapsed() < COMES {
        if let Some((h, pid)) = dock() {
            std::thread::sleep(STAYS);
            // SAFETY: a message without pointers, whose wait has an end.
            let answers = unsafe { SendMessageTimeoutW(h, WM_NULL, WPARAM(0), LPARAM(0), SMTO_BLOCK, 5000, None).0 != 0 };
            // The window may be another one by now, as after a change of screens; its process may not.
            return windows(&[DOCK]).iter().any(|d| d.1 == pid && (answers || d.0 != h));
        }
        std::thread::sleep(LOOK);
    }
    false
}

/// Ends a Meniscus that was just installed and does not work: by force, as there is no asking it.
pub fn stop(exe: &Path) {
    let _leaving = Leaving::begin();
    let _ = close(&[DOCK], false, || processes(exe).is_empty());
    // Its watchdog may start another dock while they are ended.
    for _ in 0..3 {
        for pid in processes(exe) {
            // SAFETY: a handle closed here, of a process of the folder this setup filled.
            unsafe {
                if let Ok(p) = OpenProcess(PROCESS_TERMINATE | PROCESS_SYNCHRONIZE, false, pid) {
                    let _ = TerminateProcess(p, 1);
                    WaitForSingleObject(p, 5000);
                    let _ = CloseHandle(p);
                }
            }
        }
    }
    bars_back();
}

/// Windows' own taskbars, which one that was ended by force leaves hidden. A Meniscus that starts takes them again.
fn bars_back() {
    // SAFETY: the taskbars of the session; Windows puts its work area back with them.
    unsafe {
        for class in [w!("Shell_TrayWnd"), w!("Shell_SecondaryTrayWnd")] {
            let mut after = None;
            while let Ok(h) = FindWindowExW(None, after, class, None)
                && !h.is_invalid()
            {
                let _ = ShowWindow(h, SW_SHOW);
                after = Some(h);
            }
        }
    }
}

/// Has the installed program do one thing and waits for it. False where that did not work.
pub fn asks(exe: &Path, args: &[&str]) -> bool {
    asks_for(exe, args, COMES)
}

/// As [`asks`], as long as `most`: Windows may ask the user in between.
pub fn asks_for(exe: &Path, args: &[&str], most: Duration) -> bool {
    let Ok(mut child) = Command::new(exe).args(args).spawn() else { return false };
    let began = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(end)) => return end.success(),
            Ok(None) if began.elapsed() < most => std::thread::sleep(LOOK),
            _ => return false,
        }
    }
}

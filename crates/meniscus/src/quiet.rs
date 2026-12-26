//! Do not disturb. It is Windows' own, so that neither our cards nor the banners and sounds of Windows
//! come up; calls, alarms and reminders still do. For an hour, until tomorrow, or until it is turned
//! off, and it is still on after a restart.

use crate::now::Quiet;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering::Relaxed};
use windows::Win32::Foundation::{FILETIME, HWND, LPARAM, SYSTEMTIME, WPARAM};
use windows::Win32::Globalization::{GetTimeFormatEx, TIME_NOSECONDS};
use windows::Win32::System::Com::{CLSCTX_ALL, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize};
use windows::Win32::System::Time::{FileTimeToSystemTime, SystemTimeToTzSpecificLocalTime};
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;
use windows_core::{GUID, HRESULT, HSTRING, IUnknown, IUnknown_Vtbl, PCWSTR, PWSTR, Result, interface};

static ON: AtomicBool = AtomicBool::new(false);
/// Seconds since 1970 when it ends by itself; 0: when it is turned off.
static UNTIL: AtomicU64 = AtomicU64::new(0);
/// So many changes are still on their way to Windows; one after another they bring what holds then.
static COMING: AtomicU32 = AtomicU32::new(0);
static WORK: Mutex<()> = Mutex::new(());

/// What Windows' own switch of it uses; only its first two calls are named.
#[interface("6bff4732-81ec-4ffb-ae67-b6c1bc29631f")]
unsafe trait IQuietHoursSettings: IUnknown {
    unsafe fn profile(&self, id: *mut PWSTR) -> HRESULT;
    unsafe fn set_profile(&self, id: PCWSTR) -> HRESULT;
}

const QUIET_HOURS: GUID = GUID::from_u128(0xf53321fa_34f8_4b7f_b9a3_361877cb94cf);
const OFF: &str = "Microsoft.QuietHoursProfile.Unrestricted";
const QUIET: &str = "Microsoft.QuietHoursProfile.PriorityOnly";

fn now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

pub fn on() -> bool {
    ON.load(Relaxed) && match UNTIL.load(Relaxed) {
        0 => true,
        until => now() < until,
    }
}

/// How long it still lasts, if it ends by itself.
pub fn left() -> Option<u64> {
    let until = UNTIL.load(Relaxed);
    (ON.load(Relaxed) && until != 0).then(|| until.saturating_sub(now()))
}

/// What the button says: until when, or that it is on.
pub fn words() -> Option<String> {
    let until = UNTIL.load(Relaxed);
    on().then(|| if until == 0 { "On".into() } else { format!("To {}", clock(until)) })
}

fn clock(at: u64) -> String {
    let ticks = (at + 11_644_473_600) * 10_000_000;
    let file = FILETIME { dwLowDateTime: ticks as u32, dwHighDateTime: (ticks >> 32) as u32 };
    let (mut utc, mut here, mut words) = (SYSTEMTIME::default(), SYSTEMTIME::default(), [0u16; 32]);
    // SAFETY: plain calls into sized locals.
    let n = unsafe {
        let _ = FileTimeToSystemTime(&file, &mut utc);
        let _ = SystemTimeToTzSpecificLocalTime(None, &utc, &mut here);
        GetTimeFormatEx(PCWSTR::null(), TIME_NOSECONDS, Some(&here), PCWSTR::null(), Some(&mut words))
    };
    String::from_utf16_lossy(&words[..(n.max(1) - 1) as usize])
}

/// For the shots: as if it were on for so many seconds. Windows hears nothing of it.
pub fn film(seconds: Option<u64>) {
    put(seconds.is_some(), seconds.map_or(0, |s| now() + s));
}

/// Until eight in the morning.
fn morning() -> u64 {
    // SAFETY: a plain query.
    let t = unsafe { windows::Win32::System::SystemInformation::GetLocalTime() };
    let day = u64::from(t.wHour) * 3600 + u64::from(t.wMinute) * 60 + u64::from(t.wSecond);
    if day < 8 * 3600 { 8 * 3600 - day } else { 32 * 3600 - day }
}

fn put(on: bool, until: u64) {
    ON.store(on, Relaxed);
    UNTIL.store(if on { until } else { 0 }, Relaxed);
}

/// Turns it on or off, here and in Windows.
pub fn set(what: Quiet) {
    match what {
        Quiet::Toggle => put(!on(), 0),
        Quiet::On => put(true, 0),
        Quiet::Off => put(false, 0),
        Quiet::ForHour => put(true, now() + 3600),
        Quiet::UntilTomorrow => put(true, now() + morning()),
    }
    COMING.fetch_add(1, Relaxed);
    with(move || {
        let _one = WORK.lock();
        let (on, until) = (ON.load(Relaxed), UNTIL.load(Relaxed));
        if let Some(file) = file() {
            let _ = if on { crate::config::write_atomic(&file, until.to_string().as_bytes()) } else { std::fs::remove_file(&file) };
        }
        let id = HSTRING::from(if on { QUIET } else { OFF });
        // SAFETY: a call to Windows' own object with a string that lives through it.
        let _ = unsafe { settings().and_then(|s| s.set_profile(PCWSTR(id.as_ptr())).ok()) };
        COMING.fetch_sub(1, Relaxed);
    });
}

/// Takes it as Windows has it: it was turned on or off there, or the PC was started anew. `msg` goes to
/// the window where that is not what we thought.
pub fn look(to: HWND, msg: u32) {
    let to = to.0 as isize;
    with(move || {
        let Ok(there) = profile().map(|p| !p.eq_ignore_ascii_case(OFF)) else { return };
        if COMING.load(Relaxed) > 0 {
            return;
        }
        let was = (ON.load(Relaxed), UNTIL.load(Relaxed));
        if !was.0 && there {
            let until = file().and_then(|f| std::fs::read_to_string(f).ok()).and_then(|t| t.trim().parse().ok()).unwrap_or(0);
            if until != 0 && until <= now() {
                // It was over while nothing of us ran.
                return set(Quiet::Off);
            }
            put(true, until);
        } else if was.0 && !there {
            put(false, 0);
        }
        if was != (ON.load(Relaxed), UNTIL.load(Relaxed)) {
            // SAFETY: a post to a window that may be gone.
            let _ = unsafe { PostMessageW(Some(HWND(to as _)), msg, WPARAM(0), LPARAM(0)) };
        }
    });
}

fn file() -> Option<std::path::PathBuf> {
    Some(crate::config::path()?.with_file_name("quiet.txt"))
}

fn with(what: impl FnOnce() + Send + 'static) {
    let _ = std::thread::Builder::new().name("quiet".into()).spawn(move || {
        // SAFETY: COM for this thread, let go at its end.
        unsafe {
            let com = CoInitializeEx(None, COINIT_APARTMENTTHREADED).is_ok();
            what();
            if com {
                CoUninitialize();
            }
        }
    });
}

fn settings() -> Result<IQuietHoursSettings> {
    // SAFETY: COM runs on this thread.
    unsafe { CoCreateInstance(&QUIET_HOURS, None, CLSCTX_ALL) }
}

fn profile() -> Result<String> {
    let mut id = PWSTR::null();
    // SAFETY: the string is ours to free.
    unsafe {
        settings()?.profile(&mut id).ok()?;
        let words = if id.is_null() { String::new() } else { id.to_string().unwrap_or_default() };
        CoTaskMemFree(Some(id.0 as _));
        if words.is_empty() { Err(windows_core::Error::empty()) } else { Ok(words) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Only reads: nothing is turned on or off.
    #[test]
    #[ignore = "asks this PC"]
    fn windows_says_whether_it_is_quiet() {
        // SAFETY: COM of this thread.
        let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
        println!("{:?}", profile());
    }

    /// Quiet for a moment, then as it was.
    #[test]
    #[ignore = "turns it on for a moment"]
    fn windows_goes_quiet_with_us() {
        // SAFETY: COM of this thread; the strings live through the calls.
        unsafe {
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
            let was = profile().unwrap();
            let quiet = HSTRING::from(QUIET);
            let set = settings().unwrap().set_profile(PCWSTR(quiet.as_ptr()));
            let there = profile();
            let back = HSTRING::from(was.as_str());
            settings().unwrap().set_profile(PCWSTR(back.as_ptr())).unwrap();
            assert!(set.is_ok() && there.unwrap() == QUIET && profile().unwrap() == was);
        }
    }

    #[test]
    fn it_ends_by_itself() {
        put(true, 0);
        assert!(on() && left().is_none() && words().as_deref() == Some("On"));
        put(true, now() + 3600);
        assert!(on() && left().is_some_and(|s| (3595..=3600).contains(&s)) && words().is_some_and(|w| w.starts_with("To ") && w.len() > 6));
        put(true, now() - 1);
        assert!(!on() && words().is_none());
        put(false, 0);
        assert!(!on());
        assert!((1..=24 * 3600).contains(&morning()));
    }
}

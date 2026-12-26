//! The icons programs put beside the clock. `Shell_NotifyIcon` hands every call to the first
//! `Shell_TrayWnd` it finds: that is ours, on a thread of its own, and every call goes on to the
//! shell beneath, which thereby knows the same icons and can take over at any moment. While the
//! shell beneath is gone our window is gone too, so that whoever starts it again finds none.

use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering::Relaxed};
use std::sync::{Mutex, Once};
use taskbar::tray::{Change, Icon, NIM_ADD, NIM_MODIFY, Tray, parse};
use windows::Win32::Foundation::*;
use windows::Win32::System::DataExchange::COPYDATASTRUCT;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::{GetCurrentProcessId, OpenProcess, PROCESS_SYNCHRONIZE};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows_core::{PCWSTR, w};

/// Posted to the dock when the icons are different and it looks at them.
pub const CHANGED: u32 = WM_APP + 27;
const CLASS: PCWSTR = w!("Shell_TrayWnd");
/// Windows' own message for the same calls from another integrity level.
const WM_COPYGLOBALDATA: u32 = 0x49;
/// How often it is made sure that ours is still the first.
const LOOK: u32 = 3000;

static ICONS: Mutex<Vec<Icon>> = Mutex::new(Vec::new());
/// The window of the shell beneath, 0 without one.
static BENEATH: AtomicIsize = AtomicIsize::new(0);
static TO: AtomicIsize = AtomicIsize::new(0);
static RUNS: AtomicBool = AtomicBool::new(false);
/// Somebody looks at the icons, and was told already.
static WATCHED: AtomicBool = AtomicBool::new(false);
static TOLD: AtomicBool = AtomicBool::new(false);

/// Starts it once. Changes are told to `to` from now on.
pub fn start(to: HWND) {
    static ONCE: Once = Once::new();
    TO.store(to.0 as isize, Relaxed);
    ONCE.call_once(|| drop(std::thread::Builder::new().name("tray".into()).spawn(run)));
}

/// The icons there are now; None while the tray is not ours. The dock hears of the next change.
pub fn icons() -> Option<Tray> {
    if !RUNS.load(Relaxed) {
        return None;
    }
    WATCHED.store(true, Relaxed);
    TOLD.store(false, Relaxed);
    let mut icons = ICONS.lock().ok()?;
    // SAFETY: only checks a handle.
    icons.retain(|i| unsafe { IsWindow(Some(HWND(i.hwnd as _))) }.as_bool());
    Some(Tray { icons: icons.clone() })
}

/// Nobody looks any more.
pub fn unwatched() {
    WATCHED.store(false, Relaxed);
}

/// The taskbar of another program, and that program.
fn beneath() -> Option<(HWND, u32)> {
    let mut after = None;
    // SAFETY: window lookups; a stale handle only fails them.
    unsafe {
        while let Ok(h) = FindWindowExW(None, after, CLASS, None)
            && !h.is_invalid()
        {
            let mut pid = 0;
            GetWindowThreadProcessId(h, Some(&mut pid));
            if pid != GetCurrentProcessId() {
                return Some((h, pid));
            }
            after = Some(h);
        }
    }
    None
}

fn run() {
    // SAFETY: the class and all windows of it belong to this thread.
    unsafe {
        let Ok(module) = GetModuleHandleW(None) else { return };
        let class = WNDCLASSW { lpfnWndProc: Some(proc), hInstance: module.into(), lpszClassName: CLASS, ..Default::default() };
        if RegisterClassW(&class) == 0 {
            return;
        }
        // Without another shell from the start, this is the only tray.
        let alone = beneath().is_none();
        loop {
            let under = beneath();
            if under.is_none() && !alone {
                wait(None, LOOK);
                continue;
            }
            BENEATH.store(under.map_or(0, |u| u.0.0 as isize), Relaxed);
            let life = under.and_then(|u| OpenProcess(PROCESS_SYNCHRONIZE, false, u.1).ok());
            if let Some(own) = make(module.into(), under.map(|u| u.0)) {
                RUNS.store(true, Relaxed);
                let _ = SendNotifyMessageW(HWND_BROADCAST, RegisterWindowMessageW(w!("TaskbarCreated")), WPARAM(0), LPARAM(0));
                while !wait(life, LOOK) && under.is_none_or(|u| IsWindow(Some(u.0)).as_bool()) {
                    if FindWindowW(CLASS, None).is_ok_and(|first| first != own) {
                        let _ = SetWindowPos(own, Some(HWND_TOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
                    }
                }
                RUNS.store(false, Relaxed);
                let _ = DestroyWindow(own);
            } else {
                wait(None, LOOK);
            }
            if let Some(life) = life {
                let _ = CloseHandle(life);
            }
        }
    }
}

/// Serves this thread's messages for `ms`. True as soon as `life` has ended.
fn wait(life: Option<HANDLE>, ms: u32) -> bool {
    let handles: Vec<HANDLE> = life.into_iter().collect();
    let end = std::time::Instant::now() + std::time::Duration::from_millis(ms.into());
    loop {
        let left = end.saturating_duration_since(std::time::Instant::now()).as_millis() as u32;
        // SAFETY: an open handle or none, and the messages of this thread.
        unsafe {
            let why = MsgWaitForMultipleObjects((!handles.is_empty()).then_some(&handles[..]), false, left, QS_ALLINPUT);
            if !handles.is_empty() && why == WAIT_OBJECT_0 {
                return true;
            }
            let mut msg = MSG::default();
            while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                DispatchMessageW(&msg);
            }
        }
        if left == 0 {
            return false;
        }
    }
}

/// Our window: never seen, but in the place of the bar, since programs ask where that is.
unsafe fn make(module: HINSTANCE, under: Option<HWND>) -> Option<HWND> {
    // SAFETY: window calls of this thread; the other window's rect and property are only read.
    unsafe {
        let (w, h) = (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN));
        let mut r = RECT { left: 0, top: h - 60, right: w, bottom: h };
        if let Some(u) = under {
            let _ = GetWindowRect(u, &mut r);
        }
        let how = WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE;
        let own = CreateWindowExW(how, CLASS, None, WS_POPUP, r.left, r.top, r.right - r.left, r.bottom - r.top, None, None, Some(module), None).ok()?;
        for m in [WM_COPYDATA, WM_COPYGLOBALDATA] {
            let _ = ChangeWindowMessageFilterEx(own, m, MSGFLT_ALLOW, None);
        }
        // Progress bars and badges of taskbar buttons go straight to the shell that shows them.
        let band = under.map(|u| GetPropW(u, w!("TaskbandHWND"))).filter(|b| !b.is_invalid());
        if band.is_some() {
            let _ = SetPropW(own, w!("TaskbandHWND"), band);
        }
        let _ = SetWindowPos(own, Some(HWND_TOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
        Some(own)
    }
}

/// The answer of the shell beneath, 0 when it has none in time.
fn onward(msg: u32, wparam: WPARAM, lparam: LPARAM) -> isize {
    let to = BENEATH.load(Relaxed);
    let mut out = 0;
    if to != 0 {
        // SAFETY: a send with an end; its data is the caller's and valid until this returns.
        unsafe { SendMessageTimeoutW(HWND(to as _), msg, wparam, lparam, SMTO_ABORTIFHUNG, 1000, Some(&mut out)) };
    }
    out as isize
}

/// Applies one call. True when it was a good one.
fn take(data: &[u8]) -> bool {
    let (Some(mut n), Ok(mut icons)) = (parse(data), ICONS.lock()) else { return false };
    let mut tray = Tray { icons: std::mem::take(&mut *icons) };
    // A program that adds its icon again, as all do when the tray is new, has it brought up to date.
    if n.msg == NIM_ADD && tray.find(&n).is_some() {
        n.msg = NIM_MODIFY;
    }
    let change = tray.apply(&n, false);
    *icons = tray.icons;
    drop(icons);
    let new = matches!(change, Change::Added(_) | Change::Modified(_) | Change::Removed);
    if new && WATCHED.load(Relaxed) && !TOLD.swap(true, Relaxed) {
        // SAFETY: a post without pointers.
        let _ = unsafe { PostMessageW(Some(HWND(TO.load(Relaxed) as _)), CHANGED, WPARAM(0), LPARAM(0)) };
    }
    change != Change::Failed
}

extern "system" fn proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_COPYDATA => {
            // SAFETY: Windows hands a valid structure and block with this message.
            let ours = unsafe {
                let c = &*(lparam.0 as *const COPYDATASTRUCT);
                c.dwData == 1 && !c.lpData.is_null() && take(std::slice::from_raw_parts(c.lpData.cast(), c.cbData as usize))
            };
            let theirs = onward(msg, wparam, lparam);
            LRESULT(if ours { 1 } else { theirs })
        }
        WM_CLOSE => LRESULT(0),
        // What programs say to the taskbar itself.
        WM_COMMAND | WM_SYSCOMMAND | WM_USER..=0xBFFF => LRESULT(onward(msg, wparam, lparam)),
        // SAFETY: our own window.
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The call as shell32 sends it, in its 32-bit layout.
    fn call(msg: u32, hwnd: u32, tip: &str) -> Vec<u8> {
        let mut d = vec![0u8; 8 + 956];
        let mut put = |at: usize, v: u32| d[at..at + 4].copy_from_slice(&v.to_le_bytes());
        put(0, taskbar::tray::SIGNATURE);
        put(4, msg);
        put(8 + 4, hwnd);
        put(8 + 8, 7);
        put(8 + 12, taskbar::tray::NIF_TIP);
        for (i, c) in tip.encode_utf16().enumerate() {
            d[8 + 24 + i * 2..][..2].copy_from_slice(&c.to_le_bytes());
        }
        d
    }

    #[test]
    fn an_icon_added_twice_is_there_once_and_up_to_date() {
        assert!(take(&call(NIM_ADD, 4242, "one")));
        assert!(take(&call(NIM_ADD, 4242, "two")));
        let mine = || ICONS.lock().unwrap().iter().filter(|i| i.hwnd == 4242).map(|i| i.tip.clone()).collect::<Vec<_>>();
        assert_eq!(mine(), ["two"]);
        assert!(take(&call(taskbar::tray::NIM_DELETE, 4242, "")));
        assert!(mine().is_empty());
        assert!(!take(b"nothing"));
    }
}

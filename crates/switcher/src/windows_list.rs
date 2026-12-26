//! The windows Alt+Tab shows. Nothing here waits for the programs they belong to.

use shelldata::{Image, icons, items};
use windows::Win32::Foundation::{HWND, LPARAM};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows_core::{BOOL, w};

/// The desktop and the taskbars.
const SHELL: [&str; 4] = ["Progman", "WorkerW", "Shell_TrayWnd", "Shell_SecondaryTrayWnd"];

#[derive(Clone, Debug)]
pub struct Entry {
    pub hwnd: HWND,
    pub title: String,
    /// What its icon is kept under: the app's id, else the path of its program, in lower case.
    pub key: String,
    pub aumid: Option<String>,
    pub exe: String,
}

/// Calls something that writes a text into a buffer and says how long it is.
fn told(read: impl FnOnce(&mut [u16]) -> i32) -> String {
    let mut buffer = [0u16; 256];
    let n = read(&mut buffer).max(0) as usize;
    String::from_utf16_lossy(&buffer[..n.min(buffer.len())])
}

/// Whether a window is one the user switches to, by what costs next to nothing to ask.
fn belongs(h: HWND, own: HWND) -> bool {
    // SAFETY: queries only; a window that is gone fails them.
    unsafe {
        if h.is_invalid() || h == own || !IsWindowVisible(h).as_bool() || GetAncestor(h, GA_ROOT) != h {
            return false;
        }
        let style = WINDOW_EX_STYLE(GetWindowLongPtrW(h, GWL_EXSTYLE) as u32);
        let owned = || GetWindow(h, GW_OWNER).is_ok_and(|o| !o.is_invalid());
        style.contains(WS_EX_APPWINDOW) || (style & (WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE)).0 == 0 && !owned()
    }
}

fn process(h: HWND) -> Option<u32> {
    let mut pid = 0;
    // SAFETY: writes into a local.
    unsafe { GetWindowThreadProcessId(h, Some(&mut pid)) };
    (pid != 0).then_some(pid)
}

/// The window as a row of Alt+Tab, None if it has no place there. `own` never has.
pub fn entry(hwnd: HWND, own: HWND) -> Option<Entry> {
    if !belongs(hwnd, own) || items::is_cloaked(hwnd) {
        return None;
    }
    // SAFETY: writes into the buffer it is given.
    let class = told(|b| unsafe { GetClassNameW(hwnd, b) });
    if SHELL.contains(&class.as_str()) {
        return None;
    }
    let frame = class == "ApplicationFrameWindow";
    // The frame of a store app belongs to a host of all of them; the app is the window inside.
    // SAFETY: a search among the children.
    let inside = || unsafe { FindWindowExW(Some(hwnd), None, w!("Windows.UI.Core.CoreWindow"), None) }.ok().and_then(process);
    let app = if frame { inside() } else { process(hwnd) };
    let aumid = items::window_app_id(hwnd).or_else(|| items::process_app_id(app?));
    if frame && aumid.is_none() {
        return None;
    }
    let exe = app.or_else(|| process(hwnd)).and_then(items::process_path).unwrap_or_default();
    Some(Entry {
        hwnd,
        // SAFETY: as above; it does not ask the other program.
        title: told(|b| unsafe { GetWindowTextW(hwnd, b) }),
        key: aumid.as_deref().unwrap_or(&exe).to_lowercase(),
        aumid,
        exe,
    })
}

extern "system" fn note(h: HWND, to: LPARAM) -> BOOL {
    // SAFETY: the list `snapshot` lends for as long as the search runs.
    unsafe { &mut *(to.0 as *mut Vec<HWND>) }.push(h);
    true.into()
}

/// All of them from front to back, the one in use first.
pub fn snapshot(own: HWND) -> Vec<Entry> {
    let mut all: Vec<HWND> = Vec::with_capacity(512);
    // SAFETY: `all` outlives the search, which runs on this thread.
    let front = unsafe {
        let _ = EnumWindows(Some(note), LPARAM(&raw mut all as isize));
        GetAncestor(GetForegroundWindow(), GA_ROOT)
    };
    if let Some(at) = all.iter().position(|h| *h == front) {
        all[..=at].rotate_right(1);
    }
    all.into_iter().filter_map(|h| entry(h, own)).collect()
}

/// The picture of the app, for a thread that may take its time and has COM.
pub fn icon(aumid: Option<&str>, exe: &str, px: i32) -> Option<Image> {
    let app = aumid.and_then(items::apps_folder_item).and_then(|i| icons::icon_for_item(&i, px));
    app.or_else(|| if exe.is_empty() { None } else { icons::icon_for_path(exe, px) })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    /// Off the screen, and never in front.
    fn make(ex: WINDOW_EX_STYLE, style: WINDOW_STYLE, owner: Option<HWND>) -> HWND {
        // SAFETY: a window of this thread, with a class of Windows.
        unsafe {
            let h = CreateWindowExW(ex, w!("Static"), w!("a test"), style, -30000, -30000, 50, 50, owner, None, None, None).unwrap();
            if style.contains(WS_CAPTION) {
                let _ = ShowWindow(h, SW_SHOWNOACTIVATE);
            }
            h
        }
    }

    #[test]
    fn dead_windows_are_none() {
        for h in [0, 0x7FFF_FFF0] {
            assert!(entry(HWND(h as _), HWND::default()).is_none());
        }
    }

    #[test]
    fn only_windows_to_switch_to_are_entries() {
        let (plain, none) = (WINDOW_EX_STYLE(0), HWND::default());
        let main = make(plain, WS_OVERLAPPEDWINDOW, None);
        let e = entry(main, none).unwrap();
        let path = std::env::current_exe().unwrap().to_string_lossy().into_owned();
        assert_eq!((e.title.as_str(), e.exe.to_lowercase()), ("a test", path.to_lowercase()));
        assert!(e.aumid.is_some() || e.key == path.to_lowercase());
        assert!(entry(main, main).is_none());

        let others = [
            (make(plain, WS_POPUP, None), false),
            (make(WS_EX_TOOLWINDOW, WS_OVERLAPPEDWINDOW, None), false),
            (make(plain, WS_OVERLAPPEDWINDOW, Some(main)), false),
            (make(WS_EX_APPWINDOW, WS_OVERLAPPEDWINDOW, Some(main)), true),
        ];
        for (n, (h, want)) in others.iter().enumerate() {
            assert_eq!(entry(*h, none).is_some(), *want, "{n}");
        }
        assert!(snapshot(none).iter().any(|e| e.hwnd == main) && !snapshot(main).iter().any(|e| e.hwnd == main));
        // SAFETY: windows of this thread; the owned ones go along.
        unsafe {
            others[..2].iter().for_each(|o| DestroyWindow(o.0).unwrap());
            DestroyWindow(main).unwrap();
        }
    }

    #[test]
    #[ignore = "reads the windows of this PC"]
    fn windows_here() {
        let begin = std::time::Instant::now();
        let all = snapshot(HWND::default());
        let took = begin.elapsed();
        let once: HashSet<isize> = all.iter().map(|e| e.hwnd.0 as isize).collect();
        assert_eq!(once.len(), all.len());
        // SAFETY: a query.
        let front = unsafe { GetForegroundWindow() };
        let first = all.iter().position(|e| e.hwnd == front).is_none_or(|at| at == 0);
        assert!(first);
        let ids = all.iter().filter(|e| e.aumid.is_some()).count();
        println!("{} windows, {ids} with an app id, all with a program: {}, {took:?}", all.len(), all.iter().all(|e| !e.exe.is_empty()));
        // SAFETY: COM of this test's thread.
        let _ = unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_APARTMENTTHREADED) };
        let faces = all.iter().filter(|e| icon(e.aumid.as_deref(), &e.exe, 32).is_some()).count();
        println!("{faces} with an icon");
    }
}

//! The menu an app of the tray opens when its icon is right-clicked. It belongs to that app: our dock
//! loses the front to it, and nobody tells when it goes. So as long as it may be up, the dock looks
//! every now and then how things stand, and the tray stays open until that menu has gone.

use super::Target;
use windows::Win32::Foundation::{HWND, LPARAM, RECT};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows_core::BOOL;

/// How often it is looked, in ms. Only while such a menu may be up.
pub const LOOK: u32 = 80;
/// An app that has shown nothing after so many looks has no menu.
const PATIENCE: u32 = 15;
/// Gone after so many looks without it. A click on the tray that ends it is heard of in between.
const GONE: u32 = 2;
/// What comes within so many looks belongs to the menu. Later than that, it was picked there.
const COMING: u32 = 5;

/// Whose window is in front.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Front {
    /// The dock that shows the tray.
    Ours,
    /// The app whose icon was clicked.
    App,
    Other,
    /// None, as for a moment while it changes.
    Nobody,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Next {
    /// The tray stays, and it is looked again.
    Stay,
    /// It is over, and the tray is a panel like any other again.
    Free,
    /// It is over, and the tray goes.
    Close,
}

/// What was seen so far.
#[derive(Default)]
struct Seen {
    /// The menu was up.
    menu: bool,
    /// So many looks in a row it was not.
    without: u32,
    /// The user clicked on our dock or its tray meanwhile.
    touched: bool,
}

/// What comes of one look. `up`: the app's menu is there.
fn next(seen: &mut Seen, front: Front, up: bool) -> Next {
    seen.menu |= up;
    seen.without = if up { 0 } else { seen.without + 1 };
    match front {
        // Another program was clicked.
        Front::Other => Next::Close,
        _ if up => Next::Stay,
        // That click was on the tray, which is in use.
        Front::Ours if seen.touched => Next::Free,
        _ if seen.without < if seen.menu { GONE } else { PATIENCE } => Next::Stay,
        // The app did nothing at all.
        Front::Ours if !seen.menu => Next::Free,
        // Something in the menu was picked, or the app came forward without one.
        _ => Next::Close,
    }
}

pub struct Theirs {
    /// The process of the icon, and the thread of its window.
    pid: u32,
    thread: u32,
    /// Its windows that were to be seen before the click, and those that came as its menu, for apps
    /// that draw their own.
    before: Vec<isize>,
    own: Vec<isize>,
    looks: u32,
    /// It is a menu of Windows, which says itself whether it is up.
    windows: bool,
    seen: Seen,
}

impl Theirs {
    /// Just before the app hears of a right-click on its icon. None where Windows' own tray passes the
    /// click on: there it is not known whose icon it is. `last`: the one before it, whose menu may only
    /// be going, or is used again.
    pub fn begin(target: &Target, last: Option<Self>) -> Option<Self> {
        let Target::Hosted(icon) = target else { return None };
        let (thread, pid) = owner(HWND(icon.hwnd as _));
        let before = || last.filter(|l| l.pid == pid).map_or_else(|| popups(pid), |l| l.before);
        (pid != 0).then(|| Self { pid, thread, before: before(), own: Vec::new(), looks: 0, windows: false, seen: Seen::default() })
    }

    /// The user clicked on our dock or its tray.
    pub fn touch(&mut self) {
        self.seen.touched = true;
    }

    /// How things stand now. `dock`: the window that shows the tray.
    pub fn look(&mut self, dock: HWND) -> Next {
        // SAFETY: a plain query.
        let h = unsafe { GetForegroundWindow() };
        let (thread, pid) = owner(h);
        let front = match h {
            _ if h.is_invalid() => Front::Nobody,
            _ if h == dock => Front::Ours,
            _ if pid == self.pid => Front::App,
            _ => Front::Other,
        };
        let up = self.up(if front == Front::App { [self.thread, thread] } else { [self.thread; 2] });
        next(&mut self.seen, front, up)
    }

    fn up(&mut self, threads: [u32; 2]) -> bool {
        let menu = threads.into_iter().any(in_menu);
        self.windows |= menu;
        if self.windows {
            return menu;
        }
        self.looks += 1;
        if self.own.is_empty() || self.looks <= COMING {
            self.own = popups(self.pid);
            self.own.retain(|h| !self.before.contains(h));
        }
        // SAFETY: a plain query; the window may be gone.
        self.own.iter().any(|&h| unsafe { IsWindowVisible(HWND(h as _)) }.as_bool())
    }
}

/// The thread and the process of a window, 0 where it is gone.
fn owner(h: HWND) -> (u32, u32) {
    let mut pid = 0;
    // SAFETY: a query into a local.
    let thread = unsafe { GetWindowThreadProcessId(h, Some(&mut pid)) };
    (thread, pid)
}

/// Whether a menu of Windows is open on that thread.
fn in_menu(thread: u32) -> bool {
    let mut info = GUITHREADINFO { cbSize: size_of::<GUITHREADINFO>() as u32, ..Default::default() };
    // SAFETY: a query into a struct of the size told. Thread 0 would mean the one in front.
    thread != 0 && unsafe { GetGUIThreadInfo(thread, &mut info) }.is_ok() && (info.flags & (GUI_INMENUMODE | GUI_POPUPMENUMODE)).0 != 0
}

/// Whether a window could be a menu an app draws itself: one with a title bar is not, nor one that is
/// there only to hold others.
fn like_menu(style: u32, size: (i32, i32)) -> bool {
    style & WS_VISIBLE.0 != 0 && style & WS_CAPTION.0 != WS_CAPTION.0 && size.0 >= 24 && size.1 >= 16
}

/// All such windows of a process that are to be seen now.
fn popups(pid: u32) -> Vec<isize> {
    unsafe extern "system" fn each(h: HWND, to: LPARAM) -> BOOL {
        // SAFETY: `to` points to the caller's pair for the duration of the call; the rest are queries.
        unsafe {
            let (pid, all) = &mut *(to.0 as *mut (u32, Vec<isize>));
            let mut r = RECT::default();
            if owner(h).1 == *pid && GetWindowRect(h, &mut r).is_ok() && like_menu(GetWindowLongW(h, GWL_STYLE) as u32, (r.right - r.left, r.bottom - r.top)) {
                all.push(h.0 as isize);
            }
        }
        true.into()
    }
    let mut to = (pid, Vec::new());
    // SAFETY: as above.
    let _ = unsafe { EnumWindows(Some(each), LPARAM((&raw mut to) as isize)) };
    to.1
}

#[cfg(test)]
mod tests {
    use super::{Front::*, Next::*, *};
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows_core::w;

    /// What comes of these looks, one after the other.
    fn all(looks: &[(Front, bool)]) -> Vec<Next> {
        let mut seen = Seen::default();
        looks.iter().map(|l| next(&mut seen, l.0, l.1)).collect()
    }

    #[test]
    fn the_tray_stays_while_the_menu_is_up_and_goes_after_a_pick() {
        // The app comes forward first and shows its menu a moment later.
        assert_eq!(all(&[(Ours, false), (Nobody, false), (App, false), (App, true), (App, true), (App, false), (App, false)]), [Stay, Stay, Stay, Stay, Stay, Stay, Close]);
        // Gone for one look, as between two levels.
        assert_eq!(all(&[(App, true), (App, false), (App, true)]), [Stay; 3]);
        // A menu that does not come forward itself.
        assert_eq!(all(&[(Ours, true), (Ours, false), (Ours, false)]), [Stay, Stay, Close]);
    }

    #[test]
    fn a_click_elsewhere_closes_it_at_once() {
        assert_eq!(all(&[(App, true), (Other, true)]), [Stay, Close]);
        assert_eq!(all(&[(Ours, false), (Other, false)]), [Stay, Close]);
    }

    #[test]
    fn a_click_on_the_tray_keeps_it() {
        let mut seen = Seen { touched: true, ..Default::default() };
        assert_eq!([(App, true), (Ours, true), (Ours, false)].map(|l| next(&mut seen, l.0, l.1)), [Stay, Stay, Free]);
    }

    /// Every way comes to an end, also with an app that has no menu.
    #[test]
    fn an_app_without_a_menu_is_not_waited_for_for_ever() {
        let n = PATIENCE as usize;
        let looks = all(&vec![(Ours, false); n]);
        assert!(looks[..n - 1].iter().all(|l| *l == Stay) && looks[n - 1] == Free);
        // It opened its window instead.
        assert_eq!(all(&vec![(App, false); n])[n - 1], Close);
        assert_eq!(all(&vec![(Nobody, false); n])[n - 1], Close);
    }

    #[test]
    fn an_ordinary_window_is_no_menu() {
        let popup = (WS_POPUP | WS_VISIBLE).0;
        assert!(like_menu(popup, (299, 310)));
        assert!(!like_menu(WS_POPUP.0, (299, 310)) && !like_menu(popup, (1, 1)));
        assert!(!like_menu((WS_OVERLAPPEDWINDOW | WS_VISIBLE).0, (299, 310)));
    }

    /// The menu of an app that draws its own, played by this test far off the screen.
    #[test]
    fn a_menu_the_app_draws_itself_is_found() {
        // SAFETY: windows of this thread, destroyed here.
        unsafe {
            let make = |style: WINDOW_STYLE| CreateWindowExW(WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE, w!("STATIC"), w!(""), style, -30000, -30000, 200, 100, None, None, GetModuleHandleW(None).ok().map(Into::into), None).unwrap();
            let icon = make(WS_POPUP);
            let old = make(WS_POPUP | WS_VISIBLE);
            let target = Target::Hosted(taskbar::tray::Icon { hwnd: icon.0 as isize, ..icon_of_nobody() });
            let up = |theirs: &mut Theirs| theirs.up([theirs.thread; 2]);
            let mut theirs = Theirs::begin(&target, None).unwrap();
            assert!(!up(&mut theirs), "what was there before is no menu");
            let menu = make(WS_POPUP | WS_VISIBLE);
            assert!((0..COMING).all(|_| up(&mut theirs)));
            // The icon again, while its menu is there: that is still no window from before.
            let mut theirs = Theirs::begin(&target, Some(theirs)).unwrap();
            assert!((0..COMING).all(|_| up(&mut theirs)));
            // Picked: the menu goes and a window comes.
            let _ = ShowWindow(menu, SW_HIDE);
            let picked = make(WS_POPUP | WS_VISIBLE);
            assert!(!up(&mut theirs));
            [icon, old, menu, picked].into_iter().for_each(|h| DestroyWindow(h).unwrap());
        }
    }

    fn icon_of_nobody() -> taskbar::tray::Icon {
        taskbar::tray::Icon { hwnd: 0, uid: 1, guid: None, callback: 0, hicon: 0, tip: String::new(), hidden: false, shared: false, show_tip: false, version: 4, promoted: false }
    }
}

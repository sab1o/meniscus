//! Only one menu at a time over all our windows: a window that opens one tells the others, and each
//! of them puts its own away as it does anyway. A window that is left closes its menus by itself; the
//! message is for a menu that opens without taking the focus from there.

use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{FindWindowExW, PostMessageW, RegisterWindowMessageW};
use windows_core::{PCWSTR, w};

/// The windows that have menus. Settings has none.
const CLASSES: [PCWSTR; 9] = [
    w!("meniscus.Dock"),
    w!("meniscus.Desktop"),
    w!("meniscus.Preview"),
    w!("meniscus.Files"),
    w!("meniscus.Pick"),
    w!("meniscus.Tasks"),
    w!("meniscus.Note"),
    w!("meniscus.View"),
    w!("meniscus.Play"),
];

/// The message that a menu opened in one of our windows, which WPARAM names.
pub fn opened() -> u32 {
    // SAFETY: a static name; the same number for every window of the session.
    static MSG: std::sync::LazyLock<u32> = std::sync::LazyLock::new(|| unsafe { RegisterWindowMessageW(w!("meniscus.menu")) });
    *MSG
}

/// Whether `msg` says that a menu opened in another window than `own`, which puts its own away then.
/// The one that opened it keeps it.
pub fn elsewhere(own: HWND, msg: u32, opener: WPARAM) -> bool {
    msg != 0 && msg == opened() && opener.0 != own.0 as usize
}

thread_local! {
    static LAST: std::cell::Cell<(usize, usize)> = const { std::cell::Cell::new((0, 0)) };
}

// If two windows open menus before either drains its queue, the older post must not close the newer menu.
pub fn dismiss(own: HWND, msg: u32, opener: WPARAM, stamp: LPARAM) -> bool {
    elsewhere(own, msg, opener) && LAST.with(|last| {
        let (when, here) = last.get();
        here != own.0 as usize || (stamp.0 as usize, opener.0) > (when, here)
    })
}

/// Tells every other window that `own` opened a menu.
pub fn tell(own: HWND) {
    post(&CLASSES, own);
}

fn post(classes: &[PCWSTR], own: HWND) {
    let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_nanos() as usize;
    LAST.with(|last| last.set((stamp, own.0 as usize)));
    for h in others(windows(classes), own) {
        // SAFETY: a post without pointers; the window may be gone.
        let _ = unsafe { PostMessageW(Some(h), opened(), WPARAM(own.0 as usize), LPARAM(stamp as isize)) };
    }
}

/// Who hears of it.
fn others(mut all: Vec<HWND>, own: HWND) -> Vec<HWND> {
    all.retain(|h| *h != own);
    all
}

fn windows(classes: &[PCWSTR]) -> Vec<HWND> {
    let mut all = Vec::new();
    for class in classes {
        let mut after = None;
        // SAFETY: window lookups; a stale handle only ends them.
        while let Ok(h) = unsafe { FindWindowExW(None, after, *class, None) }
            && !h.is_invalid()
        {
            all.push(h);
            after = Some(h);
        }
    }
    all
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::UI::WindowsAndMessaging::*;

    fn h(n: usize) -> HWND {
        HWND(n as _)
    }

    #[test]
    fn all_but_the_one_that_opened_it_hear_of_it() {
        assert_eq!(others(vec![h(1), h(2), h(3)], h(2)), [h(1), h(3)]);
        assert_eq!(others(vec![h(2)], h(2)), []);
        // A window that is in none of the lists tells all of them.
        assert_eq!(others(vec![h(1), h(3)], h(9)), [h(1), h(3)]);
    }

    #[test]
    fn the_one_that_opened_it_keeps_it() {
        let msg = opened();
        assert!(elsewhere(h(1), msg, WPARAM(2)));
        assert!(!elsewhere(h(2), msg, WPARAM(2)));
        assert!(!elsewhere(h(1), msg + 1, WPARAM(2)) && !elsewhere(h(1), 0, WPARAM(2)));
    }

    #[test]
    fn every_pair_keeps_the_newer_menu_even_with_a_late_post() {
        for a in 1..=10 {
            for b in 1..=10 {
                if a == b { continue; }
                LAST.with(|last| last.set((20, b)));
                assert!(!dismiss(h(b), opened(), WPARAM(a), LPARAM(10)));
                assert!(dismiss(h(a), opened(), WPARAM(b), LPARAM(20)));
                assert!(dismiss(h(b), opened(), WPARAM(a), LPARAM(30)));
            }
        }
    }

    /// Two windows of one class and one of another: each but the opener has the message in its queue.
    #[test]
    fn the_message_reaches_the_other_windows() {
        let classes = [w!("meniscus.TestMenuA"), w!("meniscus.TestMenuB")];
        // SAFETY: windows of this thread, never shown and destroyed here.
        unsafe {
            unsafe extern "system" fn plain(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> windows::Win32::Foundation::LRESULT {
                // SAFETY: as called.
                unsafe { DefWindowProcW(h, m, w, l) }
            }
            let instance = GetModuleHandleW(None).unwrap();
            let make = |class| CreateWindowExW(WINDOW_EX_STYLE(0), class, w!(""), WS_POPUP, 0, 0, 8, 8, None, None, Some(instance.into()), None).unwrap();
            for class in classes {
                RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(plain), hInstance: instance.into(), lpszClassName: class, ..Default::default() });
            }
            let all = [make(classes[0]), make(classes[0]), make(classes[1])];
            post(&classes, all[1]);
            let heard = all.map(|h| {
                let mut msg = MSG::default();
                PeekMessageW(&mut msg, Some(h), opened(), opened(), PM_REMOVE).as_bool() && elsewhere(h, msg.message, msg.wParam)
            });
            assert_eq!(heard, [true, false, true]);
            all.into_iter().for_each(|h| DestroyWindow(h).unwrap());
        }
    }
}

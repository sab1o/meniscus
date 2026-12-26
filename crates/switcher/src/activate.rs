//! Bringing a window of any program to the front.

use windows::Win32::Foundation::HWND;
use windows::Win32::System::Threading::{AttachThreadInput, GetCurrentThreadId};
use windows::Win32::UI::Input::KeyboardAndMouse::{INPUT, INPUT_MOUSE, IsWindowEnabled, SendInput, SetFocus};
use windows::Win32::UI::WindowsAndMessaging::*;

/// Whether the window has the foreground: itself, or by a child of it. One with more rights than ours gets it and
/// stays minimised all the same: that does not count.
fn in_front(h: HWND) -> bool {
    // SAFETY: queries only.
    unsafe {
        let front = GetForegroundWindow();
        // A window its own dialog blocks is as far in front as it can be when that dialog is.
        !IsIconic(h).as_bool() && (front == h || !front.is_invalid() && (GetAncestor(front, GA_ROOT) == h || !IsWindowEnabled(h).as_bool() && GetAncestor(front, GA_ROOTOWNER) == h))
    }
}

/// Brings `h` to the front and gives it the keyboard; a minimised window is restored. A dead handle does nothing.
pub fn activate(h: HWND) {
    // SAFETY: window calls with a handle that may be gone, which only fails them; the queues are parted again.
    unsafe {
        if h.is_invalid() || !IsWindow(Some(h)).as_bool() {
            return;
        }
        // An empty movement of the mouse makes us the program with the last input: Windows lets that one through.
        SendInput(&[INPUT { r#type: INPUT_MOUSE, ..Default::default() }], size_of::<INPUT>() as i32);
        // The app inside the frame, or the program's dialog, takes the keyboard by itself.
        let mut pid = 0;
        GetWindowThreadProcessId(h, Some(&mut pid));
        let _ = AllowSetForegroundWindow(pid);
        if IsIconic(h).as_bool() {
            // One that hangs would keep us waiting.
            let _ = if IsHungAppWindow(h).as_bool() { ShowWindowAsync(h, SW_RESTORE) } else { ShowWindow(h, SW_RESTORE) };
        }
        let _ = SetForegroundWindow(h);
        if in_front(h) {
            return;
        }

        let front = GetForegroundWindow();
        let (ours, theirs) = (GetCurrentThreadId(), GetWindowThreadProcessId(front, None));
        if theirs != 0 && theirs != ours && !IsHungAppWindow(front).as_bool() && AttachThreadInput(ours, theirs, true).as_bool() {
            let _ = BringWindowToTop(h);
            let _ = SetForegroundWindow(h);
            let _ = SetFocus(Some(h));
            let _ = AttachThreadInput(ours, theirs, false);
        }
        if !in_front(h) {
            shelldata::log::line("activate: the last resort");
            SwitchToThisWindow(h, true);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows_core::w;

    #[test]
    fn a_window_that_is_gone_does_nothing() {
        activate(HWND::default());
        activate(HWND(0x7FFF_FFF0 as _));
    }

    #[test]
    #[ignore = "takes the foreground for a moment"]
    fn the_hinder_one_comes_to_the_front() {
        // SAFETY: windows and messages of this thread; the window in front before gets the foreground back.
        unsafe {
            let before = GetForegroundWindow();
            let make = |x| CreateWindowExW(WS_EX_TOOLWINDOW, w!("Static"), w!("test"), WS_OVERLAPPEDWINDOW | WS_VISIBLE, x, 0, 200, 100, None, None, None, None).unwrap();
            let (one, two) = (make(0), make(220));
            let serve = || {
                let end = std::time::Instant::now() + std::time::Duration::from_millis(300);
                let mut m = MSG::default();
                while std::time::Instant::now() < end {
                    while PeekMessageW(&mut m, None, 0, 0, PM_REMOVE).as_bool() {
                        DispatchMessageW(&m);
                    }
                    std::thread::sleep(std::time::Duration::from_millis(5));
                }
            };
            let mut went = Vec::new();
            for h in [one, two, one] {
                activate(h);
                serve();
                went.push(in_front(h));
            }
            let _ = ShowWindow(two, SW_MINIMIZE);
            serve();
            activate(two);
            serve();
            went.push(in_front(two) && !IsIconic(two).as_bool());
            DestroyWindow(one).unwrap();
            DestroyWindow(two).unwrap();
            activate(before);
            println!("in front: {went:?}");
            assert!(went.iter().all(|w| *w));
        }
    }
}

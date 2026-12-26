//! A frame clock for windows that animate from their message loop: a `WM_TIMER` at the screen's own
//! next frame. `SetTimer` cannot do it, since it fires every 15.6 ms at best, about every third
//! frame of a 165 Hz screen, and drifts against all of them.
//!
//! One thread serves every window of the process. It sleeps while nobody waits for a frame.

use std::sync::{Condvar, Mutex, Once};
use std::time::Duration;
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::Graphics::Dwm::DwmFlush;
use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_TIMER};

/// The windows waiting for the next frame, and their timer's id.
static WAITING: Mutex<Vec<(isize, usize)>> = Mutex::new(Vec::new());
static ASKED: Condvar = Condvar::new();

/// Sends `WM_TIMER` with `timer` to `hwnd` once, at the next frame. Ask again from the handler to
/// go on: a window that is late then gets fewer frames instead of a queue of them.
pub fn next(hwnd: HWND, timer: usize) {
    static CLOCK: Once = Once::new();
    CLOCK.call_once(|| {
        let _ = std::thread::Builder::new().name("frames".into()).spawn(tick);
    });
    let mut waiting = WAITING.lock().unwrap_or_else(|e| e.into_inner());
    let me = (hwnd.0 as isize, timer);
    if !waiting.contains(&me) {
        waiting.push(me);
        ASKED.notify_one();
    }
}

/// Takes the request back. One already on its way still arrives, as with `KillTimer`.
pub fn cancel(hwnd: HWND, timer: usize) {
    WAITING.lock().unwrap_or_else(|e| e.into_inner()).retain(|w| *w != (hwnd.0 as isize, timer));
}

fn tick() {
    loop {
        drop(ASKED.wait_while(WAITING.lock().unwrap_or_else(|e| e.into_inner()), |w| w.is_empty()));
        // SAFETY: waits for the compositor's next frame.
        if unsafe { DwmFlush() }.is_err() {
            std::thread::sleep(Duration::from_millis(16));
        }
        for (hwnd, timer) in std::mem::take(&mut *WAITING.lock().unwrap_or_else(|e| e.into_inner())) {
            // SAFETY: a posted message; a window that is gone refuses it.
            let _ = unsafe { PostMessageW(Some(HWND(hwnd as _)), WM_TIMER, WPARAM(timer), LPARAM(0)) };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;
    use windows::Win32::UI::WindowsAndMessaging::*;
    use windows_core::w;

    #[test]
    fn a_window_gets_one_message_for_each_request_and_none_once_it_stops() {
        // SAFETY: a message-only window of this thread.
        unsafe {
            let hwnd = CreateWindowExW(WINDOW_EX_STYLE(0), w!("STATIC"), None, WINDOW_STYLE(0), 0, 0, 0, 0, Some(HWND_MESSAGE), None, None, None).unwrap();
            let count = |limit: Duration| {
                let (t, mut n, mut msg) = (Instant::now(), 0, MSG::default());
                while t.elapsed() < limit {
                    while PeekMessageW(&mut msg, Some(hwnd), WM_TIMER, WM_TIMER, PM_REMOVE).as_bool() {
                        assert_eq!(msg.wParam.0, 7);
                        n += 1;
                    }
                    std::thread::sleep(Duration::from_millis(1));
                }
                n
            };
            // With the screens off Windows makes only some four frames a second.
            let _ = DwmFlush();
            let t = Instant::now();
            let _ = DwmFlush();
            let frames = Duration::from_millis(150).max(t.elapsed() * 3);
            next(hwnd, 7);
            next(hwnd, 7);
            assert_eq!(count(frames), 1);
            next(hwnd, 7);
            cancel(hwnd, 7);
            assert!(count(frames) <= 1);
            assert_eq!(count(frames), 0);
            DestroyWindow(hwnd).unwrap();
        }
    }
}

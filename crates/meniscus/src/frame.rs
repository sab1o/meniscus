//! The frame Windows keeps round a window of ours: none of it is drawn, yet the window has Windows'
//! shadow, larger while it is the active one. The corners and the hairline are our own (`Surface::window`):
//! those of Windows are far tighter than what stands in them.

use render::{Device, Surface};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::Graphics::Dwm::*;
use windows::Win32::UI::Controls::MARGINS;
use windows::Win32::UI::WindowsAndMessaging::{DefWindowProcW, PostMessageW, WM_CLOSE, WM_NCACTIVATE};

/// The rim of a dark window, red lowest: it stands off from a dark one behind it.
const RIM: u32 = 0x004E_4A4A;

/// For a window just made, whose `WM_NCCALCSIZE` leaves it no frame.
pub fn dress(hwnd: HWND, dark: bool) {
    // SAFETY: our own window.
    let _ = unsafe { DwmExtendFrameIntoClientArea(hwnd, &MARGINS { cyTopHeight: 1, ..Default::default() }) };
    set(hwnd, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_DONOTROUND);
    set(hwnd, DWMWA_BORDER_COLOR, DWMWA_COLOR_NONE);
    set(hwnd, DWMWA_USE_IMMERSIVE_DARK_MODE, i32::from(dark));
}

/// What a window with a frame is drawn on.
pub fn surface(dev: &Device, hwnd: HWND, (w, h): (u32, u32), dark: bool) -> windows_core::Result<Surface> {
    let made = Surface::window(dev, hwnd, w, h)?;
    rim(&made, hwnd, dark);
    Ok(made)
}

fn set<T>(hwnd: HWND, what: DWMWINDOWATTRIBUTE, value: T) {
    // SAFETY: a plain value of the size told, for our own window. Windows 10 refuses those it lacks.
    let _ = unsafe { DwmSetWindowAttribute(hwnd, what, (&raw const value).cast(), size_of::<T>() as u32) };
}

/// The hairline round the window: a light one in the dark, none in the light.
pub fn rim(on: &Surface, hwnd: HWND, dark: bool) {
    set(hwnd, DWMWA_USE_IMMERSIVE_DARK_MODE, i32::from(dark));
    on.rim(dark.then_some(RIM));
}

/// Whether Windows animates this window as it opens, shrinks, grows and closes.
pub fn transitions(hwnd: HWND, on: bool) {
    set(hwnd, DWMWA_TRANSITIONS_FORCEDISABLED, i32::from(!on));
}

/// `WM_NCACTIVATE`: Windows has to hear of it to give the shadow of an active window or of one behind.
/// The -1 keeps it from painting a frame.
pub fn activate(hwnd: HWND, wparam: WPARAM) -> LRESULT {
    // SAFETY: passes our own window's message on.
    unsafe { DefWindowProcW(hwnd, WM_NCACTIVATE, wparam, LPARAM(-1)) }
}

/// Has a window of ours close, once what goes on now is done. Not by the command of its frame: Windows
/// drops that while a mouse button is held, as in the second click of two.
pub fn close(hwnd: HWND) {
    // SAFETY: a post without pointers to our own window.
    let _ = unsafe { PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0)) };
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::UI::Input::KeyboardAndMouse::{ReleaseCapture, SetCapture};
    use windows::Win32::UI::WindowsAndMessaging::*;
    use windows_core::w;

    #[test]
    fn it_closes_while_the_button_is_held() {
        // SAFETY: a window of this thread, never shown.
        unsafe {
            let make = || CreateWindowExW(WINDOW_EX_STYLE(0), w!("STATIC"), w!(""), WS_OVERLAPPEDWINDOW, 0, 0, 90, 90, None, None, None, None).unwrap();
            let run = || {
                let mut m = MSG::default();
                while PeekMessageW(&mut m, None, 0, 0, PM_REMOVE).as_bool() {
                    DispatchMessageW(&m);
                }
            };
            let h = make();
            SetCapture(h);
            PostMessageW(Some(h), WM_SYSCOMMAND, WPARAM(SC_CLOSE as usize), LPARAM(0)).unwrap();
            run();
            println!("by its frame's command: closed {}", !IsWindow(Some(h)).as_bool());
            if IsWindow(Some(h)).as_bool() {
                SetCapture(h);
                close(h);
                run();
            }
            assert!(!IsWindow(Some(h)).as_bool());
            let _ = ReleaseCapture();
        }
    }
}

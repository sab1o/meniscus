//! How windows of ours come and go. They open with a short fade of their own: what is in them can be read at
//! once, while Windows' animation takes a quarter of a second first. They shrink and close as Windows has it,
//! and where its animation is off they fade by themselves, by our own setting.

use std::cell::{Cell, RefCell};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Instant;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::DwmFlush;
use windows::Win32::Graphics::Gdi::{RDW_FRAME, RDW_INVALIDATE, RedrawWindow};
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::WindowsAndMessaging::*;

/// The next picture of a motion is due.
pub const STEP: u32 = WM_APP + 60;

#[derive(Clone, Copy, PartialEq)]
enum Way {
    In,
    Close,
    Shrink,
}

#[derive(Clone, Copy)]
struct Motion {
    way: Way,
    since: Instant,
    /// Where the window stands.
    home: (i32, i32),
    /// How far it moves; a maximised window only fades.
    by: f32,
    /// How much of it was there when this began.
    from: f32,
}

/// What the thread beside the window has to know of a motion: the way, since when, and from where.
type Shared = Arc<Mutex<(Way, Instant, f32)>>;

/// How much of a window is there, so long after it began to come.
fn coming(since: Instant, from: f32) -> f32 {
    let t = (since.elapsed().as_secs_f32() * render::style::pace() / 0.18).min(1.0);
    from + (1.0 - from) * (1.0 - (1.0 - t).powi(3))
}

thread_local! {
    static TOLD: RefCell<Option<Shared>> = const { RefCell::new(None) };
    // A window of ours has its thread to itself.
    static MOTION: Cell<Option<Motion>> = const { Cell::new(None) };
    static SEEN: Cell<f32> = const { Cell::new(1.0) };
}

/// Whether Windows animates windows as they open, shrink and close.
pub fn windows_does() -> bool {
    let mut a = ANIMATIONINFO { cbSize: size_of::<ANIMATIONINFO>() as u32, ..Default::default() };
    // SAFETY: fills a local of the size told.
    unsafe { SystemParametersInfoW(SPI_GETANIMATION, a.cbSize, Some((&raw mut a).cast()), SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0)) }.is_ok() && a.iMinAnimate != 0
}

/// Has Windows animate the windows of every app, or not: Windows' own setting, kept by it.
pub fn have_windows(on: bool) {
    let mut a = ANIMATIONINFO { cbSize: size_of::<ANIMATIONINFO>() as u32, iMinAnimate: i32::from(on) };
    // SAFETY: reads a local of the size told.
    let _ = unsafe { SystemParametersInfoW(SPI_SETANIMATION, a.cbSize, Some((&raw mut a).cast()), SPIF_UPDATEINIFILE | SPIF_SENDCHANGE) };
}

/// Whether windows also shrink, close and come back by our own setting.
fn ours() -> bool {
    render::style::motion() && !windows_does()
}

/// Whether windows fade in as they open.
pub fn fades() -> bool {
    render::style::motion()
}

/// Windows' own animation, as it is set: off while a window opens, for that has ours.
fn native(hwnd: HWND) {
    crate::frame::transitions(hwnd, render::style::motion() && windows_does());
}

fn alpha(hwnd: HWND, seen: f32) {
    SEEN.set(seen);
    if seen >= 1.0 {
        return layered(hwnd, false);
    }
    layered(hwnd, true);
    opacity(hwnd, seen);
}

fn opacity(hwnd: HWND, seen: f32) -> bool {
    // SAFETY: our own layered window.
    unsafe { SetLayeredWindowAttributes(hwnd, COLORREF(0), (seen.clamp(0.0, 1.0) * 255.0).round() as u8, LWA_ALPHA) }.is_ok()
}

/// Layered only while it fades: at rest a window is a plain one, which Windows frames with its shadow.
fn layered(hwnd: HWND, on: bool) {
    // SAFETY: the style of our own window.
    unsafe {
        let is = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
        let bit = WS_EX_LAYERED.0 as isize;
        if (is & bit != 0) == on {
            return;
        }
        SetWindowLongPtrW(hwnd, GWL_EXSTYLE, is ^ bit);
        if on {
            // Not to be seen until it is told how much.
            opacity(hwnd, 1.0);
        } else {
            let _ = RedrawWindow(Some(hwnd), None, None, RDW_INVALIDATE | RDW_FRAME);
        }
    }
}

fn begin(hwnd: HWND, way: Way) {
    let mut r = RECT::default();
    // SAFETY: plain queries of our own window.
    let (still, scale) = unsafe {
        let _ = GetWindowRect(hwnd, &mut r);
        (IsZoomed(hwnd).as_bool() || IsIconic(hwnd).as_bool(), GetDpiForWindow(hwnd).max(96) as f32 / 96.0)
    };
    let home = MOTION.get().map_or((r.left, r.top), |m| m.home);
    let by = match way {
        _ if still => 0.0,
        Way::In => 14.0,
        Way::Close => 8.0,
        Way::Shrink => 44.0,
    };
    let now = (way, Instant::now(), SEEN.get());
    let running = MOTION.replace(Some(Motion { way, since: now.1, home, by: by * scale, from: now.2 })).is_some();
    if running && let Some(told) = TOLD.with_borrow(Clone::clone) {
        *told.lock().unwrap_or_else(PoisonError::into_inner) = now;
        return;
    }
    let told = Shared::new(Mutex::new(now));
    TOLD.set(Some(told.clone()));
    let to = hwnd.0 as isize;
    // Told once a refresh, so nothing here waits for the screen.
    std::thread::spawn(move || {
        loop {
            // SAFETY: waits for the compositor; posts to a window that may be gone, which ends this.
            unsafe {
                if DwmFlush().is_err() {
                    std::thread::sleep(std::time::Duration::from_millis(8));
                }
                let hwnd = HWND(to as _);
                // The window is busy with what it is going to show: it comes evenly all the same.
                {
                    let told = told.lock().unwrap_or_else(PoisonError::into_inner);
                    if told.0 == Way::In {
                        opacity(hwnd, coming(told.1, told.2));
                    }
                }
                if GetPropW(hwnd, windows_core::w!("meniscus.moves")).is_invalid() || PostMessageW(Some(hwnd), STEP, WPARAM(0), LPARAM(0)).is_err() {
                    break;
                }
            }
        }
    });
}

fn mark(hwnd: HWND, on: bool) {
    // SAFETY: a property of our own window, taken off before the window goes.
    unsafe {
        if on {
            let _ = SetPropW(hwnd, windows_core::w!("meniscus.moves"), Some(HANDLE(1 as _)));
        } else {
            let _ = RemovePropW(hwnd, windows_core::w!("meniscus.moves"));
        }
    }
}

fn start(hwnd: HWND, way: Way) {
    mark(hwnd, true);
    begin(hwnd, way);
}

/// Shows a window made with `WS_EX_LAYERED` for the first time.
pub fn open(hwnd: HWND) {
    let fades = fades();
    crate::frame::transitions(hwnd, false);
    alpha(hwnd, if fades { 0.0 } else { 1.0 });
    // SAFETY: our own window.
    let _ = unsafe { ShowWindow(hwnd, SW_SHOWNORMAL) };
    if fades {
        start(hwnd, Way::In);
    }
}

/// Shows it without anything to be seen yet, which takes Windows a while. False where nothing moves:
/// then it has to come with its picture.
pub fn open_unseen(hwnd: HWND) -> bool {
    let fades = fades();
    if fades {
        crate::frame::transitions(hwnd, false);
        // Made active later: that is what takes long.
        alpha(hwnd, 0.0);
        // SAFETY: our own window.
        let _ = unsafe { ShowWindow(hwnd, SW_SHOWNA) };
    }
    fades
}

/// Now it is seen. The thread of the window may have other things to do: it fades without it, and stands still.
pub fn open_alone(hwnd: HWND) {
    if !fades() {
        crate::frame::transitions(hwnd, false);
        alpha(hwnd, 1.0);
        // SAFETY: our own window.
        let _ = unsafe { ShowWindow(hwnd, SW_SHOWNORMAL) };
        return;
    }
    SEEN.set(1.0);
    let to = hwnd.0 as isize;
    std::thread::spawn(move || {
        let since = Instant::now();
        loop {
            let t = (since.elapsed().as_secs_f32() * render::style::pace() / 0.12).min(1.0);
            // SAFETY: a window that may be gone, or that began to go by itself: then this ends.
            unsafe {
                let hwnd = HWND(to as _);
                if !GetPropW(hwnd, windows_core::w!("meniscus.moves")).is_invalid() || !opacity(hwnd, 1.0 - (1.0 - t).powi(3)) {
                    break;
                }
                if t >= 1.0 {
                    // Its own thread takes the fade away, when it has the time.
                    let _ = PostMessageW(Some(hwnd), STEP, WPARAM(0), LPARAM(0));
                    break;
                }
                if DwmFlush().is_err() {
                    std::thread::sleep(std::time::Duration::from_millis(8));
                }
            }
        }
    });
}

fn step(hwnd: HWND) {
    // None under way: a fade another thread ran is over.
    let Some(m) = MOTION.get() else {
        alpha(hwnd, SEEN.get());
        return native(hwnd);
    };
    let long = if m.way == Way::In { 0.18 } else { 0.13 };
    let t = (m.since.elapsed().as_secs_f32() * render::style::pace() / long).min(1.0);
    let (seen, off) = match m.way {
        Way::In => {
            (coming(m.since, m.from), m.by * (1.0 - t).powi(3))
        }
        _ => (m.from * (1.0 - t), m.by * t * t),
    };
    let to = |off: f32| {
        // SAFETY: moves our own window, no more.
        let _ = unsafe { SetWindowPos(hwnd, None, m.home.0, m.home.1 + off.round() as i32, 0, 0, SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE) };
    };
    alpha(hwnd, seen);
    if m.by != 0.0 {
        to(off);
    }
    if t < 1.0 {
        return;
    }
    MOTION.set(None);
    mark(hwnd, false);
    // SAFETY: our own window, faded out.
    unsafe {
        match m.way {
            Way::In => native(hwnd),
            Way::Close => drop(DestroyWindow(hwnd)),
            Way::Shrink => {
                if m.by != 0.0 {
                    to(0.0);
                }
                let _ = ShowWindow(hwnd, SW_MINIMIZE);
                alpha(hwnd, 1.0);
            }
        }
    }
}

/// One that is still coming is there at once.
fn came(hwnd: HWND) {
    if MOTION.get().is_some_and(|m| m.way == Way::In) {
        MOTION.set(None);
        mark(hwnd, false);
        alpha(hwnd, 1.0);
        native(hwnd);
    }
}

/// Messages about coming and going. True where nothing more is to be done.
pub fn tells(hwnd: HWND, msg: u32, wparam: WPARAM) -> bool {
    match msg {
        STEP => {
            step(hwnd);
            true
        }
        WM_CLOSE if MOTION.get().is_some_and(|m| m.way == Way::Close) => true,
        // SAFETY: a plain query.
        WM_CLOSE if !unsafe { IsIconic(hwnd) }.as_bool() => {
            if ours() {
                start(hwnd, Way::Close);
                true
            } else {
                native(hwnd);
                false
            }
        }
        // SAFETY: a plain query.
        WM_SYSCOMMAND if wparam.0 as u32 & 0xfff0 == SC_MINIMIZE && !unsafe { IsIconic(hwnd) }.as_bool() => {
            if ours() {
                if MOTION.get().is_none_or(|m| m.way == Way::In) {
                    start(hwnd, Way::Shrink);
                }
                true
            } else {
                came(hwnd);
                native(hwnd);
                false
            }
        }
        // About to be restored, by whoever.
        WM_QUERYOPEN if ours() => {
            alpha(hwnd, 0.0);
            false
        }
        WM_SIZE if wparam.0 != SIZE_MINIMIZED as usize && SEEN.get() == 0.0 && MOTION.get().is_none() => {
            start(hwnd, Way::In);
            false
        }
        // In the user's hand it is there at once.
        WM_ENTERSIZEMOVE => {
            came(hwnd);
            false
        }
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::Graphics::Dwm::{DWMWA_NCRENDERING_ENABLED, DwmGetWindowAttribute};
    use windows_core::{BOOL, w};

    /// What Windows needs to give a window of ours its shadow: read off one that is never shown.
    #[test]
    fn a_window_at_rest_is_a_plain_framed_one() {
        // SAFETY: a window of this thread, made, asked about and taken away again.
        unsafe {
            let hwnd = CreateWindowExW(WS_EX_NOREDIRECTIONBITMAP | WS_EX_LAYERED, w!("STATIC"), w!(""), WS_OVERLAPPEDWINDOW, 0, 0, 400, 300, None, None, None, None).unwrap();
            crate::frame::dress(hwnd, true);
            let layered = || GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32 & WS_EX_LAYERED.0 != 0;
            alpha(hwnd, 0.5);
            assert!(layered(), "no fading without it");
            alpha(hwnd, 1.0);
            assert!(!layered());
            let mut framed = BOOL(0);
            DwmGetWindowAttribute(hwnd, DWMWA_NCRENDERING_ENABLED, (&raw mut framed).cast(), 4).unwrap();
            assert!(framed.as_bool(), "Windows frames it");
            assert!(!IsWindowVisible(hwnd).as_bool());
            DestroyWindow(hwnd).unwrap();
        }
    }
}

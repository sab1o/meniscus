//! Who has the keyboard, and the keys of a paste.

use std::time::{Duration, Instant};
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::System::Threading::{AttachThreadInput, GetCurrentThreadId};
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

/// How long another program gets for its part.
const PATIENCE: Duration = Duration::from_millis(400);
const LOOK_EVERY: Duration = Duration::from_millis(5);

/// Looks again and again until it is so. Says whether it became so in time.
fn until(so: impl Fn() -> bool) -> bool {
    let end = Instant::now() + PATIENCE;
    while !so() {
        if Instant::now() >= end {
            return false;
        }
        std::thread::sleep(LOOK_EVERY);
    }
    true
}

fn in_front(h: HWND) -> bool {
    // SAFETY: a query.
    unsafe { GetForegroundWindow() == h }
}

/// Sends all of them or says no.
pub(crate) fn send(keys: &[INPUT]) -> bool {
    // SAFETY: whole inputs, whose size is told.
    unsafe { SendInput(keys, size_of::<INPUT>() as i32) as usize == keys.len() }
}

/// Our own window comes to the front with the keyboard. For the thread of that window.
pub fn take_foreground(h: HWND) -> bool {
    if h.is_invalid() {
        return false;
    }
    if in_front(h) {
        return true;
    }
    // Windows gives the foreground only to the program with the last input: a movement by nothing makes us that.
    send(&[INPUT { r#type: INPUT_MOUSE, ..Default::default() }]);
    // SAFETY: window calls on this thread; the queues are parted again.
    unsafe {
        let _ = SetForegroundWindow(h);
        if in_front(h) {
            return true;
        }
        let front = GetForegroundWindow();
        let (ours, theirs) = (GetCurrentThreadId(), GetWindowThreadProcessId(front, None));
        // One that hangs would take us along.
        if theirs != 0 && theirs != ours && !IsHungAppWindow(front).as_bool() && AttachThreadInput(ours, theirs, true).as_bool() {
            let _ = SetForegroundWindow(h);
            let _ = SetFocus(Some(h));
            let _ = AttachThreadInput(ours, theirs, false);
        }
    }
    in_front(h)
}

/// The window of another program comes to the front again.
pub(crate) fn give_foreground(h: HWND) -> bool {
    if h.is_invalid() {
        return false;
    }
    if in_front(h) {
        return true;
    }
    let to = h.0 as isize;
    // The call waits for as long as that program hangs: it does so on a thread of its own.
    let asked = std::thread::Builder::new().name("foreground".into()).spawn(move || {
        // SAFETY: a window that is gone only fails the call.
        let _ = unsafe { SetForegroundWindow(HWND(to as _)) };
    });
    asked.is_ok() && until(|| in_front(h))
}

/// The app inside a store app's frame is another process and gets the keyboard a moment after the frame came
/// to the front; keys sent before are lost. Waits for that, for other windows not at all.
pub(crate) fn settle(h: HWND) {
    let mut class = [0u16; 32];
    // SAFETY: writes into the buffer.
    let n = unsafe { GetClassNameW(h, &mut class) } as usize;
    if String::from_utf16_lossy(&class[..n]) != "ApplicationFrameWindow" {
        return;
    }
    // SAFETY: a query.
    let thread = unsafe { GetWindowThreadProcessId(h, None) };
    let focus = || {
        let mut info = GUITHREADINFO { cbSize: size_of::<GUITHREADINFO>() as u32, ..Default::default() };
        // SAFETY: writes into the structure, whose size it is told.
        unsafe { GetGUIThreadInfo(thread, &mut info) }.ok()?;
        Some(info.hwndFocus).filter(|f| !f.is_invalid() && *f != h)
    };
    if until(|| focus().is_some())
        && let Some(inside) = focus()
    {
        // Once it answers, it has dealt with the change.
        // SAFETY: a message without content, and with a limit.
        unsafe { SendMessageTimeoutW(inside, WM_NULL, WPARAM(0), LPARAM(0), SMTO_ABORTIFHUNG, PATIENCE.as_millis() as u32, None) };
    }
}

/// Keys that would turn Ctrl+V into something else.
const MODIFIERS: [VIRTUAL_KEY; 8] = [VK_LSHIFT, VK_RSHIFT, VK_LCONTROL, VK_RCONTROL, VK_LMENU, VK_RMENU, VK_LWIN, VK_RWIN];

fn key(vk: VIRTUAL_KEY, up: bool) -> INPUT {
    let mut flags = if up { KEYEVENTF_KEYUP } else { KEYBD_EVENT_FLAGS(0) };
    if [VK_RCONTROL, VK_RMENU, VK_LWIN, VK_RWIN].contains(&vk) {
        flags |= KEYEVENTF_EXTENDEDKEY;
    }
    // Some programs read only this one.
    // SAFETY: a look into the table of the keyboard.
    let scan = unsafe { MapVirtualKeyW(vk.0 as u32, MAPVK_VK_TO_VSC) } as u16;
    INPUT { r#type: INPUT_KEYBOARD, Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: vk, wScan: scan, dwFlags: flags, ..Default::default() } } }
}

/// Ctrl+V, after those modifiers that are held were let go.
fn paste_keys(held: impl Fn(VIRTUAL_KEY) -> bool) -> Vec<INPUT> {
    let mut keys: Vec<INPUT> = MODIFIERS.into_iter().filter(|&m| held(m)).map(|m| key(m, true)).collect();
    keys.extend([(VK_LCONTROL, false), (VK_V, false), (VK_V, true), (VK_LCONTROL, true)].map(|(k, up)| key(k, up)));
    keys
}

/// Ctrl+V for the window in front. All at once, so that nothing gets in between.
pub(crate) fn paste() -> bool {
    // SAFETY: a query; the highest bit means held.
    send(&paste_keys(|k| unsafe { GetAsyncKeyState(k.0 as i32) } < 0))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_window_gets_nothing() {
        let begin = Instant::now();
        assert!(!give_foreground(HWND::default()) && !take_foreground(HWND::default()));
        assert!(begin.elapsed() < Duration::from_millis(50));
        settle(HWND::default());
    }

    fn told(held: &[VIRTUAL_KEY]) -> Vec<(VIRTUAL_KEY, bool)> {
        let keys = paste_keys(|k| held.contains(&k));
        keys.iter()
            .map(|i| {
                assert_eq!(i.r#type, INPUT_KEYBOARD);
                // SAFETY: all of them are keys.
                let k = unsafe { i.Anonymous.ki };
                assert!(k.wScan != 0);
                (k.wVk, k.dwFlags.contains(KEYEVENTF_KEYUP))
            })
            .collect()
    }

    #[test]
    fn held_keys_are_let_go_before_the_paste() {
        let paste = [(VK_LCONTROL, false), (VK_V, false), (VK_V, true), (VK_LCONTROL, true)];
        assert_eq!(told(&[]), paste);
        let with_shift = told(&[VK_LSHIFT]);
        assert_eq!((with_shift[0], &with_shift[1..]), ((VK_LSHIFT, true), &paste[..]));
        assert_eq!(told(&[VK_RMENU, VK_LWIN]).len(), 6);
    }
}

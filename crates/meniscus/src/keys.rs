//! Alt+Tab and the keys of the shell (Win and a letter), taken before Windows sees them, for as long as this program runs. A thread of
//! its own holds the hook: a key never waits for a frame.

use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU32, AtomicU64, Ordering::Relaxed};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::SystemInformation::GetTickCount;
use windows::Win32::System::Com::{CLSCTX_INPROC_HANDLER, CLSCTX_LOCAL_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx, CoUninitialize};
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows_core::{HRESULT, IUnknown, IUnknown_Vtbl, interface};

/// To the window given to [`listen`]; wParam is one of the numbers below.
pub const WM_KEYS: u32 = WM_APP + 40;
pub const NEXT: usize = 0;
pub const PREV: usize = 1;
pub const DONE: usize = 2;
pub const CANCEL: usize = 3;
pub const UP: usize = 4;
pub const DOWN: usize = 5;
pub const CLIPS: usize = 6;
/// The Windows key alone.
pub const HOME: usize = 7;
/// Win+Tab.
pub const ALL: usize = 8;
pub const FILES: usize = 9;
pub const DESKTOP: usize = 10;
pub const SETTINGS: usize = 11;
pub const SEARCH: usize = 12;
pub const NOW: usize = 13;
pub const TOOLS: usize = 14;
pub const RUN: usize = 15;
/// The keys of the volume. They go no further: Windows would show a box of its own.
pub const LOUDER: usize = 16;
pub const QUIETER: usize = 17;
pub const MUTE: usize = 18;
/// Ctrl+Shift+Esc.
pub const TASKS: usize = 19;
/// Win+. and Win+;.
pub const EMOJI: usize = 20;
/// Win+T (dock apps) and Win+B (dock corner).
pub const DOCK_APPS: usize = 21;
pub const DOCK_CORNER: usize = 22;
/// Windows' own Win+Ctrl+Left/Right virtual desktop switch (passed through to Windows).
pub const DESK_PREV: usize = 23;
pub const DESK_NEXT: usize = 24;
/// The keys that save the last moments, see [`clips_with`].
pub const REPLAY: usize = 25;
/// To the window given to [`listen`]: the next keys are picked for the window in wParam; 0: they are not any more.
pub const WM_CATCH: u32 = WM_APP + 55;
/// To that window: the keys, see [`crate::chord`].
pub const WM_CAUGHT: u32 = WM_APP + 56;

/// What saves the last moments, 0 while they are not kept.
static CLIPS_WITH: AtomicU32 = AtomicU32::new(0);
static CATCHES: AtomicIsize = AtomicIsize::new(0);
/// The key that was picked or that saved, for as long as it is held: it does nothing else and does not do it twice.
static SPENT: AtomicU32 = AtomicU32::new(0);

pub fn clips_with(chord: u32) {
    CLIPS_WITH.store(chord, Relaxed);
}

/// From another process: the next keys are for `window`, or not any more.
pub fn ask(window: HWND, on: bool) {
    // SAFETY: a lookup and a post without pointers.
    unsafe {
        if let Ok(dock) = FindWindowW(windows_core::w!("meniscus.Dock"), None) {
            let _ = PostMessageW(Some(dock), WM_CATCH, WPARAM(if on { window.0 as usize } else { 0 }), LPARAM(0));
        }
    }
}

pub fn catches(window: isize) {
    CATCHES.store(window, Relaxed);
}

/// Keys that are picked in Settings, or that save the last moments. True: they go no further.
fn chosen(vk: VIRTUAL_KEY) -> bool {
    if SPENT.load(Relaxed) == u32::from(vk.0) {
        return true;
    }
    let (catches, clips) = (CATCHES.load(Relaxed), CLIPS_WITH.load(Relaxed));
    if catches == 0 && clips == 0 {
        return false;
    }
    let chord = crate::chord::of(vk, CTRL.load(Relaxed), ALT.load(Relaxed), SHIFT.load(Relaxed), WIN.load(Relaxed));
    // SAFETY: a plain query.
    let picks = catches != 0 && unsafe { GetForegroundWindow() }.0 as isize == catches;
    if !picks && chord != clips {
        return false;
    }
    if chord & (crate::chord::WIN | crate::chord::ALT) != 0 {
        mask();
    }
    SPENT.store(vk.0.into(), Relaxed);
    TAKEN.add(vk.0);
    if picks {
        // SAFETY: a post without pointers to a window that may be gone.
        let _ = unsafe { PostMessageW(Some(HWND(catches as _)), WM_CAUGHT, WPARAM(chord as usize), LPARAM(0)) };
    } else {
        post(REPLAY);
    }
    true
}
/// Win and a number, from 1: that app of the dock. With Shift a new window of it.
pub const APP: usize = 100;
pub const ANOTHER: usize = 200;

static STAYS: AtomicBool = AtomicBool::new(false);
/// The Windows key went down and nothing else since.
static ALONE: AtomicBool = AtomicBool::new(false);

static TARGET: AtomicIsize = AtomicIsize::new(0);
static ALT: AtomicBool = AtomicBool::new(false);
static WIN: AtomicBool = AtomicBool::new(false);
static SHIFT: AtomicBool = AtomicBool::new(false);
static CTRL: AtomicBool = AtomicBool::new(false);
static SWITCHING: AtomicBool = AtomicBool::new(false);
/// Keys whose press was taken: their releases are taken too (one bit per VK 0..=255).
struct Taken([AtomicU64; 4]);

impl Taken {
    const fn new() -> Self {
        Self([const { AtomicU64::new(0) }; 4])
    }

    fn slot(vk: u16) -> Option<(usize, u64)> {
        (vk < 256).then(|| ((vk / 64) as usize, 1u64 << (vk % 64)))
    }

    fn add(&self, vk: u16) {
        if let Some((i, bit)) = Self::slot(vk) {
            self.0[i].fetch_or(bit, Relaxed);
        }
    }

    fn has(&self, vk: u16) -> bool {
        Self::slot(vk).is_some_and(|(i, bit)| self.0[i].load(Relaxed) & bit != 0)
    }

    fn take(&self, vk: u16) -> bool {
        Self::slot(vk).is_some_and(|(i, bit)| self.0[i].fetch_and(!bit, Relaxed) & bit != 0)
    }

    fn clear(&self) {
        for word in &self.0 {
            word.store(0, Relaxed);
        }
    }
}

static TAKEN: Taken = Taken::new();
/// Marks the keys sent from here.
const OURS: usize = 0x4D45_4E49;

/// When the hook last heard the Windows key go down.
static HEARD: AtomicU32 = AtomicU32::new(0);
/// The window that was in front when the keys were taken from it, see [`unheard`].
static BEHIND: AtomicIsize = AtomicIsize::new(0);
/// The Windows key as a hotkey: Windows tells of it even over a program that runs as administrator.
pub const WIN_KEY: usize = 0x4D44;

pub fn alt_down() -> bool {
    ALT.load(Relaxed)
}

pub fn clear_switching() {
    SWITCHING.store(false, Relaxed);
    STAYS.store(false, Relaxed);
}

pub fn listen(target: HWND) {
    if TARGET.swap(target.0 as isize, Relaxed) != 0 {
        // The hook is there; its keys go to the new window.
        return;
    }
    let _ = std::thread::Builder::new().name("keys".into()).spawn(|| {
        // SAFETY: a hook of this thread, which pumps its messages until the program ends.
        unsafe {
            let Ok(hook) = SetWindowsHookExW(WH_KEYBOARD_LL, Some(hook), None, 0) else { return };
            let mut msg = MSG::default();
            while GetMessageW(&mut msg, None, 0, 0).as_bool() {
                DispatchMessageW(&msg);
            }
            let _ = UnhookWindowsHookEx(hook);
        }
    });
}

/// Asks to be told of the Windows key where the hook is deaf.
pub fn watch_win(hwnd: HWND) {
    for (i, key) in [VK_LWIN, VK_RWIN].into_iter().enumerate() {
        // SAFETY: a hotkey of our own window; where it is taken the hook alone has to do.
        let _ = unsafe { RegisterHotKey(Some(hwnd), (WIN_KEY + i) as i32, MOD_WIN | MOD_NOREPEAT, key.0.into()) };
    }
}

/// The Windows key went down. Where the hook did not hear it, a program that runs as administrator has the
/// keys: they come to our window, before the key is let go and Windows opens its Start. From there on
/// the hook hears everything, as ever. Tells the window that was in front.
pub fn unheard(hwnd: HWND) -> Option<HWND> {
    let mut behind = None;
    // SAFETY: plain queries, and our own window to the front, which a hotkey allows.
    unsafe {
        if GetTickCount().wrapping_sub(HEARD.load(Relaxed)) < 400 {
            return None;
        }
        let front = GetForegroundWindow();
        if front != hwnd {
            if !SetForegroundWindow(hwnd).as_bool() {
                return None;
            }
            BEHIND.store(front.0 as isize, Relaxed);
            behind = Some(front);
        }
    }
    TAKEN.clear();
    WIN.store(true, Relaxed);
    ALONE.store(true, Relaxed);
    behind
}

/// Another key with the Windows key is meant for the window that was in front.
fn give_back() {
    let behind = BEHIND.swap(0, Relaxed);
    if behind != 0 {
        // SAFETY: a window that may be gone by now, which the call bears.
        let _ = unsafe { SetForegroundWindow(HWND(behind as _)) };
    }
}

fn post(what: usize) {
    // SAFETY: a post without pointers to our own window, which may be gone.
    let _ = unsafe { PostMessageW(Some(HWND(TARGET.load(Relaxed) as _)), WM_KEYS, WPARAM(what), LPARAM(0)) };
}

/// A key that means nothing. Without it Windows takes the Alt or Win that goes up alone for a tap
/// and opens a menu or Start.
fn mask() {
    let key = |flags| INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: VIRTUAL_KEY(0xE8), dwFlags: flags, dwExtraInfo: OURS, ..Default::default() } },
    };
    // SAFETY: two complete keyboard inputs.
    unsafe { SendInput(&[key(KEYBD_EVENT_FLAGS(0)), key(KEYEVENTF_KEYUP)], size_of::<INPUT>() as i32) };
}

/// Windows' keyboard for touch, the one with the large keys: not the old one for accessibility.
#[interface("37c994e7-432b-4834-a2f7-dce1f13b834b")]
unsafe trait TouchKeyboard: IUnknown {
    unsafe fn toggle(&self, over: HWND) -> HRESULT;
}

const TOUCH_KEYBOARD: windows_core::GUID = windows_core::GUID::from_u128(0x4ce576fa_83dc_4f88_951c_9d0782b4e376);

/// Shows it, or has it go.
pub fn on_screen_keyboard() {
    std::thread::spawn(|| {
        // SAFETY: COM of this short thread, let go once it was told.
        let com = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }.is_ok();
        toggles();
        if com {
            // SAFETY: as above.
            unsafe { CoUninitialize() };
        }
    });
}

fn toggles() -> bool {
    // SAFETY: an object of Windows' own, by its own name.
    let told = || unsafe { CoCreateInstance::<_, TouchKeyboard>(&TOUCH_KEYBOARD, None, CLSCTX_INPROC_HANDLER | CLSCTX_LOCAL_SERVER).and_then(|k| k.toggle(GetDesktopWindow()).ok()) }.is_ok();
    if told() {
        return true;
    }
    // What shows it does not run yet.
    let there = std::env::var("CommonProgramFiles").unwrap_or_default() + r"\microsoft shared\ink\TabTip.exe";
    let _ = start::sources::shell_execute(&there, None, None);
    (0..20).any(|_| {
        std::thread::sleep(std::time::Duration::from_millis(100));
        told()
    })
}

/// Escape for the window in front, whichever it is.
pub fn escape() {
    let key = |flags| INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: VK_ESCAPE, dwFlags: flags, dwExtraInfo: OURS, ..Default::default() } },
    };
    // SAFETY: two complete keyboard inputs.
    unsafe { SendInput(&[key(KEYBD_EVENT_FLAGS(0)), key(KEYEVENTF_KEYUP)], size_of::<INPUT>() as i32) };
}

/// The keys typed between Windows + R and the Run box having the keyboard. They are held and then
/// sent again, so that none goes to the window that was in front.
#[derive(Default)]
struct Held {
    /// When the holding began.
    since: Option<u32>,
    keys: Vec<Key>,
}

#[derive(Clone, Copy, PartialEq, Debug)]
struct Key {
    vk: u16,
    scan: u16,
    extended: bool,
    up: bool,
}

/// Longer than this nothing is held: the box does not come.
const HELD_FOR: u32 = 700;

impl Held {
    const fn new() -> Self {
        Self { since: None, keys: Vec::new() }
    }

    fn begin(&mut self, now: u32) {
        self.since = Some(now);
        self.keys.clear();
    }

    /// Whether the key is held back. A release is only if its press was.
    fn take(&mut self, key: Key) -> bool {
        let win = [VK_LWIN.0, VK_RWIN.0].contains(&key.vk);
        if self.since.is_none() || win || key.up && !self.keys.iter().any(|k| k.vk == key.vk && !k.up) {
            return false;
        }
        self.keys.push(key);
        true
    }

    fn late(&self, now: u32) -> bool {
        self.since.is_some_and(|s| now.wrapping_sub(s) > HELD_FOR)
    }

    fn release(&mut self) -> Vec<Key> {
        self.since = None;
        std::mem::take(&mut self.keys)
    }
}

static HELD: std::sync::Mutex<Held> = std::sync::Mutex::new(Held::new());

/// The box has the keyboard, or does not come: what was held is typed now.
pub fn release() {
    let keys = HELD.lock().map(|mut h| h.release()).unwrap_or_default();
    if keys.is_empty() {
        return;
    }
    let all: Vec<INPUT> = keys
        .iter()
        .map(|k| {
            let mut flags = KEYBD_EVENT_FLAGS(0);
            if k.up {
                flags |= KEYEVENTF_KEYUP;
            }
            if k.extended {
                flags |= KEYEVENTF_EXTENDEDKEY;
            }
            INPUT { r#type: INPUT_KEYBOARD, Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: VIRTUAL_KEY(k.vk), wScan: k.scan, dwFlags: flags, dwExtraInfo: OURS, ..Default::default() } } }
        })
        .collect();
    // SAFETY: complete keyboard inputs.
    unsafe { SendInput(&all, size_of::<INPUT>() as i32) };
}

/// The hook's part of it: true for a key that was taken into keeping.
fn keeps(k: &KBDLLHOOKSTRUCT, down: bool) -> bool {
    // An auto-repeat of Win+R while R is still held must not type 'r' into the box.
    if down && k.vkCode == u32::from(VK_R.0) && TAKEN.has(VK_R.0) {
        return false;
    }
    let Ok(mut held) = HELD.lock() else { return false };
    let kept = held.take(Key { vk: k.vkCode as u16, scan: k.scanCode as u16, extended: k.flags.contains(LLKHF_EXTENDED), up: !down });
    let late = held.late(k.time);
    drop(held);
    if late {
        release();
    }
    kept
}

unsafe extern "system" fn hook(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 {
        // SAFETY: for this hook lParam points to a KBDLLHOOKSTRUCT for the call.
        let k = unsafe { &*(lparam.0 as *const KBDLLHOOKSTRUCT) };
        let down = matches!(wparam.0 as u32, WM_KEYDOWN | WM_SYSKEYDOWN);
        if k.dwExtraInfo != OURS && (keeps(k, down) || take(VIRTUAL_KEY(k.vkCode as u16), down)) {
            return LRESULT(1);
        }
    }
    // SAFETY: passes on what is not ours, as every hook must.
    unsafe { CallNextHookEx(None, code, wparam, lparam) }
}

/// A program that runs as administrator hides its keys from this one: Ctrl and Shift let go over the Task
/// Manager they just opened would count as held for good.
fn let_go_unseen() {
    for (held, key) in [(&CTRL, &[VK_CONTROL][..]), (&SHIFT, &[VK_SHIFT]), (&ALT, &[VK_MENU]), (&WIN, &[VK_LWIN, VK_RWIN])] {
        // SAFETY: a plain query.
        if held.load(Relaxed) && key.iter().all(|k| unsafe { GetAsyncKeyState(k.0.into()) } >= 0) {
            held.store(false, Relaxed);
        }
    }
}

/// True for a key that goes no further.
fn take(vk: VIRTUAL_KEY, down: bool) -> bool {
    take_with(vk, down, true)
}

/// True for a key that goes no further. `sync`: reconcile modifiers with the live keyboard state.
fn take_with(vk: VIRTUAL_KEY, down: bool, sync: bool) -> bool {
    match vk {
        VK_LMENU | VK_RMENU | VK_MENU => {
            ALT.store(down, Relaxed);
            ALONE.store(false, Relaxed);
            if !down && !STAYS.load(Relaxed) && SWITCHING.swap(false, Relaxed) {
                post(DONE);
            }
            return false;
        }
        VK_LWIN | VK_RWIN => {
            if down {
                let_go_unseen();
            }
            if down {
                // SAFETY: a plain query.
                HEARD.store(unsafe { GetTickCount() }, Relaxed);
            } else {
                BEHIND.store(0, Relaxed);
            }
            let held = WIN.swap(down, Relaxed);
            if down && !held {
                crate::eye::ahead();
                ALONE.store(true, Relaxed);
            } else if !down && ALONE.swap(false, Relaxed) {
                mask();
                // While keys are picked in Settings it is one of them, and opens nothing.
                let catches = CATCHES.load(Relaxed);
                // SAFETY: a plain query.
                if catches == 0 || unsafe { GetForegroundWindow() }.0 as isize != catches {
                    post(HOME);
                }
            }
            return false;
        }
        VK_LSHIFT | VK_RSHIFT | VK_SHIFT => {
            SHIFT.store(down, Relaxed);
            return false;
        }
        VK_LCONTROL | VK_RCONTROL | VK_CONTROL => {
            CTRL.store(down, Relaxed);
            return false;
        }
        _ => {}
    }
    if !down {
        let _ = SPENT.compare_exchange(vk.0.into(), 0, Relaxed, Relaxed);
        return TAKEN.take(vk.0);
    }
    ALONE.store(false, Relaxed);
    if sync {
        let_go_unseen();
    }
    if chosen(vk) {
        return true;
    }
    give_back();
    let plain = !WIN.load(Relaxed) && !CTRL.load(Relaxed) && !ALT.load(Relaxed) && !SHIFT.load(Relaxed);
    let win = WIN.load(Relaxed) && !CTRL.load(Relaxed) && !ALT.load(Relaxed) && !SHIFT.load(Relaxed);
    let switching = SWITCHING.load(Relaxed);
    // The picture is that of the moment the key went down: nothing is waited for.
    let snip = match vk {
        VK_S => WIN.load(Relaxed) && SHIFT.load(Relaxed) && !CTRL.load(Relaxed) && !ALT.load(Relaxed) && crate::snip::wants_keys(),
        VK_SNAPSHOT => plain && crate::snip::wants_print(),
        _ => false,
    };
    if snip {
        if !TAKEN.has(vk.0) {
            TAKEN.add(vk.0);
            if vk == VK_S {
                mask();
            }
            crate::snip::start();
        }
        return true;
    }
    let what = match vk {
        VK_TAB if ALT.load(Relaxed) && !CTRL.load(Relaxed) && !WIN.load(Relaxed) => {
            if !SWITCHING.swap(true, Relaxed) {
                mask();
            }
            if SHIFT.load(Relaxed) { PREV } else { NEXT }
        }
        VK_TAB if win => {
            mask();
            let on = !STAYS.load(Relaxed);
            STAYS.store(on, Relaxed);
            SWITCHING.store(on, Relaxed);
            ALL
        }
        VK_TAB if switching && STAYS.load(Relaxed) => {
            if SHIFT.load(Relaxed) { PREV } else { NEXT }
        }
        VK_RETURN if switching => {
            clear_switching();
            DONE
        }
        VK_ESCAPE if CTRL.load(Relaxed) && SHIFT.load(Relaxed) && !ALT.load(Relaxed) && !WIN.load(Relaxed) && crate::config::TASKS.load(Relaxed) => TASKS,
        VK_VOLUME_UP if plain => LOUDER,
        VK_VOLUME_DOWN if plain => QUIETER,
        VK_VOLUME_MUTE if plain => MUTE,
        VK_S | VK_Q if win => {
            mask();
            SEARCH
        }
        VK_A | VK_N if win => {
            mask();
            NOW
        }
        VK_X if win => {
            mask();
            TOOLS
        }
        VK_R if win && crate::config::RUN_BOX.load(Relaxed) => {
            if let Ok(mut held) = HELD.lock() {
                // SAFETY: a plain query.
                held.begin(unsafe { GetTickCount() });
            }
            mask();
            RUN
        }
        VK_E if win => {
            mask();
            FILES
        }
        VK_D if win => {
            mask();
            DESKTOP
        }
        VK_I if win => {
            mask();
            SETTINGS
        }
        VIRTUAL_KEY(0x30..=0x39) if WIN.load(Relaxed) && !CTRL.load(Relaxed) && !ALT.load(Relaxed) => {
            mask();
            let n = usize::from(vk.0 - 0x30);
            (if SHIFT.load(Relaxed) { ANOTHER } else { APP }) + if n == 0 { 10 } else { n }
        }
        VK_ESCAPE if switching => {
            clear_switching();
            CANCEL
        }
        VK_LEFT if switching => PREV,
        VK_RIGHT if switching => NEXT,
        VK_LEFT if WIN.load(Relaxed) && CTRL.load(Relaxed) && !ALT.load(Relaxed) && !SHIFT.load(Relaxed) => {
            post(DESK_PREV);
            return false;
        }
        VK_RIGHT if WIN.load(Relaxed) && CTRL.load(Relaxed) && !ALT.load(Relaxed) && !SHIFT.load(Relaxed) => {
            post(DESK_NEXT);
            return false;
        }
        VK_UP if switching => UP,
        VK_DOWN if switching => DOWN,
        VK_V if win => {
            mask();
            CLIPS
        }
        VK_OEM_PERIOD | VK_OEM_1 if win && crate::config::EMOJI.load(Relaxed) => {
            mask();
            EMOJI
        }
        VK_T if win => {
            mask();
            DOCK_APPS
        }
        VK_B if win => {
            mask();
            DOCK_CORNER
        }
        _ => return false,
    };
    TAKEN.add(vk.0);
    post(what);
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(vk: VIRTUAL_KEY, up: bool) -> Key {
        Key { vk: vk.0, scan: 0, extended: false, up }
    }

    #[test]
    fn held_keys_pair_press_and_release_and_pass_win() {
        let mut h = Held::new();
        assert!(!h.take(key(VK_C, false)));
        h.begin(100);
        // Win goes through, and a release whose press was not held goes through too.
        assert!(!h.take(key(VK_LWIN, true)));
        assert!(!h.take(key(VK_RWIN, false)));
        assert!(!h.take(key(VK_R, true)));
        // Letters typed right after Win+R are kept with their releases.
        assert!(h.take(key(VK_C, false)));
        assert!(h.take(key(VK_M, false)));
        assert!(h.take(key(VK_C, true)));
        assert!(h.take(key(VK_M, true)));
        assert!(!h.late(100 + 10));
        assert!(h.late(100 + HELD_FOR + 1));
        assert_eq!(h.release(), [key(VK_C, false), key(VK_M, false), key(VK_C, true), key(VK_M, true)]);
        assert!(h.release().is_empty());
        assert!(!h.late(100 + HELD_FOR + 100));
        assert!(!h.take(key(VK_D, false)));
    }

    #[test]
    fn taken_tracks_multiple_overlapping_keys() {
        let taken = Taken::new();
        assert!(!taken.take(VK_E.0));
        taken.add(VK_E.0);
        taken.add(VK_D.0);
        assert!(taken.has(VK_E.0) && taken.has(VK_D.0));
        assert!(taken.take(VK_E.0));
        assert!(!taken.take(VK_E.0));
        assert!(taken.take(VK_D.0));
        assert!(!taken.has(VK_D.0));
        taken.add(VK_VOLUME_UP.0);
        taken.clear();
        assert!(!taken.has(VK_VOLUME_UP.0));
    }

    #[test]
    fn modifiers_and_win_arrows_pass_through() {
        // One test so parallel threads do not race on the hook's modifier flags.
        clear_switching();
        CTRL.store(false, Relaxed);
        ALT.store(false, Relaxed);
        SHIFT.store(false, Relaxed);
        WIN.store(true, Relaxed);
        for arrow in [VK_LEFT, VK_RIGHT, VK_UP, VK_DOWN] {
            assert!(!take_with(arrow, true, false), "{arrow:?} should pass through");
        }
        WIN.store(false, Relaxed);
        for flag in [&CTRL, &ALT, &WIN, &SHIFT] {
            flag.store(true, Relaxed);
            for k in [VK_VOLUME_UP, VK_VOLUME_DOWN, VK_VOLUME_MUTE] {
                assert!(!take_with(k, true, false), "{k:?} should pass with modifier");
            }
            flag.store(false, Relaxed);
        }
        // The keys that save a replay go no further, however long they are held, and only with exactly what belongs to them.
        assert!(!take_with(VK_F10, true, false), "nobody's while nothing is kept");
        clips_with(crate::chord::of(VK_F10, true, false, false, false));
        assert!(!take_with(VK_F10, true, false), "without Ctrl it is another key");
        CTRL.store(true, Relaxed);
        assert!(!take_with(VK_F9, true, false));
        for _ in 0..3 {
            assert!(take_with(VK_F10, true, false), "held");
        }
        // Ctrl is let go first.
        CTRL.store(false, Relaxed);
        assert!(take_with(VK_F10, true, false) && take_with(VK_F10, false, false));
        assert!(!take_with(VK_F10, true, false) && !take_with(VK_F10, false, false));
        clips_with(0);
    }

    /// Shows the keyboard for a moment.
    #[test]
    #[ignore = "is seen"]
    fn the_touch_keyboard_comes_and_goes() {
        use windows::Win32::UI::Shell::{FrameworkInputPane, IFrameworkInputPane};
        // SAFETY: COM of this thread, and plain questions.
        unsafe {
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
            let pane: IFrameworkInputPane = CoCreateInstance(&FrameworkInputPane, None, windows::Win32::System::Com::CLSCTX_ALL).unwrap();
            let high = || { let r = pane.Location().unwrap_or_default(); r.bottom - r.top };
            let was = high();
            assert!(toggles());
            std::thread::sleep(std::time::Duration::from_millis(1500));
            let now = high();
            assert!(toggles());
            std::thread::sleep(std::time::Duration::from_millis(1500));
            println!("{was} {now} {}", high());
            assert!((was > 0) != (now > 0) && (high() > 0) == (was > 0));
        }
    }
}

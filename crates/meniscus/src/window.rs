//! The window of the preview: as large as the display it opens on, without a frame. Esc closes it.

use crate::art::{self, Art};
use crate::clips::{self, Clips};
use crate::emoji::{self, Emoji};
use crate::config::{self, Config};
use crate::float::{self, View};
use crate::now::{Ask, State};
use crate::scene::{Asked, Open, Scene, Stock};
use crate::switcher::{self, Switcher};
use crate::tray::theirs::{self, Next, Theirs};
use crate::deskmenu::Pick;
use crate::peek::Peek;
use crate::{desktop, keys, menus, radios};
use menu::model::Kind;
use menu::worker::{self, Job, Reply};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use render::style::{self, Document, Theme};
use render::{Device, Surface};
use std::cell::RefCell;
use std::sync::Mutex;
use std::time::{Duration, Instant};
use taskbar::appcommand::Volume;
use taskbar::status::{Net, Watch};
use ui::point;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::{DWMWA_CLOAKED, DwmFlush, DwmGetWindowAttribute};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook, UnhookWinEvent};
use windows::Win32::UI::HiDpi::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows_core::{Result, w};

const WM_ART: u32 = WM_APP + 1;
const WM_MOUSELEAVE: u32 = 0x02A3;
/// Another window came to the front.
const WM_FRONT: u32 = WM_APP + 2;
/// The sound, the network, Wi-Fi or Bluetooth changed.
const WM_STATUS: u32 = WM_APP + 3;
const WM_OUTPUT: u32 = WM_APP + 4;
/// The speakers, or what sounds, changed while the panel of now is open.
const WM_SOUND: u32 = WM_APP + 29;
/// The screens were read, for how bright they are.
const WM_BRIGHT: u32 = WM_APP + 30;
/// The networks in reach changed while their list is open.
const WM_WIFI: u32 = WM_APP + 32;
/// Paired Bluetooth devices were read while their list is open.
const WM_BT: u32 = WM_APP + 35;
/// An app was uninstalled.
const WM_GONE: u32 = WM_APP + 53;
/// Something went into the Recycle Bin or out of it.
const WM_BIN: u32 = WM_APP + 33;
/// The Run box's threads answered.
const WM_RUNBOX: u32 = WM_APP + 34;
/// The apps of the dock were read again.
const WM_DOCKED: u32 = WM_APP + 5;
/// Photos for the dock's previews; how Windows' desktop is.
const WM_PEEK: u32 = WM_APP + 6;
const WM_DESK: u32 = WM_APP + 7;
/// Something changed on Windows' desktop; its files were read.
const WM_FILES: u32 = WM_APP + 8;
const WM_FILED: u32 = WM_APP + 9;
/// The thing whose menu the dock's layer shows (from 1, 0: none), and how much of it is there.
const WM_LENT: u32 = WM_APP + 28;
/// A window of files was opened: the next one is made ready.
pub const WM_SPARE: u32 = WM_APP + 50;
/// How long after the start, or after one was taken: the PC is left to do what it was asked first.
const SPARE_AFTER: u32 = 8000;
/// And once one was used: when what it opened has come to rest, so that the next is quick as well.
const SPARE_AGAIN: u32 = 700;
const CLOCK: usize = 1;
const PEEK: usize = 2;
const BACKDROP: usize = 3;
/// A photo that takes longer than this never comes.
const LOST: Duration = Duration::from_secs(2);
const CARET: usize = 4;
const PLACE: usize = 5;
const HOLD: usize = 6;
const SCREENS: usize = 7;
/// Soon after the start: see [`EARLY_FOR`].
const EARLY: usize = 43;
const STOCK: usize = 8;
/// What came while the windows were busy is looked at then.
const LATE: usize = 40;
const LOOKS: usize = 9;
/// Windows were given another size by us: the glass looks behind itself again, once they have drawn.
const REFITTED: usize = 73;
const TURNED: usize = 74;
/// Ends timed Do not disturb. Only running while a time is set.
const DND_END: usize = 75;
static REFITS: AtomicU64 = AtomicU64::new(0);
const TRAY: usize = 10;
const REREAD: usize = 11;
/// The bin changed: the dock is read once it has settled.
const REBIN: usize = 76;
/// Something of Windows was set: whether that was the wallpaper is looked at once it has settled.
const REHANG: usize = 77;
/// Another wallpaper was read.
const WM_WALL: u32 = WM_APP + 59;
static WALL: Mutex<Option<shelldata::wallpaper::Walls>> = Mutex::new(None);
static WALL_MARK: Mutex<Option<shelldata::wallpaper::Mark>> = Mutex::new(None);
/// Counts the wallpapers there were, for who keeps a picture of it.
pub static WALLS: AtomicU64 = AtomicU64::new(0);
const LOUD: usize = 12;
const LIVE: usize = 13;
const TUCK: usize = 14;
/// A pointer resting at the edge, before a hidden dock comes back.
const REVEAL: usize = 15;
/// Small pill showing the virtual desktop name after Win+Ctrl+Left/Right.
const DESK_HUD: usize = 16;
const DESK_LOOK: usize = 17;
/// The menu of an app of the tray may be up: see [`Theirs`].
const THEIRS: usize = 18;
/// Current virtual desktop name read off-thread for the switch pill.
const WM_DESK_NAME: u32 = WM_APP + 52;
static DESK_NAME: Mutex<Option<String>> = Mutex::new(None);
/// Another window of files is made ready.
const SPARE_TIMER: usize = 44;
/// Until explorer has its desktop and taskbar.
const UNTIL_EXPLORER: usize = 46;
/// Nothing has moved for a while: memory that is quick to fill again is given back.
const QUIET: usize = 41;
/// The compositor has taken the strip of the dock: the full picture goes.
const SHED: usize = 42;
/// How often it is looked behind a hint or a preview: while something moves there, and at most how
/// long it waits where nothing does.
const LIVELY: u32 = 50;
const CALM: u32 = 250;
/// How often a dock looks behind itself while a window is dragged past it.
const DRAGGED: u32 = 33;
/// And once it came to rest: Windows still lets it glide into place, which it does not tell.
const SETTLES: [u32; 2] = [140, 350];
/// The same for a menu or a panel that is open: the glass of those is large, and a page is scrolled behind it.
const SCROLLED: u32 = 10;
const NOTICED: u32 = 120;
/// The window whose files the desktops show.
static DESK: std::sync::atomic::AtomicIsize = std::sync::atomic::AtomicIsize::new(0);
/// The window that had the keys gets them back.
const WM_BACK: u32 = WM_APP + 12;
/// Every app of this PC was read.
const WM_ALL: u32 = WM_APP + 13;
/// The services the corner asks are running.
const WM_WAKE: u32 = WM_APP + 51;
/// The bin may have to look otherwise; with 1 that is so for the one in the dock.
const WM_REBIN: u32 = WM_APP + 61;
/// The screen behind the glass was photographed.
const WM_BEHIND: u32 = WM_APP + 10;
/// The window in front moved, grew or shrank.
const WM_PLACED: u32 = WM_APP + 11;
/// How much of the screen's foot the dock at rest stands on, with what comes up from it.
const FOOT: f32 = 170.0;
/// Around what is stood on, in DIPs, that a photo takes along.
const SPARE: f32 = 24.0;


/// Read by a thread of its own, so the window opens at once.
static ART: Mutex<Option<Art>> = Mutex::new(None);
static ALL: Mutex<Option<Vec<art::App>>> = Mutex::new(None);
/// HSHELL_REDRAW with its high bit: the title flashes.
const FLASH: u32 = 0x8006;
/// The number of the last menu asked for.
static FILL: AtomicU64 = AtomicU64::new(0);
static FILE_READ: AtomicU64 = AtomicU64::new(0);
static FILES: Mutex<Option<Vec<art::App>>> = Mutex::new(None);
static DOCKED: Mutex<Option<Vec<art::App>>> = Mutex::new(None);
/// Photos of the screen: for which window, where in it, how large, the pixels.
type Behind = (isize, (u32, u32), (u32, u32), render::glass::Shot);
static BEHIND: Mutex<Vec<Behind>> = Mutex::new(Vec::new());
/// What was seen around the glass of a window.
static AROUND: Mutex<Vec<(isize, u64)>> = Mutex::new(Vec::new());
/// While nothing changes around what is open, how often it is looked behind it all the same.
const ANYWAY: Duration = Duration::from_millis(1500);


struct Window {
    /// What takes the pointer and the keys.
    hwnd: HWND,
    /// The desktop below, while a menu of it is shown here, and the thing whose menu it is.
    desk: HWND,
    lent: Option<(usize, f32)>,
    /// Frames in a row that could not be drawn.
    failed: u32,
    /// A menu of the desktop was open: the dock looks at the desktop again after it.
    menued: bool,
    /// An app of the tray was right-clicked: the tray stays open for its menu.
    theirs: Option<Theirs>,
    /// Reads the speakers while the panel of now is open.
    sound: Option<crate::sound::Listener>,
    /// Reads the networks while their list is open.
    wifi: Option<crate::wifi::Listener>,
    /// Reads paired Bluetooth devices while their list is open.
    bt: Option<crate::bt::Listener>,
    /// The panel that was open when the keys were last looked at.
    had: Option<Open>,
    /// What the glass is drawn on. The dock has one of its own, which the pointer passes through:
    /// it is never cut, so no shadow or moving drop is either.
    glass: HWND,
    /// The window that was in front before a panel took the keys.
    back: HWND,
    /// Since when a photo of the screen is being taken, and whether another one is due after it.
    taking: Option<Instant>,
    due: Option<bool>,
    /// Something covers the whole screen: the dock is away.
    covered: bool,
    /// The pointer is at the dock.
    near: bool,
    /// A look behind it is due, and where the pointer was at the last one.
    live: bool,
    pointed: Option<(i32, i32)>,
    /// It rests at the edge, and the hidden dock is due.
    resting: bool,
    /// Nobody needs the dock, and after so many milliseconds from when that began it goes.
    unused: Option<u32>,
    /// What the last look behind saw, and when the next one is due.
    /// What the last photo showed, with all its pieces, in a number.
    sight: u64,
    wait: u32,
    /// How often its screen shows a new picture, in a second.
    hz: f32,
    /// When all of the screen was last photographed.
    looked: Option<Instant>,
    /// What was seen around what is open, without a photo of what is behind it, and when that was last taken.
    around: (u64, Option<Instant>),
    /// Follows what is behind something open, as it changes.
    eye: Option<crate::eye::Eye>,
    /// What the first panel needs was made ready.
    readied: bool,
    laid: usize,
    /// So often what was let go of is asked for once more.
    sheds: u8,
    /// Something of its own changed since the last frame.
    changed: std::cell::Cell<bool>,
    /// What of the screen that photo held.
    photographed: Vec<RECT>,
    scene: Scene,
    surface: Surface,
    scale: f32,
    last: Option<Instant>,
    /// When the volume was last dragged, and to what.
    turned: Option<(Instant, f32)>,
    /// The theme asked for on the command line.
    forced: Option<bool>,
    watch: Watch,
    /// The panes of Alt+Tab and of the clipboard.
    switcher: HWND,
    clips: HWND,
    emoji: HWND,
    /// The apps of the dock are being read again.
    /// Since when the apps of the dock are being read.
    reading: Option<Instant>,
    /// Settings changed while a worker still had the old list of pins.
    read_again: bool,
    dock_only: bool,
    desktop_only: bool,
    monitor: RECT,
    rgn: Vec<(i32, i32, i32, i32)>,
}

static PRIMARY: std::sync::atomic::AtomicIsize = std::sync::atomic::AtomicIsize::new(0);

thread_local! {
    static WINDOWS: RefCell<Vec<Window>> = const { RefCell::new(Vec::new()) };
    static WAITING: RefCell<Vec<(HWND, u32, WPARAM, LPARAM)>> = const { RefCell::new(Vec::new()) };
    static NATIVE_BARS: RefCell<Option<NativeBars>> = const { RefCell::new(None) };
    /// HWNDs being destroyed on purpose during monitor unplug: their `WM_DESTROY` must not quit.
    static RETIRING: RefCell<Vec<isize>> = const { RefCell::new(Vec::new()) };
    /// Pending monitor shrink waiting for the 1.5 s sleep-debounce window.
    static PENDING_REMOVAL: RefCell<Option<(Vec<(RECT, f32)>, Instant)>> = const { RefCell::new(None) };
}

const REMOVE_WAIT: Duration = Duration::from_millis(1500);

fn should_quit_on_destroy(retiring: bool) -> bool {
    !retiring
}

fn retire_handles(handles: &[HWND]) {
    RETIRING.with(|r| {
        let mut list = r.borrow_mut();
        for &h in handles {
            let raw = h.0 as isize;
            if raw != 0 && !list.contains(&raw) {
                list.push(raw);
            }
        }
    });
}

fn take_retired(hwnd: HWND) -> bool {
    let raw = hwnd.0 as isize;
    RETIRING.with(|r| {
        let mut list = r.borrow_mut();
        if let Some(pos) = list.iter().position(|&h| h == raw) {
            list.remove(pos);
            true
        } else {
            false
        }
    })
}

/// Decides whether monitor removals should run now or wait until the smaller list settles for
/// `wait` (protecting against transient 0-monitor / tiny-fallback reports while screens sleep).
fn decide_removal(
    old: &[(RECT, f32)],
    new: &[(RECT, f32)],
    pending: Option<&(Vec<(RECT, f32)>, Instant)>,
    now: Instant,
    wait: Duration,
) -> (bool, Option<(Vec<(RECT, f32)>, Instant)>) {
    if new.is_empty() {
        return (false, None);
    }
    let plan = plan_screens(old, new);
    if plan.remove.is_empty() {
        return (true, None);
    }
    if let Some((prev, since)) = pending
        && prev == new
    {
        if now.duration_since(*since) >= wait {
            return (true, None);
        }
        return (false, Some((prev.clone(), *since)));
    }
    (false, Some((new.to_vec(), now)))
}

/// Moves every primary-window attachment from `old_primary` to `new_primary`.
fn migrate_primary(old_primary: HWND, new_primary: HWND) {
    PRIMARY.store(new_primary.0 as isize, Ordering::Relaxed);
    // SAFETY: releases shell hook and Win hotkeys from the old handle and binds the surviving one.
    unsafe {
        if old_primary != HWND::default() && old_primary != new_primary {
            let _ = DeregisterShellHookWindow(old_primary);
            let _ = UnregisterHotKey(Some(old_primary), keys::WIN_KEY as i32);
            let _ = UnregisterHotKey(Some(old_primary), (keys::WIN_KEY + 1) as i32);
            watch_bin(old_primary, false);
        }
        let _ = RegisterShellHookWindow(new_primary);
        SetTimer(Some(new_primary), CLOCK, shelldata::clock::ms_to_next_minute() as u32 + 50, None);
        SetTimer(Some(new_primary), SPARE_TIMER, SPARE_AFTER, None);
        SetTimer(Some(new_primary), STOCK, 70, None);
        if BEGAN.elapsed() < EARLY_FOR {
            SetTimer(Some(new_primary), EARLY, 500, None);
        }
        if !explorer_there() {
            SetTimer(Some(new_primary), UNTIL_EXPLORER, 100, None);
        }
    }
    keys::listen(new_primary);
    keys::watch_win(new_primary);
    watch_bin(new_primary, bin_shown(&Config::load()));
    crate::tray::host::start(new_primary);
    with(new_primary, |w| {
        w.watch = Watch::new(new_primary, WM_STATUS, WM_OUTPUT);
        w.status();
    });
}

pub(crate) fn accessible<R>(hwnd: HWND, update: bool, f: impl FnOnce(&mut crate::scene::Scene) -> R) -> Option<R> {
    with(hwnd, |w| {
        if !w.dock_only || w.covered { return None; }
        let was = w.scene.opened();
        let result = f(&mut w.scene);
        if update { w.keys(was); w.again(); }
        Some(result)
    }).flatten()
}

fn with<R>(hwnd: HWND, f: impl FnOnce(&mut Window) -> R) -> Option<R> {
    WINDOWS.with(|all| all.try_borrow_mut().ok()?.iter_mut().find(|w| w.hwnd == hwnd).map(f))
}

/// Windows calls [`proc`] again in the middle of some of its calls, when `with` finds nothing. A message
/// that comes but once is kept until the windows are free again. True when it was, or comes again by itself.
fn kept(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> bool {
    if WINDOWS.with(|all| all.try_borrow_mut().is_ok()) {
        return false;
    }
    let told = msg != 0 && [config::changed(), menus::opened(), shell_told(), worker::reply_msg()].contains(&msg);
    let once = told || matches!(msg, WM_LBUTTONDOWN..=WM_MBUTTONDBLCLK | WM_CAPTURECHANGED) || (WM_APP..WM_APP + 100).contains(&msg);
    if once {
        WAITING.with(|w| w.borrow_mut().push((hwnd, msg, wparam, lparam)));
        // SAFETY: a timer of our own window.
        unsafe { SetTimer(Some(hwnd), LATE, 10, None) };
    }
    once || msg == WM_TIMER
}

fn each(mut f: impl FnMut(&mut Window)) {
    WINDOWS.with(|all| {
        if let Ok(mut list) = all.try_borrow_mut() {
            for w in list.iter_mut() {
                f(w);
            }
        }
    });
}

/// Hides Windows' native taskbars and reserves work area on every monitor while `--dock` runs,
/// restoring both cleanly on exit.
struct NativeBars {
    bars: Vec<HWND>,
    monitors: Vec<(RECT, RECT, f32)>,
    last_reserve: std::cell::Cell<Option<f32>>,
    edge: std::cell::Cell<usize>,
    /// The dock stands on the main screen alone.
    alone: std::cell::Cell<bool>,
    held: std::cell::Cell<(Instant, u32)>,
    /// The process of the taskbars, and what tells when it shows one.
    shows: (u32, HWINEVENTHOOK),
}

/// Explorer shows its taskbars again whenever it likes: those of further screens long after the
/// sign-in, all of them when the screens change.
unsafe extern "system" fn bar_shown(_: HWINEVENTHOOK, _: u32, h: HWND, what: i32, _: i32, _: u32, _: u32) {
    if what != OBJID_WINDOW.0 {
        return;
    }
    let mut class = [0u16; 32];
    // SAFETY: a query into a local buffer.
    let n = unsafe { GetClassNameW(h, &mut class) }.max(0) as usize;
    if BARS.contains(&String::from_utf16_lossy(&class[..n]).as_str()) {
        NATIVE_BARS.with(|slot| {
            if let Ok(mut slot) = slot.try_borrow_mut() {
                slot.as_mut().map(NativeBars::away);
            }
        });
    }
}

const BARS: [&str; 2] = ["Shell_TrayWnd", "Shell_SecondaryTrayWnd"];

/// By how much a window that is not maximized grows with the work area: one that ended where that ended.
fn follows(was: &[(RECT, RECT, f32)], screen: RECT, work: RECT, seen: RECT) -> Option<i32> {
    let (_, old, _) = was.iter().find(|m| m.0 == screen)?;
    let by = work.bottom - old.bottom;
    (by != 0 && (seen.bottom - old.bottom).abs() <= 1 && seen.top + 120 < work.bottom).then_some(by)
}

/// Has every maximized window fill the work area as it is now. Windows does it only together with a
/// message that has Explorer put its own work area back.
fn refit(was: &[(RECT, RECT, f32)]) {
    unsafe extern "system" fn each(h: HWND, was: LPARAM) -> windows_core::BOOL {
        // SAFETY: queries into sized locals, and a request that does not wait for the other program.
        unsafe {
            let mut place = WINDOWPLACEMENT { length: size_of::<WINDOWPLACEMENT>() as u32, ..Default::default() };
            if IsWindowVisible(h).as_bool() && IsZoomed(h).as_bool() && !IsIconic(h).as_bool() && GetWindowPlacement(h, &mut place).is_ok() {
                let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
                let mut r = RECT::default();
                if GetMonitorInfoW(MonitorFromWindow(h, MONITOR_DEFAULTTONEAREST), &mut info).as_bool() && GetWindowRect(h, &mut r).is_ok() {
                    let (work, whole) = (info.rcWork, info.rcMonitor);
                    // Its frame hangs over the edges by the same amount all around.
                    let over = (work.top - r.top).clamp(0, 24);
                    let full = r == whole;
                    let target = RECT { left: work.left - over, right: work.right + over, top: work.top - over, bottom: work.bottom + over };
                    if !full && r != target {
                        let how = SWP_NOZORDER | SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS;
                        let _ = SetWindowPos(h, None, target.left, target.top, target.right - target.left, target.bottom - target.top, how);
                    }
                }
            } else if IsWindowVisible(h).as_bool() && !IsIconic(h).as_bool() && GetWindowLongPtrW(h, GWL_STYLE) as u32 & WS_THICKFRAME.0 != 0 {
                // One put to the side ends with the work area as well.
                let was = &*(was.0 as *const &[(RECT, RECT, f32)]);
                let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
                let (mut r, mut seen) = (RECT::default(), RECT::default());
                let known = GetMonitorInfoW(MonitorFromWindow(h, MONITOR_DEFAULTTONEAREST), &mut info).as_bool()
                    && GetWindowRect(h, &mut r).is_ok()
                    && windows::Win32::Graphics::Dwm::DwmGetWindowAttribute(h, windows::Win32::Graphics::Dwm::DWMWA_EXTENDED_FRAME_BOUNDS, (&raw mut seen).cast(), size_of::<RECT>() as u32).is_ok();
                if let Some(by) = known.then(|| follows(was, info.rcMonitor, info.rcWork, seen)).flatten() {
                    let how = SWP_NOZORDER | SWP_NOACTIVATE | SWP_NOMOVE | SWP_ASYNCWINDOWPOS;
                    let _ = SetWindowPos(h, None, 0, 0, r.right - r.left, r.bottom - r.top + by, how);
                }
            }
        }
        true.into()
    }
    // SAFETY: the callback keeps nothing, and is done before this returns.
    unsafe {
        let _ = EnumWindows(Some(each), LPARAM((&raw const was) as isize));
        // The one in front may be another: nobody tells of those behind it.
        REFITS.store(0, Ordering::Relaxed);
        SetTimer(Some(HWND(PRIMARY.load(Ordering::Relaxed) as _)), REFITTED, 60, None);
    }
}

impl NativeBars {
    fn hide(monitors: Vec<(RECT, RECT, f32)>) -> Self {
        let mut all = Self { bars: Vec::new(), monitors, last_reserve: std::cell::Cell::new(None), edge: Default::default(), alone: Default::default(), held: std::cell::Cell::new((Instant::now(), 0)), shows: Default::default() };
        all.away();
        all
    }

    /// Has the taskbars there are now out of the way, also those that came later.
    fn away(&mut self) {
        // SAFETY: enumerates top-level taskbar windows and hides them without stopping explorer.exe.
        unsafe {
            for class in [w!("Shell_TrayWnd"), w!("Shell_SecondaryTrayWnd")] {
                let mut after = None;
                while let Ok(h) = FindWindowExW(None, after, class, None)
                    && h != HWND::default()
                {
                    let mut pid = 0;
                    GetWindowThreadProcessId(h, Some(&mut pid));
                    if pid != std::process::id() && pid != self.shows.0 {
                        self.deaf();
                        self.shows = (pid, SetWinEventHook(EVENT_OBJECT_SHOW, EVENT_OBJECT_SHOW, None, Some(bar_shown), pid, 0, WINEVENT_OUTOFCONTEXT));
                    }
                    // Ours, which only hears of tray icons, is never seen.
                    if IsWindowVisible(h).as_bool() {
                        let _ = ShowWindow(h, SW_HIDE);
                        if !self.bars.contains(&h) {
                            self.bars.push(h);
                        }
                    }
                    after = Some(h);
                }
            }
        }
    }

    fn deaf(&mut self) {
        let (_, hook) = std::mem::take(&mut self.shows);
        if !hook.is_invalid() {
            // SAFETY: a hook of this thread, given back once.
            let _ = unsafe { UnhookWinEvent(hook) };
        }
    }

    /// Another program changed the work area: ours again, unless the two of us would go on so.
    fn hold(&self) {
        let Some(reserve) = self.last_reserve.get() else { return };
        let now = monitors();
        let off = work_area_off(&self.monitors, &now, reserve, self.alone.get(), self.edge.get());
        let (since, times) = self.held.get();
        let (since, times) = if since.elapsed().as_secs() > 20 { (Instant::now(), 0) } else { (since, times) };
        if off && times < 6 {
            self.held.set((since, times + 1));
            self.last_reserve.set(None);
            self.apply_work_area(reserve);
        }
    }

    /// Updates the tracked monitor list while preserving each surviving monitor's original work area.
    fn sync_monitors(&mut self, now: &[(RECT, RECT, f32)], reserve_dips: f32) {
        self.monitors = merge_bar_monitors(&self.monitors, now);
        self.last_reserve.set(None);
        self.away();
        self.apply_work_area(reserve_dips);
    }

    /// Where the work area of a screen ends.
    fn floor(&self, m: &RECT, reserve: f32) -> i32 {
        m.bottom - if self.alone.get() && (m.left, m.top) != (0, 0) { 0 } else { reserve.round() as i32 }
    }

    fn apply_work_area(&self, reserve_dips: f32) {
        let config = Config::load();
        let alone = !config.everywhere;
        let same_edge = self.edge.replace(config.edge) == config.edge;
        if self.alone.replace(alone) == alone && same_edge && self.last_reserve.get() == Some(reserve_dips) {
            return;
        }
        self.last_reserve.set(Some(reserve_dips));
        let was = monitors();
        // SAFETY: updates each monitor's work area without broadcasting SPI_SETWORKAREA
        // (broadcasting causes hidden Explorer to immediately revert rcWork to 1032).
        unsafe {
            for &(mon, _, scale) in &self.monitors {
                let mut work = reserved(mon, mon.bottom - self.floor(&mon, reserve_dips * scale), config.edge);
                let _ = SystemParametersInfoW(SPI_SETWORKAREA, 0, Some((&raw mut work).cast()), SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0));
            }
        }
        refit(&was);
    }
}

impl Drop for NativeBars {
    fn drop(&mut self) {
        self.deaf();
        let was = monitors();
        // SAFETY: restores original work areas and taskbar windows hidden by this guard.
        unsafe {
            for &(mon, orig_work, _) in &self.monitors {
                let mut work = orig_work;
                // Read before Windows' taskbar had taken its place.
                if work == mon {
                    for &h in &self.bars {
                        let mut r = RECT::default();
                        let on = GetWindowRect(h, &mut r).is_ok() && r.left == mon.left && r.right == mon.right && r.bottom == mon.bottom;
                        if on && (20..200).contains(&(r.bottom - r.top)) {
                            work.bottom = r.top;
                        }
                    }
                }
                let _ = SystemParametersInfoW(SPI_SETWORKAREA, 0, Some((&raw mut work).cast()), SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0));
            }
            refit(&was);
            for &h in &self.bars {
                if IsWindow(Some(h)).as_bool() {
                    let _ = ShowWindow(h, SW_SHOW);
                }
            }
        }
    }
}

#[allow(non_snake_case)]
extern "system" fn DefWindowProcW_(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    // SAFETY: hands everything on.
    unsafe { DefWindowProcW(h, m, w, l) }
}

fn walls_now() -> shelldata::wallpaper::Walls {
    shelldata::wallpaper::everywhere(&monitors().iter().map(|m| m.0).collect::<Vec<_>>())
}

/// The windows on displays with a picture of their own get it. The key says which of them this one shows.
fn hang_own(w: &mut Window, others: &[((i32, i32), shelldata::Image)], hung: &mut Hung) -> bool {
    let at = (w.monitor.left, w.monitor.top);
    let Some((_, image)) = others.iter().find(|o| o.0 == at) else { return false };
    hang_one(w, Some(image), Some(at), hung)
}

type Hung = Vec<((u32, u32), Option<(i32, i32)>, std::rc::Rc<crate::scene::Wall>)>;

/// One picture for all windows of the same size that show the same.
fn hang_one(w: &mut Window, image: Option<&shelldata::Image>, of: Option<(i32, i32)>, hung: &mut Hung) -> bool {
    let b = w.scene.ui.board.bounds();
    let size = (b.w as u32, b.h as u32);
    if !hung.iter().any(|k| (k.0, k.1) == (size, of))
        && let Ok(new) = w.scene.hang(image)
    {
        hung.push((size, of, std::rc::Rc::new(new)));
    }
    let Some((.., wall)) = hung.iter().find(|k| (k.0, k.1) == (size, of)) else { return false };
    w.scene.rehang(wall.clone());
    true
}

pub fn monitors() -> Vec<(RECT, RECT, f32)> {
    unsafe extern "system" fn collect(m: HMONITOR, _: HDC, _: *mut RECT, lp: LPARAM) -> windows_core::BOOL {
        // SAFETY: `lp` points to the caller's Vec for the duration of EnumDisplayMonitors.
        unsafe {
            let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
            if GetMonitorInfoW(m, &mut info).as_bool() {
                let (mut dx, mut dy) = (96u32, 96u32);
                let _ = GetDpiForMonitor(m, MDT_EFFECTIVE_DPI, &mut dx, &mut dy);
                let scale = dx.max(96) as f32 / 96.0;
                (*(lp.0 as *mut Vec<(RECT, RECT, f32)>)).push((info.rcMonitor, info.rcWork, scale));
            }
            windows_core::BOOL(1)
        }
    }
    let mut list = Vec::new();
    // SAFETY: callback only pushes into `list` synchronously.
    unsafe {
        let _ = EnumDisplayMonitors(None, None, Some(collect), LPARAM((&raw mut list) as isize));
    }
    if list.is_empty() {
        let mut cursor = POINT::default();
        let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
        // SAFETY: local structs.
        unsafe {
            let _ = GetCursorPos(&mut cursor);
            let m = MonitorFromPoint(cursor, MONITOR_DEFAULTTOPRIMARY);
            let _ = GetMonitorInfoW(m, &mut info);
            let (mut dx, mut dy) = (96u32, 96u32);
            let _ = GetDpiForMonitor(m, MDT_EFFECTIVE_DPI, &mut dx, &mut dy);
            list.push((info.rcMonitor, info.rcWork, dx.max(96) as f32 / 96.0));
        }
    }
    list
}

/// Shows Windows' taskbars again after a desktop that could not do it itself.
pub fn bars_back() {
    // SAFETY: the taskbars of the session; Windows puts its own work area back with them.
    unsafe {
        for class in [w!("Shell_TrayWnd"), w!("Shell_SecondaryTrayWnd")] {
            let mut after = None;
            while let Ok(h) = FindWindowExW(None, after, class, None)
                && h != HWND::default()
            {
                let _ = ShowWindow(h, SW_SHOW);
                after = Some(h);
            }
        }
    }
}

/// The message every shell sends when it makes its taskbar.
fn bar_made() -> u32 {
    static MSG: std::sync::LazyLock<u32> = std::sync::LazyLock::new(|| unsafe { RegisterWindowMessageW(w!("TaskbarCreated")) });
    *MSG
}

/// What Windows tells shells about windows that come, go and ask for the user.
fn shell_told() -> u32 {
    static MSG: std::sync::LazyLock<u32> = std::sync::LazyLock::new(|| unsafe { RegisterWindowMessageW(w!("SHELLHOOK")) });
    *MSG
}

/// How an existing set of shell windows maps onto the monitors present now.
#[derive(Clone, Copy, Debug, PartialEq)]
struct ScreenPlanItem {
    old: usize,
    monitor: RECT,
    scale: f32,
    changed: bool,
}

#[derive(Clone, Debug, PartialEq)]
struct ScreenPlan {
    keep: Vec<ScreenPlanItem>,
    add: Vec<(RECT, f32)>,
    remove: Vec<usize>,
    primary: usize,
}

/// Pure matching of old window screens to new monitors: keeps exact matches first, then same
/// monitor rect (scale changed), then same origin (resolution changed), then any free slot.
fn plan_screens(old: &[(RECT, f32)], new: &[(RECT, f32)]) -> ScreenPlan {
    let mut used = vec![false; old.len()];
    let mut assigned: Vec<Option<usize>> = vec![None; new.len()];
    for (ni, &(nr, ns)) in new.iter().enumerate() {
        if let Some(oi) = (0..old.len()).find(|&i| !used[i] && old[i].0 == nr && (old[i].1 - ns).abs() < 0.001) {
            used[oi] = true;
            assigned[ni] = Some(oi);
        }
    }
    for (ni, &(nr, _)) in new.iter().enumerate() {
        if assigned[ni].is_none()
            && let Some(oi) = (0..old.len()).find(|&i| !used[i] && old[i].0 == nr)
        {
            used[oi] = true;
            assigned[ni] = Some(oi);
        }
    }
    for (ni, &(nr, _)) in new.iter().enumerate() {
        if assigned[ni].is_none()
            && let Some(oi) = (0..old.len()).find(|&i| !used[i] && old[i].0.left == nr.left && old[i].0.top == nr.top)
        {
            used[oi] = true;
            assigned[ni] = Some(oi);
        }
    }
    for ni in 0..new.len() {
        if assigned[ni].is_none()
            && let Some(oi) = (0..old.len()).find(|&i| !used[i])
        {
            used[oi] = true;
            assigned[ni] = Some(oi);
        }
    }
    let mut keep = Vec::new();
    let mut add = Vec::new();
    for (ni, &(nr, ns)) in new.iter().enumerate() {
        match assigned[ni] {
            Some(oi) => {
                let changed = old[oi].0 != nr || (old[oi].1 - ns).abs() >= 0.001;
                keep.push(ScreenPlanItem { old: oi, monitor: nr, scale: ns, changed });
            }
            None => add.push((nr, ns)),
        }
    }
    let remove: Vec<usize> = (0..old.len()).filter(|&i| !used[i]).collect();
    let primary = new.iter().position(|(r, _)| r.left == 0 && r.top == 0).unwrap_or(0);
    ScreenPlan { keep, add, remove, primary }
}

/// Keeps each surviving monitor's original work area while adopting newly attached monitors.
fn merge_bar_monitors(old: &[(RECT, RECT, f32)], new: &[(RECT, RECT, f32)]) -> Vec<(RECT, RECT, f32)> {
    let mut used = vec![false; old.len()];
    new.iter()
        .map(|&(mon, work, scale)| {
            let found = (0..old.len())
                .find(|&i| !used[i] && old[i].0 == mon)
                .or_else(|| (0..old.len()).find(|&i| !used[i] && old[i].0.left == mon.left && old[i].0.top == mon.top));
            if let Some(i) = found {
                used[i] = true;
                (mon, old[i].1, scale)
            } else {
                (mon, work, scale)
            }
        })
        .collect()
}

/// Where the work area of a screen ends for `reserve_dips` at `scale`.
fn work_floor(m: RECT, reserve_dips: f32, scale: f32, alone: bool) -> i32 {
    m.bottom - if alone && (m.left, m.top) != (0, 0) { 0 } else { (reserve_dips * scale).round() as i32 }
}

/// Converts a DIP rectangle `r` on monitor `m` at `scale` into clamped physical screen pixels.
fn screen_area(m: RECT, r: ui::Rect, scale: f32) -> RECT {
    RECT {
        left: (m.left + (r.x * scale).floor() as i32).max(m.left),
        top: (m.top + (r.y * scale).floor() as i32).max(m.top),
        right: (m.left + (r.right() * scale).ceil() as i32).min(m.right),
        bottom: (m.top + (r.bottom() * scale).ceil() as i32).min(m.bottom),
    }
}

/// The strip of a screen along the edge the dock stands at.
fn foot(m: RECT, deep: i32, edge: usize) -> RECT {
    match edge {
        1 => RECT { right: (m.left + deep).min(m.right), ..m },
        2 => RECT { left: (m.right - deep).max(m.left), ..m },
        crate::dock::TOP => RECT { bottom: (m.top + deep).min(m.bottom), ..m },
        _ => RECT { top: (m.bottom - deep).max(m.top), ..m },
    }
}

fn reserved(mut r: RECT, gap: i32, edge: usize) -> RECT {
    match edge { 1 => r.left += gap, 2 => r.right -= gap, crate::dock::TOP => r.top += gap, _ => r.bottom -= gap }
    r
}

/// True when any monitor where our dock reserves space no longer matches its reserved floor.
fn work_area_off(tracked: &[(RECT, RECT, f32)], now: &[(RECT, RECT, f32)], reserve_dips: f32, alone: bool, edge: usize) -> bool {
    tracked.iter().any(|(m, _, s)| {
        let floor = work_floor(*m, reserve_dips, *s, alone);
        now.iter().any(|(n, work, _)| n == m && *work != reserved(*m, m.bottom - floor, edge))
    })
}

fn primary_index(mon_list: &[(RECT, RECT, f32)]) -> usize {
    mon_list.iter().position(|(r, _, _)| r.left == 0 && r.top == 0).unwrap_or(0)
}

fn add_desktop_window(
    dev: &Device,
    instance: HMODULE,
    r: RECT,
    forced: Option<bool>,
    is_primary: bool,
    switcher: HWND,
    clips: HWND,
    emoji: HWND,
) -> Result<HWND> {
    let (w, h) = ((r.right - r.left).max(1), (r.bottom - r.top).max(1));
    // SAFETY: creates and binds a top-level desktop window owned by this thread.
    unsafe {
        let dhwnd = CreateWindowExW(
            WS_EX_NOREDIRECTIONBITMAP | WS_EX_TOOLWINDOW,
            w!("meniscus.Desktop"),
            w!("Meniscus Desktop"),
            WS_POPUP,
            r.left,
            r.top,
            w,
            h,
            None,
            None,
            Some(instance.into()),
            None,
        )?;
        crate::drop::accept(dhwnd, held_over);
        let scale = GetDpiForWindow(dhwnd).max(96) as f32 / 96.0;
        let size = (w as u32, h as u32);
        let surface = Surface::desktop(dev, dhwnd, size.0, size.1)?;
        let mut scene = Scene::new(dev, size, scale, forced.unwrap_or_else(style::dark))?;
        scene.ui.still = !style::motion();
        scene.desktop_only = true;
        scene.desktop_icons = is_primary;
        WINDOWS.with(|all| {
            all.borrow_mut().push(Window {
                hwnd: dhwnd,
                had: None,
                menued: false,
                theirs: None,
                failed: 0,
                desk: HWND::default(),
                lent: None,
                glass: dhwnd,
                back: HWND::default(),
                taking: None,
                due: None,
                covered: false,
                near: false,
                live: false,
                pointed: None,
                resting: false,
                unused: None,
                sight: 0,
                wait: LIVELY,
                hz: hz(r),
                looked: None,
                around: (0, None),
                eye: None,
                readied: false,
                laid: 0,
                sheds: 0,
                changed: std::cell::Cell::new(true),
                photographed: Vec::new(),
                scene,
                surface,
                scale,
                last: None,
                turned: None,
                forced,
                watch: Watch::idle(),
                sound: None,
                wifi: None,
                bt: None,
                switcher,
                clips,
                emoji,
                reading: None,
                read_again: false,
                dock_only: false,
                desktop_only: true,
                monitor: r,
                rgn: Vec::new(),
            });
        });
        Ok(dhwnd)
    }
}

fn add_dock_window(
    dev: &Device,
    instance: HMODULE,
    class_name: windows_core::PCWSTR,
    ex: WINDOW_EX_STYLE,
    r: RECT,
    forced: Option<bool>,
    dock_only: bool,
    switcher: HWND,
    clips: HWND,
    emoji: HWND,
) -> Result<HWND> {
    let (w, h) = ((r.right - r.left).max(1), (r.bottom - r.top).max(1));
    // SAFETY: creates and binds the dock window and its companion click-through glass window.
    unsafe {
        let hwnd = CreateWindowExW(
            ex,
            class_name,
            if dock_only { w!("Meniscus Dock") } else { w!("Meniscus preview") },
            WS_POPUP,
            r.left,
            r.top,
            w,
            h,
            None,
            None,
            Some(instance.into()),
            None,
        )?;
        let scale = GetDpiForWindow(hwnd).max(96) as f32 / 96.0;
        let size = (w as u32, h as u32);
        let glass = if dock_only {
            let how = WS_EX_NOREDIRECTIONBITMAP | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_TRANSPARENT | WS_EX_LAYERED;
            let glass = CreateWindowExW(how, w!("meniscus.Glass"), w!(""), WS_POPUP, r.left, r.top, w, h, None, None, Some(instance.into()), None)?;
            SetLayeredWindowAttributes(glass, COLORREF(0), 255, LWA_ALPHA)?;
            glass
        } else {
            hwnd
        };
        if dock_only {
            crate::drop::accept(hwnd, held_over_bin);
        }
        let surface = Surface::on(dev, glass, size.0, size.1, 2)?;
        let mut scene = Scene::new(dev, size, scale, forced.unwrap_or_else(style::dark))?;
        scene.ui.still = !style::motion();
        scene.dock_only = dock_only;
        scene.peek = Peek::new(hwnd.0 as isize, WM_PEEK);
        WINDOWS.with(|all| {
            all.borrow_mut().push(Window {
                hwnd,
                had: None,
                menued: false,
                theirs: None,
                failed: 0,
                desk: HWND::default(),
                lent: None,
                glass,
                back: HWND::default(),
                taking: None,
                due: None,
                covered: false,
                near: false,
                live: false,
                pointed: None,
                resting: false,
                unused: None,
                sight: 0,
                wait: LIVELY,
                hz: hz(r),
                looked: None,
                around: (0, None),
                eye: None,
                readied: false,
                laid: 0,
                sheds: 0,
                changed: std::cell::Cell::new(true),
                photographed: Vec::new(),
                scene,
                surface,
                scale,
                last: None,
                turned: None,
                forced,
                watch: Watch::idle(),
                sound: None,
                wifi: None,
                bt: None,
                switcher,
                clips,
                emoji,
                reading: None,
                read_again: false,
                dock_only,
                desktop_only: false,
                monitor: r,
                rgn: Vec::new(),
            });
        });
        with(hwnd, Window::status);
        Ok(hwnd)
    }
}

/// Applies monitor changes (resolution, DPI, plug, unplug) in place without destroying surviving
/// shell windows or reloading wallpaper/icons. Removals wait 1.5 s unchanged to ignore sleeping
/// monitors. Falls back to [`anew`] only if creating a new monitor window fails.
fn reconcile_screens() {
    let now_list: Vec<(RECT, RECT, f32)> = monitors().into_iter().filter(|m| m.0.right > m.0.left && m.0.bottom > m.0.top).collect();
    let new_screens: Vec<(RECT, f32)> = now_list.iter().map(|&(r, _, s)| (r, s)).collect();
    let (dock_only, forced, switcher, clips, emoji, dev, stock, state, old_desk, old_dock, old_primary, old_desk_hwnd) = match WINDOWS.with(|all| {
        let list = all.try_borrow().ok()?;
        let first = list.iter().find(|w| w.dock_only)?;
        let old_desk: Vec<(HWND, RECT, f32)> = list.iter().filter(|w| w.desktop_only).map(|w| (w.hwnd, w.monitor, w.scale)).collect();
        let old_dock: Vec<(HWND, RECT, f32)> = list.iter().filter(|w| w.dock_only).map(|w| (w.hwnd, w.monitor, w.scale)).collect();
        Some((
            true,
            first.forced,
            first.switcher,
            first.clips,
            first.emoji,
            first.scene.ui.board.device().clone(),
            first.scene.stock_clone(),
            first.scene.state,
            old_desk,
            old_dock,
            PRIMARY.load(Ordering::Relaxed),
            DESK.load(Ordering::Relaxed),
        ))
    }) {
        Some(v) => v,
        None => return,
    };
    let old_dock_screens: Vec<(RECT, f32)> = old_dock.iter().map(|&(_, r, s)| (r, s)).collect();
    let now_t = Instant::now();
    let (allow_remove, next_pending) = PENDING_REMOVAL.with(|slot| decide_removal(&old_dock_screens, &new_screens, slot.borrow().as_ref(), now_t, REMOVE_WAIT));
    PENDING_REMOVAL.with(|slot| *slot.borrow_mut() = next_pending.clone());
    if now_list.is_empty() {
        return;
    }
    if let Some((_, since)) = next_pending {
        let left_ms = REMOVE_WAIT.saturating_sub(now_t.duration_since(since)).as_millis().max(60) as u32;
        let p = PRIMARY.load(Ordering::Relaxed);
        if p != 0 {
            // SAFETY: schedules a single wakeup to complete removal if the monitor stays gone.
            unsafe { SetTimer(Some(HWND(p as _)), SCREENS, left_ms, None) };
        }
    }
    let Some(stock) = stock else {
        // Initial art hasn't arrived yet: fall back cleanly.
        return anew();
    };
    let desk_plan = plan_screens(&old_desk.iter().map(|&(_, r, s)| (r, s)).collect::<Vec<_>>(), &new_screens);
    let dock_plan = plan_screens(&old_dock_screens, &new_screens);
    let primary_rect = new_screens[dock_plan.primary].0;

    // 1. Update surviving windows in place (no hide, no destroy, no flash).
    for item in &desk_plan.keep {
        let h = old_desk[item.old].0;
        let is_primary = item.monitor == primary_rect;
        with(h, |w| {
            w.scene.desktop_icons = is_primary;
            w.apply_screen(item.monitor, item.scale);
        });
    }
    let mut new_primary = HWND::default();
    let mut new_desk = HWND::default();
    for item in &desk_plan.keep {
        if item.monitor == primary_rect {
            new_desk = old_desk[item.old].0;
        }
    }
    for item in &dock_plan.keep {
        let h = old_dock[item.old].0;
        if item.monitor == primary_rect {
            new_primary = h;
        }
        with(h, |w| {
            w.apply_screen(item.monitor, item.scale);
        });
    }

    // 2. Create windows for newly plugged-in monitors, sharing already-loaded stock.
    let instance = match unsafe { GetModuleHandleW(None) } {
        Ok(i) => i,
        Err(_) => return anew(),
    };
    let ex = WS_EX_NOREDIRECTIONBITMAP | WS_EX_TOPMOST | WS_EX_TOOLWINDOW;
    for &(r, scale) in &desk_plan.add {
        let is_primary = r == primary_rect;
        let Ok(dhwnd) = add_desktop_window(&dev, instance, r, forced, is_primary, switcher, clips, emoji) else {
            return anew();
        };
        if is_primary {
            new_desk = dhwnd;
        }
        with(dhwnd, |w| {
            w.scene.furnish(stock.clone());
            w.apply_screen(r, scale);
            // SAFETY: our own window; keep below apps.
            let _ = unsafe { SetWindowPos(w.hwnd, Some(HWND_BOTTOM), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW) };
        });
    }
    for &(r, scale) in &dock_plan.add {
        let Ok(hwnd) = add_dock_window(&dev, instance, w!("meniscus.Dock"), ex, r, forced, dock_only, switcher, clips, emoji) else {
            return anew();
        };
        if r == primary_rect {
            new_primary = hwnd;
        }
        with(hwnd, |w| {
            w.scene.furnish(stock.clone());
            w.scene.state = state;
            w.apply_screen(r, scale);
            // SAFETY: our own windows; show without taking focus.
            unsafe {
                if w.glass != w.hwnd {
                    let _ = ShowWindow(w.glass, SW_SHOWNOACTIVATE);
                }
                let _ = ShowWindow(w.hwnd, SW_SHOWNOACTIVATE);
                SetTimer(Some(w.hwnd), CLOCK, w.next(), None);
            }
            w.cover(false);
        });
    }

    // A display that came may have a picture of its own.
    *WALL_MARK.lock().unwrap_or_else(|e| e.into_inner()) = None;
    let first = if new_primary == HWND::default() { HWND(old_primary as _) } else { new_primary };
    // SAFETY: a timer of our own window.
    unsafe { SetTimer(Some(first), REHANG, 400, None) };

    // 3. Migrate primary / desk attachments BEFORE retiring old handles so nothing posts to a dead window.
    if new_primary != HWND::default() && new_primary.0 as isize != old_primary {
        migrate_primary(HWND(old_primary as _), new_primary);
    }
    if new_desk != HWND::default() && new_desk.0 as isize != old_desk_hwnd {
        DESK.store(new_desk.0 as isize, Ordering::Relaxed);
        desktop::watch(&DESK, WM_FILES);
    }

    // 4. Remove windows whose monitors stayed unplugged for the full debounce window.
    if allow_remove {
        let mut remove_hwnds: Vec<HWND> = Vec::new();
        for &idx in &desk_plan.remove {
            remove_hwnds.push(old_desk[idx].0);
        }
        for &idx in &dock_plan.remove {
            remove_hwnds.push(old_dock[idx].0);
        }
        if !remove_hwnds.is_empty() {
            let gone: Vec<Window> = WINDOWS.with(|all| {
                let mut list = all.borrow_mut();
                let mut out = Vec::new();
                let mut i = 0;
                while i < list.len() {
                    if remove_hwnds.contains(&list[i].hwnd) {
                        out.push(list.remove(i));
                    } else {
                        i += 1;
                    }
                }
                out
            });
            let handles: Vec<HWND> = gone.iter().flat_map(|w| if w.glass != w.hwnd { vec![w.hwnd, w.glass] } else { vec![w.hwnd] }).collect();
            retire_handles(&handles);
            drop(gone);
            // SAFETY: retired windows owned by this thread; WM_DESTROY sees them in RETIRING and will not quit.
            unsafe {
                for h in handles {
                    crate::drop::refuse(h);
                    let _ = DestroyWindow(h);
                }
            }
        }
    }

    // 5. Re-apply work area and hide any newly appeared native taskbars.
    let reserve = with(new_primary, |w| w.scene.reserve_dips()).unwrap_or(0.0);
    NATIVE_BARS.with(|slot| {
        if let Some(bars) = slot.borrow_mut().as_mut() {
            bars.sync_monitors(&now_list, reserve);
        }
    });
}

/// Set when all windows are to be made anew: another set of monitors, or a graphics driver that
/// started again.
static ANEW: AtomicBool = AtomicBool::new(false);

fn anew() {
    ANEW.store(true, Ordering::Relaxed);
    // SAFETY: ends the message loop of this thread, which `run` starts again.
    unsafe { PostQuitMessage(0) };
}

/// How long after its start the dock looks for taskbars that Windows is only just putting up.
const EARLY_FOR: std::time::Duration = std::time::Duration::from_secs(15);
static BEGAN: std::sync::LazyLock<Instant> = std::sync::LazyLock::new(Instant::now);

/// How long explorer runs, whose window this is.
fn explorer_age(its: HWND) -> Option<u64> {
    let mut pid = 0;
    let (mut made, mut other) = (FILETIME::default(), [FILETIME::default(); 3]);
    let now;
    // SAFETY: queries into locals; the handle is closed.
    unsafe {
        use windows::Win32::System::Threading::{GetProcessTimes, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION};
        GetWindowThreadProcessId(its, Some(&mut pid));
        let p = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let [a, b, c] = &mut other;
        let got = GetProcessTimes(p, &mut made, a, b, c);
        let _ = CloseHandle(p);
        got.ok()?;
        now = windows::Win32::System::SystemInformation::GetSystemTimeAsFileTime();
    }
    let ms = |t: FILETIME| (u64::from(t.dwHighDateTime) << 32 | u64::from(t.dwLowDateTime)) / 10_000;
    Some(ms(now).saturating_sub(ms(made)))
}

/// Whether explorer has its desktop and taskbar. A tray of ours that came first could keep it from
/// making them, and its desktop would cover ours.
fn explorer_there() -> bool {
    // SAFETY: plain queries.
    unsafe { FindWindowW(w!("Shell_TrayWnd"), None).is_ok() && !GetShellWindow().is_invalid() }
}

/// What has to do with explorer's own taskbar, once that is there.
fn beside_explorer(primary: HWND) {
    crate::boot::mark("explorer");
    NATIVE_BARS.with(|slot| slot.borrow_mut().as_mut().map(NativeBars::away));
    crate::tray::host::start(primary);
    each(|w| {
        if w.desktop_only {
            // SAFETY: a window of this thread. Explorer's desktop may have come over ours.
            let _ = unsafe { SetWindowPos(w.hwnd, Some(HWND_BOTTOM), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE) };
        }
    });
    told_when(false);
}

/// The apps of the dock as they are now, kept for the next start.
fn read_apps() -> Vec<art::App> {
    crate::icons_kept::ahead();
    let docked = art::docked();
    crate::boot::keep(&docked);
    crate::boot::mark("apps");
    docked
}

/// Has the services the corner asks started on a thread of their own, then tells the dock.
fn wake(hwnd: HWND) {
    let to = hwnd.0 as isize;
    std::thread::spawn(move || {
        // SAFETY: COM of this thread, and a post without pointers.
        unsafe {
            let com = CoInitializeEx(None, COINIT_APARTMENTTHREADED).is_ok();
            Watch::wake();
            let _ = PostMessageW(Some(HWND(to as _)), WM_WAKE, WPARAM(0), LPARAM(0));
            if com {
                CoUninitialize();
            }
        }
    });
}

/// Leaves in the log how long after the sign-in the dock was there, and where the time of its start went:
/// once all of it is there, or `anyway`.
fn told_when(anyway: bool) {
    static ONCE: std::sync::Once = std::sync::Once::new();
    if !(anyway || ["frame", "apps", "explorer"].iter().all(|m| crate::boot::at(m).is_some())) {
        return;
    }
    ONCE.call_once(|| {
        crate::boot::hurry(false);
        // SAFETY: a plain query.
        let desktop = unsafe { GetShellWindow() };
        if let Some(explorer) = explorer_age(desktop).filter(|a| *a < 120_000) {
            let shown = crate::boot::at("frame").unwrap_or_default();
            let after = explorer.saturating_sub((crate::boot::age() as u64).saturating_sub(shown.into()));
            crate::stay::note(&format!("the dock is up {after} ms after explorer started, {shown} ms after itself; {}", crate::boot::steps()));
        }
    });
}

pub fn run(forced: Option<bool>, dock_only: bool) -> Result<()> {
    if dock_only {
        // One desktop at a time.
        // SAFETY: a mutex that lives as long as this program.
        let first = unsafe {
            let _ = windows::Win32::System::Threading::CreateMutexW(None, true, w!("Local\\meniscus.dock"))?;
            GetLastError() != ERROR_ALREADY_EXISTS
        };
        if !first {
            return Ok(());
        }
    }
    if dock_only {
        std::sync::LazyLock::force(&BEGAN);
        crate::boot::mark("main");
        crate::boot::hurry(true);
        std::thread::spawn(crate::boot::prefetch);
    }
    let mut failed = 0;
    loop {
        ANEW.store(false, Ordering::Relaxed);
        let done = stand(forced, dock_only);
        clear();
        if done.is_err() && failed < 5 {
            // A driver that is just starting again needs a moment.
            failed += 1;
            std::thread::sleep(std::time::Duration::from_millis(400 * failed));
        } else if !ANEW.load(Ordering::Relaxed) {
            if dock_only {
                crate::files::standby::end();
            }
            NATIVE_BARS.with(|slot| slot.borrow_mut().take());
            return done;
        } else {
            failed = 0;
        }
    }
}

/// Files are held over the desktop.
fn held_over(hwnd: HWND, at: Option<POINT>, files: &[String]) -> Option<String> {
    with(hwnd, |w| {
        let s = w.scale;
        let into = w.scene.held_over(at.map(|p| point(p.x as f32 / s, p.y as f32 / s)), files);
        w.again();
        into
    })
    .flatten()
}

/// Dropping on the rail pins files. The Recycle Bin retains its own drop action.
fn held_over_bin(hwnd: HWND, at: Option<POINT>, files: &[String]) -> Option<String> {
    with(hwnd, |w| {
        let s = w.scale;
        let into = w.scene.held_over_bin(at.map(|p| point(p.x as f32 / s, p.y as f32 / s)), files);
        w.again();
        into
    })
    .flatten()
}

/// Something went into the bin or out of it by our own hand: its icon is looked at now, not when Windows says so.
pub fn bin_changed() {
    let to = PRIMARY.load(Ordering::Relaxed);
    if to != 0 {
        // SAFETY: a post without pointers.
        let _ = unsafe { PostMessageW(Some(HWND(to as _)), WM_REBIN, WPARAM(0), LPARAM(0)) };
    }
}

/// Whether the bin is on the desktop or in the dock.
fn bin_shown(c: &Config) -> bool {
    c.dock_bin || c.show_icons
}

/// Draws the bin anew where it is shown, if it is full now and was empty, or the other way round.
fn rebin(hwnd: HWND, dock: bool) {
    // 2: nobody looked yet.
    static WAS: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(2);
    let to = hwnd.0 as isize;
    // Many things in it take a moment to count.
    std::thread::spawn(move || {
        let full = u8::from(crate::fileops::in_bin().0 > 0);
        if WAS.swap(full, Ordering::Relaxed) == full {
            return;
        }
        let desk = DESK.load(Ordering::Relaxed);
        // SAFETY: posts without pointers.
        unsafe {
            if desk != 0 {
                let _ = PostMessageW(Some(HWND(desk as _)), WM_FILES, WPARAM(0), LPARAM(0));
            }
            if dock {
                let _ = PostMessageW(Some(HWND(to as _)), WM_REBIN, WPARAM(1), LPARAM(0));
            }
        }
    });
}

/// Has Windows tell `hwnd` when the bin changes, while it is shown; it says nothing otherwise.
fn watch_bin(hwnd: HWND, on: bool) {
    use windows::Win32::UI::Shell::*;
    static TOLD: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let was = TOLD.load(Ordering::Relaxed);
    if on == (was != 0) {
        return;
    }
    // SAFETY: the list of ids is Windows' and given back; the registration is of our own window.
    unsafe {
        if !on {
            let _ = SHChangeNotifyDeregister(was);
            TOLD.store(0, Ordering::Relaxed);
            return;
        }
        let Ok(bin) = SHGetKnownFolderIDList(&FOLDERID_RecycleBinFolder, 0, None) else { return };
        let entry = SHChangeNotifyEntry { pidl: bin, fRecursive: true.into() };
        let what = SHCNE_CREATE | SHCNE_DELETE | SHCNE_MKDIR | SHCNE_RMDIR | SHCNE_RENAMEITEM | SHCNE_RENAMEFOLDER | SHCNE_UPDATEDIR | SHCNE_UPDATEIMAGE;
        TOLD.store(SHChangeNotifyRegister(hwnd, SHCNRF_ShellLevel | SHCNRF_InterruptLevel, what.0 as i32, WM_BIN, 1, &entry), Ordering::Relaxed);
        windows::Win32::UI::Shell::ILFree(Some(bin));
    }
}

/// Takes every window down.
fn clear() {
    float::forget_all();
    let all = WINDOWS.with(|all| std::mem::take(&mut *all.borrow_mut()));
    let handles: Vec<HWND> = all.iter().flat_map(|w| [w.hwnd, w.glass]).collect();
    drop(all);
    // SAFETY: windows of this thread, then the quit messages their ends left behind.
    unsafe {
        for h in handles {
            crate::drop::refuse(h);
            let _ = DestroyWindow(h);
        }
        let mut msg = MSG::default();
        while PeekMessageW(&mut msg, None, WM_QUIT, WM_QUIT, PM_REMOVE).as_bool() {}
    }
}

fn stand(forced: Option<bool>, dock_only: bool) -> Result<()> {
    // SAFETY: windows of this thread, their class, and their message loop.
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()?;
        let _ = windows::Win32::System::Ole::OleInitialize(None);
        let instance = GetModuleHandleW(None)?;
        let class = WNDCLASSW {
            lpfnWndProc: Some(proc),
            hInstance: instance.into(),
            lpszClassName: if dock_only { w!("meniscus.Dock") } else { w!("meniscus.Preview") },
            hCursor: LoadCursorW(None, IDC_ARROW)?,
            ..Default::default()
        };
        RegisterClassW(&class);
        if dock_only {
            let desk_class = WNDCLASSW {
                lpfnWndProc: Some(proc),
                hInstance: instance.into(),
                lpszClassName: w!("meniscus.Desktop"),
                hCursor: LoadCursorW(None, IDC_ARROW)?,
                ..Default::default()
            };
            RegisterClassW(&desk_class);
            RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(DefWindowProcW_), hInstance: instance.into(), lpszClassName: w!("meniscus.Glass"), ..Default::default() });
        }
        let mon_list = if dock_only {
            monitors()
        } else {
            let mut cursor = POINT::default();
            let _ = GetCursorPos(&mut cursor);
            let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
            let m = MonitorFromPoint(cursor, MONITOR_DEFAULTTOPRIMARY);
            let _ = GetMonitorInfoW(m, &mut info);
            let (mut dx, mut dy) = (96u32, 96u32);
            let _ = GetDpiForMonitor(m, MDT_EFFECTIVE_DPI, &mut dx, &mut dy);
            vec![(info.rcMonitor, info.rcWork, dx.max(96) as f32 / 96.0)]
        };
        if dock_only {
            NATIVE_BARS.with(|slot| match &mut *slot.borrow_mut() {
                // Windows made anew: the taskbars stay away meanwhile.
                Some(bars) => {
                    bars.monitors = mon_list.clone();
                    bars.last_reserve.set(None);
                    bars.away();
                }
                slot => *slot = Some(NativeBars::hide(mon_list.clone())),
            });
        }
        // What the dock shows is read while the graphics driver loads; told where to once there is a window.
        let (tell, told) = std::sync::mpsc::channel::<isize>();
        std::thread::spawn(move || {
            let com = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
            // First what the dock was last time, then what it is: that takes shortcuts and programs to be read.
            *WALL_MARK.lock().unwrap_or_else(|e| e.into_inner()) = Some(shelldata::wallpaper::mark());
            let mut walls = walls_now();
            let wallpaper = walls.main.take();
            crate::ground::keep(wallpaper.as_ref());
            // Those of the other displays come right after the first picture.
            if !walls.others.is_empty() {
                *WALL.lock().unwrap_or_else(|e| e.into_inner()) = Some(walls);
            }
            crate::boot::mark("wallpaper");
            let mut docked = crate::boot::dock();
            let was_kept = !docked.is_empty();
            if !was_kept {
                docked = read_apps();
            }
            crate::boot::mark("art");
            let Ok(target) = told.recv() else { return };
            if let Ok(mut slot) = ART.lock() {
                *slot = Some(Art { wallpaper, docked, all: Vec::new() });
            }
            let _ = PostMessageW(Some(HWND(target as _)), WM_ART, WPARAM(0), LPARAM(0));
            if was_kept {
                let docked = read_apps();
                if let Ok(mut slot) = DOCKED.lock()
                    && !docked.is_empty()
                {
                    *slot = Some(docked);
                }
                let _ = PostMessageW(Some(HWND(target as _)), WM_DOCKED, WPARAM(0), LPARAM(0));
            }
            let all = art::all();
            if let Ok(mut slot) = ALL.lock() {
                *slot = Some(all);
            }
            let _ = PostMessageW(Some(HWND(target as _)), WM_ALL, WPARAM(0), LPARAM(0));
            let _ = com;
        });
        crate::boot::mark("window");
        let dev = Device::new()?;
        crate::boot::mark("device");
        let switcher = float::make(&dev, true, |h| View::Switcher(Switcher::new(h)))?;
        let clips = float::make(&dev, false, |h| View::Clips(Clips::new(h)))?;
        let emoji = float::make(&dev, false, |_| View::Emoji(Emoji::new()))?;
        let ex = if dock_only {
            WS_EX_NOREDIRECTIONBITMAP | WS_EX_TOPMOST | WS_EX_TOOLWINDOW
        } else {
            WS_EX_NOREDIRECTIONBITMAP
        };
        let mut primary = HWND::default();
        let mut primary_desk = HWND::default();
        let primary_idx = primary_index(&mon_list);
        for (idx, (r, _, _)) in mon_list.into_iter().enumerate() {
            if dock_only {
                let dhwnd = add_desktop_window(&dev, instance, r, forced, idx == primary_idx, switcher, clips, emoji)?;
                if idx == primary_idx || primary_desk == HWND::default() {
                    primary_desk = dhwnd;
                }
            }
            let hwnd = add_dock_window(&dev, instance, class.lpszClassName, ex, r, forced, dock_only, switcher, clips, emoji)?;
            if idx == primary_idx {
                primary = hwnd;
                PRIMARY.store(hwnd.0 as isize, Ordering::Relaxed);
            }
        }
        let desk_target = if dock_only { primary_desk } else { primary };
        DESK.store(desk_target.0 as isize, Ordering::Relaxed);
        // The dock's layer shows the menus of the desktop.
        fill(primary);
        desktop::watch(&DESK, WM_FILES);
        crate::snip::settings(&Config::load());
        crate::toast::settings(&Config::load());
        keys::listen(primary);
        if dock_only {
            keys::watch_win(primary);
            crate::toast::start();
            crate::replay::settings(&Config::load());
            crate::boxes::settings(&Config::load());
            crate::update::settings(&Config::load());
            crate::quiet::look(primary, WM_STATUS);
        }
        let _ = RegisterShellHookWindow(primary);
        if dock_only && BEGAN.elapsed() < EARLY_FOR {
            SetTimer(Some(primary), EARLY, 500, None);
        }
        if dock_only && explorer_there() {
            beside_explorer(primary);
        } else if dock_only {
            SetTimer(Some(primary), UNTIL_EXPLORER, 100, None);
        }
        crate::boot::mark("surfaces");
        let _ = tell.send(primary.0 as isize);
        if dock_only {
            SetTimer(Some(primary), SPARE_TIMER, SPARE_AFTER, None);
        }
        // Told of it by the system; nothing is asked over and over.
        let hook = SetWinEventHook(EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_FOREGROUND, None, Some(fronted), 0, 0, WINEVENT_OUTOFCONTEXT);
        let restores = SetWinEventHook(EVENT_SYSTEM_MINIMIZEEND, EVENT_SYSTEM_MINIMIZEEND, None, Some(restored), 0, 0, WINEVENT_OUTOFCONTEXT);
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        let _ = UnhookWinEvent(hook);
        let _ = UnhookWinEvent(restores);
        clips::stop(clips);
    }
    Ok(())
}

unsafe extern "system" fn fronted(_: HWINEVENTHOOK, _: u32, _: HWND, _: i32, _: i32, _: u32, _: u32) {
    front_changed();
}

/// The window in front the docks know of.
static FRONT: std::sync::atomic::AtomicIsize = std::sync::atomic::AtomicIsize::new(0);
/// HSHELL_WINDOWACTIVATED, for a window that fills a screen.
const HSHELL_RUDEAPPACTIVATED: u32 = HSHELL_WINDOWACTIVATED | 0x8000;

fn front_changed() {
    each(|w| {
        // SAFETY: a message to our own window.
        let _ = unsafe { PostMessageW(Some(w.hwnd), WM_FRONT, WPARAM(0), LPARAM(0)) };
    });
}

/// What our desktop goes right below, to stand on Windows' own. At the very bottom it would be under
/// that one, which is black, until Explorer puts them right.
fn above_windows(desk: HWND) -> HWND {
    // SAFETY: queries of windows that may be gone.
    unsafe {
        let Ok(theirs) = FindWindowW(w!("Progman"), None) else { return HWND_BOTTOM };
        let mut next = GetWindow(theirs, GW_HWNDPREV);
        while let Ok(h) = next {
            if h != desk {
                return h;
            }
            next = GetWindow(h, GW_HWNDPREV);
        }
        HWND_BOTTOM
    }
}

/// Our desktop back below every other window. One that opens without taking the focus goes right
/// below the active window: while that is our desktop, nobody would see it.
fn sink() {
    let mut desks = Vec::new();
    each(|w| {
        if w.desktop_only {
            desks.push(w.hwnd);
        }
    });
    for desk in desks {
        // SAFETY: queries of windows that may be gone, and a request about our own one.
        unsafe {
            let mut next = GetWindow(desk, GW_HWNDNEXT);
            while let Ok(h) = next {
                let mut class = [0u16; 32];
                let n = GetClassNameW(h, &mut class).max(0) as usize;
                let base = ["Progman", "WorkerW", "meniscus.Desktop"].contains(&String::from_utf16_lossy(&class[..n]).as_str());
                if !base && IsWindowVisible(h).as_bool() && !IsIconic(h).as_bool() {
                    let _ = SetWindowPos(desk, Some(HWND_BOTTOM), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
                    break;
                }
                next = GetWindow(h, GW_HWNDNEXT);
            }
        }
    }
}

unsafe extern "system" fn restored(_: HWINEVENTHOOK, _: u32, _: HWND, _: i32, _: i32, _: u32, _: u32) {
    sink();
}

/// Brings our own window to the front, also when the last click was not on it.
/// The window of the dock on the main screen.
pub fn primary() -> HWND {
    HWND(PRIMARY.load(Ordering::Relaxed) as _)
}

/// Lets a window of ours come to the front.
pub fn may_front() {
    // SAFETY: an empty input makes this process the last one that sent any, which Windows asks for.
    unsafe {
        let input = INPUT { r#type: INPUT_MOUSE, ..Default::default() };
        SendInput(&[input], size_of::<INPUT>() as i32);
        let _ = AllowSetForegroundWindow(ASFW_ANY);
    }
}

pub fn front_us(h: HWND) {
    may_front();
    // SAFETY: a window of ours, or one that is gone.
    unsafe {
        let _ = SetForegroundWindow(h);
    }
}

/// How many pictures a second the screen at `r` shows.
pub fn hz(r: RECT) -> f32 {
    let mut info = MONITORINFOEXW::default();
    info.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
    let mut mode = DEVMODEW { dmSize: size_of::<DEVMODEW>() as u16, ..Default::default() };
    // SAFETY: queries into structs of the sizes they tell.
    unsafe {
        let m = MonitorFromRect(&r, MONITOR_DEFAULTTONEAREST);
        if GetMonitorInfoW(m, (&raw mut info).cast()).as_bool() {
            let _ = EnumDisplaySettingsW(windows_core::PCWSTR(info.szDevice.as_ptr()), ENUM_CURRENT_SETTINGS, &mut mode);
        }
    }
    if mode.dmDisplayFrequency > 1 { mode.dmDisplayFrequency as f32 } else { 60.0 }
}

/// Whether it fills the screen it is on.
pub fn fills_screen(h: HWND) -> bool {
    filled_by(h).is_some()
}

/// The monitor that `front` fills to its edges, frame and all: a game, a film.
fn filled_by(front: HWND) -> Option<RECT> {
    // SAFETY: queries into sized locals.
    unsafe {
        if front.is_invalid() || !IsWindowVisible(front).as_bool() || IsIconic(front).as_bool() {
            return None;
        }
        let mut class = [0u16; 64];
        let n = GetClassNameW(front, &mut class).max(0) as usize;
        let class = String::from_utf16_lossy(&class[..n]);
        let framed = GetWindowLongW(front, GWL_STYLE) as u32 & WS_CAPTION.0 == WS_CAPTION.0;
        // A picture or a film of ours fills it as any other. The dock, a screenshot and the like have no frame.
        if class.starts_with("meniscus.") && !framed || ["Progman", "WorkerW", "Shell_TrayWnd", "Windows.UI.Core.CoreWindow", "XamlExplorerHostIslandWindow"].contains(&class.as_str()) {
            return None;
        }
        let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
        let mut r = RECT::default();
        if !GetMonitorInfoW(MonitorFromWindow(front, MONITOR_DEFAULTTONEAREST), &mut info).as_bool() || GetWindowRect(front, &mut r).is_err() {
            return None;
        }
        let m = info.rcMonitor;
        fills(r, m, IsZoomed(front).as_bool() && framed).then_some(m)
    }
}

/// A window of this program that can be moved about: Files, a picture, a film.
fn framed_of_ours(h: HWND) -> bool {
    let mut owner = 0u32;
    // SAFETY: plain queries.
    unsafe {
        GetWindowThreadProcessId(h, Some(&mut owner));
        owner == std::process::id() && GetWindowLongW(h, GWL_STYLE) as u32 & WS_CAPTION.0 == WS_CAPTION.0
    }
}

/// Whether a window at `r` fills the screen `m`. A `maximized` one with a frame hangs over the edges
/// too, but keeps to the work area: all of the screen where the dock hides.
fn fills(r: RECT, m: RECT, maximized: bool) -> bool {
    !maximized && r.left <= m.left && r.top <= m.top && r.right >= m.right && r.bottom >= m.bottom
}

/// What a window means for the dock of a screen it is on.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Stands {
    /// Nothing: it is elsewhere, cannot be seen, or only floats over the others.
    Beside,
    Fills,
    /// An ordinary one: what is beneath it is not in use.
    Above,
}

/// Whether `monitor` belongs to a game or a film: the first window there that counts fills it. It need not be the
/// one in front, which may be on another screen.
fn taken(front: HWND, monitor: RECT) -> bool {
    unsafe extern "system" fn look(h: HWND, to: LPARAM) -> windows_core::BOOL {
        // SAFETY: the pair below, which waits for the last call.
        let (front, monitor, found) = unsafe { &mut *(to.0 as *mut (HWND, RECT, bool)) };
        let stands = stands(h, h == *front, *monitor);
        *found = stands == Stands::Fills;
        (stands == Stands::Beside).into()
    }
    let mut all = (front, monitor, false);
    // SAFETY: called back only while it runs. It stops at the first window that counts, which is no error.
    unsafe {
        let _ = EnumWindows(Some(look), LPARAM((&raw mut all) as isize));
    }
    all.2
}

fn stands(h: HWND, front: bool, monitor: RECT) -> Stands {
    // SAFETY: queries into sized locals.
    unsafe {
        let mut r = RECT::default();
        if !IsWindowVisible(h).as_bool() || IsIconic(h).as_bool() || GetWindowRect(h, &mut r).is_err() {
            return Stands::Beside;
        }
        // The rim that can be taken hold of, and a maximized window's, reach onto the next screen.
        let (w, d) = (r.right.min(monitor.right) - r.left.max(monitor.left), r.bottom.min(monitor.bottom) - r.top.max(monitor.top));
        if w <= 32 || d <= 32 {
            return Stands::Beside;
        }
        let style = WINDOW_EX_STYLE(GetWindowLongW(h, GWL_EXSTYLE) as u32);
        let floats = WS_EX_TRANSPARENT | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW | WS_EX_LAYERED;
        let mut cloaked = 0u32;
        let _ = DwmGetWindowAttribute(h, DWMWA_CLOAKED, (&raw mut cloaked).cast(), 4);
        // Those of ours with a frame are layered as well, to come and go in one piece.
        let floats = if framed_of_ours(h) { floats & !WS_EX_LAYERED } else { floats };
        if cloaked != 0 || !front && (style & floats).0 != 0 {
            Stands::Beside
        } else if filled_by(h) == Some(monitor) {
            Stands::Fills
        } else if !front && style.contains(WS_EX_TOPMOST) {
            Stands::Beside
        } else {
            Stands::Above
        }
    }
}

/// Each dock leaves a screen that something fills, and is back once nothing does.
fn shelter(front: HWND) {
    each(|w| w.cover(taken(front, w.monitor)));
}

/// How far the shadow of a glass reaches, for a look at what is beside it.
const EDGE: f32 = 24.0;

/// What of `whole` lies to the left, to the right and above `glass`.
fn beside(whole: RECT, glass: RECT) -> Vec<RECT> {
    let (l, r) = (glass.left.clamp(whole.left, whole.right), glass.right.clamp(whole.left, whole.right));
    let top = glass.top.clamp(whole.top, whole.bottom);
    [RECT { right: l, bottom: glass.bottom.clamp(whole.top, whole.bottom), ..whole }, RECT { left: r, bottom: glass.bottom.clamp(whole.top, whole.bottom), ..whole }, RECT { left: l, right: r, bottom: top, ..whole }]
        .into_iter()
        .filter(|b| b.right - b.left > 3 && b.bottom - b.top > 3)
        .collect()
}

/// Whether to go on looking behind a dock: not once the pointer lies still on it and nothing has
/// changed there for a few looks.
fn keeps_looking(still: bool, wait: u32) -> bool {
    !(still && wait >= CALM)
}

/// How many of our glasses are left out of pictures of the screen right now, for a photo of what is behind them.
pub static LOOKING: std::sync::atomic::AtomicIsize = std::sync::atomic::AtomicIsize::new(0);

/// The screen shows something else than a moment ago: every dock looks behind its glass soon.
pub fn look_again() {
    let to = PRIMARY.load(Ordering::Relaxed);
    if to != 0 {
        // SAFETY: a post without pointers to our own window.
        let _ = unsafe { PostMessageW(Some(HWND(to as _)), WM_PLACED, WPARAM(0), LPARAM(0)) };
    }
}

/// The window in front as the docks last looked: where it was, how many looks ago it came to rest, and whether
/// another one is due.
#[derive(Clone, Copy, Default)]
struct Placed {
    at: (isize, RECT),
    rested: usize,
    due: bool,
}

thread_local!(static PLACED: std::cell::Cell<Placed> = const { std::cell::Cell::new(Placed { at: (0, RECT { left: 0, top: 0, right: 0, bottom: 0 }), rested: 0, due: false }) });

fn front_at() -> (isize, RECT) {
    let mut at = RECT::default();
    // SAFETY: queries into a local.
    unsafe {
        let front = GetForegroundWindow();
        let _ = GetWindowRect(front, &mut at);
        (front.0 as isize, at)
    }
}

/// The window in front moved, or may have. A look that is due soon is not put off: a window that is dragged
/// tells of it all the time.
fn placed(hwnd: HWND) {
    let mut p = PLACED.get();
    // Some tell of it again and again and stay where they are.
    if !p.due || p.rested > 0 && p.at != front_at() {
        (p.due, p.rested) = (true, 0);
        PLACED.set(p);
        // SAFETY: a timer of our own window.
        unsafe { SetTimer(Some(hwnd), PLACE, DRAGGED, None) };
    }
}

/// The docks look at what the window in front left behind them, until it has come to rest.
fn look_at_placed(hwnd: HWND) {
    let mut p = PLACED.get();
    let now = front_at();
    let was = std::mem::replace(&mut p.at, now);
    let moves = was != p.at;
    let wait = if moves { Some(DRAGGED) } else { SETTLES.get(p.rested).copied() };
    p.rested = if moves { 0 } else { p.rested + 1 };
    p.due = wait.is_some();
    PLACED.set(p);
    // SAFETY: a timer of our own window.
    unsafe {
        match wait {
            Some(wait) => drop(SetTimer(Some(hwnd), PLACE, wait, None)),
            None => drop(KillTimer(Some(hwnd), PLACE)),
        }
    }
    shelter(HWND(now.0 as _));
    each(|w| {
        // On its way, it concerns only the dock it is behind.
        if w.dock_only && (!moves || w.stands() || was.0 != now.0 || w.at_foot(was.1) || w.at_foot(now.1)) {
            let whole = w.stands();
            w.look_behind(whole);
            w.wake();
        }
    });
}

/// Listens to the window in front alone: when it moves, the glass has something else behind it.
fn follow(front: HWND) {
    unsafe extern "system" fn moved(_: HWINEVENTHOOK, _: u32, h: HWND, what: i32, _: i32, _: u32, _: u32) {
        // SAFETY: a query, then a post to our own window.
        unsafe {
            if what == OBJID_WINDOW.0 && h == GetForegroundWindow() {
                let _ = PostMessageW(Some(HWND(PRIMARY.load(Ordering::Relaxed) as _)), WM_PLACED, WPARAM(0), LPARAM(0));
            }
        }
    }
    thread_local!(static ON: std::cell::Cell<(u32, HWINEVENTHOOK)> = const { std::cell::Cell::new((0, HWINEVENTHOOK(std::ptr::null_mut()))) });
    // SAFETY: one hook of this thread at a time, on one other thread.
    unsafe {
        let mut process = 0;
        let thread = GetWindowThreadProcessId(front, Some(&mut process));
        let (was, hook) = ON.get();
        if thread == was {
            return;
        }
        if !hook.is_invalid() {
            let _ = UnhookWinEvent(hook);
        }
        ON.set((thread, if thread == 0 { HWINEVENTHOOK::default() } else { SetWinEventHook(EVENT_OBJECT_LOCATIONCHANGE, EVENT_OBJECT_LOCATIONCHANGE, None, Some(moved), process, thread, WINEVENT_OUTOFCONTEXT) }));
    }
}

thread_local!(static LAPS: std::cell::RefCell<(Option<Instant>, Vec<(&'static str, u32)>)> = const { std::cell::RefCell::new((None, Vec::new())) });

/// For [`times`]: what went on since the last one was `what`.
pub fn lap(what: &'static str) {
    static ON: std::sync::LazyLock<bool> = std::sync::LazyLock::new(|| std::env::var_os("MENISCUS_TIMES").is_some());
    if *ON {
        LAPS.with_borrow_mut(|l| {
            let now = Instant::now();
            if let Some(was) = l.0.replace(now) {
                l.1.push((what, (now - was).as_micros() as u32));
            }
        });
    }
}

/// With MENISCUS_TIMES set to a file: how long each frame took, and its parts.
fn times(what: &str, dt: f32, parts: &[std::time::Duration]) {
    static FILE: std::sync::LazyLock<Option<Mutex<std::fs::File>>> = std::sync::LazyLock::new(|| Some(Mutex::new(std::fs::File::create(std::env::var("MENISCUS_TIMES").ok()?).ok()?)));
    static FROM: std::sync::LazyLock<Instant> = std::sync::LazyLock::new(Instant::now);
    if let Some(Ok(mut f)) = FILE.as_ref().map(Mutex::lock) {
        use std::io::Write;
        let ms: Vec<String> = parts.iter().map(|p| format!("{:.1}", p.as_secs_f32() * 1000.0)).collect();
        let laps: Vec<String> = LAPS.with_borrow_mut(|l| std::mem::take(&mut l.1)).into_iter().filter(|l| l.0 != "").map(|l| format!("{}={}", l.0, l.1)).collect();
        let _ = writeln!(f, "{} {what} dt {:.1} {} {}", FROM.elapsed().as_millis(), dt * 1000.0, ms.join(" "), laps.join(" "));
    }
}

fn put_away() {
    each(|w| w.left());
}

/// The Windows key: the launcher of the screen the pointer is on, or of the main one.
fn home(switcher: HWND) {
    panel(switcher, true, |s| {
        let open = s.opened() == Some(Open::Launcher);
        s.toggle((!open).then_some(Open::Launcher));
    });
}

/// Windows' own Start came up: over a program that runs as administrator the keys are not told to
/// this one, so Windows took the key for its own. The launcher comes in its place.
fn instead_of_start(switcher: HWND) {
    // Start does not go by itself when another window opens: it is told to, while it still has the keys.
    crate::keys::escape();
    // It may come to the front twice for one press of the key.
    if held() {
        return;
    }
    // The program it stood over is in front again for a moment as it goes.
    HELD.set(Some(Instant::now() + Duration::from_millis(900)));
    // The key again puts it away.
    home(switcher);
    take_keys();
}

thread_local! {
    /// Until then the launcher stays, whatever comes to the front: see [`instead_of_start`].
    static HELD: std::cell::Cell<Option<Instant>> = const { std::cell::Cell::new(None) };
}

fn held() -> bool {
    HELD.get().is_some_and(|until| Instant::now() < until)
}

/// The dock whose launcher is open comes to the front.
fn take_keys() {
    let mut open = None;
    each(|w| {
        if w.dock_only && w.scene.opened() == Some(Open::Launcher) {
            open = Some(w.hwnd);
        }
    });
    if let Some(h) = open {
        front_us(h);
    }
}

/// The screen whose dock answers to a key: the one in use, but the main one where only that has a dock, or where the
/// launcher is to stand on that one only.
fn answers(launcher: bool) -> RECT {
    let main = with(HWND(PRIMARY.load(Ordering::Relaxed) as _), |w| !w.scene.config.everywhere || launcher && w.scene.config.launcher_main);
    if main == Some(true) { float::main_monitor().0 } else { float::monitor().0 }
}

/// Does something with the dock that answers; panels of the others close.
fn panel(switcher: HWND, launcher: bool, what: impl Fn(&mut Scene)) {
    switcher::cancel(switcher);
    let at = answers(launcher);
    each(|w| {
        if w.desktop_only || w.dock_only && w.monitor != at {
            w.left();
        } else {
            w.cover(false);
            what(&mut w.scene);
            w.again();
        }
    });
}

/// A key of the volume went down: the dock of the screen in use shows how loud it is.
fn loud(hwnd: HWND, key: Volume) {
    with(hwnd, |w| {
        if let Some(a) = &w.watch.audio {
            a.key(key);
        }
    });
    let at = answers(false);
    each(|w| {
        if w.dock_only && !w.covered && w.monitor == at {
            if !w.scene.loud {
                w.look_behind(false);
            }
            w.scene.loud = true;
            w.status();
            // SAFETY: a timer of our own window.
            unsafe { SetTimer(Some(w.hwnd), LOUD, 1400, None) };
        }
    });
}

/// Win+D: every window down, or those back that went down with it.
fn bare() {
    static DOWN: Mutex<Vec<isize>> = Mutex::new(Vec::new());
    put_away();
    std::thread::spawn(|| {
        let up: Vec<HWND> = switcher_list().into_iter().filter(|h| !unsafe { IsIconic(*h) }.as_bool()).collect();
        let Ok(mut down) = DOWN.lock() else { return };
        // SAFETY: requests that wait for no other program.
        unsafe {
            if up.is_empty() {
                for h in down.drain(..).rev() {
                    let _ = ShowWindowAsync(HWND(h as _), SW_RESTORE);
                }
            } else {
                *down = up.iter().map(|h| h.0 as isize).collect();
                for h in up {
                    let _ = ShowWindowAsync(h, SW_SHOWMINNOACTIVE);
                }
            }
        }
    });
}

fn switcher_list() -> Vec<HWND> {
    ::switcher::windows_list::snapshot(HWND::default()).into_iter().map(|e| e.hwnd).collect()
}

/// Tells of every change in the desktop's folders, from a thread that sleeps until there is one.
/// Always posts to the current `DESK` handle so monitor swaps never leave it posting to a dead HWND.
fn watch_files(_to: HWND) {
    use windows::Win32::Storage::FileSystem::*;
    use windows::Win32::System::Threading::{INFINITE, WaitForMultipleObjects};
    static STARTED: std::sync::Once = std::sync::Once::new();
    STARTED.call_once(|| {
        let _ = std::thread::Builder::new().name("desktop folder".into()).spawn(move || {
            let folders = [std::env::var("PUBLIC").ok().map(|p| p + r"\Desktop"), desktop::folder()];
            let what = FILE_NOTIFY_CHANGE_FILE_NAME | FILE_NOTIFY_CHANGE_DIR_NAME;
            // SAFETY: handles of this thread, held until the program ends.
            unsafe {
                let all: Vec<_> = folders.into_iter().flatten().filter_map(|f| FindFirstChangeNotificationW(&windows_core::HSTRING::from(f), false, what).ok()).collect();
                while !all.is_empty() {
                    let i = WaitForMultipleObjects(&all, false, INFINITE).0 as usize;
                    let Some(h) = all.get(i) else { return };
                    // Copying many files is one change.
                    std::thread::sleep(std::time::Duration::from_millis(40));
                    let to = DESK.load(Ordering::Relaxed);
                    if to != 0 {
                        let _ = PostMessageW(Some(HWND(to as _)), WM_FILES, WPARAM(0), LPARAM(0));
                    }
                    if FindNextChangeNotification(*h).is_err() {
                        return;
                    }
                }
            }
        });
    });
}

/// Tells when apps come or go: their shortcuts do, in the two folders of the start menu. Sleeps until then.
fn watch_apps() {
    use windows::Win32::Storage::FileSystem::*;
    use windows::Win32::System::Threading::{INFINITE, WaitForMultipleObjects};
    static STARTED: std::sync::Once = std::sync::Once::new();
    STARTED.call_once(|| {
        let _ = std::thread::Builder::new().name("start menu folders".into()).spawn(|| {
            let folders = ["APPDATA", "ProgramData"].into_iter().filter_map(|v| std::env::var(v).ok()).map(|p| p + r"\Microsoft\Windows\Start Menu\Programs");
            // SAFETY: handles of this thread, held until the program ends.
            unsafe {
                let all: Vec<_> = folders.filter_map(|f| FindFirstChangeNotificationW(&windows_core::HSTRING::from(f), true, FILE_NOTIFY_CHANGE_FILE_NAME).ok()).collect();
                while !all.is_empty() {
                    // An installer writes several; and Windows takes a moment to list them.
                    let i = WaitForMultipleObjects(&all, false, INFINITE).0 as usize;
                    let Some(h) = all.get(i) else { return };
                    std::thread::sleep(std::time::Duration::from_secs(3));
                    if FindNextChangeNotification(*h).is_err() {
                        return;
                    }
                    let _ = PostMessageW(Some(HWND(PRIMARY.load(Ordering::Relaxed) as _)), WM_GONE, WPARAM(0), LPARAM(0));
                }
            }
        });
    });
}

/// Boxes in DIPs as whole pixels of a window `size` large.
pub(crate) fn region(boxes: &[ui::Rect], s: f32, (max_w, max_h): (i32, i32)) -> Vec<(i32, i32, i32, i32)> {
    boxes
        .iter()
        .filter_map(|r| {
            let l = (r.x * s).floor() as i32;
            let t = (r.y * s).floor() as i32;
            let ri = (r.right() * s).ceil() as i32;
            let b = (r.bottom() * s).ceil() as i32;
            let (l, t) = (l.clamp(0, max_w), t.clamp(0, max_h));
            let (ri, b) = (ri.clamp(0, max_w), b.clamp(0, max_h));
            (ri > l && b > t).then_some((l, t, ri, b))
        })
        .collect()
}

/// Lets the window take the pointer in these boxes alone. False when Windows would not.
pub(crate) fn set_region(hwnd: HWND, rects: &[(i32, i32, i32, i32)]) -> bool {
    // SAFETY: creates a union HRGN and hands ownership to SetWindowRgn on success.
    unsafe {
        let region = CreateRectRgn(0, 0, 0, 0);
        if region.is_invalid() {
            return false;
        }
        for &(l, t, ri, b) in rects {
            let part = CreateRectRgn(l, t, ri, b);
            if !part.is_invalid() {
                CombineRgn(Some(region), Some(region), Some(part), RGN_OR);
                let _ = DeleteObject(part.into());
            }
        }
        if SetWindowRgn(hwnd, Some(region), false) == 0 {
            let _ = DeleteObject(region.into());
            return false;
        }
    }
    true
}

impl Window {
    fn again(&self) {
        self.changed.set(true);
        self.paint();
    }

    /// The same where only what is behind its glass changed.
    fn paint(&self) {
        // SAFETY: our own window.
        let _ = unsafe { InvalidateRect(Some(self.hwnd), None, false) };
    }

    /// Moves and resizes this window to match a monitor rect and scale in place, redrawing at once.
    fn apply_screen(&mut self, r: RECT, scale: f32) {
        let (w, h) = ((r.right - r.left).max(1), (r.bottom - r.top).max(1));
        let size = (w as u32, h as u32);
        let moved = self.monitor != r;
        let scaled = (self.scale - scale).abs() >= 0.001;
        if !moved && !scaled {
            return;
        }
        self.monitor = r;
        self.eye = None;
        self.scale = scale;
        self.hz = hz(r);
        self.photographed.clear();
        self.rgn.clear();
        self.sight = 0;
        self.looked = None;
        self.last = None;
        // SAFETY: our own windows; reposition without activating or flashing.
        unsafe {
            if self.glass != self.hwnd {
                let _ = SetWindowPos(self.glass, Some(HWND_TOPMOST), r.left, r.top, w, h, SWP_NOACTIVATE);
            }
            let z = if self.desktop_only { Some(HWND_BOTTOM) } else { None };
            let flags = SWP_NOACTIVATE | if z.is_none() { SWP_NOZORDER } else { SET_WINDOW_POS_FLAGS(0) };
            let _ = SetWindowPos(self.hwnd, z, r.left, r.top, w, h, flags);
        }
        if self.surface.resize(size.0, size.1).and_then(|()| self.scene.resize(size, scale)).is_ok() {
            if self.scene.sharp().is_some() {
                self.draw();
            } else {
                self.again();
            }
            if self.dock_only && !self.covered {
                self.look_behind(true);
            }
        }
    }

    fn sync_region(&mut self) {
        if !self.dock_only {
            return;
        }
        let size = (self.monitor.right - self.monitor.left, self.monitor.bottom - self.monitor.top);
        let rects = region(&self.scene.hit_rects(), self.scale, size);
        if rects != self.rgn && set_region(self.hwnd, &rects) {
            self.rgn = rects;
        }
    }


    /// The boxes of the screen the glass stands on now.
    fn stood_on(&self) -> Vec<RECT> {
        let (m, s) = (self.monitor, self.scale);
        self.scene.stood_on().into_iter().map(|r| screen_area(m, r, s)).collect()
    }

    /// The box what is open stands on. The dock's own is left out: windows end above it, and what moves
    /// next to it is of no concern to a menu.
    fn over_dock(&self) -> Option<RECT> {
        self.scene.over_dock().map(|r| screen_area(self.monitor, r, self.scale))
    }

    /// Whether the last photo for what stands above the dock still holds all it stands on.
    fn holds(&self, boxes: &[RECT]) -> bool {
        boxes.iter().all(|b| self.photographed.iter().any(|p| p.left <= b.left && p.top <= b.top && p.right >= b.right && p.bottom >= b.bottom))
    }

    /// Whether what is known of the screen there is as fine as it is.
    fn fine(&self, b: RECT) -> bool {
        let m = self.monitor;
        self.scene.fine(((b.left - m.left).max(0) as u32, (b.top - m.top).max(0) as u32), ((b.right - b.left).max(0) as u32, (b.bottom - b.top).max(0) as u32))
    }

    /// What of the screen the dock at rest looks at.
    fn foot(&self) -> RECT {
        foot(self.monitor, (FOOT * self.scale) as i32, self.scene.config.edge)
    }

    fn at_foot(&self, r: RECT) -> bool {
        let f = self.foot();
        r.left < f.right && f.left < r.right && r.top < f.bottom && f.top < r.bottom
    }

    /// Has the screen behind the glass photographed on a thread of its own: what is stood on for a panel,
    /// the foot of the screen for the dock at rest. The glass itself is left out of the photo.
    fn look_behind(&mut self, whole: bool) {
        // The menu of an app of the tray lies over the glass: it would be seen in it.
        if !self.looks() || self.covered || self.theirs.is_some() || crate::snip::frozen() {
            return;
        }
        let whole = whole || !self.scene.has_behind();
        if self.busy() {
            self.due = Some(whole || self.due == Some(true));
            return;
        }
        let m = self.monitor;
        if !whole {
            return self.photograph(vec![self.foot()]);
        }
        // The first one is of all of the screen: later ones are written over it.
        let boxes = if self.scene.has_behind() { self.stood_on() } else { vec![m] };
        // Menus opened one after another share a photo, where it holds what they stand on.
        let left = self.looked.and_then(|t| Duration::from_millis(900).checked_sub(t.elapsed()));
        if let Some(left) = left.filter(|_| self.holds(&boxes) && boxes.iter().all(|b| self.fine(*b))) {
            // SAFETY: a timer of our own window: it is looked at again then.
            unsafe { SetTimer(Some(self.hwnd), BACKDROP, left.as_millis() as u32 + 20, None) };
            return;
        }
        self.looked = Some(Instant::now());
        // A little more than is stood on, so that what still grows does not ask again at once.
        let room = (SPARE * self.scale) as i32;
        self.photographed = boxes.iter().map(|b| RECT { left: (b.left - room).max(m.left), top: (b.top - room).max(m.top), right: (b.right + room).min(m.right), bottom: (b.bottom + room).min(m.bottom) }).collect();
        self.photograph(self.photographed.clone());
    }

    /// As long as the pointer is on the dock, its glass, the hint and the preview over it follow what
    /// moves behind them, as a page that is scrolled. So does what is open, wherever the pointer is. Only that piece of the screen is copied, and
    /// ever more seldom while it stays the same.
    fn follow(&mut self) {
        self.live = false;
        if !self.looks() {
            return;
        }
        let open = self.scene.opened().is_some();
        if open && self.dock_only && !self.covered {
            if self.gaze() {
                return;
            }
            if !self.busy() && self.theirs.is_none() && self.scene.has_behind() && !crate::snip::frozen() {
                // The glass steps out of pictures of the screen for a photo of what is behind it, those of a
                // recording too: while all is calm a look at what is around it comes first.
                let calm = self.wait >= CALM && self.around.1.is_some_and(|t| t.elapsed() < ANYWAY);
                if calm {
                    self.look_around();
                } else {
                    self.around.1 = Some(Instant::now());
                    self.photograph(self.over_dock().into_iter().collect());
                }
            }
            // A page that is scrolled is followed closely, and soon noticed.
            return self.look_in(if self.wait <= LIVELY { SCROLLED } else { self.wait.min(NOTICED) });
        }
        if !self.near || !self.dock_only || self.covered || open {
            return;
        }
        // Windows does not always tell that the pointer left: it is asked.
        let Some(at) = self.pointer_here() else { return self.unpointed() };
        let still = self.pointed.replace(at) == Some(at);
        if !keeps_looking(still, self.wait) {
            return;
        }
        if !self.busy() && self.scene.has_behind() && !crate::snip::frozen() {
            let (m, s) = (self.monitor, self.scale);
            let r = self.scene.standing();
            let px = |v: f32| (v * s) as i32;
            let area = RECT { left: (m.left + px(r.x)).max(m.left), top: (m.top + px(r.y)).max(m.top), right: (m.left + px(r.right())).min(m.right), bottom: m.bottom };
            self.photograph(vec![area]);
        }
        self.look_in(self.wait);
    }

    /// Has what is behind something open followed as it changes. False where that cannot be: then it is looked
    /// at again and again.
    fn gaze(&mut self) -> bool {
        let looks = self.looks() && self.scene.opened().is_some() && !self.covered && self.theirs.is_none() && self.scene.has_behind();
        let area = if looks { self.over_dock() } else { None };
        if area.is_some() {
            self.eye();
        }
        self.eye.as_ref().is_some_and(|eye| {
            eye.drew();
            eye.at(area)
        })
    }

    fn eye(&mut self) -> &crate::eye::Eye {
        self.eye.get_or_insert_with(|| crate::eye::Eye::open(self.scene.ui.board.device(), self.monitor, self.glass, self.hwnd, WM_BEHIND))
    }

    /// The pointer came near the dock, or left it: what looks behind a menu is ready before one is asked for.
    fn nears(&mut self, near: bool) {
        if near && !self.near {
            times("near", 0.0, &[]);
        }
        self.near = near;
        if near && self.looks() {
            self.eye().near(true);
        } else if let Some(eye) = &self.eye {
            eye.near(near);
        }
    }

    /// Something behind what is open changed: its glass shows it with the next frame.
    fn seen_change(&mut self) {
        let Some(piece) = self.eye.as_ref().and_then(|e| e.piece()) else { return };
        if self.scene.opened().is_some() && !crate::snip::frozen() {
            self.scene.lay(&piece);
            self.laid += 1;
            // SAFETY: a number on our own window, for dev/follow.ps1.
            let _ = unsafe { SetPropW(self.hwnd, w!("meniscus.laid"), Some(windows::Win32::Foundation::HANDLE(self.laid as _))) };
            self.sight = 0;
        }
        self.paint();
    }

    fn look_in(&mut self, wait: u32) {
        if !self.looks() {
            return;
        }
        self.live = true;
        // SAFETY: a timer of our own window.
        unsafe { SetTimer(Some(self.hwnd), LIVE, wait, None) };
    }

    /// Looks behind the dock soon and often again, while the pointer is on it.
    fn wake(&mut self) {
        if self.near && !self.live {
            self.wait = LIVELY;
            self.look_in(LIVELY);
        }
    }

    /// Where the pointer is, while it is on this window or held by it.
    fn pointer_here(&self) -> Option<(i32, i32)> {
        let mut p = POINT::default();
        // SAFETY: plain queries.
        unsafe {
            GetCursorPos(&mut p).ok()?;
            (measured() || GetCapture() == self.hwnd || WindowFromPoint(p) == self.hwnd).then_some((p.x, p.y))
        }
    }

    /// The pointer is elsewhere.
    fn unpointed(&mut self) {
        self.nears(false);
        self.pointed = None;
        self.unrest();
        self.scene.ui.pointer.at = None;
        self.idles();
        self.again();
    }

    /// The window lost the pointer while the button was down: no release will come.
    fn lost_capture(&mut self) {
        // SAFETY: a plain query.
        if self.scene.ui.pointer.down && unsafe { GetCapture() } != self.hwnd {
            self.scene.let_go();
            self.again();
        }
    }

    /// Whether the glass looks at the screen behind it at all. It has to step out of all pictures of the screen
    /// for that, and is missing in a screen that is shared: who does not want that has glass before the wallpaper.
    fn looks(&self) -> bool {
        self.dock_only && !self.scene.config.shared
    }

    /// Whether a photo is on its way. One that never came is not waited for.
    fn busy(&self) -> bool {
        self.taking.is_some_and(|t| t.elapsed() < LOST)
    }

    /// The glass begins to look behind itself, or lets it be.
    fn look_or_not(&mut self) {
        if self.looks() {
            return self.look_behind(true);
        }
        self.eye = None;
        (self.due, self.live, self.looked, self.sight, self.around) = (None, false, None, 0, (0, None));
        self.photographed.clear();
        self.scene.no_behind();
        // SAFETY: timers of our own window.
        unsafe {
            let _ = KillTimer(Some(self.hwnd), BACKDROP);
            let _ = KillTimer(Some(self.hwnd), LIVE);
        }
        self.again();
    }

    fn photograph(&mut self, areas: Vec<RECT>) {
        self.taking = Some(Instant::now());
        let m = self.monitor;
        let (to, glass) = (self.hwnd.0 as isize, self.glass.0 as isize);
        let asked = crate::helper::soon(move || {
            // Only now, and no longer than it takes: others who film the screen miss the glass meanwhile.
            let out = crate::eye::Out::new(glass);
            // SAFETY: waits for the compositor.
            let _ = unsafe { DwmFlush() };
            // SAFETY: a post without pointers.
            unsafe {
                // Frozen meanwhile, it is a picture of a picture.
                for area in areas.into_iter().filter(|_| out.is_some()) {
                    if let (Some(px), Ok(mut all)) = (render::glass::shoot(area).filter(|_| !crate::snip::frozen()), BEHIND.lock()) {
                        all.push((to, ((area.left - m.left) as u32, (area.top - m.top) as u32), ((area.right - area.left) as u32, (area.bottom - area.top) as u32), px));
                    }
                }
                drop(out);
                let _ = PostMessageW(Some(HWND(to as _)), WM_BEHIND, WPARAM(0), LPARAM(0));
            }
        });
        if !asked {
            self.taking = None;
        }
    }

    /// The strips of the screen beside what is open, as they are.
    fn look_around(&mut self) {
        let glass = self.scene.covers().map(|r| screen_area(self.monitor, r.grown(EDGE), self.scale));
        let Some(g) = glass else { return };
        let strips: Vec<RECT> = self.over_dock().iter().flat_map(|b| beside(*b, g)).collect();
        self.taking = Some(Instant::now());
        let to = self.hwnd.0 as isize;
        let asked = crate::helper::soon(move || {
            let seen = strips.into_iter().filter_map(render::glass::shoot).fold(0, |h: u64, px| h.rotate_left(7) ^ sum(&px));
            if let Ok(mut all) = AROUND.lock() {
                all.push((to, seen));
            }
            // SAFETY: a post without pointers.
            let _ = unsafe { PostMessageW(Some(HWND(to as _)), WM_BEHIND, WPARAM(1), LPARAM(0)) };
        });
        if !asked {
            self.taking = None;
        }
    }

    fn seen_around(&mut self) {
        self.taking = None;
        let me = self.hwnd.0 as isize;
        let seen = AROUND.lock().ok().and_then(|mut all| all.extract_if(.., |a| a.0 == me).last());
        if let Some(whole) = self.due.take() {
            return self.look_behind(whole);
        }
        let Some((_, seen)) = seen.filter(|_| self.looks()) else { return };
        if std::mem::replace(&mut self.around.0, seen) != seen && self.scene.opened().is_some() && self.theirs.is_none() && !crate::snip::frozen() {
            self.around.1 = Some(Instant::now());
            self.photograph(self.over_dock().into_iter().collect());
        }
    }

    fn seen_behind(&mut self) {
        self.taking = None;
        let me = self.hwnd.0 as isize;
        let taken: Vec<Behind> = BEHIND.lock().map(|mut all| all.extract_if(.., |b| b.0 == me).collect()).unwrap_or_default();
        if !self.looks() {
            return;
        }
        // The same as before costs no drawing. All pieces count as one: they can lie over one another.
        let sight = taken.iter().fold(0, |h: u64, (_, at, size, px)| h.rotate_left(7) ^ sum(px) ^ u64::from(at.0) << 40 ^ u64::from(at.1) << 20 ^ u64::from(size.0));
        let news = !taken.is_empty() && (std::mem::replace(&mut self.sight, sight) != sight || taken.iter().any(|t| !self.scene.fine(t.1, t.2)));
        if news {
            let landed = taken.iter().fold(true, |all, (_, at, size, px)| self.scene.behind(*at, *size, px) && all);
            if !landed {
                self.sight = 0;
                // A piece of what is not there: all of it is asked for, once.
                if !self.scene.has_behind() && taken.iter().any(|t| (t.2.0 as i32) < self.monitor.right - self.monitor.left || (t.2.1 as i32) < self.monitor.bottom - self.monitor.top) {
                    self.due = Some(true);
                }
            }
        }
        self.wait = if news { LIVELY } else { (self.wait * 2).min(CALM) };
        if news {
            self.again();
        }
        if let Some(whole) = self.due.take() {
            self.look_behind(whole);
        }
    }

    /// A panel takes the keys, so that a click anywhere else puts it away; they go back after it.
    fn keys(&mut self, was: Option<Open>) {
        let now = self.scene.opened();
        if !self.dock_only {
            if was != now {
                crate::keys::release();
            }
            return;
        }
        if now == Some(Open::Run) && was != Some(Open::Run) {
            self.scene.runbox.begin(self.hwnd.0 as isize, WM_RUNBOX);
        }
        if was.is_some() == now.is_some() {
            if was != now {
                // Switching straight from another panel to Run: give it the keys, then release any held ones.
                if now == Some(Open::Run) {
                    front_us(self.hwnd);
                }
                crate::keys::release();
            }
            return;
        }
        let mut back = false;
        // SAFETY: plain calls on our own window and the one that had the keys.
        unsafe {
            let front = GetForegroundWindow();
            if now.is_some() {
                // In the middle of a click no window is in front for a moment: then it is the last one known.
                let before = if front.is_invalid() || shelldata::apps::is_start(front) { HWND(FRONT.load(Ordering::Relaxed) as _) } else { front };
                // The dock of the main screen has them for a moment where our hook did not hear the key.
                if before != self.hwnd && before != primary() {
                    self.back = before;
                }
                front_us(self.hwnd);
            } else if front == self.hwnd && !std::mem::take(&mut self.scene.picked) && IsWindow(Some(self.back)).as_bool() {
                let _ = PostMessageW(Some(self.hwnd), WM_BACK, WPARAM(0), LPARAM(self.back.0 as isize));
                back = true;
            }
        }
        if !back && was != now {
            crate::keys::release();
        }
    }

    /// Reads the volume label of a newly connected drive (e.g. "Kingston").
fn volume_label(root: &str) -> String {
    let mut name = [0u16; 128];
    // SAFETY: reads into a sized local buffer.
    let ok = unsafe { windows::Win32::Storage::FileSystem::GetVolumeInformationW(&windows_core::HSTRING::from(root), Some(&mut name), None, None, None, None) }.is_ok();
    if !ok {
        return String::new();
    }
    let len = name.iter().position(|&c| c == 0).unwrap_or(name.len());
    String::from_utf16_lossy(&name[..len]).trim().to_string()
}

/// Laptop battery percentage and charging state; None on desktops without a battery.
fn battery() -> Option<(u8, bool)> {
    use windows::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
    let mut s = SYSTEM_POWER_STATUS::default();
    // SAFETY: plain query into a sized local.
    unsafe { GetSystemPowerStatus(&mut s).ok()? };
    if s.BatteryFlag & 128 != 0 || s.BatteryLifePercent == 255 {
        return None;
    }
    Some((s.BatteryLifePercent.min(100), s.ACLineStatus == 1))
}

/// Active keyboard layout's 2-letter code when more than one layout is installed.
fn input_lang() -> Option<[char; 2]> {
    use windows::Win32::Globalization::{GetLocaleInfoW, LOCALE_SISO639LANGNAME};
    // SAFETY: plain queries into sized locals.
    unsafe {
        if GetKeyboardLayoutList(None) <= 1 {
            return None;
        }
        let fg = GetForegroundWindow();
        let tid = if fg.is_invalid() { 0 } else { GetWindowThreadProcessId(fg, None) };
        let hkl = GetKeyboardLayout(tid);
        let lang_id = (hkl.0 as usize & 0xFFFF) as u32;
        let mut buf = [0u16; 16];
        let n = GetLocaleInfoW(lang_id, LOCALE_SISO639LANGNAME, Some(&mut buf));
        if n < 3 {
            return None;
        }
        let s = String::from_utf16_lossy(&buf[..2]).to_ascii_uppercase();
        let mut chars = s.chars();
        Some([chars.next()?, chars.next()?])
    }
}

/// Puts the menus away that belong to a window the user left.
    /// Whether glass stands above the dock.
    fn stands(&self) -> bool {
        self.scene.opened().is_some() || self.scene.peek.shown()
    }

    /// Another window came to the front. Where it can be that of an app of the tray, [`THEIRS`] says
    /// when the tray goes.
    fn passed(&mut self) {
        if self.theirs.is_none() {
            self.left();
        }
    }

    /// Looks whether the menu of an app of the tray is still up.
    fn theirs(&mut self) {
        let open = self.scene.opened() == Some(Open::Tray);
        let next = self.theirs.as_mut().filter(|_| open).map_or(Next::Free, |t| t.look(self.hwnd));
        if next == Next::Stay {
            return;
        }
        self.theirs = None;
        // SAFETY: timers of our own window. The glass has not looked behind itself since the click.
        unsafe {
            let _ = KillTimer(Some(self.hwnd), THEIRS);
            if self.looks() {
                SetTimer(Some(self.hwnd), BACKDROP, 120, None);
            }
        }
        if next == Next::Close {
            self.left();
        }
    }

    fn left(&mut self) {
        if self.scene.runbox.browsing {
            return;
        }
        if self.scene.dock_focus.take().is_some() {
            self.again();
        }
        if held() && self.scene.opened() == Some(Open::Launcher) {
            return;
        }
        if self.scene.icons.names() {
            self.scene.end_name(true);
            self.again();
        }
        if self.scene.opened().is_some() {
            self.scene.toggle(None);
            self.again();
        }
    }

    /// The dock is away while something fills this whole screen.
    /// Whether seconds are to be seen on it.
    fn counts(&self) -> bool {
        !self.covered && !self.desktop_only && self.scene.counts()
    }

    /// When the clock is next looked at: at the next minute, or second where those are shown.
    fn next(&self) -> u32 {
        if self.counts() { shelldata::clock::ms_to_next_second() as u32 + 5 } else { shelldata::clock::ms_to_next_minute() as u32 + 50 }
    }

    fn cover(&mut self, covered: bool) {
        // A panel that was just asked for is about to take the keys from what fills the screen.
        if covered && self.had.is_none() && self.scene.opened().is_some() {
            return;
        }
        let covered = covered || !self.scene.config.everywhere && self.hwnd.0 as isize != PRIMARY.load(Ordering::Relaxed);
        if !self.dock_only || self.covered == covered {
            return;
        }
        self.covered = covered;
        if covered {
            self.forget();
        }
        // SAFETY: our own windows.
        unsafe {
            for h in [self.glass, self.hwnd] {
                let _ = ShowWindow(h, if covered { SW_HIDE } else { SW_SHOWNOACTIVATE });
            }
        }
        if !covered {
            self.rgn.clear();
            self.sets_clock();
            self.again();
        }
    }

    /// The seconds begin to be shown, or no longer are.
    fn sets_clock(&mut self) {
        if self.scene.config.seconds {
            self.scene.second();
            self.scene.tick();
        }
        // SAFETY: a timer of our own window.
        unsafe { SetTimer(Some(self.hwnd), CLOCK, self.next(), None) };
    }

    /// Off the screen, no release or leave of the pointer comes, and no frame: all that waits for
    /// one is put back to rest now.
    fn forget(&mut self) {
        // SAFETY: the capture and the timer of our own window.
        unsafe {
            if GetCapture() == self.hwnd {
                let _ = ReleaseCapture();
            }
            let _ = KillTimer(Some(self.hwnd), LIVE);
        }
        self.unrest();
        self.nears(false);
        (self.live, self.pointed, self.had, self.last) = (false, None, None, None);
        self.scene.forget();
        self.gaze();
    }

    fn draw(&mut self) {
        let was_open = self.had;
        let stood = self.stands();
        let was_typing = matches!(was_open, Some(Open::Launcher | Open::Run));
        let now = Instant::now();
        let dt = self.last.map_or(1.0 / 120.0, |t| (now - t).as_secs_f32());
        // The compositor ticks with the fastest screen: a slower one gets no more than it can show.
        if self.last.is_some() && dt < 0.85 / self.hz {
            // SAFETY: waits for the next tick.
            let _ = unsafe { DwmFlush() };
            return self.again();
        }
        self.scene.only_behind = !self.changed.replace(false) && self.last.is_none();
        let moving = match self.scene.frame(dt) {
            Ok(moving) => {
                self.failed = 0;
                moving
            }
            Err(_) => {
                self.failed += 1;
                if self.failed == 3 {
                    anew();
                }
                self.failed < 3
            }
        };
        let t1 = now.elapsed();
        self.sync_region();
        let t2 = now.elapsed();
        lap("region");
        if self.failed == 0 {
            let board = &self.scene.ui.board;
            // Something stands up from a dock that shows its strip only: as much of the window as that needs. If it
            // needs more later on, all of it, or it would be made anew again and again.
            let top = self.scene.high();
            let _ = match self.surface.from() {
                from if top >= from => board.show(&self.surface),
                _ if self.surface.narrowed().is_some() => board.widen(&self.surface, top),
                _ => board.widen(&self.surface, 0),
            };
        }
        lap("shown");
        times(if self.desktop_only { "desk" } else { "dock" }, dt, &[t1, t2, now.elapsed()]);
        // The first picture of a panel takes longer than the others: it sets off from when that is there.
        let opens = self.scene.opened().is_some() && self.scene.opened() != was_open;
        self.last = moving.then(|| if opens { Instant::now() } else { now });
        crate::lean::drew(moving);
        if moving && self.dock_only {
            crate::lean::cut();
        }
        crate::blink::next(self.hwnd, CARET);
        if !moving {
            // SAFETY: a timer of our own window; each frame puts it off.
            unsafe { SetTimer(Some(self.hwnd), QUIET, 1500, None) };
        }
        if moving {
            self.again();
        }
        self.idles();
        // Once it stands: opening it has a photo of its own.
        if self.dock_only && was_open.is_none() && let Some(eye) = &self.eye {
            eye.again();
        }
        if let Some(eye) = self.eye.as_ref().filter(|_| !self.scene.only_behind) {
            eye.moves(self.scene.landing());
        }
        if self.looks() && !self.gaze() && !self.live && self.scene.opened().is_some() {
            self.wait = LIVELY;
            self.look_in(CALM);
        }
        if !stood && self.stands() || was_open.is_none() && self.scene.opened().is_some() || self.stands() && !self.holds(&self.stood_on()) {
            self.look_behind(true);
        }
        let lent = if self.dock_only { self.scene.borrowed() } else { None };
        if lent != std::mem::replace(&mut self.lent, lent) {
            let (i, much) = lent.map_or((0, 0.0), |l| (l.0 + 1, l.1));
            // SAFETY: a post without pointers.
            let _ = unsafe { PostMessageW(Some(self.desk), WM_LENT, WPARAM(i), LPARAM((much * 1000.0) as isize)) };
        }
        if self.desktop_only {
            if self.scene.opened().is_some() {
                self.menued = true;
            } else if !moving && std::mem::take(&mut self.menued) {
                // SAFETY: a post to our own window.
                let _ = unsafe { PostMessageW(Some(HWND(PRIMARY.load(Ordering::Relaxed) as _)), WM_PLACED, WPARAM(0), LPARAM(0)) };
            }
        }
        self.had = self.scene.opened();
        if was_open.is_some() && self.had != was_open {
            crate::lean::closes();
        }
        // Another of the same kind, as the menu of the next app, is a new one too.
        if self.scene.ui.menued.take() || self.had.is_some() && self.had != was_open {
            menus::tell(self.hwnd);
        }
        self.keys(was_open);
        self.listen();
        if was_open != Some(Open::Now) && self.scene.opened() == Some(Open::Now) {
            crate::bright::read(self.hwnd, WM_BRIGHT);
            self.scene.now.more.screens = crate::bright::screens();
            crate::media::look(self.hwnd);
            crate::notes::look(self.hwnd);
            crate::quiet::look(self.hwnd, WM_STATUS);
            // Known by the time a list opens.
            crate::told::now();
        } else if was_open == Some(Open::Now) && self.scene.opened() != was_open {
            crate::media::leave(self.hwnd);
        }
        if !was_typing && matches!(self.scene.opened(), Some(Open::Launcher | Open::Run)) {
            if self.scene.opened() == Some(Open::Launcher) {
                self.scene.find.begin(self.hwnd);
            }
        }
    }

    /// The speakers are read while the panel of now is open, and only then; what it asks of them and
    /// of the screens is done here.
    /// Draws again where that panel is open: nothing else shows what changed, and the dock stays at rest.
    fn again_in(&self, what: Open) {
        if self.scene.opened() == Some(what) {
            self.again();
        }
    }

    fn listen(&mut self) {
        let open = self.scene.opened() == Some(Open::Now);
        if !open || self.scene.state.sound.is_none() {
            self.sound = None;
        } else if self.sound.is_none() {
            self.sound = Some(crate::sound::Listener::open(self.hwnd, WM_SOUND));
        }
        self.scene.now.more.at = [self.monitor.left, self.monitor.top];
        for (at, v) in std::mem::take(&mut self.scene.now.more.light) {
            crate::bright::set(at, v);
        }
        let said = std::mem::take(&mut self.scene.now.more.said);
        if let Some(sound) = &self.sound {
            said.into_iter().for_each(|what| sound.act(what));
        }
        if !open || !self.scene.now.more.reads_nets(self.scene.config.nearby) {
            self.wifi = None;
        } else if self.wifi.is_none() {
            self.scene.now.more.nets = crate::wifi::Read { looking: true, ..Default::default() };
            self.wifi = Some(crate::wifi::Listener::open(self.hwnd, WM_WIFI));
        }
        // Until then the one in use can still be named: that takes no look around.
        let (more, state) = (&mut self.scene.now.more, &self.scene.state);
        if open && !self.scene.config.nearby && more.open == Some(crate::now::Which::Wifi) && more.used.is_none() && state.online && !state.wired {
            more.used = crate::told::now().map(|t| t.name).filter(|n| !n.is_empty());
            if more.used.is_some() {
                self.scene.now_fits();
                self.again();
            }
        }
        let join = std::mem::take(&mut self.scene.now.more.join);
        if let Some(wifi) = &self.wifi {
            join.into_iter().for_each(|what| wifi.act(what));
        }
        if !open || self.scene.now.more.open != Some(crate::now::Which::Bluetooth) {
            self.bt = None;
        } else if self.bt.is_none() {
            self.scene.now.more.bt = crate::bt::Read { looking: true, ..Default::default() };
            self.bt = Some(crate::bt::Listener::open(self.hwnd, WM_BT));
        }
        let link = std::mem::take(&mut self.scene.now.more.link);
        if let Some(bt) = &self.bt {
            link.into_iter().for_each(|what| bt.act(what));
        }
    }

    /// How the PC is now.
    fn status(&mut self) {
        quiet_ends();
        let (sound, wired, online) = if self.watch.live() {
            let s = self.watch.read();
            let (wired, online) = (matches!(s.net, Net::Wired | Net::Limited(true)), matches!(s.net, Net::Wired | Net::Wifi));
            crate::boot::keep_seen((online, wired, s.volume.is_none_or(|v| v.1 || v.0 < 0.005)));
            (s.volume, wired, online)
        } else {
            // Not asked yet: the corner shows what it showed last.
            let (online, wired, silent) = crate::boot::seen().unwrap_or((true, true, false));
            (Some((if silent { 0.0 } else { 0.5 }, silent)), wired, online)
        };
        self.scene.state = State {
            sound,
            radios: radios::now(),
            theme: Theme::ALL.iter().position(|t| *t == style::look().theme).unwrap_or(2),
            wired,
            online,
            dnd: crate::quiet::on(),
            battery: Self::battery(),
            lang: Self::input_lang(),
        };
        self.again();
    }

    /// The time until the dock goes runs from the moment nobody needs it any more, whatever moves on it meanwhile.
    fn idles(&mut self) {
        let idle = self.dock_only && self.scene.config.hides && !self.scene.away && self.scene.idle();
        let wait = idle.then(|| self.scene.config.hide_after_ms());
        if std::mem::replace(&mut self.unused, wait) == wait {
            return;
        }
        // SAFETY: a timer of our own window.
        unsafe {
            match wait {
                Some(ms) => _ = SetTimer(Some(self.hwnd), TUCK, ms, None),
                None => _ = KillTimer(Some(self.hwnd), TUCK),
            }
        }
    }

    /// The pointer left the edge before the dock was due.
    fn unrest(&mut self) {
        if std::mem::take(&mut self.resting) {
            // SAFETY: a timer of our own window.
            let _ = unsafe { KillTimer(Some(self.hwnd), REVEAL) };
        }
    }

    /// The settings changed, here or in the window of settings.
    fn settings(&mut self) {
        style::refresh();
        // The home's first apps are known here only, until something is kept.
        let pins = self.scene.config.pins.take();
        let shape = self.scene.config.shape;
        let looked = self.looks();
        self.scene.config = Config::load();
        self.sets_clock();
        self.scene.config.pins = self.scene.config.pins.take().or(pins);
        if self.looks() != looked {
            self.look_or_not();
        }
        crate::snip::settings(&self.scene.config);
        crate::toast::settings(&self.scene.config);
        if self.dock_only {
            crate::replay::settings(&self.scene.config);
            crate::boxes::settings(&self.scene.config);
            crate::update::settings(&self.scene.config);
        }
        self.scene.arrange();
        self.scene.set_dark(self.forced.unwrap_or_else(style::dark));
        self.scene.ui.still = !style::motion();
        if self.dock_only {
            let reserve = self.scene.reserve_dips();
            NATIVE_BARS.with(|slot| {
                if let Some(bars) = slot.borrow().as_ref() {
                    bars.apply_work_area(reserve);
                }
            });
        }
        self.status();
        // SAFETY: a plain query.
        let front = unsafe { GetForegroundWindow() };
        self.cover(filled_by(front) == Some(self.monitor));
        if self.hwnd.0 as isize == PRIMARY.load(Ordering::Relaxed) {
            if self.dock_only {
                watch_bin(self.hwnd, bin_shown(&self.scene.config));
            }
            self.read_again = self.reading.is_some();
            self.read_dock();
            if shape != self.scene.config.shape {
                read_all(self.hwnd);
            }
        }
    }

    fn restock(&mut self) {
        // An answer that never came: begin anew.
        if self.reading.is_some_and(|t| t.elapsed().as_secs() >= 10) {
            self.reading = None;
            self.scene.unknown();
        }
        if !self.desktop_only && (self.read_again || self.scene.stale()) {
            self.read_dock();
        }
    }

    fn read_dock(&mut self) {
        if self.reading.is_some() {
            return;
        }
        self.read_again = false;
        self.reading = Some(Instant::now());
        self.scene.reading();
        let target = self.hwnd.0 as isize;
        std::thread::spawn(move || {
            // SAFETY: COM for this thread only; then a post without pointers.
            unsafe {
                let com = CoInitializeEx(None, COINIT_APARTMENTTHREADED).is_ok();
                // Whatever happens, there is an answer.
                let docked = std::panic::catch_unwind(art::docked).unwrap_or_default();
                crate::boot::keep(&docked);
                if let Ok(mut slot) = DOCKED.lock()
                    && !docked.is_empty()
                {
                    *slot = Some(docked);
                }
                if com {
                    CoUninitialize();
                }
                let _ = PostMessageW(Some(HWND(target as _)), WM_DOCKED, WPARAM(0), LPARAM(0));
            }
        });
    }

    fn pointer(&mut self, lparam: LPARAM, down: Option<bool>) {
        let at = |v: isize| f32::from(v as i16) / self.scale;
        let to = Some(point(at(lparam.0), at(lparam.0 >> 16)));
        let felt = down.is_some()
            || self.scene.ui.pointer.menu
            || self.last.is_some()
            || (self.scene.feels(to) || self.scene.feels(self.scene.ui.pointer.at)) && self.scene.ui.stirs(to);
        // What is behind it may have changed since the last look, as a page that was scrolled: its
        // glass and the labels over it show it as it is now.
        if self.scene.away && self.scene.on_edge(to) {
            let rest = self.scene.config.reveal_ms();
            if rest == 0 {
                self.scene.away = false;
                self.again();
            } else if !std::mem::replace(&mut self.resting, true) {
                // SAFETY: a timer of our own window; moving along the edge does not put it off.
                unsafe { SetTimer(Some(self.hwnd), REVEAL, rest, None) };
            }
        } else {
            self.unrest();
        }
        let near = self.scene.near_dock(to);
        // Windows tells of moves that are none, as when a window changes under the pointer.
        let moved = to != self.scene.ui.pointer.at;
        if near && !self.near {
            self.look_behind(false);
        }
        self.nears(near);
        if moved && ((self.desktop_only && self.scene.on_file(to)) || (near && !self.desktop_only && self.scene.over_files_button(to))) {
            crate::files::standby::near();
        }
        if moved {
            self.wake();
        }
        let p = &mut self.scene.ui.pointer;
        p.at = to;
        if let Some(theirs) = self.theirs.as_mut().filter(|_| p.menu || down == Some(true)) {
            theirs.touch();
        }
        if let Some(down) = down {
            p.down = down;
            if down { p.pressed = true } else { p.released = true }
            // SAFETY: capture for our own window, so that a drag may leave its control.
            unsafe {
                if down {
                    SetCapture(self.hwnd);
                } else {
                    let _ = ReleaseCapture();
                }
            }
        }
        self.idles();
        if self.desktop_only && self.scene.icons.holding() {
            let mut p = POINT::default();
            // SAFETY: plain queries.
            let under = unsafe {
                let _ = GetCursorPos(&mut p);
                WindowFromPoint(p)
            };
            if under != self.hwnd {
                self.scene.carry_out();
            }
        }
        if felt {
            self.again();
        }
    }
}

/// All apps, anew.
fn read_all(hwnd: HWND) {
    let to = hwnd.0 as isize;
    std::thread::spawn(move || {
        // SAFETY: COM for this thread only; then a post without pointers.
        unsafe {
            let com = CoInitializeEx(None, COINIT_APARTMENTTHREADED).is_ok();
            let all = art::all();
            if let Ok(mut slot) = ALL.lock() {
                *slot = Some(all);
            }
            if com {
                CoUninitialize();
            }
            let _ = PostMessageW(Some(HWND(to as _)), WM_ALL, WPARAM(0), LPARAM(0));
        }
    });
}

/// Discard a slow, superseded read rather than undoing a newer sort.
fn files(hwnd: HWND) {
    let Some((sort, descending)) = with(hwnd, |w| (w.scene.config.sort, w.scene.config.descending)) else { return };
    let generation = FILE_READ.fetch_add(1, Ordering::Relaxed) + 1;
    let to = hwnd.0 as isize;
    std::thread::spawn(move || {
        // SAFETY: COM for this thread only; then a post without pointers.
        unsafe {
            let com = CoInitializeEx(None, COINIT_APARTMENTTHREADED).is_ok();
            let new = art::files(sort, descending);
            if let Ok(mut slot) = FILES.lock() && generation == FILE_READ.load(Ordering::Relaxed) {
                *slot = Some(new);
            }
            if com {
                CoUninitialize();
            }
            let _ = PostMessageW(Some(HWND(to as _)), WM_FILED, WPARAM(0), LPARAM(0));
        }
    });
}

/// A number that is another one as soon as a pixel is.
pub fn sum(px: &[u8]) -> u64 {
    let word = |c: &[u8]| c.try_into().map_or(0, u64::from_le_bytes);
    let step = |h: u64, c: &[u8]| (h ^ word(c)).wrapping_mul(0x9e37_79b9_7f4a_7c15).rotate_left(29);
    // Four at a time, none of which waits for another: a photo of the screen is millions of bytes.
    let (fours, rest) = px.as_chunks::<32>();
    let mut four = [0xcbf2_9ce4_8422_2325, 2, 3, 4];
    for c in fours {
        for (h, c) in four.iter_mut().zip(c.chunks_exact(8)) {
            *h = step(*h, c);
        }
    }
    let all = four.iter().fold(0, |h, one| step(h, &one.to_le_bytes()));
    rest.chunks_exact(8).fold(all, step)
}

/// How full the battery is and whether it charges, for the settings. None on a PC without one.
pub fn battery() -> Option<(u8, bool)> {
    Window::battery()
}

/// Has Windows say when the pointer is no longer over the window; at once if it is not now.
fn watch_leave(hwnd: HWND) {
    // SAFETY: plain queries and a local structure.
    unsafe {
        if measured() {
            let mut p = POINT::default();
            let _ = GetCursorPos(&mut p);
            if WindowFromPoint(p) != hwnd {
                return;
            }
        }
        // An earlier request may be lost, as when the window was hidden: it is made anew.
        let mut track = TRACKMOUSEEVENT { cbSize: size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_CANCEL | TME_LEAVE, hwndTrack: hwnd, dwHoverTime: 0 };
        let _ = TrackMouseEvent(&mut track);
        track.dwFlags = TME_LEAVE;
        let _ = TrackMouseEvent(&mut track);
    }
}

/// While frames are measured, moves are sent to the window and the real mouse is elsewhere.
fn measured() -> bool {
    static MEASURED: std::sync::LazyLock<bool> = std::sync::LazyLock::new(|| std::env::var_os("MENISCUS_TIMES").is_some());
    *MEASURED
}

/// Has Windows fill its menu of the desktop, ready for the next right click.
fn fill(hwnd: HWND) {
    let gn = FILL.fetch_add(1, Ordering::Relaxed) + 1;
    let h = hwnd.0 as isize;
    worker::send(Job::Fill { gn, reply: h, owner: h });
}

/// What the user asked for, outside of any drawing.
fn answer(hwnd: HWND) {
    let Some((asked, clips)) = with(hwnd, |w| (std::mem::take(&mut w.scene.asked), w.clips)) else { return };
    for ask in asked {
        match ask {
            Asked::Jump(path, start) => crate::jump::ask(&path, &start, crate::open::window(&path), hwnd),
            Asked::Actions(start, gn) => {
                let path = match start {
                    crate::open::Start::Path(path) => path,
                    crate::open::Start::Id(id) => format!(r"shell:AppsFolder\{id}"),
                };
                let gn = if gn == 0 {
                    let Some(next) = with(hwnd, |w| { let next = w.scene.expand(None); w.again(); next }) else { continue };
                    next
                } else { gn };
                worker::send(Job::Item { gn, path, reply: hwnd.0 as isize });
            }
            Asked::Sub(gn, menu, row, serial) => {
                worker::send(Job::Sub { gn, menu, index: row as u32, depth: serial + 2, row, reply: hwnd.0 as isize });
            }
            Asked::With(path) => {
                let gn = crate::opens::ask(&path, hwnd);
                with(hwnd, |w| {
                    w.scene.open_with(gn);
                    w.again();
                });
            }
            Asked::Command(gn, id) if crate::opens::run(gn, id) => {}
            Asked::Command(gn, id) => {
                let mut p = POINT::default();
                // SAFETY: local output point.
                let _ = unsafe { GetCursorPos(&mut p) };
                worker::send(Job::ItemCommand { gn, id, owner: hwnd.0 as isize, at: (p.x, p.y) });
            }
            Asked::Above(what, at) => above(hwnd, what, at),
            Asked::Carry(files) => {
                // SAFETY: the button goes on being held, now for Windows' own drag.
                let _ = unsafe { ReleaseCapture() };
                with(hwnd, |w| {
                    (w.scene.ui.pointer.down, w.scene.ui.pointer.released) = (false, true);
                    w.again();
                });
                crate::files::drag(hwnd, &files);
            }
            Asked::File(what, paths) => {
                if matches!(what, crate::fileops::File::Delete) {
                    each(|w| {
                        if w.desktop_only {
                            w.scene.leave(&paths);
                            w.again();
                        }
                    });
                }
                crate::fileops::run(what, paths);
                // What was called off, or could not be done, comes back.
                // SAFETY: a timer of our own window.
                unsafe { SetTimer(Some(DESK.load(Ordering::Relaxed)).map(|h| HWND(h as _)), REREAD, 2500, None) };
            }
            Asked::Rename(path) => {
                // On the icon itself, wherever the desktop shows it.
                let mut on = None;
                each(|w| {
                    if !w.dock_only && w.scene.desktop_icons && w.scene.name(&path) {
                        w.again();
                        on = Some(w.hwnd);
                    }
                });
                if let Some(h) = on {
                    front_us(h);
                }
            }
            Asked::Tray => match crate::tray::host::icons() {
                Some(icons) => drop(with(hwnd, |w| {
                    w.scene.tray_ready(Some(&icons));
                    crate::tray::sharp::work(hwnd.0 as isize, crate::tray::host::CHANGED);
                    w.again();
                })),
                None => crate::tray::preview::request(hwnd, None),
            },
            Asked::TrayClick(target, right) => {
                if right {
                    with(hwnd, |w| w.theirs = Theirs::begin(&target, w.theirs.take()));
                    // SAFETY: a timer of our own window, which ends with that menu.
                    unsafe { SetTimer(Some(hwnd), THEIRS, theirs::LOOK, None) };
                }
                target.activate(hwnd, right);
            }
            Asked::Clips => clips::toggle(clips),
            Asked::Keyboard => crate::keys::on_screen_keyboard(),
            Asked::Found(what) => crate::find::act(&what, hwnd),
            Asked::Tool(tool) => use_tool(hwnd, tool),
            Asked::Now(Ask::Settings) | Asked::Settings => config::open_settings(),
            Asked::RunLine(line, admin) => {
                // SAFETY: lets what is started come to the front while our window still has the keys.
                let _ = unsafe { AllowSetForegroundWindow(ASFW_ANY) };
                let to = hwnd.0 as isize;
                std::thread::spawn(move || {
                    let r = crate::runline::start(&line, admin);
                    crate::runbox::give(to, WM_RUNBOX, crate::runbox::Got::Started(line, r));
                });
            }
            Asked::Uninstall(what) => crate::uninstall::go(what, HWND(PRIMARY.load(Ordering::Relaxed) as _), WM_GONE),
            Asked::RunBrowse => {
                let to = hwnd.0 as isize;
                std::thread::spawn(move || {
                    let path = crate::runline::pick(HWND::default());
                    crate::runbox::give(to, WM_RUNBOX, crate::runbox::Got::Picked(path));
                });
            }
            Asked::Save => {
                with(hwnd, |w| w.scene.config.save());
                config::tell();
            }
            // A test run never ends the session.
            Asked::Power(p) if std::env::var_os("MENISCUS_TIMES").is_none() => start::power::run(p),
            Asked::Power(_) => {}
            Asked::Desk(Pick::Undo, _) => crate::fileops::run(crate::fileops::File::Undo, Vec::new()),
            Asked::Desk(pick @ (Pick::Icons | Pick::LockBin | Pick::Sort(_) | Pick::Size(_) | Pick::Arrange), _) => {
                with(hwnd, |w| {
                    let c = &mut w.scene.config;
                    match pick {
                        Pick::Icons => c.show_icons = !c.show_icons,
                        Pick::LockBin => c.lock_bin = !c.lock_bin,
                        Pick::Size(i) => c.icons = i,
                        Pick::Arrange => c.arrange = !c.arrange,
                        Pick::Sort(i) => {
                            c.descending = c.sort == i && !c.descending;
                            c.sort = i;
                            c.placed.retain(|p| p.app);
                        }
                        _ => unreachable!(),
                    }
                    let _ = c.save();
                    w.again();
                });
                if matches!(pick, Pick::Sort(_)) {
                    files(hwnd);
                }
                config::tell();
            }
            Asked::Desk(Pick::Do(what), _) => desktop::run(what, hwnd, WM_DESK),
            Asked::Desk(Pick::More, _) => {
                with(hwnd, |w| { w.scene.expand(Some(FILL.load(Ordering::Relaxed))); w.again(); });
            }
            Asked::Desk(Pick::Shell(id), _) if with(hwnd, |w| w.scene.pastes(id)) == Some(true) => {
                if let Some(desktop) = crate::files::known(&windows::Win32::UI::Shell::FOLDERID_Desktop) {
                    crate::fileops::run(crate::fileops::File::Paste(desktop), Vec::new());
                }
            }
            Asked::Desk(pick @ (Pick::Shell(_) | Pick::Text), at) => {
                if pick == Pick::Text || with(hwnd, |w| matches!(pick, Pick::Shell(id) if w.scene.desk.makes(id))) == Some(true) {
                    let here = with(hwnd, |w| w.monitor);
                    each(|w| {
                        if !w.dock_only && w.scene.desktop_icons {
                            w.scene.expect(Some(at).filter(|_| here == Some(w.monitor)));
                        }
                    });
                }
                let Pick::Shell(id) = pick else {
                    if let Some(desktop) = crate::files::known(&windows::Win32::UI::Shell::FOLDERID_Desktop) {
                        crate::fileops::run(crate::fileops::File::Text(desktop), Vec::new());
                    }
                    continue;
                };
                let scale = with(hwnd, |w| w.scale).unwrap_or(1.0);
                let mut p = POINT { x: (at.x * scale) as i32, y: (at.y * scale) as i32 };
                // SAFETY: our own window and a local.
                let _ = unsafe { ClientToScreen(hwnd, &mut p) };
                let (gn, owner, at) = (FILL.load(Ordering::Relaxed), hwnd.0 as isize, (p.x, p.y));
                worker::send(Job::Invoke { gn, id, owner, at, shift: false, ctrl: false });
                fill(hwnd);
            }
            Asked::Now(Ask::Radio(i, on)) => radios::turn(i, on, hwnd, WM_STATUS),
            Asked::Now(Ask::Theme(i)) => {
                let _ = Document::edit(|l| l.theme = Theme::ALL[i.min(2)]);
                config::tell();
            }
            Asked::Now(Ask::Level(v)) => {
                taskbar::audio::set_soon(v);
                with(hwnd, |w| {
                    w.scene.state.sound = w.scene.state.sound.map(|_| (v, false));
                    w.turned = Some((Instant::now(), v));
                });
            }
            Asked::Now(Ask::Media(what)) => crate::media::act(what),
            Asked::Now(Ask::Note(n)) => {
                let mut from = None;
                with(hwnd, |w| from = w.scene.opened_note(n));
                if let Some(from) = from {
                    crate::toast::click(n, from, None);
                }
            }
            Asked::Now(Ask::All(_)) => crate::notes::look(hwnd),
            Asked::Now(Ask::Drop(_) | Ask::DropStack(_)) => {
                let mut ids = Vec::new();
                with(hwnd, |w| ids = w.scene.dismissed());
                crate::notes::drop_these(ids, hwnd);
            }
            Asked::Now(Ask::Mute) => {
                with(hwnd, |w| {
                    if let Some(a) = &w.watch.audio {
                        a.key(Volume::Mute);
                    }
                    w.status();
                });
            }
            Asked::Now(Ask::Dnd(q)) => {
                crate::quiet::set(q);
                quiet_ends();
                each(|w| {
                    w.scene.state.dnd = crate::quiet::on();
                    w.again();
                });
            }
        }
    }
}

/// Do not disturb that ends by itself does so at its time: one timer, only while one runs.
fn quiet_ends() {
    // SAFETY: a timer of our own window.
    unsafe {
        match crate::quiet::left() {
            Some(0) => {
                let _ = KillTimer(Some(primary()), DND_END);
                crate::quiet::set(crate::now::Quiet::Off);
            }
            Some(s) => drop(SetTimer(Some(primary()), DND_END, (s * 1000) as u32, None)),
            None => drop(KillTimer(Some(primary()), DND_END)),
        }
    }
}

fn use_tool(hwnd: HWND, tool: crate::menu::Tool) {
    use crate::menu::Tool;
    use start::power::Power;
    let start = |what: &str| crate::find::act(&crate::find::Act::Run(what.into()), hwnd);
    match tool {
        Tool::Files => crate::files::open(&[]),
        Tool::Run => drop(with(hwnd, |w| {
            w.scene.run();
            w.again();
        })),
        Tool::Terminal => start("wt"),
        Tool::Tasks => crate::tasks::manager(),
        Tool::Pages => start("ms-settings:home"),
        Tool::Location => start("ms-settings:privacy-location"),
        Tool::Apps => start("ms-settings:appsfeatures"),
        Tool::Devices => start("devmgmt.msc"),
        Tool::Bare => bare(),
        Tool::Settings => config::open_settings(),
        Tool::Lock => start::power::run(Power::Lock),
        Tool::Sleep => start::power::run(Power::Sleep),
        Tool::Restart => start::power::run(Power::Restart),
        Tool::Off => start::power::run(Power::Shutdown),
    }
}

/// Shows a menu of the desktop `desk` in the dock's layer of the same screen, above all windows.
fn above(desk: HWND, what: Open, at: ui::Point) {
    let Some((monitor, lent)) = with(desk, |w| (w.monitor, w.scene.lend())) else { return };
    let mut rows = None;
    each(|w| {
        if w.hwnd.0 as isize == PRIMARY.load(Ordering::Relaxed) {
            rows = Some(w.scene.desk.entries());
        }
    });
    let mut lent = Some(lent);
    each(|w| {
        if w.dock_only
            && !w.covered
            && w.monitor == monitor
            && let Some(lent) = lent.take()
        {
            if let Some(rows) = &rows {
                w.scene.desk.like(rows);
            }
            w.desk = desk;
            w.scene.above(what, at, lent);
            w.again();
        }
    });
    if lent.is_some() {
        with(desk, |w| {
            w.scene.toggle(Some(what));
            w.again();
        });
    }
}

fn filled(hwnd: HWND, reply: Reply) {
    let now = FILL.load(Ordering::Relaxed);
    match reply {
        Reply::Filled { gn, entries, .. } if gn >= 1 << 63 => {
            with(hwnd, |w| {
                w.scene.actions(gn, entries);
                w.again();
            });
        }
        Reply::Filled { gn, entries, .. } if gn == now => {
            if let Some((row, e)) = entries.iter().enumerate().find(|(_, e)| e.kind == Kind::Submenu && e.verb.eq_ignore_ascii_case("new")) {
                worker::send(Job::Sub { gn, menu: e.submenu, index: row as u32, depth: 1, row, reply: hwnd.0 as isize });
            }
            with(hwnd, |w| w.scene.desk.filled(&w.scene.ui, Some(entries), None));
        }
        Reply::Sub { gn, depth, entries, .. } if depth >= 2 => {
            with(hwnd, |w| { w.scene.extra.sub(&w.scene.ui, gn, depth - 2, entries); w.again(); });
        }
        Reply::Sub { gn, entries, .. } if gn == now => drop(with(hwnd, |w| w.scene.desk.filled(&w.scene.ui, None, Some(entries)))),
        _ => {}
    }
}

extern "system" fn proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if msg == WM_GETOBJECT && let Some(result) = crate::files::accessibility::object(hwnd, wparam, lparam) { return result; }
    // Asked by a setup, which waits for the answer.
    if msg == crate::update::BUSY {
        return LRESULT(crate::update::busy().into());
    }
    if kept(hwnd, msg, wparam, lparam) {
        return LRESULT(0);
    }
    if msg == config::changed() && msg != 0 {
        if config::only_glass(wparam) {
            with(hwnd, |w| w.again());
        } else {
            with(hwnd, Window::settings);
        }
        return LRESULT(0);
    }
    if menus::dismiss(hwnd, msg, wparam, lparam) {
        with(hwnd, Window::left);
        return LRESULT(0);
    }
    if msg == bar_made() && msg != 0 {
        if hwnd.0 as isize == PRIMARY.load(Ordering::Relaxed) {
            NATIVE_BARS.with(|slot| slot.borrow_mut().as_mut().map(NativeBars::away));
        }
        return LRESULT(0);
    }
    if msg == shell_told() && msg != 0 {
        match wparam.0 as u32 {
            // A window came or went. Several at once are one change.
            HSHELL_WINDOWCREATED | HSHELL_WINDOWDESTROYED => {
                if wparam.0 as u32 == HSHELL_WINDOWCREATED {
                    crate::files::theirs::came(HWND(lparam.0 as _));
                }
                sink();
                // SAFETY: a timer of our own window.
                unsafe { SetTimer(Some(hwnd), STOCK, 70, None) };
            }
            // A window that opened behind and is clicked later comes to the front without the event
            // `fronted` waits for.
            HSHELL_WINDOWACTIVATED | HSHELL_RUDEAPPACTIVATED => {
                // SAFETY: a plain query.
                if FRONT.load(Ordering::Relaxed) != unsafe { GetForegroundWindow() }.0 as isize {
                    front_changed();
                }
            }
            FLASH => each(|w| {
                if !w.desktop_only && w.scene.call(lparam.0) {
                    w.again();
                }
            }),
            _ => {}
        }
        return LRESULT(0);
    }
    if msg == worker::reply_msg() && msg != 0 {
        // SAFETY: the message owns this box.
        filled(hwnd, *unsafe { Box::from_raw(lparam.0 as *mut Reply) });
        return LRESULT(0);
    }
    // SAFETY: the usual calls of a window procedure on its own window.
    unsafe {
        match msg {
            WM_WINDOWPOSCHANGING => {
                if with(hwnd, |w| w.desktop_only) == Some(true) {
                    let wp = &mut *(lparam.0 as *mut WINDOWPOS);
                    wp.hwndInsertAfter = above_windows(hwnd);
                    wp.flags &= !SWP_NOZORDER;
                    return LRESULT(0);
                }
                return DefWindowProcW(hwnd, msg, wparam, lparam);
            }
            WM_SPARE => {
                SetTimer(Some(hwnd), SPARE_TIMER, SPARE_AGAIN, None);
            }
            WM_TIMER if wparam.0 == SPARE_TIMER => {
                let _ = KillTimer(Some(hwnd), SPARE_TIMER);
                crate::files::standby::start();
                crate::update::tick();
                // What the first panel would wait for.
                with(hwnd, |w| {
                    if w.dock_only && !std::mem::replace(&mut w.readied, true) {
                        w.scene.find.prepare(hwnd);
                    }
                });
            }
            WM_ALL => {
                if let Some(all) = ALL.lock().ok().and_then(|mut a| a.take()) {
                    let all: Vec<_> = with(hwnd, |w| w.scene.entries(all)).unwrap_or_default();
                    let all = std::rc::Rc::new(all);
                    each(|w| {
                        w.scene.apps(all.clone());
                        w.again();
                    });
                }
            }
            WM_ART => {
                if let Some(art) = ART.lock().ok().and_then(|mut a| a.take()) {
                    let mut reserve = None;
                    let mut desk_hwnd = None;
                    let mut stocks: Vec<((u32, u32), Stock)> = Vec::new();
                    let mut art = Some(art);
                    let own = WALL.lock().unwrap_or_else(|e| e.into_inner()).take().unwrap_or_default();
                    let mut hung = Vec::new();
                    each(|w| {
                        let b = w.scene.ui.board.bounds();
                        let size = (b.w as u32, b.h as u32);
                        if let Some((_, s)) = stocks.iter().find(|s| s.0 == size) {
                            w.scene.furnish(s.clone());
                        } else if let Some(s) = art.take_if(|_| true).and_then(|a| w.scene.stock(a).ok()) {
                            stocks.push((size, s.clone()));
                            w.scene.furnish(s);
                        } else if let Some((_, s)) = stocks.first() {
                            // Another size: the same picture, stretched to it.
                            let s = s.clone();
                            w.scene.furnish(s);
                        }
                        hang_own(w, &own.others, &mut hung);
                        if w.desktop_only {
                            w.draw();
                            let _ = SetWindowPos(w.hwnd, Some(HWND_BOTTOM), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW);
                            if desk_hwnd.is_none() || w.scene.desktop_icons {
                                desk_hwnd = Some(w.hwnd);
                            }
                            return;
                        }
                        if w.dock_only {
                            if reserve.is_none() {
                                reserve = Some(w.scene.reserve_dips());
                            }
                            w.look_behind(true);
                            // Ready before the panel is opened for the first time.
                            crate::notes::look(w.hwnd);
                        }
                        w.draw();
                        if w.glass != w.hwnd {
                            let _ = ShowWindow(w.glass, SW_SHOWNOACTIVATE);
                        }
                        let _ = ShowWindow(w.hwnd, if w.dock_only { SW_SHOWNOACTIVATE } else { SW_SHOWNORMAL });
                        w.cover(false);
                        if !w.dock_only {
                            let _ = SetForegroundWindow(w.hwnd);
                        }
                        SetTimer(Some(w.hwnd), CLOCK, w.next(), None);
                    });
                    if let Some(reserve) = reserve {
                        NATIVE_BARS.with(|slot| {
                            if let Some(bars) = slot.borrow().as_ref() {
                                bars.apply_work_area(reserve);
                            }
                        });
                    }
                    crate::boot::mark("frame");
                    told_when(false);
                    // After the first frame: opening these waits for services of Windows that are only just starting.
                    wake(hwnd);
                    if with(hwnd, |w| w.dock_only) == Some(true) {
                        watch_bin(hwnd, bin_shown(&Config::load()));
                    }
                    if let Some(dh) = desk_hwnd {
                        watch_files(dh);
                        watch_apps();
                        files(dh);
                    }
                }
            }
            WM_MOUSEACTIVATE => {
                // Over the menu of an app of the tray it takes the front back, which ends that menu.
                if with(hwnd, |w| w.dock_only && w.theirs.is_none() && !matches!(w.scene.opened(), Some(Open::Launcher | Open::Run))) == Some(true) {
                    return LRESULT(MA_NOACTIVATE as isize);
                }
                return DefWindowProcW(hwnd, msg, wparam, lparam);
            }
            WM_ACTIVATE if wparam.0 & 0xffff == WA_INACTIVE as usize => {
                // It can come in the middle of a frame: then it is looked at after it.
                if with(hwnd, |w| if w.dock_only || w.desktop_only { w.passed() }).is_none() {
                    let _ = PostMessageW(Some(hwnd), WM_FRONT, WPARAM(0), LPARAM(0));
                }
            }
            WM_BACK => {
                let _ = SetForegroundWindow(HWND(lparam.0 as _));
                crate::keys::release();
            }
            WM_BEHIND if wparam.0 == crate::eye::NEW => drop(with(hwnd, Window::seen_change)),
            WM_BEHIND if wparam.0 == crate::eye::DRAW => drop(with(hwnd, |w| w.paint())),
            WM_BEHIND if wparam.0 == crate::eye::REST => drop(with(hwnd, |w| {
                w.scene.laid();
                w.again();
            })),
            WM_BEHIND if wparam.0 == 1 => drop(with(hwnd, Window::seen_around)),
            WM_BEHIND => drop(with(hwnd, Window::seen_behind)),
            WM_PLACED => {
                // At once: a screen that was just filled is not stood on for another moment. What
                // else the move changed is looked at once it is over.
                let front = GetForegroundWindow();
                if !front.is_invalid() {
                    shelter(front);
                }
                placed(hwnd);
            }
            WM_TIMER if wparam.0 == REFITTED => {
                match REFITS.fetch_add(1, Ordering::Relaxed) {
                    n @ 0..3 => drop(SetTimer(Some(hwnd), REFITTED, [140, 300, 600][n as usize], None)),
                    _ => drop(KillTimer(Some(hwnd), REFITTED)),
                }
                each(|w| {
                    let whole = w.stands();
                    w.look_behind(whole);
                });
            }
            WM_TIMER if wparam.0 == PLACE => look_at_placed(hwnd),
            WM_PAINT => {
                let mut ps = PAINTSTRUCT::default();
                BeginPaint(hwnd, &mut ps);
                let _ = EndPaint(hwnd, &ps);
                with(hwnd, Window::draw);
                answer(hwnd);
                float::in_turn(hwnd);
            }
            // While the volume is dragged, only what comes of it in the end is asked for.
            WM_STATUS => {
                let busy = with(hwnd, |w| w.turned.is_some_and(|t| t.0.elapsed().as_millis() < 250)).unwrap_or(false);
                if busy {
                    SetTimer(Some(hwnd), TURNED, 260, None);
                } else {
                    with(hwnd, Window::status);
                }
            }
            WM_TIMER if wparam.0 == TURNED => {
                let _ = KillTimer(Some(hwnd), TURNED);
                with(hwnd, Window::status);
            }
            WM_TIMER if wparam.0 == DND_END => {
                quiet_ends();
                each(|w| {
                    w.scene.state.dnd = crate::quiet::on();
                    w.again();
                });
            }
            WM_BRIGHT => {
                with(hwnd, |w| {
                    crate::bright::tidy();
                    w.scene.now.more.screens = crate::bright::screens();
                    w.again();
                });
            }
            WM_WIFI => {
                with(hwnd, |w| {
                    w.scene.heard_wifi();
                    w.again();
                });
            }
            WM_BT => {
                with(hwnd, |w| {
                    w.scene.heard_bt();
                    w.again();
                });
            }
            WM_SOUND => {
                with(hwnd, |w| {
                    w.scene.heard();
                    w.again();
                });
            }
            WM_OUTPUT => {
                with(hwnd, |w| {
                    if let Some(a) = &mut w.watch.audio {
                        a.rebind();
                    }
                    w.status();
                });
            }
            // An icon that changes many times a second is drawn again a few times.
            crate::tray::host::CHANGED => drop(SetTimer(Some(hwnd), TRAY, 150, None)),
            WM_TIMER if wparam.0 == TRAY => {
                let _ = KillTimer(Some(hwnd), TRAY);
                crate::tray::host::unwatched();
                each(|w| {
                    if w.scene.opened() == Some(crate::scene::Open::Tray)
                        && let Some(icons) = crate::tray::host::icons()
                    {
                        w.scene.tray_ready(Some(&icons));
                        crate::tray::sharp::work(hwnd.0 as isize, crate::tray::host::CHANGED);
                        w.again();
                    }
                });
            }
            WM_TIMER if wparam.0 == THEIRS => drop(with(hwnd, Window::theirs)),
            crate::tray::preview::READY => drop(with(hwnd, |w| {
                w.scene.tray_ready(None);
                w.again();
            })),
            WM_GONE => {
                read_all(hwnd);
                with(hwnd, Window::read_dock);
            }
            // Several changes at once are one.
            WM_BIN => drop(SetTimer(Some(hwnd), REBIN, 80, None)),
            WM_REBIN if wparam.0 == 1 => drop(with(hwnd, Window::read_dock)),
            WM_REBIN => rebin(hwnd, Config::load().dock_bin),
            WM_RUNBOX => {
                let all = crate::runbox::take();
                let mut refocus = false;
                with(hwnd, |w| {
                    for got in all {
                        refocus |= matches!(got, crate::runbox::Got::Picked(_));
                        w.scene.run_got(got);
                    }
                    refocus &= w.scene.opened() == Some(Open::Run);
                    w.again();
                });
                if refocus {
                    front_us(hwnd);
                }
            }
            WM_TIMER if wparam.0 == REBIN => {
                let _ = KillTimer(Some(hwnd), REBIN);
                rebin(hwnd, Config::load().dock_bin);
            }
            WM_FILES => files(hwnd),
            WM_TIMER if wparam.0 == REREAD => {
                let _ = KillTimer(Some(hwnd), REREAD);
                files(hwnd);
            }
            WM_FILED => {
                if let Some(files) = FILES.lock().ok().and_then(|mut f| f.take()) {
                    let files: Vec<_> = with(hwnd, |w| files.into_iter().filter_map(|a| w.scene.entry(a).ok()).collect()).unwrap_or_default();
                    each(|w| {
                        if !w.dock_only {
                            w.scene.file(files.clone());
                            w.again();
                        }
                    });
                }
            }
            WM_PEEK => {
                with(hwnd, |w| {
                    w.scene.peek.ready(&w.scene.ui);
                    SetTimer(Some(hwnd), PEEK, 900, None);
                    w.again();
                });
            }
            WM_DESK => {
                let state = desktop::now();
                each(|w| {
                    w.scene.desk.state = state;
                    if !w.dock_only {
                        w.again();
                    }
                });
                files(hwnd);
            }
            WM_LENT => {
                with(hwnd, |w| {
                    w.scene.lent = (wparam.0 > 0).then(|| (wparam.0 - 1, lparam.0 as f32 / 1000.0));
                    w.again();
                });
            }
            // Nothing ticks while no window is being looked at.
            WM_TIMER if wparam.0 == PEEK => {
                if with(hwnd, |w| w.scene.peek.again()) != Some(true) {
                    let _ = KillTimer(Some(hwnd), PEEK);
                }
            }
            WM_TIMER if wparam.0 == BACKDROP => {
                let _ = KillTimer(Some(hwnd), BACKDROP);
                with(hwnd, |w| {
                    let whole = w.stands();
                    w.look_behind(whole);
                });
            }
            WM_TIMER if wparam.0 == LIVE => {
                let _ = KillTimer(Some(hwnd), LIVE);
                with(hwnd, Window::follow);
            }
            WM_TIMER if wparam.0 == TUCK => {
                let _ = KillTimer(Some(hwnd), TUCK);
                with(hwnd, |w| {
                    w.unused = None;
                    if w.scene.config.hides && !w.scene.away && w.scene.idle() {
                        w.scene.away = true;
                        w.again();
                    }
                });
            }
            WM_TIMER if wparam.0 == REVEAL => {
                let _ = KillTimer(Some(hwnd), REVEAL);
                with(hwnd, |w| {
                    w.resting = false;
                    if w.scene.away && w.scene.on_edge(w.scene.ui.pointer.at) {
                        w.scene.away = false;
                        w.again();
                    }
                });
            }
            WM_TIMER if wparam.0 == QUIET => {
                let _ = KillTimer(Some(hwnd), QUIET);
                // The wallpaper each desktop stands on: one that others have too is shown out of one picture, and
                // one that needs no copy for it always.
                let mut walls = Vec::new();
                each(|w| walls.extend(w.scene.hung().filter(|_| w.desktop_only)));
                with(hwnd, |w| {
                    if w.last.is_none() {
                        // The dock alone: what it covers is all there is a picture of, or a strip of the screen
                        // while it is pointed at.
                        let still = w.scene.still().filter(|_| !w.surface.settled());
                        if let Some((top, boxes)) = still && w.scene.ui.board.settle(&w.surface, top, &boxes).is_ok_and(|did| did) {
                            SetTimer(Some(hwnd), SHED, 300, None);
                        } else if w.surface.narrowed().is_none() && let Some(top) = w.scene.low() && w.scene.ui.board.narrow(&w.surface, top).is_ok() {
                            SetTimer(Some(hwnd), SHED, 300, None);
                        }
                        if let Some((wall, boxes)) = w.scene.plain().filter(|p| p.0.0.to_show() || walls.iter().filter(|o| std::rc::Rc::ptr_eq(o, &p.0)).count() > 1) {
                            let _ = w.scene.ui.board.share(&w.surface, &wall.0, &boxes);
                        }
                        if w.desktop_only {
                            w.sheds = 4;
                            SetTimer(Some(hwnd), SHED, 300, None);
                        }
                        if crate::heaps::reports() {
                            crate::heaps::line(&format!("quiet: {} | still {} low {:?} {}", w.surface.holds(), w.scene.still().is_some(), w.scene.low(), w.scene.holds()));
                        }
                        w.scene.rest();
                        if crate::heaps::reports() {
                            crate::heaps::line(&format!("  rests: {}", w.scene.holds()));
                        }
                        // What is opened next has a photo of its own, however soon.
                        w.looked = None;
                    }
                });
            }
            WM_TIMER if wparam.0 == SHED => {
                let _ = KillTimer(Some(hwnd), SHED);
                with(hwnd, |w| {
                    w.surface.let_go();
                    if crate::heaps::reports() {
                        crate::heaps::line(&format!("  shed: {}", w.surface.holds()));
                    }
                    // What a desktop showed before comes back a step at a time.
                    w.sheds = w.sheds.saturating_sub(1);
                    if w.sheds > 0 && w.last.is_none() {
                        SetTimer(Some(hwnd), SHED, 400, None);
                    }
                    w.scene.ui.board.device().trim();
                });
            }
            WM_TIMER if wparam.0 == LOUD => {
                let _ = KillTimer(Some(hwnd), LOUD);
                with(hwnd, |w| {
                    w.scene.loud = false;
                    w.again();
                });
            }
            WM_TIMER if wparam.0 == DESK_LOOK => {
                let _ = KillTimer(Some(hwnd), DESK_LOOK);
                let custom = Config::load().desktop_names;
                let to = hwnd.0 as isize;
                std::thread::spawn(move || {
                    if let Some(name) = crate::desks::read_current_name(&custom)
                        && let Ok(mut slot) = DESK_NAME.lock()
                    {
                        *slot = Some(name);
                        // SAFETY: post without pointers to our own dock window.
                        let _ = PostMessageW(Some(HWND(to as _)), WM_DESK_NAME, WPARAM(0), LPARAM(0));
                    }
                });
            }
            WM_DESK_NAME => {
                if let Some(name) = DESK_NAME.lock().ok().and_then(|mut s| s.take()) {
                    let at = float::monitor().0;
                    each(|w| {
                        if w.dock_only && !w.covered && w.monitor == at {
                            if w.scene.desk_pill.is_none() {
                                w.look_behind(false);
                            }
                            w.scene.desk_pill = Some(name.clone());
                            w.again();
                            SetTimer(Some(w.hwnd), DESK_HUD, 1100, None);
                        }
                    });
                }
            }
            WM_TIMER if wparam.0 == DESK_HUD => {
                let _ = KillTimer(Some(hwnd), DESK_HUD);
                with(hwnd, |w| {
                    w.scene.desk_pill = None;
                    w.again();
                });
            }
            crate::media::WM_PLAYS => {
                with(hwnd, |w| {
                    w.scene.plays();
                    w.again_in(Open::Now);
                });
            }
            crate::notes::WM_NOTES => {
                with(hwnd, |w| {
                    w.scene.noted();
                    w.again_in(Open::Now);
                });
            }
            crate::jump::WM_JUMP => {
                with(hwnd, |w| {
                    w.scene.jumped();
                    w.again();
                });
            }
            crate::rates::WM_RATES => {
                with(hwnd, |w| {
                    w.scene.rates_came();
                    w.again();
                });
            }
            crate::find::WM_FOUND => {
                with(hwnd, |w| {
                    w.scene.found_files();
                    w.again();
                });
            }
            WM_TIMER if wparam.0 == CARET => {
                let _ = KillTimer(Some(hwnd), CARET);
                with(hwnd, |w| w.again());
            }
            WM_WAKE => {
                crate::person::look();
                each(|w| {
                    if !w.desktop_only {
                        w.watch = Watch::new(w.hwnd, WM_STATUS, WM_OUTPUT);
                        w.status();
                        radios::look(w.hwnd, WM_STATUS);
                    }
                });
            }
            WM_TIMER if wparam.0 == UNTIL_EXPLORER => {
                if explorer_there() || BEGAN.elapsed() > EARLY_FOR {
                    let _ = KillTimer(Some(hwnd), UNTIL_EXPLORER);
                    beside_explorer(hwnd);
                }
            }
            WM_DOCKED => {
                if let Some(docked) = DOCKED.lock().ok().and_then(|mut d| d.take()) {
                    let shared: Vec<_> = with(hwnd, |w| docked.into_iter().filter_map(|a| w.scene.entry(a).ok()).collect()).unwrap_or_default();
                    each(|w| {
                        w.reading = None;
                        w.scene.restock(shared.clone());
                        w.again();
                    });
                } else {
                    with(hwnd, |w| w.reading = None);
                }
                told_when(false);
                // What came while it was being read.
                with(hwnd, Window::restock);
            }
            WM_HOTKEY if wparam.0 & !1 == keys::WIN_KEY => {
                // When the launcher goes, that window has the keys again.
                if let Some(behind) = keys::unheard(hwnd) {
                    each(|w| w.back = behind);
                }
            }
            keys::WM_CATCH => keys::catches(wparam.0 as isize),
            keys::WM_KEYS => {
                if let Some((switcher, clips, emoji)) = with(hwnd, |w| (w.switcher, w.clips, w.emoji)) {
                    match wparam.0 {
                        keys::CLIPS => clips::toggle(clips),
                        keys::EMOJI => emoji::toggle(emoji),
                        keys::HOME => home(switcher),
                        keys::SEARCH => panel(switcher, true, |s| {
                            if s.opened() != Some(Open::Launcher) {
                                s.toggle(Some(Open::Launcher));
                            }
                        }),
                        keys::RUN => panel(switcher, true, Scene::run),
                        keys::NOW => panel(switcher, false, |s| s.toggle(Some(Open::Now))),
                        keys::TOOLS => panel(switcher, false, |s| s.toggle(Some(Open::Tools))),
                        keys::LOUDER => loud(hwnd, Volume::Up),
                        keys::QUIETER => loud(hwnd, Volume::Down),
                        keys::MUTE => loud(hwnd, Volume::Mute),
                        keys::REPLAY => crate::replay::save(),
                        keys::DESK_PREV | keys::DESK_NEXT => {
                            if crate::desks::supported() {
                                SetTimer(Some(hwnd), DESK_LOOK, 120, None);
                            }
                        }
                        keys::FILES => crate::files::open(&[]),
                        keys::SETTINGS => config::open_settings(),
                        keys::TASKS => crate::tasks::open(),
                        keys::DOCK_APPS => {
                            let at = float::monitor().0;
                            let mut target = None;
                            each(|w| {
                                if w.dock_only && w.monitor == at {
                                    w.cover(false);
                                    w.scene.focus_dock_apps();
                                    w.again();
                                    target = Some(w.hwnd);
                                }
                            });
                            if let Some(h) = target {
                                front_us(h);
                            }
                        }
                        keys::DOCK_CORNER => {
                            let at = float::monitor().0;
                            let mut target = None;
                            each(|w| {
                                if w.dock_only && w.monitor == at {
                                    w.cover(false);
                                    w.scene.focus_dock_corner();
                                    w.again();
                                    target = Some(w.hwnd);
                                }
                            });
                            if let Some(h) = target {
                                front_us(h);
                            }
                        }
                        keys::DESKTOP => bare(),
                        n @ keys::APP.. => {
                            let another = n > keys::ANOTHER;
                            let i = n - if another { keys::ANOTHER } else { keys::APP } - 1;
                            panel(switcher, false, |s| s.nth(i, another));
                        }
                        keys::ALL => {
                            put_away();
                            switcher::key(switcher, wparam.0);
                        }
                        _ => {
                            put_away();
                            switcher::key(switcher, wparam.0);
                        }
                    }
                }
            }
            WM_SETTINGCHANGE if wparam.0 == SPI_SETWORKAREA.0 as usize => drop(SetTimer(Some(hwnd), HOLD, 150, None)),
            WM_TIMER if wparam.0 == LOOKS => {
                let _ = KillTimer(Some(hwnd), LOOKS);
                let front = GetForegroundWindow();
                if ::switcher::windows_list::entry(front, hwnd).is_some() {
                    crate::photos::remember(front.0 as isize);
                }
            }
            WM_TIMER if wparam.0 == LATE => {
                let _ = KillTimer(Some(hwnd), LATE);
                for (to, msg, w, l) in WAITING.with(|w| std::mem::take(&mut *w.borrow_mut())) {
                    proc(to, msg, w, l);
                }
            }
            WM_TIMER if wparam.0 == STOCK => {
                let _ = KillTimer(Some(hwnd), STOCK);
                each(|w| {
                    if !w.desktop_only && w.scene.relight() {
                        w.again();
                    }
                });
                with(hwnd, Window::restock);
            }
            WM_TIMER if wparam.0 == HOLD => {
                let _ = KillTimer(Some(hwnd), HOLD);
                if hwnd.0 as isize == PRIMARY.load(Ordering::Relaxed) {
                    NATIVE_BARS.with(|slot| slot.borrow().as_ref().map(NativeBars::hold));
                }
            }
            WM_POWERBROADCAST | WM_INPUTLANGCHANGE => {
                each(|w| {
                    if !w.desktop_only {
                        w.scene.state.battery = Window::battery();
                        w.scene.state.lang = Window::input_lang();
                        w.again();
                    }
                });
            }
            WM_DEVICECHANGE if wparam.0 as u32 == 0x8000 && hwnd.0 as isize == PRIMARY.load(Ordering::Relaxed) && lparam.0 != 0 => {
                // SAFETY: DEV_BROADCAST_HDR followed by DEV_BROADCAST_VOLUME when dbch_devicetype == 2.
                let hdr = &*(lparam.0 as *const [u32; 3]);
                if hdr[1] == 2 && with(hwnd, |w| w.scene.config.usb_cards) == Some(true) {
                    let letters = crate::toast::drive_letters(*(lparam.0 as *const u32).add(3));
                    if !letters.is_empty() {
                        // Read labels off the window thread so a slow stick never stalls input.
                        std::thread::spawn(move || {
                            for letter in letters {
                                let root = format!("{letter}:\\");
                                let label = Window::volume_label(&root);
                                let title = if label.is_empty() { format!("Drive ({letter}:) is ready") } else { format!("{label} ({letter}:) is ready") };
                                crate::toast::usb_card(&title, "Removable drive connected", &root);
                            }
                        });
                    }
                }
            }
            WM_DISPLAYCHANGE => drop(SetTimer(Some(hwnd), SCREENS, 120, None)),
            WM_TIMER if wparam.0 == EARLY => {
                NATIVE_BARS.with(|slot| slot.borrow_mut().as_mut().map(NativeBars::away));
                if BEGAN.elapsed() > EARLY_FOR {
                    let _ = KillTimer(Some(hwnd), EARLY);
                    NATIVE_BARS.with(|slot| slot.borrow().as_ref().map(NativeBars::hold));
                    told_when(true);
                }
            }
            WM_TIMER if wparam.0 == SCREENS => {
                let _ = KillTimer(Some(hwnd), SCREENS);
                let now: Vec<_> = monitors().into_iter().map(|m| (m.0, m.2)).filter(|m| m.0.right > m.0.left && m.0.bottom > m.0.top).collect();
                let was = NATIVE_BARS.with(|slot| slot.borrow().as_ref().map(|b| b.monitors.iter().map(|m| (m.0, m.2)).collect::<Vec<_>>()));
                if !now.is_empty() && was.as_ref().is_some_and(|w| w != &now) {
                    reconcile_screens();
                } else if was.is_none() {
                    let r = monitors();
                    if let Some(&(mon, _, scale)) = r.first() {
                        with(hwnd, |w| w.apply_screen(mon, scale));
                    }
                }
            }
            WM_DPICHANGED => {
                let dpi = (wparam.0 & 0xffff) as u32;
                let scale = dpi.max(96) as f32 / 96.0;
                let suggested = *(lparam.0 as *const RECT);
                let mut is_dock = false;
                with(hwnd, |w| {
                    if w.dock_only || w.desktop_only {
                        is_dock = w.dock_only;
                        let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
                        let r = if GetMonitorInfoW(MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST), &mut info).as_bool() {
                            info.rcMonitor
                        } else {
                            w.monitor
                        };
                        w.apply_screen(r, scale);
                    } else {
                        w.apply_screen(suggested, scale);
                    }
                });
                if is_dock {
                    let reserve = with(hwnd, |w| w.scene.reserve_dips()).unwrap_or(0.0);
                    let now = monitors();
                    NATIVE_BARS.with(|slot| {
                        if let Some(bars) = slot.borrow_mut().as_mut() {
                            bars.sync_monitors(&now, reserve);
                        }
                    });
                }
            }
            WM_SETTINGCHANGE if wparam.0 != SPI_SETWORKAREA.0 as usize => {
                if hwnd.0 as isize == PRIMARY.load(Ordering::Relaxed) {
                    SetTimer(Some(hwnd), REHANG, 400, None);
                }
                with(hwnd, Window::settings);
            }
            // The colour behind the picture, or without one.
            WM_SYSCOLORCHANGE if hwnd.0 as isize == PRIMARY.load(Ordering::Relaxed) => drop(SetTimer(Some(hwnd), REHANG, 400, None)),
            WM_TIMER if wparam.0 == REHANG => {
                let _ = KillTimer(Some(hwnd), REHANG);
                let to = hwnd.0 as isize;
                std::thread::spawn(move || {
                    let com = CoInitializeEx(None, COINIT_APARTMENTTHREADED).is_ok();
                    let new = shelldata::wallpaper::mark();
                    let was = WALL_MARK.lock().unwrap_or_else(|e| e.into_inner()).replace(new.clone());
                    if was != Some(new) {
                        let walls = walls_now();
                        crate::ground::keep(walls.main.as_ref());
                        *WALL.lock().unwrap_or_else(|e| e.into_inner()) = Some(walls);
                        WALLS.fetch_add(1, Ordering::Relaxed);
                        let _ = PostMessageW(Some(HWND(to as _)), WM_WALL, WPARAM(0), LPARAM(0));
                    }
                    if com {
                        CoUninitialize();
                    }
                });
            }
            WM_WALL => {
                if let Some(all) = WALL.lock().unwrap_or_else(|e| e.into_inner()).take() {
                    let mut hung = Vec::new();
                    each(|w| {
                        if !hang_own(w, &all.others, &mut hung) {
                            hang_one(w, all.main.as_ref(), None, &mut hung);
                        }
                        w.again();
                    });
                    // The glass of the dock stands on what the desktops show by then.
                    REFITS.store(0, Ordering::Relaxed);
                    SetTimer(Some(hwnd), REFITTED, 60, None);
                }
            }
            WM_FRONT if shelldata::apps::is_start(GetForegroundWindow()) => {
                if hwnd.0 as isize == PRIMARY.load(Ordering::Relaxed)
                    && let Some(switcher) = with(hwnd, |w| w.switcher)
                {
                    instead_of_start(switcher);
                }
            }
            WM_FRONT => {
                let fg = GetForegroundWindow();
                let lang = Window::input_lang();
                each(|w| {
                    if !w.desktop_only && w.scene.state.lang != lang {
                        w.scene.state.lang = lang;
                        w.again();
                    }
                });
                if held() && hwnd.0 as isize == PRIMARY.load(Ordering::Relaxed) {
                    take_keys();
                }
                let (ours, is_dock_fg) = WINDOWS
                    .with(|all| {
                        all.try_borrow().ok().map(|list| {
                            let ours = list.iter().any(|w| w.hwnd == fg);
                            let dock = list.iter().any(|w| w.dock_only && w.hwnd == fg);
                            (ours, dock)
                        })
                    })
                    .unwrap_or((false, false));
                let is_primary = hwnd.0 as isize == PRIMARY.load(Ordering::Relaxed);
                if is_primary {
                    FRONT.store(fg.0 as isize, Ordering::Relaxed);
                    if !ours {
                        follow(fg);
                        // What was closed or put away fades for a while yet.
                        placed(hwnd);
                    }
                    // Once it has drawn itself, how it looks is kept for Alt+Tab.
                    SetTimer(Some(hwnd), LOOKS, 900, None);
                }
                with(hwnd, |w| w.cover(taken(fg, w.monitor)));
                with(hwnd, |w| {
                    if fg != w.hwnd {
                        w.passed();
                    }
                    if !w.desktop_only && !is_dock_fg && w.scene.relight() {
                        w.again();
                    }
                    if is_primary {
                        w.restock();
                    }
                });
                if is_primary
                    && let Some(switcher) = with(hwnd, |w| w.switcher)
                {
                    switcher::front(switcher, fg);
                }
            }
            WM_KEYDOWN
                if with(hwnd, |w| {
                    let took = w.scene.dock_focus_key(VIRTUAL_KEY(wparam.0 as u16));
                    if took {
                        w.again();
                    }
                    took
                }) == Some(true) => {}
            WM_KEYDOWN | WM_SYSKEYDOWN
                if (msg == WM_KEYDOWN || wparam.0 == VK_RETURN.0 as usize)
                    && with(hwnd, |w| {
                        let took = w.scene.desk_key(VIRTUAL_KEY(wparam.0 as u16));
                        if took {
                            w.again();
                        }
                        took
                    }) == Some(true) => {}
            WM_KEYDOWN if wparam.0 == VK_RETURN.0 as usize => {
                with(hwnd, |w| {
                    w.scene.enter();
                    w.again();
                });
            }
            WM_TIMER if wparam.0 == CLOCK => {
                let minute = with(hwnd, |w| {
                    let counts = w.counts();
                    let minute = !counts || w.scene.second();
                    if minute && w.scene.tick() || counts {
                        w.again();
                    }
                    if minute {
                        w.restock();
                    }
                    SetTimer(Some(hwnd), CLOCK, w.next(), None);
                    minute
                });
                if minute != Some(true) {
                    return LRESULT(0);
                }
                if with(hwnd, |w| w.dock_only) == Some(true) && hwnd.0 as isize == PRIMARY.load(Ordering::Relaxed) {
                    crate::update::tick();
                    if shelldata::wallpaper::app_changed() {
                        *WALL_MARK.lock().unwrap_or_else(|e| e.into_inner()) = None;
                        SetTimer(Some(hwnd), REHANG, 400, None);
                    }
                }
            }
            WM_MOUSEMOVE => {
                watch_leave(hwnd);
                with(hwnd, |w| w.pointer(lparam, None));
            }
            WM_LBUTTONDOWN => drop(with(hwnd, |w| w.pointer(lparam, Some(true)))),
            WM_LBUTTONUP => {
                with(hwnd, |w| w.pointer(lparam, Some(false)));
                // Let go of outside of the window after a drag: no move comes anymore to tell so.
                watch_leave(hwnd);
            }
            WM_RBUTTONUP => {
                with(hwnd, |w| {
                    w.scene.ui.pointer.menu = true;
                    w.pointer(lparam, None);
                });
            }
            WM_MBUTTONUP => {
                with(hwnd, |w| {
                    w.pointer(lparam, None);
                    w.scene.middle();
                    w.again();
                });
            }
            WM_MOUSELEAVE => drop(with(hwnd, Window::unpointed)),
            WM_CAPTURECHANGED => drop(with(hwnd, Window::lost_capture)),
            WM_MOUSEWHEEL => {
                with(hwnd, |w| {
                    w.scene.wheel(f32::from((wparam.0 >> 16) as i16) / 120.0);
                    w.again();
                });
            }
            WM_CHAR => {
                with(hwnd, |w| {
                    if let Some(c) = crate::field::letter(wparam.0) {
                        w.scene.typed(c);
                        w.again();
                    }
                });
            }
            WM_KEYDOWN
                if with(hwnd, |w| {
                    let took = w.scene.key(VIRTUAL_KEY(wparam.0 as u16));
                    if took {
                        w.again();
                    }
                    took
                }) == Some(true) => {}
            WM_KEYDOWN if wparam.0 == VK_ESCAPE.0 as usize => {
                let (open, persistent) = with(hwnd, |w| {
                    if w.scene.extra.back() || w.scene.back_in_panel() {
                        w.again();
                        return (true, w.dock_only || w.desktop_only);
                    }
                    let open = w.scene.opened().is_some();
                    w.scene.toggle(None);
                    w.again();
                    (open, w.dock_only || w.desktop_only)
                })
                .unwrap_or((false, false));
                if !open && !persistent {
                    let _ = DestroyWindow(hwnd);
                }
            }
            WM_KEYDOWN if [VK_LEFT, VK_RIGHT, VK_UP, VK_DOWN].iter().any(|k| k.0 as usize == wparam.0) => {
                with(hwnd, |w| {
                    w.scene.arrow(match VIRTUAL_KEY(wparam.0 as u16) {
                        VK_LEFT => (-1, 0),
                        VK_RIGHT => (1, 0),
                        VK_UP => (0, -1),
                        _ => (0, 1),
                    });
                    w.again();
                });
            }
            WM_KEYDOWN if wparam.0 == VK_TAB.0 as usize => {
                with(hwnd, |w| {
                    w.scene.toggle(Some(Open::Launcher));
                    w.again();
                });
            }
            WM_SIZE if wparam.0 != SIZE_MINIMIZED as usize => {
                with(hwnd, |w| {
                    let size = ((lparam.0 & 0xffff).max(1) as u32, (lparam.0 >> 16 & 0xffff).max(1) as u32);
                    let scale = GetDpiForWindow(hwnd).max(96) as f32 / 96.0;
                    w.scale = scale;
                    if w.surface.resize(size.0, size.1).and_then(|()| w.scene.resize(size, scale)).is_ok() {
                        if w.scene.sharp().is_some() {
                            w.draw();
                        } else {
                            w.again();
                        }
                    }
                });
            }
            WM_DESTROY => {
                crate::files::accessibility::disconnect(hwnd);
                if should_quit_on_destroy(take_retired(hwnd)) {
                    PostQuitMessage(0);
                }
            }
            WM_ERASEBKGND => return LRESULT(1),
            _ => return DefWindowProcW(hwnd, msg, wparam, lparam),
        }
    }
    LRESULT(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What a window leaves free for the dock is what the glass at rest looks at, at every edge.
    #[test]
    fn the_dock_looks_at_the_edge_it_stands_at() {
        let m = RECT { left: -1920, top: 40, right: 0, bottom: 1120 };
        for edge in 0..4 {
            let (work, seen) = (reserved(m, 76, edge), foot(m, 170, edge));
            let free = [RECT { top: work.bottom, ..m }, RECT { right: work.left, ..m }, RECT { left: work.right, ..m }, RECT { bottom: work.top, ..m }][edge];
            assert!(seen.left <= free.left && seen.top <= free.top && seen.right >= free.right && seen.bottom >= free.bottom, "{edge}");
            assert!(free.right > free.left && free.bottom > free.top);
            // No more than there is of a small screen.
            assert_eq!(foot(m, 5000, edge), m);
        }
    }

    #[test]
    fn a_screen_is_filled_by_a_game_and_not_by_a_maximized_window() {
        let screen = RECT { left: 0, top: 0, right: 1920, bottom: 1080 };
        let over = RECT { left: -8, top: -8, right: 1928, bottom: 1088 };
        assert!(fills(screen, screen, false));
        assert!(!fills(over, screen, true));
        assert!(!fills(RECT { bottom: 1040, ..screen }, screen, false));
    }

    #[test]
    fn a_picture_has_another_sum_as_soon_as_a_byte_is_another() {
        let mut px: Vec<u8> = (0..32 * 5 + 24).map(|i| (i % 7) as u8).collect();
        let was = sum(&px);
        for i in 0..px.len() {
            px[i] ^= 1;
            assert_ne!(sum(&px), was, "{i}");
            px[i] ^= 1;
        }
        assert_eq!(sum(&px), was);
        // The same words in other places.
        px.swap(0, 1);
        assert_ne!(sum(&px), was);
        px.swap(0, 1);
        px.rotate_left(32);
        assert_ne!(sum(&px), was);
    }

    #[test]
    fn a_pointer_parked_on_the_dock_ends_the_looking() {
        // What is open is looked around on three sides, where the screen has room there.
        let r = |left, top, right, bottom| RECT { left, top, right, bottom };
        assert_eq!(beside(r(0, 100, 500, 900), r(100, 200, 400, 850)), [r(0, 100, 100, 850), r(400, 100, 500, 850), r(100, 100, 400, 200)]);
        assert_eq!(beside(r(0, 100, 500, 900), r(0, 100, 400, 900)), [r(400, 100, 500, 900)]);
        assert!(keeps_looking(true, LIVELY));
        assert!(keeps_looking(false, CALM));
        assert!(!keeps_looking(true, CALM));
    }

    #[test]
    fn plan_screens_keeps_matching_and_handles_plug_unplug_and_scale() {
        let a = RECT { left: 0, top: 0, right: 1920, bottom: 1080 };
        let b = RECT { left: 1920, top: 0, right: 3840, bottom: 1080 };
        let c = RECT { left: 3840, top: 0, right: 5760, bottom: 1080 };
        // Scale change on monitor A keeps both windows without add/remove.
        let p = plan_screens(&[(a, 1.0), (b, 1.0)], &[(a, 1.5), (b, 1.0)]);
        assert!(p.add.is_empty() && p.remove.is_empty());
        assert_eq!(p.keep.len(), 2);
        assert!(p.keep[0].changed && p.keep[0].old == 0 && (p.keep[0].scale - 1.5).abs() < 0.001);
        assert!(!p.keep[1].changed && p.keep[1].old == 1);
        assert_eq!(p.primary, 0);

        // Resolution change at same origin reuses slot 1.
        let b_big = RECT { left: 1920, top: 0, right: 4480, bottom: 1440 };
        let p = plan_screens(&[(a, 1.0), (b, 1.0)], &[(a, 1.0), (b_big, 1.25)]);
        assert!(p.add.is_empty() && p.remove.is_empty());
        assert_eq!(p.keep[1], ScreenPlanItem { old: 1, monitor: b_big, scale: 1.25, changed: true });

        // Plugging in monitor C adds only C; unplugging B removes only B.
        let p = plan_screens(&[(a, 1.0), (b, 1.0)], &[(a, 1.0), (b, 1.0), (c, 1.0)]);
        assert_eq!(p.add, vec![(c, 1.0)]);
        assert!(p.remove.is_empty());
        let p = plan_screens(&[(a, 1.0), (b, 1.0)], &[(b, 1.0)]);
        assert!(p.add.is_empty());
        assert_eq!(p.remove, vec![0]);
        assert_eq!(p.keep, vec![ScreenPlanItem { old: 1, monitor: b, scale: 1.0, changed: false }]);
        assert_eq!(p.primary, 0);
    }

    #[test]
    fn a_window_at_the_side_ends_where_the_dock_begins() {
        let m = RECT { left: 0, top: 0, right: 1920, bottom: 1080 };
        let work = |bottom| RECT { bottom, ..m };
        let (was, half) = ([(m, work(1014), 1.0)], RECT { right: 960, ..work(1014) });
        assert_eq!(follows(&was, m, work(992), half), Some(-22));
        assert_eq!(follows(&was, m, work(1014), half), None);
        assert_eq!(follows(&was, m, work(992), RECT { bottom: 900, ..half }), None, "one that stands free stays as it is");
    }

    #[test]
    fn bar_monitors_preserve_original_work_area_and_check_floor() {
        let a = RECT { left: 0, top: 0, right: 1920, bottom: 1080 };
        let a_orig = RECT { bottom: 1032, ..a };
        let b = RECT { left: 1920, top: 0, right: 3840, bottom: 1080 };
        let b_now = RECT { bottom: 1016, ..b };
        let merged = merge_bar_monitors(&[(a, a_orig, 1.0)], &[(a, RECT { bottom: 1016, ..a }, 1.25), (b, b_now, 1.0)]);
        assert_eq!(merged, vec![(a, a_orig, 1.25), (b, b_now, 1.0)]);
        assert!(!work_area_off(&[(a, a_orig, 1.0), (b, b, 1.0)], &[(a, RECT { bottom: 1016, ..a }, 1.0), (b, b, 1.0)], 64.0, true, 0));
        assert!(work_area_off(&[(a, a_orig, 1.0)], &[(a, RECT { bottom: 1032, ..a }, 1.0)], 64.0, true, 0));
    }

    #[test]
    fn sleep_debounce_waits_before_removing_and_never_removes_on_empty() {
        let a = RECT { left: 0, top: 0, right: 1920, bottom: 1080 };
        let b = RECT { left: -1920, top: 0, right: 0, bottom: 1080 };
        let t0 = Instant::now();
        // Empty monitor list (sleep) removes nothing.
        let (allow, pending) = decide_removal(&[(a, 1.0), (b, 1.0)], &[], None, t0, REMOVE_WAIT);
        assert!(!allow && pending.is_none());
        // First time seeing 1 monitor: wait 1.5 s.
        let (allow, pending) = decide_removal(&[(a, 1.0), (b, 1.0)], &[(a, 1.0)], None, t0, REMOVE_WAIT);
        assert!(!allow && pending.is_some());
        // Still waiting at +500 ms.
        let (allow, pending) = decide_removal(&[(a, 1.0), (b, 1.0)], &[(a, 1.0)], pending.as_ref(), t0 + Duration::from_millis(500), REMOVE_WAIT);
        assert!(!allow && pending.is_some());
        // Ready after 1.5 s unchanged.
        let (allow, pending) = decide_removal(&[(a, 1.0), (b, 1.0)], &[(a, 1.0)], pending.as_ref(), t0 + REMOVE_WAIT, REMOVE_WAIT);
        assert!(allow && pending.is_none());
        // Adding/rescaling runs immediately.
        let (allow, pending) = decide_removal(&[(a, 1.0)], &[(a, 1.25), (b, 1.0)], None, t0, REMOVE_WAIT);
        assert!(allow && pending.is_none());
    }

    #[test]
    fn offscreen_retiring_windows_do_not_quit_loop_and_keep_counts_exact() {
        use windows::Win32::System::Threading::{GetCurrentProcess, GetGuiResources, GR_GDIOBJECTS, GR_USEROBJECTS};
        extern "system" fn test_proc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
            if m == WM_DESTROY {
                if should_quit_on_destroy(take_retired(h)) {
                    // SAFETY: test window proc.
                    unsafe { PostQuitMessage(0) };
                }
                return LRESULT(0);
            }
            // SAFETY: default handling.
            unsafe { DefWindowProcW(h, m, w, l) }
        }
        unsafe {
            let instance = GetModuleHandleW(None).unwrap();
            let class_name = w!("meniscus.TestRetire");
            let wc = WNDCLASSW { lpfnWndProc: Some(test_proc), hInstance: instance.into(), lpszClassName: class_name, ..Default::default() };
            let _ = RegisterClassW(&wc);
            let gdi0 = GetGuiResources(GetCurrentProcess(), GR_GDIOBJECTS);
            let usr0 = GetGuiResources(GetCurrentProcess(), GR_USEROBJECTS);
            let make = |r: RECT| CreateWindowExW(WS_EX_TOOLWINDOW, class_name, w!(""), WS_POPUP, -20000 + r.left, -20000 + r.top, 64, 64, None, None, Some(instance.into()), None).unwrap();
            let a = RECT { left: 0, top: 0, right: 1920, bottom: 1080 };
            let b = RECT { left: -1920, top: 0, right: 0, bottom: 1080 };
            let mut wins = vec![(make(a), a, 1.0f32), (make(b), b, 1.25f32)];
            let apply = |wins: &mut Vec<(HWND, RECT, f32)>, target: &[(RECT, f32)]| {
                let old: Vec<(RECT, f32)> = wins.iter().map(|&(_, r, s)| (r, s)).collect();
                let plan = plan_screens(&old, target);
                let mut next = Vec::new();
                for item in &plan.keep {
                    let (h, _, _) = wins[item.old];
                    next.push((h, item.monitor, item.scale));
                }
                for &(r, s) in &plan.add {
                    next.push((make(r), r, s));
                }
                for &idx in &plan.remove {
                    let h = wins[idx].0;
                    retire_handles(&[h]);
                    let _ = DestroyWindow(h);
                }
                *wins = next;
                let mut msg = MSG::default();
                assert!(!PeekMessageW(&mut msg, None, WM_QUIT, WM_QUIT, PM_REMOVE).as_bool(), "unexpected WM_QUIT posted");
            };
            // 1. Second monitor gone -> 1 left, still alive.
            apply(&mut wins, &[(a, 1.0)]);
            assert_eq!(wins.len(), 1);
            assert!(IsWindow(Some(wins[0].0)).as_bool());
            // 2. Main monitor gone (re-add second, drop main) -> surviving window is valid.
            apply(&mut wins, &[(a, 1.0), (b, 1.25)]);
            assert_eq!(wins.len(), 2);
            apply(&mut wins, &[(b, 1.25)]);
            assert_eq!(wins.len(), 1);
            // 3. Both gone (sleep) -> guard keeps surviving window; returning restores 2.
            let (allow, _) = decide_removal(&[(b, 1.25)], &[], None, Instant::now(), REMOVE_WAIT);
            assert!(!allow);
            apply(&mut wins, &[(a, 1.0), (b, 1.25)]);
            assert_eq!(wins.len(), 2);
            // 4. Scale change -> exact same HWNDs kept (matched to their monitors).
            let mut kept_handles: Vec<isize> = wins.iter().map(|w| w.0.0 as isize).collect();
            kept_handles.sort();
            apply(&mut wins, &[(a, 1.5), (b, 1.0)]);
            let mut after_handles: Vec<isize> = wins.iter().map(|w| w.0.0 as isize).collect();
            after_handles.sort();
            assert_eq!(after_handles, kept_handles);
            // 5. Main and second swapped -> both kept.
            apply(&mut wins, &[(b, 1.0), (a, 1.5)]);
            assert_eq!(wins.len(), 2);
            // Clean up all test windows (retired so test runner loop stays clean).
            for (h, _, _) in wins.drain(..) {
                retire_handles(&[h]);
                let _ = DestroyWindow(h);
            }
            let _ = UnregisterClassW(class_name, Some(instance.into()));
            let gdi1 = GetGuiResources(GetCurrentProcess(), GR_GDIOBJECTS);
            let usr1 = GetGuiResources(GetCurrentProcess(), GR_USEROBJECTS);
            assert!(gdi1 <= gdi0 + 4, "GDI leaked: {gdi0} -> {gdi1}");
            assert!(usr1 <= usr0 + 4, "USER leaked: {usr0} -> {usr1}");
        }
    }

    #[test]
    fn mixed_dpi_and_left_of_main_monitor_places_compute_cleanly() {
        let left = RECT { left: -1920, top: 180, right: 0, bottom: 1260 };
        let main = RECT { left: 0, top: 0, right: 2560, bottom: 1440 };
        let list = [(left, left, 1.25f32), (main, main, 1.5f32)];
        // Primary picks (0, 0) regardless of slice order.
        assert_eq!(primary_index(&list), 1);
        // Work area floor scales per monitor.
        assert_eq!(work_floor(left, 64.0, 1.25, false), 1260 - 80);
        assert_eq!(work_floor(main, 64.0, 1.5, false), 1440 - 96);
        assert_eq!(work_floor(left, 64.0, 1.25, true), 1260);
        assert_eq!(work_floor(main, 64.0, 1.5, true), 1440 - 96);
        // Screen area maps DIP boxes onto negative-X monitors and clamps cleanly.
        let r = ui::Rect::new(-10.0, 100.0, 200.0, 1000.0);
        let mapped = screen_area(left, r, 1.25);
        assert_eq!(mapped, RECT { left: -1920, top: 305, right: -1920 + 238, bottom: 1260 });
        // Region converts DIPs to window-local pixels.
        assert_eq!(region(&[ui::Rect::new(10.0, 20.0, 100.0, 50.0)], 1.25, (1920, 1080)), vec![(12, 25, 138, 88)]);
        // Screen plan matches across swapped orders and mixed scales.
        let p = plan_screens(&[(left, 1.25), (main, 1.5)], &[(main, 1.5), (left, 1.0)]);
        assert_eq!(p.primary, 0);
        assert!(p.add.is_empty() && p.remove.is_empty());
        assert_eq!(p.keep[0], ScreenPlanItem { old: 1, monitor: main, scale: 1.5, changed: false });
        assert_eq!(p.keep[1], ScreenPlanItem { old: 0, monitor: left, scale: 1.0, changed: true });
    }
}

//! A window that shows one thing as large as it is, a picture or a film: how it is made, what it does with the messages
//! of Windows, how it fills the screen, and how the glass over it goes while nobody needs it.

pub mod glass;
pub mod rest;

use crate::config;
use crate::menus;
use render::style;
use render::{Device, Surface};
use std::time::{Duration, Instant};
use ui::ink::Ink;
use ui::{Point, Ui, point};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows_core::{HSTRING, PCWSTR, Result};

/// Such a window is never smaller, in DIPs: at this size nothing of it collides.
pub const LEAST: (f32, f32) = (480.0, 360.0);

const WM_MOUSELEAVE: u32 = 0x02A3;
const WM_NCMOUSELEAVE: u32 = 0x02A2;
/// Something is ready that a thread made: each window sees to it itself.
pub const READY: u32 = WM_APP + 1;
/// The hand has rested: the glass may go.
const GLASS: usize = 1;
/// Something is due though nothing moves: words to read, or to take away.
const DUE: usize = 2;
/// Nothing moved for a while.
const QUIET: usize = 3;

/// What the window is like now.
#[derive(Clone, Copy, Default)]
pub struct State {
    pub maximized: bool,
    pub full: bool,
    /// It is in the hand.
    pub gripped: bool,
}

/// What the window itself can be told to do.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Win {
    Min,
    Max,
    Close,
    Full,
}

/// What such a window shows.
pub trait Page {
    /// What a frame asks for.
    type Act;
    fn ui(&self) -> &Ui;
    fn ui_mut(&mut self) -> &mut Ui;
    fn win(&mut self) -> &mut State;
    /// Its colours, in the dark or in the light.
    fn ink(&self, dark: bool) -> Ink {
        Ink::page(dark)
    }
    fn frame(&mut self, dt: f32) -> Result<(bool, Vec<Self::Act>)>;
    fn title(&self) -> String;
    /// When it has to be looked at again though nothing moves.
    fn due(&self) -> Option<Duration>;
    /// How long until the glass goes: see [`rest::goes_in`].
    fn goes_in(&self) -> Option<Duration>;
    /// Not all of the glass is seen.
    fn dim(&self) -> bool;
    /// The pointer moved, or something else asks for the glass.
    fn stir(&mut self);
    /// The pointer left the window.
    fn gone(&mut self);
    /// Another window is used, or a menu opened there.
    fn left(&mut self);
    /// The window is moved here.
    fn handle(&self, at: Point) -> bool;
    fn cursor(&self) -> Option<HCURSOR> {
        // SAFETY: a cursor of Windows' own.
        unsafe { LoadCursorW(None, IDC_ARROW).ok() }
    }
    /// A move of the pointer to there changes something no control knows of.
    fn crosses(&self, _to: Option<Point>) -> bool {
        false
    }
    /// The window is asked to close: true while there is something to answer first.
    fn holds_on(&mut self) -> bool {
        false
    }
    fn resized(&mut self) {}
    fn wheel(&mut self, by: f32, sideways: bool);
    fn key(&mut self, k: VIRTUAL_KEY, ctrl: bool, shift: bool);
    /// The next one of the folder, or the one before.
    fn go(&mut self, by: isize);

    /// The glass is there, or on its way.
    fn awake(&self) -> bool {
        self.goes_in().is_none_or(|d| !d.is_zero())
    }
}

/// The window of this thread.
pub trait Host {
    type Page: Page;
    /// Runs `f` on it, unless it is in use.
    fn with<R>(f: impl FnOnce(&mut Show<Self::Page>) -> R) -> Option<R>;
    /// Does what a frame asked for, with nothing borrowed.
    fn settle(hwnd: HWND);
    /// It is minimised, or is seen again.
    fn rests(_small: bool) {}
}

pub struct Show<P: Page> {
    pub hwnd: HWND,
    pub page: P,
    pub surface: Surface,
    forced: Option<bool>,
    pub last: Option<Instant>,
    pub todo: Vec<P::Act>,
    titled: String,
    /// Where the window was before it filled the screen, and whether it was as large as it gets.
    before: Option<(RECT, bool)>,
    /// Where the mouse was on the screen when it was last heard of.
    mouse: (i32, i32),
    /// Windows paints nothing outside the screen, where the tests have their window.
    #[cfg(test)]
    pub wanted: std::cell::Cell<bool>,
}

/// The screen it opens on, in pixels, and its scale.
pub fn room() -> ((f32, f32), f32) {
    let (m, scale) = crate::float::monitor();
    (((m.right - m.left) as f32, (m.bottom - m.top) as f32), scale)
}

/// Makes the window, not seen yet, for something so large in pixels: as far as the screen allows. Gives its size.
pub fn make(class: PCWSTR, name: &str, proc: WNDPROC, forced: Option<bool>, (w, h): (f32, f32)) -> Result<(HWND, (u32, u32))> {
    let (m, scale) = crate::float::monitor();
    let ((rw, rh), _) = room();
    let k = (rw * 0.86 / w).min(rh * 0.84 / h).min(1.0);
    let (w, h) = ((w * k).max(LEAST.0 * 1.2 * scale) as i32, (h * k).max(LEAST.1 * 1.2 * scale) as i32);
    let (x, y) = (m.left + (m.right - m.left - w) / 2, m.top + (m.bottom - m.top - h) * 9 / 20);
    // SAFETY: a class and a window of this thread.
    unsafe {
        let instance = GetModuleHandleW(None)?;
        RegisterClassW(&WNDCLASSW { lpfnWndProc: proc, hInstance: instance.into(), lpszClassName: class, hCursor: LoadCursorW(None, IDC_ARROW)?, ..Default::default() });
        let hwnd = CreateWindowExW(WS_EX_NOREDIRECTIONBITMAP | WS_EX_LAYERED, class, &HSTRING::from(name), WS_OVERLAPPEDWINDOW, x, y, w, h, None, None, Some(instance.into()), None)?;
        crate::frame::dress(hwnd, forced.unwrap_or_else(style::dark));
        let _ = SetWindowPos(hwnd, None, 0, 0, 0, 0, SWP_FRAMECHANGED | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER);
        Ok((hwnd, (w.max(1) as u32, h.max(1) as u32)))
    }
}

/// Dark or light, as asked for or as Windows is.
pub fn dark(forced: Option<bool>) -> bool {
    forced.unwrap_or_else(style::dark)
}

/// Lets it be seen for the first time, with what it shows by now.
pub fn appear<H: Host>(hwnd: HWND) {
    H::with(Show::draw);
    H::settle(hwnd);
    crate::appear::open(hwnd);
    // SAFETY: our own window.
    let _ = unsafe { SetForegroundWindow(hwnd) };
}

/// Until the window is gone.
pub fn live() {
    // SAFETY: the message loop of this thread.
    unsafe {
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}

pub fn tell(to: isize) {
    // SAFETY: a post without pointers; the window may be gone.
    let _ = unsafe { PostMessageW(Some(HWND(to as _)), READY, WPARAM(0), LPARAM(0)) };
}

/// The files beside this one that `known` takes, in the order Files shows them.
pub fn beside(path: &str, known: fn(&str) -> bool) -> Vec<String> {
    let Some(folder) = std::path::Path::new(path).parent().map(|p| p.to_string_lossy().into_owned()) else { return Vec::new() };
    let c = config::Config::load();
    let (by, down) = crate::files::views::of(&folder).map_or((c.by, c.down), |v| (v.by, v.down));
    crate::files::ordered(&folder, by, down).into_iter().filter(|p| known(&crate::files::ending(p))).collect()
}

/// A path however it was given.
pub fn whole(path: &str) -> String {
    std::path::absolute(path).map_or_else(|_| path.to_string(), |p| p.to_string_lossy().into_owned())
}

pub fn name(path: &str) -> &str {
    path.rsplit(['\\', '/']).next().unwrap_or(path)
}

pub fn inside(r: ui::Rect, p: Point) -> bool {
    p.x >= r.x && p.x < r.right() && p.y >= r.y && p.y < r.bottom()
}

impl<P: Page> Show<P> {
    pub fn new(dev: &Device, hwnd: HWND, size: (u32, u32), page: P, forced: Option<bool>) -> Result<Self> {
        let surface = crate::frame::surface(dev, hwnd, size, dark(forced))?;
        let mouse = (i32::MIN, 0);
        Ok(Self {
            #[cfg(test)]
            wanted: Default::default(),
            hwnd, page, surface, forced, last: None, todo: Vec::new(), titled: String::new(), before: None, mouse,
        })
    }

    pub fn again(&self) {
        #[cfg(test)]
        self.wanted.set(true);
        // SAFETY: our own window.
        let _ = unsafe { InvalidateRect(Some(self.hwnd), None, false) };
    }

    /// The glass is looked at again when its time is over.
    fn glass(&self, due: Duration) {
        // SAFETY: a timer of our own window; one that is set again starts anew.
        unsafe { SetTimer(Some(self.hwnd), GLASS, due.as_millis() as u32 + 40, None) };
    }

    /// The hand did something: the glass is there, and the wait for it to go starts anew.
    pub fn wake(&mut self) {
        self.page.stir();
        self.glass(rest::STAYS);
        if self.page.dim() {
            self.again();
        }
    }

    /// Windows says "moved" by itself too: only a new place on the screen is the hand.
    fn stirred(&mut self) -> bool {
        let mut p = POINT::default();
        // SAFETY: a plain query.
        let _ = unsafe { GetCursorPos(&mut p) };
        std::mem::replace(&mut self.mouse, (p.x, p.y)) != (p.x, p.y)
    }

    pub fn draw(&mut self) {
        let now = Instant::now();
        let dt = self.last.map_or(1.0 / 120.0, |t| (now - t).as_secs_f32());
        let (moving, act) = self.page.frame(dt).unwrap_or_default();
        let _ = self.page.ui().board.show(&self.surface);
        if self.page.ui().menued.take() {
            menus::tell(self.hwnd);
        }
        self.last = moving.then_some(now);
        crate::lean::drew(moving);
        if moving {
            self.again();
        } else {
            // SAFETY: a timer of our own window; each frame puts it off.
            unsafe { SetTimer(Some(self.hwnd), QUIET, 1500, None) };
        }
        self.todo.extend(act);
        let title = self.page.title();
        if title != self.titled {
            // SAFETY: our own window.
            let _ = unsafe { SetWindowTextW(self.hwnd, &HSTRING::from(&title)) };
            self.titled = title;
        }
        if let Some(due) = self.page.due() {
            // SAFETY: a timer of our own window; one that is set again starts anew.
            unsafe { SetTimer(Some(self.hwnd), DUE, due.as_millis() as u32 + 10, None) };
        }
        match self.page.goes_in() {
            Some(due) if !due.is_zero() => self.glass(due),
            // The pointer goes with the glass; its first movement asks for its cursor again.
            // SAFETY: a plain call; it shows only while the pointer is over this window.
            Some(_) if self.page.ui().pointer.at.is_some() => unsafe {
                SetCursor(None);
            },
            _ => {}
        }
        self.theme();
    }

    fn theme(&mut self) {
        let ink = self.page.ink(dark(self.forced));
        if self.page.ui_mut().turn_to(ink) {
            self.again();
        }
        crate::frame::rim(&self.surface, self.hwnd, self.page.ui().dark());
        self.page.ui_mut().still = !style::motion();
    }

    fn pointer(&mut self, lparam: LPARAM, down: Option<bool>) {
        let scale = self.page.ui().board.scale;
        let at = |v: isize| f32::from(v as i16) / scale;
        let to = Some(point(at(lparam.0), at(lparam.0 >> 16)));
        // Windows says "moved" too when only something under the pointer changed.
        let same = down.is_none() && self.page.ui().pointer.at.is_some_and(|p| to.is_some_and(|q| (p.x - q.x).abs() + (p.y - q.y).abs() < 0.5));
        if self.stirred() | down.is_some() {
            self.wake();
        }
        if same {
            return;
        }
        let ui = self.page.ui();
        let felt = down.is_some() || self.last.is_some() || ui.pointer.menu || ui.stirs(to) || self.page.crosses(to);
        let p = &mut self.page.ui_mut().pointer;
        p.at = to;
        if let Some(down) = down {
            p.down = down;
            if down { p.pressed = true } else { p.released = true }
        }
        if felt {
            self.again();
        }
    }
}

/// The pointer is over this window, whichever part of it.
fn over(hwnd: HWND) -> bool {
    let mut p = POINT::default();
    // SAFETY: plain queries.
    unsafe { GetCursorPos(&mut p).is_ok() && WindowFromPoint(p) == hwnd }
}

fn whole_screen<H: Host>(hwnd: HWND) {
    let Some(before) = H::with(|w| w.before.take()) else { return };
    // SAFETY: plain calls on our own window; nothing of it is borrowed meanwhile.
    unsafe {
        if let Some((r, zoomed)) = before {
            H::with(|w| w.page.win().full = false);
            let _ = SetWindowPos(hwnd, None, r.left, r.top, r.right - r.left, r.bottom - r.top, SWP_NOZORDER | SWP_FRAMECHANGED);
            if zoomed {
                let _ = ShowWindow(hwnd, SW_MAXIMIZE);
            }
        } else {
            let zoomed = IsZoomed(hwnd).as_bool();
            if zoomed {
                let _ = ShowWindow(hwnd, SW_RESTORE);
            }
            let mut r = RECT::default();
            let _ = GetWindowRect(hwnd, &mut r);
            let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
            let _ = GetMonitorInfoW(MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST), &mut info);
            H::with(|w| {
                w.before = Some((r, zoomed));
                w.page.win().full = true;
            });
            let m = info.rcMonitor;
            let _ = SetWindowPos(hwnd, None, m.left, m.top, m.right - m.left, m.bottom - m.top, SWP_NOZORDER | SWP_FRAMECHANGED);
        }
        H::with(|w| w.again());
    }
}

/// Has the window do that, with nothing of it borrowed.
pub fn command<H: Host>(hwnd: HWND, what: Win) {
    let command = match what {
        Win::Min => SC_MINIMIZE,
        Win::Close => return crate::frame::close(hwnd),
        Win::Full => return whole_screen::<H>(hwnd),
        Win::Max if H::with(|w| w.before.is_some()) == Some(true) => return whole_screen::<H>(hwnd),
        // SAFETY: a plain query.
        Win::Max if unsafe { IsZoomed(hwnd) }.as_bool() => SC_RESTORE,
        Win::Max => SC_MAXIMIZE,
    };
    // SAFETY: a post to our own window.
    let _ = unsafe { PostMessageW(Some(hwnd), WM_SYSCOMMAND, WPARAM(command as usize), LPARAM(0)) };
}

/// The file that was dropped on the window.
pub fn dropped(wparam: WPARAM) -> String {
    use windows::Win32::UI::Shell::{DragFinish, DragQueryFileW, HDROP};
    let drop = HDROP(wparam.0 as *mut _);
    // SAFETY: the drop this message brought, read into a buffer of the length told and let go of once.
    unsafe {
        let mut b = vec![0u16; DragQueryFileW(drop, 0, None) as usize + 1];
        let n = DragQueryFileW(drop, 0, Some(&mut b)) as usize;
        DragFinish(drop);
        String::from_utf16_lossy(&b[..n])
    }
}

/// What every such window does with a message. What is its own it looks at before.
pub fn proc<H: Host>(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    let with = |f: &mut dyn FnMut(&mut Show<H::Page>)| {
        H::with(f);
    };
    if msg == config::changed() && msg != 0 {
        if !config::only_glass(wparam) {
            style::refresh();
            config::Config::load();
        }
        with(&mut |w| {
            w.theme();
            w.again();
        });
        return LRESULT(0);
    }
    if menus::dismiss(hwnd, msg, wparam, lparam) {
        with(&mut |w| {
            w.page.left();
            w.again();
        });
        return LRESULT(0);
    }
    if crate::appear::tells(hwnd, msg, wparam) {
        return LRESULT(0);
    }
    // SAFETY: the usual calls of a window procedure on its own window.
    unsafe {
        match msg {
            WM_CLOSE if H::with(|w| w.page.holds_on()) == Some(true) => {
                with(&mut |w| w.again());
                return LRESULT(0);
            }
            WM_NCCALCSIZE if wparam.0 != 0 => {
                if IsZoomed(hwnd).as_bool() {
                    let p = &mut *(lparam.0 as *mut NCCALCSIZE_PARAMS);
                    let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
                    let _ = GetMonitorInfoW(MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST), &mut info);
                    p.rgrc[0] = info.rcWork;
                }
                return LRESULT(0);
            }
            WM_NCHITTEST => {
                let mut p = POINT { x: i32::from(lparam.0 as i16), y: i32::from((lparam.0 >> 16) as i16) };
                let full = H::with(|w| w.page.win().full).unwrap_or(false);
                if !full
                    && !IsZoomed(hwnd).as_bool()
                    && let Some(edge) = crate::files::edge(hwnd, p)
                {
                    return LRESULT(edge as isize);
                }
                let _ = ScreenToClient(hwnd, &mut p);
                let drags = H::with(|w| {
                    let s = w.page.ui().board.scale;
                    !full && w.page.handle(point(p.x as f32 / s, p.y as f32 / s))
                });
                return LRESULT(if drags == Some(true) { HTCAPTION } else { HTCLIENT } as isize);
            }
            WM_SETCURSOR if lparam.0 as u32 & 0xffff == HTCLIENT => {
                let away = H::with(|w| !w.page.awake()) == Some(true);
                let which = H::with(|w| w.page.cursor()).unwrap_or_else(|| LoadCursorW(None, IDC_ARROW).ok());
                SetCursor(if away { None } else { which });
                return LRESULT(1);
            }
            WM_NCMOUSEMOVE => {
                // What moves the window is left without a word unless this is asked for.
                let mut track = TRACKMOUSEEVENT { cbSize: size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE | TME_NONCLIENT, hwndTrack: hwnd, dwHoverTime: 0 };
                let _ = TrackMouseEvent(&mut track);
                with(&mut |w| {
                    if w.stirred() {
                        w.wake();
                    }
                });
                return DefWindowProcW(hwnd, msg, wparam, lparam);
            }
            WM_NCLBUTTONDOWN => {
                with(&mut |w| w.wake());
                return DefWindowProcW(hwnd, msg, wparam, lparam);
            }
            WM_ENTERSIZEMOVE => with(&mut |w| w.page.win().gripped = true),
            WM_EXITSIZEMOVE => with(&mut |w| {
                w.page.win().gripped = false;
                w.wake();
            }),
            WM_NCACTIVATE => {
                with(&mut |w| w.surface.awake(wparam.0 != 0));
                return crate::frame::activate(hwnd, wparam);
            }
            WM_ACTIVATE if wparam.0 & 0xffff == WA_INACTIVE as usize => with(&mut |w| {
                w.page.left();
                w.again();
            }),
            WM_GETMINMAXINFO => {
                let info = &mut *(lparam.0 as *mut MINMAXINFO);
                let s = GetDpiForWindow(hwnd).max(96) as f32 / 96.0;
                info.ptMinTrackSize = POINT { x: (LEAST.0 * s) as i32, y: (LEAST.1 * s) as i32 };
            }
            WM_PAINT => {
                let mut ps = PAINTSTRUCT::default();
                BeginPaint(hwnd, &mut ps);
                let _ = EndPaint(hwnd, &ps);
                with(&mut |w| w.draw());
                H::settle(hwnd);
            }
            WM_TIMER if wparam.0 == GLASS => {
                let _ = KillTimer(Some(hwnd), GLASS);
                with(&mut |w| match w.page.goes_in() {
                    Some(due) if due.is_zero() => w.again(),
                    // The hand moved since: it waits for the rest of it.
                    Some(due) => w.glass(due),
                    None => {}
                });
            }
            WM_TIMER if wparam.0 == QUIET => {
                let _ = KillTimer(Some(hwnd), QUIET);
                with(&mut |w| {
                    if w.last.is_none() {
                        w.page.ui().rest();
                    }
                });
            }
            WM_TIMER if wparam.0 == DUE => {
                let _ = KillTimer(Some(hwnd), DUE);
                with(&mut |w| w.again());
            }
            WM_SIZE => {
                let small = wparam.0 == SIZE_MINIMIZED as usize;
                H::rests(small);
                if small {
                    return LRESULT(0);
                }
                with(&mut |w| {
                    let size = ((lparam.0 & 0xffff).max(1) as u32, (lparam.0 >> 16 & 0xffff).max(1) as u32);
                    let scale = GetDpiForWindow(hwnd).max(96) as f32 / 96.0;
                    w.page.win().maximized = wparam.0 == SIZE_MAXIMIZED as usize;
                    if w.surface.resize(size.0, size.1).and_then(|()| w.page.ui_mut().board.resize(size, scale)).is_ok() {
                        w.page.stir();
                        w.page.resized();
                        w.draw();
                    }
                });
            }
            WM_DPICHANGED => {
                let r = &*(lparam.0 as *const RECT);
                let _ = SetWindowPos(hwnd, None, r.left, r.top, r.right - r.left, r.bottom - r.top, SWP_NOZORDER | SWP_NOACTIVATE);
            }
            WM_SETTINGCHANGE => {
                style::refresh();
                with(&mut |w| {
                    w.theme();
                    w.again();
                });
            }
            WM_MOUSEMOVE => {
                let mut track = TRACKMOUSEEVENT { cbSize: size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: hwnd, dwHoverTime: 0 };
                let _ = TrackMouseEvent(&mut track);
                // Text comes under the pointer without a message that asks for its cursor.
                if let Some((which, away)) = H::with(|w| {
                    w.pointer(lparam, None);
                    (w.page.cursor(), !w.page.awake())
                }) {
                    SetCursor(if away { None } else { which });
                }
            }
            WM_MOUSELEAVE | WM_NCMOUSELEAVE => {
                // From the picture onto what moves the window it has not left.
                let out = !over(hwnd);
                with(&mut |w| {
                    if msg == WM_MOUSELEAVE {
                        w.page.ui_mut().pointer.at = None;
                    }
                    if out {
                        w.page.gone();
                    }
                    w.again();
                });
            }
            WM_LBUTTONDOWN => {
                SetCapture(hwnd);
                with(&mut |w| w.pointer(lparam, Some(true)));
            }
            WM_LBUTTONUP => {
                let _ = ReleaseCapture();
                with(&mut |w| w.pointer(lparam, Some(false)));
            }
            WM_CAPTURECHANGED => with(&mut |w| {
                if w.page.ui().pointer.down {
                    w.page.ui_mut().pointer.down = false;
                    w.again();
                }
            }),
            WM_RBUTTONUP => with(&mut |w| {
                w.pointer(lparam, None);
                w.wake();
                w.page.ui_mut().pointer.menu = true;
                w.again();
            }),
            WM_XBUTTONUP => {
                with(&mut |w| {
                    w.page.go(if wparam.0 >> 16 & 0xffff == 1 { -1 } else { 1 });
                    w.wake();
                    w.again();
                });
                return LRESULT(1);
            }
            WM_MOUSEWHEEL | WM_MOUSEHWHEEL => with(&mut |w| {
                w.page.wheel(f32::from((wparam.0 >> 16) as i16) / if msg == WM_MOUSEWHEEL { 120.0 } else { -120.0 }, msg == WM_MOUSEHWHEEL);
                w.again();
            }),
            WM_KEYDOWN => {
                let held = crate::field::held;
                with(&mut |w| {
                    w.page.key(VIRTUAL_KEY(wparam.0 as u16), crate::field::ctrl(), held(VK_SHIFT));
                    w.again();
                });
            }
            WM_DESTROY => PostQuitMessage(0),
            WM_ERASEBKGND => return LRESULT(1),
            _ => return DefWindowProcW(hwnd, msg, wparam, lparam),
        }
    }
    LRESULT(0)
}

/// Does something on a thread of its own, with COM, and says that it is ready.
pub fn aside(to: isize, work: impl FnOnce() + Send + 'static) {
    use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx, CoUninitialize};
    std::thread::spawn(move || {
        // SAFETY: COM of this thread, balanced below; the post has no pointers.
        unsafe {
            let com = CoInitializeEx(None, COINIT_MULTITHREADED).is_ok();
            work();
            if com {
                CoUninitialize();
            }
            tell(to);
        }
    });
}

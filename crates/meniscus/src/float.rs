//! A pane of glass that floats over whatever is on the screen, in a window of its own as large as
//! the pane and its shadow. It swells in, and nothing runs while it is away or at rest.

use crate::boxes::Boxed;
use crate::clips::Clips;
use crate::config::Config;
use crate::emoji::Emoji;
use crate::switcher::Switcher;
use render::glass::board::Pane;
use render::glass::morph::Layer;
use render::glass::{Canvas, geometry::Rect};
use render::{Device, Surface, style};
use std::cell::RefCell;
use std::time::Instant;
use ui::panel::Panel;
use ui::{Ui, id, point};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::GetDpiForMonitor;
use windows::Win32::UI::HiDpi::MDT_EFFECTIVE_DPI;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows_core::{Result, w};

/// Around the pane, for its shadow and its swing.
pub const ROOM: f32 = 56.0;
const CORNER: f32 = 38.0;
const WM_MOUSELEAVE: u32 = 0x02A3;
/// Something that was read on another thread is ready.
pub const WM_READY: u32 = WM_APP + 41;

const REST: usize = 3;
const CARET: usize = 4;

pub enum View {
    Switcher(Switcher),
    Clips(Clips),
    Emoji(Emoji),
    Box(Boxed),
}

pub enum Act {
    None,
    Close,
}

impl View {
    pub fn draw(&mut self, ui: &Ui, r: Rect, c: &Config) -> Act {
        match self {
            Self::Switcher(v) => v.draw(ui, r, c),
            Self::Clips(v) => v.draw(ui, r, c),
            Self::Emoji(v) => v.draw(ui, r, c),
            Self::Box(v) => v.draw(ui, r),
        }
    }
}

/// Where the pane lies in its window: a window of `whole` DIPs, a pane swelling to `k` of its size.
struct Swell {
    k: f32,
    seen: f32,
    moving: bool,
}

pub struct Float {
    pub hwnd: HWND,
    ui: Ui,
    surface: Surface,
    pub view: View,
    pub config: Config,
    under: Option<Canvas>,
    /// One that flows like a menu, while any of it is there.
    panel: Option<Panel<()>>,
    open: bool,
    shown: bool,
    last: Option<Instant>,
    /// Where the pointer lay when a pane for the keys opened under it: it counts once it moves.
    lay: Option<POINT>,
}

thread_local! {
    static FLOATS: RefCell<Vec<Float>> = const { RefCell::new(Vec::new()) };
}

pub fn with<R>(hwnd: HWND, f: impl FnOnce(&mut Float) -> R) -> Option<R> {
    FLOATS.with(|all| all.try_borrow_mut().ok()?.iter_mut().find(|x| x.hwnd == hwnd).map(f))
}

/// Takes one away at once.
pub fn forget(hwnd: HWND) {
    let gone = FLOATS.with(|all| all.try_borrow_mut().ok().map(|mut all| all.extract_if(.., |f| f.hwnd == hwnd).collect::<Vec<_>>()));
    if gone.is_some_and(|g| !g.is_empty()) {
        // SAFETY: a window of this thread.
        let _ = unsafe { DestroyWindow(hwnd) };
    }
}

pub fn forget_all() {
    let all = FLOATS.with(|all| std::mem::take(&mut *all.borrow_mut()));
    for f in &all {
        // SAFETY: windows of this thread.
        let _ = unsafe { DestroyWindow(f.hwnd) };
    }
}

/// Makes the window, hidden. `quiet`: it never takes the keyboard.
pub fn make(dev: &Device, quiet: bool, view: impl FnOnce(HWND) -> View) -> Result<HWND> {
    // SAFETY: a class and a window of this thread.
    unsafe {
        let instance = GetModuleHandleW(None)?;
        let class = WNDCLASSW {
            lpfnWndProc: Some(proc),
            hInstance: instance.into(),
            lpszClassName: w!("meniscus.Float"),
            hCursor: LoadCursorW(None, IDC_ARROW)?,
            ..Default::default()
        };
        RegisterClassW(&class);
        let mut ex = WS_EX_NOREDIRECTIONBITMAP | WS_EX_TOPMOST | WS_EX_TOOLWINDOW;
        if quiet {
            ex |= WS_EX_NOACTIVATE;
        }
        let hwnd = CreateWindowExW(ex, class.lpszClassName, w!(""), WS_POPUP, 0, 0, 8, 8, None, None, Some(instance.into()), None)?;
        let surface = Surface::on(dev, hwnd, 8, 8, 2)?;
        let ui = Ui::new(dev, (8, 8), 1.0, style::dark())?;
        let view = view(hwnd);
        FLOATS.with(|all| {
            all.borrow_mut().push(Float { hwnd, ui, surface, view, config: Config::load(), under: None, panel: None, open: false, shown: false, last: None, lay: None });
        });
        Ok(hwnd)
    }
}

/// The monitor the user works on, in pixels, and its scale.
pub fn monitor() -> (RECT, f32) {
    monitor_at(cursor())
}

/// The main one, whose corner is where the places of the screen are counted from.
pub fn main_monitor() -> (RECT, f32) {
    monitor_at(POINT::default())
}

pub fn monitor_at(at: POINT) -> (RECT, f32) {
    // SAFETY: queries into sized locals.
    unsafe {
        let monitor = MonitorFromPoint(at, MONITOR_DEFAULTTOPRIMARY);
        let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
        let _ = GetMonitorInfoW(monitor, &mut info);
        let (mut x, mut y) = (96, 96);
        let _ = GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut x, &mut y);
        (info.rcMonitor, x.max(96) as f32 / 96.0)
    }
}

/// After a frame of `me`, one of each other window of this thread that wants one, and a timer that
/// is due. Windows serves painting last and one window first: without this, a dock that moves would
/// hold up the menu of the desktop until it is at rest.
pub fn in_turn(me: HWND) {
    thread_local!(static BUSY: std::cell::Cell<bool> = const { std::cell::Cell::new(false) });
    unsafe extern "system" fn paint(h: HWND, me: LPARAM) -> windows_core::BOOL {
        if h.0 as isize != me.0 {
            // SAFETY: a window of this thread; without a part to paint nothing happens.
            let _ = unsafe { windows::Win32::Graphics::Gdi::UpdateWindow(h) };
        }
        true.into()
    }
    if BUSY.replace(true) {
        return;
    }
    // SAFETY: this thread's own windows and messages.
    unsafe {
        let _ = EnumThreadWindows(windows::Win32::System::Threading::GetCurrentThreadId(), Some(paint), LPARAM(me.0 as isize));
        let mut msg = MSG::default();
        if PeekMessageW(&mut msg, None, WM_TIMER, WM_TIMER, PM_REMOVE).as_bool() {
            DispatchMessageW(&msg);
        }
    }
    BUSY.set(false);
}

fn cursor() -> POINT {
    let mut p = POINT::default();
    // SAFETY: a query into a local.
    let _ = unsafe { GetCursorPos(&mut p) };
    p
}

impl Float {
    /// Gives back the memory of a pane nobody looks at.
    fn rest(&mut self) {
        if self.shown {
            return;
        }
        if let View::Emoji(v) = &mut self.view {
            v.rest();
        }
        self.ui.paint.rest();
        let scale = self.ui.board.scale;
        let _ = self.ui.board.resize((8, 8), scale).and_then(|()| self.surface.resize(8, 8));
        self.ui.board.device().trim();
    }

    pub fn is_open(&self) -> bool {
        self.open
    }

    /// Whether any of it is still to be seen.
    pub fn is_shown(&self) -> bool {
        self.shown
    }

    /// Words are measured at the size they will have, before it is known how large the pane is.
    pub fn ready_for(&mut self, scale: f32) -> Result<()> {
        if self.shown { Ok(()) } else { self.ui.board.resize((8, 8), scale) }
    }

    pub fn ui_ref(&self) -> &Ui {
        &self.ui
    }

    /// Shows a pane of `size` DIPs beside screen point `at`, clamped inside its monitor.
    pub fn show_at(&mut self, size: (f32, f32), at: POINT) -> Result<()> {
        // SAFETY: queries into sized locals.
        let (m, scale) = unsafe {
            let monitor = MonitorFromPoint(at, MONITOR_DEFAULTTOPRIMARY);
            let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
            let _ = GetMonitorInfoW(monitor, &mut info);
            let (mut dx, mut dy) = (96, 96);
            let _ = GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dx, &mut dy);
            (info.rcWork, dx.max(96) as f32 / 96.0)
        };
        let px = |v: f32| (v * scale).round() as i32;
        let (w, h) = ((px(size.0 + 2.0 * ROOM)).min(m.right - m.left), (px(size.1 + 2.0 * ROOM)).min(m.bottom - m.top));
        let x = at.x.clamp(m.left, (m.right - w).max(m.left));
        let y = at.y.clamp(m.top, (m.bottom - h).max(m.top));
        self.config = Config::load();
        self.ui.set_night(style::dark());
        self.ui.still = !style::motion();
        self.ui.board.resize((w as u32, h as u32), scale)?;
        self.surface.resize(w as u32, h as u32)?;
        if !self.shown {
            let area = RECT { left: x, top: y, right: x + w, bottom: y + h };
            let dev = self.ui.board.device();
            // Where no picture of the screen is to be had, it is glass before an even wall.
            let wall = || vec![if style::dark() { 60 } else { 200 }; w as usize * h as usize * 4];
            self.under = Some(Canvas::of_screen(dev, area).or_else(|_| Canvas::of_pixels(dev, w as u32, h as u32, &wall()))?);
        }
        self.goes_by_its_ground();
        (self.open, self.shown, self.last) = (true, true, None);
        self.ui.pointer = Default::default();
        self.lay = None;
        self.draw();
        // SAFETY: our own window.
        unsafe {
            let _ = SetWindowPos(self.hwnd, Some(HWND_TOPMOST), x, y, w, h, SWP_NOACTIVATE | SWP_SHOWWINDOW);
        }
        Ok(())
    }

    /// Keeps an open float sharp and inside the screen after a DPI or display change.
    /// Hidden floats do nothing (`show` sets both size and scale when opened).
    /// The screen this pane stands on.
    pub fn stands_on(&self) -> (RECT, f32) {
        if self.config.switcher_main && matches!(self.view, View::Switcher(_)) { main_monitor() } else { monitor() }
    }

    fn refit(&mut self, scale: f32, suggested: Option<RECT>) {
        if !self.shown {
            return;
        }
        let (m, mon_scale) = self.stands_on();
        let scale = if scale > 0.0 { scale } else { mon_scale }.max(0.5);
        let rect = suggested.unwrap_or_else(|| {
            let old = self.ui.board.bounds();
            let px = |v: f32| (v * scale).round() as i32;
            let w = px(old.w).min(m.right - m.left).max(8);
            let h = px(old.h).min(m.bottom - m.top).max(8);
            let x = m.left + (m.right - m.left - w) / 2;
            let y = m.top + (m.bottom - m.top - h) / 2;
            RECT { left: x, top: y, right: x + w, bottom: y + h }
        });
        let w = (rect.right - rect.left).max(8) as u32;
        let h = (rect.bottom - rect.top).max(8) as u32;
        if self.ui.board.resize((w, h), scale).and_then(|()| self.surface.resize(w, h)).is_ok() {
            // SAFETY: our own window; keep it in place without taking focus.
            unsafe {
                let _ = SetWindowPos(self.hwnd, Some(HWND_TOPMOST), rect.left, rect.top, w as i32, h as i32, SWP_NOACTIVATE);
            }
            if let Ok(under) = Canvas::of_screen(self.ui.board.device(), rect) {
                self.under = Some(under);
                self.goes_by_its_ground();
            }
            self.draw();
        }
    }

    /// Shows a pane of `size` DIPs in the middle of the monitor, `drop` of the free height down.
    pub fn show(&mut self, size: (f32, f32), drop: f32) -> Result<()> {
        self.config = Config::load();
        let (m, scale) = self.stands_on();
        let px = |v: f32| (v * scale).round() as i32;
        let (w, h) = ((px(size.0 + 2.0 * ROOM)).min(m.right - m.left), (px(size.1 + 2.0 * ROOM)).min(m.bottom - m.top));
        let x = m.left + (m.right - m.left - w) / 2;
        let y = m.top + ((m.bottom - m.top - h) as f32 * drop) as i32;
        self.ui.set_night(style::dark());
        self.ui.still = !style::motion();
        self.ui.board.resize((w as u32, h as u32), scale)?;
        self.surface.resize(w as u32, h as u32)?;
        // The screen as it is, without this pane: what the glass bends.
        if !self.shown {
            let area = RECT { left: x, top: y, right: x + w, bottom: y + h };
            self.under = Some(Canvas::of_screen(self.ui.board.device(), area)?);
        }
        self.goes_by_its_ground();
        (self.open, self.shown, self.last) = (true, true, None);
        self.ui.pointer = Default::default();
        self.lay = matches!(self.view, View::Switcher(_)).then(cursor);
        self.draw();
        // SAFETY: our own window.
        unsafe {
            let _ = SetWindowPos(self.hwnd, Some(HWND_TOPMOST), x, y, w, h, SWP_NOACTIVATE | SWP_SHOWWINDOW);
        }
        Ok(())
    }

    /// Its glass and its words go by what it stands over.
    fn goes_by_its_ground(&mut self) {
        if let Some(under) = &self.under {
            let r = self.ui.board.bounds().grown(-ROOM);
            self.ui.stand_on(under, r);
        }
    }

    /// Swells away. What it was asked for is done by then: nobody waits for this.
    pub fn close(&mut self) {
        self.open = false;
        self.again();
    }

    pub fn again(&self) {
        // SAFETY: our own window.
        let _ = unsafe { InvalidateRect(Some(self.hwnd), None, false) };
    }

    fn swell(&self) -> Swell {
        if matches!(self.view, View::Box(_)) {
            return self.settle();
        }
        let (goal, response) = if self.open { (1.0, 0.20) } else { (0.0, 0.22) };
        let start = if self.open { 0.35 } else { 1.0 };
        let k = self.ui.spring_from(id("swell"), 0, start, goal, response, if self.open { 0.85 } else { 1.0 });
        let seen = self.ui.spring_from(id("swell"), 1, if self.open { 0.55 } else { 1.0 }, goal, if self.open { 0.08 } else { 0.14 }, 1.0);
        let moving = !self.ui.still && ((k - goal).abs() > 0.002 || (seen - goal).abs() > 0.004);
        Swell { k: 0.90 + 0.10 * k, seen: seen.clamp(0.0, 1.0), moving }
    }

    /// A question comes to rest from above, and only fades when it goes.
    fn settle(&self) -> Swell {
        let goal = if self.open { 1.0 } else { 0.0 };
        let near = self.ui.spring_from(id("swell"), 0, 0.0, 1.0, 0.275, 1.0);
        let seen = self.ui.spring_from(id("swell"), 1, 0.0, goal, 0.275, 1.0).clamp(0.0, 1.0);
        let moving = !self.ui.still && ((near - 1.0).abs() > 0.002 || (seen - goal).abs() > 0.004);
        // No more than its window has room for.
        let whole = self.ui.board.bounds();
        let more = (1.4 * ROOM / (whole.w.max(whole.h) - 2.0 * ROOM)).min(0.16);
        Swell { k: 1.0 + more * (1.0 - near), seen: seen * (2.0 - seen), moving }
    }

    /// One frame. True while another one is needed.
    pub fn frame(&mut self, dt: f32) -> Result<bool> {
        self.ui.advance(dt);
        if matches!(self.view, View::Clips(_) | View::Emoji(_)) {
            return self.flow();
        }
        let s = self.swell();
        let whole = self.ui.board.bounds();
        let full = whole.grown(-ROOM);
        let mut act = Act::None;
        let mut carried = None;
        if s.moving || !self.open {
            // The pointer as the contents see it while they are smaller.
            let k = s.k;
            let origin = point(whole.center().x - full.w * k / 2.0, whole.center().y - full.h * k / 2.0);
            let at = self.ui.pointer.at;
            self.ui.pointer.at = at.map(|p| point((p.x - origin.x) / k, (p.y - origin.y) / k));
            self.ui.flat.set(true);
            self.ui.asleep.set(!self.open);
            let (dev, ctx, scale) = (self.ui.board.device().clone(), self.ui.board.ctx.clone(), self.ui.board.scale);
            let px = |v: f32| (v * scale).ceil().max(1.0) as u32;
            let (ui, view, config) = (&self.ui, &mut self.view, &self.config);
            let canvas = Canvas::draw(&dev, &ctx, px(full.w), px(full.h), |_| {
                act = view.draw(ui, Rect::new(0.0, 0.0, full.w, full.h), config);
                Ok(())
            });
            self.ui.flat.set(false);
            self.ui.asleep.set(false);
            self.ui.pointer.at = at;
            let blur = if self.open { 4.0 * (1.0 - s.seen) } else { 6.0 * (1.0 - s.seen) };
            carried = Some((canvas?, Layer { origin, scale: point(k, k), opacity: 1.0, blur }));
        }
        self.ui.begin();
        let r = Rect::around(whole.center(), full.w * s.k, full.h * s.k);
        let mut pane = Pane { opacity: s.seen, ..Pane::new(r, CORNER * s.k, self.ui.tone()) };
        pane.faces[1] = carried.as_ref().map(|(c, l)| (c, *l));
        if let Some(under) = &self.under {
            self.ui.board.pane(&pane.over(under))?;
        }
        if carried.is_none() {
            act = self.view.draw(&self.ui, full, &self.config);
        }
        self.ui.show_hint();
        let moving = self.ui.end()?;
        if matches!(act, Act::Close) && self.open {
            self.close();
        }
        if !self.open && (!s.moving || s.seen < 0.004) {
            self.away();
            return Ok(false);
        }
        Ok(moving || s.moving)
    }

    /// A frame of the clipboard or the emoji: each flows out of a drop of glass as a menu does, and back into it.
    fn flow(&mut self) -> Result<bool> {
        let full = self.ui.board.bounds().grown(-ROOM);
        let drop = match self.view {
            // Beside the caret, as a menu beside the pointer.
            View::Emoji(_) => point(full.x + 7.0, full.y + 7.0),
            _ => point(full.center().x, full.bottom() - 7.0),
        };
        let home = Rect::around(drop, 14.0, 14.0);
        let mut p = self.panel.take().unwrap_or_else(|| Panel::apart((), home, full));
        p.retarget(full);
        p.turn(self.open, home);
        p.step(self.ui.dt(), self.ui.still);
        if !self.open && !p.moving() {
            self.away();
            return Ok(false);
        }
        let mut act = Act::None;
        if p.moving() {
            let at = self.ui.pointer.at;
            self.ui.pointer.at = at.and_then(|at| p.inward(at));
            self.ui.flat.set(true);
            self.ui.asleep.set(!self.open);
            let (ui, view, config) = (&self.ui, &mut self.view, &self.config);
            let face = ui.board.canvas(home.w, home.h, || ());
            let rows = ui.board.canvas(full.w, full.h, || act = view.draw(ui, Rect::new(0.0, 0.0, full.w, full.h), config));
            self.ui.flat.set(false);
            self.ui.asleep.set(false);
            self.ui.pointer.at = at;
            p.carries(Some([face?, rows?]));
        }
        self.ui.begin();
        p.draw(&self.ui, None, self.under.as_ref())?;
        if !p.moving() {
            act = self.view.draw(&self.ui, full, &self.config);
        }
        self.ui.show_hint();
        let moving = self.ui.end()? || p.moving();
        self.panel = Some(p);
        if matches!(act, Act::Close) && self.open {
            self.close();
        }
        Ok(moving)
    }

    /// Nothing of it is left to be seen.
    fn away(&mut self) {
        (self.shown, self.under, self.panel) = (false, None, None);
        if let View::Switcher(v) = &mut self.view {
            v.rest();
        }
        // SAFETY: our own window; what it needs is let go of when it stays away for a while.
        unsafe {
            let _ = ShowWindow(self.hwnd, SW_HIDE);
            SetTimer(Some(self.hwnd), REST, 6000, None);
        }
    }

    fn draw(&mut self) {
        if !self.shown {
            return;
        }
        let now = Instant::now();
        let dt = self.last.map_or(1.0 / 120.0, |t| (now - t).as_secs_f32());
        let moving = self.frame(dt).unwrap_or(false);
        let _ = self.ui.board.show(&self.surface);
        self.last = moving.then_some(now);
        crate::lean::drew(moving);
        crate::blink::next(self.hwnd, CARET);
        if moving {
            self.again();
        }
    }

    fn pointer(&mut self, lparam: LPARAM, down: Option<bool>) -> bool {
        let at = |v: isize| f32::from(v as i16) / self.ui.board.scale;
        let p = &mut self.ui.pointer;
        let to = Some(point(at(lparam.0), at(lparam.0 >> 16)));
        if p.at != to
            && let View::Clips(v) = &mut self.view
        {
            v.led();
        }
        p.at = to;
        // The shadow is part of the window but not of the pane: a press there is a press beside it.
        if down == Some(true) && self.open && !matches!(self.view, View::Box(_)) && to.is_some_and(|p| self.beside(p)) {
            if let View::Clips(v) = &mut self.view {
                v.back();
            }
            return true;
        }
        let p = &mut self.ui.pointer;
        if let Some(down) = down {
            p.down = down;
            if down { p.pressed = true } else { p.released = true }
        }
        self.again();
        false
    }

    /// Whether a point lies outside the pane's outline, round corners included.
    fn beside(&self, p: ui::Point) -> bool {
        let r = self.ui.board.bounds().grown(-ROOM);
        let (dx, dy) = ((p.x - r.center().x).abs() - (r.w / 2.0 - CORNER), (p.y - r.center().y).abs() - (r.h / 2.0 - CORNER));
        dx.max(0.0).hypot(dy.max(0.0)) > CORNER
    }

    /// A picture of the pane without a window, for the shots. `under` is what lies behind it.
    pub fn film(&mut self, size: (f32, f32), under: Canvas) -> Result<()> {
        let px = |v: f32| (v + 2.0 * ROOM) as u32;
        self.ui.board.resize((px(size.0), px(size.1)), 1.0)?;
        (self.under, self.open, self.shown) = (Some(under), true, true);
        self.goes_by_its_ground();
        Ok(())
    }

    pub fn pixels(&self) -> (u32, u32) {
        let r = self.ui.board.bounds();
        (r.w as u32, r.h as u32)
    }

    /// The open windows of this PC, and the size they need.
    pub fn gather(&mut self, room: (f32, f32)) -> (f32, f32) {
        self.config = Config::default();
        match &mut self.view {
            View::Switcher(v) => v.film(&self.ui, room, &self.config),
            View::Clips(_) | View::Emoji(_) | View::Box(_) => room,
        }
    }

    pub fn fill(&mut self, all: Vec<panels::clip::Entry>) {
        if let View::Clips(v) = &mut self.view {
            v.set(&self.ui, panels::model::History::On, all);
        }
    }

    pub fn ui(&mut self) -> &mut Ui {
        &mut self.ui
    }
}

extern "system" fn proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    // SAFETY: the usual calls of a window procedure on its own window.
    unsafe {
        match msg {
            WM_PAINT => {
                let mut ps = PAINTSTRUCT::default();
                BeginPaint(hwnd, &mut ps);
                let _ = EndPaint(hwnd, &ps);
                with(hwnd, Float::draw);
                crate::clips::settle(hwnd);
                crate::emoji::settle(hwnd);
                crate::boxes::settle(hwnd);
                in_turn(hwnd);
            }
            WM_READY | panels::win::MSG_HISTORY => {
                with(hwnd, |f| {
                    let Float { view, ui, .. } = f;
                    match view {
                        View::Switcher(v) => v.ready(ui),
                        View::Clips(v) => v.ready(ui, msg, lparam),
                        View::Emoji(_) | View::Box(_) => {}
                    }
                    f.again();
                });
            }
            WM_TIMER if wparam.0 == CARET => {
                let _ = KillTimer(Some(hwnd), CARET);
                with(hwnd, |f| f.again());
            }
            WM_TIMER if wparam.0 == REST => {
                let _ = KillTimer(Some(hwnd), REST);
                with(hwnd, Float::rest);
            }
            WM_MOUSEACTIVATE if GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32 & WS_EX_NOACTIVATE.0 != 0 => return LRESULT(MA_NOACTIVATE as isize),
            WM_ACTIVATE if wparam.0 & 0xffff == WA_INACTIVE as usize => {
                with(hwnd, |f| if matches!(f.view, View::Clips(_) | View::Emoji(_)) && f.open { f.close() });
            }
            WM_MOUSEMOVE => {
                let mut track = TRACKMOUSEEVENT { cbSize: size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: hwnd, dwHoverTime: 0 };
                let _ = TrackMouseEvent(&mut track);
                with(hwnd, |f| {
                    let now = cursor();
                    if f.lay.is_some_and(|p| (p.x - now.x).abs() + (p.y - now.y).abs() < 5) {
                        return;
                    }
                    f.lay = None;
                    f.pointer(lparam, None);
                });
            }
            WM_MOUSELEAVE => {
                with(hwnd, |f| {
                    f.ui.pointer.at = None;
                    f.again();
                });
            }
            WM_LBUTTONDOWN => {
                SetCapture(hwnd);
                if with(hwnd, |f| f.pointer(lparam, Some(true))) == Some(true) {
                    let _ = ReleaseCapture();
                    match with(hwnd, |f| matches!(f.view, View::Switcher(_))) {
                        Some(true) => crate::switcher::cancel(hwnd),
                        _ => drop(with(hwnd, Float::close)),
                    }
                }
            }
            WM_LBUTTONUP => {
                let _ = ReleaseCapture();
                with(hwnd, |f| f.pointer(lparam, Some(false)));
            }
            WM_RBUTTONUP => {
                with(hwnd, |f| {
                    if let View::Emoji(v) = &mut f.view {
                        v.right_click();
                        f.again();
                    }
                });
            }
            WM_MOUSEWHEEL => {
                with(hwnd, |f| {
                    match &mut f.view {
                        View::Clips(v) => v.wheel(f32::from((wparam.0 >> 16) as i16) / 120.0),
                        View::Emoji(v) => v.wheel(f32::from((wparam.0 >> 16) as i16) / 120.0),
                        View::Switcher(_) | View::Box(_) => {}
                    }
                    f.again();
                });
            }
            WM_KEYDOWN => {
                with(hwnd, |f| {
                    let act = match &mut f.view {
                        View::Clips(v) => v.key(VIRTUAL_KEY(wparam.0 as u16), &f.config),
                        View::Emoji(v) => v.key(VIRTUAL_KEY(wparam.0 as u16), &f.config),
                        View::Box(v) => {
                            v.key(VIRTUAL_KEY(wparam.0 as u16));
                            Act::None
                        }
                        View::Switcher(v) => {
                            v.key(VIRTUAL_KEY(wparam.0 as u16), &mut f.config);
                            Act::None
                        }
                    };
                    if matches!(act, Act::Close) {
                        f.close();
                    }
                    f.again();
                });
            }
            WM_CHAR => {
                with(hwnd, |f| {
                    if let Some(c) = crate::field::letter(wparam.0) {
                        match &mut f.view {
                            View::Clips(v) => v.typed(c),
                            View::Emoji(v) => v.typed(c),
                            View::Box(v) => v.typed(c),
                            View::Switcher(v) => {
                                v.typed(c);
                            }
                        }
                    }
                    f.again();
                });
            }
            WM_DPICHANGED => {
                let dpi = (wparam.0 & 0xffff) as u32;
                let scale = dpi.max(96) as f32 / 96.0;
                let r = *(lparam.0 as *const RECT);
                with(hwnd, |f| f.refit(scale, Some(r)));
            }
            WM_DISPLAYCHANGE => {
                with(hwnd, |f| f.refit(0.0, None));
            }
            WM_ERASEBKGND => return LRESULT(1),
            _ if crate::config::looks_anew(msg, wparam) => drop(with(hwnd, |f| { f.ui.still = !style::motion(); if f.shown && f.ui.set_night(style::dark()) { f.goes_by_its_ground(); f.again() } })),
            _ => return DefWindowProcW(hwnd, msg, wparam, lparam),
        }
    }
    LRESULT(0)
}

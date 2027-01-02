//! Pictures of the screen. The keys freeze it at once, on a thread of its own: nothing else that
//! this program is busy with holds it up. Then a part is chosen, by hand or by window, or its words.

mod page;
pub mod picture;

use crate::fileops;
use page::{Do, Hand, Mode, Page};
use render::{Device, Surface, style};
use std::cell::RefCell;
use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU8, AtomicUsize, Ordering::Relaxed};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::Instant;
use ui::{Rect, Ui, point};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Ole::{OleInitialize, OleUninitialize};
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows_core::{Result, w};

const READY: u32 = WM_APP + 1;
/// To a picture in its corner: a newer one takes its place.
const GO: u32 = WM_APP + 2;
const DUE: usize = 1;
/// While a mouse button is held that went down on another window: that one hears the mouse until it is let go of.
const HELD: usize = 2;
const LEFT: u32 = 0x02A3;

/// 1: Win+Shift+S is ours, 2: Print Screen too, 4: pictures are kept in the Screenshots folder.
static WANTS: AtomicU8 = AtomicU8::new(0);
/// The screen is frozen, and something is chosen from it.
static OPEN: AtomicBool = AtomicBool::new(false);
/// How many windows there are: a picture still in its corner is one, and the next may be chosen meanwhile.
static ALIVE: AtomicUsize = AtomicUsize::new(0);
/// The window whose picture stands in the corner.
static CARD: AtomicIsize = AtomicIsize::new(0);
/// The way it was used last.
static LAST: AtomicU8 = AtomicU8::new(0);

pub fn settings(c: &crate::config::Config) {
    WANTS.store(u8::from(c.snip) | u8::from(c.snip && c.print) << 1 | u8::from(c.shots) << 2, Relaxed);
}

pub fn wants_keys() -> bool {
    WANTS.load(Relaxed) & 1 != 0
}

pub fn wants_print() -> bool {
    WANTS.load(Relaxed) & 2 != 0
}

/// What is on the screen now is a picture of it: nothing to show in glass.
pub fn frozen() -> bool {
    OPEN.load(Relaxed)
}

/// The screen of this thread's window is live again: the next picture can be taken.
fn free() {
    if FROZE.replace(false) {
        OPEN.store(false, Relaxed);
        crate::window::look_again();
    }
}

/// Freezes the screen now. Called from the hook: it only starts the thread.
pub fn start() {
    if OPEN.swap(true, Relaxed) {
        return;
    }
    ALIVE.fetch_add(1, Relaxed);
    let made = std::thread::Builder::new().name("snip".into()).spawn(|| {
        FROZE.set(true);
        // SAFETY: OLE of this thread, balanced below.
        unsafe {
            let ole = OleInitialize(None).is_ok();
            let _ = run();
            WINDOW.with(|w| w.borrow_mut().take());
            free();
            fileops::finish();
            if ole {
                OleUninitialize();
            }
        }
        if let Ok(dev) = Device::new() {
            dev.trim();
        }
        ALIVE.fetch_sub(1, Relaxed);
    });
    if made.is_err() {
        ALIVE.fetch_sub(1, Relaxed);
        OPEN.store(false, Relaxed);
    }
}

/// The same from a program of its own, until it is done with.
pub fn alone() {
    settings(&crate::config::Config::load());
    start();
    while ALIVE.load(Relaxed) > 0 {
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
}

/// With MENISCUS_TIMES set: how long after the key each part was done.
fn lap(since: Instant, what: &str) {
    if std::env::var_os("MENISCUS_TIMES").is_some() {
        println!("{what} {:.1} ms", since.elapsed().as_secs_f32() * 1000.0);
    }
}

struct Window {
    hwnd: HWND,
    page: Page,
    surface: Surface,
    size: (u32, u32),
    screens: Vec<Rect>,
    last: Option<Instant>,
    todo: Vec<Do>,
    /// Where the picture was kept.
    file: Option<String>,
    /// It is not wanted: what is still being written goes as soon as it is there.
    thrown: Arc<Mutex<bool>>,
    front: HWND,
    /// The picture is in its corner, and the rest of the screen is free.
    landed: bool,
    active: bool,
    /// How often it still comes to the front again while such a button is held.
    tries: u8,
    send: Sender<Got>,
    get: Receiver<Got>,
}

enum Got {
    Words(crate::ocr::Read),
    File(String),
}

thread_local! {
    /// Whether it is this thread that froze the screen.
    static FROZE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    static WINDOW: RefCell<Option<Window>> = const { RefCell::new(None) };
}

fn with<R>(f: impl FnOnce(&mut Window) -> R) -> Option<R> {
    WINDOW.with(|w| w.try_borrow_mut().ok()?.as_mut().map(f))
}

/// The windows on the screen, the upper ones first, without their unseen frames.
fn windows_seen() -> Vec<RECT> {
    unsafe extern "system" fn each(h: HWND, to: LPARAM) -> windows_core::BOOL {
        // SAFETY: queries into sized locals; `to` is the list of the caller, which waits.
        unsafe {
            let out = &mut *(to.0 as *mut Vec<RECT>);
            let mut cloaked = 0u32;
            let _ = DwmGetWindowAttribute(h, DWMWA_CLOAKED, (&raw mut cloaked).cast(), 4);
            let through = GetWindowLongW(h, GWL_EXSTYLE) as u32 & WS_EX_TRANSPARENT.0 != 0;
            if !IsWindowVisible(h).as_bool() || IsIconic(h).as_bool() || cloaked != 0 || through || crate::photos::own(h).is_some_and(|c| matches!(c.as_str(), "meniscus.Dock" | "meniscus.Glass" | "meniscus.Desktop" | "meniscus.Snip")) {
                return true.into();
            }
            let mut r = RECT::default();
            if DwmGetWindowAttribute(h, DWMWA_EXTENDED_FRAME_BOUNDS, (&raw mut r).cast(), size_of::<RECT>() as u32).is_ok() && r.right - r.left > 24 && r.bottom - r.top > 24 {
                out.push(r);
            }
            true.into()
        }
    }
    let mut out: Vec<RECT> = Vec::new();
    // SAFETY: the list outlives the call.
    let _ = unsafe { EnumWindows(Some(each), LPARAM((&raw mut out) as isize)) };
    out
}

fn run() -> Result<()> {
    // SAFETY: one window of this thread, its class, and its message loop.
    unsafe {
        let since = Instant::now();
        let whole = RECT { left: GetSystemMetrics(SM_XVIRTUALSCREEN), top: GetSystemMetrics(SM_YVIRTUALSCREEN), ..Default::default() };
        let (w, h) = (GetSystemMetrics(SM_CXVIRTUALSCREEN).max(1), GetSystemMetrics(SM_CYVIRTUALSCREEN).max(1));
        let whole = RECT { right: whole.left + w, bottom: whole.top + h, ..whole };
        // Our glass is missing for as long as it looks behind itself: a frame or two.
        if crate::window::LOOKING.load(Relaxed) > 0 {
            while crate::window::LOOKING.load(Relaxed) > 0 && since.elapsed().as_millis() < 60 {
                std::thread::sleep(std::time::Duration::from_millis(1));
            }
            let _ = DwmFlush();
        }
        // Before anything else: this is the moment that was meant.
        let Some(shot) = render::glass::shoot(whole) else { return Ok(()) };
        lap(since, "frozen");
        let front = GetForegroundWindow();
        let seen = windows_seen();
        let (here, scale) = crate::float::monitor();
        let dips = |r: RECT| Rect::new((r.left - whole.left) as f32 / scale, (r.top - whole.top) as f32 / scale, (r.right - r.left) as f32 / scale, (r.bottom - r.top) as f32 / scale);
        let all = crate::window::monitors();
        let screens: Vec<(Rect, Rect)> = all.iter().map(|m| (dips(m.0), dips(m.1))).collect();
        let home = all.iter().position(|m| m.0 == here).unwrap_or(0);
        let dev = Device::new()?;
        let instance = GetModuleHandleW(None)?;
        let class = WNDCLASSW { lpfnWndProc: Some(proc), hInstance: instance.into(), lpszClassName: w!("meniscus.Snip"), ..Default::default() };
        RegisterClassW(&class);
        let ex = WS_EX_NOREDIRECTIONBITMAP | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_LAYERED;
        let hwnd = CreateWindowExW(ex, class.lpszClassName, w!("Screenshot"), WS_POPUP, whole.left, whole.top, w, h, None, None, Some(instance.into()), None)?;
        let size = (w as u32, h as u32);
        let made = (|| -> Result<_> {
            let surface = Surface::on(&dev, hwnd, size.0, size.1, 2)?;
            let mut ui = Ui::new(&dev, size, scale, style::dark())?;
            ui.still = !style::motion();
            let screen = ui.board.upload_solid(size.0, size.1, &shot)?;
            Ok((surface, ui, screen))
        })();
        // The graphics card has it now: 17 MB for two screens are not kept beside it.
        drop(shot);
        let (surface, ui, screen) = match made {
            Ok(m) => m,
            Err(e) => {
                let _ = DestroyWindow(hwnd);
                return Err(e);
            }
        };
        let mode = [Mode::Area, Mode::Free, Mode::Window, Mode::Screen][usize::from(LAST.load(Relaxed)).min(3)];
        let page = Page::new(ui, screen, screens.clone(), seen.into_iter().map(dips).collect(), home, mode);
        let px_of = |r: Rect| Rect::new(r.x * scale, r.y * scale, r.w * scale, r.h * scale);
        let (send, get) = channel();
        WINDOW.with(|slot| {
            *slot.borrow_mut() = Some(Window {
                hwnd,
                page,
                surface,
                size,
                screens: screens.iter().map(|s| px_of(s.0)).collect(),
                last: None,
                todo: Vec::new(),
                file: None,
                thrown: Default::default(),
                front,
                landed: false,
                active: false,
                tries: if button_held() { 5 } else { 0 },
                send,
                get,
            });
        });
        // Its first picture is the screen as it is: nothing flickers when it comes.
        with(Window::draw);
        let _ = ShowWindow(hwnd, SW_SHOWNA);
        lap(since, "shown");
        crate::window::front_us(hwnd);
        if button_held() {
            SetTimer(Some(hwnd), HELD, 10, None);
        }
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
    Ok(())
}

/// Whether one of the two buttons of the mouse is down now.
fn button_held() -> bool {
    // SAFETY: plain queries.
    unsafe { [VK_LBUTTON, VK_RBUTTON].iter().any(|b| GetAsyncKeyState(b.0.into()) < 0) }
}

impl Window {
    /// The pointer, as nobody tells about it: see [`HELD`]. False once the button is up.
    fn follow(&mut self) -> bool {
        let mut p = POINT::default();
        // SAFETY: queries about the pointer and our own window.
        if unsafe { GetCursorPos(&mut p).is_ok() && ScreenToClient(self.hwnd, &mut p).as_bool() } {
            self.at((p.x as f32, p.y as f32), None);
            self.cursor();
        }
        let held = button_held() && self.page.choosing();
        if !held {
            self.tries = 0;
        }
        held
    }

    fn again(&self) {
        // SAFETY: our own window.
        let _ = unsafe { InvalidateRect(Some(self.hwnd), None, false) };
    }

    fn draw(&mut self) {
        let now = Instant::now();
        let dt = self.last.map_or(1.0 / 120.0, |t| (now - t).as_secs_f32());
        let (moving, act) = self.page.frame(dt).unwrap_or_default();
        let _ = self.page.ui.board.show(&self.surface);
        self.last = moving.then_some(now);
        crate::lean::drew(moving);
        if moving {
            self.again();
        }
        self.todo.extend(act);
        if !self.landed && self.page.landed() {
            self.landed = true;
            self.step_back();
            crate::lean::soon();
            self.through(false);
        }
        // SAFETY: a timer of our own window.
        unsafe {
            if let Some(due) = self.page.due() {
                SetTimer(Some(self.hwnd), DUE, due.as_millis() as u32 + 20, None);
            }
        }
    }

    /// While the picture flies, clicks reach what lies under this window.
    fn through(&self, on: bool) {
        // SAFETY: plain values of our own window.
        unsafe {
            let was = GetWindowLongW(self.hwnd, GWL_EXSTYLE) as u32;
            let now = if on { was | WS_EX_TRANSPARENT.0 } else { was & !WS_EX_TRANSPARENT.0 };
            SetWindowLongW(self.hwnd, GWL_EXSTYLE, now as i32);
        }
    }

    /// The live screen is back, and only the small picture is left of all this.
    fn step_back(&mut self) {
        let r = self.page.stands();
        let s = self.page.ui.board.scale;
        let px = |v: f32| (v * s) as i32;
        // SAFETY: our own window; the region belongs to it once it is set.
        unsafe {
            let region = CreateRectRgn(px(r.x), px(r.y), px(r.right()), px(r.bottom()));
            if SetWindowRgn(self.hwnd, Some(region), false) == 0 {
                let _ = DeleteObject(region.into());
            }
        }
    }

    fn pointer(&mut self, lparam: LPARAM, down: Option<bool>) {
        let at = |v: isize| f32::from(v as i16);
        self.at((at(lparam.0), at(lparam.0 >> 16)), down);
    }

    fn at(&mut self, (x, y): (f32, f32), down: Option<bool>) {
        let scale = self.page.ui.board.scale;
        let to = Some(point(x / scale, y / scale));
        let p = &mut self.page.ui.pointer;
        if down.is_none() && p.at == to {
            return;
        }
        p.at = to;
        if let Some(down) = down {
            p.down = down;
            if down { p.pressed = true } else { p.released = true }
        }
        self.again();
    }

    fn cursor(&self) {
        // SAFETY: a cursor of Windows' own.
        let own = |which| unsafe { LoadCursorW(None, which).ok() };
        let which = match self.page.hand() {
            Hand::Arrow => own(IDC_ARROW),
            Hand::Cross => crate::cross::hair(self.page.ui.board.scale),
            Hand::Beam => own(IDC_IBEAM),
        };
        // SAFETY: one of those, which stay.
        unsafe { SetCursor(which) };
    }

    fn take(&mut self, r: Rect, path: &[ui::Point]) {
        LAST.store([Mode::Area, Mode::Free, Mode::Window, Mode::Screen].iter().position(|m| *m == self.page.mode).unwrap_or(0) as u8, Relaxed);
        let s = self.page.ui.board.scale;
        let path: Vec<(f32, f32)> = path.iter().map(|p| (p.x * s, p.y * s)).collect();
        let cut = picture::Picture::cut(self.size, (r.x * s, r.y * s, r.w * s, r.h * s), &path, |part| self.page.pixels(part));
        let Some(cut) = cut else { return };
        if let Ok(shown) = self.page.ui.board.upload(cut.w, cut.h, &cut.premultiplied()) {
            self.page.taken(shown, r);
        }
        let (send, to, thrown) = (self.send.clone(), self.hwnd.0 as isize, self.thrown.clone());
        let keep = WANTS.load(Relaxed) & 4 != 0;
        std::thread::spawn(move || {
            if let Some(file) = cut.hand_out(keep) {
                let thrown = thrown.lock().unwrap_or_else(|e| e.into_inner());
                if *thrown {
                    throw(file);
                } else {
                    let _ = send.send(Got::File(file));
                    tell(to);
                }
            }
        });
    }
}

/// To the Recycle Bin.
fn throw(file: String) {
    fileops::run(fileops::File::Delete, vec![file]);
}

fn tell(to: isize) {
    // SAFETY: a post without pointers; the window may be gone.
    let _ = unsafe { PostMessageW(Some(HWND(to as _)), READY, WPARAM(0), LPARAM(0)) };
}

/// From here on it is on no picture of the screen, neither the next one nor those that our glass shows, and the next one
/// can be taken.
fn unseen(hwnd: HWND) {
    // SAFETY: a plain value of our own window.
    let _ = unsafe { SetWindowDisplayAffinity(hwnd, WDA_EXCLUDEFROMCAPTURE) };
    free();
}

/// What was taken is only a small picture now. The one before it goes.
fn leave_room(hwnd: HWND) {
    // SAFETY: a plain value of our own window, and a post to one that may be gone.
    unsafe {
        let last = CARD.swap(hwnd.0 as isize, Relaxed);
        if last != 0 {
            let _ = PostMessageW(Some(HWND(last as _)), GO, WPARAM(0), LPARAM(0));
        }
    }
    unseen(hwnd);
}

/// The window that was in front has the keys again.
fn give_back(hwnd: HWND) {
    let front = with(|w| std::mem::take(&mut w.front));
    // SAFETY: windows may be gone, then nothing happens.
    unsafe {
        if let Some(front) = front.filter(|f| !f.is_invalid())
            && GetForegroundWindow() == hwnd
        {
            let _ = SetForegroundWindow(front);
        }
    }
}

/// What a frame asked for, done with nothing borrowed.
fn settle(hwnd: HWND) {
    if with(|w| w.page.gone) == Some(true) {
        // SAFETY: our own window.
        let _ = unsafe { DestroyWindow(hwnd) };
        return;
    }
    for act in with(|w| std::mem::take(&mut w.todo)).unwrap_or_default() {
        match act {
            Do::Close => {
                with(|w| {
                    w.page.close();
                    w.through(true);
                    w.again();
                });
                unseen(hwnd);
                give_back(hwnd);
            }
            Do::Take(r, path) => {
                with(|w| w.take(r, &path));
                let away = with(|w| !w.page.choosing()) == Some(true);
                if away {
                    // From here on the screen is live, and clicks reach what lies under it.
                    with(|w| w.through(true));
                    leave_room(hwnd);
                    give_back(hwnd);
                    with(|w| w.again());
                }
            }
            Do::Words(text) => {
                let n = text.split_whitespace().count();
                fileops::say(&text);
                with(|w| {
                    w.page.said(if n == 1 { "Copied 1 word".into() } else { format!("Copied {n} words") });
                    w.again();
                });
                with(|w| w.through(true));
                leave_room(hwnd);
                give_back(hwnd);
            }
            Do::Read => {
                with(|w| {
                    let (size, screens, send, to) = (w.size, w.screens.clone(), w.send.clone(), w.hwnd.0 as isize);
                    let Some(px) = w.page.pixels((0, 0, size.0, size.1)) else { return };
                    std::thread::spawn(move || {
                        let _ = send.send(Got::Words(crate::ocr::screens(&px, size, &screens)));
                        tell(to);
                    });
                });
            }
            Do::Open => {
                if let Some(file) = with(|w| w.file.clone()).flatten() {
                    crate::viewer::edit(&file);
                }
            }
            Do::Show => {
                if let Some(file) = with(|w| w.file.clone()).flatten() {
                    crate::open::reveal(&file);
                }
            }
            Do::Delete => {
                with(|w| {
                    let mut thrown = w.thrown.lock().unwrap_or_else(|e| e.into_inner());
                    *thrown = true;
                    let new = w.get.try_iter().find_map(|g| if let Got::File(f) = g { Some(f) } else { None });
                    if let Some(file) = w.file.take().or(new) {
                        throw(file);
                    }
                });
            }
            Do::Drag => {
                if let Some(file) = with(|w| w.file.clone()).flatten() {
                    crate::files::drag(hwnd, &[file]);
                    with(|w| {
                        w.page.dropped();
                        w.again();
                    });
                }
            }
        }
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
                with(Window::draw);
                settle(hwnd);
            }
            WM_TIMER if wparam.0 == HELD => {
                // The window with the button may have come back to the front.
                let front = with(|w| {
                    let back = !w.active && w.tries > 0;
                    w.tries -= u8::from(back);
                    back
                });
                if front == Some(true) {
                    crate::window::front_us(hwnd);
                }
                if with(Window::follow) != Some(true) {
                    let _ = KillTimer(Some(hwnd), HELD);
                }
            }
            WM_TIMER => {
                let _ = KillTimer(Some(hwnd), wparam.0);
                with(|w| w.again());
            }
            READY => drop(with(|w| {
                while let Ok(got) = w.get.try_recv() {
                    match got {
                        Got::Words(r) => w.page.words(r),
                        Got::File(f) => w.file = Some(f),
                    }
                }
                w.again();
            })),
            WM_SETCURSOR => {
                with(|w| w.cursor());
                return LRESULT(1);
            }
            WM_MOUSEACTIVATE => {
                let live = with(|w| !w.page.choosing()) == Some(true);
                return LRESULT(if live { MA_NOACTIVATE } else { MA_ACTIVATE } as isize);
            }
            WM_ACTIVATE => {
                let on = wparam.0 as u32 & 0xffff != WA_INACTIVE;
                // Something else came to the front: what is frozen is no longer what the user sees.
                let left = with(|w| {
                    let left = w.active && !on && w.page.choosing() && w.tries == 0;
                    w.active = on;
                    left
                });
                if left == Some(true) {
                    let _ = DestroyWindow(hwnd);
                }
            }
            WM_MOUSEMOVE => {
                let mut track = TRACKMOUSEEVENT { cbSize: size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: hwnd, dwHoverTime: 0 };
                let _ = TrackMouseEvent(&mut track);
                with(|w| w.pointer(lparam, None));
            }
            LEFT => {
                with(|w| {
                    w.page.ui.pointer.at = None;
                    w.again();
                });
            }
            WM_LBUTTONDOWN => {
                SetCapture(hwnd);
                with(|w| w.pointer(lparam, Some(true)));
            }
            WM_LBUTTONUP => {
                let _ = ReleaseCapture();
                with(|w| w.pointer(lparam, Some(false)));
            }
            WM_RBUTTONUP => {
                with(|w| {
                    w.page.ui.pointer.menu = true;
                    w.again();
                });
            }
            WM_KEYDOWN => {
                let ctrl = crate::field::ctrl();
                with(|w| {
                    w.page.key(VIRTUAL_KEY(wparam.0 as u16), ctrl);
                    w.again();
                });
            }
            WM_DISPLAYCHANGE => drop(DestroyWindow(hwnd)),
            GO => drop(with(|w| {
                w.page.leave();
                w.again();
            })),
            WM_DESTROY => {
                let _ = CARD.compare_exchange(hwnd.0 as isize, 0, Relaxed, Relaxed);
                PostQuitMessage(0);
            }
            WM_ERASEBKGND => return LRESULT(1),
            _ => return DefWindowProcW(hwnd, msg, wparam, lparam),
        }
    }
    LRESULT(0)
}

/// Pictures of it over a made-up screen.
pub fn film(dev: &Device, dark: bool, (px, w, h): (Vec<u8>, u32, u32), save: &dyn Fn(&str, &Ui) -> Result<()>) -> Result<()> {
    const STEP: f32 = 1.0 / 60.0;
    let make = |mode| -> Result<Page> {
        let ui = Ui::new(dev, (w, h), 1.0, dark)?;
        let screen = ui.board.upload_solid(w, h, &px)?;
        let all = Rect::new(0.0, 0.0, w as f32, h as f32);
        let windows = vec![Rect::new(260.0, 180.0, 700.0, 420.0), Rect::new(80.0, 90.0, 900.0, 640.0)];
        Ok(Page::new(ui, screen, vec![(all, Rect { h: all.h - 70.0, ..all })], windows, 0, mode))
    };
    let run = |p: &mut Page, n: usize| -> Result<Vec<Do>> {
        let mut out = Vec::new();
        for _ in 0..n {
            out.extend(p.frame(STEP)?.1);
        }
        Ok(out)
    };
    let mut p = make(Mode::Area)?;
    for i in 0..5 {
        run(&mut p, 5)?;
        save(&format!("0-comes-{i}"), &p.ui)?;
    }
    run(&mut p, 60)?;
    p.film_to(point(300.0, 260.0), None);
    run(&mut p, 2)?;
    p.film_to(point(300.0, 260.0), Some(true));
    run(&mut p, 2)?;
    p.film_to(point(760.0, 520.0), None);
    run(&mut p, 6)?;
    save("1-gathers", &p.ui)?;
    run(&mut p, 24)?;
    save("1-area", &p.ui)?;
    // Given up, and drawn anew.
    p.key(VK_ESCAPE, false);
    for i in 0..4 {
        run(&mut p, 4)?;
        save(&format!("1-back-{i}"), &p.ui)?;
    }
    p.film_to(point(760.0, 520.0), Some(false));
    run(&mut p, 30)?;
    p.film_to(point(300.0, 260.0), Some(true));
    run(&mut p, 2)?;
    p.film_to(point(760.0, 520.0), None);
    run(&mut p, 30)?;
    p.film_to(point(760.0, 520.0), Some(false));
    let act = run(&mut p, 1)?;
    let Some(Do::Take(r, _)) = act.first() else { panic!("a frame that was drawn is taken") };
    assert_eq!((r.x, r.y, r.w, r.h), (300.0, 260.0, 460.0, 260.0));
    let cut = picture::Picture::cut((w, h), (r.x, r.y, r.w, r.h), &[], |b| p.pixels(b)).unwrap();
    assert!(cut.px.chunks_exact(4).zip(picture::part_of(&px, w, (r.x as u32, r.y as u32, cut.w, cut.h)).unwrap().chunks_exact(4)).all(|(a, b)| a[..3] == b[..3]), "what comes back from the card is what went there");
    let shown = p.ui.board.upload(cut.w, cut.h, &cut.premultiplied())?;
    p.taken(shown, *r);
    p.ui.pointer = Default::default();
    run(&mut p, 9)?;
    save("2-flies", &p.ui)?;
    run(&mut p, 90)?;
    save("3-stands", &p.ui)?;
    p.film_to(p.stands().center(), None);
    run(&mut p, 40)?;
    save("4-over", &p.ui)?;
    // Its bin throws it away, and does nothing else.
    let card = p.stands().grown(-26.0);
    let bin = point(card.right() - 57.0, card.y + 21.0);
    p.film_to(bin, None);
    run(&mut p, 50)?;
    save("4-bin", &p.ui)?;
    p.film_to(bin, Some(true));
    run(&mut p, 2)?;
    p.film_to(bin, Some(false));
    let act = run(&mut p, 2)?;
    assert!(matches!(act[..], [Do::Delete]), "only thrown away");
    for i in 0..12 {
        save(&format!("4-goes-{i:02}"), &p.ui)?;
        run(&mut p, 3)?;
    }
    run(&mut p, 30)?;
    assert!(p.gone);
    // The drop goes over to another way of taking it, and the bar goes as it came.
    let mut p = make(Mode::Area)?;
    run(&mut p, 90)?;
    let way = |i: usize| point(p.ui.board.bounds().center().x - 31.0 - 123.0 + 46.0 * i as f32 + 23.0, 45.0);
    let (to, away) = (way(2), point(200.0, 600.0));
    p.film_to(to, None);
    run(&mut p, 20)?;
    p.film_to(to, Some(true));
    run(&mut p, 2)?;
    p.film_to(to, Some(false));
    for i in 0..8 {
        run(&mut p, 3)?;
        save(&format!("4-way-{i}"), &p.ui)?;
    }
    assert!(p.mode == Mode::Window);
    p.film_to(away, None);
    run(&mut p, 40)?;
    p.key(VK_ESCAPE, false);
    assert!(matches!(run(&mut p, 1)?[..], [Do::Close]));
    p.close();
    for i in 0..8 {
        run(&mut p, 3)?;
        save(&format!("4-shut-{i}"), &p.ui)?;
    }
    run(&mut p, 60)?;
    assert!(p.gone);
    let mut p = make(Mode::Free)?;
    run(&mut p, 60)?;
    for i in 0..40 {
        let a = i as f32 * 0.155;
        p.film_to(point(600.0 + 210.0 * a.cos() + 24.0 * (a * 5.0).sin(), 420.0 + 150.0 * a.sin()), (i == 0).then_some(true));
        run(&mut p, 1)?;
    }
    save("5-free", &p.ui)?;
    let mut p = make(Mode::Window)?;
    p.film_to(point(500.0, 400.0), None);
    run(&mut p, 60)?;
    save("6-window", &p.ui)?;
    let mut p = make(Mode::Area)?;
    run(&mut p, 60)?;
    p.film_mode(Mode::Words);
    for i in 0..3 {
        run(&mut p, 5)?;
        save(&format!("6-words-{i}"), &p.ui)?;
    }
    run(&mut p, 25)?;
    p.words(crate::ocr::screens(&px, (w, h), &[Rect::new(0.0, 0.0, w as f32, h as f32)]));
    run(&mut p, 60)?;
    save("7-words", &p.ui)?;
    // Back to another way, and here again.
    p.film_mode(Mode::Area);
    for i in 0..12 {
        run(&mut p, 2)?;
        save(&format!("7-back-{i:02}"), &p.ui)?;
    }
    p.film_mode(Mode::Words);
    run(&mut p, 60)?;
    p.key(VK_A, true);
    run(&mut p, 60)?;
    save("8-all", &p.ui)?;
    p.key(VK_C, true);
    let act = run(&mut p, 1)?;
    let Some(Do::Words(text)) = act.first() else { panic!("words that are marked are copied") };
    println!("{} words read", text.split_whitespace().count());
    p.said("Copied 62 words".into());
    for i in 0..4 {
        save(&format!("8-said-{i}"), &p.ui)?;
        run(&mut p, 4)?;
    }
    run(&mut p, 24)?;
    save("9-said", &p.ui)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What a picture of two screens takes at each step. Run by hand: `cargo test … held_by_a_shot -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn held_by_a_shot() {
        let (w, h) = (3840u32, 1080u32);
        let mb = || crate::lean::holds() as f32 / 1048576.0;
        let px: Vec<u8> = (0..w * h).flat_map(|i| [(i % 251) as u8, (i / w) as u8, (i % 7) as u8, 0]).collect();
        let dev = Device::new().unwrap();
        let ui = Ui::new(&dev, (w, h), 1.0, true).unwrap();
        let start = mb();
        let screen = ui.board.upload_solid(w, h, &px).unwrap();
        println!("sent {:.1} MB more (the shot itself is 15.8)", mb() - start);
        drop(px);
        println!("shot let go: {:.1} MB", mb() - start);
        let all = Rect::new(0.0, 0.0, w as f32, h as f32);
        let mut page = Page::new(ui, screen, vec![(all, all)], Vec::new(), 0, Mode::Area);
        for _ in 0..60 {
            page.frame(1.0 / 60.0).unwrap();
        }
        println!("choosing: {:.1} MB", mb() - start);
        let r = Rect::new(200.0, 100.0, 1400.0, 800.0);
        let since = Instant::now();
        let cut = picture::Picture::cut((w, h), (r.x, r.y, r.w, r.h), &[], |b| page.pixels(b)).unwrap();
        println!("cut in {:.1} ms: {:.1} MB", since.elapsed().as_secs_f32() * 1000.0, mb() - start);
        let shown = page.ui.board.upload(cut.w, cut.h, &cut.premultiplied()).unwrap();
        page.taken(shown, r);
        drop(cut);
        for _ in 0..90 {
            page.frame(1.0 / 60.0).unwrap();
        }
        println!("in its corner: {:.1} MB", mb() - start);
        crate::lean::shed();
        for _ in 0..3 {
            page.frame(1.0 / 60.0).unwrap();
        }
        println!("after handing back: {:.1} MB", mb() - start);
    }
}

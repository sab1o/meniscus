//! Work on files that no window of ours shows, as that of the desktop and the dock: a card of glass
//! in the lower left corner once it takes a while, and one for what could not be done. One thread
//! with a window of its own, which sleeps until there is something to say.

use crate::config::Config;
use crate::files::folder::{Got, Post, READY};
use crate::fileops::Work;
use crate::job::{self, CARD, Job};
use render::glass::Canvas;
use render::{Device, Surface, style};
use std::cell::RefCell;
use std::sync::mpsc::{Receiver, channel};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Instant;
use ui::ink::faded;
use ui::{Rect, Side, Ui, Weight, id, point};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows_core::{Result, w};

/// Only what takes longer than this gets a card, in seconds.
const AFTER: f32 = 0.6;
/// Around the cards, for their shadows.
const EDGE: f32 = 24.0;
/// Room for a few of them.
const HIGH: f32 = 520.0;
/// What the second button adds to a card.
const BUTTON: f32 = 34.0;
const DUE: usize = 1;
const LEFT_IT: u32 = 0x02A3;

/// Tries once more what could not be done.
pub type Again = Box<dyn FnOnce() + Send>;

/// What could not be done, not yet on a card. The program does not end before it was read.
static WRONG: Mutex<Vec<(String, Work, Option<Again>)>> = Mutex::new(Vec::new());

/// Where work without a window of its own tells how far it is.
pub fn post() -> Post {
    static POST: OnceLock<Post> = OnceLock::new();
    POST.get_or_init(start).clone()
}

/// Says that something could not be done.
pub fn error(why: String) {
    failed(why, None);
}

/// The same, with a button that tries it once more.
pub fn failed(why: String, again: Option<Again>) {
    if let Ok(mut all) = WRONG.lock() {
        all.push((why, Work::new(), again));
    }
    let to = post().to;
    // SAFETY: a post without pointers to our own window.
    let _ = unsafe { PostMessageW(Some(HWND(to as _)), READY, WPARAM(0), LPARAM(0)) };
}

fn start() -> Post {
    let (send, got) = channel();
    let (made, window) = channel();
    let _ = std::thread::Builder::new().name("busy".into()).spawn(move || {
        // SAFETY: a window of this thread and its message loop, for as long as the program runs.
        unsafe {
            let hwnd = create().unwrap_or_default();
            let _ = made.send(hwnd.0 as isize);
            if hwnd.is_invalid() {
                return;
            }
            STATE.set(Some(State { got, jobs: Vec::new(), cards: Cards::default(), view: None, last: None }));
            let mut msg = MSG::default();
            while GetMessageW(&mut msg, None, 0, 0).as_bool() {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
    });
    Post { to: window.recv().unwrap_or(0), send }
}

/// The monitor at the origin: its work area and its scale.
fn main_screen() -> Option<(RECT, f32)> {
    crate::window::monitors().into_iter().find(|m| m.0.left <= 0 && m.0.top <= 0 && m.0.right > 0 && m.0.bottom > 0).map(|m| (m.1, m.2))
}

fn create() -> Result<HWND> {
    // SAFETY: a class and a window of this thread.
    unsafe {
        let instance = GetModuleHandleW(None)?;
        let class = WNDCLASSW { lpfnWndProc: Some(proc), hInstance: instance.into(), lpszClassName: w!("meniscus.Busy"), hCursor: LoadCursorW(None, IDC_ARROW)?, ..Default::default() };
        RegisterClassW(&class);
        let ex = WS_EX_NOREDIRECTIONBITMAP | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE;
        CreateWindowExW(ex, class.lpszClassName, w!("File work"), WS_POPUP, 0, 0, 8, 8, None, None, Some(instance.into()), None)
    }
}

/// The cards that could not be done.
#[derive(Default)]
struct Cards {
    /// Number, words, whether it was closed, what holds the program meanwhile, and the way to try again.
    wrong: Vec<(u64, String, bool, Option<Work>, Option<Again>)>,
    next: u64,
    /// Where all cards are now, for the window's outline.
    stand: Vec<Rect>,
}

impl Cards {
    fn add(&mut self, why: String, work: Option<Work>, again: Option<Again>) {
        self.next += 1;
        self.wrong.push((self.next, why, false, work, again));
    }

    /// One frame of all cards. True while another one is needed.
    fn frame(&mut self, ui: &mut Ui, jobs: &mut Vec<Arc<Job>>, under: Option<&Canvas>, dt: f32) -> Result<bool> {
        ui.advance(dt);
        let b = ui.board.bounds();
        if let Some(under) = under {
            ui.look(under, 0, [id("cards")]);
            ui.stand(id("cards"), Rect::new(EDGE, b.bottom() - EDGE - CARD.1, CARD.0, CARD.1));
        }
        ui.begin();
        let right = EDGE + CARD.0;
        let (mut stand, mut floor) = job::cards(ui, jobs, under, right, b.bottom() - EDGE, AFTER);
        let mut busy = false;
        self.wrong.retain(|(n, why, shut, _, again)| {
            let key = id(("wrong", *n));
            let seen = ui.spring_from(key, 0, 0.0, if *shut { 0.0 } else { 1.0 }, 0.28, 1.0).clamp(0.0, 1.0);
            if *shut && seen < 0.01 {
                return false;
            }
            let tall = ui.paint.tall(CARD.0 - 36.0, why, 13.0, Weight::Regular).min(90.0);
            let high = 52.0 + tall + if again.is_some() { BUTTON } else { 0.0 };
            let stands = ui.spring_from(key, 1, b.bottom() - floor, b.bottom() - floor, 0.3, 0.9);
            let r = Rect::new(right - CARD.0, b.bottom() - stands - high + 14.0 * (1.0 - seen), CARD.0, high);
            floor -= (high + 10.0) * seen;
            stand.push(r);
            job::glass(ui, under, r, seen);
            ui.paint.text(Rect::new(r.x + 18.0, r.y + 12.0, r.w - 66.0, 24.0), "That did not work", 15.0, Weight::Bold, Side::Left, faded(ui.ink.text, seen));
            ui.paint.lines(Rect::new(r.x + 18.0, r.y + 40.0, r.w - 36.0, tall + 1.0), why, 13.0, Weight::Regular, faded(ui.ink.text, 0.78 * seen));
            busy |= *shut;
            true
        });
        // Asked after they are drawn: the closed one goes with the next frame.
        for (n, why, shut, work, again) in &mut self.wrong {
            let key = id(("wrong", *n));
            let high = 52.0 + ui.paint.tall(CARD.0 - 36.0, why, 13.0, Weight::Regular).min(90.0) + if again.is_some() { BUTTON } else { 0.0 };
            let top = b.bottom() - ui.spring_now(key, 1) - high;
            let seen = ui.spring_now(key, 0).clamp(0.0, 1.0);
            let r = Rect::new(right - CARD.0, top, CARD.0, high);
            let pill = Rect::new(r.right() - 18.0 - 92.0, r.bottom() - 12.0 - 28.0, 92.0, 28.0);
            if again.is_some() && !*shut && seen > 0.9 && ui::controls::button(ui, key.with("again"), pill, "Try again", false) {
                if let Some(again) = again.take() {
                    again();
                }
                (*shut, *work, busy) = (true, None, true);
            }
            if job::close(ui, key.with("close"), r, seen, "Close") {
                *shut = true;
                *work = None;
                busy = true;
            }
        }
        self.stand = stand.iter().map(|r| r.grown(EDGE)).collect();
        ui.show_hint();
        Ok(ui.end()? || busy)
    }
}

struct View {
    ui: Ui,
    surface: Surface,
    under: Option<Canvas>,
    region: Vec<RECT>,
}

struct State {
    got: Receiver<Got>,
    jobs: Vec<Arc<Job>>,
    cards: Cards,
    view: Option<View>,
    last: Option<Instant>,
}

thread_local! {
    static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
}

fn with<R>(f: impl FnOnce(&mut State) -> R) -> Option<R> {
    STATE.with(|s| s.try_borrow_mut().ok()?.as_mut().map(f))
}

impl View {
    fn new(hwnd: HWND) -> Result<Self> {
        let Some((work, scale)) = main_screen() else { return Err(E_FAIL.into()) };
        let px = |v: f32| (v * scale).round() as i32;
        let area = RECT { left: work.left, top: (work.bottom - px(HIGH)).max(work.top), right: work.left + px(CARD.0 + 2.0 * EDGE), bottom: work.bottom };
        let (w, h) = ((area.right - area.left) as u32, (area.bottom - area.top) as u32);
        Config::load();
        let dev = Device::new()?;
        // SAFETY: our own window, which shows nothing until it has drawn.
        unsafe {
            let none = CreateRectRgn(0, 0, 0, 0);
            if !none.is_invalid() && SetWindowRgn(hwnd, Some(none), false) == 0 {
                let _ = DeleteObject(none.into());
            }
            SetWindowPos(hwnd, Some(HWND_TOPMOST), area.left, area.top, w as i32, h as i32, SWP_NOACTIVATE)?;
        }
        let under = Canvas::of_screen(&dev, area).ok();
        let surface = Surface::on(&dev, hwnd, w, h, 2)?;
        let mut ui = Ui::new(&dev, (w, h), scale, style::dark())?;
        ui.still = !style::motion();
        // SAFETY: our own window.
        let _ = unsafe { ShowWindow(hwnd, SW_SHOWNA) };
        Ok(Self { ui, surface, under, region: Vec::new() })
    }

    /// Only the cards are window: a click beside them is one on what lies there.
    fn outline(&mut self, hwnd: HWND, stand: &[Rect]) {
        let s = self.ui.board.scale;
        let now: Vec<RECT> = stand.iter().map(|r| RECT { left: (r.x * s) as i32, top: (r.y * s) as i32, right: (r.right() * s) as i32, bottom: (r.bottom() * s) as i32 }).collect();
        if now == self.region {
            return;
        }
        // SAFETY: regions made here; the whole belongs to the window once it is set.
        unsafe {
            let whole = CreateRectRgn(0, 0, 0, 0);
            for r in &now {
                let one = CreateRectRgnIndirect(r);
                CombineRgn(Some(whole), Some(whole), Some(one), RGN_OR);
                let _ = DeleteObject(one.into());
            }
            if SetWindowRgn(hwnd, Some(whole), false) == 0 {
                let _ = DeleteObject(whole.into());
            }
        }
        self.region = now;
    }
}

impl State {
    fn take(&mut self) {
        for got in self.got.try_iter() {
            match got {
                Got::Job(j) => self.jobs.push(j),
                Got::Failed(why) => self.cards.add(why, Some(Work::new()), None),
                Got::Packed(Err(why)) if !why.is_empty() => self.cards.add(why.into(), Some(Work::new()), None),
                _ => {}
            }
        }
        for (why, work, again) in WRONG.lock().map(|mut w| std::mem::take(&mut *w)).unwrap_or_default() {
            self.cards.add(why, Some(work), again);
        }
    }

    /// Shows the window when there is something to see, else waits for the youngest to be old enough.
    fn look(&mut self, hwnd: HWND) {
        self.take();
        if self.view.is_none() {
            self.jobs.retain(|j| !j.is_gone());
            let oldest = self.jobs.iter().map(|j| j.seconds()).fold(-1.0, f32::max);
            if self.cards.wrong.is_empty() && oldest <= AFTER {
                if oldest >= 0.0 {
                    // SAFETY: a timer of our own window.
                    unsafe { SetTimer(Some(hwnd), DUE, ((AFTER - oldest) * 1000.0) as u32 + 16, None) };
                }
                return;
            }
            self.view = View::new(hwnd).ok();
            self.last = None;
        }
        // SAFETY: our own window.
        let _ = unsafe { InvalidateRect(Some(hwnd), None, false) };
    }

    fn draw(&mut self, hwnd: HWND) {
        let Some(view) = &mut self.view else { return };
        let now = Instant::now();
        let dt = self.last.map_or(1.0 / 120.0, |t| (now - t).as_secs_f32());
        let moving = self.cards.frame(&mut view.ui, &mut self.jobs, view.under.as_ref(), dt).unwrap_or(false);
        view.outline(hwnd, &self.cards.stand);
        let _ = view.ui.board.show(&view.surface);
        self.last = moving.then_some(now);
        if moving {
            // SAFETY: our own window.
            let _ = unsafe { InvalidateRect(Some(hwnd), None, false) };
        } else if self.cards.stand.is_empty() {
            // SAFETY: our own window.
            let _ = unsafe { ShowWindow(hwnd, SW_HIDE) };
            if let Some(gone) = self.view.take() {
                let dev = gone.ui.board.device().clone();
                drop(gone);
                dev.trim();
            }
            // A job that began meanwhile gets its turn.
            self.look(hwnd);
        }
    }

    fn pointer(&mut self, hwnd: HWND, lparam: LPARAM, down: Option<bool>) {
        let Some(view) = &mut self.view else { return };
        let scale = view.ui.board.scale;
        let at = |v: isize| f32::from(v as i16) / scale;
        let p = &mut view.ui.pointer;
        p.at = Some(point(at(lparam.0), at(lparam.0 >> 16)));
        if let Some(down) = down {
            p.down = down;
            if down { p.pressed = true } else { p.released = true }
        }
        // SAFETY: our own window.
        let _ = unsafe { InvalidateRect(Some(hwnd), None, false) };
    }
}

extern "system" fn proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    // SAFETY: the usual calls of a window procedure on its own window.
    unsafe {
        match msg {
            READY => drop(with(|s| s.look(hwnd))),
            WM_TIMER => {
                let _ = KillTimer(Some(hwnd), wparam.0);
                with(|s| s.look(hwnd));
            }
            WM_PAINT => {
                let mut ps = PAINTSTRUCT::default();
                BeginPaint(hwnd, &mut ps);
                let _ = EndPaint(hwnd, &ps);
                with(|s| s.draw(hwnd));
            }
            WM_MOUSEACTIVATE => return LRESULT(MA_NOACTIVATE as isize),
            WM_MOUSEMOVE => {
                let mut track = TRACKMOUSEEVENT { cbSize: size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: hwnd, dwHoverTime: 0 };
                let _ = TrackMouseEvent(&mut track);
                with(|s| s.pointer(hwnd, lparam, None));
            }
            LEFT_IT => {
                with(|s| {
                    if let Some(v) = &mut s.view {
                        v.ui.pointer.at = None;
                    }
                    let _ = InvalidateRect(Some(hwnd), None, false);
                });
            }
            WM_LBUTTONDOWN => {
                SetCapture(hwnd);
                with(|s| s.pointer(hwnd, lparam, Some(true)));
            }
            WM_LBUTTONUP => {
                let _ = ReleaseCapture();
                with(|s| s.pointer(hwnd, lparam, Some(false)));
            }
            WM_ERASEBKGND => return LRESULT(1),
            _ if crate::config::looks_anew(msg, wparam) => drop(with(|s| s.view.as_mut().is_some_and(|v| { v.ui.still = !style::motion(); v.ui.set_night(style::dark()) }).then(|| s.look(hwnd)))),
            _ => return DefWindowProcW(hwnd, msg, wparam, lparam),
        }
    }
    LRESULT(0)
}

/// Pictures of a job and of what could not be done, over a made-up screen.
pub fn film(dev: &Device, dark: bool, px: &[u8], (w, h): (u32, u32), save: &dyn Fn(&str, &Ui) -> Result<()>) -> Result<()> {
    let mut ui = Ui::new(dev, (w, h), 1.0, dark)?;
    let under = Canvas::of_pixels(dev, w, h, px)?;
    let (send, _got) = channel();
    let post = Post { to: 0, send };
    let running = Job::start("Copying Holiday pictures".into(), &post);
    running.0.can_pause();
    running.0.set(412 << 20, 1 << 30);
    let other = Job::start("Uninstalling Notes".into(), &post);
    other.0.cannot_end();
    let mut jobs = vec![running.0.clone(), other.0.clone()];
    let mut cards = Cards::default();
    cards.add("\u{201c}Budget 2026.xlsx\u{201d} is in use by another program.".into(), None, Some(Box::new(|| {})));
    // Long enough for the job to be due.
    std::thread::sleep(std::time::Duration::from_millis(1600));
    for _ in 0..90 {
        cards.frame(&mut ui, &mut jobs, Some(&under), 1.0 / 60.0)?;
    }
    save("w-0-cards", &ui)?;
    // The cross of the upper one: only its card goes.
    ui.pointer.at = Some(point(EDGE + CARD.0 - 24.0, h as f32 - EDGE - CARD.1 - 10.0 - CARD.1 + 24.0));
    for n in 0..70 {
        (ui.pointer.pressed, ui.pointer.down, ui.pointer.released) = (n == 5, n == 5, n == 6);
        cards.frame(&mut ui, &mut jobs, Some(&under), 1.0 / 60.0)?;
    }
    println!("cards left: {}, it goes on: {}", jobs.len(), !other.0.is_over() && !other.0.ended());
    save("w-1-hidden", &ui)
}

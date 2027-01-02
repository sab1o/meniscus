//! Our own task manager: what runs, how busy the PC is, and what starts at sign-in. A thread of its
//! own reads once a second, and not at all while the window is minimised or covered.

mod admin;
mod gpu;
mod hardware;
mod inspect;
mod meter;
mod page;

mod perf;
mod procs;
mod quit;
mod services;
mod startup;
mod users;

use crate::config::{self, Config};
use crate::field::held;
use crate::fileops::{self, File};
use crate::menus;
use admin::Admin;
pub use admin::serve;
pub use services::{starts_as, starts_so};
pub use page::{COLS, COLUMNS_SHOWN, Options, PROC_COLUMNS_COUNT, PROC_COLUMNS_DEFAULT, ProcLayout, default_proc_order};
pub use page::{SPEEDS, TABS};
use page::{Do, Page, Tab};
use perf::Perf;
use procs::{Known, Proc, Windows};
use render::style;
use render::{Device, Surface};
use std::cell::RefCell;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::time::{Duration, Instant};
use ui::ink::Ink;
use ui::{Rect, point};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::{DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS, DwmGetWindowAttribute};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows_core::{BOOL, Result, w};

const MIN: (f32, f32) = (940.0, 560.0);
/// The small window.
const MINI: (f32, f32) = (300.0, 170.0);
const WM_MOUSELEAVE: u32 = 0x02A3;
const READ: u32 = WM_APP + 1;
const CARET: usize = 1;
const SAID: usize = 2;
/// Nothing was drawn for a while.
const QUIET: usize = 3;
const EVERY: Duration = Duration::from_secs(1);
/// Sooner than this after one reading, another would say little.
const SOON: Duration = Duration::from_millis(250);

/// Changes what belongs to the whole PC, as `tidy` knows it, or all of it back. Windows asks the user first.
pub fn tidy(what: Option<Vec<(usize, bool)>>) -> bool {
    admin::elevated(&what.map_or(Admin::Back, Admin::Tidy)).is_ok()
}

/// Opens the task manager, or brings the one that is open forward.
pub fn open() {
    if !front() {
        crate::files::standby::opens(&["--tasks"]);
    }
}

/// "Task Manager" in a menu: ours, or Windows' own where that was chosen.
pub fn manager() {
    if Config::load().tasks { open() } else { crate::open::start(&crate::open::Start::Path("taskmgr".into())) }
}

fn front() -> bool {
    // SAFETY: a lookup by class, then plain calls on that window.
    unsafe {
        let Ok(open) = FindWindowW(w!("meniscus.Tasks"), None) else { return false };
        if IsIconic(open).as_bool() {
            let _ = ShowWindowAsync(open, SW_RESTORE);
        }
        crate::window::front_us(open);
    }
    true
}

// ---- reading

enum Ask {
    Now,
    Page(Tab),
    /// How long between readings, none while paused; and whether the tray shows a meter.
    Rate(Option<Duration>, bool),
    Startup,
    /// Optional Processes columns currently visible, so costly fields are only read when shown.
    Columns(u32),
}

enum Got {
    Read(Vec<Proc>, Perf),
    Said(String),

    /// Names and icons were read.
    Faces,
    Services(Vec<services::Service>),
    Sessions(Vec<users::Session>),
    /// What Browse found.
    Picked(Option<String>),
    /// Something was done: how it went.
    Done(std::result::Result<(), &'static str>, Admin),
    Startup(Vec<startup::Entry>),
}

/// The windows programs have on the taskbar, and which of them no longer answer.
fn windowed() -> Windows {
    fn pid(h: HWND) -> u32 {
        let mut pid = 0;
        // SAFETY: a query of a window that may be gone.
        unsafe { GetWindowThreadProcessId(h, Some(&mut pid)) };
        pid
    }
    fn class(h: HWND) -> String {
        let mut b = [0u16; 64];
        // SAFETY: a query into a local buffer.
        let n = unsafe { GetClassNameW(h, &mut b) }.max(0) as usize;
        String::from_utf16_lossy(&b[..n])
    }
    /// A Store app stands in a frame of Windows: the process inside is the app.
    unsafe extern "system" fn inside(h: HWND, to: LPARAM) -> BOOL {
        // SAFETY: `to` points to the frame's pid and the one found.
        let found = unsafe { &mut *(to.0 as *mut (u32, u32)) };
        let p = pid(h);
        if p != found.0 {
            found.1 = p;
        }
        (found.1 == 0).into()
    }
    unsafe extern "system" fn each(h: HWND, to: LPARAM) -> BOOL {
        // SAFETY: queries of a window that may be gone; `to` is what the caller gathers into.
        unsafe {
            let plain = IsWindowVisible(h).as_bool()
                && GetWindow(h, GW_OWNER).is_err()
                && GetWindowLongPtrW(h, GWL_EXSTYLE) as u32 & WS_EX_TOOLWINDOW.0 == 0
                && GetWindowTextLengthW(h) > 0
                && !shelldata::items::is_cloaked(h)
                && class(h) != "Progman";
            if plain {
                let all = &mut *(to.0 as *mut Windows);
                let mut of = pid(h);
                if class(h) == "ApplicationFrameWindow" {
                    let mut found = (of, 0u32);
                    let _ = EnumChildWindows(Some(h), Some(inside), LPARAM((&raw mut found) as isize));
                    if found.1 != 0 {
                        of = found.1;
                    }
                }
                all.of.entry(of).or_default().push(h.0 as isize);
                if IsHungAppWindow(h).as_bool() {
                    all.hung.insert(of);
                }
            }
        }
        true.into()
    }
    let mut all = Windows::default();
    // SAFETY: the callback gets what outlives the call.
    let _ = unsafe { EnumWindows(Some(each), LPARAM((&raw mut all) as isize)) };
    all
}

/// Nothing of the window can be seen: other windows lie over all of it, or it is on another desktop.
fn covered(hwnd: HWND) -> bool {
    fn hidden(h: HWND) -> bool {
        let mut c = 0u32;
        // SAFETY: one DWORD into a local.
        unsafe { DwmGetWindowAttribute(h, DWMWA_CLOAKED, (&raw mut c).cast(), 4) }.is_ok() && c != 0
    }
    fn bounds(h: HWND) -> RECT {
        let mut r = RECT::default();
        // SAFETY: a RECT of the size told.
        unsafe {
            if DwmGetWindowAttribute(h, DWMWA_EXTENDED_FRAME_BOUNDS, (&raw mut r).cast(), size_of::<RECT>() as u32).is_err() {
                let _ = GetWindowRect(h, &mut r);
            }
        }
        r
    }
    if hidden(hwnd) {
        return true;
    }
    // SAFETY: queries of windows that may be gone, and regions of our own that are deleted.
    unsafe {
        let ours = bounds(hwnd);
        let left = CreateRectRgnIndirect(&ours);
        let other = CreateRectRgn(0, 0, 0, 0);
        let (mut at, mut covered) = (hwnd, false);
        for _ in 0..512 {
            let Ok(above) = GetWindow(at, GW_HWNDPREV) else { break };
            at = above;
            // One that may be seen through covers nothing.
            let through = GetWindowLongPtrW(above, GWL_EXSTYLE) as u32 & (WS_EX_LAYERED.0 | WS_EX_TRANSPARENT.0) != 0;
            if !IsWindowVisible(above).as_bool() || IsIconic(above).as_bool() || through || hidden(above) {
                continue;
            }
            // One that is cut to a shape covers only that: our own dock spans the whole screen otherwise.
            if GetWindowRgn(above, other) == RGN_ERROR {
                let r = bounds(above);
                let _ = SetRectRgn(other, r.left, r.top, r.right, r.bottom);
            } else {
                let mut r = RECT::default();
                let _ = GetWindowRect(above, &mut r);
                OffsetRgn(other, r.left, r.top);
            }
            if CombineRgn(Some(left), Some(left), Some(other), RGN_DIFF) == NULLREGION {
                covered = true;
                break;
            }
        }
        let _ = DeleteObject(left.into());
        let _ = DeleteObject(other.into());
        covered
    }
}

/// The thread that reads. It waits without a sound while the window is minimised.
fn reader(hwnd: isize, small: Arc<AtomicBool>, asks: Receiver<Ask>, got: Sender<Got>) {
    // SAFETY: COM of this thread, for as long as the program runs.
    let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
    let window = HWND(hwnd as _);
    let (mut sampler, mut perf) = (procs::Sampler::default(), Perf::default());
    let mut last: Option<Instant> = None;
    // Something was done: the next reading comes early.
    let mut hurry = false;
    let mut page = Tab::Processes;
    // Opened once the list is up: that takes a while.
    let mut cards: Option<Option<gpu::Gpu>> = None;
    let mut speed: Option<Option<hardware::Speed>> = None;
    // Kept across tab switches so reopening Services is instant.
    let mut listing: Option<services::Reader> = None;
    let mut warmed = false;
    let mut proc_cols = page::PROC_COLUMNS_DEFAULT;
    let (mut every, mut tray) = (Some(EVERY), false);
    let tell = |g| {
        let _ = got.send(g);
        // SAFETY: a post without pointers; the window may be gone.
        let _ = unsafe { PostMessageW(Some(window), READ, WPARAM(0), LPARAM(0)) };
    };
    loop {
        let rests = small.load(Relaxed);
        // The second reading comes soon: the first has nothing to compare with.
        let soon = hurry || last.is_some() && perf.cpu.0.is_empty();
        let wait = if soon { Some(SOON) } else { every };
        let due = last.is_none() || wait.is_some_and(|w| last.is_some_and(|l| l.elapsed() >= w));
        // The first is not held back by anything: the window is waiting for it.
        if !rests && due && (last.is_none() || !covered(window)) {
            hurry = false;
            let mut all = sampler.sample(&windowed());
            perf.read();
            if page == Tab::Performance {
                perf.details();
                let meter = speed.get_or_insert_with(hardware::Speed::open);
                perf.speed = meter.as_ref().and_then(hardware::Speed::read).unwrap_or(0.0);
            } else {
                speed = None;
            }
            if matches!(page, Tab::Processes | Tab::Performance)
                && let Some(Some(g)) = &mut cards
            {
                perf.cards = g.read_with(&mut all, page == Tab::Performance, page::want_gpu_engine(proc_cols), page::want_gpu_mem(proc_cols));
            }
            if page == Tab::Processes {
                if page::want_publisher(proc_cols) {
                    procs::publishers(&all);
                }
                if page::want_cmdline(proc_cols) {
                    procs::cmdlines(&all);
                }
            }
            if page == Tab::Details {
                procs::users(&all);
            }
            let warm_users = (!warmed && !perf.cpu.0.is_empty() && page != Tab::Details).then(|| all.iter().map(|p| (p.pid, p.known.clone())).collect::<Vec<_>>());
            last = Some(Instant::now());
            tell(Got::Read(all, perf.clone()));
            if page == Tab::Services {
                tell(Got::Services(listing.get_or_insert_default().read()));
            }
            if page == Tab::Users {
                tell(Got::Sessions(users::list()));
            }
            if sampler.faces() {
                tell(Got::Faces);
            }
            // Opened right after the first sample so the 250 ms reading already has GPU figures.
            if cards.is_none() {
                cards = Some(gpu::Gpu::open());
            }
            // Read every other tab ahead once so opening them is instant.
            if !warmed && !perf.cpu.0.is_empty() {
                warmed = true;
                warm_users.into_iter().flatten().for_each(|(pid, known)| known.whose(pid));
                if page != Tab::Services {
                    tell(Got::Services(listing.get_or_insert_default().read()));
                }
                if page != Tab::Users {
                    tell(Got::Sessions(users::list()));
                }
                tell(Got::Startup(startup::list()));
            }
        }
        // Minimised, only the tray's meter wants anything, and only the plain figures.
        if rests && tray && every.is_some_and(|w| last.is_none_or(|l| l.elapsed() >= w)) {
            perf.read();
            last = Some(Instant::now());
            tell(Got::Read(Vec::new(), perf.clone()));
        }
        let soon = hurry || last.is_some() && perf.cpu.0.is_empty();
        let wait = if soon { Some(SOON) } else { every };
        let next = match wait.filter(|_| !rests || tray) {
            None => asks.recv().map_err(|_| RecvTimeoutError::Disconnected),
            Some(wait) => {
                // Covered: looked at again a whole wait later. If overdue for the second sample, go now.
                let fallback = if soon && !covered(window) { Duration::ZERO } else { wait };
                asks.recv_timeout(last.map_or(wait, |l| wait.checked_sub(l.elapsed()).unwrap_or(fallback)))
            }
        };
        match next {
            Ok(Ask::Now) => hurry = true,
            Ok(Ask::Page(to)) => {
                (page, hurry) = (to, true);
                // Its own list at once; the figures come with the next reading.
                match page {
                    Tab::Services => tell(Got::Services(listing.get_or_insert_default().read())),
                    Tab::Users => tell(Got::Sessions(users::list())),
                    _ => {}
                }
            }
            Ok(Ask::Rate(to, meter)) => (every, tray) = (to, meter),
            Err(RecvTimeoutError::Timeout) => {}
            Ok(Ask::Startup) => tell(Got::Startup(startup::list())),
            Ok(Ask::Columns(mask)) => {
                proc_cols = mask;
                hurry = true;
            }
            Err(RecvTimeoutError::Disconnected) => break,
        }
    }
}

// ---- the window

struct Window {
    hwnd: HWND,
    page: Page,
    surface: Surface,
    forced: Option<bool>,
    last: Option<Instant>,
    todo: Vec<Do>,
    asks: Sender<Ask>,
    get: Receiver<Got>,
    /// Where the window stood before it became the small one.
    full: RECT,
    meter: Option<meter::Meter>,
    /// For what is done on a thread of its own to tell how it went.
    send: Sender<Got>,
    small: Arc<AtomicBool>,
}

thread_local! {
    static WINDOW: RefCell<Option<Window>> = const { RefCell::new(None) };
}

fn with<R>(f: impl FnOnce(&mut Window) -> R) -> Option<R> {
    WINDOW.with(|w| w.try_borrow_mut().ok()?.as_mut().map(f))
}

/// For measuring: with `MENISCUS_TIME` set, how long after the start something was there.
fn timed(what: &str) {
    if std::env::var_os("MENISCUS_TIME").is_some() {
        eprintln!("{what} {:.0} ms", shelldata::bench::ms_since_process_start());
    }
}

pub fn run(forced: Option<bool>, dev: Option<Device>) -> Result<()> {
    crate::lean::steady(true);
    // One is enough.
    if front() || crate::files::standby::hand(&["--tasks".into()]) {
        return Ok(());
    }
    // SAFETY: one window of this thread, its class, and its message loop.
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()?;
        let instance = GetModuleHandleW(None)?;
        let class = WNDCLASSW { lpfnWndProc: Some(proc), hInstance: instance.into(), lpszClassName: w!("meniscus.Tasks"), hCursor: LoadCursorW(None, IDC_ARROW)?, ..Default::default() };
        RegisterClassW(&class);
        let (m, scale) = crate::float::monitor();
        let (w, h) = (((1180.0 * scale) as i32).min(m.right - m.left), ((760.0 * scale) as i32).min(m.bottom - m.top));
        let (x, y) = (m.left + (m.right - m.left - w) / 2, m.top + (m.bottom - m.top - h) / 2);
        let hwnd = CreateWindowExW(WS_EX_NOREDIRECTIONBITMAP | WS_EX_LAYERED, class.lpszClassName, w!("Task Manager"), WS_OVERLAPPEDWINDOW, x, y, w, h, None, None, Some(instance.into()), None)?;
        let dark = forced.unwrap_or_else(style::dark);
        crate::frame::dress(hwnd, dark);
        let dev = dev.map_or_else(Device::new, Ok)?;
        let size = (w.max(1) as u32, h.max(1) as u32);
        let surface = crate::frame::surface(&dev, hwnd, size, dark)?;
        let config = Config::load();
        // Reading starts while the window is being made ready.
        let (asks, asked) = channel();
        let (send, get) = channel();
        let small = Arc::new(AtomicBool::new(false));
        let (to, rests, told) = (hwnd.0 as isize, small.clone(), send.clone());
        std::thread::spawn(move || reader(to, rests, asked, told));
        let mut page = Page::new(&dev, size, scale, dark)?;
        page.ui.still = !style::motion();
        (page.columns, page.widths, page.options) = (config.tasks_columns, config.tasks_widths, config.tasks_options);
        page.proc_layout = ProcLayout { mask: config.tasks_proc_cols, order: config.tasks_proc_order, widths: config.tasks_proc_widths };
        page.service_cols = config.tasks_service_cols;
        WINDOW.with(|slot| *slot.borrow_mut() = Some(Window { hwnd, page, surface, forced, last: None, todo: Vec::new(), asks, get, send, small, full: RECT::default(), meter: None }));
        let _ = SetWindowPos(hwnd, None, 0, 0, 0, 0, SWP_FRAMECHANGED | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER);
        with(|w| {
            let _ = w.asks.send(Ask::Columns(w.page.proc_layout.mask));
            w.apply();
            w.page.start_on();
        });
        with(Window::draw);
        settle(hwnd);
        crate::appear::open(hwnd);
        timed("window");
        let _ = SetForegroundWindow(hwnd);
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        WINDOW.with(|slot| slot.borrow_mut().take());
        fileops::finish();
    }
    Ok(())
}

impl Window {
    fn again(&self) {
        // SAFETY: our own window.
        let _ = unsafe { InvalidateRect(Some(self.hwnd), None, false) };
    }

    fn draw(&mut self) {
        // Minimised: nothing is drawn.
        if self.small.load(Relaxed) {
            self.last = None;
            return;
        }
        let now = Instant::now();
        let dt = self.last.map_or(1.0 / 120.0, |t| (now - t).as_secs_f32());
        let (moving, act) = self.page.frame(dt).unwrap_or_default();
        let _ = self.page.ui.board.show(&self.surface);
        if self.page.ui.menued.take() {
            menus::tell(self.hwnd);
        }
        self.last = moving.then_some(now);
        crate::lean::drew(moving);
        crate::blink::next(self.hwnd, CARET);
        if moving {
            self.again();
        } else {
            // SAFETY: a timer of our own window; each frame puts it off.
            unsafe { SetTimer(Some(self.hwnd), QUIET, 1500, None) };
        }
        self.todo.extend(act);
        // SAFETY: timers of our own window.
        unsafe {
            if let Some(due) = self.page.due() {
                SetTimer(Some(self.hwnd), SAID, (due * 1000.0) as u32 + 20, None);
            }
        }
        self.theme();
    }

    fn theme(&mut self) {
        let dark = self.forced.unwrap_or_else(style::dark);
        if self.page.ui.turn_to(Ink::page(dark)) {
            self.again();
        }
        crate::ground::lay(&self.page.ui);
        crate::frame::rim(&self.surface, self.hwnd, self.page.ui.dark());
        self.page.ui.still = !style::motion();
    }

    fn take(&mut self) {
        let (mut any, mut news) = (false, false);
        while let Ok(got) = self.get.try_recv() {
            any = true;
            // A list that says the same as a second ago costs no drawing.
            news |= match &got {
                Got::Read(..) => self.page.is_empty() || self.page.tells_figures(),
                Got::Services(all) => self.page.services.as_ref() != Some(all),
                _ => true,
            };
            match got {
                // A reading for the meter alone.
                Got::Read(all, perf) if all.is_empty() => self.page.perf = perf,
                Got::Read(all, perf) => {
                    if self.page.is_empty() {
                        timed("rows");
                    }
                    self.page.read(all, perf);
                }
                Got::Picked(Some(path)) => self.page.picked(&path),
                Got::Picked(None) => {}
                Got::Said(why) => self.page.say(&why),
                Got::Faces => {
                    timed("icons");
                }
                Got::Services(all) => self.page.services = Some(all),
                Got::Sessions(all) => self.page.sessions = Some(all),
                Got::Startup(entries) => self.page.listed(entries),
                Got::Done(done, what) => {
                    if matches!(what, Admin::Startup(..)) {
                        let _ = self.asks.send(Ask::Startup);
                    }
                    match done {
                        Err(procs::NEEDS_ADMIN) => self.page.needs(what),
                        Err(why) => self.page.say(why),
                        Ok(()) => {}
                    }
                }
            }
        }
        if any {
            self.show_meter();
        }
        if news {
            self.again();
        }
    }

    fn show_meter(&mut self) {
        if !self.page.options.tray {
            self.meter = None;
            return;
        }
        let p = &self.page.perf;
        let tip = format!("Task Manager\nProcessor {:.0}%\nMemory {:.0}%", p.cpu.last(), p.memory.last());
        let ink = if style::dark() { [255, 255, 255] } else { [30, 30, 30] };
        self.meter.get_or_insert_with(|| meter::Meter::new(self.hwnd)).show(p.cpu.last(), &tip, ink);
    }

    /// What the menu's choices mean for the window and for reading.
    fn apply(&mut self) {
        let o = self.page.options;
        let every = SPEEDS.get(o.speed).map_or(Some(EVERY), |s| s.1.map(Duration::from_millis));
        let _ = self.asks.send(Ask::Rate(every, o.tray));
        if !self.page.mini {
            // SAFETY: our own window, moved in nothing but how high it stands.
            let _ = unsafe { SetWindowPos(self.hwnd, Some(if o.top { HWND_TOPMOST } else { HWND_NOTOPMOST }), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE) };
        }
        self.show_meter();
    }

    fn pointer(&mut self, lparam: LPARAM, down: Option<bool>) {
        let scale = self.page.ui.board.scale;
        let at = |v: isize| f32::from(v as i16) / scale;
        let to = Some(point(self.page.ui.across(at(lparam.0)), at(lparam.0 >> 16)));
        let felt = down.is_some() || self.last.is_some() || self.page.ui.stirs(to);
        self.page.mods = (crate::field::ctrl(), held(VK_SHIFT));
        let p = &mut self.page.ui.pointer;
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

/// What a frame asked for, done with nothing borrowed.
fn settle(hwnd: HWND) {
    for act in with(|w| std::mem::take(&mut w.todo)).unwrap_or_default() {
        let command = match act {
            Do::Min => SC_MINIMIZE,
            // SAFETY: a plain query.
            Do::Max if unsafe { IsZoomed(hwnd) }.as_bool() => SC_RESTORE,
            Do::Max => SC_MAXIMIZE,
            Do::Close => {
                crate::frame::close(hwnd);
                continue;
            }
            Do::Act(what) => {
                does(hwnd, what, false);
                continue;
            }
            Do::Elevated(what) => {
                does(hwnd, what, true);
                continue;
            }
            Do::Reveal(path) => {
                crate::open::reveal(&path);
                continue;
            }
            Do::Copy(words) => {
                let _ = start::sources::copy_text(hwnd, &words);
                continue;
            }
            Do::Open(what) => {
                let _ = start::sources::shell_execute(what, None, None);
                continue;
            }
            Do::Raise(to) => {
                crate::open::raise(to);
                continue;
            }
            Do::Shrink(to) => {
                // SAFETY: asks a window, which may be gone, to minimise.
                let _ = unsafe { ShowWindowAsync(HWND(to as _), SW_MINIMIZE) };
                continue;
            }
            Do::Search(exe) => {
                let web = Config::load().web.checked_sub(1).and_then(|n| crate::find::WEB.get(n)).unwrap_or(&crate::find::WEB[0]);
                let _ = start::sources::shell_execute(&format!("{}{}", web.1, crate::find::escaped(&exe)), None, None);
                continue;
            }
            Do::About(path) => {
                fileops::run(File::Properties, vec![path]);
                continue;
            }
            Do::Columns(columns) => {
                let mut config = Config::load();
                config.tasks_columns = columns;
                let _ = config.save();
                continue;
            }
            Do::Widths(widths) => {
                let mut config = Config::load();
                config.tasks_widths = widths;
                let _ = config.save();
                continue;
            }
            Do::ProcLayout(layout) => {
                let mask = layout.mask;
                let mut config = Config::load();
                (config.tasks_proc_cols, config.tasks_proc_order, config.tasks_proc_widths) = (layout.mask, layout.order, layout.widths);
                let _ = config.save();
                with(|w| drop(w.asks.send(Ask::Columns(mask))));
                continue;
            }
            Do::ServiceCols(cols) => {
                let mut config = Config::load();
                config.tasks_service_cols = cols;
                let _ = config.save();
                continue;
            }
            Do::NewTask(from) => {
                with(|w| {
                    w.page.run_panel(crate::runline::History::load(), from);
                    w.again();
                });
                continue;
            }
            Do::Browse => {
                if let Some(send) = with(|w| w.send.clone()) {
                    let to = hwnd.0 as isize;
                    std::thread::spawn(move || {
                        let _ = send.send(Got::Picked(crate::runline::pick(HWND(to as _))));
                        post(to);
                    });
                }
                continue;
            }
            Do::Ran(line, admin, lines) => {
                crate::runline::History { lines }.save();
                if let Some(send) = with(|w| w.send.clone()) {
                    let to = hwnd.0 as isize;
                    std::thread::spawn(move || {
                        // SAFETY: COM for this short thread; what starts may come to the front.
                        unsafe {
                            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
                            let _ = AllowSetForegroundWindow(ASFW_ANY);
                        }
                        if let Err(why) = crate::runline::start(&line, admin) {
                            let _ = send.send(Got::Said(why.into()));
                            post(to);
                        }
                    });
                }
                continue;
            }
            Do::Settings => {
                crate::config::open_settings_at("Task Manager");
                continue;
            }
            Do::Mini(on) => {
                small_view(hwnd, on);
                continue;
            }
            Do::Options(options) => {
                let mut config = Config::load();
                config.tasks_options = options;
                let _ = config.save();
                config::tell();
                with(Window::apply);
                continue;
            }
            Do::Refresh => {
                with(|w| drop(w.asks.send(Ask::Now)));
                continue;
            }
            Do::Chain(to, name, all) => {
                aside(hwnd, move || inspect::wait_chain(to, &name, &all));
                continue;
            }
            Do::Dump(p) => {
                aside(hwnd, move || match inspect::documents().ok_or("Where your Documents are is not known.").and_then(|d| inspect::dump(&p, &d)) {
                    Ok(at) => format!("Saved to {}", at.display()),
                    Err(why) => why.into(),
                });
                continue;
            }
            Do::Page(tab) => {
                with(|w| {
                    let _ = w.asks.send(Ask::Page(tab));
                    if tab == Tab::Startup {
                        let _ = w.asks.send(Ask::Startup);
                    }
                });
                continue;
            }
            Do::Restart(all, path) => {
                let to = hwnd.0 as isize;
                std::thread::spawn(move || restart(&all, &path, to));
                continue;
            }
        };
        // SAFETY: a post to our own window.
        let _ = unsafe { PostMessageW(Some(hwnd), WM_SYSCOMMAND, WPARAM(command as usize), LPARAM(0)) };
    }
}

/// The window becomes the small one that stays on top, or itself again.
fn small_view(hwnd: HWND, on: bool) {
    let Some((was, full)) = with(|w| (w.page.mini, w.full)) else { return };
    if was == on {
        return;
    }
    let scale = with(|w| w.page.ui.board.scale).unwrap_or(1.0);
    let mut now = RECT::default();
    // SAFETY: our own window.
    unsafe {
        if on {
            if IsZoomed(hwnd).as_bool() {
                let _ = ShowWindow(hwnd, SW_RESTORE);
            }
            let _ = GetWindowRect(hwnd, &mut now);
        }
    }
    // Before the window moves: it asks how small it may be.
    with(|w| {
        w.page.mini = on;
        if on {
            w.full = now;
        }
    });
    // SAFETY: our own window; the monitor's work area into a local.
    unsafe {
        if on {
            let size = ((MINI.0 * scale) as i32, (MINI.1 * scale) as i32);
            let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
            let _ = GetMonitorInfoW(MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST), &mut info);
            let corner = (info.rcWork.right - size.0 - 16, info.rcWork.top + 16);
            // Where it last stood, if a screen is still there.
            let kept = Config::load().tasks_mini.filter(|p| !MonitorFromPoint(POINT { x: p[0] + 20, y: p[1] + 20 }, MONITOR_DEFAULTTONULL).is_invalid());
            let (x, y) = kept.map_or(corner, |p| (p[0], p[1]));
            let _ = SetWindowPos(hwnd, Some(HWND_TOPMOST), x, y, size.0, size.1, SWP_FRAMECHANGED);
        } else {
            keep_place(hwnd);
            let top = with(|w| w.page.options.top) == Some(true);
            let _ = SetWindowPos(hwnd, Some(if top { HWND_TOPMOST } else { HWND_NOTOPMOST }), full.left, full.top, full.right - full.left, full.bottom - full.top, SWP_FRAMECHANGED);
        }
    }
    with(|w| w.again());
}

/// Remembers where the small window stands.
fn keep_place(hwnd: HWND) {
    let mut r = RECT::default();
    // SAFETY: our own window.
    if unsafe { GetWindowRect(hwnd, &mut r) }.is_ok() {
        let mut config = Config::load();
        config.tasks_mini = Some([r.left, r.top]);
        let _ = config.save();
    }
}

/// Finds something out on a thread of its own, and says it.
fn aside(hwnd: HWND, find: impl FnOnce() -> String + Send + 'static) {
    let Some(send) = with(|w| w.send.clone()) else { return };
    let to = hwnd.0 as isize;
    std::thread::spawn(move || {
        // SAFETY: COM for this short thread.
        let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
        let _ = send.send(Got::Said(find()));
        post(to);
    });
}

/// Tells the window, from another thread, that something came.
fn post(to: isize) {
    // SAFETY: a post without pointers; the window may be gone.
    let _ = unsafe { PostMessageW(Some(HWND(to as _)), READ, WPARAM(0), LPARAM(0)) };
}

/// Does it on a thread of its own, since a service can take long, and tells how it went.
fn does(hwnd: HWND, what: Admin, elevated: bool) {
    let Some(send) = with(|w| w.send.clone()) else { return };
    let to = hwnd.0 as isize;
    std::thread::spawn(move || {
        // SAFETY: COM for this thread, for what the startup list and Windows' prompt need.
        let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
        let done = if elevated { admin::elevated(&what) } else { what.act() };
        let _ = send.send(Got::Done(done, what));
        post(to);
    });
}

/// Ends it and starts its program again. Windows' own shell mostly comes back by itself.
fn restart(all: &[Proc], path: &str, to: isize) {
    let failed = all.iter().filter_map(|p| procs::end(p).err()).next();
    if failed.is_none() {
        let shell = all.first().is_some_and(|p| procs::is_shell(&p.known));
        std::thread::sleep(if shell { Duration::from_secs(2) } else { Duration::from_millis(500) });
        let back = shell && procs::Sampler::default().sample(&Windows::default()).iter().any(|p| procs::is_shell(&p.known));
        if !back {
            crate::open::start(&crate::open::Start::Path(path.into()));
        }
    }
    // SAFETY: a post without pointers; the window may be gone.
    let _ = unsafe { PostMessageW(Some(HWND(to as _)), READ, WPARAM(0), LPARAM(0)) };
}

extern "system" fn proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if msg == config::changed() && msg != 0 {
        if !config::only_glass(wparam) {
            style::refresh();
            // The settings change what the menu here does too.
            let options = Config::load().tasks_options;
            with(|w| {
                if std::mem::replace(&mut w.page.options, options) != options {
                    w.apply();
                }
            });
        }
        with(|w| {
            w.theme();
            w.again();
        });
        return LRESULT(0);
    }
    if menus::dismiss(hwnd, msg, wparam, lparam) {
        with(|w| {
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
            // Two clicks on the small window: the whole one again.
            WM_NCLBUTTONDBLCLK if with(|w| w.page.mini) == Some(true) => {
                small_view(hwnd, false);
                return LRESULT(0);
            }
            WM_CLOSE if with(|w| w.page.mini) == Some(true) => {
                small_view(hwnd, false);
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
                if !IsZoomed(hwnd).as_bool()
                    && with(|w| w.page.mini) != Some(true)
                    && let Some(edge) = crate::files::edge(hwnd, p)
                {
                    return LRESULT(edge as isize);
                }
                let _ = ScreenToClient(hwnd, &mut p);
                let drags = with(|w| {
                    let s = w.page.ui.board.scale;
                    w.page.handle(point(w.page.ui.across(p.x as f32 / s), p.y as f32 / s))
                });
                return LRESULT(if drags == Some(true) { HTCAPTION } else { HTCLIENT } as isize);
            }
            WM_NCACTIVATE => {
                with(|w| w.surface.awake(wparam.0 != 0));
                return crate::frame::activate(hwnd, wparam);
            }
            WM_ACTIVATE => {
                with(|w| {
                    let _ = w.asks.send(Ask::Now);
                    if wparam.0 & 0xffff == WA_INACTIVE as usize {
                        w.page.left();
                        w.again();
                    }
                });
                return DefWindowProcW(hwnd, msg, wparam, lparam);
            }
            WM_GETMINMAXINFO => {
                let info = &mut *(lparam.0 as *mut MINMAXINFO);
                let s = GetDpiForWindow(hwnd).max(96) as f32 / 96.0;
                let min = if with(|w| w.page.mini) == Some(true) { MINI } else { MIN };
                info.ptMinTrackSize = POINT { x: (min.0 * s) as i32, y: (min.1 * s) as i32 };
            }
            WM_PAINT => {
                let mut ps = PAINTSTRUCT::default();
                BeginPaint(hwnd, &mut ps);
                let _ = EndPaint(hwnd, &ps);
                with(Window::draw);
                settle(hwnd);
            }
            WM_SIZE => {
                let small = wparam.0 == SIZE_MINIMIZED as usize;
                with(|w| {
                    let was = w.small.swap(small, Relaxed);
                    if small {
                        w.page.ui.rest();
                        return;
                    }
                    if was {
                        let _ = w.asks.send(Ask::Now);
                    }
                    let size = ((lparam.0 & 0xffff).max(1) as u32, (lparam.0 >> 16 & 0xffff).max(1) as u32);
                    let scale = GetDpiForWindow(hwnd).max(96) as f32 / 96.0;
                    w.page.maximized = wparam.0 == SIZE_MAXIMIZED as usize;
                    if w.surface.resize(size.0, size.1).and_then(|()| w.page.ui.board.resize(size, scale)).is_ok() {
                        w.draw();
                    }
                });
            }
            WM_DPICHANGED => {
                let r = &*(lparam.0 as *const RECT);
                let _ = SetWindowPos(hwnd, None, r.left, r.top, r.right - r.left, r.bottom - r.top, SWP_NOZORDER | SWP_NOACTIVATE);
            }
            WM_POWERBROADCAST if matches!(wparam.0 as u32, PBT_APMRESUMEAUTOMATIC | PBT_APMRESUMESUSPEND) => {
                with(|w| drop(w.asks.send(Ask::Now)));
            }
            WM_SETTINGCHANGE => {
                style::refresh();
                with(|w| {
                    w.theme();
                    w.again();
                });
            }
            READ => drop(with(Window::take)),
            WM_MOUSEMOVE => {
                let mut track = TRACKMOUSEEVENT { cbSize: size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: hwnd, dwHoverTime: 0 };
                let _ = TrackMouseEvent(&mut track);
                with(|w| w.pointer(lparam, None));
            }
            WM_MOUSELEAVE => {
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
                    w.pointer(lparam, None);
                    w.page.ui.pointer.menu = true;
                    w.again();
                });
            }
            // The edge of a column that can be dragged.
            WM_SETCURSOR if (lparam.0 as u16) == HTCLIENT as u16 && with(|w| w.page.edge) == Some(true) => {
                if let Ok(c) = LoadCursorW(None, IDC_SIZEWE) {
                    SetCursor(Some(c));
                }
                return LRESULT(1);
            }
            // A press on the tray's meter: the window comes forward.
            meter::MESSAGE if lparam.0 as u32 == WM_LBUTTONUP => {
                if IsIconic(hwnd).as_bool() {
                    let _ = ShowWindow(hwnd, SW_RESTORE);
                }
                let _ = SetForegroundWindow(hwnd);
            }
            WM_MOUSEWHEEL => {
                with(|w| {
                    w.page.wheel(f32::from((wparam.0 >> 16) as i16) / 120.0);
                    w.again();
                });
            }
            WM_KEYDOWN => {
                let k = VIRTUAL_KEY(wparam.0 as u16);
                let took = with(|w| {
                    let took = w.page.key(k, crate::field::ctrl(), held(VK_SHIFT));
                    w.again();
                    took
                });
                if took != Some(true) && (k == VK_ESCAPE || k.0 == u16::from(b'W') && crate::field::ctrl()) {
                    let _ = PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0));
                }
            }
            WM_CHAR => {
                with(|w| {
                    if let Some(c) = crate::field::letter(wparam.0) {
                        w.page.typed(c);
                    }
                    w.again();
                });
            }
            WM_TIMER if wparam.0 == QUIET => {
                let _ = KillTimer(Some(hwnd), QUIET);
                with(|w| {
                    if w.last.is_none() {
                        w.page.ui.rest();
                    }
                });
            }
            WM_TIMER if wparam.0 == SAID => {
                let _ = KillTimer(Some(hwnd), SAID);
                with(|w| w.again());
            }
            WM_TIMER if wparam.0 == CARET => {
                let _ = KillTimer(Some(hwnd), CARET);
                with(|w| {
                    w.again();
                });
            }
            WM_DESTROY => {
                with(|w| w.meter = None);
                PostQuitMessage(0);
            }
            WM_ERASEBKGND => return LRESULT(1),
            _ => return DefWindowProcW(hwnd, msg, wparam, lparam),
        }
    }
    LRESULT(0)
}

// ---- pictures

/// Made-up processes: never the user's own in a picture.
fn made_up() -> (Vec<Proc>, Perf) {
    let icon = |hue: [u8; 3]| {
        let mut bgra = vec![0u8; 32 * 32 * 4];
        for (i, p) in bgra.chunks_exact_mut(4).enumerate() {
            let (x, y) = ((i % 32) as f32 - 15.5, (i / 32) as f32 - 15.5);
            if x.abs().max(y.abs()) < 14.0 && x.hypot(y) < 17.5 {
                p.copy_from_slice(&[hue[0], hue[1], hue[2], 255]);
            }
        }
        Some(Arc::new(shelldata::Image { width: 32, height: 32, bgra }))
    };
    let mut all = Vec::new();
    let mut add = |pid: u32, parent: u32, name: &str, exe: &str, window: bool, cpu: f32, mb: f64, io: f32, colour: [u8; 3]| {
        let known = Arc::new(Known::of(exe, &format!(r"C:\Program Files\Sample\{exe}")));
        let _ = known.face.set((name.into(), icon(colour)));
        let session = 1;
        let gpu = Some(if window { cpu * 0.6 } else { 0.0 });
        all.push(Proc { parent, cpu, mem: (mb * 1048576.0) as u64, io, window, gpu, session, threads: 8 + pid % 23, handles: 90 + pid % 800, hung: exe == "mail.exe", ..Proc::made((pid, i64::from(pid)), known) });
    };
    add(100, 1, "Lantern Browser", "lantern.exe", true, 3.1, 412.0, 1.2e6, [220, 150, 60]);
    for i in 1..12 {
        add(100 + i, 100, "Lantern Browser", "lantern.exe", false, 0.4, 61.0 + f64::from(i) * 7.0, 2.0e4, [220, 150, 60]);
    }
    add(200, 1, "Studio", "studio.exe", true, 21.4, 1840.0, 6.5e6, [200, 90, 170]);
    add(201, 200, "Compiler", "compile.exe", false, 14.2, 655.0, 9.0e6, [140, 140, 140]);
    add(300, 1, "Atlas Mail", "mail.exe", true, 0.2, 188.0, 0.0, [90, 180, 90]);
    add(400, 1, "Paper Notes", "notes.exe", true, 0.0, 42.0, 0.0, [70, 190, 230]);
    add(500, 1, "Tempo Player", "tempo.exe", true, 1.6, 236.0, 3.0e5, [90, 90, 220]);
    let back = ["Cloud Sync", "Sound Service", "Update Helper", "Indexer", "Graphics Panel", "Printer Watch", "Input Host", "Telemetry Agent", "Backup Agent", "Game Overlay", "Clip Keeper", "Night Light", "Font Cache"];
    for (i, name) in back.iter().enumerate() {
        let n = i as u32;
        let exe = format!("{}.exe", name.to_lowercase().replace(' ', ""));
        add(600 + n * 4, 1, name, &exe, false, if i < 3 { 2.2 - i as f32 } else { 0.0 }, 96.0 - 6.0 * i as f64, if i == 0 { 8.0e5 } else { 0.0 }, [120 + n as u8 * 9, 120, 200 - n as u8 * 9]);
    }
    let mut perf = Perf { total: 32 << 30, used: 14 << 30, committed: 19 << 30, ..Default::default() };
    let wave = |seed: f32, base: f32, swing: f32| {
        let mut l = perf::Line::default();
        for i in 0..perf::LONG {
            let t = i as f32 * 0.21 + seed;
            l.push((base + swing * (t.sin() + 0.5 * (t * 2.7).sin())).max(1.0));
        }
        l
    };
    perf.cpu = wave(0.0, 34.0, 16.0);
    perf.kernel = wave(0.6, 11.0, 5.0);
    perf.cores = (0..16).map(|i| wave(i as f32 * 1.7, 30.0, 18.0)).collect();
    perf.memory = wave(2.0, 44.0, 1.5);
    perf.disks = vec![perf::Part { id: 0, name: "Disk 0".into(), line: wave(4.0, 12.0, 10.0), read: 4.2e6, out: 9.0e5, ..Default::default() }];
    perf.cards = vec![gpu::Card { name: "Sample graphics card".into(), busy: 27.0, used: 2 << 30, total: 8 << 30, line: wave(6.0, 26.0, 12.0), ..Default::default() }];
    perf.nets = vec![perf::Part { id: 1, name: "Ethernet".into(), line: wave(5.0, 9.0e5, 5.0e5), out: 9.0e4, ..Default::default() }];
    perf.cpu_is = hardware::Cpu { name: "Sample processor, 8 cores".into(), base_mhz: 3800, sockets: 1, cores: 8, cache: [640 << 10, 8 << 20, 32 << 20], virtualisation: true };
    perf.memory_is = hardware::Memory { used_slots: 2, slots: 4, speed: 6000, installed: (32 << 30) + (200 << 20) };
    perf.counts = perf::Counts { processes: 214, threads: 3120, handles: 98_400, cached: 9 << 30, limit: 37 << 30, paged: 900 << 20, nonpaged: 620 << 20 };
    (perf.speed, perf.up) = (118.0, 190_000);
    let d = &mut perf.disks[0];
    (d.name, d.response) = ("Disk 0 (C:)".into(), 0.4);
    d.drive = hardware::Drive { model: "Sample drive 2 TB".into(), kind: "SSD (NVMe)", size: 2 << 40, letters: "C:".into() };
    (d.read_line, d.out_line) = (wave(1.0, 3.0e6, 2.5e6), wave(3.0, 9.0e5, 6.0e5));
    let n = &mut perf.nets[0];
    (n.link, n.kind, n.device, n.out_line) = (2_500_000_000, "Ethernet", "Sample network adapter".into(), wave(7.0, 1.0e5, 6.0e4));
    n.addresses = vec!["192.0.2.14".into(), "2001:db8::a1b2".into()];
    let c = &mut perf.cards[0];
    (c.shared_used, c.shared_total, c.heat) = (300 << 20, 16 << 30, Some(46.0));
    c.engines = [("3D", 1.0), ("Copy", 2.0), ("Video Decode", 3.0), ("Video Encode", 4.0)].map(|(name, seed)| (name.to_string(), wave(seed, 20.0, 12.0))).to_vec();
    (all, perf)
}

/// Our own processes, made up as well: what each is there for is read from how it was started.
fn ours() -> Vec<Proc> {
    let path = std::env::current_exe().unwrap_or_default();
    let icon = crate::tray::sharp::of_exe(&path, 48).map(Arc::new);
    let made = |(name, exe, does, pid, cpu, mb): (&str, &str, &str, u32, f32, f64)| {
        let known = Arc::new(Known::of(exe, &path.to_string_lossy()));
        let _ = known.face.set((name.into(), icon.clone()));
        let _ = known.cmdline.set(format!("\"{}\" {does}", path.display()));
        Proc { parent: 0, cpu, mem: (mb * 1048576.0) as u64, io: 0.0, window: pid == 1205, gpu: Some(0.0), session: 1, threads: 6, handles: 120, ..Proc::made((pid, 1), known) }
    };
    [
        ("Meniscus (dock)", "Meniscus.exe", "--dock", 1201, 0.9, 28.0),
        ("Search index", "Meniscus.exe", "--index", 1202, 0.1, 14.0),
        ("Files (ready)", "Meniscus.exe", "--files", 1203, 0.0, 22.0),
        ("Watchdog", "Meniscus.exe", "--stay", 1204, 0.0, 6.0),
        ("Task Manager", "Meniscus.exe", "--tasks", 1205, 1.4, 34.0),
    ]
    .map(made)
    .into()
}

/// Six moments after something happened, halved and laid out three across: what a single picture
/// cannot tell, whether it grows, fades or jumps.
fn moments(page: &mut Page) -> Result<((u32, u32), Vec<u8>)> {
    let (w, h) = page.ui.board.size();
    let (half, high) = (w as usize / 2, h as usize / 2);
    let mut sheet = vec![255u8; half * 3 * high * 2 * 4];
    let mut frame = 0;
    for (n, at) in [1, 3, 6, 10, 18, 48].into_iter().enumerate() {
        while frame < at {
            page.frame(1.0 / 120.0)?;
            frame += 1;
        }
        let shot = page.ui.board.read()?;
        for y in 0..high {
            for x in 0..half {
                let from = (2 * y * w as usize + 2 * x) * 4;
                let to = (((n / 3) * high + y) * half * 3 + (n % 3) * half + x) * 4;
                sheet[to..to + 4].copy_from_slice(&shot[from..from + 4]);
            }
        }
    }
    Ok(((half as u32 * 3, high as u32 * 2), sheet))
}

/// A click at a place, for one frame.
fn click(page: &mut Page, at: ui::Point) {
    page.ui.pointer.at = Some(at);
    (page.ui.pointer.pressed, page.ui.pointer.released) = (true, true);
}

/// Every change of the page that should be seen to happen, as strips of moments.
fn changes(dev: &Device, dark: bool, save: &dyn Fn(&str, (u32, u32), &[u8]) -> Result<()>) -> Result<()> {
    let mut page = Page::new(dev, (960, 700), 1.0, dark)?;
    let (all, perf) = made_up();
    page.read(all, perf);
    let shot = |page: &mut Page, name: &str| -> Result<()> {
        let (size, pixels) = moments(page)?;
        save(name, size, &pixels)?;
        for _ in 0..90 {
            page.frame(1.0 / 120.0)?;
        }
        Ok(())
    };
    shot(&mut page, "c-first")?;
    // A tab of the sidebar, then one of the measured things in the list.
    click(&mut page, point(100.0, TAB_TWO));
    shot(&mut page, "c-tab")?;
    page.ui.pointer = Default::default();
    page.choose(page::Item::Memory);
    shot(&mut page, "c-item")?;
    click(&mut page, point(642.0, 40.0));
    for _ in 0..2 {
        for act in page.frame(1.0 / 120.0)?.1 {
            if let Do::NewTask(from) = act {
                page.run_panel(crate::runline::History { lines: vec!["notepad".into()] }, from);
            }
        }
        page.ui.pointer = Default::default();
    }
    shot(&mut page, "c-run-opens")?;
    page.key(VK_ESCAPE, false, false);
    shot(&mut page, "c-run-shuts")?;
    // The button of the options, and a submenu inside it.
    click(&mut page, point(960.0 - 16.0 - 154.0, 40.0));
    shot(&mut page, "c-options-open")?;
    page.ui.pointer = Default::default();
    click(&mut page, point(684.0, 177.0));
    shot(&mut page, "c-options-sub")?;
    page.ui.pointer = Default::default();
    page.key(VK_ESCAPE, false, false);
    shot(&mut page, "c-options-shut")?;
    page.show(Tab::Processes);
    shot(&mut page, "c-back")?;
    // Selecting a row brings End task in; the process going takes it out.
    let (all, perf) = made_up();
    click(&mut page, point(400.0, TOP_ROW));
    shot(&mut page, "c-end-in")?;
    page.ui.pointer = Default::default();
    let rest: Vec<_> = all.iter().filter(|p| p.known.exe != "studio.exe").cloned().collect();
    page.read(rest, perf.clone());
    shot(&mut page, "c-end-out")?;
    page.read(all, perf);
    // What a frame costs once everything stands, on the page with the most to draw.
    page.show(Tab::Performance);
    for _ in 0..240 {
        page.frame(1.0 / 120.0)?;
    }
    let from = Instant::now();
    for _ in 0..200 {
        page.frame(1.0 / 120.0)?;
    }
    println!("a frame of the graphs {:?}", from.elapsed() / 200);
    Ok(())
}

/// The first frame on a surface, for `--shots .../start`.
pub fn first_frame(dev: &Device, surface: &Surface, dark: bool, step: &mut dyn FnMut(&str)) -> Result<()> {
    let mut page = Page::new(dev, (980, 720), 1.0, dark)?;
    step("page");
    page.frame(1.0 / 60.0)?;
    page.ui.board.show(surface)
}

/// The charts of a made-up PC.
#[cfg(test)]
pub fn demo(dev: &Device, size: (u32, u32)) -> Result<Page> {
    let mut page = Page::new(dev, size, 1.0, true)?;
    let (all, perf) = made_up();
    page.read(all, perf);
    page.show(Tab::Performance);
    Ok(page)
}

/// The window's moments as pictures. `save` writes what was drawn.
pub fn film(dev: &Device, dark: bool, write: &dyn Fn(&str, (u32, u32), &[u8]) -> Result<()>) -> Result<()> {
    let save = |name: &str, ui: &ui::Ui| -> Result<()> { write(name, ui.board.size(), &ui.board.read()?) };
    changes(dev, dark, write)?;
    const SIZE: (u32, u32) = (960, 700);
    let mut page = Page::new(dev, SIZE, 1.0, dark)?;
    let run = |page: &mut Page, seconds: f32| -> Result<()> {
        for _ in 0..(seconds * 120.0) as usize {
            page.frame(1.0 / 120.0)?;
        }
        Ok(())
    };
    let from = Instant::now();
    // Empty lists show soft placeholder rows instead of "Reading…".
    page.frame(1.0 / 120.0)?;
    save("t-placeholder", &page.ui)?;
    let (all, perf) = made_up();
    {
        let mut early = perf.clone();
        early.cpu = perf::Line([18.0, 26.0, 42.0, 34.0].into());
        early.kernel = perf::Line([6.0, 9.0, 12.0, 10.0].into());
        early.memory = perf::Line([41.0, 42.0, 43.0, 44.0].into());
        page.read(all.clone(), early);
        page.show(Tab::Performance);
        run(&mut page, 0.4)?;
        save("t-perf-early", &page.ui)?;
        page.show(Tab::Processes);
    }
    page.read(all, perf);
    page.frame(1.0 / 120.0)?;
    println!("first frame of the page {:?}", from.elapsed());
    run(&mut page, 0.5)?;
    save("t-processes", &page.ui)?;
    println!("private memory with the page drawn off screen: {} KB", shelldata::bench::private_ws_kib());
    // A right click on the second app, unfolded first.
    page.ui.pointer.at = Some(point(420.0, TOP_ROW + 2.0 * 34.0));
    page.ui.pointer.menu = true;
    run(&mut page, 0.6)?;
    save("t-menu", &page.ui)?;
    page.key(VK_ESCAPE, false, false);
    page.ui.pointer.at = None;
    run(&mut page, 0.5)?;
    page.fold("lantern.exe");
    run(&mut page, 0.08)?;
    save("t-fold-open", &page.ui)?;
    run(&mut page, 0.08)?;
    save("t-fold-open-2", &page.ui)?;
    run(&mut page, 0.34)?;
    save("t-unfolded", &page.ui)?;
    page.fold("lantern.exe");
    run(&mut page, 0.08)?;
    save("t-fold-close", &page.ui)?;
    run(&mut page, 0.42)?;
    page.sort_by(procs::By::Memory);
    run(&mut page, 0.08)?;
    save("t-sort-glide", &page.ui)?;
    run(&mut page, 0.5)?;
    page.sort_by(procs::By::Cpu);
    run(&mut page, 0.5)?;
    // The pointer stays on the field, as after the click.
    page.ui.pointer.at = Some(point(430.0, 40.0));
    for (way, on) in [("in", true), ("out", false)] {
        page.asks = on;
        for n in 0..20 {
            run(&mut page, 0.035)?;
            save(&format!("t-find-{way}-{n}"), &page.ui)?;
        }
    }
    page.ui.pointer.at = None;
    for c in "an".chars() {
        page.typed(c);
    }
    run(&mut page, 0.5)?;
    save("t-search", &page.ui)?;
    page.key(VK_ESCAPE, false, false);
    page.ask_about("studio.exe");
    run(&mut page, 0.8)?;
    save("t-confirm", &page.ui)?;
    page.key(VK_ESCAPE, false, false);
    run(&mut page, 0.8)?;
    page.say(procs::NEEDS_ADMIN);
    run(&mut page, 0.6)?;
    save("t-said", &page.ui)?;
    page.said = None;
    page.show(Tab::Performance);
    run(&mut page, 4.0)?;
    save("t-performance", &page.ui)?;
    // As it opens.
    {
        let mut wide = Page::new(dev, (1180, 760), 1.0, dark)?;
        let (all, perf) = made_up();
        wide.read(all, perf);
        for (tab, name) in [(Tab::Performance, "t-wide"), (Tab::Processes, "t-wide-processes"), (Tab::Services, "t-wide-services")] {
            wide.show(tab);
            run(&mut wide, 1.0)?;
            save(name, &wide.ui)?;
        }
    }
    page.wheel(-4.0);
    run(&mut page, 0.8)?;
    save("t-performance-low", &page.ui)?;
    for (item, name) in [(page::Item::Memory, "t-memory"), (page::Item::Disk(0), "t-disk"), (page::Item::Net(1), "t-network"), (page::Item::Card(0), "t-graphics")] {
        page.choose(item);
        // On its way from the one before.
        for n in 0..8 {
            run(&mut page, 0.035)?;
            save(&format!("{name}-{n}"), &page.ui)?;
        }
        run(&mut page, 0.7)?;
        save(name, &page.ui)?;
    }
    {
        let mut small = Page::new(dev, (300, 170), 1.0, dark)?;
        let (all, perf) = made_up();
        small.read(all, perf);
        small.mini = true;
        run(&mut small, 0.3)?;
        save("t-small", &small.ui)?;
    }
    page.show(Tab::Details);
    page.mods = (false, false);
    page.ui.pointer.at = Some(point(400.0, 112.0 - 12.0 + 17.0 + 34.0));
    (page.ui.pointer.pressed, page.ui.pointer.released) = (true, true);
    run(&mut page, 0.2)?;
    page.mods = (false, true);
    page.ui.pointer.at = Some(point(400.0, 112.0 - 12.0 + 17.0 + 4.0 * 34.0));
    (page.ui.pointer.pressed, page.ui.pointer.released) = (true, true);
    run(&mut page, 0.5)?;
    save("t-several", &page.ui)?;
    page.key(VK_DELETE, false, false);
    run(&mut page, 0.8)?;
    save("t-several-end", &page.ui)?;
    page.key(VK_ESCAPE, false, false);
    page.ui.pointer.at = None;
    run(&mut page, 0.8)?;
    page.show(Tab::Processes);
    for _ in 0..8 {
        page.key(VK_TAB, false, false);
    }
    run(&mut page, 0.3)?;
    save("t-ring", &page.ui)?;
    page.key(VK_ESCAPE, false, false);
    page.ui.pointer.at = Some(point(SIZE.0 as f32 - 16.0 - 154.0, 40.0));
    (page.ui.pointer.pressed, page.ui.pointer.released) = (true, true);
    run(&mut page, 0.8)?;
    save("t-options", &page.ui)?;
    page.key(VK_ESCAPE, false, false);
    page.ui.pointer.at = None;
    run(&mut page, 0.5)?;
    // What a frame costs once everything stands.
    let from = Instant::now();
    for _ in 0..50 {
        page.frame(1.0 / 120.0)?;
    }
    println!("a frame of the list {:?}", from.elapsed() / 50);
    page.show(Tab::Startup);
    let (all, _) = made_up();
    let entry = |name: &str, from, on, free| {
        let icon = all.iter().find(|p| p.known.name() == name).and_then(|p| p.known.icon().cloned());
        startup::Entry { value: name.into(), name: name.into(), from, on, free, icon }
    };
    page.listed(vec![
        entry("Atlas Mail", startup::From::User, true, true),
        entry("Cloud Sync", startup::From::Folder, true, true),
        entry("Game Overlay", startup::From::All32, true, false),
        entry("Sound Panel", startup::From::All, false, false),
        entry("Tempo Player", startup::From::User, false, true),
    ]);
    run(&mut page, 0.8)?;
    run(&mut page, 0.3)?;
    save("t-startup", &page.ui)?;
    // Refused without rights: offered with them.
    page.needs(Admin::Startup(startup::From::All, true, "Sound Panel".into()));
    run(&mut page, 0.6)?;
    save("t-as-admin", &page.ui)?;
    page.said = None;
    let (all, perf) = made_up();
    for p in &all {
        let who = if p.pid % 7 == 0 { "SYSTEM" } else { "Sam" };
        let _ = p.known.user.set(who.into());
    }
    page.show(Tab::Details);
    page.read(all, perf);
    run(&mut page, 0.6)?;
    save("t-details", &page.ui)?;
    page.columns = 0xff;
    run(&mut page, 0.3)?;
    save("t-details-all", &page.ui)?;
    page.ui.pointer.at = Some(point(330.0, 112.0 - 12.0 + 17.0 + 3.0 * 34.0));
    page.ui.pointer.menu = true;
    run(&mut page, 0.7)?;
    save("t-details-menu", &page.ui)?;
    page.key(VK_ESCAPE, false, false);
    page.ui.pointer.at = Some(point(600.0, 112.0 - 12.0 - 16.0));
    page.ui.pointer.menu = true;
    run(&mut page, 0.7)?;
    save("t-columns", &page.ui)?;
    page.key(VK_ESCAPE, false, false);
    page.ui.pointer.at = None;
    run(&mut page, 0.5)?;
    page.show_affinity("Lantern Browser", 0xffff, 0x0f0f);
    run(&mut page, 0.8)?;
    save("t-processors", &page.ui)?;
    page.key(VK_ESCAPE, false, false);
    run(&mut page, 0.5)?;
    page.show(Tab::Services);
    let service = |name: &str, title: &str, about: &str, state, start, pid| services::Service { name: name.into(), title: title.into(), about: about.into(), state, start, pid };
    page.services = Some(vec![
        service("AudioSample", "Sample Audio", "Manages sound for programs.", "Running", "Automatic", 1204),
        service("BackupSample", "Sample Backup", "Copies files when the PC is at rest.", "Stopped", "When needed", 0),
        service("IndexSample", "Sample Indexer", "Keeps a list of files so that they are found fast.", "Running", "Automatic", 3380),
        service("PrintSample", "Sample Print Queue", "Holds what is being printed.", "Running", "Automatic", 2218),
        service("RemoteSample", "Sample Remote Access", "Lets other computers in.", "Stopped", "Disabled", 0),
        service("UpdateSample", "Sample Updates", "Looks for new versions.", "Starting", "Automatic", 4412),
    ]);
    page.choose_service("PrintSample");
    run(&mut page, 0.6)?;
    save("t-services", &page.ui)?;
    page.ui.pointer.at = Some(point(420.0, 112.0 - 12.0 + 24.0 + 2.0 * 48.0));
    page.ui.pointer.menu = true;
    run(&mut page, 0.7)?;
    save("t-services-menu", &page.ui)?;
    page.key(VK_ESCAPE, false, false);
    page.ui.pointer.at = None;
    page.show(Tab::Users);
    page.sessions = Some(vec![users::Session { id: 1, name: "Sam".into(), active: true }, users::Session { id: 2, name: "Robin".into(), active: false }]);
    run(&mut page, 0.1)?;
    page.unfold_user(1);
    run(&mut page, 0.08)?;
    save("t-users-mid", &page.ui)?;
    run(&mut page, 0.72)?;
    save("t-users", &page.ui)?;
    page.show(Tab::Processes);
    // Right-click on empty space inside the heading bar (y = 88 is between TOP-48=64 and TOP=112).
    page.ui.pointer.at = Some(point(480.0, 88.0));
    page.ui.pointer.menu = true;
    run(&mut page, 0.7)?;
    save("t-proc-columns", &page.ui)?;
    page.key(VK_ESCAPE, false, false);
    page.ui.pointer.at = None;
    run(&mut page, 0.4)?;
    page.run_panel(crate::runline::History { lines: vec!["notepad".into(), "cmd".into()] }, Rect::default());
    run(&mut page, 0.9)?;
    save("t-run", &page.ui)?;
    {
        let mut tiles = Page::new(dev, SIZE, 1.0, dark)?;
        let mut sys = Vec::new();
        for (i, (name, exe, path, cpu, mb)) in [
            ("System", "System", "", 0.8_f32, 12.0_f64),
            ("Session Manager", "smss.exe", r"C:\Windows\System32\smss.exe", 0.0, 2.0),
            ("Security Authority", "lsass.exe", r"C:\Windows\System32\lsass.exe", 0.4, 24.0),
            ("NGC Isolated", "NgcIso.exe", "", 0.0, 8.0),
            ("Windows Audio", "audiodg.exe", r"C:\Windows\System32\audiodg.exe", 1.2, 18.0),
            ("WLAN Extensibility", "wlanext.exe", r"C:\Windows\System32\wlanext.exe", 0.1, 9.0),
            ("Font Driver Host", "fontdrvhost.exe", r"C:\Windows\System32\fontdrvhost.exe", 0.0, 6.0),
            ("Desktop Window Manager", "dwm.exe", r"C:\Windows\System32\dwm.exe", 3.6, 140.0),
            ("Console Window Host", "conhost.exe", r"C:\Windows\System32\conhost.exe", 0.0, 11.0),
            ("Driver Helper", "helperservice.exe", "", 0.2, 15.0),
            ("Service Host", "svchost.exe", r"C:\Windows\System32\svchost.exe", 0.5, 42.0),
        ]
        .into_iter()
        .enumerate()
        {
            let known = Arc::new(Known::of(exe, path));
            let _ = known.face.set((name.into(), None));
            sys.push(Proc { parent: 0, cpu, mem: (mb * 1048576.0) as u64, io: 0.0, window: false, gpu: Some(0.0), session: 0, threads: 6, handles: 120, ..Proc::made((10 + i as u32, 1), known) });
        }
        let (_, perf) = made_up();
        tiles.read(sys, perf);
        run(&mut tiles, 0.3)?;
        save("t-tiles", &tiles.ui)?;
    }
    {
        // Show our real embedded Meniscus icon extracted from Meniscus.exe alongside our role names.
        let mut own = Page::new(dev, SIZE, 1.0, dark)?;
        let (_, perf) = made_up();
        own.read(ours(), perf);
        run(&mut own, 0.4)?;
        save("t-own-icon", &own.ui)?;
        // The watchdog is to be ended.
        own.ask_about("Watchdog");
        run(&mut own, 0.8)?;
        save("t-quit", &own.ui)?;
    }
    Ok(())
}

/// Where the first app's row is, in the pictures.
const TOP_ROW: f32 = 112.0 + 36.0 + 17.0;

/// Where "Performance" stands in the sidebar.
const TAB_TWO: f32 = 181.0;


#[cfg(test)]
mod tests {
    use super::*;

    /// Our dock spans the screen and is cut to its shape: it must not count as lying over everything.
    /// Far outside of every screen, never in front.
    #[test]
    fn a_window_cut_to_a_shape_covers_only_that() {
        // SAFETY: two windows of this test's own, taken away again.
        unsafe {
            let make = || CreateWindowExW(WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW, w!("STATIC"), None, WS_POPUP, -30000, -30000, 200, 200, None, None, None, None).unwrap();
            let (ours, above) = (make(), make());
            for h in [ours, above] {
                let _ = SetWindowPos(h, Some(HWND_TOP), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW);
            }
            assert!(covered(ours));
            SetWindowRgn(above, Some(CreateRectRgn(0, 150, 200, 200)), false);
            assert!(!covered(ours));
            SetWindowRgn(above, Some(CreateRectRgn(0, 0, 200, 200)), false);
            assert!(covered(ours));
            let _ = (DestroyWindow(above), DestroyWindow(ours));
        }
    }

    /// Arrows, Shift and Delete on the table, on made-up processes and a page drawn nowhere.
    #[test]
    fn the_keys_choose_and_ask_before_ending_several() {
        let Ok(dev) = Device::new() else { return };
        let mut page = Page::new(&dev, (960, 700), 1.0, true).unwrap();
        page.show(Tab::Details);
        let (all, perf) = made_up();
        page.read(all, perf);
        let ends = |page: &mut Page| page.frame(1.0 / 120.0).unwrap().1.iter().filter_map(|d| if let Do::Act(Admin::End(k)) = d { Some(k.len()) } else { None }).sum::<usize>();
        page.key(VK_HOME, false, false);
        page.key(VK_DELETE, false, false);
        assert_eq!(ends(&mut page), 1);
        page.key(VK_DOWN, false, true);
        page.key(VK_DOWN, false, true);
        page.key(VK_DELETE, false, false);
        assert_eq!(ends(&mut page), 0, "several are asked about first");
        page.key(VK_RETURN, false, false);
        assert_eq!(ends(&mut page), 3);
    }

    /// Whoever ends our watchdog is asked first, and the dock goes with it.
    #[test]
    fn meniscus_is_not_ended_without_a_question() {
        let Ok(dev) = Device::new() else { return };
        let mut page = Page::new(&dev, (960, 700), 1.0, true).unwrap();
        page.read(ours(), Perf::default());
        let ends = |page: &mut Page, exe: &str, key| {
            page.ask_about(exe);
            let now: Vec<_> = page.frame(1.0 / 120.0).unwrap().1.into_iter().filter(|d| matches!(d, Do::Act(_))).collect();
            page.key(key, false, false);
            let then = page.frame(1.0 / 120.0).unwrap().1;
            [now, then].map(|all| all.into_iter().find_map(|d| if let Do::Act(Admin::End(k)) = d { Some(k) } else { None }))
        };
        assert_eq!(ends(&mut page, "Watchdog", VK_ESCAPE), [None, None]);
        assert_eq!(ends(&mut page, "Watchdog", VK_RETURN), [None, Some(vec![(1201, 1), (1204, 1)])]);
        // The dock alone is started again by the watchdog.
        assert_eq!(ends(&mut page, "Meniscus (dock)", VK_HOME), [Some(vec![(1201, 1)]), None]);
    }

    #[test]
    fn a_test_has_no_window_of_its_own() {
        assert!(!windowed().of.contains_key(&std::process::id()));
    }

    #[test]
    fn readers_and_tasks_page_do_not_leak_over_200_rounds() {
        // What is counted is of all of the process: in one of its own, the other tests are not counted along.
        if std::env::var_os("MENISCUS_ALONE").is_none() {
            let me = std::env::current_exe().unwrap();
            let done = std::process::Command::new(me).args(["--exact", "tasks::tests::readers_and_tasks_page_do_not_leak_over_200_rounds", "--nocapture"]).env("MENISCUS_ALONE", "1").output().unwrap();
            let said = String::from_utf8_lossy(&done.stdout);
            assert!(done.status.success() && said.contains("1 passed"), "{said}{}", String::from_utf8_lossy(&done.stderr));
            return;
        }
        #[link(name = "user32")]
        unsafe extern "system" {
            fn GetGuiResources(h: HANDLE, flags: u32) -> u32;
        }
        const GR_GDIOBJECTS: u32 = 0;
        const GR_USEROBJECTS: u32 = 1;
        let Ok(dev) = Device::new() else { return };
        let resources = || {
            let mut handles = 0u32;
            // SAFETY: queries on this process's pseudo-handle.
            let (gdi, user) = unsafe {
                let me = windows::Win32::System::Threading::GetCurrentProcess();
                let _ = windows::Win32::System::Threading::GetProcessHandleCount(me, &mut handles);
                (GetGuiResources(me, GR_GDIOBJECTS), GetGuiResources(me, GR_USEROBJECTS))
            };
            (gdi, user, handles, shelldata::bench::private_ws_kib())
        };
        let mut base = (0u32, 0u32, 0u32, 0u64);
        for i in 0..200 {
            let mut page = Page::new(&dev, (960, 700), 1.0, true).unwrap();
            let (all, perf) = made_up();
            page.read(all, perf);
            let _ = page.frame(1.0 / 120.0);
            drop(page);
            let mut s = procs::Sampler::default();
            let _ = s.sample(&Windows::default());
            let mut p = Perf::default();
            p.read();
            drop(s);
            drop(p);
            if i == 19 {
                base = resources();
            }
        }
        let end = resources();
        println!("leak check after 20 vs 200 rounds: (gdi, user, handles, ws_kib) {base:?} -> {end:?}");
        assert!(end.0 <= base.0 + 4, "GDI leaked: {} -> {}", base.0, end.0);
        assert!(end.1 <= base.1 + 4, "USER leaked: {} -> {}", base.1, end.1);
        assert!(end.2 <= base.2 + 24, "handles leaked: {} -> {}", base.2, end.2);
        assert!(end.3 <= base.3 + 20 * 1024, "private WS grew: {} -> {} KiB", base.3, end.3);
    }

    /// What one reading costs, and a frame of each page.
    #[test]
    #[ignore = "a measurement; reads this PC"]
    fn pace() {
        let ms = |t: Instant| t.elapsed().as_secs_f64() * 1000.0;
        let spread = |mut all: Vec<f64>| {
            all.sort_by(f64::total_cmp);
            format!("middle {:6.2}  95 % {:6.2}  worst {:6.2} ms", all[all.len() / 2], all[all.len() * 95 / 100], all[all.len() - 1])
        };
        // SAFETY: COM of this thread.
        let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
        let (mut sampler, mut perf) = (procs::Sampler::default(), Perf::default());
        let t = Instant::now();
        let mut cards = gpu::Gpu::open();
        println!("figures of the graphics card opened in {:.1} ms", ms(t));
        let mut parts: [Vec<f64>; 5] = Default::default();
        let mut all = Vec::new();
        for _ in 0..20 {
            let t = Instant::now();
            let open = windowed();
            parts[0].push(ms(t));
            let t = Instant::now();
            all = sampler.sample(&open);
            parts[1].push(ms(t));
            let t = Instant::now();
            perf.read();
            parts[2].push(ms(t));
            let t = Instant::now();
            perf.details();
            parts[3].push(ms(t));
            let t = Instant::now();
            if let Some(g) = &mut cards {
                perf.cards = g.read(&mut all, false);
            }
            parts[4].push(ms(t));
            std::thread::sleep(Duration::from_millis(150));
        }
        println!("{} processes", all.len());
        for (name, p) in ["windows", "processes", "figures", "details", "graphics card"].iter().zip(parts) {
            println!("  {name:14} {}", spread(p));
        }
        let t = Instant::now();
        let mut services = services::Reader::default();
        println!("  services first {:.1} ms", { services.read(); ms(t) });
        let t = Instant::now();
        println!("  services again {:.1} ms", { services.read(); ms(t) });
        let t = Instant::now();
        println!("  sessions {:.1} ms", { users::list(); ms(t) });
        let t = Instant::now();
        let start = startup::list();
        println!("  startup {:.1} ms", ms(t));
        let dev = Device::new().unwrap();
        let mut page = Page::new(&dev, (1200, 900), 1.0, true).unwrap();
        page.listed(start);
        page.services = Some(services.read());
        page.sessions = Some(users::list());
        for (tab, name) in [(Tab::Processes, "processes"), (Tab::Details, "details"), (Tab::Performance, "performance"), (Tab::Services, "services"), (Tab::Startup, "startup"), (Tab::Users, "users")] {
            page.show(tab);
            page.ui.pointer.at = Some(point(700.0, 500.0));
            let mut frames: [Vec<f64>; 3] = Default::default();
            for n in 0..360 {
                let kind = if n < 60 { continue_first(&mut page, &all, &perf, n) } else if n % 60 == 0 { 1 } else if n > 200 { 2 } else { 0 };
                let t = Instant::now();
                if kind == 1 {
                    page.read(all.clone(), perf.clone());
                }
                if kind == 2 && n % 8 == 0 {
                    page.wheel(if n % 160 < 80 { -1.0 } else { 1.0 });
                }
                page.frame(1.0 / 165.0).unwrap();
                if n >= 60 {
                    frames[kind].push(ms(t));
                }
                std::thread::sleep(Duration::from_millis(3));
            }
            // Nobody touches it: how much is drawn for each reading.
            page.ui.pointer.at = None;
            (0..200).for_each(|_| drop(page.frame(1.0 / 165.0)));
            let (mut drawn, mut took) = (0, 0.0);
            for _ in 0..5 {
                let open = windowed();
                let mut new = sampler.sample(&open);
                perf.read();
                if let Some(g) = &mut cards {
                    perf.cards = g.read(&mut new, false);
                }
                let t = Instant::now();
                page.read(new, perf.clone());
                while { drawn += 1; page.frame(1.0 / 165.0).unwrap().0 } {}
                took += ms(t);
                std::thread::sleep(Duration::from_millis(300));
            }
            println!("  {name:12} a reading draws {} frames, {:.1} ms", drawn / 5, took / 5.0);
            for (what, f) in ["at rest", "new figures", "scrolled"].iter().zip(frames) {
                println!("  {name:12} {what:12} {}", spread(f));
            }
        }
    }

    /// What a window that shows its figures needs in memory, after all of it was handed back.
    #[test]
    #[ignore = "a measurement; reads this PC"]
    fn needs() {
        // SAFETY: COM of this thread.
        let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
        let mb = || crate::lean::holds() as f32 / 1048576.0;
        println!("nothing {:.1}", mb());
        let (mut sampler, mut perf) = (procs::Sampler::default(), Perf::default());
        let mut all = sampler.sample(&windowed());
        perf.read();
        println!("read once {:.1}", mb());
        let mut cards = gpu::Gpu::open();
        println!("card opened {:.1}", mb());
        let dev = Device::new().unwrap();
        println!("device {:.1}", mb());
        let mut page = Page::new(&dev, (960, 700), 1.0, true).unwrap();
        println!("page {:.1}", mb());
        for tab in [Tab::Processes, Tab::Details, Tab::Performance] {
            page.show(tab);
            page.read(all.clone(), perf.clone());
            (0..120).for_each(|_| drop(page.frame(1.0 / 165.0)));
            println!("{tab:?}: drawn {:.1}", mb());
            crate::lean::shed();
            let mut line = Vec::new();
            for _ in 0..6 {
                all = sampler.sample(&windowed());
                let read = mb();
                perf.read();
                perf.details();
                let figures = mb();
                if let Some(g) = &mut cards {
                    perf.cards = g.read(&mut all, false);
                }
                let card = mb();
                page.read(all.clone(), perf.clone());
                while page.frame(1.0 / 165.0).unwrap().0 {}
                line.push(format!("{read:.1} {figures:.1} {card:.1} {:.1}", mb()));
                std::thread::sleep(Duration::from_millis(200));
            }
            println!("   processes, figures, card, drawn: {}", line.join(" | "));
        }
    }

    /// What a click on a row sets off, and a pointer that wanders over the list.
    #[test]
    #[ignore = "a measurement; reads this PC"]
    fn click() {
        let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
        let mut sampler = procs::Sampler::default();
        let mut perf = Perf::default();
        sampler.sample(&windowed());
        perf.read();
        std::thread::sleep(Duration::from_millis(300));
        let all = sampler.sample(&windowed());
        perf.read();
        let dev = Device::new().unwrap();
        let mut page = Page::new(&dev, (1200, 900), 1.0, true).unwrap();
        page.read(all, perf);
        let go = |page: &mut Page, what: &str, at: &dyn Fn(usize) -> Option<render::glass::geometry::Point>, press: bool, most: usize| {
            let (mut n, t, busy) = (0, Instant::now(), busy());
            let mut took = 0.0;
            loop {
                if at(n).is_some() || most == 400 { page.ui.pointer.at = at(n); }
                if press && n < 6 { let p = &mut page.ui.pointer; (p.pressed, p.down, p.released) = (n == 0, n < 5, n == 5); }
                let t = Instant::now();
                let more = page.frame(1.0 / 165.0).unwrap().0;
                took += t.elapsed().as_secs_f64() * 1000.0;
                n += 1;
                if !more && n > 8 || n >= most { break }
                std::thread::sleep(Duration::from_millis(5));
            }
            println!("  {what:12} {n} frames, {:.2} ms each, processor {:.0} ms in {:.0} ms", took / n as f64, self::busy() - busy, t.elapsed().as_secs_f64() * 1000.0);
        };
        go(&mut page, "first", &|_| None, false, 400);
        go(&mut page, "comes", &|_| Some(point(500.0, 400.0)), false, 399);
        for _ in 0..3 { go(&mut page, "click", &|_| Some(point(500.0, 400.0)), true, 399); }
        go(&mut page, "wanders", &|n| Some(point(500.0, 200.0 + 3.0 * n as f32)), false, 150);
        page.ui.pointer.at = None;
        go(&mut page, "leaves", &|_| None, false, 400);
    }

    /// Processor time of this process, in ms.
    fn busy() -> f64 {
        use windows::Win32::System::Threading::{GetCurrentProcess, GetProcessTimes};
        let mut t = [windows::Win32::Foundation::FILETIME::default(); 4];
        let [a, b, k, u] = &mut t;
        unsafe { GetProcessTimes(GetCurrentProcess(), a, b, k, u) }.unwrap();
        [t[2], t[3]].iter().map(|t| (u64::from(t.dwHighDateTime) << 32 | u64::from(t.dwLowDateTime)) as f64 / 1e4).sum()
    }

    fn continue_first(page: &mut Page, all: &[Proc], perf: &Perf, n: usize) -> usize {
        if n == 0 {
            page.read(all.to_vec(), perf.clone());
        }
        0
    }

    #[test]
    fn first_figures_arrive_with_gpu_quickly() {
        let start = Instant::now();
        let (mut sampler, mut perf) = (procs::Sampler::default(), Perf::default());
        let _first = sampler.sample(&Windows::default());
        perf.read();
        let mut cards = gpu::Gpu::open();
        let left = SOON.saturating_sub(start.elapsed());
        if !left.is_zero() {
            std::thread::sleep(left);
        }
        let mut second = sampler.sample(&Windows::default());
        perf.read();
        if let Some(g) = &mut cards {
            perf.cards = g.read(&mut second, false);
        }
        let elapsed = start.elapsed();
        println!("second reading with gpu in {elapsed:?}: cpu={:.1}%, cards={}, any_gpu={}", perf.cpu.last(), perf.cards.len(), second.iter().any(|p| p.gpu.is_some()));
        assert!(!perf.cpu.0.is_empty());
        if cards.is_some() {
            assert!(second.iter().all(|p| p.gpu.is_some()), "every process has a GPU figure once opened");
        }
    }

    /// Real-window launch measurement: Private WS, Commit, I/O, and CPU over the first 2.6 s,
    /// both cold and via warm standby handoff.
    #[test]
    #[ignore = "a measurement; opens and closes Task Manager"]
    fn launch_spike() {
        use windows::Win32::System::Threading::{GetCurrentProcess, GetProcessIoCounters, GetProcessTimes, IO_COUNTERS};
        let mode = std::env::var("MENISCUS_LAUNCH_MODE").unwrap_or_default();
        if mode.is_empty() {
            // SAFETY: a lookup by class.
            assert!(unsafe { FindWindowW(w!("meniscus.Tasks"), None) }.is_err(), "a Task Manager is open, which this would close");
            let me = std::env::current_exe().unwrap();
            for m in ["cold", "warm-standby"] {
                let out = std::process::Command::new(&me)
                    .args(["--exact", "tasks::tests::launch_spike", "--ignored", "--nocapture"])
                    .env("MENISCUS_LAUNCH_MODE", m)
                    .output()
                    .unwrap();
                print!("{}", String::from_utf8_lossy(&out.stdout));
                assert!(out.status.success(), "{m}: {}", String::from_utf8_lossy(&out.stderr));
            }
            return;
        }
        let sample = || {
            let mut io = IO_COUNTERS::default();
            let mut t = [FILETIME::default(); 4];
            // SAFETY: queries into locals about this process.
            unsafe {
                let me = GetCurrentProcess();
                let _ = GetProcessIoCounters(me, &mut io);
                let [a, b, c, d] = &mut t;
                let _ = GetProcessTimes(me, a, b, c, d);
            }
            let cpu: u64 = t[2..].iter().map(|t| u64::from(t.dwHighDateTime) << 32 | u64::from(t.dwLowDateTime)).sum();
            (
                crate::lean::holds() as f64 / 1048576.0,
                crate::lean::commits() as f64 / 1048576.0,
                (io.ReadTransferCount + io.WriteTransferCount) as f64 / 1048576.0,
                cpu as f64 / 1e4,
            )
        };
        let watch = |label: &'static str, from: Instant, base_io: f64, base_cpu: f64| {
            std::thread::spawn(move || {
                let mut peak = 0.0f64;
                let mut rows = Vec::new();
                for _ in 0..17 {
                    let (ws, commit, io, cpu) = sample();
                    peak = peak.max(ws);
                    rows.push(format!("t={:4}ms WS={:4.1}MB C={:3.0}MB IO={:4.2}MB CPU={:4.0}ms", from.elapsed().as_millis(), ws, commit, (io - base_io).max(0.0), (cpu - base_cpu).max(0.0)));
                    std::thread::sleep(Duration::from_millis(150));
                }
                // SAFETY: closes our own test window cleanly.
                unsafe {
                    if let Ok(h) = FindWindowW(w!("meniscus.Tasks"), None) {
                        let _ = PostMessageW(Some(h), WM_CLOSE, WPARAM(0), LPARAM(0));
                    }
                }
                println!("=== {label} (PEAK WS = {peak:.1} MB) ===");
                for r in rows {
                    println!("  {r}");
                }
            })
        };
        if mode == "cold" {
            let (_, _, bio, bcpu) = sample();
            let j = watch("cold", Instant::now(), bio, bcpu);
            run(Some(true), None).unwrap();
            j.join().unwrap();
        } else {
            let standby = std::thread::spawn(|| crate::files::standby::run(Some(true)).unwrap());
            std::thread::sleep(Duration::from_millis(350));
            crate::files::standby::near();
            std::thread::sleep(Duration::from_millis(800));
            let (_, _, bio, bcpu) = sample();
            let j = watch("warm-standby", Instant::now(), bio, bcpu);
            assert!(crate::files::standby::hand(&["--tasks".into()]));
            standby.join().unwrap();
            j.join().unwrap();
        }
    }
}

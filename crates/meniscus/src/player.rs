//! The video player: films as Windows itself decodes them, on the same glass as the pictures.

mod engine;
#[cfg(test)]
mod films;
mod hevc;
mod kept;
mod keys;
mod layout;
mod page;
mod preview;
mod inside;
mod subs;
mod transport;
mod words;

use crate::fileops::{self, File};
use crate::show::{self, Host, Page as _, READY, Show, aside, tell, whole};
use engine::{Ask, Engine, Facts, Start, Tell};
use page::{Do, Page, Pick};
use preview::{Picture, Preview};
use render::Device;
use std::cell::RefCell;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicIsize, AtomicU32, Ordering::Relaxed};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};
use subs::Subs;
use transport::{Press, Transport};
use windows::Win32::Foundation::*;
use windows::Win32::System::Ole::{OleInitialize, OleUninitialize};
use windows::Win32::UI::HiDpi::*;
use windows::Win32::UI::Input::KeyboardAndMouse::VK_RETURN;
use windows::Win32::UI::Shell::DragAcceptFiles;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows_core::{Result, w};

/// So long the window waits for what the film is, and then for its first picture, to open with it.
const WAITS: [Duration; 2] = [Duration::from_millis(500), Duration::from_millis(400)];
/// Windows is told so often where a film is; in between it counts by itself.
const TOLD: Duration = Duration::from_secs(5);

pub(crate) use keys::Key;
pub(crate) use page::Pick as Choice;

/// What the player opens.
pub fn known(kind: &str) -> bool {
    matches!(kind, "mp4" | "m4v" | "mov" | "mkv" | "webm" | "avi" | "wmv" | "ts" | "mts" | "m2ts" | "mpg" | "mpeg" | "3gp")
}

/// Whether this file is one of them: most files called .ts are written by programmers.
pub fn plays(path: &str) -> bool {
    let kind = crate::files::ending(path);
    known(&kind) && (kind != "ts" || begins_as_film(Path::new(path)))
}

fn begins_as_film(path: &Path) -> bool {
    use std::io::Read;
    let mut b = [0u8; 189];
    std::fs::File::open(path).and_then(|mut f| f.read_exact(&mut b)).is_ok() && b[0] == 0x47 && b[188] == 0x47
}

/// Opens it in a window of its own.
pub fn open(path: &str) {
    crate::files::standby::opens(&["--play", path]);
}

/// The films beside this one, in the order Files shows them.
fn beside(path: &str) -> Vec<String> {
    show::beside(path, known).into_iter().filter(|p| crate::files::ending(p) != "ts" || plays(p)).collect()
}

enum Got {
    /// The films of a folder.
    List(Vec<String>),
    /// What was found beside this film, or was dropped on it.
    Subs(String, Vec<Subs>, bool),
    /// What of the subtitles in this film is read so far.
    Inside(String, Vec<Subs>),
    /// For the preview of this film.
    Picture(String, Picture),
    Press(Press),
}

/// For the pictures of the tests: a page with a film that somebody drew, and no engine.
pub struct Film {
    pub page: Page,
}

impl Film {
    pub fn new(dev: &Device, size: (u32, u32), scale: f32, dark: bool, film: (u32, u32), bgra: &[u8]) -> Result<Self> {
        let mut page = Page::new(dev, size, scale, dark, r"C:\Films\Summer by the sea.mp4")?;
        let sounds = ["English, Stereo", "German, Surround"].iter().enumerate().map(|(n, s)| engine::Track { at: n as u32 + 1, name: (*s).into(), on: n == 0 }).collect();
        page.opened(Facts { size: film, long: 754.0, sounds, heard: true });
        page.pretend(film, bgra)?;
        page.listed((1..=5).map(|n| if n == 3 { r"C:\Films\Summer by the sea.mp4".to_string() } else { format!(r"C:\Films\{n}.mp4") }).collect());
        let said = "1\n00:03:00,000 --> 00:12:00,000\nThe tide comes in at six,\nand by then we have to be back.\n";
        page.subtitled(vec![Subs { name: "English".into(), cues: subs::parse(said), inside: false }, Subs { name: "German".into(), cues: Vec::new(), inside: false }], false);
        page.time(312.0);
        Ok(Self { page })
    }

    /// Lets it run for so long, with nothing done of what it asks for.
    pub fn run(&mut self, secs: f32, step: f32) -> Result<()> {
        for _ in 0..(secs / step).ceil() as usize {
            self.page.frame(step)?;
        }
        Ok(())
    }
}

struct Window {
    show: Show<Page>,
    dev: Device,
    engine: Option<Engine>,
    preview: Option<Preview>,
    transport: Option<Transport>,
    /// When Windows was told last where the film is, and whether it played.
    told: Option<(Instant, bool)>,
    send: Sender<Got>,
    /// How many films were shown: what reads a former one stops.
    films: Arc<AtomicU32>,
    get: Receiver<Got>,
}

thread_local! {
    static WINDOW: RefCell<Option<Window>> = const { RefCell::new(None) };
}

fn with<R>(f: impl FnOnce(&mut Window) -> R) -> Option<R> {
    WINDOW.with(|w| w.try_borrow_mut().ok()?.as_mut().map(f))
}

struct Here;

impl Host for Here {
    type Page = Page;

    fn with<R>(f: impl FnOnce(&mut Show<Page>) -> R) -> Option<R> {
        with(|w| f(&mut w.show))
    }

    fn settle(hwnd: HWND) {
        settle(hwnd);
    }

    fn rests(small: bool) {
        with(|w| w.ask(Ask::Rest(small)));
    }
}

fn start(path: &str, page: &Page, from: Option<f64>) -> Start {
    let v = f64::from(page.loud.volume);
    Start { path: path.to_string(), from: from.unwrap_or(0.0), plays: page.plays, volume: v * v, muted: page.loud.muted, rate: page.rate, again: page.again, silent: cfg!(test) }
}

pub fn run(forced: Option<bool>, path: &str) -> Result<()> {
    let path = whole(path);
    if crate::files::standby::hand(&["--play".to_string(), path.clone()]) {
        return Ok(());
    }
    // SAFETY: COM of this thread, for as long as its one window lives.
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        OleInitialize(None)?;
    }
    let hwnd = make(forced, &path)?;
    show::appear::<Here>(hwnd);
    crate::opened::note(&path);
    with(|w| {
        w.look_around(&path, true);
        w.transport();
    });
    show::live();
    end();
    fileops::finish();
    // SAFETY: balances the above.
    unsafe { OleUninitialize() };
    Ok(())
}

/// The window is gone: so are the film and what was made for it.
fn end() {
    let Some(mut w) = WINDOW.with(|slot| slot.borrow_mut().take()) else { return };
    w.keep();
    if let Some(t) = &w.transport {
        t.gone();
    }
    if let Some(e) = w.engine.take() {
        e.end();
    }
}

/// Makes the window, not seen yet, with the first picture of the film in it.
fn make(forced: Option<bool>, path: &str) -> Result<HWND> {
    let path = path.to_string();
    let dev = Device::new()?;
    let (left, loud) = kept::of(&path);
    let v = f64::from(loud.volume);
    let begins = Start { path: path.clone(), from: left.unwrap_or(0.0), plays: true, volume: v * v, muted: loud.muted, rate: 1.0, again: false, silent: cfg!(test) };
    // The film sets off while the window is made; there is none to wake yet.
    let to = Arc::new(AtomicIsize::new(0));
    let wakes = to.clone();
    let engine = Engine::new(dev.clone(), begins, move || match wakes.load(Relaxed) {
        0 => {}
        to => tell(to),
    });
    let first = engine.tells.recv_timeout(WAITS[0]).ok();
    let size = match &first {
        Some(Tell::Open(Facts { size, .. })) => (size.0 as f32, size.1 as f32),
        _ => (960.0, 540.0),
    };
    let (_, scale) = show::room();
    let (hwnd, size) = show::make(w!("meniscus.Play"), "Player", Some(proc), forced, size)?;
    let mut page = Page::new(&dev, size, scale, show::dark(forced), &path)?;
    page.ui.still = !render::style::motion();
    page.loud = loud;
    page.begins(left);
    if let Some(first) = first {
        hear(&mut page, first);
    }
    if let Some((w, h)) = page.wants() {
        engine.ask(Ask::Size(w, h));
        // It opens with its picture.
        let until = Instant::now() + WAITS[1];
        while let Ok(t) = engine.tells.recv_timeout(until.saturating_duration_since(Instant::now())) {
            let done = matches!(t, Tell::Film(_) | Tell::Failed);
            hear(&mut page, t);
            if done {
                break;
            }
        }
    }
    let (send, get) = channel();
    let show = Show::new(&dev, hwnd, size, page, forced)?;
    WINDOW.with(|slot| *slot.borrow_mut() = Some(Window { show, dev, engine: Some(engine), preview: None, transport: None, told: None, send, films: Arc::default(), get }));
    to.store(hwnd.0 as isize, Relaxed);
    // Flush the pending wake even if metadata arrived before there was a window.
    tell(hwnd.0 as isize);
    // SAFETY: our own window.
    unsafe { DragAcceptFiles(hwnd, true) };
    Ok(hwnd)
}

/// Passes on what the engine says.
fn hear(page: &mut Page, what: Tell) {
    match what {
        Tell::Open(facts) => page.opened(facts),
        Tell::Film(reel) => page.film(&reel),
        Tell::Jumped(n) => page.jumped(n),
        Tell::Ended => page.ended(),
        Tell::Failed => page.failed(),
    }
}

impl Window {
    fn ask(&self, what: Ask) {
        if let Some(e) = &self.engine {
            e.ask(what);
        }
    }

    /// Something is ready. A frame is drawn only for what is seen of it.
    fn take(&mut self) {
        let mut seen = false;
        if let Some(e) = &self.engine {
            e.shared.looks();
            while let Ok(t) = e.tells.try_recv() {
                hear(&mut self.show.page, t);
                seen = true;
            }
            seen |= e.shared.fresh();
            seen |= self.show.page.time(e.shared.now());
        }
        while let Ok(got) = self.get.try_recv() {
            seen = true;
            let page = &mut self.show.page;
            match got {
                Got::List(files) => page.listed(files),
                Got::Subs(film, subs, on) if film == page.path() => page.subtitled(subs, on),
                Got::Picture(film, p) if film == page.path() => page.peeks(p.size, &p.bgra),
                Got::Inside(film, subs) if film == page.path() => page.said_inside(subs),
                Got::Subs(..) | Got::Picture(..) | Got::Inside(..) => {}
                Got::Press(Press::Play(on)) => page.play(on),
                Got::Press(Press::Go(by)) => page.go(by),
                Got::Press(Press::To(to)) => page.go_to(to),
            }
        }
        self.transport();
        if seen {
            self.show.again();
        }
    }

    /// Has something found out on a thread of its own.
    fn aside(&self, what: impl FnOnce() -> Got + Send + 'static) {
        let send = self.send.clone();
        aside(self.show.hwnd.0 as isize, move || drop(send.send(what())));
    }

    /// The films of the folder, and what is said in this one.
    fn look_around(&self, path: &str, all: bool) {
        let film = path.to_string();
        self.aside(move || {
            let subs = subs::beside(&film);
            Got::Subs(film, subs, false)
        });
        let (film, send, to, mine) = (path.to_string(), self.send.clone(), self.show.hwnd.0 as isize, self.films.clone());
        let now = mine.fetch_add(1, Relaxed) + 1;
        let _ = std::thread::Builder::new().name("inside".into()).spawn(move || {
            let _ = inside::read(&film, &mut |mut subs| {
                inside::apart(&mut subs);
                // Another film is shown: nobody waits for this one.
                mine.load(Relaxed) == now && (subs.is_empty() || send.send(Got::Inside(film.clone(), subs)).map(|()| tell(to)).is_ok())
            });
        });
        if all {
            let film = path.to_string();
            self.aside(move || Got::List(beside(&film)));
        }
    }

    /// Tells Windows what plays, when that changed or it is time.
    fn transport(&mut self) {
        let page = &self.show.page;
        let runs = page.plays;
        crate::lean::plays(runs);
        // Tests are not shown to the user as something that plays.
        if cfg!(test) || page.film_size().is_none() || self.told.is_some_and(|t| t.1 == runs && t.0.elapsed() < TOLD) {
            return;
        }
        if self.transport.is_none() {
            let (send, to) = (self.send.clone(), self.show.hwnd.0 as isize);
            self.transport = Transport::new(self.show.hwnd, move |p| {
                let _ = send.send(Got::Press(p));
                tell(to);
            })
            .ok();
        }
        let page = &self.show.page;
        if let Some(t) = &self.transport {
            if self.told.is_none() {
                let _ = t.film(show::name(page.path()), !page.alone());
            }
            let _ = t.plays(runs, page.rate);
            let (now, long) = page.place();
            let _ = t.time(now, long);
        }
        self.told = Some((Instant::now(), runs));
    }

    fn keep(&self) {
        let page = &self.show.page;
        if page.film_size().is_some() {
            kept::keep(page.path(), page.place(), page.loud);
        }
    }

    fn open(&mut self, path: String, from: Option<f64>) {
        let (left, _) = kept::of(&path);
        let from = from.or(left);
        let page = &mut self.show.page;
        page.begins(from);
        let to = self.show.hwnd.0 as isize;
        self.preview = None;
        // The one before is let go of beside this.
        self.engine = Some(Engine::new(self.dev.clone(), start(&path, page, from), move || tell(to)));
        self.told = None;
        crate::opened::note(&path);
        self.look_around(&path, self.show.page.alone());
    }

    fn peek(&mut self, at: f64) {
        let page = &self.show.page;
        let Some(film) = page.film_size() else { return };
        if self.preview.is_none() {
            let (send, to, path) = (self.send.clone(), self.show.hwnd.0 as isize, page.path().to_string());
            self.preview = Some(Preview::new(self.dev.clone(), path.clone(), film, move |p| {
                let _ = send.send(Got::Picture(path.clone(), p));
                tell(to);
            }));
        }
        if let Some(p) = &self.preview {
            p.ask(at);
        }
    }

    /// It is thrown away: nothing of ours holds it any more, and the folder says whether it is gone.
    fn delete(&mut self, path: String) {
        self.preview = None;
        if let Some(e) = self.engine.take() {
            e.end();
        }
        fileops::run(File::Delete, vec![path.clone()]);
        self.aside(move || {
            fileops::finish();
            Got::List(beside(&path))
        });
    }

    fn dropped(&mut self, path: String) {
        if subs::known(&crate::files::ending(&path)) {
            let film = self.show.page.path().to_string();
            self.aside(move || Got::Subs(film, subs::read(Path::new(&path)).into_iter().collect(), true));
        } else if plays(&path) {
            self.show.page.swap(path.clone());
            self.aside(move || Got::List(beside(&path)));
        }
        self.show.wake();
        self.show.again();
    }
}

/// What a frame asked for, done with nothing borrowed.
fn settle(hwnd: HWND) {
    for act in with(|w| std::mem::take(&mut w.show.todo)).unwrap_or_default() {
        match act {
            Do::Win(what) => show::command::<Here>(hwnd, what),
            Do::Ask(what) => {
                let tells = matches!(what, Ask::Seek(_, true) | Ask::Play | Ask::Pause | Ask::Rate(_));
                with(|w| {
                    w.ask(what);
                    if tells && w.told.is_some() {
                        w.told = Some((Instant::now() - TOLD, w.show.page.plays));
                        w.transport();
                    }
                });
            }
            Do::Open(path, from) => drop(with(|w| w.open(path, from))),
            Do::Keep(path, at) => drop(with(|w| kept::keep(&path, at, w.show.page.loud))),
            Do::Peek(at) => drop(with(|w| w.peek(at))),
            Do::With(what, path) => match what {
                Pick::Path => fileops::run(File::Words(path), Vec::new()),
                Pick::With => fileops::run(File::OpenWith, vec![path]),
                Pick::About => fileops::run(File::Properties, vec![path]),
                Pick::Show => crate::open::reveal(&path),
                Pick::Delete => drop(with(|w| w.delete(path))),
                _ => {}
            },
        }
    }
}

/// A window drawn larger or smaller keeps the shape of its film.
fn shaped(hwnd: HWND, edge: u32, r: &mut RECT) {
    let Some((w, h)) = with(|w| w.show.page.film_size()).flatten() else { return };
    // SAFETY: a plain query.
    let scale = unsafe { GetDpiForWindow(hwnd) }.max(96) as f32 / 96.0;
    let least = [show::LEAST.0 * scale, show::LEAST.1 * scale].map(|v| v as i32);
    let (w, h) = (i64::from(w), i64::from(h));
    let high = |wide: i32| (i64::from(wide) * h / w) as i32;
    let wide = |high: i32| (i64::from(high) * w / h) as i32;
    if edge == WMSZ_TOP || edge == WMSZ_BOTTOM {
        r.right = r.left + wide(r.bottom - r.top).max(least[0]);
        return;
    }
    let to = high(r.right - r.left).max(least[1]);
    if edge == WMSZ_TOPLEFT || edge == WMSZ_TOPRIGHT {
        r.top = r.bottom - to;
    } else {
        r.bottom = r.top + to;
    }
}

extern "system" fn proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        READY => {
            with(Window::take);
            settle(hwnd);
        }
        WM_DROPFILES => {
            let path = show::dropped(wparam);
            with(|w| w.dropped(path));
        }
        WM_SIZING => {
            // SAFETY: with this message Windows lends the box the window is about to take.
            shaped(hwnd, wparam.0 as u32, unsafe { &mut *(lparam.0 as *mut RECT) });
            return LRESULT(1);
        }
        // Alt+Return.
        WM_SYSKEYDOWN if wparam.0 == usize::from(VK_RETURN.0) => show::command::<Here>(hwnd, show::Win::Full),
        _ => return show::proc::<Here>(hwnd, msg, wparam, lparam),
    }
    LRESULT(0)
}

#[cfg(test)]
mod tests {
    use super::engine::*;
    use super::films::{Made, film};
    use render::Device;
    use std::sync::atomic::Ordering::Relaxed;
    use std::time::{Duration, Instant};

    fn used() -> f64 {
        use windows::Win32::Foundation::FILETIME;
        use windows::Win32::System::Threading::{GetCurrentProcess, GetProcessTimes};
        let (mut a, mut b, mut k, mut u) = <(FILETIME, FILETIME, FILETIME, FILETIME)>::default();
        // SAFETY: a question about this process into locals.
        unsafe { GetProcessTimes(GetCurrentProcess(), &mut a, &mut b, &mut k, &mut u).unwrap() };
        let t = |f: FILETIME| (u64::from(f.dwHighDateTime) << 32 | u64::from(f.dwLowDateTime)) as f64 / 10_000.0;
        t(k) + t(u)
    }

    /// The whole window, far outside the screen, where nobody sees it.
    #[test]
    #[ignore = "a measurement: plays a film of its own, silently, in a window outside the screen"]
    fn a_window() {
        use super::*;
        // SAFETY: COM of this thread, for as long as the test runs.
        unsafe { OleInitialize(None).unwrap() };
        let film = film("1080p60.mp4", &Made { size: (1920, 1080), rate: 60, secs: 12, sounds: 2, hevc: false, turned: 0 });
        let film = film.to_string_lossy().into_owned();
        std::fs::write(Path::new(&film).with_extension("en.srt"), "1\n00:00:00,000 --> 00:00:11,000\nHello there\n").unwrap();
        // As the process that waits to become this one: the device is warm.
        let dev = Device::new().unwrap();
        let mut before = (crate::lean::holds(), dev.holds().0);
        for round in 0..3 {
            let t = Instant::now();
            let hwnd = make(Some(true), &film).unwrap();
            // SAFETY: our own window, moved away from every screen before it is shown, and never in front.
            unsafe {
                SetWindowLongPtrW(hwnd, GWL_EXSTYLE, GetWindowLongPtrW(hwnd, GWL_EXSTYLE) | (WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE).0 as isize);
                let _ = SetWindowPos(hwnd, None, -20_000, -20_000, 0, 0, SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE);
                let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
            }
            Here::with(Show::draw);
            settle(hwnd);
            println!("{round}: with its first picture {} after {:.0?}", with(|w| w.show.page.pictured()).unwrap(), t.elapsed());
            with(|w| w.look_around(&film, true));
            let live = |secs: f32| {
                let t = Instant::now();
                let mut drawn = 0;
                while t.elapsed().as_secs_f32() < secs {
                    let mut msg = MSG::default();
                    // SAFETY: the messages of this thread; the wait ends with the next one.
                    unsafe {
                        while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                            DispatchMessageW(&msg);
                        }
                        if with(|w| w.show.wanted.take()).unwrap() {
                            Here::with(Show::draw);
                            settle(hwnd);
                            drawn += 1;
                            let _ = windows::Win32::Graphics::Dwm::DwmFlush();
                        } else {
                            MsgWaitForMultipleObjects(None, false, 20, QS_ALLINPUT);
                        }
                    }
                }
                drawn
            };
            live(1.0);
            let shown = |w: &mut Window| w.engine.as_ref().unwrap().shared.shown.load(Relaxed);
            let n = with(|w| shown(w)).unwrap();
            let frames = live(3.0);
            println!("  controls go: {frames} frames in 3 s for {} pictures", with(|w| shown(w)).unwrap() - n);
            let (cpu, n) = (used(), with(|w| shown(w)).unwrap());
            let frames = live(3.0);
            assert!(frames > 0 && with(|w| shown(w)).unwrap() > n, "playback stalled in round {round}");
            println!("  plays: {frames} frames in 3 s for {} pictures, processor {:.1} % of one, memory {:.0} MB more, card {:.0} MB more", with(|w| shown(w)).unwrap() - n, (used() - cpu) / 30.0, (crate::lean::holds() as f64 - before.0 as f64) / 1048576.0, (dev.holds().0 as f64 - before.1 as f64) / 1048576.0);
            with(|w| {
                w.show.page.does(Key::Words);
                w.show.again();
            });
            live(0.6);
            // The hand on the middle of the line.
            with(|w| {
                let b = w.show.page.ui.board.bounds();
                w.show.page.ui.pointer.at = Some(ui::point(b.w / 2.0, b.h - 43.0));
                w.show.again();
            });
            live(0.6);
            let out = std::env::current_exe().unwrap().parent().unwrap().join("films").join(format!("window-{round}.png"));
            let (size, px) = with(|w| (w.show.page.ui.board.size(), w.show.page.ui.board.read().unwrap())).unwrap();
            std::fs::write(&out, crate::snip::picture::png(&px, size.0, size.1).unwrap()).unwrap();
            println!("  {}", out.display());
            println!("  a preview came: {}", with(|w| w.show.page.peeked_at()).unwrap());
            with(|w| {
                w.show.page.does(Key::Toggle);
                w.show.again();
            });
            live(7.0);
            let cpu = used();
            let frames = live(2.0);
            println!("  paused: {frames} frames in 2 s, processor {:.2} % of one, memory {:.0} MB more, card {:.0} MB more", (used() - cpu) / 20.0, (crate::lean::holds() as f64 - before.0 as f64) / 1048576.0, (dev.holds().0 as f64 - before.1 as f64) / 1048576.0);
            // SAFETY: our own window.
            unsafe { DestroyWindow(hwnd).unwrap() };
            end();
            let mut msg = MSG::default();
            // SAFETY: the messages of this thread.
            unsafe { while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {} }
            std::thread::sleep(Duration::from_millis(400));
            println!("  closed: memory {:.0} MB more, card {:.0} MB more", (crate::lean::holds() as f64 - before.0 as f64) / 1048576.0, (dev.holds().0 as f64 - before.1 as f64) / 1048576.0);
            // What Windows' own parts keep for good after the first film is not counted twice.
            before = (crate::lean::holds(), dev.holds().0);
        }
    }

    /// Opened and jumped about in over and over: every time it plays on, soon.
    #[test]
    #[ignore = "a measurement: plays films of its own, silently and without a window"]
    fn many_starts() {
        // SAFETY: COM of this thread, for as long as the test runs.
        unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED).unwrap() };
        let dev = Device::new().unwrap();
        for (name, how) in [
            ("1080p60.mp4", Made { size: (1920, 1080), rate: 60, secs: 12, sounds: 2, hevc: false, turned: 0 }),
            ("2160p60.mp4", Made { size: (3840, 2160), rate: 60, secs: 8, sounds: 1, hevc: true, turned: 0 }),
        ] {
            let path = film(name, &how).to_string_lossy().into_owned();
            let (mut first, mut jumps, mut stalls) = (Vec::new(), Vec::new(), 0);
            for round in 0..30u32 {
                let t = Instant::now();
                let start = Start { path: path.clone(), from: if round % 3 == 0 { 2.0 } else { 0.0 }, plays: true, volume: 1.0, muted: true, rate: 1.0, again: false, silent: true };
                let e = Engine::new(dev.clone(), start, || {});
                let more = |n: u32, by: u32| {
                    let t = Instant::now();
                    while e.shared.shown.load(Relaxed) < n + by {
                        if t.elapsed() > Duration::from_secs(3) {
                            return false;
                        }
                        std::thread::sleep(Duration::from_millis(1));
                    }
                    true
                };
                // Now and then the window says how large it is before the film is open.
                if round % 2 == 0 {
                    e.ask(Ask::Size(1280, 720));
                }
                let Ok(Tell::Open(_)) = e.tells.recv_timeout(Duration::from_secs(5)) else { panic!("{name} {round}: not opened") };
                e.ask(Ask::Size(1280, 720));
                stalls += u32::from(!more(0, 1));
                first.push(t.elapsed());
                stalls += u32::from(!more(e.shared.shown.load(Relaxed), 5));
                for to in [5.0, 1.0, 6.5, 3.0] {
                    while e.tells.try_recv().is_ok() {}
                    let t = Instant::now();
                    e.ask(Ask::Seek(to, true));
                    while !matches!(e.tells.recv_timeout(Duration::from_secs(3)), Ok(Tell::Jumped(_)) | Err(_)) {}
                    stalls += u32::from(!more(e.shared.shown.load(Relaxed), 2));
                    jumps.push(t.elapsed());
                }
                e.end();
            }
            first.sort();
            jumps.sort();
            let at = |v: &[Duration], p: usize| v[(v.len() - 1) * p / 100];
            println!("{name}: first picture median {:.0?}, 95 % {:.0?}, worst {:.0?}; a jump median {:.0?}, 95 % {:.0?}, worst {:.0?}; {stalls} stalls", at(&first, 50), at(&first, 95), at(&first, 100), at(&jumps, 50), at(&jumps, 95), at(&jumps, 100));
            assert_eq!(stalls, 0);
        }
    }

    #[test]
    #[ignore = "a measurement: plays a film of its own, silently and without a window"]
    fn a_film() {
        // SAFETY: COM of this thread, for as long as the test runs.
        unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED).unwrap() };
        let mb = |b: u64| b as f64 / 1_048_576.0;
        let dev = Device::new().unwrap();
        for (name, how) in [
            ("1080p60.mp4", Made { size: (1920, 1080), rate: 60, secs: 12, sounds: 2, hevc: false, turned: 0 }),
            ("2160p60.mp4", Made { size: (3840, 2160), rate: 60, secs: 8, sounds: 1, hevc: true, turned: 0 }),
            ("turned.mp4", Made { size: (640, 360), rate: 30, secs: 4, sounds: 1, hevc: false, turned: 90 }),
        ] {
            let path = film(name, &how);
            for round in 0..2 {
                let (before, held) = (crate::lean::holds(), dev.holds());
                let t = Instant::now();
                let start = Start { path: path.to_string_lossy().into_owned(), from: 0.0, plays: true, volume: 1.0, muted: true, rate: 1.0, again: false, silent: true };
                let e = Engine::new(dev.clone(), start, || {});
                let Ok(Tell::Open(facts)) = e.tells.recv_timeout(Duration::from_secs(5)) else { panic!("not opened") };
                println!("{name} {round}: open after {:.0?}: {facts:?}", t.elapsed());
                e.ask(Ask::Size(facts.size.0.min(2560), facts.size.0.min(2560) * facts.size.1 / facts.size.0));
                let Ok(Tell::Film(reel)) = e.tells.recv_timeout(Duration::from_secs(5)) else { panic!("no picture") };
                // It fills its room: the engine leaves a black line where the shape is not quite right.
                let board = render::glass::board::Board::new(&dev, (64, 64), 1.0).unwrap();
                let bitmap = board.reel(&reel).unwrap();
                for y in [0, reel.size.1 - 1] {
                    let px = board.fetch_solid(&bitmap, (reel.size.0 / 2, y, 1, 1)).unwrap();
                    assert!(px[0] > 60, "a black line at {y} of {:?}: {px:?}", reel.size);
                }
                println!("  first picture after {:.0?}", t.elapsed());
                let (t, cpu, n, at) = (Instant::now(), used(), e.shared.shown.load(Relaxed), e.shared.now());
                std::thread::sleep(Duration::from_secs(3));
                let s = t.elapsed().as_secs_f64();
                let pictures = e.shared.shown.load(Relaxed) - n;
                let due = ((e.shared.now() - at) * how.rate as f64).round() as u32;
                println!("  {pictures} pictures of {due} that were due: {} dropped", due.saturating_sub(pictures));
                println!("  {:.1} pictures a second, film ran {:.2} s in {s:.2} s, processor {:.1} % of one, memory {:.0} MB more, card {:.0} MB more", f64::from(e.shared.shown.load(Relaxed) - n) / s, e.shared.now() - at, (used() - cpu) / s / 10.0, mb(crate::lean::holds()) - mb(before), mb(dev.holds().0) - mb(held.0));
                e.ask(Ask::Pause);
                std::thread::sleep(Duration::from_millis(1800));
                let (t, cpu, n) = (Instant::now(), used(), e.shared.shown.load(Relaxed));
                std::thread::sleep(Duration::from_secs(1));
                println!("  paused: {} pictures, processor {:.2} % of one", e.shared.shown.load(Relaxed) - n, (used() - cpu) / t.elapsed().as_secs_f64() / 10.0);
                for (to, exact) in [(1.0, true), (2.52, true), (0.9, false), (1.9, false), (3.3, false), (0.5, true)] {
                    while e.tells.try_recv().is_ok() {}
                    let (t, n) = (Instant::now(), e.shared.shown.load(Relaxed));
                    e.ask(Ask::Seek(to, exact));
                    let done = matches!(e.tells.recv_timeout(Duration::from_secs(3)), Ok(Tell::Jumped(_)));
                    let said = t.elapsed();
                    while e.shared.shown.load(Relaxed) == n && t.elapsed() < Duration::from_secs(2) {
                        std::thread::sleep(Duration::from_millis(1));
                    }
                    println!("  jump to {to} exact {exact}: {done} after {said:.0?}, picture after {:.0?}, at {:.3}", t.elapsed(), e.shared.now());
                }
                for on in [true, true, false, false] {
                    e.ask(Ask::Step(on));
                    std::thread::sleep(Duration::from_millis(400));
                    println!("  step on {on}: {:.3}", e.shared.now());
                }
                e.ask(Ask::Sound(facts.sounds.last().map_or(0, |s| s.at)));
                e.ask(Ask::Seek(facts.long - 0.5, true));
                e.ask(Ask::Play);
                let ended = std::iter::from_fn(|| e.tells.recv_timeout(Duration::from_secs(4)).ok()).any(|t| matches!(t, Tell::Ended));
                println!("  ended: {ended}");
                e.end();
                std::thread::sleep(Duration::from_millis(300));
                println!("  closed: memory {:.0} MB more, card {:.0} MB more", mb(crate::lean::holds()) - mb(before), mb(dev.holds().0) - mb(held.0));
            }
        }
    }
}

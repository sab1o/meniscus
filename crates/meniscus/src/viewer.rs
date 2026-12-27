//! Our own window for pictures: as large as the picture, with all of its folder a key away.

mod layout;
mod marks;
mod page;
mod photo;
mod text;

pub use marks::Tool;

use crate::fileops::{self, File};
use crate::show::{self, Host, Page as _, READY, Show, aside, tell, whole};
use page::{Do, Page, Pick};
use photo::Photo;
pub use photo::known;
use render::Device;
use std::cell::RefCell;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::Duration;
use windows::Win32::Foundation::*;
use windows::Win32::System::Com::*;
use windows::Win32::System::Ole::{OleInitialize, OleUninitialize};
use windows::Win32::UI::HiDpi::*;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows_core::{HSTRING, Result, w};

/// For the pictures of the tests.
pub fn picture(path: &str) -> Option<shelldata::Image> {
    photo::read(path, 1920).map(|p| p.image)
}

/// The page without its window.
pub struct Film {
    pub page: Page,
}

impl Film {
    pub fn new(dev: &Device, size: (u32, u32), dark: bool, path: &str) -> Result<Self> {
        let path = &whole(path);
        let mut page = Page::new(dev, size, 1.0, dark, path)?;
        page.listed(beside(path));
        Ok(Self { page })
    }

    pub fn run(&mut self, seconds: f32, step: f32) -> Result<()> {
        self.roll(seconds, step, true)
    }

    /// The same while the hand does nothing.
    pub fn idle(&mut self, seconds: f32, step: f32) -> Result<()> {
        self.roll(seconds, step, false)
    }

    fn roll(&mut self, seconds: f32, step: f32, stirs: bool) -> Result<()> {
        for _ in 0..(seconds / step).ceil() as usize {
            for act in self.page.frame(step)?.1 {
                match act {
                    Do::Read(path, most) => {
                        let got = photo::read(&path, most);
                        self.page.loaded(path, most, got);
                    }
                    Do::Words(path) => self.page.words(&path, words_of(&path)),
                    _ => {}
                }
            }
            if stirs {
                self.page.stir();
            }
        }
        Ok(())
    }
}

/// Opens a picture in a window of its own.
pub fn open(path: &str) {
    crate::files::standby::opens(&["--view", path]);
}

/// The same, with the pen at hand.
pub fn edit(path: &str) {
    crate::files::standby::opens(&["--view", path, "--edit"]);
}

enum Got {
    Photo(String, u32, Option<Photo>),
    Frame(u64, String, shelldata::Image),
    List(Vec<String>),
    /// The words in this one; and how writing it went.
    Words(String, crate::ocr::Read),
    Saved(Option<String>),
}

struct Window {
    show: Show<Page>,
    send: Sender<Got>,
    get: Receiver<Got>,
    /// The one that plays is the one with this number.
    plays: Arc<AtomicU64>,
    rests: Arc<AtomicBool>,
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
        with(|w| w.rests.store(small, Relaxed));
    }
}

/// The pictures beside this one, in the order Files shows them.
fn beside(path: &str) -> Vec<String> {
    show::beside(path, known)
}

pub fn run(forced: Option<bool>, path: &str, edits: bool) -> Result<()> {
    let path = whole(path);
    let mut args = vec!["--view".to_string(), path.clone()];
    args.extend(edits.then(|| "--edit".to_string()));
    if crate::files::standby::hand(&args) {
        return Ok(());
    }
    // SAFETY: COM of this thread, for as long as its one window lives.
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        OleInitialize(None)?;
    }
    let (room, scale) = show::room();
    // The first picture is read while the window is made.
    let most = (room.0.max(room.1) as u32).div_ceil(640) * 640;
    let (send, get) = channel();
    let (first, to) = (path.clone(), send.clone());
    aside(0, move || drop(to.send(Got::Photo(first.clone(), most, photo::read(&first, most)))));
    let whole = photo::size(&path).map_or((900.0, 640.0), |s| (s.0 as f32, s.1 as f32));
    let (hwnd, size) = show::make(w!("meniscus.View"), "Pictures", Some(proc), forced, whole)?;
    let dev = Device::new()?;
    let mut page = Page::new(&dev, size, scale, show::dark(forced), &path)?;
    page.ui.still = !render::style::motion();
    page.edits = edits;
    // Most are there by now: the window opens with its picture.
    if let Ok(Got::Photo(p, n, got)) = get.recv_timeout(Duration::from_millis(250)) {
        page.loaded(p, n, got);
    }
    let list = (path.clone(), send.clone(), hwnd.0 as isize);
    aside(list.2, move || drop(list.1.send(Got::List(beside(&list.0)))));
    crate::opened::note(&path);
    let show = Show::new(&dev, hwnd, size, page, forced)?;
    WINDOW.with(|slot| *slot.borrow_mut() = Some(Window { show, send, get, plays: Arc::default(), rests: Arc::default() }));
    // SAFETY: our own window.
    unsafe { DragAcceptFiles(hwnd, true) };
    show::appear::<Here>(hwnd);
    // The first picture may have come after all.
    tell(hwnd.0 as isize);
    show::live();
    WINDOW.with(|slot| slot.borrow_mut().take());
    fileops::finish();
    // SAFETY: balances the above.
    unsafe { OleUninitialize() };
    Ok(())
}

impl Window {
    fn take(&mut self) {
        while let Ok(got) = self.get.try_recv() {
            let page = &mut self.show.page;
            match got {
                Got::Photo(path, most, photo) => page.loaded(path, most, photo),
                Got::Frame(n, path, image) if n == self.plays.load(Relaxed) => page.frame_of(&path, &image),
                Got::Frame(..) => {}
                Got::List(files) => page.listed(files),
                Got::Words(path, read) => page.words(&path, read),
                Got::Saved(file) => {
                    page.saved(file.as_deref());
                    if let Some(file) = file.filter(|f| !f.is_empty()) {
                        self.aside(move || Got::List(beside(&file)));
                    }
                }
            }
        }
        self.show.again();
    }

    /// Has something found out on a thread of its own.
    fn aside(&self, what: impl FnOnce() -> Got + Send + 'static) {
        let send = self.send.clone();
        aside(self.show.hwnd.0 as isize, move || drop(send.send(what())));
    }

    fn play(&self, path: String) {
        let n = self.plays.fetch_add(1, Relaxed) + 1;
        if path.is_empty() {
            return;
        }
        let (plays, rests, send, to) = (self.plays.clone(), self.rests.clone(), self.send.clone(), self.show.hwnd.0 as isize);
        aside(to, move || {
            photo::play(&path, &|| plays.load(Relaxed) == n, &|| rests.load(Relaxed), &|image| {
                let _ = send.send(Got::Frame(n, path.clone(), image));
                tell(to);
            });
        });
    }
}

pub(crate) fn wallpaper(path: String) {
    aside(0, move || {
        // SAFETY: COM of this thread.
        let _ = unsafe { CoCreateInstance::<_, IDesktopWallpaper>(&DesktopWallpaper, None, CLSCTX_ALL).and_then(|d| d.SetWallpaper(None, &HSTRING::from(&path))) };
    });
}

/// What a frame asked for, done with nothing borrowed.
fn settle(hwnd: HWND) {
    for act in with(|w| std::mem::take(&mut w.show.todo)).unwrap_or_default() {
        match act {
            Do::Win(what) => show::command::<Here>(hwnd, what),
            Do::Read(path, most) => {
                with(|w| {
                    w.aside(move || {
                        let got = photo::read(&path, most);
                        Got::Photo(path, most, got)
                    });
                });
            }
            Do::Words(path) => {
                with(|w| {
                    w.aside(move || {
                        let read = words_of(&path);
                        Got::Words(path, read)
                    });
                });
            }
            Do::Say(words) => fileops::say(&words),
            Do::Burn(path, burn, to) => {
                with(|w| {
                    w.aside(move || {
                        let _work = fileops::Work::new();
                        Got::Saved(burned(&path, &burn, to.as_deref()))
                    });
                });
            }
            Do::Play(path) => drop(with(|w| w.play(path))),
            Do::With(what, path) => match what {
                Pick::Copy => fileops::run(File::Copy, vec![path]),
                Pick::Path => fileops::run(File::Words(path), Vec::new()),
                Pick::With => fileops::run(File::OpenWith, vec![path]),
                Pick::About => fileops::run(File::Properties, vec![path]),
                Pick::Show => crate::open::reveal(&path),
                Pick::Wall => wallpaper(path),
                Pick::Delete => {
                    fileops::run(File::Delete, vec![path.clone()]);
                    // One that could not be thrown away is there again.
                    with(|w| {
                        w.aside(move || {
                            fileops::finish();
                            Got::List(beside(&path))
                        });
                    });
                }
                _ => {}
            },
        }
    }
}

extern "system" fn proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        READY => drop(with(Window::take)),
        WM_DROPFILES => open(&show::dropped(wparam)),
        _ => return show::proc::<Here>(hwnd, msg, wparam, lparam),
    }
    LRESULT(0)
}

/// A picture no larger than `most`, for a corner of something else.
pub fn small(path: &str, most: u32) -> Option<shelldata::Image> {
    photo::read(path, most).map(|p| p.image)
}

/// All of a picture: its pixels and its size.
pub fn read_whole(path: &str) -> Option<(Vec<u8>, u32, u32)> {
    let photo = photo::read(path, u32::MAX)?;
    Some((photo.image.bgra, photo.image.width, photo.image.height))
}

/// The words in a picture, where they stand in it.
pub fn words_of(path: &str) -> crate::ocr::Read {
    let Some(mut p) = photo::read(path, crate::ocr::most().min(4096)) else { return Default::default() };
    let (w, h) = (p.image.width, p.image.height);
    if p.clear {
        // Black letters on nothing would not be seen: they are read as on white.
        for c in p.image.bgra.chunks_exact_mut(4) {
            let under = 255 - c[3];
            c.iter_mut().for_each(|v| *v = v.saturating_add(under));
        }
    }
    let mut read = crate::ocr::screens(&p.image.bgra, (w, h), &[ui::Rect::new(0.0, 0.0, w as f32, h as f32)]);
    read.scale(p.whole.0 as f32 / w.max(1) as f32);
    read
}

/// The picture with what was written on it, into the file `to`, or onto the clipboard. Gives the file.
fn burned(path: &str, burn: &marks::Burn, to: Option<&str>) -> Option<String> {
    let (px, w, h) = read_whole(path)?;
    let (px, w, h) = burn.over(&px, w, h).ok()?;
    let Some(to) = to else {
        fileops::give_picture(&crate::snip::picture::png(&px, w, h).ok()?, w, h, &px);
        return Some(String::new());
    };
    let all = crate::snip::picture::packed(&px, w, h, matches!(crate::files::ending(to).as_str(), "jpg" | "jpeg")).ok()?;
    // Whole beside it first: a file is never left half written.
    let part = format!("{to}.part");
    std::fs::write(&part, all).ok()?;
    if std::fs::rename(&part, to).is_err() {
        let _ = std::fs::remove_file(&part);
        return None;
    }
    Some(to.to_string())
}

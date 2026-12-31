//! Instant replay: the last seconds of the main screen and of what the PC plays, kept in memory while that is turned
//! on, and saved as a film when a key asks for them. Nothing is written until then. The dock films, with the graphics
//! device it draws with: one of its own is 13 MB more on the card. After a crash a process of its own does.

mod chime;
mod film;
mod inbox;
mod strip;
mod heard;
mod rice;
mod save;
mod twin;
mod folder;

use crate::config::Config;
use film::{Film, How};
use heard::{Ear, Laid, Sounds};
use save::Clip;
use std::collections::VecDeque;
use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicIsize, Ordering::Relaxed};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::Media::MediaFoundation::{MF_VERSION, MFSTARTUP_LITE, MFShutdown, MFStartup};
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx};
use windows::Win32::System::DataExchange::COPYDATASTRUCT;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Performance::{QueryPerformanceCounter, QueryPerformanceFrequency};
use windows::Win32::System::SystemInformation::GetLocalTime;
use windows::Win32::System::Threading::{ABOVE_NORMAL_PRIORITY_CLASS, GetCurrentProcess, GetCurrentThread, GetPriorityClass, NORMAL_PRIORITY_CLASS, THREAD_PRIORITY_HIGHEST, INFINITE, OpenProcess, PROCESS_SYNCHRONIZE, SetThreadPriority, THREAD_PRIORITY_LOWEST, WaitForSingleObject};
use windows::Win32::UI::Shell::FOLDERID_Videos;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows_core::{PCWSTR, Result, w};

/// The seconds that can be kept, the lines of the picture (the last: those of the screen), the pictures a second, and
/// millions of bits a second.
pub const LONG: [u32; 2] = [5, 300];
const LINES: [u32; 4] = [720, 1080, 1440, u32::MAX];
const RATES: [u32; 3] = [30, 60, 120];
pub const BITS: [u32; 2] = [4, 40];
/// How long is kept now, in 100 ns: changing that alone loses nothing of what there is.
static KEEPS: AtomicI64 = AtomicI64::new(0);
/// How often the sounds are fetched.
const FETCH: Duration = Duration::from_millis(250);
/// Allow 300 s at the 40 Mbit/s setting's 1.5x peak plus the lead-in keyframe.
const MOST: usize = 2304 << 20;

/// What the thread that films hears.
pub enum Msg {
    Frame,
    Wants,
    Has,
    /// Apply a shorter window even if the screen has stopped changing.
    Trim,
    /// Write what is kept there, and say how that went.
    Save(PathBuf, Sender<Result<Duration>>),
    Stop,
}

/// The time by which Windows stamps pictures and sounds alike, in 100 ns.
pub fn now() -> i64 {
    let (mut n, mut a) = (0, 1);
    // SAFETY: two numbers; neither call fails on any Windows this runs on.
    unsafe {
        let _ = QueryPerformanceCounter(&mut n);
        let _ = QueryPerformanceFrequency(&mut a);
    }
    (i128::from(n) * 10_000_000 / i128::from(a)) as i64
}

use strip::Strip;

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// Pack encoder output directly into short runs. A keyframe always starts a new run.
/// Saves share them. Recording continues in a fresh run while the last one is in use.
#[derive(Default)]
struct Block {
    whole: bool,
    frames: Vec<(i64, usize)>,
    data: Strip,
}

impl Block {
    fn compact(&mut self) {
        self.frames.shrink_to_fit();
        self.data.compact();
    }

    fn packets(&self) -> impl Iterator<Item = (i64, bool, &[u8])> {
        self.frames.iter().enumerate().map(|(i, &(at, start))| {
            let data = self.data.all();
            let end = self.frames.get(i + 1).map_or(data.len(), |p| p.1);
            (at, i == 0 && self.whole, &data[start..end])
        })
    }
}

#[derive(Default)]
struct Reel {
    all: VecDeque<Arc<Block>>,
    bytes: usize,
}

impl Reel {
    fn add(&mut self, at: i64, whole: bool, data: &[u8], from: i64) {
        if self.all.is_empty() && !whole {
            return;
        }
        if whole || self.all.back_mut().and_then(Arc::get_mut).is_none_or(|b| b.data.all().len() >= 256 << 10) {
            if let Some(last) = self.all.back_mut().and_then(Arc::get_mut) {
                last.compact();
            }
            self.all.push_back(Arc::new(Block { whole, ..Block::default() }));
        }
        let block = Arc::get_mut(self.all.back_mut().unwrap()).unwrap();
        block.frames.push((at, block.data.all().len()));
        block.data.add(data);
        self.bytes += data.len();
        self.trim(from);
    }

    fn snapshot(&mut self) -> Vec<Arc<Block>> {
        if let Some(last) = self.all.back_mut().and_then(Arc::get_mut) {
            last.compact();
        }
        self.all.iter().cloned().collect()
    }

    fn next_key(&self) -> Option<(usize, i64)> {
        self.all.iter().enumerate().skip(1).find(|(_, b)| b.whole).map(|(i, b)| (i, b.frames[0].0))
    }

    fn trim(&mut self, from: i64) {
        while let Some((i, at)) = self.next_key() {
            if at > from && self.bytes < MOST {
                break;
            }
            for block in self.all.drain(..i) {
                self.bytes -= block.data.all().len();
            }
        }
    }
}

/// What is wanted of it.
#[derive(Clone, PartialEq, Debug)]
pub struct Wish {
    pub seconds: u32,
    pub how: How,
    pub sound: bool,
    /// Which microphone: empty for the one Windows uses.
    pub mic: Option<String>,
}

impl Wish {
    fn ticks(&self) -> i64 {
        i64::from(self.seconds) * 10_000_000
    }
}

/// This thread as any other of the PC, in a process that goes before them.
fn calmly() {
    // SAFETY: about this thread.
    let _ = unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_LOWEST) };
}

/// This thread before those of other programs, also in a process that does not go before them.
fn promptly() {
    // SAFETY: about this process and this thread.
    unsafe {
        if GetPriorityClass(GetCurrentProcess()) == NORMAL_PRIORITY_CLASS.0 {
            let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_HIGHEST);
        }
    }
}

/// Fetches what one device plays or hears until nobody can tell it anything any more. Told something, it has the chime
/// played, and listens past it for as long.
fn listens(mic: Option<&str>, to: &Sounds, told: &Receiver<()>) {
    // SAFETY: this thread's own; undone with it.
    let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
    let mut ear = None;
    // Something was plugged in or out. Where Windows does not tell, and while there is nothing to hear, it is looked for.
    let changed = Arc::new(AtomicBool::new(true));
    let tells = changed.clone();
    let watch = crate::mic::Watch::new(move || tells.store(true, Relaxed)).ok();
    let mut looked = Instant::now();
    let mut chimes: Option<Instant> = None;
    loop {
        let rings = match told.recv_timeout(FETCH) {
            Ok(()) => true,
            Err(RecvTimeoutError::Timeout) => false,
            Err(RecvTimeoutError::Disconnected) => break,
        };
        // The next one is there before this one goes: what the last heard until then is kept.
        let mut rest = None;
        if rings {
            if chimes.is_none() && let Ok(past) = Ear::open(mic, true) {
                rest = ear.replace(past).and_then(|e| e.take().ok()).flatten();
            }
            chimes = Some(Instant::now());
            chime::play();
        } else if chimes.is_some_and(|t| t.elapsed() > chime::LASTS) {
            chimes = None;
            if let Ok(all) = Ear::open(mic, false) {
                rest = ear.replace(all).and_then(|e| e.take().ok()).flatten();
            }
        }
        if let Some(s) = rest.filter(|s| !heard::silent(s)) {
            lock(to).push_back(Arc::new(Laid::new(s)));
        }
        if chimes.is_none() && (changed.swap(false, Relaxed) || (watch.is_none() || ear.is_none()) && looked.elapsed() > Duration::from_secs(2)) {
            looked = Instant::now();
            if ear.as_ref().is_some_and(Ear::moved) {
                ear = None;
            }
            if ear.is_none() {
                ear = Ear::open(mic, false).ok();
            }
        }
        let Some(got) = ear.as_ref().map(Ear::take) else { continue };
        // Pack before taking the save thread's lock.
        let sound = match got {
            Ok(Some(s)) if !heard::silent(&s) => Some(Arc::new(Laid::new(s))),
            Err(_) => {
                ear = None;
                changed.store(true, Relaxed);
                None
            }
            _ => None,
        };
        let from = now() - KEEPS.load(Relaxed);
        let mut all = lock(to);
        while all.front().is_some_and(|s| s.ends() < from - film::WHOLE - 100_000) {
            all.pop_front();
        }
        all.extend(sound);
    }
}

/// Films until it is told to stop. An error: the screen is not what it was, or cannot be filmed.
/// `shared`: the device the windows of this process draw with.
fn film(wish: Wish, shared: Option<render::Device>, to: &inbox::Post, from: &inbox::Inbox) -> Result<()> {
    KEEPS.store(wish.ticks(), Relaxed);
    let mut film = Film::begin(wish.how, to, shared)?;
    let mut reel = Reel::default();
    let mut ears: Vec<(Sounds, Sender<()>)> = Vec::new();
    let mut rings: Option<Sender<()>> = None;
    for ear in [wish.sound.then_some(None), wish.mic.map(Some)].into_iter().flatten() {
        let (kept, (stop, stops)) = (Sounds::default(), channel());
        if ear.is_none() {
            rings = Some(stop.clone());
        }
        let into = kept.clone();
        let _ = std::thread::Builder::new().name("ear".into()).spawn(move || listens(ear.as_deref(), &into, &stops));
        ears.push((kept, stop));
    }
    loop {
        let trim = reel.next_key().map(|(_, at)| at + KEEPS.load(Relaxed));
        match from.next(film.deadline(), trim)? {
            Msg::Trim => {
                reel.trim(now() - KEEPS.load(Relaxed));
                film.tidy();
            }
            Msg::Frame => film.frame()?,
            Msg::Wants => film.wants()?,
            Msg::Has => film.has(&mut reel, now() - KEEPS.load(Relaxed))?,
            Msg::Save(path, tell) => {
                let until = now();
                reel.trim(until - KEEPS.load(Relaxed));
                let clip = film.kind().map(|kind| Clip { kind, film: reel.snapshot(), sounds: ears.iter().map(|e| lock(&e.0).iter().cloned().collect::<Vec<Arc<Laid>>>()).collect(), until });
                let rings = rings.clone();
                // The next pictures do not wait for the disk.
                let _ = std::thread::Builder::new().name("save".into()).spawn(move || {
                    calmly();
                    // SAFETY: this thread's own.
                    let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
                    let long = |c: &Clip| Duration::from_micros(c.film.first().map_or(0, |p| (c.until - p.frames[0].0).max(0) / 10) as u64);
                    let saved = clip.and_then(|c| c.save(&path).map(|()| long(&c)));
                    let rung = saved.is_ok() && Config::load().replay_chime;
                    let _ = tell.send(saved);
                    if rung && rings.is_none_or(|r| r.send(()).is_err()) {
                        chime::play();
                    }
                });
            }
            Msg::Stop => return Ok(()),
        }
    }
}

/// What films need of Windows, for as long as it lives.
pub struct Ready;

impl Ready {
    pub fn new() -> Result<Self> {
        // SAFETY: ended when this is dropped.
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            MFStartup(MF_VERSION, MFSTARTUP_LITE)?;
        }
        Ok(Self)
    }
}

impl Drop for Ready {
    fn drop(&mut self) {
        // SAFETY: begun in `new`.
        let _ = unsafe { MFShutdown() };
    }
}

#[cfg(not(test))]
const CLASS: PCWSTR = w!("meniscus.Replay");
/// Beside a Meniscus that runs.
#[cfg(test)]
const CLASS: PCWSTR = w!("meniscus.Replay.Test");
/// The argument that starts the process which films.
pub const RUN: &str = "--replay";
/// To its window: the path of the film that is asked for. It answers once that is there.
const ASKED: usize = 7;
/// Filming that ends sooner than this did not work.
const WORKS: Duration = Duration::from_secs(10);
/// A screen that cannot be filmed is not tried for ever.
const TRIES: u32 = 5;

/// The dock's side: whether it is wanted, whether somebody sees to it, and whether a film is being saved.
static ON: AtomicBool = AtomicBool::new(false);
static KEPT: AtomicBool = AtomicBool::new(false);
static SAVING: AtomicBool = AtomicBool::new(false);
/// The dock was started again after a crash: whatever that was, it is not to happen to the dock twice.
static APART: AtomicBool = AtomicBool::new(false);
/// This process films beside its windows.
static JOINED: AtomicBool = AtomicBool::new(false);

/// The argument that tells the dock so.
pub const ALONE: &str = "--apart";

pub fn apart() {
    APART.store(true, Relaxed);
}

pub use strip::kept;

pub fn joined() -> bool {
    JOINED.load(Relaxed)
}

/// Films in this process until it is not wanted any more, or cannot.
fn here() -> Result<()> {
    struct Joined;
    impl Drop for Joined {
        fn drop(&mut self) {
            JOINED.store(false, Relaxed);
            crate::boot::hurry(false);
        }
    }
    JOINED.store(true, Relaxed);
    let _joined = Joined;
    // What the card's driver does for a film it does on threads of its own, which only the whole process can put
    // before those of a game. At the pace of all others half of the pictures were lost behind one.
    crate::boot::hurry(true);
    run(None)
}

pub fn on() -> bool {
    ON.load(Relaxed)
}

pub fn saving() -> bool {
    SAVING.load(Relaxed)
}

impl How {
    fn of(c: &Config) -> Self {
        Self { rate: RATES[c.replay_rate.min(2)], lines: LINES[c.replay_lines.min(3)], bits: c.replay_bits.clamp(BITS[0], BITS[1]) * 1_000_000, small: c.replay_small }
    }
}

/// How much of the graphics card's video encoder filming takes while the screen moves, in percent: it goes with the
/// dots filmed in a second. Measured with `dev/costs.ps1` on an RTX 5070, within a point of each setting.
pub fn effort(c: &Config, screen: &Screen) -> f32 {
    let how = How::of(c);
    let (w, h) = how.size(screen.size);
    let dots = w as f32 * h as f32 * how.rate.min(screen.rate) as f32 / 1e6;
    (0.3 + dots * if how.small { 0.040 } else { 0.044 }).clamp(1.0, 100.0)
}

/// The screen that is filmed: its size in pixels, and how many pictures a second it shows.
#[derive(Clone, Copy)]
pub struct Screen {
    pub size: (u32, u32),
    pub rate: u32,
}

impl Screen {
    pub fn main() -> Self {
        use windows::Win32::UI::WindowsAndMessaging::{GetSystemMetrics, SM_CXSCREEN, SM_CYSCREEN};
        // SAFETY: plain queries.
        let (w, h) = unsafe { (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN)) };
        let rate = crate::window::hz(windows::Win32::Foundation::RECT { left: 0, top: 0, right: 1, bottom: 1 });
        Self { size: (w.max(1) as u32, h.max(1) as u32), rate: rate.round() as u32 }
    }

    /// How many lines a clip of it can have, the last one its own: nothing is offered that comes to the same.
    pub fn sizes(&self) -> Vec<String> {
        let own = self.size.1;
        let fewer = LINES.iter().filter(|l| **l < own).map(|l| format!("{l}p"));
        fewer.chain([if own == 2160 { "4K".into() } else { format!("{own}p") }]).collect()
    }

    /// Which of [`Self::sizes`] is chosen, and what is kept of a choice.
    pub fn size_at(&self, kept: usize) -> usize {
        kept.min(self.sizes().len() - 1)
    }

    pub fn size_kept(&self, at: usize) -> usize {
        if at + 1 >= self.sizes().len() { LINES.len() - 1 } else { at }
    }

    /// The rates it can fill; one of 59 a second counts as 60.
    pub fn rates(&self) -> Vec<String> {
        RATES.iter().enumerate().filter(|(i, r)| *i == 0 || **r <= self.rate + 2).map(|(_, r)| r.to_string()).collect()
    }

    /// The most that can be chosen here.
    pub fn most(&self) -> f32 {
        effort(&Config { replay_lines: 3, replay_rate: self.rates().len() - 1, replay_small: false, ..Config::default() }, self)
    }
}

/// The most memory a clip can ask for.
pub fn most_held() -> u32 {
    holds(&Config { replay_bits: BITS[1], replay_seconds: LONG[1], replay_sound: true, replay_mic: true, ..Config::default() })
}

impl Wish {
    fn of(c: &Config) -> Option<Self> {
        let how = How::of(c);
        c.replay.then_some(Self { seconds: c.replay_seconds.clamp(LONG[0], LONG[1]), how, sound: c.replay_sound, mic: c.replay_mic.then(|| c.replay_ear.clone()) })
    }
}

/// Estimated payload in decimal MB at target bitrate, before lossless audio compression.
pub fn holds(c: &Config) -> u32 {
    // Two bytes for each of two ears, 48,000 times a second.
    let sounds = (u32::from(c.replay_sound) + u32::from(c.replay_mic)) * 192;
    ((c.replay_bits * 125 + sounds) * c.replay_seconds).div_ceil(5000) * 5
}

/// Where a length stands on its slider: single seconds up to a minute in the first half, then steps of five.
pub fn spot(seconds: u32) -> f32 {
    let (s, [least, most]) = (seconds as f32, LONG.map(|l| l as f32));
    if s <= 60.0 { 0.5 * (s - least) / (60.0 - least) } else { 0.5 + 0.5 * (s - 60.0) / (most - 60.0) }
}

pub fn at_spot(x: f32) -> u32 {
    let [least, most] = LONG.map(|l| l as f32);
    let x = x.clamp(0.0, 1.0);
    if x <= 0.5 { (least + x * 2.0 * (60.0 - least)).round() as u32 } else { ((60.0 + (x - 0.5) * 2.0 * (most - 60.0)) / 5.0).round() as u32 * 5 }
}

/// A length in words: `45 s`, `1 min 30 s`.
pub fn said(seconds: u32) -> String {
    match (seconds / 60, seconds % 60) {
        (0, s) => format!("{s} s"),
        (m, 0) => format!("{m} min"),
        (m, s) => format!("{m} min {s} s"),
    }
}

/// Millions of bits a second, and their place on the slider.
pub fn bits_spot(bits: u32) -> f32 {
    (bits.clamp(BITS[0], BITS[1]) - BITS[0]) as f32 / (BITS[1] - BITS[0]) as f32
}

pub fn bits_at(x: f32) -> u32 {
    BITS[0] + (x.clamp(0.0, 1.0) * (BITS[1] - BITS[0]) as f32).round() as u32
}

/// In the dock: starts the process that films where it is wanted. That one ends by itself where it is not.
pub fn settings(c: &Config) {
    crate::keys::clips_with(if c.replay { c.replay_keys } else { 0 });
    ON.store(c.replay, Relaxed);
    if !c.replay || cfg!(test) || KEPT.swap(true, Relaxed) {
        return;
    }
    let _ = std::thread::Builder::new().name("replay".into()).spawn(|| {
        let mut short = 0;
        while on() {
            let begun = Instant::now();
            // Once in here; where that does not work, as it always did.
            if short == 0 && !APART.load(Relaxed) {
                let _ = here();
                if !on() {
                    break;
                }
                if begun.elapsed() < WORKS {
                    short = 1;
                }
                std::thread::sleep(Duration::from_secs(1));
                continue;
            }
            let Some(exe) = std::env::current_exe().ok() else { break };
            // Before a game that has the processor to itself: behind it not one picture was filmed. It takes next to
            // nothing of it; what does take some, saving, goes at the pace of all others (`calmly`).
            let child = std::process::Command::new(exe).args([RUN, crate::stay::WITH, &std::process::id().to_string()]).creation_flags(ABOVE_NORMAL_PRIORITY_CLASS.0).spawn();
            let Ok(mut child) = child else { break };
            let _ = child.wait();
            if !on() {
                break;
            }
            short = if begun.elapsed() < WORKS { short + 1 } else { 0 };
            if short == 3 {
                crate::toast::clip_card("Instant Replay could not start", "The graphics card of this screen cannot record it.", None);
                break;
            }
            std::thread::sleep(Duration::from_secs(1));
        }
        KEPT.store(false, Relaxed);
    });
}

/// A name that is free, by the time, in Videos > Replays.
fn place(front: isize) -> Option<PathBuf> {
    let folder = PathBuf::from(crate::files::known(&FOLDERID_Videos)?).join("Replays");
    std::fs::create_dir_all(&folder).ok()?;
    let folder = folder::choose(&folder, folder::app(HWND(front as _)).as_deref());
    // SAFETY: a plain query.
    let t = unsafe { GetLocalTime() };
    let name = format!("Replay {}-{:02}-{:02} {:02}{:02}{:02}", t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond);
    std::iter::once(folder.join(format!("{name}.mp4"))).chain((2..99).map(|n| folder.join(format!("{name} ({n}).mp4")))).find(|p| !p.exists())
}

/// In the dock: the keys were pressed. Saves the film and says so.
pub fn save() {
    if !on() || SAVING.swap(true, Relaxed) {
        return;
    }
    // Remember the foreground before a notification or another app takes focus.
    let front = unsafe { GetForegroundWindow() }.0 as isize;
    std::thread::spawn(move || {
        let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        match ask(front) {
            Some((path, tenths)) => {
                let mb = std::fs::metadata(&path).map_or(0, |m| m.len()) as f64 / 1_000_000.0;
                crate::toast::clip_card("Replay saved", &format!("{} \u{b7} {mb:.0} MB", said((tenths as u32 + 5) / 10)), Some(&path.to_string_lossy()));
            }
            None => crate::toast::clip_card("Replay not saved", "Nothing was recorded yet. Try again in a few seconds.", None),
        }
        SAVING.store(false, Relaxed);
    });
}

fn ask(front: isize) -> Option<(PathBuf, usize)> {
    let path = place(front)?;
    let tenths = tell(&path);
    (tenths > 0).then_some((path, tenths))
}

/// Has the film written there, and says how long it is, in tenths of a second. 0: there is none.
fn tell(path: &std::path::Path) -> usize {
    let told: Vec<u16> = path.to_string_lossy().encode_utf16().collect();
    let data = COPYDATASTRUCT { dwData: ASKED, cbData: (told.len() * 2) as u32, lpData: told.as_ptr().cast_mut().cast() };
    let mut tenths = 0;
    // SAFETY: a lookup, and a message whose data lives until it is answered.
    unsafe {
        if let Ok(to) = FindWindowW(CLASS, None) {
            SendMessageTimeoutW(to, WM_COPYDATA, WPARAM(0), LPARAM(&raw const data as isize), SMTO_ABORTIFHUNG, 20_000, Some(&mut tenths));
        }
    }
    tenths
}

/// The process that films: to its thread, what is wanted now, and how to reach it.
struct Host {
    wish: Mutex<Option<Wish>>,
    to: Mutex<Option<inbox::Post>>,
}

static HOST: Host = Host { wish: Mutex::new(None), to: Mutex::new(None) };

/// Its window, for the timers below.
static HERE: AtomicIsize = AtomicIsize::new(0);
/// The wishes changed: it films anew once they stay as they are, not at every step of a slider.
const CHANGED: usize = 1;
/// What was only needed to begin, or to save, is handed back.
const TRIM: usize = 2;

fn timer(which: usize, after: u32) {
    // SAFETY: a timer of our own window.
    unsafe { SetTimer(Some(HWND(HERE.load(Relaxed) as _)), which, after, None) };
}

/// Films anew: with other wishes, or another screen.
fn anew() {
    if let Some(to) = &*lock(&HOST.to) {
        let _ = to.send(Msg::Stop);
    }
}

/// Films until it is not wanted any more, or cannot.
fn films() {
    promptly();
    let mut short = 0;
    if let Ok(_ready) = Ready::new() {
        while short < TRIES {
            let Some(wish) = lock(&HOST.wish).clone() else { break };
            let Ok((to, from)) = inbox::pair() else { break };
            *lock(&HOST.to) = Some(to.clone());
            let begun = Instant::now();
            timer(TRIM, 4000);
            // The end of a screen, or of its size, is no failure: it begins again with the one there is.
            let shared = (joined() && short == 0).then(render::Device::new).and_then(Result::ok);
            if film(wish, shared, &to, &from).is_err() {
                short = if begun.elapsed() < WORKS { short + 1 } else { 0 };
                std::thread::sleep(Duration::from_millis(700));
            }
        }
    }
    *lock(&HOST.to) = None;
}

unsafe extern "system" fn proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    // SAFETY: the messages of our own window, with what Windows says they carry.
    unsafe {
        if msg == crate::config::changed() && msg != 0 {
            let wish = Wish::of(&Config::load());
            let was = std::mem::replace(&mut *lock(&HOST.wish), wish.clone());
            if wish.is_none() {
                PostQuitMessage(0);
            } else if let (Some(was), Some(wish)) = (was, wish)
                && was != wish
            {
                KEEPS.store(wish.ticks(), Relaxed);
                if (Wish { seconds: wish.seconds, ..was }) != wish {
                    timer(CHANGED, 700);
                } else if let Some(to) = &*lock(&HOST.to) {
                    let _ = to.send(Msg::Trim);
                }
            }
            return LRESULT(0);
        }
        match msg {
            WM_COPYDATA => {
                let data = &*(lparam.0 as *const COPYDATASTRUCT);
                if data.dwData != ASKED || data.lpData.is_null() {
                    return LRESULT(0);
                }
                let path = PathBuf::from(String::from_utf16_lossy(std::slice::from_raw_parts(data.lpData.cast::<u16>(), data.cbData as usize / 2)));
                let (say, said) = channel();
                let sent = lock(&HOST.to).as_ref().is_some_and(|to| to.send(Msg::Save(path, say)).is_ok());
                let long = sent.then(|| said.recv_timeout(Duration::from_secs(18)).ok()?.ok()).flatten();
                timer(TRIM, 2000);
                LRESULT(long.map_or(0, |l| (l.as_millis() / 100).max(1) as isize))
            }
            WM_TIMER => {
                let _ = KillTimer(Some(hwnd), wparam.0);
                match wparam.0 {
                    CHANGED => anew(),
                    TRIM => crate::lean::shed(),
                    _ => {}
                }
                LRESULT(0)
            }
            WM_DISPLAYCHANGE => {
                anew();
                LRESULT(0)
            }
            WM_DESTROY => {
                PostQuitMessage(0);
                LRESULT(0)
            }
            _ => DefWindowProcW(hwnd, msg, wparam, lparam),
        }
    }
}

/// Films, for as long as the dock `with` lives and it is wanted.
pub fn run(with: Option<u32>) -> Result<()> {
    *lock(&HOST.wish) = Wish::of(&Config::load());
    // SAFETY: a window of our own that is never shown, and its messages; the dock's handle ends with the process.
    unsafe {
        if lock(&HOST.wish).is_none() || FindWindowW(CLASS, None).is_ok() {
            return Ok(());
        }
        let instance = GetModuleHandleW(None)?;
        RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(proc), hInstance: instance.into(), lpszClassName: CLASS, ..Default::default() });
        // One among the windows of the desktop, so that it hears of new screens and settings.
        let hwnd = CreateWindowExW(WS_EX_TOOLWINDOW, CLASS, None, WS_POPUP, 0, 0, 0, 0, None, None, Some(instance.into()), None)?;
        let to = hwnd.0 as isize;
        HERE.store(to, Relaxed);
        if let Some(dock) = with {
            std::thread::spawn(move || {
                if let Ok(dock) = OpenProcess(PROCESS_SYNCHRONIZE, false, dock) {
                    WaitForSingleObject(dock, INFINITE);
                }
                let _ = PostMessageW(Some(HWND(to as _)), WM_CLOSE, WPARAM(0), LPARAM(0));
            });
        }
        let films = std::thread::Builder::new().name("films".into()).spawn(move || {
            films();
            let _ = PostMessageW(Some(HWND(to as _)), WM_CLOSE, WPARAM(0), LPARAM(0));
        })?;
        let mut m = MSG::default();
        while GetMessageW(&mut m, None, 0, 0).as_bool() {
            DispatchMessageW(&m);
        }
        *lock(&HOST.wish) = None;
        // Again until it hears: it may be about to begin.
        while !films.is_finished() {
            anew();
            std::thread::sleep(Duration::from_millis(20));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_reel_holds_what_was_asked_and_begins_whole() {
        let mut r = Reel::default();
        r.add(0, false, &[0], 0);
        assert!(r.all.is_empty());
        for at in 1..=100 {
            r.add(at, at % 10 == 0, &[at as u8; 10], at - 25);
        }
        let saved = r.snapshot();
        assert_eq!(r.bytes, 310);
        r.add(101, false, &[0; 10], 75);
        r.trim(10_000);
        assert_eq!(r.bytes, 20);
        assert_eq!(r.all[0].frames[0].0, 100);
        let packets: Vec<_> = saved.iter().flat_map(|b| b.packets()).collect();
        assert_eq!(packets.len(), 31);
        for (i, (at, whole, data)) in packets.into_iter().enumerate() {
            assert_eq!((at, whole), (70 + i as i64, i % 10 == 0));
            assert_eq!(data, &[at as u8; 10]);
        }
    }

    #[test]
    fn a_full_replay_keeps_every_encoded_byte_and_shares_it_during_save() {
        let mut r = Reel::default();
        for i in 0..=32 * 60 {
            r.add(i, i % 120 == 0, &[i as u8; 25000], i - 30 * 60);
        }
        let saved = r.snapshot();
        assert!(Arc::ptr_eq(&saved[0], &r.all[0]));
        assert_eq!(r.bytes, 1801 * 25000);
        assert_eq!(saved.iter().flat_map(|b| b.packets()).count(), 1801);
        for (i, (at, key, data)) in saved.iter().flat_map(|b| b.packets()).enumerate() {
            assert_eq!(at, 120 + i as i64);
            assert_eq!(key, i % 120 == 0);
            assert!(data.iter().all(|v| *v == at as u8));
        }
        assert!(MOST > 302 * 60_000_000usize / 8);
    }

    /// Supply a 34-second 60 fps H.264 test pattern with a keyframe every 120 frames, no B frames.
    #[test]
    #[ignore = "requires a synthetic MP4 in MENISCUS_REPLAY_FIXTURE"]
    fn synthetic_replay_export() {
        use windows::Win32::Media::MediaFoundation::*;
        use windows_core::HSTRING;
        let src = PathBuf::from(std::env::var_os("MENISCUS_REPLAY_FIXTURE").unwrap());
        let dst = src.with_extension("replay.mp4");
        assert!(!dst.exists());
        let _ready = Ready::new().unwrap();
        let mut reel = Reel::default();
        // SAFETY: read only the fixture. Each sample is borrowed until its buffer is unlocked.
        let kind = unsafe {
            let reader = MFCreateSourceReaderFromURL(&HSTRING::from(src.as_path()), None).unwrap();
            let kind = reader.GetNativeMediaType(0, 0).unwrap();
            loop {
                let (mut flags, mut at, mut sample) = (0, 0, None);
                reader.ReadSample(0, 0, None, Some(&mut flags), Some(&mut at), Some(&mut sample)).unwrap();
                if flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0 { break; }
                let Some(sample) = sample else { continue };
                let key = sample.GetUINT32(&MFSampleExtension_CleanPoint).unwrap_or(0) != 0;
                let b = sample.ConvertToContiguousBuffer().unwrap();
                let (mut data, mut n) = (std::ptr::null_mut(), 0);
                b.Lock(&mut data, None, Some(&mut n)).unwrap();
                reel.add(at, key, std::slice::from_raw_parts(data, n as usize), at - 300_000_000);
                b.Unlock().unwrap();
            }
            kind
        };
        reel.trim(40_000_000);
        let film = reel.snapshot();
        assert_eq!(film.iter().map(|b| b.frames.len()).sum::<usize>(), 1800);
        let sounds = [13i16, 97].map(|step| (0..120).map(|i| {
            let px = (0..24000).map(|n| (n as i16).wrapping_mul(step) / 4).collect();
            Arc::new(Laid::new(heard::Sound { at: 40_000_000 + i * 2_500_000, px }))
        }).collect()).into();
        let clip = Clip { kind, film, sounds, until: 340_000_000 };
        let t = Instant::now();
        clip.save(&dst).unwrap();
        println!("{} video bytes in {} blocks, saved in {:?}", reel.bytes, reel.all.len(), t.elapsed());
    }

    #[test]
    fn what_it_says_of_itself() {
        assert_eq!([7, 60, 90, 300].map(said), ["7 s", "1 min", "1 min 30 s", "5 min"]);
        for s in (5..=60).chain((65..=300).step_by(5)) {
            assert_eq!(at_spot(spot(s)), s);
        }
        let mut c = Config::default();
        assert_eq!(Wish::of(&c), None, "off until it is wanted");
        assert_eq!((holds(&c), holds(&Config { replay_bits: 12, ..Config::default() })), (40, 55));
        // As measured: 1.3, 2.6, 5.1, 3.0, 6.1 and 10.7 %; HEVC 4.8 and 10.1.
        let here = Screen { size: (1920, 1080), rate: 165 };
        let of = |lines, rate, small| effort(&Config { replay_lines: lines, replay_rate: rate, replay_small: small, ..Config::default() }, &here).round() as u32;
        assert_eq!([of(0, 0, false), of(0, 1, false), of(0, 2, false), of(1, 0, false), of(1, 1, false), of(1, 2, false), of(1, 1, true), of(1, 2, true)], [2, 3, 5, 3, 6, 11, 5, 10]);
        assert_eq!(of(2, 1, false), of(1, 1, false), "no more than the screen has");
        // Nothing is offered twice, and what was kept from another screen still stands somewhere.
        let on = |w, h, rate| Screen { size: (w, h), rate };
        assert_eq!((here.sizes(), here.rates()), (vec!["720p".to_string(), "1080p".into()], vec!["30".to_string(), "60".into(), "120".into()]));
        assert_eq!(on(2560, 1440, 59).sizes(), ["720p", "1080p", "1440p"]);
        assert_eq!(on(2560, 1440, 59).rates(), ["30", "60"]);
        assert_eq!(on(3840, 2160, 60).sizes(), ["720p", "1080p", "1440p", "4K"]);
        assert_eq!(on(1280, 720, 24).sizes(), ["720p"]);
        assert_eq!((0..4).map(|k| here.size_at(k)).collect::<Vec<_>>(), [0, 1, 1, 1]);
        for s in [here, on(3840, 2160, 60), on(1280, 720, 60)] {
            assert!((0..s.sizes().len()).all(|i| s.size_at(s.size_kept(i)) == i));
        }
        assert_eq!(here.most().round(), 11.0);
        (c.replay, c.replay_seconds, c.replay_lines, c.replay_rate, c.replay_bits) = (true, 47, 0, 2, 8);
        assert_eq!(Wish::of(&c), Some(Wish { seconds: 47, how: How { rate: 120, lines: 720, bits: 8_000_000, small: true }, sound: true, mic: None }));
        (c.replay_mic, c.replay_ear) = (true, "one".into());
        assert_eq!(Wish::of(&c).and_then(|w| w.mic).as_deref(), Some("one"));
    }

    /// `cargo test -- --ignored --nocapture a_replay_is_filmed`: films the screen for some seconds, saves it, looks at
    /// the file's measures alone and deletes it.
    #[test]
    #[ignore = "films the screen for a moment"]
    fn a_replay_is_filmed() {
        use windows::Win32::Media::MediaFoundation::*;
        use windows_core::HSTRING;
        let _ready = Ready::new().unwrap();
        let mb = |b: u64| b as f64 / 1048576.0;
        let before = crate::lean::holds();
        let wish = Wish { seconds: 15, how: How { rate: 60, lines: 1080, bits: 12_000_000, small: std::env::var_os("HEVC").is_some() }, sound: true, mic: None };
        let (to, from) = inbox::pair().unwrap();
        let tell = to.clone();
        let films = std::thread::spawn(move || {
            let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
            film(wish, None, &tell, &from)
        });
        let used = || {
            let (mut a, mut b, mut k, mut u) = Default::default();
            // SAFETY: plain queries of this process.
            unsafe { windows::Win32::System::Threading::GetProcessTimes(windows::Win32::System::Threading::GetCurrentProcess(), &mut a, &mut b, &mut k, &mut u).unwrap() };
            let t = |f: windows::Win32::Foundation::FILETIME| (u64::from(f.dwHighDateTime) << 32 | u64::from(f.dwLowDateTime)) as f64 / 10_000.0;
            t(k) + t(u)
        };
        std::thread::sleep(Duration::from_secs(2));
        let (t, cpu) = (Instant::now(), used());
        std::thread::sleep(Duration::from_secs(6));
        println!("processor {:.2} % of all, holds {:.1} MB more", (used() - cpu) / t.elapsed().as_secs_f64() / 10.0 / std::thread::available_parallelism().unwrap().get() as f64, mb(crate::lean::holds()) - mb(before));
        let path = std::env::temp_dir().join(format!("meniscus-replay-test-{}.mp4", std::process::id()));
        let (say, said) = channel();
        let t = Instant::now();
        to.send(Msg::Save(path.clone(), say)).unwrap();
        let long = said.recv_timeout(Duration::from_secs(20)).expect("an answer");
        println!("saved in {:.0?}: {long:?}, {:.2} MB", t.elapsed(), std::fs::metadata(&path).map_or(0.0, |m| mb(m.len())));
        let _ = to.send(Msg::Stop);
        println!("filming ended with {:?}", films.join().unwrap());
        // SAFETY: reads our own file.
        let seen = unsafe {
            (|| -> Result<_> {
                let r = MFCreateSourceReaderFromURL(&HSTRING::from(path.as_path()), None)?;
                let mut out = Vec::new();
                for s in 0..2u32 {
                    let Ok(t) = r.GetNativeMediaType(s, 0) else { continue };
                    let (mut n, mut last) = (0, 0);
                    loop {
                        let (mut flags, mut at, mut sample) = (0, 0, None);
                        r.ReadSample(s, 0, None, Some(&mut flags), Some(&mut at), Some(&mut sample))?;
                        if flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0 {
                            break;
                        }
                        (n, last) = (n + 1, at);
                    }
                    out.push((t.GetGUID(&MF_MT_SUBTYPE)?, t.GetUINT64(&MF_MT_FRAME_SIZE).map(|v| (v >> 32, v & 0xffff_ffff)).ok(), n, last as f64 / 1e7));
                }
                Ok(out)
            })()
        };
        let _ = std::fs::remove_file(&path);
        println!("{seen:?}");
        let (long, seen) = (long.unwrap(), seen.unwrap());
        assert!(long.as_secs_f32() > 6.0 && long.as_secs_f32() < 9.0);
        let film = seen.iter().find(|s| [MFVideoFormat_H264, MFVideoFormat_HEVC].contains(&s.0)).expect("a film");
        assert!(film.2 > 1);
    }

    /// The dock's own way: in this process, with the device of its windows, saved by a message, and ended by the switch.
    #[test]
    #[ignore = "films the screen for some seconds and keeps nothing of it"]
    fn films_beside_the_windows() {
        use windows::Win32::Media::MediaFoundation::*;
        let dev = render::Device::new().unwrap();
        let before = dev.holds().0;
        // SAFETY: about this thread.
        let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        Config::change(|c| (c.replay, c.replay_seconds, c.replay_sound, c.replay_mic, c.replay_rate) = (true, 20, false, false, 1));
        film::tests::moves();
        let films = std::thread::spawn(|| here().is_ok());
        let begun = Instant::now();
        // It is trimmed as at the end of each animation meanwhile, which must cost no picture.
        while begun.elapsed() < Duration::from_secs(6) {
            std::thread::sleep(Duration::from_millis(300));
            dev.trim();
            crate::lean::shed();
        }
        assert!(joined());
        println!("the film takes {:.1} MB of the card beside the windows", (dev.holds().0 - before) as f64 / 1048576.0);
        let path = std::env::temp_dir().join("meniscus-joined.mp4");
        let tenths = tell(&path);
        let size = std::fs::metadata(&path).map_or(0, |m| m.len());
        // SAFETY: reads our own file.
        let pictures = unsafe {
            MFStartup(MF_VERSION, MFSTARTUP_LITE).unwrap();
            let r = MFCreateSourceReaderFromURL(&windows_core::HSTRING::from(path.as_path()), None).unwrap();
            let (mut n, mut longest, mut was) = (0, 0, None);
            loop {
                let (mut flags, mut at, mut sample) = (0, 0, None);
                r.ReadSample(MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32, 0, None, Some(&mut flags), Some(&mut at), Some(&mut sample)).unwrap();
                if flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0 {
                    break;
                }
                (n, longest, was) = (n + 1, longest.max(was.map_or(0, |w| at - w)), Some(at));
            }
            println!("{n} pictures, longest gap {} ms", longest / 10_000);
            n
        };
        let _ = std::fs::remove_file(&path);
        println!("{} ms after it began: {tenths} tenths of a second, {size} bytes", begun.elapsed().as_millis());
        Config::change(|c| c.replay = false);
        // SAFETY: to the window of our own film.
        unsafe { PostMessageW(FindWindowW(CLASS, None).ok(), crate::config::changed(), WPARAM(0), LPARAM(0)) }.unwrap();
        assert!(films.join().unwrap() && !joined());
        // The windows draw on with the same device.
        dev.with_dxgi(|| Ok(())).unwrap();
        println!("given back but for {:.1} MB", (dev.holds().0 as f64 - before as f64) / 1048576.0);
        assert!(pictures > 300 && tenths > 40);
    }
}

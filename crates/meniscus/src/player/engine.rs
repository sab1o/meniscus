//! What plays a film: Windows' own media engine on a thread of its own. The card decodes, and each picture is written
//! once, as large as it is shown, into a texture the window draws. While nothing plays the thread sleeps.

use render::Device;
use render::film::Reel;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering::Relaxed};
use std::sync::mpsc::{Receiver, Sender, TryRecvError, channel};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{RECT, S_OK};
use windows::Win32::Graphics::Direct3D11::ID3D11Device;
use windows::Win32::Graphics::Dwm::DwmFlush;
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Media::Audio::AudioCategory_Movie;
use windows::Win32::Media::MediaFoundation::*;
use windows::Win32::System::Com::StructuredStorage::PROPVARIANT;
use windows::Win32::System::Com::{CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoUninitialize};
use windows::Win32::System::Power::{ES_CONTINUOUS, ES_DISPLAY_REQUIRED, ES_SYSTEM_REQUIRED, SetThreadExecutionState};
use windows::Win32::System::Variant::{VT_CLSID, VT_LPWSTR, VT_UI1, VT_VECTOR};
use windows_core::{BSTR, Error, GUID, HSTRING, IUnknown, Interface, Result, implement};

/// How long a picture is waited for after a jump, while nothing plays.
const LOOKS: Duration = Duration::from_millis(1500);
/// The time is told so often even when a film shows the same picture for long.
const TELLS: Duration = Duration::from_millis(250);

/// What the window asks for.
#[derive(Debug)]
pub enum Ask {
    Play,
    Pause,
    /// To this second: exactly, or to a picture near it, which is quicker.
    Seek(f64, bool),
    /// How large it is shown, in pixels.
    Size(u32, u32),
    Rate(f64),
    /// How loud, from nothing to one, and whether it is silent.
    Volume(f64, bool),
    Loop(bool),
    /// One picture on, or back.
    Step(bool),
    /// This sound of those the film has.
    Sound(u32),
    /// The window is not seen.
    Rest(bool),
    Close,
    /// What the media engine says of itself, with which engine said it.
    Heard(u32, u32, usize),
}

/// What the film is, once its beginning was read.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Facts {
    /// As it is meant to be seen.
    pub size: (u32, u32),
    /// In seconds.
    pub long: f64,
    pub sounds: Vec<Track>,
    /// There is something to hear.
    pub heard: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Track {
    pub at: u32,
    pub name: String,
    pub on: bool,
}

pub enum Tell {
    Open(Facts),
    /// Its pictures come here from now on; the first is there.
    Film(Reel),
    /// The film is where it was sent, as often as this.
    Jumped(u32),
    Ended,
    Failed,
}

/// What both sides look at.
#[derive(Default)]
pub struct Shared {
    now: AtomicU64,
    /// The window was told and has not looked yet.
    told: AtomicBool,
    fresh: AtomicBool,
    pub shown: AtomicU32,
}

impl Shared {
    /// Where the film is, in seconds.
    pub fn now(&self) -> f64 {
        f64::from_bits(self.now.load(Relaxed))
    }

    /// Whether there is a new picture; asked once for each.
    pub fn fresh(&self) -> bool {
        self.fresh.swap(false, Relaxed)
    }

    /// The window looks now: the next news is told again.
    pub fn looks(&self) {
        self.told.store(false, Relaxed);
    }
}

pub struct Engine {
    asks: Sender<Ask>,
    pub tells: Receiver<Tell>,
    pub shared: Arc<Shared>,
    thread: Option<JoinHandle<()>>,
}

/// How a film begins.
#[derive(Clone, Debug)]
pub struct Start {
    pub path: String,
    pub from: f64,
    pub plays: bool,
    pub volume: f64,
    pub muted: bool,
    pub rate: f64,
    pub again: bool,
    /// Nothing is ever heard of it: for tests.
    pub silent: bool,
}

impl Engine {
    /// `wake` is called on the engine's thread when there is something to look at.
    pub fn new(dev: Device, start: Start, wake: impl Fn() + Send + 'static) -> Self {
        let (asks, asked) = channel();
        let (tell, tells) = channel();
        let shared = Arc::<Shared>::default();
        let (to, back) = (shared.clone(), asks.clone());
        let thread = std::thread::Builder::new().name("film".into()).spawn(move || {
            // SAFETY: COM and Media Foundation for this thread, balanced below. Everything made in between is gone by then.
            unsafe {
                let com = CoInitializeEx(None, COINIT_MULTITHREADED).is_ok();
                let news = News { tell, wake: Box::new(wake), shared: to };
                if MFStartup(MF_VERSION, MFSTARTUP_LITE).is_ok() {
                    let tried = super::hevc::ready(dev.card());
                    match Player::new(dev, start, back, &news, tried) {
                        Ok(mut p) => {
                            p.run(&asked);
                            p.awake(false);
                            let _ = p.engine.Shutdown();
                        }
                        Err(_) => news.say(Tell::Failed),
                    }
                    let _ = MFShutdown();
                } else {
                    news.say(Tell::Failed);
                }
                if com {
                    CoUninitialize();
                }
            }
        });
        Self { asks, tells, shared, thread: thread.ok() }
    }

    pub fn ask(&self, what: Ask) {
        let _ = self.asks.send(what);
    }

    /// Lets go of the file, and waits until it is.
    pub fn end(mut self) {
        self.ask(Ask::Close);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        self.ask(Ask::Close);
    }
}

struct News {
    tell: Sender<Tell>,
    wake: Box<dyn Fn() + Send>,
    shared: Arc<Shared>,
}

impl News {
    fn say(&self, what: Tell) {
        let _ = self.tell.send(what);
        self.wake();
    }

    fn wake(&self) {
        if !self.shared.told.swap(true, Relaxed) {
            (self.wake)();
        }
    }
}

#[implement(IMFMediaEngineNotify)]
struct Ear(Sender<Ask>, u32);

impl IMFMediaEngineNotify_Impl for Ear_Impl {
    fn EventNotify(&self, event: u32, param1: usize, _: u32) -> Result<()> {
        // The time is asked for, not told.
        if event != MF_MEDIA_ENGINE_EVENT_TIMEUPDATE.0 as u32 && event != MF_MEDIA_ENGINE_EVENT_PROGRESS.0 as u32 {
            let _ = self.0.send(Ask::Heard(self.1, event, param1));
        }
        Ok(())
    }
}

struct Player<'a> {
    dev: Device,
    engine: IMFMediaEngineEx,
    back: Sender<Ask>,
    turn: u32,
    /// Our H.265 decoder was already registered before this engine tried.
    tried: bool,
    news: &'a News,
    start: Start,
    reel: Option<Reel>,
    /// What the window wants to see, and whether the reel for it was told.
    size: (u32, u32),
    given: bool,
    open: bool,
    plays: bool,
    rests: bool,
    /// A picture is looked for until then.
    looks: Option<Instant>,
    seeking: bool,
    next: Option<(f64, bool)>,
    /// How many jumps were asked for.
    jumps: u32,
    /// When the shown picture is from, and how far apart two are, in seconds.
    shown: f64,
    apart: Option<f64>,
    told: Instant,
    awake: bool,
}

/// The engine on the card the window is drawn with.
fn made(dev: &Device, back: Sender<Ask>, turn: u32, silent: bool) -> Result<IMFMediaEngineEx> {
    // SAFETY: objects of our own, used on this thread; the engine speaks to `Ear` from threads of its own.
    unsafe {
        let mut how = None;
        MFCreateAttributes(&mut how, 4)?;
        let how = how.ok_or_else(Error::empty)?;
        let ear: IMFMediaEngineNotify = Ear(back, turn).into();
        how.SetUnknown(&MF_MEDIA_ENGINE_CALLBACK, &ear)?;
        how.SetUnknown(&MF_MEDIA_ENGINE_DXGI_MANAGER, &manager(dev.card())?)?;
        how.SetUINT32(&MF_MEDIA_ENGINE_VIDEO_OUTPUT_FORMAT, DXGI_FORMAT_B8G8R8A8_UNORM.0 as u32)?;
        how.SetUINT32(&MF_MEDIA_ENGINE_AUDIO_CATEGORY, AudioCategory_Movie.0 as u32)?;
        let maker: IMFMediaEngineClassFactory = CoCreateInstance(&CLSID_MFMediaEngineClassFactory, None, CLSCTX_ALL)?;
        maker.CreateInstance(if silent { MF_MEDIA_ENGINE_FORCEMUTE.0 as u32 } else { 0 }, &how)?.cast()
    }
}

/// Starts a fresh engine on the film described by `start`.
fn open_engine(dev: &Device, start: &Start, back: Sender<Ask>, turn: u32) -> Result<IMFMediaEngineEx> {
    let engine = made(dev, back, turn, start.silent)?;
    // SAFETY: calls on an engine of our own. As a stream, a name may have any letters in it.
    unsafe {
        let _ = engine.SetVolume(start.volume);
        let _ = engine.SetMuted(start.muted);
        let _ = engine.SetLoop(start.again);
        let _ = engine.SetDefaultPlaybackRate(start.rate);
        let file = MFCreateFile(MF_ACCESSMODE_READ, MF_OPENMODE_FAIL_IF_NOT_EXIST, MF_FILEFLAGS_NONE, &HSTRING::from(&start.path))?;
        engine.SetSourceFromByteStream(&file, &BSTR::from(&start.path))?;
    }
    Ok(engine)
}

/// What lends the card to Media Foundation.
pub fn manager(dev: &ID3D11Device) -> Result<IMFDXGIDeviceManager> {
    let (mut token, mut keeps) = (0, None);
    // SAFETY: written into locals; the device is protected against several threads already.
    unsafe {
        MFCreateDXGIDeviceManager(&mut token, &mut keeps)?;
        let keeps = keeps.ok_or_else(Error::empty)?;
        keeps.ResetDevice(dev, token)?;
        Ok(keeps)
    }
}

impl<'a> Player<'a> {
    fn new(dev: Device, start: Start, back: Sender<Ask>, news: &'a News, tried: bool) -> Result<Self> {
        let engine = open_engine(&dev, &start, back.clone(), 0)?;
        news.shared.now.store(start.from.to_bits(), Relaxed);
        let plays = start.plays;
        Ok(Self {
            dev,
            engine,
            back,
            turn: 0,
            tried,
            news,
            start,
            reel: None,
            size: (0, 0),
            given: false,
            open: false,
            plays,
            rests: false,
            looks: None,
            seeking: false,
            next: None,
            jumps: 0,
            shown: -1.0,
            apart: None,
            told: Instant::now(),
            awake: false,
        })
    }

    fn run(&mut self, asked: &Receiver<Ask>) {
        loop {
            let ticks = !self.rests && self.open && self.size.0 > 0 && (self.plays || self.looks.is_some_and(|t| Instant::now() < t));
            if ticks {
                loop {
                    match asked.try_recv() {
                        Ok(Ask::Close) | Err(TryRecvError::Disconnected) => return,
                        Ok(ask) => self.hear(ask),
                        Err(TryRecvError::Empty) => break,
                    }
                }
                self.tick();
                refresh();
            } else {
                self.looks = None;
                match asked.recv() {
                    Ok(Ask::Close) | Err(_) => return,
                    Ok(ask) => self.hear(ask),
                }
            }
        }
    }

    fn hear(&mut self, ask: Ask) {
        let e = self.engine.clone();
        // SAFETY: calls on our own engine, on its thread.
        unsafe {
            match ask {
                Ask::Play => {
                    self.plays = true;
                    if self.open {
                        let _ = e.Play();
                        self.awake(true);
                    }
                }
                Ask::Pause => {
                    self.plays = false;
                    let _ = e.Pause();
                    self.awake(false);
                    self.look();
                }
                Ask::Seek(to, exact) => {
                    self.jumps += 1;
                    self.news.shared.now.store(to.to_bits(), Relaxed);
                    if !self.open {
                        self.start.from = to;
                    } else if self.seeking {
                        self.next = Some((to, exact));
                    } else {
                        self.seek(to, exact);
                    }
                }
                Ask::Size(w, h) => {
                    if (w, h) != self.size && w > 0 && h > 0 {
                        self.size = (w, h);
                        self.given = false;
                        self.reel = Reel::new(&self.dev, self.size).ok();
                        // The picture that is there is wanted in the new size, though it is no new one.
                        if self.shown >= 0.0 {
                            self.copy();
                        }
                        self.look();
                    }
                }
                Ask::Rate(r) => {
                    self.start.rate = r;
                    let _ = e.SetDefaultPlaybackRate(r);
                    let _ = e.SetPlaybackRate(r);
                }
                Ask::Volume(v, muted) => {
                    (self.start.volume, self.start.muted) = (v, muted);
                    let _ = e.SetVolume(v);
                    let _ = e.SetMuted(muted);
                }
                Ask::Loop(on) => {
                    self.start.again = on;
                    let _ = e.SetLoop(on);
                }
                Ask::Step(on) => self.step(on),
                Ask::Sound(at) => self.sound(at),
                Ask::Rest(on) => {
                    self.rests = on;
                    self.look();
                }
                Ask::Heard(turn, what, more) if turn == self.turn => self.heard(MF_MEDIA_ENGINE_EVENT(what as i32), more),
                Ask::Heard(..) | Ask::Close => {}
            }
        }
    }

    /// If Windows' own decoder failed before a picture was shown, registers ours and tries once more.
    fn retry(&mut self) -> bool {
        if self.given || self.tried || !super::hevc::fallback(self.dev.card()) {
            return false;
        }
        self.tried = true;
        self.turn = self.turn.wrapping_add(1);
        self.open = false;
        self.shown = -1.0;
        self.seeking = false;
        self.next = None;
        self.awake(false);
        // SAFETY: shutting down the failed engine before opening a new one.
        unsafe { let _ = self.engine.Shutdown(); }
        let Ok(engine) = open_engine(&self.dev, &self.start, self.back.clone(), self.turn) else {
            return false;
        };
        self.engine = engine;
        true
    }

    fn heard(&mut self, what: MF_MEDIA_ENGINE_EVENT, _more: usize) {
        match what {
            MF_MEDIA_ENGINE_EVENT_LOADEDMETADATA => {
                let Some(facts) = self.facts() else {
                    if !self.retry() {
                        self.news.say(Tell::Failed);
                    }
                    return;
                };
                self.open = true;
                self.news.say(Tell::Open(facts));
                // SAFETY: calls on our own engine.
                unsafe {
                    let _ = self.engine.SetPlaybackRate(self.start.rate);
                    if self.start.from > 0.0 {
                        self.seek(self.start.from, true);
                    }
                    if self.plays {
                        let _ = self.engine.Play();
                        self.awake(true);
                    }
                }
                self.look();
            }
            MF_MEDIA_ENGINE_EVENT_FIRSTFRAMEREADY | MF_MEDIA_ENGINE_EVENT_LOADEDDATA | MF_MEDIA_ENGINE_EVENT_FRAMESTEPCOMPLETED | MF_MEDIA_ENGINE_EVENT_FORMATCHANGE => self.look(),
            MF_MEDIA_ENGINE_EVENT_SEEKED => {
                self.seeking = false;
                self.look();
                match self.next.take() {
                    Some((to, exact)) => self.seek(to, exact),
                    None => self.news.say(Tell::Jumped(self.jumps)),
                }
            }
            MF_MEDIA_ENGINE_EVENT_ENDED => {
                self.plays = false;
                self.awake(false);
                // SAFETY: a plain question.
                self.news.shared.now.store(unsafe { self.engine.GetDuration() }.to_bits(), Relaxed);
                self.news.say(Tell::Ended);
            }
            MF_MEDIA_ENGINE_EVENT_ERROR | MF_MEDIA_ENGINE_EVENT_STREAMRENDERINGERROR => {
                if self.retry() {
                    return;
                }
                self.plays = false;
                self.awake(false);
                self.news.say(Tell::Failed);
            }
            _ => {}
        }
    }

    /// None if there is no picture Windows can show.
    fn facts(&self) -> Option<Facts> {
        // SAFETY: questions about our own engine into locals.
        unsafe {
            if !self.engine.HasVideo().as_bool() {
                return None;
            }
            let (mut w, mut h, mut aw, mut ah) = (0, 0, 0, 0);
            self.engine.GetNativeVideoSize(Some(&mut w), Some(&mut h)).ok()?;
            let whole = (w, h);
            (w, h) = self.cut().filter(|c| c.0 <= w && c.1 <= h).unwrap_or(whole);
            let _ = self.engine.GetVideoAspectRatio(Some(&mut aw), Some(&mut ah));
            let long = self.engine.GetDuration();
            // The shape is told of all of it.
            let (aw, ah) = (u64::from(aw) * u64::from(w) * u64::from(whole.1), u64::from(ah) * u64::from(h) * u64::from(whole.0));
            Some(Facts { size: meant((w, h), (aw, ah))?, long: if long.is_finite() { long } else { 0.0 }, sounds: self.sounds(), heard: self.engine.HasAudio().as_bool() })
        }
    }

    /// How much of each picture is meant to be seen: films are kept in blocks, whose last ones may be half empty.
    fn cut(&self) -> Option<(u32, u32)> {
        // SAFETY: questions about our own engine; the bytes are read within the length told.
        unsafe {
            for at in 0..self.engine.GetNumberOfStreams().ok()? {
                let Ok(v) = self.engine.GetStreamAttribute(at, &MF_MT_MINIMUM_DISPLAY_APERTURE) else { continue };
                let v = &v.Anonymous.Anonymous;
                if v.vt.0 == VT_VECTOR.0 | VT_UI1.0 && v.Anonymous.caub.cElems as usize >= size_of::<MFVideoArea>() {
                    let area = v.Anonymous.caub.pElems.cast::<MFVideoArea>().read_unaligned().Area;
                    return (area.cx > 0 && area.cy > 0).then_some((area.cx as u32, area.cy as u32));
                }
            }
            None
        }
    }

    fn sounds(&self) -> Vec<Track> {
        let mut out = Vec::new();
        // SAFETY: questions about our own engine; the values are freed when they are dropped.
        unsafe {
            for at in 0..self.engine.GetNumberOfStreams().unwrap_or(0) {
                let of = |what: &GUID| self.engine.GetStreamAttribute(at, what).ok();
                if of(&MF_MT_MAJOR_TYPE).and_then(|v| id_of(&v)) != Some(MFMediaType_Audio) {
                    continue;
                }
                let name = of(&MF_SD_STREAM_NAME).and_then(|v| text_of(&v)).filter(|s| !s.trim().is_empty());
                let spoken = of(&MF_SD_LANGUAGE).and_then(|v| text_of(&v)).and_then(|l| super::words::language(&l));
                let name = match (name, spoken) {
                    (Some(n), Some(l)) if !n.contains(&l) => format!("{l}, {n}"),
                    (Some(n), _) => n,
                    (None, Some(l)) => l,
                    _ => format!("Track {}", out.len() + 1),
                };
                out.push(Track { at, name, on: self.engine.GetStreamSelection(at).is_ok_and(|b| b.as_bool()) });
            }
        }
        out
    }

    fn sound(&mut self, at: u32) {
        // SAFETY: calls on our own engine.
        unsafe {
            for t in self.sounds() {
                let _ = self.engine.SetStreamSelection(t.at, t.at == at);
            }
            let _ = self.engine.ApplyStreamSelections();
        }
    }

    fn seek(&mut self, to: f64, exact: bool) {
        let how = if exact { MF_MEDIA_ENGINE_SEEK_MODE_NORMAL } else { MF_MEDIA_ENGINE_SEEK_MODE_APPROXIMATE };
        // SAFETY: a call on our own engine.
        self.seeking = unsafe { self.engine.SetCurrentTimeEx(to, how) }.is_ok();
        if !self.seeking {
            self.news.say(Tell::Jumped(self.jumps));
        }
        self.look();
    }

    fn step(&mut self, on: bool) {
        if self.seeking || !self.open {
            return;
        }
        // SAFETY: a call on our own engine.
        if on && unsafe { self.engine.FrameStep(true) }.is_ok() {
            return self.look();
        }
        // Windows steps back in few kinds of film: the picture before is one to jump to.
        let apart = *self.apart.get_or_insert_with(|| super::words::apart(&self.start.path).unwrap_or(1.0 / 30.0));
        let from = if self.shown >= 0.0 { self.shown } else { self.news.shared.now() };
        // It does not move for less than a sixtieth.
        let to = if on { from + apart * 1.1 } else { from - (apart * 0.99).max(0.0166) }.max(0.0);
        self.seek(to, true);
    }

    fn look(&mut self) {
        self.looks = Some(Instant::now() + LOOKS);
    }

    fn tick(&mut self) {
        let mut at = 0i64;
        // SAFETY: a question into a local; only S_OK means that there is a new picture.
        let new = unsafe { (Interface::vtable(&self.engine).base__.OnVideoStreamTick)(self.engine.as_raw(), &mut at) } == S_OK;
        if !self.seeking || self.plays {
            // SAFETY: a plain question.
            let now = if new && !self.plays { at as f64 / 1e7 } else { unsafe { self.engine.GetCurrentTime() } };
            if !self.seeking && now.is_finite() {
                self.news.shared.now.store(now.to_bits(), Relaxed);
            }
        }
        if new {
            self.shown = at as f64 / 1e7;
            self.copy();
        } else if !self.given && self.shown >= 0.0 && self.reel.is_some() {
            // A transient transfer failure on a paused first picture gets no new stream tick.
            self.copy();
        } else if self.plays && self.told.elapsed() > TELLS {
            self.told = Instant::now();
            self.news.wake();
        }
    }

    /// The picture that is due, into what the window draws.
    fn copy(&mut self) {
        let Some(reel) = &self.reel else { return };
        let to = RECT { left: 0, top: 0, right: reel.size.0 as i32, bottom: reel.size.1 as i32 };
        let done = self.dev.alone(|| {
            // SAFETY: a texture of the card the engine was made with, while nothing else uses it.
            unsafe { self.engine.TransferVideoFrame(&reel.texture.cast::<IUnknown>()?, None, &to, None) }
        });
        if done.is_err() {
            return;
        }
        self.told = Instant::now();
        self.news.shared.shown.fetch_add(1, Relaxed);
        self.news.shared.fresh.store(true, Relaxed);
        if self.given {
            self.news.wake();
        } else {
            self.given = true;
            self.news.say(Tell::Film(reel.clone()));
        }
    }

    /// The screen stays on while a film plays, and only then.
    fn awake(&mut self, on: bool) {
        if std::mem::replace(&mut self.awake, on) != on {
            // SAFETY: a plain call about this thread.
            unsafe { SetThreadExecutionState(if on { ES_CONTINUOUS | ES_DISPLAY_REQUIRED | ES_SYSTEM_REQUIRED } else { ES_CONTINUOUS }) };
        }
    }
}

/// Until the screen shows its next picture.
fn refresh() {
    let t = Instant::now();
    // SAFETY: a plain call.
    let _ = unsafe { DwmFlush() };
    // Without a screen it does not wait.
    if t.elapsed() < Duration::from_millis(1) {
        std::thread::sleep(Duration::from_millis(3));
    }
}

/// How large a film is seen: some are kept narrower than they are meant.
fn meant((w, h): (u32, u32), (aw, ah): (u64, u64)) -> Option<(u32, u32)> {
    if w == 0 || h == 0 {
        return None;
    }
    if aw == 0 || ah == 0 {
        return Some((w, h));
    }
    let (is, should) = (f64::from(w) / f64::from(h), aw as f64 / ah as f64);
    Some(if (is / should - 1.0).abs() < 0.01 {
        (w, h)
    } else if should > is {
        ((f64::from(h) * should).round() as u32, h)
    } else {
        (w, (f64::from(w) / should).round() as u32)
    })
}

fn id_of(v: &PROPVARIANT) -> Option<GUID> {
    // SAFETY: the kind says which part of the union is there.
    unsafe {
        let v = &v.Anonymous.Anonymous;
        (v.vt == VT_CLSID && !v.Anonymous.puuid.is_null()).then(|| *v.Anonymous.puuid)
    }
}

fn text_of(v: &PROPVARIANT) -> Option<String> {
    // SAFETY: as above.
    unsafe {
        let v = &v.Anonymous.Anonymous;
        (v.vt == VT_LPWSTR && !v.Anonymous.pwszVal.is_null()).then(|| v.Anonymous.pwszVal.to_string().ok()).flatten()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_is_seen_as_it_is_meant() {
        assert_eq!(meant((1920, 1080), (16, 9)), Some((1920, 1080)));
        assert_eq!(meant((1440, 1080), (16, 9)), Some((1920, 1080)));
        assert_eq!(meant((720, 576), (4, 3)), Some((768, 576)));
        assert_eq!(meant((640, 360), (0, 0)), Some((640, 360)));
        assert_eq!(meant((0, 0), (16, 9)), None);
    }
}

//! What plays now, whichever app plays it: Windows keeps track. A thread of its own waits for
//! changes from the first look on.

use shelldata::Image;
use std::sync::mpsc::{Sender, channel};
use std::sync::{Mutex, OnceLock};
use std::time::Duration;
use windows::Foundation::TypedEventHandler;
use windows::Media::Control::{
    GlobalSystemMediaTransportControlsSession as Session, GlobalSystemMediaTransportControlsSessionManager as Manager,
    GlobalSystemMediaTransportControlsSessionPlaybackStatus as Status,
};
use windows::Storage::Streams::DataReader;
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::Graphics::Imaging::*;
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx};
use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_APP};

/// To the window that looked: something else plays, or plays no more.
pub const WM_PLAYS: u32 = WM_APP + 15;
const PX: u32 = 144;

#[derive(Clone, Default)]
pub struct Plays {
    pub title: String,
    pub artist: String,
    pub on: bool,
    /// Elapsed and total seconds, when the player reports a timeline.
    pub pos: Option<f64>,
    pub end: Option<f64>,
    pub can_seek: bool,
    /// When `pos` was read (for our own clock while the panel is open, no polling).
    pub at: Option<std::time::Instant>,
    pub count: usize,
    pub index: usize,
}

impl PartialEq for Plays {
    fn eq(&self, other: &Self) -> bool {
        self.title == other.title
            && self.artist == other.artist
            && self.on == other.on
            && self.pos == other.pos
            && self.end == other.end
            && self.can_seek == other.can_seek
            && self.count == other.count
            && self.index == other.index
    }
}

impl Plays {
    /// Current elapsed seconds, counted locally while playing.
    pub fn elapsed(&self) -> Option<f64> {
        let base = self.pos?;
        let extra = if self.on { self.at.map_or(0.0, |t| t.elapsed().as_secs_f64()) } else { 0.0 };
        let secs = base + extra;
        Some(self.end.map_or(secs, |e| secs.clamp(0.0, e)))
    }
}

/// Formats seconds as `m:ss` (or `h:mm:ss`).
pub fn time_text(secs: f64) -> String {
    let s = secs.max(0.0).floor() as u64;
    if s >= 3600 { format!("{}:{:02}:{:02}", s / 3600, (s % 3600) / 60, s % 60) } else { format!("{}:{:02}", s / 60, s % 60) }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Do {
    Toggle,
    Prev,
    Next,
    /// Seek to elapsed seconds.
    Seek(f64),
    /// Cycle to the previous (-1) or next (+1) media session.
    Session(isize),
}

/// What can be done to what an app plays.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Keys {
    pub on: bool,
    pub prev: bool,
    pub next: bool,
}

/// Whether one app plays something: its windows and its program, who wants to know, and the message that tells it.
pub struct Whose {
    pub wins: Vec<isize>,
    pub path: String,
    pub to: isize,
    pub msg: u32,
    pub turn: u64,
}

enum Job {
    Of(Whose),
    /// To the player that was found for this turn.
    Tell(u64, Do),
    Look(isize),
    /// This window shows it no more.
    Leave(isize),
    Changed,
    Do(Do),
}

/// The cover comes along when it is a new one.
type Now = (Option<Plays>, Option<Option<Image>>);
static NOW: Mutex<Option<Now>> = Mutex::new(None);
static JOBS: OnceLock<Sender<Job>> = OnceLock::new();
/// The answer to [`of`], and the turn it belongs to.
static OF: Mutex<Option<(u64, Option<Keys>)>> = Mutex::new(None);

fn jobs() -> &'static Sender<Job> {
    JOBS.get_or_init(|| {
        let (tx, rx) = channel::<Job>();
        let mine = tx.clone();
        let _ = std::thread::Builder::new().name("media".into()).spawn(move || {
            // SAFETY: COM for this thread, for as long as it lives.
            let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
            let Ok(all) = Manager::RequestAsync().and_then(|a| a.join()) else { return };
            let told = mine.clone();
            let _ = all.CurrentSessionChanged(&TypedEventHandler::new(move |_, _| {
                let _ = told.send(Job::Changed);
                Ok(())
            }));
            let (mut to, mut heard, mut cover, mut chosen_idx) = (Vec::<isize>::new(), None::<Session>, String::new(), 0usize);
            // What `heard` was asked to tell: its title and state always, where it is only while somebody looks,
            // since players tell that every second.
            let (mut told, mut moves) = ([None::<i64>; 2], None::<i64>);
            // How often a track without a cover was asked for one.
            let mut asked = 0;
            let mut found = None::<(u64, Session)>;
            while let Ok(job) = rx.recv() {
                let sessions: Vec<Session> = all.GetSessions().ok().map(|s| s.into_iter().collect()).unwrap_or_default();
                let count = sessions.len();
                let index = if count > 0 { chosen_idx.min(count - 1) } else { 0 };
                let session = sessions.get(index).cloned().or_else(|| all.GetCurrentSession().ok());
                match job {
                    Job::Of(w) => {
                        let one = player_of(&all, &w);
                        let keys = one.as_ref().and_then(|s| keys(s).ok().flatten());
                        found = one.map(|s| (w.turn, s));
                        if let Ok(mut of) = OF.lock() {
                            *of = Some((w.turn, keys));
                        }
                        // SAFETY: a post without pointers to a window that may be gone.
                        let _ = unsafe { PostMessageW(Some(HWND(w.to as _)), w.msg, WPARAM(0), LPARAM(0)) };
                        continue;
                    }
                    Job::Tell(turn, what) => {
                        if let Some((_, s)) = found.as_ref().filter(|f| f.0 == turn) {
                            tell(s, what);
                        }
                        continue;
                    }
                    Job::Look(hwnd) => {
                        to.retain(|t| *t != hwnd);
                        to.push(hwnd);
                        // Whoever looks anew knows no cover yet.
                        cover.clear();
                        asked = 0;
                    }
                    Job::Leave(hwnd) => {
                        to.retain(|t| *t != hwnd);
                        if to.is_empty() && let (Some(s), Some(n)) = (&heard, moves.take()) {
                            let _ = s.RemoveTimelinePropertiesChanged(n);
                        }
                        continue;
                    }
                    Job::Do(Do::Session(delta)) => {
                        if count > 1 {
                            chosen_idx = (index as isize + delta).rem_euclid(count as isize) as usize;
                            cover.clear();
                        }
                        // Fall through to re-read the newly selected session.
                    }
                    Job::Do(what) => {
                        if let Some(s) = &session {
                            tell(s, what);
                        }
                        continue;
                    }
                    // Players tell several things at once.
                    Job::Changed => {
                        std::thread::sleep(Duration::from_millis(60));
                        let rest: Vec<Job> = rx.try_iter().filter(|j| !matches!(j, Job::Changed)).collect();
                        rest.into_iter().for_each(|j| drop(mine.send(j)));
                    }
                }
                let sessions: Vec<Session> = all.GetSessions().ok().map(|s| s.into_iter().collect()).unwrap_or_default();
                let count = sessions.len();
                let index = if count > 0 { chosen_idx.min(count - 1) } else { 0 };
                let session = sessions.get(index).cloned().or_else(|| all.GetCurrentSession().ok());
                if session != heard {
                    if let Some(s) = &heard {
                        let _ = told[0].take().map(|n| s.RemoveMediaPropertiesChanged(n));
                        let _ = told[1].take().map(|n| s.RemovePlaybackInfoChanged(n));
                        let _ = moves.take().map(|n| s.RemoveTimelinePropertiesChanged(n));
                    }
                    (told, moves) = ([None; 2], None);
                    if let Some(s) = &session {
                        let (a, b) = (mine.clone(), mine.clone());
                        told[0] = s.MediaPropertiesChanged(&TypedEventHandler::new(move |_, _| {
                            let _ = a.send(Job::Changed);
                            Ok(())
                        })).ok();
                        told[1] = s.PlaybackInfoChanged(&TypedEventHandler::new(move |_, _| {
                            let _ = b.send(Job::Changed);
                            Ok(())
                        })).ok();
                    }
                    heard = session.clone();
                }
                if moves.is_none() && !to.is_empty() && let Some(s) = &heard {
                    let c = mine.clone();
                    moves = s.TimelinePropertiesChanged(&TypedEventHandler::new(move |_, _| {
                        let _ = c.send(Job::Changed);
                        Ok(())
                    })).ok();
                }
                let plays = session.as_ref().and_then(|s| read(s, count, index).ok());
                let name = plays.as_ref().map_or(String::new(), |p| format!("{}\n{}", p.title, p.artist));
                let art = (name != cover || cover.is_empty()).then(|| session.as_ref().and_then(|s| picture(s).ok()));
                // A cover often comes a moment after the title. Some never do.
                if matches!(art, Some(None)) {
                    asked += 1;
                }
                if !matches!(art, Some(None)) || asked >= 8 {
                    (cover, asked) = (name, 0);
                }
                if let Ok(mut now) = NOW.lock() {
                    let kept = now.take().and_then(|n| n.1);
                    *now = Some((plays, art.or(kept)));
                }
                for t in &to {
                    // SAFETY: a post without pointers to a window that may be gone.
                    let _ = unsafe { PostMessageW(Some(HWND(*t as _)), WM_PLAYS, WPARAM(0), LPARAM(0)) };
                }
            }
        });
        tx
    })
}

/// Tells `hwnd` what plays, now and whenever that changes.
pub fn look(hwnd: HWND) {
    let _ = jobs().send(Job::Look(hwnd.0 as isize));
}

/// `hwnd` shows it no more.
pub fn leave(hwnd: HWND) {
    if let Some(jobs) = JOBS.get() {
        let _ = jobs.send(Job::Leave(hwnd.0 as isize));
    }
}

/// Asks whether an app plays something: the answer is there for [`keys_of`] once the message comes.
pub fn of(whose: Whose) {
    let _ = jobs().send(Job::Of(whose));
}

/// The answer, if it is there and belongs to this turn.
pub fn keys_of(turn: u64) -> Option<Option<Keys>> {
    OF.lock().ok()?.take_if(|of| of.0 == turn).map(|of| of.1)
}

pub fn act_on(turn: u64, what: Do) {
    let _ = jobs().send(Job::Tell(turn, what));
}

fn tell(s: &Session, what: Do) {
    let _ = match what {
        // Not every player knows a toggle: it is told which of the two.
        Do::Toggle if s.GetPlaybackInfo().and_then(|i| i.PlaybackStatus()) == Ok(Status::Playing) => s.TryPauseAsync(),
        Do::Toggle => s.TryPlayAsync(),
        Do::Prev => s.TrySkipPreviousAsync(),
        Do::Next => s.TrySkipNextAsync(),
        Do::Seek(secs) => s.TryChangePlaybackPositionAsync((secs.max(0.0) * 10_000_000.0) as i64),
        Do::Session(_) => return,
    };
}

/// Whether what plays under this name is the app of this program, whose windows have these names.
fn is_of(source: &str, path: &str, ids: &[String]) -> bool {
    let same = |a: &str| a.eq_ignore_ascii_case(source);
    let file = std::path::Path::new(path);
    let named = |part: Option<&std::ffi::OsStr>| part.and_then(|p| p.to_str()).is_some_and(same);
    // An app of the store lies in "Name_version_machine__publisher", and is called "Name_publisher!App".
    let store = || {
        let (family, _) = source.split_once('!')?;
        let (name, publisher) = family.rsplit_once('_')?;
        Some(path.split('\\').any(|part| part.split_once('_').is_some_and(|(n, rest)| n.eq_ignore_ascii_case(name) && rest.rsplit_once('_').is_some_and(|(_, p)| p.eq_ignore_ascii_case(publisher)))))
    };
    !source.is_empty() && (ids.iter().any(|i| same(i)) || named(file.file_name()) || named(file.file_stem()) || store().unwrap_or(false))
}

/// The one of an app's players that plays, or its first.
fn player_of(all: &Manager, w: &Whose) -> Option<Session> {
    let ids: Vec<String> = w.wins.iter().filter_map(|h| shelldata::items::window_app_id(HWND(*h as _))).collect();
    let mut own: Vec<Session> = all.GetSessions().ok()?.into_iter().filter(|s| s.SourceAppUserModelId().is_ok_and(|id| is_of(&id.to_string(), &w.path, &ids))).collect();
    let on = own.iter().position(|s| s.GetPlaybackInfo().and_then(|i| i.PlaybackStatus()) == Ok(Status::Playing)).unwrap_or(0);
    (on < own.len()).then(|| own.swap_remove(on))
}

fn keys(s: &Session) -> windows_core::Result<Option<Keys>> {
    let info = s.GetPlaybackInfo()?;
    let (state, c) = (info.PlaybackStatus()?, info.Controls()?);
    let can = c.IsPlayEnabled()? || c.IsPauseEnabled()? || c.IsPlayPauseToggleEnabled()?;
    Ok((can && state != Status::Closed).then_some(Keys { on: state == Status::Playing, prev: c.IsPreviousEnabled()?, next: c.IsNextEnabled()? }))
}

/// The colours of a cover, run into one another until nothing of it can be told: the ground it stands on. None is so
/// bright or so dark that words on it would be hard to read.
pub fn wash(cover: &Image) -> Image {
    melted(cover, [0.24, 0.56], 1.35)
}

/// The same of any picture. `range`: how dark and how bright what comes out may be; `strong`: how much
/// stronger its colours are.
pub fn melted(cover: &Image, range: [f32; 2], strong: f32) -> Image {
    /// Fields across the cover, and pixels across what comes out.
    const FIELDS: usize = 3;
    const SIDE: usize = 24;
    let (w, h) = (cover.width as usize, cover.height as usize);
    let mut sums = [[0f32; 4]; FIELDS * FIELDS];
    // Of a large one only some: a prime number apart, so that they do not all stand in a few columns.
    let apart = if w * h > 200_000 { 31 } else { 1 };
    for (i, px) in cover.bgra.chunks_exact(4).enumerate().step_by(apart) {
        let sum = &mut sums[(i / w * FIELDS / h).min(FIELDS - 1) * FIELDS + i % w * FIELDS / w];
        // Strong colours count for more, or all that is left of a colourful cover is brown.
        let (most, least) = (px[0].max(px[1]).max(px[2]), px[0].min(px[1]).min(px[2]));
        let weight = (0.15 + f32::from(most - least) / 255.0) * f32::from(px[3]) / 255.0 + 1e-4;
        for c in 0..3 {
            sum[c] += weight * f32::from(px[c]) / 255.0;
        }
        sum[3] += weight;
    }
    let fields = sums.map(|s| {
        let c = [s[0], s[1], s[2]].map(|v| v / s[3].max(1e-4));
        let luma = |c: [f32; 3]| 0.0722 * c[0] + 0.7152 * c[1] + 0.2126 * c[2];
        let y = luma(c);
        let c = c.map(|v| (y + strong * (v - y)).clamp(0.0, 1.0));
        let (y, to) = (luma(c), luma(c).clamp(range[0], range[1]));
        // Darker by less of it, lighter by white.
        if to < y { c.map(|v| v * to / y) } else { c.map(|v| v + (1.0 - v) * (to - y) / (1.0 - y)) }
    });
    let mut bgra = Vec::with_capacity(SIDE * SIDE * 4);
    let place = |i: usize| {
        let at = ((i as f32 + 0.5) / SIDE as f32 * FIELDS as f32 - 0.5).clamp(0.0, (FIELDS - 1) as f32);
        let (from, t) = ((at as usize).min(FIELDS - 2), at - (at as usize).min(FIELDS - 2) as f32);
        (from, t * t * (3.0 - 2.0 * t))
    };
    for y in 0..SIDE {
        for x in 0..SIDE {
            let ((i, s), (j, t)) = (place(x), place(y));
            let mixed = |c: usize| {
                let row = |j: usize| fields[j * FIELDS + i][c] * (1.0 - s) + fields[j * FIELDS + i + 1][c] * s;
                row(j) * (1.0 - t) + row(j + 1) * t
            };
            bgra.extend((0..3).map(|c| (mixed(c) * 255.0).round() as u8).chain([255]));
        }
    }
    Image { width: SIDE as u32, height: SIDE as u32, bgra }
}

pub fn act(what: Do) {
    let _ = jobs().send(Job::Do(what));
}

pub fn take() -> Option<Now> {
    NOW.lock().ok()?.take()
}

fn read(s: &Session, count: usize, index: usize) -> windows_core::Result<Plays> {
    let p = s.TryGetMediaPropertiesAsync()?.join()?;
    let title = p.Title()?.to_string();
    if title.is_empty() {
        return Err(windows_core::Error::empty());
    }
    let info = s.GetPlaybackInfo()?;
    let on = info.PlaybackStatus()? == Status::Playing;
    let can_seek = info.Controls().and_then(|c| c.IsPlaybackPositionEnabled()).unwrap_or(false);
    let (pos, end) = s
        .GetTimelineProperties()
        .ok()
        .map(|t| {
            let to_s = |d: windows::Foundation::TimeSpan| d.Duration as f64 / 10_000_000.0;
            let start = t.StartTime().map(to_s).unwrap_or(0.0);
            let pos = t.Position().map(|d| (to_s(d) - start).max(0.0)).ok();
            let end = t.EndTime().map(|d| (to_s(d) - start).max(0.0)).ok().filter(|e| *e > 0.0);
            (pos, end)
        })
        .unwrap_or((None, None));
    Ok(Plays { title, artist: p.Artist()?.to_string(), on, pos, end, can_seek, at: Some(std::time::Instant::now()), count, index })
}

fn picture(s: &Session) -> windows_core::Result<Image> {
    let stream = s.TryGetMediaPropertiesAsync()?.join()?.Thumbnail()?.OpenReadAsync()?.join()?;
    let size = stream.Size()?.min(8 << 20) as u32;
    let reader = DataReader::CreateDataReader(&stream)?;
    reader.LoadAsync(size)?.join()?;
    let mut bytes = vec![0u8; reader.UnconsumedBufferLength()? as usize];
    reader.ReadBytes(&mut bytes)?;
    // SAFETY: WIC reads the bytes while they live; the pixels go to a buffer of their size.
    unsafe {
        let wic: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
        let source = wic.CreateStream()?;
        source.InitializeFromMemory(&bytes)?;
        let frame = wic.CreateDecoderFromStream(&source, std::ptr::null(), WICDecodeMetadataCacheOnDemand)?.GetFrame(0)?;
        let (mut w, mut h) = (0, 0);
        frame.GetSize(&mut w, &mut h)?;
        let k = PX as f32 / w.min(h).max(1) as f32;
        let (w, h) = (((w as f32 * k) as u32).max(PX), ((h as f32 * k) as u32).max(PX));
        let small = wic.CreateBitmapScaler()?;
        small.Initialize(&frame, w, h, WICBitmapInterpolationModeFant)?;
        let pixels = wic.CreateFormatConverter()?;
        pixels.Initialize(&small, &GUID_WICPixelFormat32bppBGRA, WICBitmapDitherTypeNone, None, 0.0, WICBitmapPaletteTypeCustom)?;
        // The middle of it, as a square.
        let part = WICRect { X: ((w - PX) / 2) as i32, Y: ((h - PX) / 2) as i32, Width: PX as i32, Height: PX as i32 };
        let mut bgra = vec![0u8; (PX * PX * 4) as usize];
        pixels.CopyPixels(&part, PX * 4, &mut bgra)?;
        Ok(Image { width: PX, height: PX, bgra })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Prints what this PC plays: `cargo test -p desk plays_here -- --ignored --nocapture`.
    #[test]
    #[ignore = "needs a player"]
    fn plays_here() {
        let all = Manager::RequestAsync().and_then(|a| a.join()).unwrap();
        for s in all.GetSessions().unwrap() {
            println!("{:?}: {:?}", s.SourceAppUserModelId(), read(&s, 1, 0).map(|p| (p.title, p.artist, p.on)));
            println!("cover {:?}", picture(&s).map(|i| (i.width, i.height)));
        }
        let open = shelldata::apps::open_windows();
        let mut paths: Vec<&String> = open.iter().map(|w| &w.1).collect();
        paths.sort();
        paths.dedup();
        for path in paths {
            let w = Whose { wins: open.iter().filter(|w| w.1 == *path).map(|w| w.0).collect(), path: path.clone(), to: 0, msg: 0, turn: 0 };
            println!("{:?}: {:?}", std::path::Path::new(path).file_name(), player_of(&all, &w).and_then(|s| keys(&s).ok()));
        }
        println!("current {:?}", all.GetCurrentSession().and_then(|s| s.SourceAppUserModelId()));
    }

    #[test]
    fn a_player_is_told_from_another() {
        let store = r"C:\Program Files\WindowsApps\SpotifyAB.SpotifyMusic_1.2.3.0_x64__zpdnekdrzrea0\Spotify.exe";
        assert!(is_of("SpotifyAB.SpotifyMusic_zpdnekdrzrea0!Spotify", store, &[]));
        assert!(!is_of("SpotifyAB.SpotifyOther_zpdnekdrzrea0!Spotify", store, &[]));
        assert!(is_of("Spotify.exe", r"C:\Users\a\AppData\Roaming\Spotify\spotify.exe", &[]));
        assert!(is_of("Chrome", r"C:\Program Files\Google\Chrome\Application\chrome.exe", &[]));
        assert!(is_of("308046B0AF4A39CB", r"C:\Program Files\Mozilla Firefox\firefox.exe", &["308046B0AF4A39CB".into()]));
        assert!(!is_of("Chrome", store, &["Spotify".into()]) && !is_of("", "", &[]));
    }

    /// Words in white over its ground in the dark, and in black in the light, as the card draws them.
    #[test]
    fn words_read_on_every_cover() {
        let covers = [[0, 0, 0], [255, 255, 255], [0, 255, 255], [255, 0, 0], [0, 255, 0], [30, 60, 220], [128, 128, 128]];
        for (n, c) in covers.iter().enumerate() {
            let cover = Image { width: 9, height: 9, bgra: (0..81).flat_map(|i| if i % 9 < 5 { [c[0], c[1], c[2], 255] } else { let o = covers[(n + 1) % covers.len()]; [o[0], o[1], o[2], 255] }).collect() };
            for px in wash(&cover).bgra.chunks_exact(4) {
                let y = (0.0722 * f32::from(px[0]) + 0.7152 * f32::from(px[1]) + 0.2126 * f32::from(px[2])) / 255.0;
                let (linear, [seen, dark, light]) = (|v: f32| v.powf(2.2) + 0.05, crate::now::WASH);
                // The glass behind it at its worst.
                let (night, day) = ((y * seen + 0.45 * (1.0 - seen)) * (1.0 - dark), (y * seen + 0.6 * (1.0 - seen)) * (1.0 - light) + light);
                assert!(1.05 / linear(night) > 4.5, "{c:?} in the dark: {y}");
                assert!(linear(day) / 0.05 > 4.5, "{c:?} in the light: {y}");
            }
        }
    }

    #[test]
    fn time_and_elapsed_work() {
        assert_eq!(time_text(0.0), "0:00");
        assert_eq!(time_text(125.9), "2:05");
        assert_eq!(time_text(3661.0), "1:01:01");
        let p = Plays { pos: Some(10.0), end: Some(20.0), on: false, at: Some(std::time::Instant::now() - Duration::from_secs(5)), ..Default::default() };
        assert_eq!(p.elapsed(), Some(10.0));
        let q = Plays { pos: Some(10.0), end: Some(12.0), on: true, at: Some(std::time::Instant::now() - Duration::from_secs(5)), ..Default::default() };
        assert_eq!(q.elapsed(), Some(12.0));
    }

    /// Is a player for half a minute, which `next` and `pause` reach.
    #[test]
    #[ignore = "shows up in Windows as a player"]
    fn a_player() {
        use windows::Foundation::Uri;
        use windows::Media::{MediaPlaybackStatus as State, MediaPlaybackType, SystemMediaTransportControls as Controls, SystemMediaTransportControlsButton as Button};
        use windows::Storage::Streams::RandomAccessStreamReference;
        use windows::Win32::System::WinRT::ISystemMediaTransportControlsInterop;
        use windows::Win32::UI::WindowsAndMessaging::*;
        use windows_core::{HSTRING, factory, w};
        // SAFETY: a window of this thread, alive through the test.
        unsafe {
            let hwnd = CreateWindowExW(WINDOW_EX_STYLE(0), w!("STATIC"), w!("player"), WS_POPUP, 0, 0, 1, 1, None, None, None, None).unwrap();
            let c: Controls = factory::<Controls, ISystemMediaTransportControlsInterop>().unwrap().GetForWindow(hwnd).unwrap();
            for on in [c.SetIsEnabled(true), c.SetIsPlayEnabled(true), c.SetIsPauseEnabled(true), c.SetIsNextEnabled(true)] {
                on.unwrap();
            }
            let show = |c: &Controls, title: &str, art: bool| -> windows_core::Result<()> {
                let d = c.DisplayUpdater()?;
                d.SetType(MediaPlaybackType::Music)?;
                d.MusicProperties()?.SetTitle(&HSTRING::from(title))?;
                d.MusicProperties()?.SetArtist(&HSTRING::from("Meniscus"))?;
                if art {
                    d.SetThumbnail(&RandomAccessStreamReference::CreateFromUri(&Uri::CreateUri(&HSTRING::from("http://127.0.0.1:8791/c.jpg"))?)?)?;
                }
                d.Update()
            };
            show(&c, "A test track with a rather long title", true).unwrap();
            c.SetPlaybackStatus(State::Playing).unwrap();
            c.ButtonPressed(&TypedEventHandler::new(move |c: windows_core::Ref<'_, Controls>, e: windows_core::Ref<'_, windows::Media::SystemMediaTransportControlsButtonPressedEventArgs>| {
                let (Some(c), Some(e)) = (c.as_ref(), e.as_ref()) else { return Ok(()) };
                println!("pressed {:?}", e.Button()?);
                match e.Button()? {
                    Button::Next => show(c, "The second one", true),
                    Button::Pause => c.SetPlaybackStatus(State::Paused),
                    _ => c.SetPlaybackStatus(State::Playing),
                }
            }))
            .unwrap();
            let since = std::time::Instant::now();
            while since.elapsed().as_secs() < 30 {
                let mut msg = MSG::default();
                while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                    DispatchMessageW(&msg);
                }
                std::thread::sleep(Duration::from_millis(5));
            }
        }
    }
}

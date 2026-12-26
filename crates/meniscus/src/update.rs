//! Updates. Every few hours a short-lived process of ours asks GitHub for the newest version, and fetches its setup
//! where that is newer than this one. Only what was signed with our key is taken, and it is looked at again right before
//! it runs. The dock itself never goes online for it: it looks once a minute, with its clock, whether a setup is there,
//! and a card tells of it. It is installed when somebody clicks "Update now", or by itself while nobody is there.

mod net;
pub(crate) mod seal;

use crate::config::Config;
use net::Place;
use seal::Key;
use serde_json::{Value, json};
use std::fs::File;
use std::io::{Seek, Write};
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use windows::Win32::Foundation::{CloseHandle, HANDLE, HWND, LPARAM, WAIT_ABANDONED, WAIT_OBJECT_0, WPARAM};
use windows::Win32::Storage::FileSystem::FILE_SHARE_READ;
use windows::Win32::System::SystemInformation::GetTickCount;
use windows::Win32::System::Threading::{BELOW_NORMAL_PRIORITY_CLASS, CreateMutexW, NORMAL_PRIORITY_CLASS, WaitForSingleObject};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows_core::{BOOL, w};

/// `owner/repo` on GitHub, and the public key: `release/`, as it was when this was built. Without both there are no
/// updates, and nothing is said of them.
const SOURCE: &str = include_str!(concat!(env!("OUT_DIR"), "/source.txt"));
const KEY: &str = include_str!(concat!(env!("OUT_DIR"), "/key.pub"));
const OWN: &str = env!("CARGO_PKG_VERSION");

const NEWS: &str = "latest.json";
const SEAL: &str = "latest.json.sig";
/// No setup of ours is larger, and no news.
const MOST: u64 = 200 << 20;
const MOST_NEWS: usize = 64 << 10;

/// The processes that do the work: ask and fetch; run the setup; look at a release that was just made.
pub const CHECK: &str = "--update-check";
pub const NOW: &str = "--update-now";
pub const VERIFY: &str = "--update-verify";
/// Somebody waits for it: [`CHECK`] only asks, and the setup of [`NOW`] says what went wrong. Without it that runs only
/// what is here already, and only while nobody is there.
const BY_HAND: &str = "--by-hand";
/// What [`CHECK`] ends with when there is a newer version.
const NEWER: i32 = 10;

/// To the dock, from a setup: 1 while it does something that must not be cut off.
pub const BUSY: u32 = WM_APP + 57;

const MINUTE: Duration = Duration::from_secs(60);
const HOUR: u64 = 3600;
/// It is asked this often.
const EVERY: u64 = 6 * HOUR;
/// Nobody is there after so long without a key or the mouse. As in the setup.
const AWAY: Duration = Duration::from_secs(10 * 60);
/// The PC is left alone so long after the start before it is asked.
const SETTLED: Duration = Duration::from_secs(5 * 60);

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Wrong {
    Offline,
    Server,
    /// Not signed by us, or not what was signed.
    Fake,
    Disk,
    /// Its setup did not start.
    Start,
}

impl Wrong {
    const ALL: [Self; 5] = [Self::Offline, Self::Server, Self::Fake, Self::Disk, Self::Start];

    fn code(self) -> i32 {
        20 + self as i32
    }

    fn of(code: Option<i32>) -> Self {
        Self::ALL.into_iter().find(|w| Some(w.code()) == code).unwrap_or(Self::Start)
    }

    pub fn words(self) -> &'static str {
        match self {
            Self::Offline => "No connection. Are you online?",
            Self::Server => "GitHub has no answer right now",
            Self::Fake => "The download was not genuine",
            Self::Disk => "The download could not be saved",
            Self::Start => "The update could not be started",
        }
    }
}

type Done<T> = Result<T, Wrong>;

fn key() -> Option<Key> {
    seal::bytes(KEY)
}

/// Whether there are updates at all.
pub fn there() -> bool {
    static THERE: std::sync::LazyLock<bool> = std::sync::LazyLock::new(|| Place::of(SOURCE).is_some() && key().is_some());
    *THERE
}

/// `0.4.0` in its three numbers, and nothing that is written otherwise.
fn numbers(version: &str) -> Option<[u32; 3]> {
    let mut all = version.split('.').map(|p| p.parse().ok().filter(|n: &u32| n.to_string() == p));
    let out = [all.next()??, all.next()??, all.next()??];
    all.next().is_none().then_some(out)
}

/// Whether `a` is a higher version than `b`. What is no version is not.
fn newer(a: &str, b: &str) -> bool {
    matches!((numbers(a), numbers(b)), (Some(a), Some(b)) if a > b)
}

/// What a release says of itself.
#[derive(Clone, Debug, PartialEq)]
pub struct News {
    pub version: String,
    /// One or two plain lines.
    pub notes: String,
    file: String,
    size: u64,
    sum: [u8; 32],
}

impl News {
    /// The signature first: nothing is read out of words that are not ours.
    fn read(words: &[u8], sig: &[u8], key: &Key) -> Done<Self> {
        let seal = std::str::from_utf8(sig).ok().and_then(seal::bytes).ok_or(Wrong::Fake)?;
        if !seal::is_by(key, words, &seal) {
            return Err(Wrong::Fake);
        }
        Self::of(words).ok_or(Wrong::Fake)
    }

    fn of(words: &[u8]) -> Option<Self> {
        let v: Value = serde_json::from_slice(words).ok()?;
        let text = |name: &str| v[name].as_str().map(str::to_string);
        let file = text("file").filter(|f| f.len() < 80 && f.to_lowercase().ends_with(".exe") && !f.starts_with('.') && f.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b)))?;
        let notes: String = text("notes").unwrap_or_default().split_whitespace().collect::<Vec<_>>().join(" ").chars().take(240).collect();
        Some(Self {
            version: text("version").filter(|v| numbers(v).is_some())?,
            notes,
            file,
            size: v["size"].as_u64().filter(|n| (1..=MOST).contains(n))?,
            sum: seal::bytes(&text("sha256")?)?,
        })
    }

    /// Opens the setup at `path` if it is the one that was signed. Nobody can change, move or delete it while it is held.
    fn hold(&self, path: &Path) -> Done<File> {
        let mut file = std::fs::OpenOptions::new().read(true).share_mode(FILE_SHARE_READ.0).open(path).map_err(|_| Wrong::Disk)?;
        if file.metadata().map_err(|_| Wrong::Disk)?.len() != self.size {
            return Err(Wrong::Fake);
        }
        file.rewind().map_err(|_| Wrong::Disk)?;
        match seal::sha256(&file, self.size) {
            Some((sum, size)) if sum == self.sum && size == self.size => Ok(file),
            _ => Err(Wrong::Fake),
        }
    }
}

/// Where one release lies on this PC, and what may be taken into it.
struct Shelf<'a> {
    at: PathBuf,
    key: Key,
    own: &'a str,
}

impl Shelf<'static> {
    fn ours() -> Option<Self> {
        Some(Self { at: crate::boot::home()?.join("update"), key: key()?, own: OWN })
    }
}

impl Shelf<'_> {
    fn setup(&self, news: &News) -> PathBuf {
        self.at.join(&news.file)
    }

    /// What is known already of a version that is newer than this one.
    fn known(&self) -> Option<News> {
        let part = |name| std::fs::read(self.at.join(name)).ok().filter(|b| b.len() <= MOST_NEWS);
        News::read(&part(NEWS)?, &part(SEAL)?, &self.key).ok().filter(|n| newer(&n.version, self.own))
    }

    /// The same, once its setup is here as well. Whether that is whole is seen right before it runs.
    fn ready(&self) -> Option<News> {
        self.known().filter(|n| std::fs::metadata(self.setup(n)).is_ok_and(|m| m.len() == n.size))
    }

    fn clear(&self) {
        let _ = std::fs::remove_dir_all(&self.at);
    }

    /// Asks what the newest version is. None: this one.
    fn ask(&self, place: &Place) -> Done<Option<News>> {
        let words = net::small(place, NEWS, MOST_NEWS)?;
        let sig = net::small(place, SEAL, 1 << 10)?;
        let news = News::read(&words, &sig, &self.key)?;
        if !newer(&news.version, self.own) {
            self.clear();
            return Ok(None);
        }
        // The setup of another version goes.
        if self.known().is_some_and(|k| k != news) {
            self.clear();
        }
        std::fs::create_dir_all(&self.at).map_err(|_| Wrong::Disk)?;
        for (name, all) in [(NEWS, &words), (SEAL, &sig)] {
            crate::config::write_atomic(&self.at.join(name), all).map_err(|_| Wrong::Disk)?;
        }
        Ok(Some(news))
    }

    /// Fetches its setup, unless that is here already.
    fn fetch(&self, place: &Place, news: &News) -> Done<()> {
        let to = self.setup(news);
        if news.hold(&to).is_ok() {
            return Ok(());
        }
        let _ = std::fs::remove_file(&to);
        std::fs::create_dir_all(&self.at).map_err(|_| Wrong::Disk)?;
        let part = to.with_extension("part");
        let done = (|| {
            let mut file = File::create(&part).map_err(|_| Wrong::Disk)?;
            let mut all = 0;
            net::get(place, &news.file, &mut |bytes| {
                all += bytes.len() as u64;
                if all > news.size {
                    return Err(Wrong::Fake);
                }
                file.write_all(bytes).map_err(|_| Wrong::Disk)
            })?;
            file.sync_all().map_err(|_| Wrong::Disk)?;
            drop(file);
            if all < news.size {
                return Err(Wrong::Offline);
            }
            drop(news.hold(&part)?);
            std::fs::rename(&part, &to).map_err(|_| Wrong::Disk)
        })();
        if done.is_err() {
            let _ = std::fs::remove_file(&part);
        }
        done
    }

    /// Runs its setup. All is looked at anew, and the file is held from there until Windows has it running.
    fn run(&self, news: &News, args: &[&str]) -> Done<Child> {
        let to = self.setup(news);
        let known = self.known().filter(|n| n == news).ok_or(Wrong::Fake)?;
        let held = known.hold(&to).inspect_err(|_| drop(std::fs::remove_file(&to)))?;
        // As any program: this process may run behind the others, and what it starts would too.
        let child = Command::new(&to).args(args).current_dir(self.at.parent().unwrap_or(&self.at)).creation_flags(NORMAL_PRIORITY_CLASS.0).spawn();
        drop(held);
        child.map_err(|_| Wrong::Start)
    }
}

/// What is remembered of updates, beside the settings.
#[derive(Clone, Debug, Default, PartialEq)]
struct Past {
    /// The version whose dock ran last, and the one a card told of.
    ran: String,
    said: String,
    /// When it was asked last, in seconds since 1970.
    asked: u64,
}

impl Past {
    fn of(v: &Value) -> Self {
        let text = |name: &str| v[name].as_str().unwrap_or_default().to_string();
        Self { ran: text("ran"), said: text("said"), asked: v["asked"].as_u64().unwrap_or(0) }
    }

    fn json(&self) -> Value {
        json!({ "ran": self.ran, "said": self.said, "asked": self.asked })
    }

    fn load() -> Self {
        let at = crate::boot::home().map(|h| h.join("update.json"));
        Self::of(&at.and_then(|p| std::fs::read(p).ok()).and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default())
    }

    fn change(f: impl FnOnce(&mut Self)) {
        let mut now = Self::load();
        f(&mut now);
        if let Some(at) = crate::boot::home() {
            let _ = crate::config::write_atomic(&at.join("update.json"), now.json().to_string().as_bytes());
        }
    }
}

/// Seconds since 1970.
fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

/// Whether it is asked again, `asked` being the last time. The `first` time after a start is sooner.
fn due(on: bool, up: Duration, first: bool, asked: u64, now: u64) -> bool {
    // A clock that was set back does not keep it from asking.
    on && up >= SETTLED && (asked > now || now - asked >= if first { HOUR } else { EVERY })
}

/// How things are while a setup is ready.
#[derive(Clone, Debug)]
struct Now {
    /// Updates may go in by themselves.
    alone: bool,
    /// This version was tried before: it failed, or the one before it was put back.
    tried: bool,
    /// Since the last key or movement of the mouse.
    idle: Duration,
    /// A window of ours is open.
    open: bool,
    /// Something fills a screen: a game, a film.
    full: bool,
    /// See [`busy`].
    busy: bool,
}

/// Whether it goes in by itself now.
fn installs(n: &Now) -> bool {
    n.alone && !n.tried && n.idle >= AWAY && !n.open && !n.full && !n.busy
}

/// The version whose setup ran last. The setup takes that back where it changed nothing.
fn tried_at() -> Option<PathBuf> {
    crate::boot::home().map(|h| h.join("update.tried"))
}

fn was_tried(version: &str) -> bool {
    tried_at().and_then(|p| std::fs::read_to_string(p).ok()).is_some_and(|t| t.trim() == version)
}

/// In the middle of something that must not be cut off: work on files, an uninstaller, a replay being saved.
pub fn busy() -> bool {
    crate::job::any() || crate::replay::saving()
}

fn idle() -> Duration {
    let mut last = LASTINPUTINFO { cbSize: size_of::<LASTINPUTINFO>() as u32, dwTime: 0 };
    // SAFETY: a query into a local of the size told, and a plain one.
    unsafe {
        if !GetLastInputInfo(&mut last).as_bool() {
            return Duration::ZERO;
        }
        Duration::from_millis(GetTickCount().wrapping_sub(last.dwTime).into())
    }
}

/// Whether somebody is there to see a card: at the PC, with no game or film, and not to be left alone.
fn seen() -> bool {
    // SAFETY: a plain query.
    let front = unsafe { GetForegroundWindow() };
    idle() < MINUTE && !crate::quiet::on() && !plays() && !crate::window::fills_screen(front)
}

/// Whether a window of ours is open, and whether something fills a screen, whichever is in front.
fn screens() -> (bool, bool) {
    unsafe extern "system" fn each(h: HWND, to: LPARAM) -> BOOL {
        // SAFETY: `to` is the pair of the caller, alive while this runs; plain queries besides.
        unsafe {
            let to = &mut *(to.0 as *mut (bool, bool));
            let mut name = [0u16; 32];
            let n = GetClassNameW(h, &mut name).max(0) as usize;
            let seen = IsWindowVisible(h).as_bool();
            to.0 |= match String::from_utf16_lossy(&name[..n]).as_str() {
                // Put away, it still shows its meter in the tray.
                "meniscus.Tasks" => true,
                // One of files that is made ready waits unseen.
                "meniscus.Files" | "meniscus.Note" | "meniscus.Settings" | "meniscus.View" | "meniscus.Play" | "meniscus.Pick" | "meniscus.Snip" => seen,
                _ => false,
            };
            // What other programs lay over everything, as the counters of graphics cards, is no game.
            let over = GetWindowLongW(h, GWL_EXSTYLE) as u32 & (WS_EX_TOOLWINDOW.0 | WS_EX_TRANSPARENT.0 | WS_EX_NOACTIVATE.0) != 0;
            to.1 |= seen && !over && crate::window::fills_screen(h);
        }
        true.into()
    }
    let mut out = (false, plays());
    // SAFETY: the callback has this pair for as long as the call takes.
    let _ = unsafe { EnumWindows(Some(each), LPARAM(&raw mut out as isize)) };
    out
}

/// What Windows itself knows of games, films and presentations.
fn plays() -> bool {
    use notify::model::UserState::*;
    matches!(notify::system::user_state(), FullScreenGame | Presenting | Busy)
}

/// What the dock keeps in mind.
struct Watch {
    began: Instant,
    past: Past,
    /// The process that asks, and whether there was one since the start.
    child: Option<Child>,
    asked: bool,
    /// When a setup was last run from here, by itself.
    ran: Option<Instant>,
    ready: Option<News>,
    /// This version runs for the first time: what is new in it, to be told once somebody is there.
    fresh: Option<String>,
}

static ON: AtomicBool = AtomicBool::new(false);
static ALONE: AtomicBool = AtomicBool::new(false);
static WATCH: Mutex<Option<Watch>> = Mutex::new(None);

/// In the dock.
pub fn settings(c: &Config) {
    ON.store(c.updates, Relaxed);
    ALONE.store(c.updates && c.updates_alone, Relaxed);
}

/// In the dock, once a minute, with its clock.
pub fn tick() {
    if cfg!(test) || !there() {
        return;
    }
    let (Ok(mut slot), Some(shelf)) = (WATCH.try_lock(), Shelf::ours()) else { return };
    slot.get_or_insert_with(|| Watch::new(&shelf)).look(&shelf);
}

impl Watch {
    fn new(shelf: &Shelf) -> Self {
        let past = Past::load();
        let ready = shelf.ready();
        let fresh = newer(OWN, &past.ran).then(|| {
            // Its own news lie there still.
            let part = |name| std::fs::read(shelf.at.join(name)).unwrap_or_default();
            News::read(&part(NEWS), &part(SEAL), &shelf.key).ok().filter(|n| n.version == OWN).map(|n| n.notes).unwrap_or_default()
        });
        if fresh.is_none() && past.ran != OWN {
            Past::change(|p| p.ran = OWN.into());
        }
        Self { began: Instant::now(), past, child: None, asked: false, ran: None, ready, fresh }
    }

    fn look(&mut self, shelf: &Shelf) {
        if let Some(child) = &mut self.child {
            let Ok(ended) = child.try_wait() else { return self.child = None };
            let Some(end) = ended else { return };
            (self.child, self.past) = (None, Past::load());
            self.ready = shelf.ready();
            // Without an answer it is asked again in an hour.
            if Wrong::ALL.iter().any(|w| Some(w.code()) == end.code()) {
                self.past.asked = now().saturating_sub(EVERY - HOUR);
            }
        }
        if let Some(notes) = &self.fresh
            && seen()
        {
            card(&format!("Updated to {OWN}"), notes, None);
            self.fresh = None;
            Past::change(|p| p.ran = OWN.into());
            if self.ready.is_none() {
                shelf.clear();
            }
            return;
        }
        let on = ON.load(Relaxed);
        // The setup may find somebody there after all: then it is left for an hour. Most looks end with the first two.
        if let Some(news) = self.ready.as_ref().filter(|_| ALONE.load(Relaxed) && idle() >= AWAY && self.ran.is_none_or(|t| t.elapsed().as_secs() >= HOUR)) {
            let (open, full) = screens();
            if installs(&Now { alone: true, tried: was_tried(&news.version), idle: idle(), open, full, busy: busy() }) {
                self.ran = Some(Instant::now());
                return self.child = start(&[NOW]).ok();
            }
        }
        if let Some(news) = self.ready.as_ref().filter(|n| on && self.past.said != n.version && seen()) {
            card(&format!("Meniscus {} is ready", news.version), &news.notes, Some("Update now"));
            let version = news.version.clone();
            self.past.said = version.clone();
            return Past::change(|p| p.said = version);
        }
        if due(on, self.began.elapsed(), !self.asked, self.past.asked, now()) {
            (self.past.asked, self.asked) = (now(), true);
            Past::change(|p| p.asked = now());
            self.child = start(&[CHECK]).ok();
        }
    }
}

/// On a thread of its own: its picture is read first.
fn card(title: &str, body: &str, does: Option<&'static str>) {
    let (title, body) = (title.to_string(), body.to_string());
    std::thread::spawn(move || crate::toast::update_card(&title, &body, does));
}

/// A process of ours behind the others, for what goes online.
fn start(args: &[&str]) -> std::io::Result<Child> {
    Command::new(std::env::current_exe()?).args(args).creation_flags(BELOW_NORMAL_PRIORITY_CLASS.0).spawn()
}

/// The button of the card was clicked.
pub fn from_card() {
    std::thread::spawn(|| {
        let end = start(&[NOW, BY_HAND]).and_then(|mut c| c.wait());
        if !end.as_ref().is_ok_and(|e| e.success()) {
            crate::toast::update_card("Meniscus was not updated", Wrong::of(end.ok().and_then(|e| e.code())).words(), None);
        }
    });
}

/// What Settings know of it.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum Found {
    #[default]
    Unknown,
    Newest,
    News(News),
    Wrong(Wrong),
}

impl Found {
    /// What was found before, without asking.
    pub fn before() -> Self {
        Shelf::ours().filter(|_| there()).and_then(|s| s.known()).map_or(Self::Unknown, Self::News)
    }

    /// For pictures of the settings.
    pub fn made_up(version: &str, notes: &str) -> Self {
        Self::News(News { version: version.into(), notes: notes.into(), file: String::new(), size: 0, sum: [0; 32] })
    }
}

static FOUND: Mutex<Option<Found>> = Mutex::new(None);

/// Asks for the window `to`, or updates. It gets `msg` once [`found`] has the answer.
pub fn by_hand(update: bool, to: HWND, msg: u32) {
    let to = to.0 as isize;
    std::thread::spawn(move || {
        let code = start(&[if update { NOW } else { CHECK }, BY_HAND]).and_then(|mut c| c.wait()).ok().and_then(|e| e.code());
        let answer = match code {
            // The setup closes this window in a moment.
            Some(0) if update => Found::before(),
            Some(0) => Found::Newest,
            Some(NEWER) => Found::before(),
            code => Found::Wrong(Wrong::of(code)),
        };
        if let Ok(mut slot) = FOUND.lock() {
            *slot = Some(answer);
        }
        // SAFETY: a post without pointers.
        let _ = unsafe { PostMessageW(Some(HWND(to as _)), msg, WPARAM(0), LPARAM(0)) };
    });
}

pub fn found() -> Option<Found> {
    FOUND.lock().ok()?.take()
}

/// One process at a time sees to updates.
struct Alone(HANDLE);

impl Alone {
    fn wait() -> Option<Self> {
        // SAFETY: a mutex of ours, closed with it; its wait has an end.
        unsafe {
            let m = Self(CreateMutexW(None, false, w!("Local\\meniscus.update")).ok()?);
            let got = WaitForSingleObject(m.0, 20 * 60 * 1000);
            (got == WAIT_OBJECT_0 || got == WAIT_ABANDONED).then_some(m)
        }
    }
}

impl Drop for Alone {
    fn drop(&mut self) {
        // SAFETY: our own handle. The end of this process lets go of the mutex.
        let _ = unsafe { CloseHandle(self.0) };
    }
}

/// A process that sees to updates: what it ends with.
pub fn run(args: &[String]) -> i32 {
    let hand = args.iter().any(|a| a == BY_HAND);
    let done = if args[0] == VERIFY {
        // Before a release goes out, with the program that was just built for it.
        args.get(1).map_or(Err(Wrong::Disk), |at| verify(Path::new(at), &key().unwrap_or([0; 64]), OWN)).map(|()| 0)
    } else {
        online(&args[0], hand)
    };
    done.unwrap_or_else(|wrong| {
        if wrong != Wrong::Offline && args[0] != VERIFY {
            crate::stay::note(&format!("no update: {}", wrong.words()));
        }
        wrong.code()
    })
}

fn online(what: &str, hand: bool) -> Done<i32> {
    let (Some(place), Some(shelf)) = (Place::of(SOURCE), Shelf::ours()) else { return Err(Wrong::Server) };
    let _alone = Alone::wait().ok_or(Wrong::Disk)?;
    if what == CHECK {
        let news = shelf.ask(&place)?;
        // By hand it is fetched once it is wanted.
        if let Some(news) = news.as_ref().filter(|_| !hand) {
            shelf.fetch(&place, news)?;
        }
        return Ok(if news.is_some() { NEWER } else { 0 });
    }
    if !hand {
        return install(&shelf, &shelf.ready().ok_or(Wrong::Disk)?, false);
    }
    // It may be gone, or another one by now.
    let Some(news) = shelf.known().map_or_else(|| shelf.ask(&place), |n| Ok(Some(n)))? else { return Ok(0) };
    if shelf.fetch(&place, &news).is_err() {
        let Some(news) = shelf.ask(&place)? else { return Ok(0) };
        shelf.fetch(&place, &news)?;
        return install(&shelf, &news, true);
    }
    install(&shelf, &news, true)
}

fn install(shelf: &Shelf, news: &News, hand: bool) -> Done<i32> {
    // Before it runs: whatever becomes of it, it is not tried again and again.
    let tried = tried_at().ok_or(Wrong::Disk)?;
    crate::config::write_atomic(&tried, news.version.as_bytes()).map_err(|_| Wrong::Disk)?;
    let done = shelf.run(news, &["--update", if hand { BY_HAND } else { "--away" }]);
    // Then it is the download that was wrong, and it is fetched again.
    if matches!(done, Err(Wrong::Fake | Wrong::Disk)) {
        let _ = std::fs::remove_file(tried);
    }
    done.map(|_| 0)
}

/// Whether the release in `at` is one that an installed Meniscus would take, but for its being version `own`.
fn verify(at: &Path, key: &Key, own: &str) -> Done<()> {
    let part = |name| std::fs::read(at.join(name)).map_err(|_| Wrong::Disk);
    let news = News::read(&part(NEWS)?, &part(SEAL)?, key)?;
    news.hold(&at.join(&news.file))?;
    if news.version == own { Ok(()) } else { Err(Wrong::Fake) }
}

#[cfg(test)]
mod tests;

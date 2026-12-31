//! What the launcher finds beside apps: an answer, a command, things to do at once, pages of Windows'
//! settings, and files. What was picked before for what is typed comes first.
//! Files come from our own index (`names`), and until that is written for the first time from a walk through
//! the user's own folders. All of it is looked up on one thread, and only the newest question matters.

use crate::actions::{self, Action};
use crate::config::Config;
use crate::learned::{self, Picks};
use crate::names;
use crate::open::{self, Start};
use start::search::{self, fold};
use start::sources;
use start::units::{self, Answer};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};
use ui::{Icon, Ui};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Direct2D::ID2D1Bitmap1;
use windows::Win32::Storage::FileSystem::SearchPathW;
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx};
use windows::Win32::UI::Shell::{FOLDERID_Desktop, FOLDERID_Documents, FOLDERID_Downloads, FOLDERID_Music, FOLDERID_Pictures, FOLDERID_Videos};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows_core::{HSTRING, PCWSTR, w};

/// To the window given to `Find::begin`: files were found.
pub const WM_FOUND: u32 = WM_APP + 14;
const MOST: usize = 6;
/// After so long without a question an index that is out of date is let go of. Any other stays.
const DOZE: Duration = Duration::from_secs(20);
const ICON_PX: i32 = 48;

/// Where the web is searched.
pub const WEB: [(&str, &str); 3] = [("Google", "https://www.google.com/search?q="), ("Bing", "https://www.bing.com/search?q="), ("DuckDuckGo", "https://duckduckgo.com/?q=")];

#[derive(Clone, Debug, PartialEq)]
pub enum Act {
    /// The result of an answer, for the clipboard.
    Copy(String),
    Run(String),
    /// A page of Windows' settings.
    Page(String),
    File(String),
    Do(Action),
    /// A command for a terminal of its own.
    Terminal(String),
    End(crate::ending::Target),
}

impl Act {
    /// What a pick of it is remembered by. The web and typed commands are not.
    pub fn key(&self) -> Option<String> {
        match self {
            Self::Page(link) if !link.starts_with("http") => Some(format!("p:{link}")),
            Self::File(path) => Some(format!("f:{path}")),
            Self::Do(a) => Some(a.key()),
            _ => None,
        }
    }
}

/// Why the first row stands above the apps, if it does.
#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub enum Top {
    #[default]
    No,
    /// It was said whole: it goes above apps whose names do not begin with what was typed.
    Meant,
    /// It was picked before.
    Learned,
}

#[derive(Clone)]
pub struct Row {
    pub act: Act,
    pub name: String,
    pub note: String,
    pub icon: Icon,
    pub picture: Option<ID2D1Bitmap1>,
    /// Of a file: its ending, drawn on a page where Windows has no drawing of a program's own.
    pub ending: Option<String>,
}

/// A file found: its row, and what it is, to tell whether it still fits.
#[derive(Clone)]
struct File {
    row: Row,
    dir: bool,
    time: u32,
}

#[derive(Clone)]
enum Pic {
    Raw(shelldata::Image),
    Premul(u32, u32, Vec<u8>),
}

struct Hit {
    found: seek::Hit,
    icon: Option<Pic>,
}

struct Page {
    entry: search::Entry,
    name: String,
    link: String,
}

/// An app as it is matched, and what a pick of it is remembered by.
struct App {
    entry: search::Entry,
    key: String,
}

static PAGES: OnceLock<Vec<Page>> = OnceLock::new();
static FOUND: Mutex<Option<(u64, Vec<Hit>)>> = Mutex::new(None);

#[derive(Default)]
pub struct Find {
    pub scope: usize,
    pub rows: Vec<Row>,
    pub top: Top,
    pub answer: Option<Answer>,
    /// The apps that fit what is typed, the best first.
    pub matched: Vec<usize>,
    /// Files were asked for and have not come yet.
    pub pending: bool,
    /// The rows are these, the files, and the web's.
    head: Vec<Row>,
    files: Vec<File>,
    web: Option<Row>,
    /// What is typed, whether picks count, and the key of what was said whole.
    query: String,
    learns: bool,
    meant: Option<String>,
    apps: Vec<App>,
    /// Read once the words ask for them.
    vpns: Option<Vec<(String, bool)>>,
    turn: u64,
    /// Read when a line first asks to end something.
    procs: Option<(Instant, Vec<crate::ending::Proc>)>,
    /// The newest turn, for the thread to give up older ones.
    live: Arc<AtomicU64>,
    ask: Option<Sender<(u64, String, usize)>>,
}

impl Find {
    /// The launcher opens: starts the thread that looks things up, once, and has it get ready.
    pub fn begin(&mut self, to: HWND) {
        learned::open();
        crate::rates::tell(to);
        self.prepare(to);
    }

    /// Has the index and the programs ready before anybody asks: the first question finds them there.
    pub fn prepare(&mut self, to: HWND) {
        if self.ask.is_none() {
            let (tx, rx) = channel();
            let (to, live) = (to.0 as isize, self.live.clone());
            let _ = std::thread::Builder::new().name("find".into()).spawn(move || work(&rx, to, &live));
            self.ask = Some(tx);
        }
        if let Some(ask) = &self.ask {
            let _ = ask.send((self.turn, String::new(), 0));
        }
    }

    /// The apps there are, each with its name and its key.
    pub fn set_apps(&mut self, all: impl Iterator<Item = (String, String)>) {
        // Ours is still found by the name of the one it stands for.
        let other = |key: &str| Vec::from_iter(crate::art::is_explorer(key).then(|| "File Explorer".to_string()));
        self.apps = all.map(|(name, key)| App { entry: search::Entry::new(&name, &other(&key)), key: format!("a:{key}") }).collect();
        self.matched.clear();
    }

    pub fn catalogued(&self, count: usize) -> bool { self.apps.len() == count }

    pub fn clear(&mut self) {
        self.next();
        self.rows.clear();
        self.head.clear();
        self.files.clear();
        self.matched.clear();
        self.query.clear();
        self.scope = 0;
        (self.web, self.answer, self.vpns, self.top, self.pending) = (None, None, None, Top::No, false);
        self.procs = None;
    }

    /// Whether what is typed waits for the rates that just came.
    pub fn wants_rates(&self) -> bool {
        self.answer.is_none() && start::money::asked(&self.query).is_some()
    }

    fn next(&mut self) {
        self.turn += 1;
        self.live.store(self.turn, Relaxed);
    }

    /// Made-up processes, for the test pictures: those of this PC stay out of them.
    pub fn pretend_procs(&mut self, all: Vec<crate::ending::Proc>) {
        self.procs = Some((Instant::now(), all));
    }

    /// The query changed.
    pub fn ask(&mut self, query: &str, c: &Config) {
        let q = query.trim();
        if q.is_empty() { self.scope = 0; }
        self.next();
        let folded = fold(q);
        let long = q.chars().nth(1).is_some();
        // Files found for the last query stay as long as they fit this one too.
        let parsed = seek::Query::new(q, seek::Clock::now());
        self.files.retain(|f| {
            let folder = match &f.row.act {
                Act::File(p) => p.rsplit_once('\\').map_or("", |p| p.0),
                _ => "",
            };
            c.find_files && long && parsed.nearly(&f.row.name, folder, f.dir, f.time)
        });
        self.head.clear();
        self.matched.clear();
        (self.query, self.learns, self.meant, self.web, self.pending) = (q.into(), c.learn, None, None, false);
        // An answer stays while the question is being typed on.
        self.answer = c.answers.then(|| units::answer(q).or_else(|| crate::rates::answer(q)).or_else(|| self.answer.take().filter(|a| units::unfinished(q, a)))).flatten();
        // `>` and a command: nothing else is looked for.
        if let Some(command) = q.strip_prefix('>') {
            let command = command.trim();
            (self.answer, self.files) = (None, Vec::new());
            if !command.is_empty() {
                self.head.push(row(Act::Terminal(command.into()), command.into(), "Run in a terminal", Icon::Keyboard));
            }
            return self.settle(&learned::picks(q, false));
        }
        if self.ends(q) {
            (self.answer, self.files) = (None, Vec::new());
            return self.settle(&learned::picks(q, false));
        }
        if q.is_empty() {
            return self.settle(&learned::picks(q, false));
        }
        let picks = learned::picks(q, c.learn);
        if command(q).is_some() {
            self.head.push(row(Act::Run(q.into()), q.into(), "Run", Icon::Play));
        }
        let fits: Vec<(u32, usize)> = self.apps.iter().enumerate().filter_map(|(i, a)| Some((search::score(&a.entry, &folded)?, i))).collect();
        let named = fits.iter().any(|f| !search::loose(f.0));
        if c.actions {
            self.actions(q);
        }
        if c.find_pages {
            self.pages(&folded, named && self.scope == 0);
        }
        if c.learn {
            self.recall(&picks, c);
        }
        if let Some((name, link)) = c.web.checked_sub(1).and_then(|n| WEB.get(n)) {
            self.web = Some(row(Act::Page(format!("{link}{}", escaped(q))), q.into(), &format!("Search with {name}"), Icon::Globe));
        }
        self.order(fits, named, &folded, &picks);
        if long && matches!(self.scope, 0 | 2 | 3)
            && c.find_files
            && let Some(ask) = &self.ask
        {
            self.pending = ask.send((self.turn, q.to_string(), self.scope)).is_ok();
        }
        self.settle(&picks);
    }

    /// The apps, what was picked before first, then what fits best and is opened often. Those that only
    /// have the letters far apart or wrong give way to what was found by name.
    /// `end name`: the programs by that name, if there are any.
    fn ends(&mut self, q: &str) -> bool {
        let Some(name) = crate::ending::asked(q) else { return false };
        if self.procs.as_ref().is_none_or(|p| p.0.elapsed() > Duration::from_secs(3)) {
            self.procs = Some((Instant::now(), crate::ending::processes()));
        }
        let offers = self.procs.as_ref().map_or_else(Vec::new, |p| crate::ending::offers(&p.1, &name));
        for t in offers {
            let (name, note) = (format!("End {}", t.name), crate::ending::told(&t));
            self.head.push(row(Act::End(t), name, &note, Icon::Close));
        }
        !self.head.is_empty()
    }

    fn order(&mut self, fits: Vec<(u32, usize)>, named: bool, q: &str, picks: &Picks) {
        let others = self.answer.is_some() || self.head.iter().any(|r| r.act.key().is_some());
        let mut all: Vec<(u32, usize)> = fits
            .into_iter()
            .filter(|&(s, i)| !search::loose(s) || !named && (!others || search::mistyped(&self.apps[i].entry, q)))
            .map(|(s, i)| {
                let key = &self.apps[i].key;
                let picked = picks.score(key);
                let first = if picked >= learned::MATTERS { 100_000 + (picked * 1000.0) as u32 } else { 0 };
                (first + s + search::use_bonus(picks.uses(key).round() as u32), i)
            })
            .collect();
        all.sort_unstable_by_key(|a| (std::cmp::Reverse(a.0), a.1));
        self.matched = all.into_iter().map(|a| a.1).collect();
    }

    fn actions(&mut self, q: &str) {
        if actions::about_vpn(q) && self.vpns.is_none() {
            self.vpns = Some(actions::vpns());
        }
        for (a, whole) in actions::matching(q, self.vpns.as_deref().unwrap_or_default()) {
            let act = Act::Do(a.clone());
            if whole && self.meant.is_none() {
                self.meant = act.key();
            }
            self.head.push(row(act, a.name(), "Action", a.icon()));
        }
    }

    /// The common pages first, then Windows' own list. Words typed wrong are only guessed at where nothing
    /// else is called so.
    fn pages(&mut self, q: &str, named: bool) {
        let mut found: Vec<(&str, &str)> = Vec::new();
        for (i, said) in search::common_pages(q).into_iter().take(2) {
            let (name, link, _) = search::COMMON_PAGES[i];
            if said && self.meant.is_none() {
                self.meant = Act::Page(link.into()).key();
            }
            found.push((name, link));
        }
        if let Some(pages) = PAGES.get() {
            let mut best: Vec<(u32, &Page)> = pages.iter().filter_map(|p| Some((search::right(&p.entry, q)?, p))).filter(|b| b.0 > 2000).collect();
            if best.is_empty() && found.is_empty() && !named {
                // Looking closely takes a moment: only where a piece of the longest word stands.
                let longest = q.split(' ').max_by_key(|w| w.len()).unwrap_or_default();
                let pieces = if seek::typo::most(longest) > 0 { seek::typo::pieces(longest) } else { Vec::new() };
                let has = |s: &str| pieces.iter().any(|p| std::str::from_utf8(&p.0).is_ok_and(|p| s.contains(p)));
                best = pages.iter().filter(|p| (has(&p.entry.name) || has(&p.entry.keywords)) && search::mistyped(&p.entry, q)).map(|p| (0, p)).collect();
            }
            best.sort_by_key(|b| std::cmp::Reverse(b.0));
            for (_, p) in best {
                if found.len() < 2 && !found.iter().any(|f| f.0.eq_ignore_ascii_case(&p.name) || f.1 == p.link) {
                    found.push((&p.name, &p.link));
                }
            }
        }
        let apps = &self.apps;
        found.retain(|f| {
            let name = fold(f.0);
            !apps.iter().any(|a| a.entry.name == name)
        });
        self.head.extend(found.into_iter().map(|(name, link)| page_row(name, link)));
    }

    /// What was picked for these words before is there, even if the words alone would not find it.
    fn recall(&mut self, picks: &Picks, c: &Config) {
        let Some(key) = picks.best() else { return };
        if self.head.iter().any(|r| r.act.key().as_deref() == Some(key)) {
            return;
        }
        if let Some(link) = key.strip_prefix("p:").filter(|_| c.find_pages) {
            let common = search::COMMON_PAGES.iter().find(|p| p.1 == link).map(|p| p.0);
            let name = common.or_else(|| PAGES.get()?.iter().find(|p| p.link == link).map(|p| p.name.as_str()));
            self.head.extend(name.map(|n| page_row(n, link)));
        }
        // A share that is away would hold the typing up: it is taken on trust.
        if let Some(path) = key.strip_prefix("f:").filter(|p| c.find_files && (p.starts_with(r"\\") || Path::new(p).exists())) {
            self.head.push(file_row(path.into(), None));
        }
    }

    /// Puts the rows together: what was picked before first, the web last. The web waits for the files
    /// where it would stand alone, so that what is first does not change under Enter.
    fn settle(&mut self, picks: &Picks) {
        let mut rows = self.head.clone();
        for f in &self.files {
            match rows.iter_mut().find(|r| r.act == f.row.act) {
                Some(r) => r.picture.clone_from(&f.row.picture),
                None => rows.push(f.row.clone()),
            }
        }
        // What was said whole goes before other rows, what was picked before all of them.
        let weigh = |r: &Row| {
            let key = r.act.key();
            let picked = key.as_deref().filter(|_| self.learns).map_or(0.0, |k| picks.score(k));
            if picked >= learned::MATTERS { 1.0 + picked } else if key.is_some() && key == self.meant { 0.5 } else { 0.0 }
        };
        let mut all: Vec<(f32, Row)> = rows.into_iter().map(|r| (weigh(&r), r)).collect();
        all.sort_by(|a, b| b.0.total_cmp(&a.0));
        let first = all.first().and_then(|r| r.1.act.key());
        let best = picks.best().filter(|_| self.learns);
        self.top = match (best, &first) {
            (Some(b), Some(f)) if b == f => Top::Learned,
            // An app picked before beats it.
            (Some(b), _) if b.starts_with("a:") => Top::No,
            _ if first.is_some() && first == self.meant => Top::Meant,
            _ => Top::No,
        };
        // The web alone waits for the files, so that it does not come up and leave again. Once it stands there it
        // stays while one types on.
        let stands = self.rows.iter().any(is_web);
        let held = self.pending && !stands && all.is_empty() && self.answer.is_none() && self.matched.is_empty();
        self.rows = all.into_iter().map(|r| r.1).chain(self.web.clone().filter(|_| !held)).collect();
        if self.scope != 0 {
            self.answer = None;
            self.top = Top::No;
            if self.scope != 1 { self.matched.clear(); }
            self.rows.retain(|r| match (&r.act, self.scope) {
                (Act::File(_), 2 | 3) => self.files.iter().any(|f| f.row.act == r.act && f.dir == (self.scope == 3)),
                (Act::Page(link), 4) => !link.starts_with("http"),
                (_, 5) => is_web(r),
                _ => false,
            });
        }
    }

    /// Takes in the files the thread found. `chosen`: the arrows have left the first thing.
    pub fn ready(&mut self, ui: &Ui, chosen: bool) {
        let Some((turn, hits)) = FOUND.lock().ok().and_then(|mut f| f.take()) else { return };
        if turn != self.turn {
            return;
        }
        let picture = |i: Pic| match i {
            Pic::Raw(i) => ui.paint.picture(i.width, i.height, &i.to_premultiplied_bgra()).ok(),
            Pic::Premul(w, h, px) => ui.paint.picture(w, h, &px).ok(),
        };
        let clock = seek::Clock::now();
        let dated = seek::Query::new(&self.query, clock).dated();
        let files = hits.into_iter().map(|h| {
            let mut row = file_row(h.found.path, h.icon.and_then(picture));
            row.note = why(row.note, h.found.time, h.found.size, dated.then_some(clock));
            row.ending = row.ending.filter(|_| !h.found.dir);
            File { row, dir: h.found.dir, time: h.found.time }
        });
        self.take_in(files.collect(), chosen);
    }

    /// For pictures: files as the thread would bring them, made up, each with the icon of a file like it.
    pub fn pretend(&mut self, ui: &Ui, found: Vec<(seek::Hit, PathBuf)>) {
        let hits = found.into_iter().map(|(found, like)| Hit { found, icon: shelldata::icons::icon_for_path(&like.to_string_lossy(), ICON_PX).map(Pic::Raw) }).collect();
        if let Ok(mut f) = FOUND.lock() {
            *f = Some((self.turn, hits));
        }
        self.pending = true;
        self.ready(ui, false);
    }

    /// Files come in under what is there: the first row stays where it was, unless one of them is called
    /// just what was typed. After the arrows were used, no row moves at all.
    fn take_in(&mut self, files: Vec<File>, chosen: bool) {
        self.files = files;
        // Only their icons came.
        if !std::mem::take(&mut self.pending) {
            for r in &mut self.rows {
                if let Some(f) = self.files.iter().find(|f| f.row.act == r.act) {
                    r.picture.clone_from(&f.row.picture);
                }
            }
            return;
        }
        let shown = std::mem::take(&mut self.rows);
        let top = self.top;
        let picks = learned::picks(&self.query, self.learns);
        self.settle(&picks);
        if chosen {
            let new = std::mem::replace(&mut self.rows, shown);
            for n in new {
                match self.rows.iter_mut().find(|r| r.act == n.act) {
                    Some(r) => r.picture = n.picture,
                    None => self.rows.push(n),
                }
            }
            self.top = top;
            return;
        }
        let web = self.web.as_ref().map(|w| &w.act);
        if let Some(first) = shown.into_iter().next().filter(|f| Some(&f.act) != web) {
            let at = self.rows.iter().position(|r| r.act == first.act);
            let first = at.map_or(first, |i| self.rows.remove(i));
            self.rows.insert(0, first);
            self.top = top;
        }
        let typed = fold(&self.query);
        // Apps and pages are what a plain word means: some folder of a program is often called the same. A name
        // typed with its ending means the file.
        let alone = self.matched.is_empty() && self.answer.is_none() && !self.head.iter().any(|r| r.act.key().is_some());
        let exact = self.files.iter().filter(|_| alone || typed.contains('.')).find(|f| is_called(&f.row.name, &typed)).map(|f| f.row.act.clone());
        if self.top != Top::Learned
            && let Some(at) = exact.and_then(|e| self.rows.iter().position(|r| r.act == e))
        {
            let row = self.rows.remove(at);
            self.rows.insert(0, row);
            self.top = Top::Meant;
        }
    }
}

/// The row that looks on the web for what is typed.
fn is_web(r: &Row) -> bool {
    r.icon == Icon::Globe && r.note.starts_with("Search with ")
}

/// Whether a file is called just so, with or without its ending.
fn is_called(name: &str, typed: &str) -> bool {
    let name = fold(name);
    name.strip_prefix(typed).is_some_and(|rest| rest.is_empty() || rest.starts_with('.') && !rest[1..].contains('.'))
}

/// Why a file is there, in few words: its folder, and when it was changed or how large it is, where that
/// was asked.
fn why(folder: String, time: u32, size: Option<u64>, clock: Option<seek::Clock>) -> String {
    const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
    let when = clock.map(|c| match (c.day_of(time), c.day()) {
        (d, now) if d == now => "today".into(),
        (d, now) if d == now - 1 => "yesterday".into(),
        (d, now) => {
            let (y, m, day) = seek::date(d);
            let month = MONTHS[(m as usize - 1) % 12];
            if y == seek::date(now).0 { format!("{day} {month}") } else { format!("{month} {y}") }
        }
    });
    let size = size.map(crate::files::folder::bytes);
    [Some(folder), when, size].into_iter().flatten().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" · ")
}

fn row(act: Act, name: String, note: &str, icon: Icon) -> Row {
    Row { act, name, note: note.into(), icon, picture: None, ending: None }
}

fn page_row(name: &str, link: &str) -> Row {
    let note = if link.starts_with("windowsdefender:") { "Windows Security" } else { "Windows settings" };
    row(Act::Page(link.into()), name.into(), note, Icon::Gear)
}

fn file_row(path: String, picture: Option<ID2D1Bitmap1>) -> Row {
    let p = Path::new(&path);
    let part = |p: Option<&std::ffi::OsStr>| p.map(|s| s.to_string_lossy().into_owned());
    let name = part(p.file_name()).unwrap_or_else(|| path.clone());
    let note = part(p.parent().and_then(Path::file_name)).unwrap_or_default();
    let ending = p.extension().map(|e| e.to_string_lossy().to_ascii_lowercase());
    Row { picture, ending, ..row(Act::File(path), name, &note, Icon::Folder) }
}

/// As it stands in a link.
pub(crate) fn escaped(q: &str) -> String {
    q.bytes().map(|b| if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) { char::from(b).to_string() } else { format!("%{b:02X}") }).collect()
}

/// Does what a row says.
pub fn act(what: &Act, owner: HWND) {
    match what {
        Act::Copy(s) => drop(sources::copy_text(owner, s)),
        Act::Do(Action::Vpn(entry, connect)) => actions::dial(entry.clone(), *connect),
        // Once the launcher is out of the picture.
        Act::Do(Action::Snip) => drop(std::thread::spawn(|| {
            std::thread::sleep(Duration::from_millis(450));
            crate::snip::start();
        })),
        // The others are the scene's to do.
        Act::Do(_) => {}
        Act::Terminal(command) => terminal(command),
        Act::End(target) => {
            let target = target.clone();
            std::thread::spawn(move || crate::ending::end(&target));
        }
        Act::File(p) => open::start(&Start::Path(p.clone())),
        Act::Page(link) => run(link.clone(), None),
        Act::Run(q) => match command(q) {
            Some((file, None)) if Path::new(&file).is_dir() => open::start(&Start::Path(file)),
            Some((file, with)) => run(file, with),
            // Windows may know it by another way, as an app that told it its name.
            None => {
                let (file, with) = parts(q);
                run(file, with);
            }
        },
    }
}

/// What `cmd` is told so that it runs the line as typed, and stays.
fn kept_open(command: &str) -> String {
    format!("/s /k \"{command}\"")
}

/// A terminal of its own at the user's folder. Windows puts it in the terminal the user has chosen.
fn terminal(command: &str) {
    use std::os::windows::process::CommandExt;
    const NEW_CONSOLE: u32 = 0x10;
    // SAFETY: what starts may come to the front.
    let _ = unsafe { AllowSetForegroundWindow(ASFW_ANY) };
    let home = std::env::var_os("USERPROFILE").unwrap_or_else(|| ".".into());
    let _ = std::process::Command::new("cmd.exe").raw_arg(kept_open(command)).current_dir(home).creation_flags(NEW_CONSOLE).spawn();
}

fn run(file: String, with: Option<String>) {
    // SAFETY: what starts may come to the front.
    let _ = unsafe { AllowSetForegroundWindow(ASFW_ANY) };
    std::thread::spawn(move || {
        // SAFETY: COM for this short thread, which ends with it.
        let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
        if sources::shell_execute(&file, None, with.as_deref()).is_err() {
            // SAFETY: a plain call.
            let _ = unsafe { windows::Win32::System::Diagnostics::Debug::MessageBeep(MB_ICONWARNING) };
        }
    });
}

/// The program and what it is told.
pub(crate) fn parts(q: &str) -> (String, Option<String>) {
    let q = q.trim();
    let (file, rest) = match q.strip_prefix('"').and_then(|r| r.split_once('"')) {
        Some(p) => p,
        None => q.split_once(' ').unwrap_or((q, "")),
    };
    (file.to_string(), Some(rest.trim().to_string()).filter(|r| !r.is_empty()))
}

/// The programs that a typed word starts, as small numbers: asking Windows at every letter takes a moment.
static PROGRAMS: Mutex<Option<(Instant, Vec<u64>)>> = Mutex::new(None);
const STARTS: [&str; 5] = [".exe", ".msc", ".cpl", ".bat", ".cmd"];

fn number(name: &str) -> u64 {
    let mut h = std::hash::DefaultHasher::new();
    std::hash::Hasher::write(&mut h, name.as_bytes());
    std::hash::Hasher::finish(&h)
}

/// Reads which programs there are where Windows looks for one, unless that was done a while ago.
fn programs() {
    if PROGRAMS.lock().is_ok_and(|p| p.as_ref().is_some_and(|p| p.0.elapsed() < Duration::from_secs(600))) {
        return;
    }
    let root = std::env::var("SystemRoot").unwrap_or_default();
    let own = std::env::current_exe().ok().and_then(|e| e.parent().map(Path::to_path_buf));
    let path = std::env::var_os("PATH").unwrap_or_default();
    let all = own.into_iter().chain([PathBuf::from(&root).join("System32"), PathBuf::from(&root)]).chain(std::env::split_paths(&path));
    let mut found = Vec::new();
    for e in all.flat_map(|d| std::fs::read_dir(d).into_iter().flatten().flatten()) {
        let name = e.file_name().to_string_lossy().to_lowercase();
        if let Some(end) = STARTS.iter().find(|s| name.ends_with(**s)) {
            found.push(number(&name));
            if *end == ".exe" {
                found.push(number(&name[..name.len() - end.len()]));
            }
        }
    }
    found.sort_unstable();
    found.dedup();
    if let Ok(mut p) = PROGRAMS.lock() {
        *p = Some((Instant::now(), found));
    }
}

/// Whether Windows finds a program by this name.
fn program(file: &str) -> bool {
    let low = file.to_lowercase();
    if !file.contains('\\')
        && let Some((_, all)) = PROGRAMS.lock().ok().as_deref().and_then(Option::as_ref)
    {
        return all.binary_search(&number(&low)).is_ok();
    }
    let mut found = [0u16; 520];
    // SAFETY: names as terminated strings, a buffer of its length.
    let n = unsafe { SearchPathW(PCWSTR::null(), &HSTRING::from(file), w!(".exe"), Some(&mut found), None) } as usize;
    let found = String::from_utf16_lossy(&found[..n.min(520)]).to_lowercase();
    n > 0 && STARTS.into_iter().any(|e| found.ends_with(e))
}

/// What a typed line starts, if it is one that starts something.
pub(crate) fn command(q: &str) -> Option<(String, Option<String>)> {
    let q = sources::expand_env(q.trim());
    let low = q.to_lowercase();
    if ["http://", "https://", "ms-settings:", "shell:"].iter().any(|s| low.starts_with(s) && low.len() > s.len()) {
        return Some((q, None));
    }
    if q.len() > 1 && (q.contains('\\') || q.ends_with(':')) && Path::new(&q).exists() {
        return Some((q, None));
    }
    let (file, with) = parts(&q);
    if file.len() < 2 || file.contains(['/', '*', '?']) {
        return None;
    }
    program(&file).then_some((file, with))
}

fn work(rx: &Receiver<(u64, String, usize)>, to: isize, live: &AtomicU64) {
    PAGES.get_or_init(pages);
    let post = |turn, hits| {
        if let Ok(mut f) = FOUND.lock() {
            *f = Some((turn, hits));
        }
        // SAFETY: a post without pointers to a window that may be gone.
        let _ = unsafe { PostMessageW(Some(HWND(to as _)), WM_FOUND, WPARAM(0), LPARAM(0)) };
    };
    let mut asked = Asked::default();
    let (mut next, mut began) = (None, false);
    loop {
        let job = match next.take() {
            Some(j) => Ok(j),
            None => rx.recv_timeout(DOZE).or_else(|e| match e {
                RecvTimeoutError::Disconnected => Err(e),
                RecvTimeoutError::Timeout => {
                    let had_icons = !asked.icons.is_empty();
                    asked.icons.clear();
                    asked.icons.shrink_to_fit();
                    if names::doze() || had_icons {
                        crate::lean::aside();
                    }
                    rx.recv().map_err(|_| RecvTimeoutError::Disconnected)
                }
            }),
        };
        let Ok(mut job) = job else { return };
        while let Ok(j) = rx.try_recv() {
            job = j;
        }
        let (turn, q, scope) = job;
        if q.is_empty() {
            names::ask(|_| ());
            programs();
            // The first time that is much, and nobody may have asked yet.
            if !std::mem::replace(&mut began, true) {
                crate::lean::aside();
            }
            continue;
        }
        let mut newer = || {
            next = next.take().or_else(|| rx.try_recv().ok());
            next.is_some()
        };
        let matches = |h: &seek::Hit| !matches!(scope, 2 | 3) || h.dir == (scope == 3);
        let limit = if matches!(scope, 2 | 3) { MOST * 32 } else { MOST };
        let found: Vec<_> = indexed(&q, Some((live, turn)), limit)
            .map(|hits| hits.into_iter().filter(matches).take(MOST).collect())
            .unwrap_or_else(|| best(walk(&q, &mut newer).into_iter().filter(matches).collect(), &q));
        if newer() || live.load(Relaxed) != turn {
            continue;
        }
        // The names at once, with the icons that are there; the others follow.
        let paths: Vec<String> = found.iter().map(|h| h.path.clone()).collect();
        let dirs: Vec<bool> = found.iter().map(|h| h.dir).collect();
        let kinds: Vec<String> = paths.iter().zip(&dirs).map(|(p, &d)| if d { "folder".into() } else { kind(p) }).collect();
        let all = |icons: Vec<Option<Pic>>| found.iter().cloned().zip(icons).map(|(found, icon)| Hit { found, icon }).collect::<Vec<_>>();
        let have = asked.have(&kinds);
        let missing = have.iter().zip(&kinds).any(|(h, k)| h.is_none() && !k.is_empty() && !crate::files::folder::bare(k));
        post(turn, all(have));
        if missing && !newer() {
            asked.fetch(&kinds, &paths);
            post(turn, all(asked.have(&kinds)));
        }
    }
}

fn pages() -> Vec<Page> {
    sources::load_settings().into_iter().map(|s| Page { entry: search::Entry::new(&s.name, &s.keywords), name: s.name, link: s.link }).collect()
}

/// The icons that were shown last.
#[derive(Default)]
struct Asked {
    icons: Vec<(String, Pic)>,
}

impl Asked {
    fn have(&self, kinds: &[String]) -> Vec<Option<Pic>> {
        kinds.iter().map(|k| self.icons.iter().find(|i| i.0 == *k).map(|i| i.1.clone())).collect()
    }

    /// Files of one kind have one icon: first checked in `first::faces()` (zero shell DLLs in the dock),
    /// skipping bare extensions drawn by `folder::sheet`; any remaining icons are fetched out-of-process.
    fn fetch(&mut self, kinds: &[String], paths: &[String]) {
        let mut seen = HashSet::new();
        let missing: Vec<(&String, &String)> = kinds
            .iter()
            .zip(paths)
            .filter(|(k, _)| !k.is_empty() && !crate::files::folder::bare(k) && !self.icons.iter().any(|i| i.0 == **k) && seen.insert(*k))
            .collect();
        let mut new: Vec<(String, Pic)> = Vec::new();
        let mut need: Vec<(&String, &str)> = Vec::new();
        for (k, p) in missing {
            let cache_key = if k == "folder" { "folder".to_string() } else if !k.contains('\\') { format!(".{k}") } else { k.clone() };
            if let Some((w, h, px)) = crate::files::cached_face(&cache_key) {
                new.push((k.clone(), Pic::Premul(w, h, px)));
            } else {
                need.push((k, p.as_str()));
            }
        }
        if !need.is_empty() {
            let need_paths: Vec<&str> = need.iter().map(|(_, p)| *p).collect();
            for ((k, _), img) in need.into_iter().zip(crate::art::file_icons(&need_paths, ICON_PX)) {
                if let Some(img) = img {
                    new.push((k.clone(), Pic::Raw(img)));
                }
            }
        }
        // The oldest go: there is room for a few pages of results.
        self.icons.splice(..(self.icons.len() + new.len()).saturating_sub(24).min(self.icons.len()), []);
        self.icons.extend(new);
    }
}

/// What a file's icon is known by: its ending, or its path where each has one of its own.
fn kind(path: &str) -> String {
    const OWN: [&str; 14] = ["", "exe", "lnk", "url", "ico", "cur", "ani", "msi", "scr", "cpl", "website", "appref-ms", "library-ms", "searchconnector-ms"];
    let ext = Path::new(path).extension().unwrap_or_default().to_string_lossy().to_lowercase();
    if OWN.contains(&ext.as_str()) || Path::new(path).is_dir() { path.into() } else { ext }
}

/// What fits best on all drives: the user's own files first, what belongs to programs only by its whole name.
fn indexed(q: &str, live: Option<(&AtomicU64, u64)>, most: usize) -> Option<Vec<seek::Hit>> {
    let ask = seek::Ask { words: q, under: None, hidden: true, most, quiet: true, live };
    names::ask(|i| i.find(&ask))
}

/// Those whose name fits best, the ones changed last first.
fn best(mut all: Vec<seek::Hit>, q: &str) -> Vec<seek::Hit> {
    all.sort_by_cached_key(|h| {
        let name = Path::new(&h.path).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        (search::file_rank(&name, q), std::cmp::Reverse(h.time), h.path.len())
    });
    all.truncate(MOST);
    all
}

const SKIP: [&str; 5] = ["AppData", "node_modules", "target", "__pycache__", "$RECYCLE.BIN"];

/// Looks through the user's folders, level by level, for a moment at most.
fn walk(q: &str, newer: &mut dyn FnMut() -> bool) -> Vec<seek::Hit> {
    let query = seek::Query::new(q, seek::Clock::now());
    let since = Instant::now();
    let mut out = Vec::new();
    let known = [&FOLDERID_Desktop, &FOLDERID_Documents, &FOLDERID_Downloads, &FOLDERID_Pictures, &FOLDERID_Music, &FOLDERID_Videos];
    let mut level: Vec<(PathBuf, String)> = known.into_iter().filter_map(crate::files::known).map(|p| (PathBuf::from(&p), p.rsplit('\\').next().unwrap_or_default().to_string())).collect();
    while !level.is_empty() {
        let mut below = Vec::new();
        for (dir, folders) in level {
            if since.elapsed() > Duration::from_millis(1200) || out.len() > 400 || newer() {
                return out;
            }
            for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
                let name = e.file_name().to_string_lossy().into_owned();
                if name.starts_with('.') || SKIP.iter().any(|s| s.eq_ignore_ascii_case(&name)) {
                    continue;
                }
                let Ok(m) = e.metadata() else { continue };
                let time = m.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |d| d.as_secs() as u32);
                if query.matches(&name, &folders, m.is_dir(), time) {
                    out.push(seek::Hit { path: e.path().to_string_lossy().into_owned(), dir: m.is_dir(), time, size: query.big().then_some(m.len()) });
                }
                if m.is_dir() {
                    below.push((e.path(), format!("{folders}\\{name}")));
                }
            }
        }
        level = below;
    }
    out
}

#[cfg(test)]
mod bench;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn files_of_a_kind_share_an_icon() {
        assert_eq!((kind(r"C:\x\A.TXT"), kind(r"C:\x\a.exe")), ("txt".into(), r"C:\x\a.exe".into()));
    }

    fn file(path: &str) -> File {
        File { row: file_row(path.into(), None), dir: false, time: 0 }
    }

    /// As if the thread had been asked, without one.
    fn asked(q: &str) -> Find {
        let mut find = Find::default();
        find.set_apps(["Spotify", "Calculator", "Report Viewer"].into_iter().map(|a| (a.to_string(), a.to_string())));
        find.ask(q, &Config::default());
        (find.pending, find.web) = (true, Some(row(Act::Page("https://x".into()), q.into(), "Search with Google", Icon::Globe)));
        find.rows.clear();
        find.settle(&learned::picks(q, false));
        find
    }

    fn names(find: &Find) -> Vec<&str> {
        find.rows.iter().map(|r| r.name.as_str()).collect()
    }

    #[test]
    fn categories_do_not_mix_results_after_the_index_replies() {
        for scope in 1..=5 {
            let mut find = asked("report");
            find.scope = scope;
            find.ask("report", &Config { web: 1, ..Default::default() });
            find.pending = true;
            let mut dir = file(r"C:\report");
            dir.dir = true;
            find.take_in(vec![file(r"C:\report.pdf"), dir], false);
            assert_eq!(find.matched.is_empty(), scope != 1);
            match scope {
                1 => assert!(find.rows.is_empty()),
                2 => assert_eq!(names(&find), ["report.pdf"]),
                3 => assert_eq!(names(&find), ["report"]),
                4 => assert!(find.rows.iter().all(|r| matches!(&r.act, Act::Page(p) if !p.starts_with("http")))),
                _ => assert!(find.rows.len() == 1 && is_web(&find.rows[0])),
            }
        }
    }

    #[test]
    fn the_web_row_stands_while_one_types_on() {
        let mut find = asked("zzqx");
        assert!(find.rows.is_empty());
        find.take_in(Vec::new(), false);
        assert_eq!(names(&find), ["zzqx"]);
        for q in ["zzqxy", "zzqxyz"] {
            (find.pending, find.web) = (true, Some(row(Act::Page("https://x".into()), q.into(), "Search with Google", Icon::Globe)));
            find.settle(&learned::picks(q, false));
            assert_eq!(names(&find), [q]);
        }
        find.clear();
        assert!(find.rows.is_empty());
    }

    #[test]
    fn what_is_first_stays_first() {
        // Alone, the web waits for the files.
        let mut find = asked("zzqx");
        assert!(find.rows.is_empty());
        find.take_in(vec![file(r"C:\a\zzqx notes.txt")], false);
        assert_eq!(names(&find), ["zzqx notes.txt", "zzqx"]);
        // What stayed from the last letter stays first, whatever comes.
        let mut find = asked("zzqx");
        find.files = vec![file(r"C:\a\old zzqx.txt")];
        find.settle(&learned::picks("zzqx", false));
        find.take_in(vec![file(r"C:\a\zzqx new.txt"), file(r"C:\a\old zzqx.txt")], false);
        assert_eq!(names(&find)[0], "old zzqx.txt");
        // A name that is just what was typed may go first.
        let mut find = asked("zzqx");
        find.files = vec![file(r"C:\a\old zzqx.txt")];
        find.settle(&learned::picks("zzqx", false));
        find.take_in(vec![file(r"C:\a\old zzqx.txt"), file(r"C:\a\ZZQX.pdf")], false);
        assert_eq!((names(&find)[0], find.top), ("ZZQX.pdf", Top::Meant));
        // But not before an app that the word means, unless it is typed with its ending.
        let mut find = asked("report");
        find.take_in(vec![file(r"C:\code\report")], false);
        assert_eq!((find.matched.as_slice(), find.top), ([2].as_slice(), Top::No));
        let mut find = asked("report.pdf");
        find.take_in(vec![file(r"C:\a\report.pdf")], false);
        assert_eq!((names(&find)[0], find.top), ("report.pdf", Top::Meant));
        // After the arrows were used, nothing moves.
        let mut find = asked("zzqx");
        find.files = vec![file(r"C:\a\old zzqx.txt")];
        find.pending = false;
        find.settle(&learned::picks("zzqx", false));
        let shown = names(&find).join("|");
        find.pending = true;
        find.take_in(vec![file(r"C:\a\zzqx.pdf")], true);
        assert!(names(&find).join("|").starts_with(&shown) && names(&find).last() == Some(&"zzqx.pdf"));
    }

    #[test]
    fn apps_are_matched_and_do_not_go_when_files_come() {
        let mut find = asked("spotfy");
        assert_eq!(find.matched, [0]);
        find.take_in(vec![file(r"C:\a\spotfy.txt")], false);
        assert_eq!(find.matched, [0]);
        assert_eq!(asked("rep").matched, [2]);
    }

    #[test]
    fn a_row_says_why_in_few_words() {
        let clock = seek::Clock { now: 1_798_023_600, offset: 0 };
        assert_eq!(why("Downloads".into(), clock.now - 60, None, Some(clock)), "Downloads · today");
        assert_eq!(why("Downloads".into(), clock.now - 86_400, None, Some(clock)), "Downloads · yesterday");
        assert_eq!(why("x".into(), clock.now - 9 * 86_400, None, Some(clock)), "x · 14 Dec");
        assert_eq!(why("x".into(), 0, None, None), "x");
        assert!(is_called("Report.pdf", "report") && !is_called("report.final.pdf", "report"));
    }


    #[test]
    fn a_line_after_the_arrow_is_for_a_terminal() {
        let asked = |q: &str| {
            let mut find = Find::default();
            find.ask(q, &Config::default());
            find
        };
        let find = asked("> ping -n 1 \"a b\"");
        assert!(matches!(&find.rows[..], [r] if r.act == Act::Terminal("ping -n 1 \"a b\"".into())));
        assert!(asked(">").rows.is_empty());
        assert_eq!(kept_open("echo \"a & b\""), "/s /k \"echo \"a & b\"\"");
    }
    #[test]
    fn a_line_is_a_program_and_what_it_is_told() {
        assert_eq!(parts("ping example.com -t"), ("ping".into(), Some("example.com -t".into())));
        assert_eq!(parts("\"C:\\a b\\c.exe\" /x"), ("C:\\a b\\c.exe".into(), Some("/x".into())));
        assert!(command("notepad").is_some() && command("no such thing here").is_none());
    }
}

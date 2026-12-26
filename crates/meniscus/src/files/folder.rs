//! What lies in a folder, read on threads of their own: a slow disk holds up nothing.

use super::zip::inside;
use super::{beyond, sizes};
use shelldata::Image;
use ui::{Rect, Side, Ui, Weight};
use super::ages::{self, Ages};
use crate::{config, names};
use std::cmp::Ordering;
use std::collections::HashSet;
use std::os::windows::fs::MetadataExt;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Condvar, Mutex};
use windows::Win32::Foundation::*;
use windows::Win32::Globalization::*;
use windows::Win32::Storage::FileSystem::*;
use windows::Win32::System::Com::*;
use windows::Win32::System::Threading::*;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_APP};
use windows_core::{GUID, HSTRING, PCWSTR};

/// Something read is ready.
pub const READY: u32 = WM_APP + 1;
/// The folder on show changed on the disk.
pub const CHANGED: u32 = WM_APP + 2;
/// The page with the user's own folders and the drives.
pub const HOME: &str = "home:";
const MOST: usize = 3000;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Row {
    pub name: String,
    pub path: String,
    pub dir: bool,
    pub size: u64,
    /// As the disk has it.
    pub date: u64,
    /// The ending of its name, small.
    pub ext: String,
}

impl Row {
    /// How much it holds, as far as that is known.
    pub fn bytes(&self) -> u64 {
        if self.size >= sizes::NONE { 0 } else { self.size }
    }
}

pub enum Got {
    Rows(u64, Result<Vec<Row>, String>),
    /// More of a search below the folder.
    Found(u64, Vec<Row>),
    /// More of what has the words inside, with the line that has them; true once it is through.
    Inside(u64, Vec<(Row, super::within::Line)>, bool),
    Icon(String, Option<Image>),
    /// The drives, and what lies beyond them.
    Drives(Vec<Drive>, Vec<(ui::Icon, String, String)>),
    /// A drive was asked to come out: its name, and whether it did.
    Ejected(String, bool),
    /// What lies in the folder being typed.
    Below(String, Vec<Row>),
    /// Where a typed line led.
    Goes(super::line::Goes),
    /// What there is to see in a file.
    Look(u64, super::look::Seen),
    /// The same for the pane beside the files, what else is known of the file, and its SHA-256.
    Beside(u64, super::look::Seen),
    Facts(u64, Vec<(&'static str, String)>),
    Sum(u64, String),
    /// What a folder holds.
    Weight(u64, String, u64),
    /// Real files for what lies in an archive, to be opened or carried away.
    Out(bool, Result<Vec<String>, &'static str>),
    /// The archive or the folder that was made.
    Packed(Result<String, &'static str>),
    /// A new item that should be selected and put straight into rename mode.
    Edit(String),
    /// Picture action finished; records an Undo step.
    PictureDone(super::picture::Done),
    /// Something that takes a while began, and it went on or ended.
    Job(std::sync::Arc<crate::job::Job>),
    Step,
    /// Things of these names are there already: what shall become of them?
    Clash(crate::fileops::File, Vec<String>, Vec<String>, bool),
    /// Something could not be done to files.
    Failed(String),
    /// The program that asked for files takes what it was given, or not.
    Told(bool),
}

#[derive(Clone, Debug)]
pub struct Drive {
    pub name: String,
    pub path: String,
    pub all: u64,
    pub used: f32,
    pub free: u64,
}

#[derive(Clone)]
pub struct Post {
    pub to: isize,
    pub send: Sender<Got>,
}

impl Post {
    /// The folder on show is read again.
    pub fn again(&self) {
        // SAFETY: as below.
        let _ = unsafe { PostMessageW(Some(HWND(self.to as _)), CHANGED, WPARAM(0), LPARAM(0)) };
    }

    pub fn give(&self, got: Got) {
        if self.send.send(got).is_ok() {
            // SAFETY: a post without pointers to our own window, which may be gone.
            let _ = unsafe { PostMessageW(Some(HWND(self.to as _)), READY, WPARAM(0), LPARAM(0)) };
        }
    }
}

pub fn known(id: &GUID) -> Option<String> {
    // SAFETY: the string is copied, then given back.
    unsafe {
        let p = SHGetKnownFolderPath(id, KNOWN_FOLDER_FLAG(0), None).ok()?;
        let s = p.to_string().ok();
        CoTaskMemFree(Some(p.0.cast()));
        s
    }
}

/// The folders of the sidebar.
pub fn places() -> Vec<(&'static str, String)> {
    let all = [
        ("Desktop", &FOLDERID_Desktop),
        ("Downloads", &FOLDERID_Downloads),
        ("Documents", &FOLDERID_Documents),
        ("Pictures", &FOLDERID_Pictures),
        ("Music", &FOLDERID_Music),
        ("Videos", &FOLDERID_Videos),
    ];
    all.into_iter().filter_map(|(n, id)| Some((n, known(id)?))).collect()
}

/// What the sidebar holds: names and paths.
pub fn pins(chosen: Option<&[String]>) -> Vec<(String, String)> {
    let usual = places();
    let Some(chosen) = chosen else { return usual.into_iter().map(|(n, p)| (n.into(), p)).collect() };
    let name = |p: &String| {
        let known = usual.iter().find(|u| u.1.eq_ignore_ascii_case(p)).map(|u| u.0.to_string());
        known.or_else(|| Some(Path::new(p).file_name()?.to_string_lossy().into_owned())).unwrap_or_else(|| p.clone())
    };
    chosen.iter().map(|p| (name(p), p.clone())).collect()
}

/// The files that were opened last, by our own list and Windows'. Those on other computers are left
/// out: asking for one that is off would take long.
fn recent() -> Vec<Row> {
    const MOST: usize = 24;
    let Some(dir) = known(&FOLDERID_Recent).filter(|_| crate::config::Config::load().recents) else { return Vec::new() };
    let mut links: Vec<_> = std::fs::read_dir(dir).into_iter().flatten().flatten().filter(|e| ending(&e.file_name().to_string_lossy()) == "lnk").filter_map(|e| Some((e.metadata().ok()?.last_write_time(), e.path()))).collect();
    links.sort_by_key(|l| std::cmp::Reverse(l.0));
    // SAFETY: COM of this thread for the shell's own reader of shortcuts, balanced below.
    let com = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }.is_ok();
    let mut out: Vec<Row> = Vec::new();
    let theirs = links.into_iter().take(2 * MOST).filter_map(|(when, link)| Some((when, crate::jump::target(&std::fs::read(link).ok()?)?)));
    let mut all: Vec<(u64, String)> = crate::opened::all().into_iter().chain(theirs).collect();
    all.sort_by_key(|f| std::cmp::Reverse(f.0));
    for (when, path) in all.into_iter().filter(|f| !f.1.starts_with(r"\\")) {
        let Ok(m) = std::fs::metadata(&path) else { continue };
        if m.is_dir() || out.iter().any(|r| r.path.eq_ignore_ascii_case(&path)) {
            continue;
        }
        let name = Path::new(&path).file_name().unwrap_or_default().to_string_lossy().into_owned();
        out.push(Row { ext: ending(&name), name, path, dir: false, size: m.len(), date: when });
        if out.len() >= MOST {
            break;
        }
    }
    if com {
        // SAFETY: as above.
        unsafe { CoUninitialize() };
    }
    out
}

pub fn drives() -> Vec<Drive> {
    // SAFETY: queries into buffers of their size.
    let mask = unsafe { GetLogicalDrives() };
    (0..26u8)
        .filter(|i| mask >> i & 1 != 0)
        .filter_map(|i| {
            let letter = (b'A' + i) as char;
            let path = format!("{letter}:\\");
            let root = HSTRING::from(&path);
            let (mut name, mut free, mut all) = ([0u16; 64], 0u64, 0u64);
            // SAFETY: as above.
            unsafe {
                GetDiskFreeSpaceExW(&root, Some(&mut free), Some(&mut all), None).ok()?;
                let _ = GetVolumeInformationW(&root, Some(&mut name), None, None, None, None);
            }
            let n = name.iter().position(|c| *c == 0).unwrap_or(0);
            let name = if n == 0 { "Local Disk".into() } else { String::from_utf16_lossy(&name[..n]) };
            Some(Drive { name: format!("{name} ({letter}:)"), path, all, used: 1.0 - free as f32 / all.max(1) as f32, free })
        })
        .collect()
}

pub fn ending(name: &str) -> String {
    Path::new(name).extension().unwrap_or_default().to_string_lossy().to_lowercase()
}

pub(super) fn row(e: &std::fs::DirEntry, hidden: bool) -> Option<Row> {
    // It came with the listing: no file is opened.
    let m = e.metadata().ok()?;
    let is = (m.file_attributes(), m.file_size(), m.last_write_time());
    row_of(is, e.file_name().to_string_lossy().into_owned(), e.path().to_string_lossy().into_owned(), hidden)
}

fn row_at(path: &str, hidden: bool) -> Option<Row> {
    row_of(what(path)?, path.rsplit('\\').next().unwrap_or(path).into(), path.into(), hidden)
}

/// Attributes, size and time, asked for without opening the file, which takes several times as long.
fn what(path: &str) -> Option<(u32, u64, u64)> {
    let mut d = WIN32_FILE_ATTRIBUTE_DATA::default();
    // SAFETY: fills a local of the kind the level asks for.
    unsafe { GetFileAttributesExW(&HSTRING::from(path), GetFileExInfoStandard, (&raw mut d).cast()) }.ok()?;
    let both = |high: u32, low: u32| u64::from(high) << 32 | u64::from(low);
    Some((d.dwFileAttributes, both(d.nFileSizeHigh, d.nFileSizeLow), both(d.ftLastWriteTime.dwHighDateTime, d.ftLastWriteTime.dwLowDateTime)))
}

fn row_of((a, size, date): (u32, u64, u64), name: String, path: String, hidden: bool) -> Option<Row> {
    if a & 2 != 0 && (!hidden || a & 4 != 0) {
        return None;
    }
    // A link to a folder is one too.
    let dir = a & 16 != 0;
    Some(Row { ext: if dir { String::new() } else { ending(&name) }, path, name, dir, size: if dir { sizes::NONE } else { size }, date })
}

pub fn list(path: &str, hidden: bool) -> Result<Vec<Row>, String> {
    if path == HOME {
        let folder = |name: String, path: String| Row { name, path, dir: true, size: sizes::NONE, date: 0, ext: String::new() };
        let kind = |r: Row| if Path::new(&r.path).is_file() { Row { dir: false, size: 0, ext: ending(&r.path), ..r } } else { r };
        let mut out: Vec<Row> = pins(crate::config::Config::load().places.as_deref()).into_iter().map(|(n, p)| kind(folder(n, p))).collect();
        out.extend(drives().into_iter().map(|d| Row { ext: "drive".into(), ..folder(d.name, d.path) }));
        out.extend(recent());
        return Ok(out);
    }
    if path == super::bin::BIN {
        return Ok(super::bin::list());
    }
    if beyond::is(path) {
        return beyond::list(path);
    }
    let all = std::fs::read_dir(path);
    if all.is_err()
        && let Some((archive, dir)) = inside::split(path)
    {
        return inside::list(&archive, &dir);
    }
    let all = all.map_err(|e| match e.kind() {
        std::io::ErrorKind::PermissionDenied => "You don\u{2019}t have permission to open this folder.".to_string(),
        std::io::ErrorKind::NotFound => "This folder isn\u{2019}t there anymore.".to_string(),
        _ if e.raw_os_error() == Some(21) => "This drive is asleep or has no disc. Wait a moment or reconnect it, then try again.".to_string(),
        _ => "Could not open this folder. Check that the drive is connected and try again.".to_string(),
    })?;
    Ok(all.flatten().filter_map(|e| row(&e, hidden)).collect())
}

/// The rows of a folder, read before there is a window to tell.
pub type Ahead = std::sync::mpsc::Receiver<Result<Vec<Row>, String>>;

pub fn ahead(path: &str) -> Ahead {
    let (send, get) = std::sync::mpsc::channel();
    let path = path.to_string();
    std::thread::spawn(move || {
        let mut rows = list(&path, super::page::flag("Hidden"));
        if let (Ok(rows), true) = (&mut rows, path != HOME) {
            sort(rows, 0, false, true);
        }
        send.send(rows)
    });
    get
}

pub fn read(path: String, hidden: bool, turn: u64, post: Post) {
    std::thread::spawn(move || post.give(Got::Rows(turn, list(&path, hidden))));
}

pub fn read_drives(post: Post) {
    std::thread::spawn(move || {
        let show = crate::config::Config::load().side;
        let mut far = Vec::new();
        let mut add = |on: bool, icon, all: &dyn Fn() -> Vec<(String, String)>| if on { far.extend(all().into_iter().map(|(n, p)| (icon, n, p))) };
        add(show[1], ui::Icon::Cloud, &beyond::clouds);
        add(show[2], ui::Icon::Keyboard, &beyond::linux);
        add(show[3], ui::Icon::Globe, &|| vec![("Network".into(), beyond::NET.into())]);
        post.give(Got::Drives(drives(), far));
    });
}

/// Everything below `path` whose name has `words` in it, for as long as `now` is still `turn`.
pub fn search(path: String, words: String, hidden: bool, turn: u64, now: Arc<AtomicU64>, post: Post) {
    std::thread::spawn(move || {
        if let Some((archive, dir)) = inside::split(&path) {
            std::thread::sleep(std::time::Duration::from_millis(180));
            return post.give(Got::Found(turn, inside::search(&archive, &dir, &words)));
        }
        let active = || now.load(Relaxed) == turn;
        let (mut count, query) = (0, seek::Query::new(&words, seek::Clock::now()));
        let root = path.clone();
        let mut left: std::collections::VecDeque<String> = match indexed(&path, &words, hidden, &active, &mut |rows| {
            count += rows.len();
            post.give(Got::Found(turn, rows));
        }) {
            Some(()) => {
                names::rest_soon();
                return;
            }
            None => {
                std::thread::sleep(std::time::Duration::from_millis(180));
                [if path == HOME { std::env::var("USERPROFILE").unwrap_or_default() } else { path }].into()
            }
        };
        let (mut found, mut told) = (Vec::new(), std::time::Instant::now());
        while let Some(folder) = left.pop_front() {
            if !active() || count >= MOST {
                break;
            }
            let first = count == 0 && found.is_empty() && left.is_empty();
            for e in std::fs::read_dir(&folder).into_iter().flatten().flatten() {
                let Some(r) = row(&e, hidden) else { continue };
                // Not through links, which may lead round in a circle.
                if r.dir && e.metadata().is_ok_and(|m| m.file_attributes() & 0x400 == 0) {
                    left.push_back(r.path.clone());
                }
                if matches(&query, &root, &r, false) && !(first && folder == r.path) {
                    found.push(r);
                    count += 1;
                }
            }
            if !found.is_empty() && (told.elapsed().as_millis() > 120 || found.len() > 200) {
                post.give(Got::Found(turn, std::mem::take(&mut found)));
                told = std::time::Instant::now();
            }
        }
        post.give(Got::Found(turn, found));
    });
}

/// Makes real files of these for `drag`ging them away, or else to open them.
pub fn take_out(paths: Vec<String>, drag: bool, post: Post) {
    let work = crate::fileops::Work::new();
    std::thread::spawn(move || {
        let _work = work;
        post.give(Got::Out(drag, inside::out(&paths).map_err(|e| if e.to_string() == "password" { "Could not open it: it has a password" } else { "Could not take this out" })));
    });
}

/// The same from our index: what fits best at once, then the others. None where it does not know the folder.
fn indexed(path: &str, words: &str, hidden: bool, active: &impl Fn() -> bool, give: &mut dyn FnMut(Vec<Row>)) -> Option<()> {
    // From Home it is all drives that are searched.
    let under = (path != HOME).then_some(path);
    let ask = seek::Ask { words, under, hidden, most: if under.is_some() { MOST } else { 300 }, quiet: false, live: None };
    let hits = names::ask(|i| under.is_none_or(|u| i.knows(u)).then(|| i.find(&ask)))??;
    let (first, rest) = hits.split_at(hits.len().min(200));
    for part in [first, rest] {
        if !active() {
            break;
        }
        let size = part.len().div_ceil(4).max(50);
        give(std::thread::scope(|s| {
            let all: Vec<_> = part.chunks(size).map(|c| s.spawn(move || c.iter().filter_map(|h| row_at(&h.path, hidden)).collect::<Vec<_>>())).collect();
            all.into_iter().flat_map(|t| t.join().unwrap_or_default()).collect()
        }));
    }
    Some(())
}

/// Adds what was found and is not there yet. False when that is nothing.
pub fn join(rows: &mut Vec<Row>, found: Vec<Row>) -> bool {
    let new: Vec<bool> = {
        let mut had: std::collections::HashSet<&str> = rows.iter().map(|r| r.path.as_str()).collect();
        found.iter().map(|r| had.insert(&r.path)).collect()
    };
    let before = rows.len();
    rows.extend(found.into_iter().zip(new).filter(|f| f.1).map(|f| f.0));
    rows.len() > before
}

/// Those of `order` that are what the words ask for. Words written a little wrong count where nothing has them
/// as written.
pub fn asked_for(rows: &[Row], order: Vec<usize>, words: &seek::Query, root: &str) -> Vec<usize> {
    if words.terms.is_empty() {
        return order;
    }
    let fits = |wrong| order.iter().copied().filter(|i| matches(words, root, &rows[*i], wrong)).collect::<Vec<_>>();
    let all = fits(false);
    if all.is_empty() { fits(true) } else { all }
}

/// Whether a row found below `root` is what the words ask for: by its name, the folders it is in, its kind
/// and when it was changed.
pub fn matches(query: &seek::Query, root: &str, r: &Row, wrong: bool) -> bool {
    let below = r.path.get(root.len()..).filter(|_| r.path.starts_with(root)).unwrap_or(&r.path);
    let below = below.rsplit_once('\\').map_or("", |p| p.0);
    // From the disk's count of time to the index's.
    let time = (r.date / 10_000_000).saturating_sub(11_644_473_600).min(u64::from(u32::MAX)) as u32;
    if wrong { query.nearly(&r.name, below, r.dir, time) } else { query.matches(&r.name, below, r.dir, time) }
}

/// Folders first; numbers in names count as numbers, as Windows has it.
pub fn sort(rows: &mut [Row], by: usize, down: bool, folders_first: bool) {
    let ages = Ages::now();
    // Each name as Windows wants it, made once: a sort asks for each many times.
    let mut all: Vec<(HSTRING, &mut Row)> = rows.iter_mut().map(|r| (HSTRING::from(&r.name), r)).collect();
    let order = |(x, a): &(HSTRING, &mut Row), (y, b): &(HSTRING, &mut Row)| {
        // SAFETY: two strings that outlive the call.
        let names = || unsafe { StrCmpLogicalW(x, y) }.cmp(&0);
        let order = match by {
            1 => a.date.cmp(&b.date).then_with(names),
            2 => a.ext.cmp(&b.ext).then_with(names),
            3 => a.bytes().cmp(&b.bytes()).then_with(names),
            _ => names(),
        };
        // By date the days come first, and the folders of each before its files.
        let part = if by == 1 { ages.of(b.date).cmp(&ages.of(a.date)) } else { Ordering::Equal };
        let part = if down { part.reverse() } else { part };
        part.then((folders_first && b.dir).cmp(&(folders_first && a.dir))).then(if down { order.reverse() } else { order })
    };
    // Mostly they are in order already.
    if all.is_sorted_by(|a, b| order(a, b) != Ordering::Greater) {
        return;
    }
    all.sort_by(order);
    let sorted: Vec<Row> = all.into_iter().map(|(_, r)| std::mem::take(r)).collect();
    for (to, row) in rows.iter_mut().zip(sorted) {
        *to = row;
    }
}

/// What was looked for before what only has it in its name, and of those what lies least deep. The rest stays
/// in its order. Gives the order: the rows stay as they lie, else each letter would sort them all anew.
pub fn nearest(rows: &[Row], query: &str) -> Vec<usize> {
    let query = seek::fold(query.trim());
    let mut all: Vec<usize> = (0..rows.len()).collect();
    all.sort_by_cached_key(|i| {
        let r = &rows[*i];
        let name = seek::fold(&r.name);
        let rest = name.strip_prefix(query.as_str());
        let far = match rest {
            Some("") => 0,
            Some(rest) if !r.dir && rest.strip_prefix('.').is_some_and(|e| e == r.ext) => 0,
            Some(_) => 1,
            None => 2,
        };
        (far, if far == 0 { r.path.matches('\\').count() } else { 0 })
    });
    all
}

pub fn bytes(n: u64) -> String {
    counted(n, if config::THOUSAND.load(Relaxed) { 1000.0 } else { 1024.0 })
}

/// `step`: how many of one unit make the next.
fn counted(n: u64, step: f64) -> String {
    let mut v = n as f64;
    for unit in ["bytes", "KB", "MB", "GB"] {
        if v < 1000.0 {
            return if v < 10.0 && unit != "bytes" { format!("{v:.1} {unit}") } else { format!("{v:.0} {unit}") };
        }
        v /= step;
    }
    format!("{v:.1} TB")
}

/// The same without the time.
pub fn day(t: u64) -> String {
    said(t, ages::now(), config::DATES.load(Relaxed), false)
}

/// When it was: the date and the time, or in few words how long ago, as the settings say.
pub fn when(t: u64) -> String {
    said(t, ages::now(), config::DATES.load(Relaxed), true)
}

/// A file's time, written out.
pub fn stamp(t: u64) -> String {
    written(t, config::DATES.load(Relaxed) == 2, true)
}

/// `style`: short, Windows' or universal, as [`config::Config::dates`].
fn said(t: u64, now: u64, style: usize, time: bool) -> String {
    match ages::ago(t, now).filter(|_| style == 0) {
        Some(ago) => ago,
        None => written(t, style == 2, time),
    }
}

/// The date, with the time where asked for: in the user's own way, or as 2026-11-05 13:45.
fn written(t: u64, universal: bool, with_time: bool) -> String {
    if t == 0 {
        return String::new();
    }
    // SAFETY: conversions into locals and buffers of their size.
    unsafe {
        let file = FILETIME { dwLowDateTime: t as u32, dwHighDateTime: (t >> 32) as u32 };
        let (mut utc, mut at) = (SYSTEMTIME::default(), SYSTEMTIME::default());
        if windows::Win32::System::Time::FileTimeToSystemTime(&file, &mut utc).is_err()
            || windows::Win32::System::Time::SystemTimeToTzSpecificLocalTime(None, &utc, &mut at).is_err()
        {
            return String::new();
        }
        if universal {
            let day = format!("{:04}-{:02}-{:02}", at.wYear, at.wMonth, at.wDay);
            return if with_time { format!("{day} {:02}:{:02}", at.wHour, at.wMinute) } else { day };
        }
        let (mut day, mut time) = ([0u16; 64], [0u16; 64]);
        let d = GetDateFormatEx(PCWSTR::null(), DATE_SHORTDATE, Some(&at), PCWSTR::null(), Some(&mut day), PCWSTR::null());
        let n = GetTimeFormatEx(PCWSTR::null(), TIME_NOSECONDS, Some(&at), PCWSTR::null(), Some(&mut time));
        let s = |b: &[u16], n: i32| String::from_utf16_lossy(&b[..(n - 1).max(0) as usize]);
        if with_time { format!("{}  {}", s(&day, d), s(&time, n)) } else { s(&day, d) }
    }
}

/// Files with a face of their own; the others share the one of their kind.
pub fn face(r: &Row) -> String {
    const OWN: [&str; 28] = [
        "exe", "lnk", "url", "ico", "msi", "appref-ms", "png", "jpg", "jpeg", "gif", "bmp", "webp", "tif", "tiff", "heic", "avif", "svg", "psd", "mp4", "mkv",
        "mov", "avi", "webm", "wmv", "m4v", "mp3", "flac", "pdf",
    ];
    if r.ext == "drive" || OWN.contains(&r.ext.as_str()) || r.dir && r.date == 0 {
        r.path.clone()
    } else if r.dir {
        "folder".into()
    } else {
        format!(".{}", r.ext)
    }
}

/// Threads that fetch faces, the last one asked for first: that is what the user looks at.
pub struct Faces {
    todo: Arc<(Mutex<(Vec<(String, String)>, bool)>, Condvar)>,
}

impl Faces {
    pub fn new(post: Post, px: i32) -> Self {
        let todo = Arc::new((Mutex::new((Vec::<(String, String)>::new(), true)), Condvar::new()));
        for i in 0..3 {
            let (todo, post) = (todo.clone(), post.clone());
            let _ = std::thread::Builder::new().name(format!("faces {i}")).spawn(move || {
                // SAFETY: COM of this thread, balanced below.
                unsafe {
                    let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
                    let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_BELOW_NORMAL);
                }
                let (lock, wake) = &*todo;
                loop {
                    let next = {
                        let Ok(mut list) = lock.lock() else { break };
                        while list.0.is_empty() && list.1 {
                            list = match wake.wait(list) {
                                Ok(l) => l,
                                Err(_) => return,
                            };
                        }
                        if !list.1 {
                            break;
                        }
                        list.0.pop()
                    };
                    let Some((key, path)) = next else { continue };
                    // Of a folder or a program the icon is asked for alone: its picture takes long.
                    let plain = matches!(ending(&path).as_str(), "" | "exe" | "lnk" | "url" | "ico" | "msi");
                    // In an archive only its picture is asked for: its kind has an icon already.
                    if !plain && super::zip::inside::split(&path).is_some_and(|s| !s.1.is_empty()) {
                        let lent = super::zip::inside::lend(&path);
                        post.give(Got::Icon(key, lent.and_then(|l| shelldata::icons::thumb_for_path(&l.path, px))));
                        continue;
                    }
                    let image = (!plain).then(|| shelldata::icons::thumb_for_path(&path, px)).flatten().or_else(|| shelldata::icons::icon_for_path(&path, px));
                    post.give(Got::Icon(key, image));
                }
                // SAFETY: as above.
                unsafe { CoUninitialize() };
            });
        }
        Self { todo }
    }

    pub fn ask(&self, key: String, path: String) {
        if let Ok(mut list) = self.todo.0.lock() {
            list.0.push((key, path));
        }
        self.todo.1.notify_one();
    }

    /// Drops what is not among these any more, and tells which: rows that were scrolled past.
    pub fn only(&self, keys: &HashSet<String>) -> Vec<String> {
        self.todo.0.lock().map(|mut l| l.0.extract_if(.., |j| !keys.contains(&j.0)).map(|j| j.0).collect()).unwrap_or_default()
    }

    /// The user went on: what was not fetched yet is not needed. Gives what was dropped.
    pub fn forget(&self) -> Vec<String> {
        self.todo.0.lock().map(|mut l| l.0.drain(..).map(|j| j.0).collect()).unwrap_or_default()
    }
}

impl Drop for Faces {
    fn drop(&mut self) {
        if let Ok(mut list) = self.todo.0.lock() {
            list.1 = false;
        }
        self.todo.1.notify_all();
    }
}

/// Tells of changes in a folder until it is dropped.
pub struct Watch(isize);

impl Watch {
    pub fn new(path: &str, to: isize) -> Option<Self> {
        if path == HOME {
            return None;
        }
        // Of several drives' bins that of the first is looked after.
        let bin = (path == super::bin::BIN).then(|| super::bin::folders().into_iter().next()).flatten();
        let path = bin.map_or_else(|| path.to_string(), |b| b.to_string_lossy().into_owned());
        // SAFETY: the event is closed by the thread, which outlives this.
        let end = unsafe { CreateEventW(None, true, false, None) }.ok()?.0 as isize;
        std::thread::spawn(move || {
            // SAFETY: handles of this thread, closed at its end.
            unsafe {
                let end = HANDLE(end as _);
                let what = FILE_NOTIFY_CHANGE_FILE_NAME | FILE_NOTIFY_CHANGE_DIR_NAME | FILE_NOTIFY_CHANGE_SIZE | FILE_NOTIFY_CHANGE_LAST_WRITE;
                if let Ok(change) = FindFirstChangeNotificationW(&HSTRING::from(&path), false, what) {
                    while WaitForMultipleObjects(&[end, change], false, INFINITE) == WAIT_EVENT(1) {
                        let _ = PostMessageW(Some(HWND(to as _)), CHANGED, WPARAM(0), LPARAM(0));
                        // A folder being written to all the time is read a few times a second.
                        if WaitForSingleObject(end, 150) == WAIT_OBJECT_0 || FindNextChangeNotification(change).is_err() {
                            break;
                        }
                    }
                    let _ = FindCloseChangeNotification(change);
                }
                // Until it is told to end: the event is still in use.
                WaitForSingleObject(end, INFINITE);
                let _ = CloseHandle(end);
            }
        });
        Some(Self(end))
    }
}

impl Drop for Watch {
    fn drop(&mut self) {
        // SAFETY: the thread closes it only after this.
        let _ = unsafe { SetEvent(HANDLE(self.0 as _)) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_was_looked_for_comes_first() {
        let row = |path: &str, dir| {
            let name = path.rsplit('\\').next().unwrap_or_default().to_string();
            Row { ext: if dir { String::new() } else { ending(&name) }, name, path: path.into(), dir, size: 0, date: 0 }
        };
        let all = vec![row(r"C:\w\amd64_notepad", true), row(r"C:\w\old\Notepad.exe", false), row(r"C:\w\Notepad.exe", false), row(r"C:\w\notepad++.lnk", false)];
        assert_eq!(nearest(&all, "notepad").iter().map(|i| all[*i].path.as_str()).collect::<Vec<_>>(), [r"C:\w\Notepad.exe", r"C:\w\old\Notepad.exe", r"C:\w\notepad++.lnk", r"C:\w\amd64_notepad"]);
    }

    #[test]
    fn what_was_found_is_there_once() {
        let mut all = vec![row("a.txt", false, 1)];
        assert!(!join(&mut all, vec![row("a.txt", false, 1)]));
        assert!(join(&mut all, vec![row("b.txt", false, 1), row("a.txt", false, 1), row("b.txt", false, 1)]));
        assert_eq!(all.iter().map(|r| r.name.as_str()).collect::<Vec<_>>(), ["a.txt", "b.txt"]);
        let narrowed = |words: &str| asked_for(&all, vec![1, 0], &seek::Query::new(words, seek::Clock::now()), "");
        assert_eq!((narrowed(""), narrowed("a"), narrowed("zzzzzz")), (vec![1, 0], vec![0], vec![]));
    }

    #[test]
    fn a_search_is_narrowed_by_the_same_words() {
        let found = |words: &str, path: &str, wrong| {
            let q = seek::Query::new(words, seek::Clock::now());
            matches(&q, r"C:\me", &Row { path: path.into(), ..row(path.rsplit('\\').next().unwrap(), false, 0) }, wrong)
        };
        assert!(found("invoice 2024", r"C:\me\2024\Invoice.pdf", false) && !found("invoice me", r"C:\me\a\Invoice.pdf", false));
        assert!(!found("invocie", r"C:\me\Invoice.pdf", false) && found("invocie", r"C:\me\Invoice.pdf", true));
    }

    fn row(name: &str, dir: bool, size: u64) -> Row {
        Row { name: name.into(), path: name.into(), dir, size, date: size, ext: ending(name) }
    }

    #[test]
    fn folders_come_first_and_numbers_count() {
        let mut all = vec![row("b10.txt", false, 1), row("b2.txt", false, 9), row("z", true, 0), row("a.png", false, 5)];
        sort(&mut all, 0, false, true);
        assert_eq!(all.iter().map(|r| r.name.as_str()).collect::<Vec<_>>(), ["z", "a.png", "b2.txt", "b10.txt"]);
        sort(&mut all, 3, true, true);
        assert_eq!(all.iter().map(|r| r.name.as_str()).collect::<Vec<_>>(), ["z", "b2.txt", "a.png", "b10.txt"]);
    }

    /// How long the icons of the first page take: `cargo test -- --ignored --nocapture faces`.
    #[test]
    #[ignore]
    fn faces_of_home() {
        // SAFETY: COM of this thread.
        unsafe { let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED); }
        for r in list(HOME, false).unwrap() {
            let t = std::time::Instant::now();
            let found = shelldata::icons::icon_for_path(&r.path, 64).is_some();
            println!("{:?} {found} {}", t.elapsed(), r.name);
        }
    }

    /// Several threads at once get every icon, as when a folder opens. Needs a real shell.
    #[test]
    #[ignore]
    fn faces_at_once() {
        let paths: Vec<_> = list(HOME, false).unwrap().into_iter().map(|r| r.path).collect();
        let missing: usize = std::thread::scope(|s| {
            let all: Vec<_> = (0..4)
                .map(|_| {
                    s.spawn(|| {
                        // SAFETY: COM of this thread.
                        unsafe {
                            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
                        }
                        (0..15).flat_map(|_| &paths).filter(|p| shelldata::icons::icon_for_path(p, 64).is_none()).count()
                    })
                })
                .collect();
            all.into_iter().map(|t| t.join().unwrap()).sum()
        });
        assert_eq!(missing, 0);
    }

    /// Time to every row of a search, and to sort a large folder: `cargo test -- --ignored --nocapture below`.
    #[test]
    #[ignore = "a measurement; asks what runs on this PC"]
    fn below() {
        for (dir, word) in [(r"\\?\C:\", "invoice"), (r"C:\", "readme"), (r"C:\", "report"), (r"C:\", "settings.json"), (r"C:\", "invoice"), (r"C:\", "e"), (r"C:\", "zqxjv"), (r"C:\Windows", "note"), (r"C:\Users", "photo")] {
            for _ in 0..if dir.starts_with(r"\\") { 1 } else { 3 } {
                let (send, get) = std::sync::mpsc::channel();
                let t = std::time::Instant::now();
                search(dir.into(), word.into(), false, 0, Arc::default(), Post { to: 0, send });
                let (mut n, mut first, mut known) = (0, None, t.elapsed());
                while let Ok(Got::Found(_, rows)) = get.recv() {
                    n += rows.len();
                    if rows.iter().any(|r| !r.path.contains("WinSxS")) {
                        known = t.elapsed();
                    }
                    first.get_or_insert_with(|| t.elapsed());
                }
                println!("{dir} {word}: first {:.1?}, all but WinSxS {known:.1?}, all {n} in {:.1?}", first.unwrap_or_default(), t.elapsed());
            }
        }
        let rows = list(r"C:\Windows\System32", true).unwrap();
        for by in 0..4 {
            let mut r = rows.clone();
            let t = std::time::Instant::now();
            sort(&mut r, by, false, true);
            println!("sort by {by}: {} rows in {:.1?}", r.len(), t.elapsed());
        }
    }

    #[test]
    fn sizes_are_short() {
        assert_eq!([bytes(0), bytes(999), bytes(1536), bytes(48 << 20), bytes(3 << 40)], ["0 bytes", "999 bytes", "1.5 KB", "48 MB", "3.0 TB"]);
    }

    #[test]
    fn sizes_count_either_way() {
        assert_eq!([counted(1500, 1024.0), counted(1500, 1000.0), counted(48_000_000, 1000.0), counted(48_000_000, 1024.0)], ["1.5 KB", "1.5 KB", "48 MB", "46 MB"]);
    }

    #[test]
    fn dates_are_written_as_chosen() {
        use windows::Win32::System::Time::{SystemTimeToFileTime, TzSpecificLocalTimeToSystemTime};
        // 13:45 on the user's clock, as the time of a file.
        let local = SYSTEMTIME { wYear: 2026, wMonth: 11, wDay: 5, wHour: 13, wMinute: 45, ..Default::default() };
        let (mut utc, mut file) = (SYSTEMTIME::default(), FILETIME::default());
        // SAFETY: conversions into locals.
        unsafe {
            TzSpecificLocalTimeToSystemTime(None, &local, &mut utc).unwrap();
            SystemTimeToFileTime(&utc, &mut file).unwrap();
        }
        let t = u64::from(file.dwHighDateTime) << 32 | u64::from(file.dwLowDateTime);
        let now = t + 5 * 60 * 10_000_000;
        assert_eq!([said(t, now, 2, true), said(t, now, 2, false), said(t, now, 0, true), said(t, now, 0, false)], ["2026-11-05 13:45", "2026-11-05", "5 min ago", "5 min ago"]);
        // Windows' own way, however recent; short is the same once it is old.
        let (whole, day) = (said(t, now, 1, true), said(t, now, 1, false));
        assert!(whole.starts_with(&day) && whole.len() > day.len() && !whole.contains("ago"), "{whole}");
        assert_eq!(said(t, now + 30 * 86_400 * 10_000_000, 0, true), whole);
    }

    #[test]
    fn a_folder_that_is_not_there_says_so() {
        assert!(list(r"C:\no such folder of meniscus", false).is_err());
        assert!(list(r"C:\Windows", false).unwrap().iter().any(|r| r.dir && r.name.eq_ignore_ascii_case("System32")));
    }
}

/// Whether Windows has no drawing of a program's own for files of this ending, only one of its plain
/// white pages. Asked of the registry once for each ending.
pub fn bare(ext: &str) -> bool {
    thread_local!(static KNOWN: std::cell::RefCell<std::collections::HashMap<String, bool>> = Default::default());
    if let Some(known) = KNOWN.with(|k| k.borrow().get(ext).copied()) {
        return known;
    }
    let kind = HSTRING::from(format!(".{ext}"));
    let (mut icon, mut n) = ([0u16; 600], 600u32);
    // SAFETY: the string lives through the call, the buffer has the length that is given.
    let found = unsafe { AssocQueryStringW(ASSOCF_NONE, ASSOCSTR_DEFAULTICON, &kind, None, Some(windows_core::PWSTR(icon.as_mut_ptr())), &mut n) };
    let icon = String::from_utf16_lossy(&icon[..(n as usize).saturating_sub(1).min(600)]).to_ascii_lowercase();
    // Its white pages for nothing known and for plain text.
    let bare = found.is_err() || ["shell32.dll,0", "imageres.dll,-2", "imageres.dll,-102"].iter().any(|page| icon.ends_with(page));
    KNOWN.with(|k| k.borrow_mut().insert(ext.to_string(), bare));
    bare
}

/// A page of our own with the ending on it, in the square `r`.
pub fn sheet(ui: &Ui, r: Rect, ext: &str) {
    let page = Rect::around(r.center(), r.w * 0.74, r.h * 0.92);
    let round = page.w * 0.16;
    ui.paint.plate(page, round, [0.95, 0.955, 0.965, 1.0]);
    ui.paint.ring(page, round, 1.0, [0.0, 0.0, 0.0, 0.16]);
    // Its corner is turned down.
    let ear = page.w * 0.3;
    ui.paint.plate(Rect::new(page.right() - ear, page.y, ear, ear), round * 0.7, [0.78, 0.8, 0.83, 1.0]);
    let letters = ext.chars().take(4).collect::<String>().to_uppercase();
    let words = Rect::new(page.x, page.y + page.h * 0.42, page.w, page.h * 0.44);
    ui.paint.text(words, &letters, (page.w * 0.27).max(7.0), Weight::Bold, Side::Middle, [0.22, 0.24, 0.28, 1.0]);
}

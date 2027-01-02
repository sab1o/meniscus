//! What lies in a folder, read on threads of their own: a slow disk holds up nothing.

use super::zip::inside;
use super::{beyond, sizes};
use shelldata::Image;
use ui::{Rect, Side, Ui, Weight};
use super::ages::{self, Ages};
use crate::{config, names};
use std::cmp::Ordering;
use std::collections::HashSet;
use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
use std::os::windows::io::AsRawHandle;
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
/// The files opened last, wherever they lie.
pub const RECENT: &str = "recent:";

/// Whether it is no folder of the disk, but shows things from several: nothing can be put there.
pub fn gathered(path: &str) -> bool {
    path == HOME || path == RECENT
}
const MOST: usize = 3000;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Row {
    /// Its path, whose end mostly is its name, whose end is its ending. What is not so stands behind it: of many
    /// thousands each piece of memory counts, and so does the time to ask for it.
    text: Box<str>,
    /// Where in it the path ends, the name begins and ends, and the ending begins, which goes to the end.
    at: [u32; 4],
    pub dir: bool,
    pub size: u64,
    /// As the disk has it.
    pub date: u64,
}

impl Row {
    pub fn new(name: &str, path: &str, dir: bool, size: u64, date: u64) -> Self {
        Self::made(name, path, None, dir, size, date)
    }

    /// The same with an ending that is not that of its name.
    pub fn of_kind(self, ext: &str) -> Self {
        Self::made(self.name(), self.path(), Some(ext), self.dir, self.size, self.date)
    }

    /// The same by another name, in another place.
    pub fn moved(&self, name: &str, path: &str) -> Self {
        Self::new(name, path, self.dir, self.size, self.date)
    }

    /// Fast constructor for directory entries coming directly from `at_once` (no path separators in `name`,
    /// `whole` already ends with `name`, and ASCII status is already known).
    fn from_dir_entry(base: usize, whole: &str, ascii: bool, dir: bool, size: u64, date: u64) -> Self {
        let name = &whole[base..];
        let last = if dir {
            ""
        } else {
            match name.as_bytes().iter().rposition(|&b| b == b'.') {
                Some(dot) if dot > 0 => &name[dot + 1..],
                _ => "",
            }
        };
        let other = if last.is_empty() {
            None
        } else if ascii {
            last.bytes().any(|b| b.is_ascii_uppercase()).then(|| last.to_ascii_lowercase())
        } else {
            last.chars().any(char::is_uppercase).then(|| last.to_lowercase())
        };
        let end = whole.len();
        let (text, ext) = match other {
            Some(o) => {
                let mut s = String::with_capacity(end + o.len());
                s.push_str(whole);
                s.push_str(&o);
                (s.into_boxed_str(), end)
            }
            None => (Box::<str>::from(whole), end - last.len()),
        };
        Self { at: [end as u32, base as u32, end as u32, ext as u32], text, dir, size, date }
    }

    fn made(name: &str, path: &str, ext: Option<&str>, dir: bool, size: u64, date: u64) -> Self {
        let last = if dir {
            ""
        } else if !name.as_bytes().iter().any(|&b| b == b'\\' || b == b'/') {
            match name.as_bytes().iter().rposition(|&b| b == b'.') {
                Some(dot) if dot > 0 => &name[dot + 1..],
                _ => "",
            }
        } else {
            Path::new(name).extension().and_then(|e| e.to_str()).unwrap_or("")
        };
        // Mostly it is small already, and then it is a part of the name.
        let other = match ext {
            Some(e) => (e != last).then(|| e.to_string()),
            None if last.is_ascii() => last.bytes().any(|b| b.is_ascii_uppercase()).then(|| last.to_ascii_lowercase()),
            None => last.chars().any(char::is_uppercase).then(|| last.to_lowercase()),
        };
        let own = !path.ends_with(name);
        let mut text = String::with_capacity(path.len() + if own { name.len() } else { 0 } + other.as_ref().map_or(0, String::len));
        text += path;
        if own {
            text += name;
        }
        let end = text.len();
        text += other.as_deref().unwrap_or("");
        let ext = if other.is_some() { end } else { end - last.len() };
        Self { at: [path.len(), end - name.len(), end, ext].map(|n| n as u32), text: text.into(), dir, size, date }
    }

    pub fn path(&self) -> &str {
        &self.text[..self.at[0] as usize]
    }

    pub fn name(&self) -> &str {
        &self.text[self.at[1] as usize..self.at[2] as usize]
    }

    /// The ending of its name, small.
    pub fn ext(&self) -> &str {
        &self.text[self.at[3] as usize..]
    }

    /// How much it holds, as far as that is known.
    pub fn bytes(&self) -> u64 {
        if self.size >= sizes::NONE { 0 } else { self.size }
    }
}

pub enum Got {
    Rows(u64, Listed),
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
fn recent(most: usize) -> Vec<Row> {
    let Some(dir) = known(&FOLDERID_Recent).filter(|_| crate::config::Config::load().recents) else { return Vec::new() };
    let mut links: Vec<_> = std::fs::read_dir(dir).into_iter().flatten().flatten().filter(|e| ending(&e.file_name().to_string_lossy()) == "lnk").filter_map(|e| Some((e.metadata().ok()?.last_write_time(), e.path()))).collect();
    links.sort_by_key(|l| std::cmp::Reverse(l.0));
    // SAFETY: COM of this thread for the shell's own reader of shortcuts, balanced below.
    let com = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }.is_ok();
    let mut out: Vec<Row> = Vec::new();
    let theirs = links.into_iter().take(2 * most).filter_map(|(when, link)| Some((when, crate::jump::target(&std::fs::read(link).ok()?)?)));
    let mut all: Vec<(u64, String)> = crate::opened::all().into_iter().chain(theirs).collect();
    all.sort_by_key(|f| std::cmp::Reverse(f.0));
    for (when, path) in all.into_iter().filter(|f| !f.1.starts_with(r"\\")) {
        let Ok(m) = std::fs::metadata(&path) else { continue };
        if m.is_dir() || out.iter().any(|r| r.path().eq_ignore_ascii_case(&path)) {
            continue;
        }
        let name = Path::new(&path).file_name().unwrap_or_default().to_string_lossy().into_owned();
        out.push(Row::new(&name, &path, false, m.len(), when));
        if out.len() >= most {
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
    row_of(is, &e.file_name().to_string_lossy(), &e.path().to_string_lossy(), hidden)
}

/// What lies in a folder, many entries with each question and each entry in one piece of memory. None where it cannot
/// be had like that; why is for the usual way to say.
fn at_once(path: &str, hidden: bool) -> Option<Vec<Row>> {
    let folder = std::fs::OpenOptions::new().access_mode(FILE_LIST_DIRECTORY.0).custom_flags(FILE_FLAG_BACKUP_SEMANTICS.0).open(path).ok()?;
    // 256 KiB aligned buffer: 4x fewer kernel transitions on huge folders.
    let mut told = vec![0u64; 32_768];
    let (mut rows, mut any) = (Vec::new(), false);
    let mut whole = String::with_capacity(path.len() + 128);
    whole.push_str(path);
    if !path.ends_with(['\\', '/']) {
        whole.push('\\');
    }
    let base = whole.len();
    loop {
        // SAFETY: it writes no more than the length that is given, into memory that is ours.
        let more = unsafe { GetFileInformationByHandleEx(HANDLE(folder.as_raw_handle()), FileFullDirectoryInfo, told.as_mut_ptr().cast(), (told.len() * 8) as u32) };
        if more.is_err() {
            return any.then_some(rows);
        }
        any = true;
        let mut at = told.as_ptr().cast::<u8>();
        loop {
            // SAFETY: Windows wrote whole entries there, each says where the next one begins and how long its name is.
            let (e, name) = unsafe {
                let e = &*at.cast::<FILE_FULL_DIR_INFO>();
                (e, std::slice::from_raw_parts(at.add(std::mem::offset_of!(FILE_FULL_DIR_INFO, FileName)).cast::<u16>(), e.FileNameLength as usize / 2))
            };
            if name != [46] && name != [46, 46] {
                let a = e.FileAttributes;
                if a & 2 == 0 || (hidden && a & 4 == 0) {
                    whole.truncate(base);
                    let ascii = name.iter().all(|&u| u <= 0x7F);
                    if ascii {
                        whole.reserve(name.len());
                        // SAFETY: every unit is verified <= 0x7F (valid ASCII/UTF-8).
                        unsafe {
                            let buf = whole.as_mut_vec();
                            buf.extend(name.iter().map(|&u| u as u8));
                        }
                    } else {
                        whole.extend(char::decode_utf16(name.iter().copied()).map(|c| c.unwrap_or(char::REPLACEMENT_CHARACTER)));
                    }
                    let dir = a & 16 != 0;
                    rows.push(Row::from_dir_entry(base, &whole, ascii, dir, if dir { sizes::NONE } else { e.EndOfFile as u64 }, e.LastWriteTime as u64));
                }
            }
            if e.NextEntryOffset == 0 {
                break;
            }
            // SAFETY: as above.
            at = unsafe { at.add(e.NextEntryOffset as usize) };
        }
    }
}

fn row_at(path: &str, hidden: bool) -> Option<Row> {
    row_of(what(path)?, path.rsplit('\\').next().unwrap_or(path), path, hidden)
}

/// Attributes, size and time, asked for without opening the file, which takes several times as long.
fn what(path: &str) -> Option<(u32, u64, u64)> {
    let mut d = WIN32_FILE_ATTRIBUTE_DATA::default();
    // SAFETY: fills a local of the kind the level asks for.
    unsafe { GetFileAttributesExW(&HSTRING::from(path), GetFileExInfoStandard, (&raw mut d).cast()) }.ok()?;
    let both = |high: u32, low: u32| u64::from(high) << 32 | u64::from(low);
    Some((d.dwFileAttributes, both(d.nFileSizeHigh, d.nFileSizeLow), both(d.ftLastWriteTime.dwHighDateTime, d.ftLastWriteTime.dwLowDateTime)))
}

fn row_of((a, size, date): (u32, u64, u64), name: &str, path: &str, hidden: bool) -> Option<Row> {
    if a & 2 != 0 && (!hidden || a & 4 != 0) {
        return None;
    }
    // A link to a folder is one too.
    let dir = a & 16 != 0;
    Some(Row::new(name, path, dir, if dir { sizes::NONE } else { size }, date))
}

pub fn list(path: &str, hidden: bool) -> Result<Vec<Row>, String> {
    if path == HOME {
        let folder = |name: String, path: String| Row::new(&name, &path, true, sizes::NONE, 0);
        let kind = |r: Row| if Path::new(r.path()).is_file() { Row::new(r.name(), r.path(), false, 0, 0).of_kind(&ending(r.path())) } else { r };
        let mut out: Vec<Row> = pins(crate::config::Config::load().places.as_deref()).into_iter().map(|(n, p)| kind(folder(n, p))).collect();
        out.extend(drives().into_iter().map(|d| folder(d.name, d.path).of_kind("drive")));
        out.extend(recent(24));
        return Ok(out);
    }
    if path == RECENT {
        return Ok(recent(80));
    }
    if path == super::bin::BIN {
        return Ok(super::bin::list());
    }
    if beyond::is(path) {
        return beyond::list(path);
    }
    if let Some(mut rows) = at_once(path, hidden) {
        // A list that grew has room for up to twice as many.
        rows.shrink_to_fit();
        return Ok(rows);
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
pub type Ahead = std::sync::mpsc::Receiver<Listed>;

/// The rows of a folder, and how they were sorted where they were read.
pub type Listed = (Result<Vec<Row>, String>, Order);

pub fn ahead(path: &str) -> Ahead {
    let (send, get) = std::sync::mpsc::channel();
    let path = path.to_string();
    std::thread::spawn(move || {
        let conf = config::Config::load();
        let v = super::page::view(&path, &conf);
        let all = listed(&path, super::page::flag("Hidden"), (v.by, v.down, conf.folders_first));
        super::mark("folder read");
        send.send(all)
    });
    get
}

/// What a list is sorted by, whether from the last to the first, and whether folders come before files.
pub type Order = (usize, bool, bool);

/// Sorted here already: of many thousands that would hold up the window.
pub fn listed(path: &str, hidden: bool, order: Order) -> Listed {
    in_order(path, list(path, hidden), order)
}

fn in_order(path: &str, mut rows: Result<Vec<Row>, String>, order: Order) -> Listed {
    if let (Ok(rows), true) = (&mut rows, path != HOME) {
        sort(rows, order.0, order.1, order.2);
    }
    (rows, order)
}

/// Nothing comes when `now` is not `turn` anymore: one has gone on to another folder by then.
pub fn read(path: String, hidden: bool, (by, down): (usize, bool), turn: u64, now: Arc<AtomicU64>, post: Post) {
    std::thread::spawn(move || {
        let rows = list(&path, hidden);
        if now.load(Relaxed) == turn {
            post.give(Got::Rows(turn, in_order(&path, rows, (by, down, config::Config::load().folders_first))));
        }
    });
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
                    left.push_back(r.path().to_string());
                }
                if matches(&query, &root, &r, false) && !(first && folder == r.path()) {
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
        let mut had: std::collections::HashSet<&str> = rows.iter().map(|r| r.path()).collect();
        found.iter().map(|r| had.insert(r.path())).collect()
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
    let below = r.path().get(root.len()..).filter(|_| r.path().starts_with(root)).unwrap_or(r.path());
    let below = below.rsplit_once('\\').map_or("", |p| p.0);
    // From the disk's count of time to the index's.
    let time = (r.date / 10_000_000).saturating_sub(11_644_473_600).min(u64::from(u32::MAX)) as u32;
    if wrong { query.nearly(r.name(), below, r.dir, time) } else { query.matches(r.name(), below, r.dir, time) }
}

/// From how many on a list is sorted on several threads: for fewer, starting them takes longer than they save.
const MANY: usize = 4096;

/// Where each common letter of a name comes, so that Windows need not be asked for names of only such. None where
/// the language of this PC orders them otherwise: some take two letters as one ("ch" after "h", "aa" at the end).
fn ascii_ranks() -> Option<&'static [u8; 128]> {
    static RANKS: std::sync::OnceLock<Option<[u8; 128]>> = std::sync::OnceLock::new();
    RANKS
        .get_or_init(|| {
            const SAFE: &[u8] = b" ().[]_0123456789abcdefghijklmnopqrstuvwxyz";
            let cmp = |a: &str, b: &str| {
                let a = HSTRING::from(a);
                let b = HSTRING::from(b);
                // SAFETY: two null-terminated HSTRINGs alive for the call.
                unsafe { StrCmpLogicalW(&a, &b) }
            };
            for w in SAFE.windows(2) {
                let a = std::str::from_utf8(&w[..1]).ok()?;
                let b = std::str::from_utf8(&w[1..]).ok()?;
                if cmp(a, b) >= 0 {
                    return None;
                }
            }
            for b in b'a'..=b'z' {
                let lo = [b];
                let hi = [b.to_ascii_uppercase()];
                if cmp(std::str::from_utf8(&lo).ok()?, std::str::from_utf8(&hi).ok()?) != 0 {
                    return None;
                }
            }
            if cmp("a b", "a.b") >= 0 || cmp("a.b", "a_b") >= 0 || cmp("a_b", "ab") >= 0 || cmp("a.b", "ab") >= 0 || cmp("01b", "1a") >= 0 || cmp("00", "0") >= 0 {
                return None;
            }
            // Two letters come right where the first of them comes, and there by the second.
            let mut last = String::new();
            for a in b'a'..=b'z' {
                for b in b'a'..=b'z' {
                    let two = [a, b].map(char::from).iter().collect::<String>();
                    if !last.is_empty() && cmp(&last, &two) >= 0 {
                        return None;
                    }
                    last = two;
                }
            }
            let mut table = [0u8; 128];
            for (idx, &b) in SAFE.iter().enumerate() {
                let rank = (idx + 1) as u8;
                table[b as usize] = rank;
                if b.is_ascii_lowercase() {
                    table[b.to_ascii_uppercase() as usize] = rank;
                }
            }
            Some(table)
        })
        .as_ref()
}

#[inline]
fn is_fast_ascii(name: &str, rank: &[u8; 128]) -> bool {
    let mut digits = 0u8;
    for &b in name.as_bytes() {
        if b >= 128 || rank[b as usize] == 0 {
            return false;
        }
        if b.is_ascii_digit() {
            digits += 1;
            if digits > 9 {
                return false;
            }
        } else {
            digits = 0;
        }
    }
    true
}

#[inline]
fn cmp_ascii_logical(a: &[u8], b: &[u8], rank: &[u8; 128]) -> Ordering {
    let (mut i, mut j) = (0, 0);
    while i < a.len() && j < b.len() {
        let (ca, cb) = (a[i], b[j]);
        if ca.is_ascii_digit() && cb.is_ascii_digit() {
            let (mut i1, mut j1) = (i + 1, j + 1);
            while i1 < a.len() && a[i1].is_ascii_digit() {
                i1 += 1;
            }
            while j1 < b.len() && b[j1].is_ascii_digit() {
                j1 += 1;
            }
            let (mut iz, mut jz) = (i, j);
            while iz < i1 && a[iz] == b'0' {
                iz += 1;
            }
            while jz < j1 && b[jz] == b'0' {
                jz += 1;
            }
            let (sa, sb) = (&a[iz..i1], &b[jz..j1]);
            let ord = sa.len().cmp(&sb.len()).then_with(|| sa.cmp(sb)).then_with(|| (j1 - j).cmp(&(i1 - i)));
            if ord != Ordering::Equal {
                return ord;
            }
            (i, j) = (i1, j1);
        } else {
            let ord = rank[ca as usize].cmp(&rank[cb as usize]);
            if ord != Ordering::Equal {
                return ord;
            }
            i += 1;
            j += 1;
        }
    }
    (a.len() - i).cmp(&(b.len() - j))
}

fn cmp_win_logical(a: &str, b: &str) -> Ordering {
    let mut sa = [0u16; 260];
    let mut sb = [0u16; 260];
    let mut va = Vec::new();
    let mut vb = Vec::new();
    let to_wide = |s: &str, stack: &mut [u16; 260], heap: &mut Vec<u16>| -> PCWSTR {
        if s.len() < stack.len() {
            let mut n = 0;
            for u in s.encode_utf16() {
                stack[n] = u;
                n += 1;
            }
            stack[n] = 0;
            PCWSTR(stack.as_ptr())
        } else {
            heap.extend(s.encode_utf16().chain([0]));
            PCWSTR(heap.as_ptr())
        }
    };
    let pa = to_wide(a, &mut sa, &mut va);
    let pb = to_wide(b, &mut sb, &mut vb);
    // SAFETY: both null-terminated UTF-16 buffers live through the call.
    unsafe { StrCmpLogicalW(pa, pb) }.cmp(&0)
}

/// Folders first; numbers in names count as numbers, as Windows has it. What is the same stays in the order it had.
pub fn sort(rows: &mut [Row], by: usize, down: bool, folders_first: bool) {
    let max_lanes = std::thread::available_parallelism().map_or(1, |n| n.get().min(8));
    let lanes = if rows.len() < MANY { 1 } else { (rows.len() / MANY).clamp(2, max_lanes) };
    let Some(mut order) = ranked(rows, (by, down, folders_first), lanes) else { return };
    // Each goes to its place by way of the one that lay there, so that no second list is needed.
    for i in 0..order.len() {
        let mut to = i;
        while order[to] as usize != i {
            let from = std::mem::replace(&mut order[to], to as u32) as usize;
            rows.swap(to, from);
            to = from;
        }
        order[to] = to as u32;
    }
}

/// Which row comes at which place, worked out on so many threads. None where they are in order already, as they mostly are.
fn ranked(rows: &[Row], (by, down, folders_first): Order, lanes: usize) -> Option<Vec<u32>> {
    let (ages, size) = (Ages::now(), rows.len().div_ceil(lanes).max(1));
    // For a few names it takes longer to learn the order than to ask.
    let ranks = if rows.len() < 256 { None } else { ascii_ranks() };
    // Fast-path flag per row: pure safe-ASCII names avoid UTF-16 conversion and Win32 locale calls altogether.
    let fast: Vec<bool> = match ranks {
        Some(r) if rows.len() >= MANY => on_lanes(rows.chunks(size), |part| part.iter().map(|row| is_fast_ascii(row.name(), r)).collect::<Vec<bool>>()).into_iter().flatten().collect(),
        Some(r) => rows.iter().map(|row| is_fast_ascii(row.name(), r)).collect(),
        None => Vec::new(),
    };
    let any_slow = ranks.is_none() || fast.iter().any(|&f| !f);
    // Pre-encode UTF-16 only when there are non-fast names (0 allocation for typical ASCII folders!).
    let names: Vec<(Vec<u16>, Vec<usize>)> = if any_slow {
        let told = |part: &[Row]| {
            let mut words = Vec::with_capacity(part.iter().map(|r| r.name().len() + 1).sum());
            let at: Vec<usize> = part.iter().map(|r| (words.len(), words.extend(r.name().encode_utf16().chain([0]))).0).collect();
            (words, at)
        };
        on_lanes(rows.chunks(size), told)
    } else {
        Vec::new()
    };
    let name_w = |i: usize| {
        let (words, at) = &names[i / size];
        PCWSTR(words[at[i % size]..].as_ptr())
    };
    let compare = |&x: &u32, &y: &u32| {
        let (x, y) = (x as usize, y as usize);
        let (a, b) = (&rows[x], &rows[y]);
        let names_cmp = || match ranks {
            Some(r) if fast[x] && fast[y] => cmp_ascii_logical(a.name().as_bytes(), b.name().as_bytes(), r),
            _ if !names.is_empty() => {
                // SAFETY: two strings that end in a zero and outlive the call.
                unsafe { StrCmpLogicalW(name_w(x), name_w(y)) }.cmp(&0)
            }
            _ => cmp_win_logical(a.name(), b.name()),
        };
        let order = match by {
            1 => a.date.cmp(&b.date).then_with(names_cmp),
            2 => a.ext().cmp(b.ext()).then_with(names_cmp),
            3 => a.bytes().cmp(&b.bytes()).then_with(names_cmp),
            _ => names_cmp(),
        };
        // By date the days come first, and the folders of each before its files.
        let part = if by == 1 { ages.of(b.date).cmp(&ages.of(a.date)) } else { Ordering::Equal };
        let part = if down { part.reverse() } else { part };
        part.then((folders_first && b.dir).cmp(&(folders_first && a.dir))).then(if down { order.reverse() } else { order }).then(x.cmp(&y))
    };
    // Folders before files is told without a look at any name.
    let compare = |x: &u32, y: &u32| {
        let (a, b) = (rows[*x as usize].dir, rows[*y as usize].dir);
        if folders_first && by != 1 && a != b { b.cmp(&a) } else { compare(x, y) }
    };
    let mut order: Vec<u32> = (0..rows.len() as u32).collect();
    let fine = on_lanes((0..rows.len()).step_by(size), |at| order[at..(at + size + 1).min(rows.len())].is_sorted_by(|a, b| compare(a, b).is_lt()));
    if fine.into_iter().all(|f| f) {
        return None;
    }
    // Should Windows ever contradict itself about some names, the order is odd, and no more than that.
    on_lanes(order.chunks_mut(size), |part| drop(std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| part.sort_by(compare)))));
    let (mut run, mut to) = (size, vec![0; order.len()]);
    while run < order.len() {
        let pairs = order.len().div_ceil(run * 2);
        let mut jobs = Vec::new();
        for (from, to) in order.chunks(run * 2).zip(to.chunks_mut(run * 2)) {
            let (mut a, mut b) = from.split_at(run.min(from.len()));
            let mut to = to;
            for left in (1..=lanes.div_ceil(pairs)).rev() {
                let n = to.len() / left;
                let k = cut(a, b, n, &compare);
                let (now, rest) = to.split_at_mut(n);
                jobs.push((&a[..k], &b[..n - k], now));
                (a, b, to) = (&a[k..], &b[n - k..], rest);
            }
        }
        on_lanes(jobs.into_iter(), |(a, b, to)| merge(a, b, to, &compare));
        std::mem::swap(&mut order, &mut to);
        run *= 2;
    }
    Some(order)
}

/// Does the first of these here and each other one on a thread of its own, and gives what comes of them in their order.
fn on_lanes<T: Send, R: Send>(mut all: impl Iterator<Item = T>, work: impl Fn(T) -> R + Sync) -> Vec<R> {
    let work = &work;
    let Some(first) = all.next() else { return Vec::new() };
    std::thread::scope(|s| {
        let others: Vec<_> = all.map(|t| s.spawn(move || work(t))).collect();
        std::iter::once(work(first)).chain(others.into_iter().map(|t| t.join().unwrap_or_else(|e| std::panic::resume_unwind(e)))).collect()
    })
}

/// How many of the first `n` of both lists together are from `a`.
fn cut(a: &[u32], b: &[u32], n: usize, compare: &impl Fn(&u32, &u32) -> Ordering) -> usize {
    let (mut low, mut high) = (n.saturating_sub(b.len()), n.min(a.len()));
    while low < high {
        let k = (low + high) / 2;
        if compare(&a[k], &b[n - k - 1]).is_lt() { low = k + 1 } else { high = k }
    }
    low
}

fn merge<'a>(mut a: &'a [u32], mut b: &'a [u32], to: &mut [u32], compare: &impl Fn(&u32, &u32) -> Ordering) {
    for to in to {
        let from = if b.is_empty() || !a.is_empty() && compare(&a[0], &b[0]).is_lt() { &mut a } else { &mut b };
        *to = from[0];
        *from = &from[1..];
    }
}

/// What was looked for before what only has it in its name, and of those what lies least deep. The rest stays
/// in its order. Gives the order: the rows stay as they lie, else each letter would sort them all anew.
pub fn nearest(rows: &[Row], query: &str) -> Vec<usize> {
    let query = seek::fold(query.trim());
    let mut all: Vec<usize> = (0..rows.len()).collect();
    all.sort_by_cached_key(|i| {
        let r = &rows[*i];
        let name = seek::fold(r.name());
        let rest = name.strip_prefix(query.as_str());
        let far = match rest {
            Some("") => 0,
            Some(rest) if !r.dir && rest.strip_prefix('.').is_some_and(|e| e == r.ext()) => 0,
            Some(_) => 1,
            None => 2,
        };
        (far, if far == 0 { r.path().matches('\\').count() } else { 0 })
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
    if r.ext() == "drive" || OWN.contains(&r.ext()) || r.dir && r.date == 0 {
        r.path().to_string()
    } else if r.dir {
        "folder".into()
    } else {
        format!(".{}", r.ext())
    }
}

/// What is still to be fetched.
#[derive(Default)]
struct Todo {
    /// Its key, its path, and the frame it was asked for in.
    faces: Vec<(String, String, u64)>,
    /// Photos we read ourselves, which Windows is to know when they are looked at again.
    learn: Vec<String>,
    hands: usize,
    helpers: usize,
    over: bool,
}

/// Threads that fetch faces. Spawned lazily on first request so folders whose icons are already cached
/// or drawn locally allocate zero background threads and zero COM apartments.
pub struct Faces {
    todo: Arc<(Mutex<Todo>, Condvar)>,
    post: Post,
    px: i32,
}

/// Threads there are at steady state once needed, and as many again at most to help.
const HANDS: usize = 3;

impl Faces {
    pub fn new(post: Post, px: i32) -> Self {
        Self { todo: Arc::default(), post, px }
    }

    /// One more thread: a helper where it has no number.
    fn hand(&self, number: Option<usize>) {
        let (todo, post, px) = (self.todo.clone(), self.post.clone(), self.px);
        let name = number.map_or("faces more".into(), |i| format!("faces {i}"));
        let begun = std::thread::Builder::new().name(name).spawn(move || {
            // SAFETY: COM of this thread, balanced below.
            unsafe {
                let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
                let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_BELOW_NORMAL);
            }
            while let Some(next) = Self::next(&todo, number) {
                match next {
                    Next::Face(key, path) => {
                        let image = Self::fetch(&todo, &path, px);
                        post.give(Got::Icon(key, image));
                    }
                    Next::Learn(path) => drop(shelldata::icons::thumb_for_path(&path, px)),
                }
            }
            // SAFETY: as above.
            unsafe { CoUninitialize() };
        });
        if begun.is_err() && let Ok(mut t) = self.todo.0.lock() {
            if number.is_none() {
                t.helpers = t.helpers.saturating_sub(1);
            } else {
                t.hands = t.hands.saturating_sub(1);
            }
        }
    }

    /// Waits for something to do. None: this thread is not needed any more.
    fn next((lock, wake): &(Mutex<Todo>, Condvar), number: Option<usize>) -> Option<Next> {
        let mut t = lock.lock().ok()?;
        loop {
            if t.over {
                return None;
            }
            // The last frame first, which is what the user looks at, and that from its top.
            let last = t.faces.last().map(|f| f.2);
            if let Some(first) = t.faces.iter().position(|f| Some(f.2) == last) {
                let (key, path, _) = t.faces.remove(first);
                return Some(Next::Face(key, path));
            }
            if number.is_none() {
                t.helpers -= 1;
                return None;
            }
            // One of them alone, and only when nobody waits for a face.
            if number == Some(0) && let Some(path) = t.learn.pop() {
                return Some(Next::Learn(path));
            }
            t = wake.wait(t).ok()?;
        }
    }

    fn fetch(todo: &(Mutex<Todo>, Condvar), path: &str, px: i32) -> Option<shelldata::Image> {
        let kind = ending(path);
        // Of a folder or a program the icon is asked for alone: its picture takes long.
        let plain = matches!(kind.as_str(), "" | "exe" | "lnk" | "url" | "ico" | "msi");
        // In an archive only its picture is asked for: its kind has an icon already.
        if !plain && super::zip::inside::split(path).is_some_and(|s| !s.1.is_empty()) {
            let lent = super::zip::inside::lend(path);
            return lent.and_then(|l| shelldata::icons::thumb_for_path(&l.path, px));
        }
        // Windows makes the pictures of photos one after another, whoever asks. We read several at once.
        if matches!(kind.as_str(), "jpg" | "jpeg" | "png") {
            if let Some(known) = shelldata::icons::known_thumb(path, px) {
                return Some(known);
            }
            if let Some(ours) = shelldata::photo::small(path, px.max(1) as u32) {
                if let Ok(mut t) = todo.0.lock() {
                    t.learn.push(path.to_string());
                }
                // Not one, but all: the first of them may be the only one that does this.
                todo.1.notify_all();
                return Some(ours);
            }
        }
        (!plain).then(|| shelldata::icons::thumb_for_path(path, px)).flatten().or_else(|| shelldata::icons::icon_for_path(path, px))
    }

    pub fn ask(&self, key: String, path: String, frame: u64) {
        let mut spawn: Option<Option<usize>> = None;
        if let Ok(mut t) = self.todo.0.lock() {
            t.faces.push((key, path, frame));
            if t.hands < HANDS && (t.hands == 0 || t.faces.len() > t.hands) {
                let id = t.hands;
                t.hands += 1;
                spawn = Some(Some(id));
            } else if t.faces.len() > 2 * HANDS && t.helpers < HANDS {
                t.helpers += 1;
                spawn = Some(None);
            }
        }
        self.todo.1.notify_one();
        if let Some(which) = spawn {
            self.hand(which);
        }
    }

    /// Drops what is not among these any more, and tells which: rows that were scrolled past.
    pub fn only(&self, keys: &HashSet<String>) -> Vec<String> {
        self.todo.0.lock().map(|mut t| t.faces.extract_if(.., |j| !keys.contains(&j.0)).map(|j| j.0).collect()).unwrap_or_default()
    }

    /// The user went on: what was not fetched yet is not needed. Gives what was dropped.
    pub fn forget(&self) -> Vec<String> {
        self.todo.0.lock().map(|mut t| t.faces.drain(..).map(|j| j.0).collect()).unwrap_or_default()
    }
}

enum Next {
    Face(String, String),
    Learn(String),
}

impl Drop for Faces {
    fn drop(&mut self) {
        if let Ok(mut list) = self.todo.0.lock() {
            list.over = true;
        }
        self.todo.1.notify_all();
    }
}

/// Tells of changes in a folder until it is dropped.
pub struct Watch(isize);

impl Watch {
    pub fn new(path: &str, to: isize) -> Option<Self> {
        if gathered(path) {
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

    /// MENISCUS_PHOTOS: a folder with photos Windows has not seen. A page of them, asked for at once.
    #[test]
    #[ignore = "a measurement"]
    fn a_page_of_photos() {
        let top = std::env::var("MENISCUS_PHOTOS").unwrap();
        let all: Vec<_> = std::fs::read_dir(top).unwrap().flatten().map(|f| f.path().to_string_lossy().into_owned()).collect();
        let (send, got) = std::sync::mpsc::channel();
        let faces = Faces::new(Post { to: 0, send }, 64);
        for what in ["new", "seen just now"] {
            let t = std::time::Instant::now();
            all.iter().for_each(|p| faces.ask(p.clone(), p.clone(), 0));
            let mut at = Vec::new();
            for _ in &all {
                let Ok(Got::Icon(_, image)) = got.recv() else { panic!() };
                assert!(image.is_some());
                at.push(t.elapsed().as_millis());
            }
            println!("{} photos, {what}: the first after {} ms, half {}, all {}", all.len(), at[0], at[at.len() / 2], at[at.len() - 1]);
        }
        std::thread::sleep(std::time::Duration::from_secs(2));
        let t = std::time::Instant::now();
        all.iter().for_each(|p| faces.ask(p.clone(), p.clone(), 0));
        all.iter().for_each(|_| drop(got.recv()));
        println!("2 s later: all {}", t.elapsed().as_millis());
    }

    #[test]
    fn what_is_looked_at_comes_first_and_from_the_top() {
        let todo = (Mutex::new(Todo::default()), Condvar::new());
        for (key, frame) in [("a", 1), ("b", 1), ("c", 2), ("d", 2)] {
            todo.0.lock().unwrap().faces.push((key.into(), String::new(), frame));
        }
        let order: String = (0..4).map(|_| if let Some(Next::Face(key, _)) = Faces::next(&todo, Some(1)) { key } else { "?".into() }).collect();
        assert_eq!(order, "cdab");
    }

    #[test]
    fn helpers_come_for_many_and_go() {
        let (send, got) = std::sync::mpsc::channel();
        let faces = Faces::new(Post { to: 0, send }, 32);
        let one = std::env::current_exe().unwrap().to_string_lossy().into_owned();
        for _ in 0..3 {
            (0..60).for_each(|i| faces.ask(format!("{i}"), one.clone(), 0));
            let mut keys: Vec<_> = (0..60).map(|_| got.recv_timeout(std::time::Duration::from_secs(20)).map(|g| if let Got::Icon(k, _) = g { k } else { String::new() }).unwrap()).collect();
            keys.sort();
            keys.dedup();
            assert_eq!(keys.len(), 60);
            assert!(faces.todo.0.lock().unwrap().helpers <= HANDS);
        }
        for _ in 0..200 {
            if faces.todo.0.lock().unwrap().helpers == 0 {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        panic!("a helper stayed");
    }

    #[test]
    fn what_was_looked_for_comes_first() {
        let row = |path: &str, dir| {
            let name = path.rsplit('\\').next().unwrap_or_default().to_string();
            Row::new(&name, path, dir, 0, 0)
        };
        let all = vec![row(r"C:\w\amd64_notepad", true), row(r"C:\w\old\Notepad.exe", false), row(r"C:\w\Notepad.exe", false), row(r"C:\w\notepad++.lnk", false)];
        assert_eq!(nearest(&all, "notepad").iter().map(|i| all[*i].path()).collect::<Vec<_>>(), [r"C:\w\Notepad.exe", r"C:\w\old\Notepad.exe", r"C:\w\notepad++.lnk", r"C:\w\amd64_notepad"]);
    }

    #[test]
    fn what_was_found_is_there_once() {
        let mut all = vec![row("a.txt", false, 1)];
        assert!(!join(&mut all, vec![row("a.txt", false, 1)]));
        assert!(join(&mut all, vec![row("b.txt", false, 1), row("a.txt", false, 1), row("b.txt", false, 1)]));
        assert_eq!(all.iter().map(|r| r.name()).collect::<Vec<_>>(), ["a.txt", "b.txt"]);
        let narrowed = |words: &str| asked_for(&all, vec![1, 0], &seek::Query::new(words, seek::Clock::now()), "");
        assert_eq!((narrowed(""), narrowed("a"), narrowed("zzzzzz")), (vec![1, 0], vec![0], vec![]));
    }

    #[test]
    fn a_search_is_narrowed_by_the_same_words() {
        let found = |words: &str, path: &str, wrong| {
            let q = seek::Query::new(words, seek::Clock::now());
            matches(&q, r"C:\me", &Row::new(path.rsplit('\\').next().unwrap(), path, false, 0, 0), wrong)
        };
        assert!(found("invoice 2024", r"C:\me\2024\Invoice.pdf", false) && !found("invoice me", r"C:\me\a\Invoice.pdf", false));
        assert!(!found("invocie", r"C:\me\Invoice.pdf", false) && found("invocie", r"C:\me\Invoice.pdf", true));
    }

    #[test]
    fn a_row_says_what_it_was_told() {
        for (name, path, ext) in [("a.txt", r"C:\x\a.txt", "txt"), ("A.TXT", r"C:\x\A.TXT", "txt"), ("Ä.ÄÖ", r"C:\x\Ä.ÄÖ", "äö"), ("Disk (C:)", r"C:\", ""), ("was.PNG", r"D:\$R12.PNG", "png"), (".git", r"C:\.git", ""), ("x.", r"C:\x.", ""), ("", "", "")] {
            let r = Row::new(name, path, false, 1, 2);
            assert_eq!((r.name(), r.path(), r.ext()), (name, path, ext));
            assert_eq!(r.ext(), ending(name));
            let r = r.of_kind("drive");
            assert_eq!((r.name(), r.path(), r.ext()), (name, path, "drive"));
            assert_eq!(Row::new(name, path, true, 1, 2).ext(), "");
            assert_eq!((r.moved("b.c", r"C:\b.c").ext(), r.moved("b.c", r"C:\b.c").size), ("c", 1));
        }
    }

    fn row(name: &str, dir: bool, size: u64) -> Row {
        Row::new(name, name, dir, size, size)
    }

    #[test]
    fn ascii_natural_matches_windows() {
        // Another language may have another order: then Windows is asked for each.
        let Some(r) = ascii_ranks() else { return };
        let samples = [
            "", " ", "  ", ".", "..", "_", "0", "00", "000", "01", "001", "1", "2", "9", "10", "100", "999999999", "a", "A", "b", "Z",
            "a b", "a.b", "a_b", "ab", "a(1)", "a[1]", "a0", "a00", "a01", "a1", "a2", "a10", "a.", "a_", "a ",
            "file 0.txt", "file 1.txt", "file 2.txt", "file 9.txt", "file 10.txt", "file 01.txt", "file 001.txt",
            "IMG_0001.JPG", "img_1.jpg", "IMG_10.jpg", "01a", "1a", "01b", "1b",
        ];
        for a in samples {
            assert!(is_fast_ascii(a, r), "{a:?}");
            for b in samples {
                let fast = cmp_ascii_logical(a.as_bytes(), b.as_bytes(), r);
                let win = cmp_win_logical(a, b);
                assert_eq!(fast, win, "{a:?} vs {b:?}");
            }
        }
        assert!(!is_fast_ascii("000000000000000000001", r));
        // Names made up of all there is.
        let mut n = 7u64;
        let mut next = |to: usize| {
            n = n.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
            (n >> 33) as usize % to
        };
        let parts = [" ", "(", ")", ".", "[", "]", "_", "0", "00", "1", "7", "12", "012", "a", "A", "b", "ch", "s", "ss", "Z", "ae", "x"];
        let mut made = || (0..next(7)).map(|_| parts[next(parts.len())]).collect::<String>();
        for _ in 0..200_000 {
            let (a, b) = (made(), made());
            if is_fast_ascii(&a, r) && is_fast_ascii(&b, r) {
                assert_eq!(cmp_ascii_logical(a.as_bytes(), b.as_bytes(), r), cmp_win_logical(&a, &b), "{a:?} vs {b:?}");
            }
        }
    }

    #[test]
    fn folders_come_first_and_numbers_count() {
        let mut all = vec![row("b10.txt", false, 1), row("b2.txt", false, 9), row("z", true, 0), row("a.png", false, 5)];
        sort(&mut all, 0, false, true);
        assert_eq!(all.iter().map(|r| r.name()).collect::<Vec<_>>(), ["z", "a.png", "b2.txt", "b10.txt"]);
        sort(&mut all, 3, true, true);
        assert_eq!(all.iter().map(|r| r.name()).collect::<Vec<_>>(), ["z", "b2.txt", "a.png", "b10.txt"]);
    }

    /// As it was done on one thread: what `sort` is held against.
    fn plain_sort(rows: &mut [Row], by: usize, down: bool, folders_first: bool) {
        let ages = Ages::now();
        // Each name as Windows wants it, made once: a sort asks for each many times.
        let mut all: Vec<(HSTRING, &mut Row)> = rows.iter_mut().map(|r| (HSTRING::from(r.name()), r)).collect();
        let order = |(x, a): &(HSTRING, &mut Row), (y, b): &(HSTRING, &mut Row)| {
            // SAFETY: two strings that outlive the call.
            let names = || unsafe { StrCmpLogicalW(x, y) }.cmp(&0);
            let order = match by {
                1 => a.date.cmp(&b.date).then_with(names),
                2 => a.ext().cmp(b.ext()).then_with(names),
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

    /// Names of many kinds, some of them twice, in no order.
    fn many(n: usize) -> Vec<Row> {
        let stems = ["Part", "archive", "äöß", "Project", "Café", "日本語", "001", "🪐", "project", "a-b", "a b", "IMG_", "", "ß", "00", "x.y"];
        let mut seed = 7u64;
        let mut next = |n: u64| {
            seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
            (seed >> 33) % n
        };
        let now = ages::now();
        (0..n)
            .map(|i| {
                let name = format!("{}{}{}", stems[next(16) as usize], next(n as u64 / 2 + 1), [".txt", ".PNG", "", ".tar.gz"][next(4) as usize]);
                // Where it lay is told by its path.
                Row::new(&name, &format!("{i}:"), next(9) == 0, next(50), now - next(500) * 86_400 * 10_000_000)
            })
            .collect()
    }

    #[test]
    fn on_several_threads_the_order_is_the_same() {
        for (n, lanes) in [(0, 1), (1, 1), (2, 2), (3, 4), (5, 4), (900, 1), (900, 2), (901, 3), (902, 4), (903, 7), (MANY + 3, 4)] {
            let rows = many(n);
            for by in 0..4 {
                for (down, first) in [(false, true), (true, true), (false, false), (true, false)] {
                    let (mut want, mut got) = (rows.clone(), rows.clone());
                    plain_sort(&mut want, by, down, first);
                    let order = ranked(&rows, (by, down, first), lanes);
                    assert!(order.iter().flatten().map(|i| &rows[*i as usize]).eq(want.iter().filter(|_| order.is_some())), "{n} by {by} on {lanes}");
                    sort(&mut got, by, down, first);
                    assert!(got == want, "{n} by {by}, down {down}, folders first {first}");
                    assert!(ranked(&got, (by, down, first), lanes).is_none());
                }
            }
        }
    }

    /// Reading and sorting folders of many files: `cargo test -- --ignored --nocapture sorting`.
    #[test]
    #[ignore = "a measurement"]
    fn sorting() {
        let top = std::env::temp_dir().join(format!("meniscus-sorting-{}", std::process::id()));
        let time = |f: &mut dyn FnMut()| {
            let t = std::time::Instant::now();
            f();
            t.elapsed().as_secs_f64() * 1000.0
        };
        let middle = |mut all: Vec<f64>| {
            all.sort_by(f64::total_cmp);
            all[all.len() / 2]
        };
        for n in [200, 1000, 3000, 4500, 10_000, 100_000] {
            let at = top.join(n.to_string());
            std::fs::create_dir_all(&at).unwrap();
            (0..n).for_each(|i| drop(std::fs::File::create(at.join(format!("file {i}.txt"))).unwrap()));
            let path = at.to_string_lossy().into_owned();
            let mut all: [Vec<f64>; 7] = Default::default();
            for _ in 0..if n > 50_000 { 9 } else { 31 } {
                let mut rows = Vec::new();
                all[0].push(time(&mut || rows = list(&path, false).unwrap()));
                let mixed = many(n);
                let (mut a, mut b, mut c, mut d) = (rows.clone(), rows, mixed.clone(), mixed);
                all[1].push(time(&mut || plain_sort(&mut a, 0, false, true)));
                all[2].push(time(&mut || sort(&mut b, 0, false, true)));
                all[3].push(time(&mut || plain_sort(&mut a, 0, false, true)));
                all[4].push(time(&mut || sort(&mut b, 0, false, true)));
                all[5].push(time(&mut || plain_sort(&mut c, 0, false, true)));
                all[6].push(time(&mut || sort(&mut d, 0, false, true)));
                assert!(a == b && c == d);
            }
            let [read, a, b, c, d, e, f] = all.map(middle);
            println!("{n:6}: read {read:.2} ms; numbered {a:.2} now {b:.2}; in order already {c:.2} now {d:.2}; mixed {e:.2} now {f:.2}");
        }
        std::fs::remove_dir_all(top).unwrap();
    }

    /// How long the icons of the first page take: `cargo test -- --ignored --nocapture faces`.
    #[test]
    #[ignore]
    fn faces_of_home() {
        // SAFETY: COM of this thread.
        unsafe { let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED); }
        for r in list(HOME, false).unwrap() {
            let t = std::time::Instant::now();
            let found = shelldata::icons::icon_for_path(r.path(), 64).is_some();
            println!("{:?} {found} {}", t.elapsed(), r.name());
        }
    }

    /// Several threads at once get every icon, as when a folder opens. Needs a real shell.
    #[test]
    #[ignore]
    fn faces_at_once() {
        let paths: Vec<_> = list(HOME, false).unwrap().into_iter().map(|r| r.path().to_string()).collect();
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
                    if rows.iter().any(|r| !r.path().contains("WinSxS")) {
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

    /// What a list of 100,000 files takes of the memory only this process has, and how long reading it takes, beside
    /// how both were before where MENISCUS_OLD is set: `cargo test -- --ignored --nocapture weight_of_a_list`. A process
    /// each, for what one gives back the other takes.
    #[test]
    #[ignore = "a measurement"]
    fn weight_of_a_list() {
        use windows::Win32::System::ProcessStatus::*;
        let private = || {
            let mut m = PROCESS_MEMORY_COUNTERS_EX2::default();
            // SAFETY: fills a local of the size it is given.
            unsafe { GetProcessMemoryInfo(GetCurrentProcess(), (&raw mut m).cast(), size_of_val(&m) as u32) }.unwrap();
            m.PrivateUsage
        };
        let top = std::env::temp_dir().join(format!("meniscus-weight-{}", std::process::id()));
        std::fs::create_dir_all(&top).unwrap();
        (0..100_000).for_each(|i| drop(std::fs::File::create(top.join(format!("file {i}.txt"))).unwrap()));
        let path = top.to_string_lossy().into_owned();
        type Old = (String, String, String, u64, u64, bool);
        let old = |e: std::fs::DirEntry| -> Old {
            let (m, name) = (e.metadata().unwrap(), e.file_name().to_string_lossy().into_owned());
            (ending(&name), e.path().to_string_lossy().into_owned(), name, m.file_size(), m.last_write_time(), false)
        };
        let (from, t) = (private(), std::time::Instant::now());
        let report = |kind: &str, n: usize| println!("{kind}: {n} files, {:.1?}, {} KB", t.elapsed(), (private() - from) >> 10);
        if std::env::var_os("MENISCUS_OLD").is_some() {
            let all: Vec<Old> = std::fs::read_dir(&top).unwrap().flatten().map(old).collect();
            report("before", all.len());
        } else {
            let all = list(&path, false).unwrap();
            report("now", all.len());
        }
        std::fs::remove_dir_all(top).unwrap();
    }

    #[test]
    fn at_once_it_is_the_same_as_one_by_one() {
        let top = std::env::temp_dir().join(format!("meniscus-at-once-{}", std::process::id()));
        std::fs::create_dir_all(&top).unwrap();
        assert_eq!(at_once(&top.to_string_lossy(), true), Some(Vec::new()));
        // More than come with one question, and names of every kind.
        for i in 0..1500 {
            std::fs::write(top.join(format!("Datei \u{e4}\u{65e5}\u{1fa90} {i}.TXT")), vec![0; i % 7]).unwrap();
        }
        std::fs::create_dir(top.join("a folder.d")).unwrap();
        // Longer than 260 letters.
        let deep = top.join("d".repeat(120)).join("e".repeat(120));
        std::fs::create_dir_all(&deep).unwrap();
        std::fs::write(deep.join("there.png"), "x").unwrap();
        for at in [top.to_string_lossy().as_ref(), &deep.to_string_lossy(), r"C:\Windows", r"C:\", &std::env::var("USERPROFILE").unwrap()] {
            for hidden in [false, true] {
                let one: Vec<Row> = std::fs::read_dir(at).unwrap().flatten().filter_map(|e| super::row(&e, hidden)).collect();
                assert!(at_once(at, hidden).unwrap() == one, "{}", at.len());
            }
        }
        assert!(at_once(&top.join("a folder.d/none").to_string_lossy(), true).is_none());
        assert!(at_once(&deep.join("there.png").to_string_lossy(), true).is_none());
        std::fs::remove_dir_all(top).unwrap();
    }

    #[test]
    fn a_folder_that_is_not_there_says_so() {
        assert!(list(r"C:\no such folder of meniscus", false).is_err());
        assert!(list(r"C:\Windows", false).unwrap().iter().any(|r| r.dir && r.name().eq_ignore_ascii_case("System32")));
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

//! An archive as a folder: `C:\a.zip\letters\one.txt` is a place like any other. ZIP is read and
//! changed by our own code; the other kinds are read with the library Windows itself brings along
//! for them (libarchive, the one behind its `tar.exe`), so none of it is carried around here.

use super::*;
use std::io::Read as _;
use crate::files::folder::Row;
use std::collections::HashSet;
use std::ffi::{CStr, c_char, c_int, c_void};
use std::sync::mpsc::{Receiver, SyncSender, sync_channel};
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
use std::sync::{Arc, LazyLock, Mutex};
use windows::Win32::System::LibraryLoader::{GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW};
use windows_core::{HSTRING, s, w};

/// One thing in an archive, its name as Windows would have it: `letters\one.txt`.
pub struct Item {
    name: String,
    dir: bool,
    size: u64,
    /// As the disk has it.
    date: u64,
}

/// The archive a path leads into, and the way inside it, empty at its top.
pub fn split(path: &str) -> Option<(String, String)> {
    let mut from = 3;
    while let Some(i) = path.get(from..)?.find('\\').map(|i| i + from).or((from < path.len()).then_some(path.len())) {
        let head = &path[..i];
        if known(&crate::files::folder::ending(head)) && Path::new(head).is_file() {
            return Some((head.into(), path[i..].trim_matches('\\').into()));
        }
        from = i + 1;
        if from > path.len() {
            break;
        }
    }
    None
}

/// Only these can be changed from here.
pub fn writable(archive: &str) -> bool {
    crate::files::folder::ending(archive) == "zip"
}

fn ticks(t: SystemTime) -> u64 {
    t.duration_since(SystemTime::UNIX_EPOCH).map_or(0, |d| d.as_nanos() as u64 / 100 + EPOCH)
}

fn plain(name: &str) -> Option<String> {
    below(Path::new(""), name).map(|p| p.to_string_lossy().into_owned())
}

/// The way `name` goes on below `dir`, whichever way its letters are written.
fn after<'a>(name: &'a str, dir: &str) -> Option<&'a str> {
    if dir.is_empty() {
        return Some(name);
    }
    let head = name.get(..dir.len())?;
    let rest = &name[dir.len()..];
    (head.to_lowercase() == dir.to_lowercase() && (rest.is_empty() || rest.starts_with('\\'))).then(|| rest.trim_start_matches('\\'))
}

// ---- the library

type Handle = *mut c_void;

struct Lib {
    new: unsafe extern "C" fn() -> Handle,
    free: unsafe extern "C" fn(Handle) -> c_int,
    filters: unsafe extern "C" fn(Handle) -> c_int,
    formats: unsafe extern "C" fn(Handle) -> c_int,
    raw: unsafe extern "C" fn(Handle) -> c_int,
    open: unsafe extern "C" fn(Handle, *const u16, usize) -> c_int,
    next: unsafe extern "C" fn(Handle, *mut Handle) -> c_int,
    block: unsafe extern "C" fn(Handle, *mut *const u8, *mut usize, *mut i64) -> c_int,
    error: unsafe extern "C" fn(Handle) -> *const c_char,
    name: unsafe extern "C" fn(Handle) -> *const u16,
    bytes: unsafe extern "C" fn(Handle) -> *const c_char,
    size: unsafe extern "C" fn(Handle) -> i64,
    kind: unsafe extern "C" fn(Handle) -> u16,
    time: unsafe extern "C" fn(Handle) -> i64,
    /// How much of the file itself was read so far.
    read: unsafe extern "C" fn(Handle, c_int) -> i64,
}

static LIB: LazyLock<Option<Lib>> = LazyLock::new(|| {
    // SAFETY: Windows' own library from its own folder; every name is of a function of this shape
    // in libarchive's public header.
    unsafe {
        let lib = LoadLibraryExW(w!("archiveint.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32).ok()?;
        macro_rules! get {
            ($name:literal) => {
                std::mem::transmute(GetProcAddress(lib, s!($name))?)
            };
        }
        Some(Lib {
            new: get!("archive_read_new"),
            free: get!("archive_read_free"),
            filters: get!("archive_read_support_filter_all"),
            formats: get!("archive_read_support_format_all"),
            raw: get!("archive_read_support_format_raw"),
            open: get!("archive_read_open_filename_w"),
            next: get!("archive_read_next_header"),
            block: get!("archive_read_data_block"),
            error: get!("archive_error_string"),
            name: get!("archive_entry_pathname_w"),
            bytes: get!("archive_entry_pathname"),
            size: get!("archive_entry_size"),
            kind: get!("archive_entry_filetype"),
            time: get!("archive_entry_mtime"),
            read: get!("archive_filter_bytes"),
        })
    }
});

/// Up to this size a file waits in memory to be made.
const LATER: u64 = 8 << 20;

struct Unwritten {
    to: PathBuf,
    bytes: Vec<u8>,
    date: Option<SystemTime>,
}

fn make(all: Receiver<Unwritten>, zone: Option<&[u8]>) -> Result<()> {
    for one in all {
        let mut f = File::create_new(&one.to)?;
        f.write_all(&one.bytes)?;
        finish(&f, &one.to, one.date, zone)?;
    }
    Ok(())
}

/// Goes through an archive from front to back.
struct Reader {
    lib: &'static Lib,
    at: Handle,
    /// A single packed file has no name inside: it is called like the archive without its ending.
    single: Option<String>,
    /// How large it is; and whether it was said how much comes out of it.
    len: u64,
    sized: bool,
}

impl Reader {
    fn open(path: &Path) -> Result<Self> {
        let lib = LIB.as_ref().ok_or_else(|| wrong("no library"))?;
        let name = path.file_name().unwrap_or_default().to_string_lossy().to_lowercase();
        let single = matches!(crate::files::folder::ending(&name).as_str(), "gz" | "bz2" | "xz" | "zst") && !Path::new(&name).file_stem().is_some_and(|s| s.to_string_lossy().ends_with(".tar"));
        // SAFETY: the handle is ours and given back when this is dropped.
        unsafe {
            let at = (lib.new)();
            if at.is_null() {
                return Err(wrong("no memory"));
            }
            let me = Self { lib, at, single: single.then(|| path.file_stem().unwrap_or_default().to_string_lossy().into_owned()), len: std::fs::metadata(path)?.len(), sized: false };
            (lib.filters)(at);
            (lib.formats)(at);
            if single {
                (lib.raw)(at);
            }
            let wide = HSTRING::from(path);
            me.fine((lib.open)(at, wide.as_ptr(), 1 << 18))?;
            Ok(me)
        }
    }

    /// Its warnings are no failures.
    fn fine(&self, code: c_int) -> Result<()> {
        if code >= -20 {
            return Ok(());
        }
        // SAFETY: a string of the library, copied at once.
        let why = unsafe {
            let p = (self.lib.error)(self.at);
            if p.is_null() { String::new() } else { CStr::from_ptr(p).to_string_lossy().to_lowercase() }
        };
        Err(wrong(if why.contains("encrypt") || why.contains("passphrase") || why.contains("password") { "password" } else { "refused" }))
    }

    /// The next file or folder. Links and devices are passed over.
    fn next(&mut self) -> Result<Option<Item>> {
        loop {
            let mut e: Handle = std::ptr::null_mut();
            // SAFETY: the entry belongs to the library and is only read until the next one.
            unsafe {
                let code = (self.lib.next)(self.at, &mut e);
                if code == 1 {
                    return Ok(None);
                }
                self.fine(code)?;
                let kind = (self.lib.kind)(e) & 0o170_000;
                if !matches!(kind, 0 | 0o040_000 | 0o100_000) {
                    continue;
                }
                let wide = (self.lib.name)(e);
                let raw = if wide.is_null() {
                    let p = (self.lib.bytes)(e);
                    if p.is_null() { String::new() } else { name(CStr::from_ptr(p).to_bytes()) }
                } else {
                    windows_core::PCWSTR(wide).to_string().unwrap_or_default()
                };
                let raw = self.single.clone().filter(|_| raw == "data").unwrap_or(raw);
                // "." is the folder that was packed.
                if raw.trim_matches(['.', '/', '\\']).is_empty() {
                    continue;
                }
                let name = plain(&raw).ok_or_else(|| wrong("leads elsewhere"))?;
                let time = u64::try_from((self.lib.time)(e)).unwrap_or(0);
                return Ok(Some(Item {
                    name,
                    dir: kind == 0o040_000 || raw.ends_with(['/', '\\']),
                    size: (self.lib.size)(e).max(0) as u64,
                    date: if time == 0 { 0 } else { time * 10_000_000 + EPOCH },
                }));
            }
        }
    }

    /// What the last item holds: a small file is gathered and handed to `later`, so the next one is
    /// unpacked while it is made; a large one is written as it comes.
    fn save(&mut self, to: PathBuf, date: u64, zone: Option<&[u8]>, later: &SyncSender<Unwritten>) -> Result<()> {
        let date = (date > EPOCH).then(|| SystemTime::UNIX_EPOCH + Duration::from_nanos((date - EPOCH) * 100));
        let (mut bytes, mut out) = (Vec::new(), None::<File>);
        let mut end = 0;
        loop {
            let (mut p, mut n, mut at) = (std::ptr::null(), 0, 0);
            // SAFETY: the block stays valid until the next call.
            let block = unsafe {
                let code = (self.lib.block)(self.at, &mut p, &mut n, &mut at);
                if code == 1 {
                    break;
                }
                self.fine(code)?;
                if n == 0 || p.is_null() { &[] } else { std::slice::from_raw_parts(p, n) }
            };
            let at = u64::try_from(at).map_err(|_| wrong("damaged"))?;
            if out.is_none() && at.saturating_add(n as u64) <= LATER {
                // Holes stay holes, here as zeros.
                bytes.resize(at as usize, 0);
                bytes.extend_from_slice(block);
            } else {
                let out = match &mut out {
                    Some(f) => f,
                    None => {
                        let f = out.insert(File::create_new(&to)?);
                        f.write_all(&bytes)?;
                        end = bytes.len() as u64;
                        f
                    }
                };
                // Holes stay holes.
                if at != end {
                    out.seek(SeekFrom::Start(at))?;
                }
                out.write_all(block)?;
            }
            if self.sized {
                job::did(block.len() as u64)?;
            } else {
                job::did(0)?;
                // SAFETY: a plain query of our handle.
                let read = unsafe { (self.lib.read)(self.at, -1) };
                job::at(read.max(0) as u64, self.len);
            }
            end = at + block.len() as u64;
        }
        match out {
            Some(f) => finish(&f, &to, date, zone)?,
            // It says why it stopped itself.
            None => later.send(Unwritten { to, bytes, date }).map_err(|_| wrong("refused"))?,
        }
        Ok(())
    }
}

impl Drop for Reader {
    fn drop(&mut self) {
        // SAFETY: made in `open`, used by nobody else.
        unsafe { (self.lib.free)(self.at) };
    }
}

// ---- looking in

/// The archive read last, with its time and size: going from folder to folder in it reads it once.
type Read = (String, u64, u64, Arc<Vec<Item>>);
static LAST: Mutex<Option<Read>> = Mutex::new(None);

fn all(archive: &str) -> Result<Arc<Vec<Item>>> {
    let m = std::fs::metadata(archive)?;
    let (time, len) = (m.modified().map_or(0, ticks), m.len());
    if let Ok(last) = LAST.lock()
        && let Some((path, t, l, items)) = last.as_ref()
        && (path.as_str(), *t, *l) == (archive, time, len)
    {
        return Ok(items.clone());
    }
    let mut items = Vec::new();
    if writable(archive) {
        for e in read(Path::new(archive))? {
            // One name that leads elsewhere is not shown; nothing of it is written either.
            if let Some(name) = plain(&e.name) {
                items.push(Item { name, dir: e.dir, size: e.size, date: undos(e.when.0, e.when.1).map_or(0, ticks) });
            }
        }
    } else {
        let mut r = Reader::open(Path::new(archive))?;
        while let Some(i) = r.next()? {
            items.push(i);
        }
    }
    let items = Arc::new(items);
    if let Ok(mut last) = LAST.lock() {
        *last = Some((archive.into(), time, len, items.clone()));
    }
    Ok(items)
}

pub fn why(e: &Error) -> &'static str {
    match e.to_string().as_str() {
        "password" => "This archive has a password.",
        "leads elsewhere" => "This archive wants to write outside of its folder.",
        _ => "This archive could not be read.",
    }
}

/// What lies in `dir` of the archive. Folders nobody wrote down are there too.
pub fn list(archive: &str, dir: &str) -> std::result::Result<Vec<Row>, String> {
    let items = all(archive).map_err(|e| why(&e).to_string())?;
    let mut rows: Vec<Row> = Vec::new();
    let mut had = std::collections::HashMap::new();
    let mut there = dir.is_empty();
    for i in items.iter() {
        let Some(rest) = after(&i.name, dir) else { continue };
        there = true;
        if rest.is_empty() {
            continue;
        }
        let (name, deep) = rest.split_once('\\').map_or((rest, false), |(n, _)| (n, true));
        let is_dir = deep || i.dir;
        if let Some(&n) = had.get(&name.to_lowercase()) {
            let row: &mut Row = &mut rows[n];
            // The folder's own entry knows its date.
            if !deep && i.dir {
                row.date = i.date;
            }
            continue;
        }
        had.insert(name.to_lowercase(), rows.len());
        let path = format!("{archive}\\{}{}{name}", dir, if dir.is_empty() { "" } else { "\\" });
        rows.push(Row { name: name.into(), path, dir: is_dir, size: if is_dir { crate::files::sizes::NONE } else { i.size }, date: if deep { 0 } else { i.date }, ext: if is_dir { String::new() } else { crate::files::folder::ending(name) } });
    }
    if there { Ok(rows) } else { Err("This folder is not in the archive anymore.".into()) }
}

/// Everything below `dir` whose name has `words` in it.
pub fn search(archive: &str, dir: &str, words: &str) -> Vec<Row> {
    let Ok(items) = all(archive) else { return Vec::new() };
    let of = |i: &Item| {
        let name = i.name.rsplit('\\').next().unwrap_or_default().to_string();
        let fits = after(&i.name, dir).is_some_and(|r| !r.is_empty()) && name.to_lowercase().contains(words);
        fits.then(|| Row { path: format!("{archive}\\{}", i.name), dir: i.dir, size: if i.dir { crate::files::sizes::NONE } else { i.size }, date: i.date, ext: if i.dir { String::new() } else { crate::files::folder::ending(&name) }, name })
    };
    items.iter().filter_map(of).collect()
}

// ---- taking out

/// Where things lie that were opened or dragged out of an archive.
fn desk() -> PathBuf {
    std::env::temp_dir().join("Meniscus")
}

fn fresh() -> Result<PathBuf> {
    static N: AtomicU32 = AtomicU32::new(0);
    std::fs::create_dir_all(desk())?;
    // Windows gives a process number again: one that had it before may have left things there.
    let to = loop {
        let to = desk().join(format!("{}-{}", std::process::id(), N.fetch_add(1, Relaxed)));
        match std::fs::create_dir(&to) {
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
            made => break made.map(|()| to)?,
        }
    };
    Ok(to)
}

/// Clears away what was taken out more than a week ago.
pub fn tidy() {
    for e in std::fs::read_dir(desk()).into_iter().flatten().flatten() {
        let old = e.metadata().and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok()).is_some_and(|d| d.as_secs() > 7 * 86_400);
        if old && e.file_type().is_ok_and(|t| t.is_dir()) {
            let _ = std::fs::remove_dir_all(e.path());
        }
    }
}

/// Writes every item `place` has a place for. Says how many files there were.
fn write(archive: &Path, place: &dyn Fn(&str) -> Option<PathBuf>) -> Result<usize> {
    let mut n = 0;
    let zone = zone_of(archive);
    let zone = zone.as_deref();
    let mut made = HashSet::new();
    let mut folder = |p: Option<&Path>| match p {
        Some(p) if !made.contains(p) => std::fs::create_dir_all(p).map(|()| _ = made.insert(p.to_path_buf())),
        _ => Ok(()),
    };
    if writable(&archive.to_string_lossy()) {
        let mut f = File::open(archive)?;
        let list = read(archive)?;
        let mut bench = Bench::new();
        job::more(list.iter().filter(|e| plain(&e.name).and_then(|n| place(&n)).is_some()).map(|e| e.size).sum());
        for e in list {
            let Some(to) = plain(&e.name).and_then(|n| place(&n)) else { continue };
            if e.dir {
                folder(Some(&to))?;
            } else {
                folder(to.parent())?;
                let made = take(&mut f, &e, &to, &mut bench)?;
                finish(&made, &to, undos(e.when.0, e.when.1), zone)?;
            }
            n += 1;
        }
    } else {
        let mut r = Reader::open(archive)?;
        // These say at their front what they hold; the others would have to be unpacked for it.
        if job::current().is_some() && matches!(crate::files::folder::ending(&archive.to_string_lossy()).as_str(), "7z" | "rar" | "cab") {
            job::more(all(&archive.to_string_lossy())?.iter().filter(|i| place(&i.name).is_some()).map(|i| i.size).sum());
            r.sized = true;
        }
        std::thread::scope(|s| {
            let (later, unwritten) = sync_channel(8);
            let maker = s.spawn(move || make(unwritten, zone));
            let read = (|| {
                while let Some(i) = r.next()? {
                    let Some(to) = place(&i.name) else { continue };
                    if i.dir {
                        folder(Some(&to))?;
                    } else {
                        folder(to.parent())?;
                        r.save(to, i.date, zone, &later)?;
                    }
                    n += 1;
                }
                Ok::<_, Error>(())
            })();
            drop(later);
            maker.join().map_err(|_| wrong("refused"))?.and(read)
        })?;
    }
    Ok(n)
}

/// All of an archive that is no ZIP into `to`.
pub fn whole(archive: &Path, to: &Path) -> Result<()> {
    write(archive, &|name| Some(to.join(name))).map(drop)
}

/// Real files for things in an archive, in a folder made for them; what is real already stays.
pub fn out(paths: &[String]) -> Result<Vec<String>> {
    let Some((archive, _)) = paths.iter().find_map(|p| split(p).filter(|s| !s.1.is_empty())) else { return Ok(paths.to_vec()) };
    into(paths, archive, &fresh()?)
}

/// A file of an archive lent out for a look: it is gone again when this is.
pub struct Lent {
    dir: PathBuf,
    pub path: String,
}

impl Drop for Lent {
    fn drop(&mut self) {
        // Our own folder, made for it.
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// Lends a file, if it is quick to get: a ZIP gives any of its files at once, the other kinds have to
/// be gone through from their start.
pub fn lend(path: &str) -> Option<Lent> {
    const LARGE: u64 = 64 << 20;
    let (archive, name) = split(path).filter(|s| !s.1.is_empty())?;
    if !writable(&archive) && std::fs::metadata(&archive).ok()?.len() > LARGE / 2 {
        return None;
    }
    all(&archive).ok()?.iter().find(|i| i.name == name && !i.dir && i.size <= LARGE)?;
    let mut lent = Lent { dir: fresh().ok()?, path: String::new() };
    lent.path = into(&[path.to_string()], archive, &lent.dir).ok()?.pop()?;
    Some(lent)
}

/// The same into a new folder beside the archive, which is what it gives.
pub fn beside(paths: &[String]) -> Result<PathBuf> {
    let (archive, _) = paths.first().and_then(|p| split(p)).ok_or_else(|| wrong("nothing"))?;
    let from = Path::new(&archive);
    let to = free(from.parent().ok_or_else(|| wrong("a drive"))?, &stem(from), "");
    std::fs::create_dir(&to)?;
    if let Err(e) = into(paths, archive, &to) {
        // Our own folder, made just now.
        let _ = std::fs::remove_dir_all(&to);
        return Err(e);
    }
    Ok(to)
}

/// An empty file of a kind, or a folder: Windows shows icons only for what is there.
pub fn like(row: &Row) -> Option<String> {
    let dir = desk().join("kinds");
    if row.dir {
        return std::fs::create_dir_all(&dir).ok().map(|()| dir.to_string_lossy().into_owned());
    }
    let file = dir.join(if row.ext.is_empty() { "file".into() } else { format!("file.{}", row.ext) });
    if !file.exists() {
        std::fs::create_dir_all(&dir).and_then(|()| File::create(&file)).ok()?;
    }
    Some(file.to_string_lossy().into_owned())
}

/// These, all out of one archive, into `to`.
pub fn some(paths: &[String], to: &Path) -> Result<()> {
    let (archive, _) = paths.first().and_then(|p| split(p)).ok_or_else(|| wrong("nothing"))?;
    into(paths, archive, to).map(drop)
}

fn into(paths: &[String], archive: String, to: &Path) -> Result<Vec<String>> {
    let picked: Vec<String> = paths.iter().filter_map(|p| split(p)).filter(|s| s.0 == archive && !s.1.is_empty()).map(|s| s.1).collect();
    let last = |p: &str| p.rsplit('\\').next().unwrap_or_default().to_string();
    let n = write(Path::new(&archive), &|name| {
        let (p, rest) = picked.iter().find_map(|p| Some((p, after(name, p)?)))?;
        Some(if rest.is_empty() { to.join(last(p)) } else { to.join(last(p)).join(rest) })
    });
    if n? == 0 {
        return Err(wrong("nothing"));
    }
    Ok(picked.iter().map(|p| to.join(last(p)).to_string_lossy().into_owned()).collect())
}

// ---- changing one

/// What becomes of a ZIP: files that come into `dir` of it, a new folder, and what each of the old
/// ones is called from now on (None: it goes). Returns where the old archive is kept, for Undo.
pub fn change(archive: &str, dir: &str, add: &[String], folder: Option<&str>, keep: &dyn Fn(&str) -> Option<String>) -> Result<String> {
    if !writable(archive) {
        return Err(wrong("not to be changed"));
    }
    let from = Path::new(archive);
    let list = read(from)?;
    let new = free(from.parent().ok_or_else(|| wrong("a drive"))?, &format!("{}.new", stem(from)), ".tmp");
    let within = |name: &str| if dir.is_empty() { name.to_string() } else { format!("{}/{name}", dir.replace('\\', "/")) };
    let made = (|| {
        let mut f = File::open(from)?;
        let mut w = Writer { out: BufWriter::with_capacity(1 << 17, File::create_new(&new)?), list: Vec::new() };
        let mut items = Vec::new();
        for p in add.iter().map(Path::new) {
            gather(p.into(), within(&p.file_name().unwrap_or_default().to_string_lossy()), &mut items)?;
        }
        job::more(list.iter().map(|e| e.packed).sum());
        fill(&mut w, &items)?;
        if let Some(name) = folder {
            let e = Entry { name: within(name) + "/", how: 0, crc: 0, packed: 0, size: 0, at: w.out.stream_position()?, when: dos(SystemTime::now()), dir: true };
            w.local(&e)?;
            w.list.push(e);
        }
        // A new one takes the place of an old one of that name.
        let had: std::collections::HashSet<String> = w.list.iter().filter_map(|e| plain(&e.name)).map(|n| n.to_lowercase()).collect();
        for mut e in list {
            let Some(name) = plain(&e.name).and_then(|n| keep(&n)) else { continue };
            if had.contains(&name.to_lowercase()) {
                continue;
            }
            // Its contents go over as they are, still packed.
            f.seek(SeekFrom::Start(e.at))?;
            let mut head = [0; 30];
            f.read_exact(&mut head)?;
            if at32(&head, 0)? != LOCAL {
                return Err(wrong("cut off"));
            }
            f.seek(SeekFrom::Current(i64::from(at16(&head, 26)?) + i64::from(at16(&head, 28)?)))?;
            e.name = name.replace('\\', "/") + if e.dir { "/" } else { "" };
            e.at = w.out.stream_position()?;
            w.local(&e)?;
            if std::io::copy(&mut Counted((&mut f).take(e.packed)), &mut w.out)? != e.packed {
                return Err(wrong("cut off"));
            }
            w.list.push(e);
        }
        w.finish()
    })();
    let swap = || -> Result<String> {
        if let Ok(zone) = std::fs::read(format!("{archive}:Zone.Identifier")) {
            let _ = std::fs::write(format!("{}:Zone.Identifier", new.display()), zone);
        }
        let old = fresh()?.join(from.file_name().unwrap_or_default());
        // On another drive it is copied there first.
        if std::fs::rename(from, &old).is_err() {
            std::fs::copy(from, &old)?;
        }
        std::fs::rename(&new, from).inspect_err(|_| {
            if !from.exists() {
                let _ = std::fs::rename(&old, from);
            }
        })?;
        Ok(old.to_string_lossy().into_owned())
    };
    let done = made.and_then(|()| swap());
    if done.is_err() {
        let _ = std::fs::remove_file(&new);
    }
    done
}

/// Without these.
pub fn without(gone: &[String]) -> impl Fn(&str) -> Option<String> + '_ {
    move |name| gone.iter().all(|g| after(name, g).is_none()).then(|| name.to_string())
}

/// With `old` called `new`, in the folder it is in.
pub fn renamed<'a>(old: &'a str, new: &'a str) -> impl Fn(&str) -> Option<String> + 'a {
    move |name| {
        let Some(rest) = after(name, old) else { return Some(name.to_string()) };
        let mut to = old.rsplit_once('\\').map_or(String::new(), |(d, _)| format!("{d}\\"));
        to.push_str(new);
        if !rest.is_empty() {
            to.push('\\');
            to.push_str(rest);
        }
        Some(to)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn play(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("meniscus-inside-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(d.join("things/deep")).unwrap();
        std::fs::write(d.join("things/one.txt"), "one").unwrap();
        std::fs::write(d.join("things/deep/zw\u{f6}lf.txt"), "twelve ".repeat(5000)).unwrap();
        d
    }

    fn names(rows: &[Row]) -> Vec<String> {
        let mut v: Vec<String> = rows.iter().map(|r| r.name.clone()).collect();
        v.sort();
        v
    }

    #[test]
    fn a_zip_is_a_folder() {
        let d = play("zip");
        let zip = pack(&[d.join("things").to_string_lossy().into_owned()]).unwrap().to_string_lossy().into_owned();
        let split_ = |p: &str| split(&format!("{zip}{p}")).unwrap();
        assert_eq!(split_(""), (zip.clone(), String::new()));
        assert_eq!(split_("\\things\\deep"), (zip.clone(), "things\\deep".into()));
        assert!(split(&d.to_string_lossy()).is_none());
        assert_eq!(names(&list(&zip, "").unwrap()), ["things"]);
        assert_eq!(names(&list(&zip, "Things").unwrap()), ["deep", "one.txt"]);
        assert!(list(&zip, "nowhere").is_err());
        assert_eq!(names(&search(&zip, "", "lf")), ["zw\u{f6}lf.txt"]);

        let lent = lend(&format!("{zip}\\things\\one.txt")).unwrap();
        let (at, dir) = (lent.path.clone(), lent.dir.clone());
        assert_eq!(std::fs::read_to_string(&at).unwrap(), "one");
        drop(lent);
        assert!(!dir.exists());
        assert!(lend(&format!("{zip}\\things\\deep")).is_none() && lend(&format!("{zip}\\nothing")).is_none() && lend(&zip).is_none());

        let got = out(&[format!("{zip}\\things\\deep")]).unwrap();
        assert_eq!(std::fs::read_to_string(Path::new(&got[0]).join("zw\u{f6}lf.txt")).unwrap().len(), 35_000);

        // In, away, and another name.
        std::fs::write(d.join("new.txt"), "new").unwrap();
        change(&zip, "things", &[d.join("new.txt").to_string_lossy().into_owned()], Some("empty"), &|n| Some(n.into())).unwrap();
        assert_eq!(names(&list(&zip, "things").unwrap()), ["deep", "empty", "new.txt", "one.txt"]);
        change(&zip, "", &[], None, &without(&["things\\one.txt".into(), "things\\empty".into()])).unwrap();
        let old = change(&zip, "", &[], None, &renamed("things\\deep", "low")).unwrap();
        assert!(Path::new(&old).exists());
        assert_eq!(names(&list(&zip, "things").unwrap()), ["low", "new.txt"]);
        let got = out(&[format!("{zip}\\things\\low\\zw\u{f6}lf.txt"), format!("{zip}\\things\\new.txt")]).unwrap();
        assert_eq!(std::fs::read_to_string(&got[0]).unwrap().len(), 35_000);
        assert_eq!(std::fs::read_to_string(&got[1]).unwrap(), "new");
        // Windows' own archiver reads what came of it.
        let tar = std::process::Command::new(r"C:\Windows\System32\tar.exe").arg("-tf").arg(&zip).output().unwrap();
        assert!(tar.status.success(), "{}", String::from_utf8_lossy(&tar.stderr));
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn other_kinds_are_folders_too() {
        let d = play("other");
        for (file, flags) in [("a.7z", ["-c", "--format=7zip", "-f"].as_slice()), ("a.tar.gz", &["-czf"]), ("a.tar", &["-cf"]), ("a.tar.xz", &["-cJf"])] {
            let to = d.join(file);
            let made = std::process::Command::new(r"C:\Windows\System32\tar.exe").args(flags).arg(&to).arg("-C").arg(&d).arg("things").output().unwrap();
            assert!(made.status.success(), "{file}: {}", String::from_utf8_lossy(&made.stderr));
            let a = to.to_string_lossy().into_owned();
            assert_eq!(names(&list(&a, "things").unwrap()), ["deep", "one.txt"], "{file}");
            let got = out(&[format!("{a}\\things\\deep"), format!("{a}\\things\\one.txt")]).unwrap();
            assert_eq!(std::fs::read_dir(&got[0]).unwrap().count(), 1, "{file}");
            assert_eq!(std::fs::read_to_string(&got[1]).unwrap(), "one", "{file}");
            // All of it unpacked, it says how far it is.
            let (send, _got) = std::sync::mpsc::channel();
            let job = Job::start(file.into(), &crate::files::folder::Post { to: 0, send });
            let to = job::within(Some(job.0.clone()), || unpack(&a)).unwrap();
            assert!(to.join("things").join("one.txt").exists(), "{file}");
            let (done, of) = job.0.bytes();
            assert!(done > 0 && done <= of && (file != "a.7z" || done == of), "{file}: {done} of {of}");
        }
        // The scanner of the PC may still hold one of them for a moment.
        let _ = std::fs::remove_dir_all(d);
    }
}

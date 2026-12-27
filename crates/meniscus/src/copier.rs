//! Our own copying, and moving between drives: several files at once where the drives can take it,
//! each by `CopyFileExW`, which keeps attributes, times and other streams and clones blocks where
//! the drive can. Nothing is written over unless that was asked for, and then only by a whole copy
//! that lies beside the old one already. What this is not sure of stays with Windows (`takes`).

use crate::fileops::{Way, why};
use crate::job::Job;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::ffi::{OsString, c_void};
use std::fs::{self, File, FileTimes, Metadata};
use std::io::{Error, ErrorKind, Result};
use std::os::windows::fs::{FileTimesExt, MetadataExt, OpenOptionsExt};
use std::os::windows::io::AsRawHandle;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering::{AcqRel, Relaxed}};
use std::sync::{Arc, Condvar, Mutex};
use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::Storage::FileSystem::*;
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::System::IO::DeviceIoControl;
use windows::Win32::UI::Shell::{FOLDERID_Desktop, FOLDERID_Documents, FOLDERID_Downloads, FOLDERID_Music, FOLDERID_Pictures, FOLDERID_Videos, KF_FLAG_DONT_VERIFY, SHGetKnownFolderPath};
use windows_core::{HRESULT, HSTRING};

/// Not for copying by ourselves: it is asked whether it goes on.
const CANCEL: u32 = 1;
const READONLY: u32 = 1;
const BACKUP_SEMANTICS: u32 = 0x0200_0000;

#[derive(Clone)]
struct One {
    from: PathBuf,
    to: PathBuf,
    size: u64,
    /// The user said this may be written over.
    replace: bool,
    /// By its name alone, on the same drive.
    rename: bool,
    /// The copy of a move is made, only the source is still there.
    copied: bool,
}

/// What is to be done, and after a failure what is left of it.
#[derive(Clone, Default)]
pub struct Plan {
    cut: bool,
    /// Folders to be made, each before those in it: from where, to where.
    dirs: Vec<(PathBuf, PathBuf, FileTimes)>,
    files: Vec<One>,
    /// Things that came to a name that was free: where they were and are, for Undo.
    fresh: Vec<(PathBuf, PathBuf)>,
}

#[derive(Default)]
pub struct Done {
    /// What was moved and can be moved back.
    pub moved: Vec<(String, String)>,
    /// What a copy made where nothing was before.
    pub copied: Vec<String>,
    /// What could not be done, in our words.
    pub wrong: Vec<String>,
    /// The part that can be tried once more.
    pub again: Option<Plan>,
}

impl Done {
    /// The first thing that went wrong, and how many more did.
    pub fn words(&self) -> Option<String> {
        let first = self.wrong.first()?;
        Some(match self.wrong.len() {
            1 => first.clone(),
            n => format!("{first} And {} more.", n - 1),
        })
    }
}

/// The path in the form that may be longer than 260 letters.
fn long(p: &Path) -> HSTRING {
    // In that form nothing is tidied up, not even a slash the wrong way round.
    let s = p.to_string_lossy().replace('/', "\\");
    HSTRING::from(if s.starts_with(r"\\") { s } else { format!(r"\\?\{s}") })
}

fn named(p: &Path) -> String {
    p.file_name().unwrap_or(p.as_os_str()).to_string_lossy().into_owned()
}

fn win(e: windows_core::Error) -> Error {
    Error::from_raw_os_error(e.code().0 & 0xFFFF)
}

fn said(e: &Error, p: &Path) -> String {
    match e.raw_os_error() {
        Some(n) => why(HRESULT::from_win32(n as u32), &named(p)),
        // Words of our own.
        None => format!("\u{201c}{}\u{201d} {e}.", named(p)),
    }
}

fn own(words: &str) -> Error {
    Error::other(words.to_string())
}

/// The letter of `X:\...`, the only kind of path taken here.
fn letter(p: &str) -> Option<char> {
    let mut c = p.chars();
    let l = c.next().filter(char::is_ascii_alphabetic)?;
    (c.next() == Some(':') && c.next() == Some('\\')).then(|| l.to_ascii_uppercase())
}

fn drive_type(l: char) -> u32 {
    // SAFETY: a string that outlives the call.
    unsafe { GetDriveTypeW(&HSTRING::from(format!("{l}:\\"))) }
}

/// Where the volume that holds `p` begins.
fn volume(p: &Path) -> Option<String> {
    let mut out = [0u16; 512];
    // SAFETY: a path and a buffer of the length that is said.
    unsafe { GetVolumePathNameW(&long(p), &mut out).ok()? };
    let n = out.iter().position(|c| *c == 0)?;
    Some(String::from_utf16_lossy(&out[..n]).to_lowercase())
}

/// Whether the volume keeps more than one stream in a file.
fn keeps_streams(p: &Path) -> bool {
    let Some(root) = volume(p) else { return false };
    let mut flags = 0u32;
    // SAFETY: a root path and a number to be written.
    let known = unsafe { GetVolumeInformationW(&HSTRING::from(root), None, None, None, Some(&mut flags), None) };
    known.is_ok() && flags & 0x0004_0000 != 0
}

/// Whether moving a head costs the drive time. None where it does not say.
fn seeks(l: char) -> Option<bool> {
    // SAFETY: a handle that is closed here; buffers of the sizes that are said.
    unsafe {
        let drive = HSTRING::from(format!(r"\\.\{l}:"));
        let h: HANDLE = CreateFileW(&drive, 0, FILE_SHARE_READ | FILE_SHARE_WRITE, None, OPEN_EXISTING, FILE_FLAGS_AND_ATTRIBUTES(0), None).ok()?;
        // The property "seek penalty", asked in the standard way.
        let query = [7u32, 0, 0];
        let mut answer = [0u32; 3];
        let mut got = 0;
        let asked = DeviceIoControl(h, 0x002D_1400, Some(query.as_ptr().cast()), 12, Some(answer.as_mut_ptr().cast()), 12, Some(&mut got), None);
        let _ = CloseHandle(h);
        asked.ok()?;
        (got >= 9).then_some(answer[2] & 0xFF != 0)
    }
}

/// How many files at once: many where every drive says that it does not seek.
fn threads(drives: &[char]) -> usize {
    let quick = drives.iter().all(|l| drive_type(*l) != 2 && seeks(*l) == Some(false));
    if quick { 8 } else { 2 }
}

/// The same for the drive that `p` lies on.
pub fn at_once(p: &Path) -> usize {
    letter(&p.to_string_lossy()).map_or(2, |l| threads(&[l]))
}

/// Folders of Windows and of programs ask for an administrator, which Windows does.
fn guarded(p: &str) -> bool {
    let p = p.to_lowercase();
    ["SystemRoot", "ProgramFiles", "ProgramFiles(x86)", "ProgramData"].iter().filter_map(|v| std::env::var(v).ok()).any(|top| {
        let top = top.to_lowercase();
        p == top || p.starts_with(&format!("{top}\\"))
    })
}

fn ours(p: &str) -> bool {
    letter(p).is_some_and(|l| matches!(drive_type(l), 2 | 3 | 6)) && !p.to_lowercase().contains("\\$recycle.bin") && !p[2..].contains(':') && !guarded(p)
}

/// Whether this is something to do ourselves. All else is for Windows.
pub fn takes(files: &[String], into: &str, cut: bool) -> bool {
    let into_path = Path::new(into);
    let plain = |f: &String| ours(f) && Path::new(f).file_name().is_some() && fs::symlink_metadata(f).is_ok_and(|m| !m.file_type().is_symlink());
    if !ours(into) || !into_path.is_dir() || !files.iter().all(plain) {
        return false;
    }
    // A move to a drive that drops streams is Windows' to ask about.
    let apart = |f: &String| volume(Path::new(f)) != volume(into_path);
    if cut && files.iter().any(apart) && !keeps_streams(into_path) {
        return false;
    }
    // Where we may not write, Windows asks for the right to.
    // FILE_ADD_FILE and FILE_ADD_SUBDIRECTORY: asked for, nothing is made.
    File::options().access_mode(0x6).custom_flags(BACKUP_SEMANTICS).open(into_path).is_ok()
}

fn serial() -> usize {
    static N: AtomicUsize = AtomicUsize::new(0);
    N.fetch_add(1, Relaxed)
}

fn exists(p: &Path) -> bool {
    fs::symlink_metadata(p).is_ok()
}

/// `name (2).ext` and so on: the first that nothing has and nothing is about to get.
fn free(dir: &Path, from: &Path, folder: bool, claimed: &HashSet<String>) -> PathBuf {
    let whole = named(from);
    let (stem, ending) = match whole.rfind('.') {
        Some(i) if i > 0 && !folder => whole.split_at(i),
        _ => (whole.as_str(), ""),
    };
    let taken = |p: &PathBuf| exists(p) || claimed.contains(&named(p).to_lowercase());
    let numbered = (2..).map(|n| dir.join(format!("{stem} ({n}){ending}")));
    std::iter::once(dir.join(&whole)).chain(numbered).find(|p| !taken(p)).unwrap_or_default()
}

/// What lies in a folder, and the dates of the folder itself.
struct Inside {
    times: FileTimes,
    all: Result<Vec<(OsString, Metadata)>>,
}

impl Inside {
    /// `meta`: what the folder above says of it, where the folder itself cannot be asked. What a folder says of those in it may
    /// be old: NTFS brings it up to date some time later. Before the first is taken out of it, which changes them.
    fn of(folder: &Path, meta: &Metadata) -> Self {
        let times = times_of(&fs::symlink_metadata(folder).unwrap_or_else(|_| meta.clone()));
        let all = fs::read_dir(folder).and_then(|d| d.map(|e| e.and_then(|e| Ok((e.file_name(), e.metadata()?)))).collect());
        Self { times, all }
    }

    /// The folders in it. A link is none.
    fn folders(&self) -> impl Iterator<Item = &(OsString, Metadata)> {
        self.all.iter().flatten().filter(|(_, m)| m.is_dir() && !m.file_type().is_symlink())
    }
}

/// Reads a folder and all below it, several at once as soon as there are enough of them, wherever in it they lie.
fn look(top: &Path, meta: &Metadata, at_once: usize) -> HashMap<PathBuf, Inside> {
    const ENOUGH: usize = 12;
    let (mut seen, mut open) = (HashMap::new(), vec![(top.to_path_buf(), meta.clone())]);
    let below = |at: &Path, i: &Inside| i.folders().map(|(name, m)| (at.join(name), m.clone())).collect::<Vec<_>>();
    while let Some((at, meta)) = open.pop() {
        let inside = Inside::of(&at, &meta);
        open.extend(below(&at, &inside));
        seen.insert(at, inside);
        if open.len() >= ENOUGH && at_once > 2 {
            break;
        }
    }
    if open.is_empty() {
        return seen;
    }
    // Those to be read, and how many are being read, which may bring more.
    let (shelf, more) = (Mutex::new((open, 0usize)), Condvar::new());
    let work = || {
        let mut mine = Vec::new();
        let mut s = shelf.lock().unwrap_or_else(|e| e.into_inner());
        loop {
            s = more.wait_while(s, |s| s.0.is_empty() && s.1 > 0).unwrap_or_else(|e| e.into_inner());
            let Some((at, meta)) = s.0.pop() else { return mine };
            s.1 += 1;
            drop(s);
            let inside = Inside::of(&at, &meta);
            let next = below(&at, &inside);
            mine.push((at, inside));
            s = shelf.lock().unwrap_or_else(|e| e.into_inner());
            s.0.extend(next);
            s.1 -= 1;
            more.notify_all();
        }
    };
    std::thread::scope(|scope| {
        let others: Vec<_> = (1..at_once).map(|_| scope.spawn(work)).collect();
        seen.extend(work());
        for w in others {
            seen.extend(w.join().unwrap());
        }
    });
    seen
}

struct Planner {
    plan: Plan,
    wrong: Vec<String>,
    /// Folders that were read before their turn.
    seen: HashMap<PathBuf, Inside>,
}

impl Planner {
    /// One thing and all below it. Links are left where they are: following one can go in circles.
    /// `new`: the folder it goes to is not there yet, so nothing can be in the way.
    fn walk(&mut self, from: PathBuf, to: PathBuf, meta: &Metadata, new: bool, replace: bool, rename: bool) {
        if meta.file_type().is_symlink() {
            self.wrong.push(format!("\u{201c}{}\u{201d} is a link and was left out.", named(&from)));
            return;
        }
        let there = if new { None } else { fs::symlink_metadata(&to).ok() };
        if let Some(t) = &there
            && (t.is_dir() != meta.is_dir() || meta.is_dir() && t.file_type().is_symlink())
        {
            self.wrong.push(format!("\u{201c}{}\u{201d} could not replace what has its name.", named(&from)));
            return;
        }
        // A whole folder goes by its name where nothing is in the way.
        if !meta.is_dir() || rename && there.is_none() {
            self.plan.files.push(One { size: meta.len(), from, to, replace, rename, copied: false });
            return;
        }
        let inside = self.seen.remove(&from).unwrap_or_else(|| Inside::of(&from, meta));
        self.plan.dirs.push((from.clone(), to.clone(), inside.times));
        match inside.all {
            Ok(all) => {
                for (name, meta) in all {
                    self.walk(from.join(&name), to.join(&name), &meta, there.is_none(), replace, rename);
                }
            }
            Err(e) => self.wrong.push(said(&e, &from)),
        }
    }
}

/// Looks at everything before anything is done. `apart`: as if the two were on different drives.
fn plan(files: &[String], into: &str, cut: bool, way: Way, apart: bool) -> std::result::Result<Planner, String> {
    let into = PathBuf::from(into);
    let real = fs::canonicalize(&into).map_err(|e| said(&e, &into))?;
    let at = volume(&into);
    let mut sources = Vec::new();
    for f in files.iter().map(PathBuf::from) {
        let meta = fs::symlink_metadata(&f).map_err(|e| said(&e, &f))?;
        let parent = f.parent().and_then(|p| fs::canonicalize(p).ok()).ok_or_else(|| why(HRESULT(0), &named(&f)))?;
        let true_place = parent.join(f.file_name().unwrap_or_default());
        if meta.is_dir() && !meta.file_type().is_symlink() && real.starts_with(&true_place) {
            return Err(format!("\u{201c}{}\u{201d} cannot be put into itself.", named(&f)));
        }
        sources.push((f, true_place, parent == real, meta));
    }
    // What lies in another of them goes with that one.
    let all: Vec<PathBuf> = sources.iter().map(|s| s.1.clone()).collect();
    sources.retain(|s| !all.iter().any(|o| *o != s.1 && s.1.starts_with(o)));

    let mut p = Planner { plan: Plan { cut, ..Default::default() }, wrong: Vec::new(), seen: HashMap::new() };
    let mut claimed = HashSet::new();
    for (from, true_place, here, meta) in &sources {
        if *here && cut {
            continue;
        }
        let name = from.file_name().unwrap_or_default();
        let mut to = into.join(name);
        let twice = claimed.contains(&named(from).to_lowercase());
        let taken = exists(&to);
        if taken && way == Way::Skip && !here {
            continue;
        }
        let replace = way == Way::Replace && !here && !twice;
        if !replace && (taken || twice) {
            to = free(&into, from, meta.is_dir(), &claimed);
        }
        // Writing over a folder that one of these lies in could destroy it before it was read.
        if replace && taken && sources.iter().any(|s| s.1.starts_with(real.join(name))) {
            return Err(format!("\u{201c}{}\u{201d} cannot replace the folder it is in.", named(true_place)));
        }
        claimed.insert(named(&to).to_lowercase());
        if !exists(&to) {
            p.plan.fresh.push((from.clone(), to.clone()));
        }
        let rename = cut && !apart && volume(from.parent().unwrap_or(from)) == at;
        // What goes by its name alone need not be looked into.
        if meta.is_dir() && !meta.file_type().is_symlink() && !rename {
            p.seen = look(from, meta, at_once(from));
        }
        p.walk(from.clone(), to, meta, false, replace, rename);
    }
    Ok(p)
}

/// Whether so much more has room there. Yes where the drive does not say.
pub fn fits(need: u64, into: &Path) -> bool {
    let mut free = 0u64;
    // SAFETY: a path and a number to be written.
    let known = unsafe { GetDiskFreeSpaceExW(&long(into), Some(&mut free), None, None) };
    known.is_err() || need <= free
}

fn room(plan: &Plan, into: &Path) -> std::result::Result<(), String> {
    let need: u64 = plan.files.iter().filter(|f| !f.rename).map(|f| f.size).sum();
    // A drive that clones needs no room for a copy of its own files; there the copy says it itself.
    let cloned = || plan.files.first().is_some_and(|f| volume(&f.from) == volume(into) && file_system(into) == "ReFS");
    if !fits(need, into) && !cloned() {
        return Err("There is not enough room for this.".into());
    }
    Ok(())
}

fn file_system(p: &Path) -> String {
    let mut name = [0u16; 32];
    let Some(root) = volume(p) else { return String::new() };
    // SAFETY: a root path and a sized buffer.
    let _ = unsafe { GetVolumeInformationW(&HSTRING::from(root), None, None, None, None, Some(&mut name)) };
    String::from_utf16_lossy(&name).trim_end_matches('\0').to_string()
}

struct Going<'a> {
    job: Option<&'a Job>,
    told: u64,
}

impl Going<'_> {
    /// Waits while paused. False once it was ended.
    fn goes_on(&self) -> bool {
        self.job.is_none_or(Job::goes_on)
    }
}

unsafe extern "system" fn progress(_: i64, done: i64, _: i64, _: i64, _: u32, _: LPPROGRESS_ROUTINE_CALLBACK_REASON, _: HANDLE, _: HANDLE, data: *const c_void) -> COPYPROGRESSROUTINE_PROGRESS {
    // SAFETY: the `Going` of the call that is running on this thread.
    let going = unsafe { &mut *(data as *mut Going) };
    if let Some(job) = going.job {
        job.add((done as u64).saturating_sub(going.told));
        #[cfg(test)]
        if job.hold && done > 0 {
            job.pause(true);
        }
        going.told = done as u64;
    }
    COPYPROGRESSROUTINE_PROGRESS(if going.goes_on() { 0 } else { CANCEL })
}

/// By Windows' own call, small files too: written by ourselves they take twice as long, as each is then looked at anew.
fn copy(from: &Path, to: &Path, going: &mut Going) -> Result<()> {
    // SAFETY: two paths and a `Going` that outlive the call, which calls back on this thread.
    unsafe { CopyFileExW(&long(from), &long(to), Some(progress), Some((going as *mut Going).cast()), None, COPY_FILE_FAIL_IF_EXISTS) }.map_err(win)
}

fn rename(from: &Path, to: &Path, replace: bool) -> Result<()> {
    let flags = if replace { MOVEFILE_REPLACE_EXISTING } else { MOVE_FILE_FLAGS(0) };
    // SAFETY: two paths that outlive the call. Never by copying.
    unsafe { MoveFileExW(&long(from), &long(to), flags) }.map_err(win)
}

fn read_only(p: &Path, on: bool) {
    if let Ok(m) = fs::symlink_metadata(p) {
        let now = m.file_attributes();
        let then = if on { now | READONLY } else { now & !READONLY };
        // SAFETY: a path that outlives the call.
        let _ = unsafe { SetFileAttributesW(&long(p), FILE_FLAGS_AND_ATTRIBUTES(then)) };
    }
}

/// Onto the disk, not only on its way there.
fn flush(p: &Path) -> Result<()> {
    let locked = fs::metadata(p)?.permissions().readonly();
    if locked {
        read_only(p, false);
    }
    let done = File::options().write(true).open(p).and_then(|f| f.sync_all());
    if locked {
        read_only(p, true);
    }
    done
}

/// Takes the source of a move away: only when the copy is whole and it did not change meanwhile.
fn remove_source(one: &One, was: &Metadata) -> Result<()> {
    flush(&one.to)?;
    let now = fs::symlink_metadata(&one.from)?;
    if now.len() != was.len() || now.last_write_time() != was.last_write_time() || fs::symlink_metadata(&one.to)?.len() != now.len() {
        return Err(own("changed while it was moved and was left where it was"));
    }
    if now.permissions().readonly() {
        read_only(&one.from, false);
    }
    fs::remove_file(&one.from).inspect_err(|_| {
        if now.permissions().readonly() {
            read_only(&one.from, true);
        }
    })
}

fn one_file(one: &One, cut: bool, job: Option<&Job>, copied: &mut bool) -> Result<()> {
    let mut going = Going { job, told: 0 };
    if !going.goes_on() {
        return Err(ErrorKind::Interrupted.into());
    }
    if one.copied {
        let was = fs::symlink_metadata(&one.from)?;
        // Still the copy of this very file, or nothing is taken away.
        if fs::symlink_metadata(&one.to)?.last_write_time() != was.last_write_time() {
            return Err(own("changed while it was moved and was left where it was"));
        }
        return remove_source(one, &was);
    }
    // Only what may be written over is looked at: all else says so itself if it is there.
    let old = if one.replace { fs::symlink_metadata(&one.to).ok() } else { None };
    if old.as_ref().is_some_and(|m| m.permissions().readonly()) {
        return Err(Error::from_raw_os_error(5));
    }
    if one.rename {
        return rename(&one.from, &one.to, one.replace);
    }
    let was = if cut { Some(fs::symlink_metadata(&one.from)?) } else { None };
    if old.is_some() {
        // Whole beside the old one first, then in its place in one step.
        let part = one.to.with_file_name(format!(".~copy-{}-{}.part", std::process::id(), serial()));
        let done = copy(&one.from, &part, &mut going).and_then(|()| {
            // A read-only copy can be renamed, and takes its attribute along.
            rename(&part, &one.to, true)
        });
        if done.is_err() && exists(&part) {
            read_only(&part, false);
            let _ = fs::remove_file(&part);
        }
        done?;
    } else {
        copy(&one.from, &one.to, &mut going)?;
    }
    *copied = cut;
    was.map_or(Ok(()), |was| remove_source(one, &was))
}

/// A folder like `from`: its attributes and streams with it.
fn make(from: &Path, to: &Path, new: bool) -> Result<()> {
    if !new && to.is_dir() {
        return Ok(());
    }
    // SAFETY: two paths that outlive the call. `from` is no link.
    if unsafe { CreateDirectoryExW(&long(from), &long(to), None) }.is_ok() { Ok(()) } else { fs::create_dir(to) }
}

fn times_of(m: &Metadata) -> FileTimes {
    let mut times = FileTimes::new();
    if let Ok(t) = m.modified() {
        times = times.set_modified(t);
    }
    if let Ok(t) = m.created() {
        times = times.set_created(t);
    }
    times
}

fn date(to: &Path, times: FileTimes) {
    // FILE_WRITE_ATTRIBUTES.
    if let Ok(f) = File::options().access_mode(0x100).custom_flags(BACKUP_SEMANTICS).open(to) {
        let _ = f.set_times(times);
    }
}

/// Does something with each of these folders, several at once: with none before the folder it lies in is done, or, where `up`,
/// before all that lie in it are. Each is free as soon as that is so: nobody waits for the rest of a level, or for the largest
/// of the folders at the top. `dirs`: each before those in it.
fn by_depth(dirs: &[(PathBuf, PathBuf, FileTimes)], up: bool, at_once: usize, each: &(dyn Fn(usize) + Sync)) {
    // For a few, or on a drive that seeks, one after the other is as quick.
    if at_once <= 2 || dirs.len() < 32 {
        return if up { (0..dirs.len()).rev().for_each(each) } else { (0..dirs.len()).for_each(each) };
    }
    let at: HashMap<&Path, usize> = dirs.iter().enumerate().map(|(i, d)| (d.1.as_path(), i)).collect();
    let over: Vec<Option<usize>> = dirs.iter().map(|d| d.1.parent().and_then(|p| at.get(p).copied())).collect();
    let mut below = vec![Vec::new(); dirs.len()];
    over.iter().enumerate().for_each(|(i, o)| if let Some(o) = o { below[*o].push(i) });
    let waits: Vec<AtomicUsize> = below.iter().map(|b| AtomicUsize::new(b.len())).collect();
    let free: Vec<usize> = (0..dirs.len()).filter(|i| if up { below[*i].is_empty() } else { over[*i].is_none() }).collect();
    let (left, free, more) = (AtomicUsize::new(dirs.len()), Mutex::new(free), Condvar::new());
    let work = || {
        // One that became free here is done here, the others are for whoever has nothing to do.
        let mut mine = None;
        loop {
            let i = mine.take().or_else(|| {
                let free = free.lock().unwrap_or_else(|e| e.into_inner());
                more.wait_while(free, |f| f.is_empty() && left.load(Relaxed) > 0).unwrap_or_else(|e| e.into_inner()).pop()
            });
            let Some(i) = i else { return };
            // The others wait for this one, whatever happens to it here.
            let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| each(i)));
            if up {
                mine = over[i].filter(|o| waits[*o].fetch_sub(1, AcqRel) == 1);
            } else if let Some((first, rest)) = below[i].split_first() {
                mine = Some(*first);
                if !rest.is_empty() {
                    free.lock().unwrap_or_else(|e| e.into_inner()).extend(rest);
                    more.notify_all();
                }
            }
            if left.fetch_sub(1, AcqRel) == 1 {
                // Who is just about to wait must not miss it.
                drop(free.lock());
                more.notify_all();
            }
        }
    };
    std::thread::scope(|s| {
        for _ in 1..at_once.min(dirs.len()) {
            s.spawn(work);
        }
        work();
    });
}

/// The order in which files are begun, so that `at_once` neighbours lie in different folders where there are as many.
/// Two at a time is for drives that seek, which want one folder after the other.
fn turns(files: &[One], at_once: usize) -> Vec<u32> {
    let mut runs: Vec<std::ops::Range<u32>> = Vec::new();
    for (i, f) in files.iter().enumerate() {
        let i = i as u32;
        match runs.last_mut() {
            Some(r) if files[r.start as usize].to.parent() == f.to.parent() => r.end = i + 1,
            _ => runs.push(i..i + 1),
        }
    }
    if at_once <= 2 || runs.len() < 2 {
        return (0..files.len() as u32).collect();
    }
    // As many folders as there are hands are open at a time; one that is done makes room for the next.
    let mut waiting = runs.into_iter();
    let mut open: Vec<_> = waiting.by_ref().take(at_once).collect();
    let mut order = Vec::with_capacity(files.len());
    while !open.is_empty() {
        let mut i = 0;
        while i < open.len() {
            order.extend(open[i].next());
            if !open[i].is_empty() {
                i += 1;
            } else if let Some(r) = waiting.next() {
                open[i] = r;
                i += 1;
            } else {
                open.remove(i);
            }
        }
    }
    order
}

impl Plan {
    /// Does it. What fails is noted and the rest goes on.
    pub fn run(&self, job: Option<&Arc<Job>>, at_once: usize) -> Done {
        let job = job.map(|j| &**j);
        let mut done = Done::default();
        if let Some(j) = job {
            j.can_pause();
            let all = self.files.iter().filter(|f| !f.rename).map(|f| f.size).sum();
            j.set(0, all);
        }
        // Below a folder that is not there is nothing either.
        let (mut new, mut fresh) = (Vec::with_capacity(self.dirs.len()), HashSet::new());
        for (_, to, _) in &self.dirs {
            let is = to.parent().is_some_and(|p| fresh.contains(p)) || !exists(to);
            if is {
                fresh.insert(to.as_path());
            }
            new.push(is);
        }
        let unmade = Mutex::new(BTreeMap::new());
        by_depth(&self.dirs, false, at_once, &|i| {
            let (from, to, _) = &self.dirs[i];
            if !job.is_some_and(Job::ended) && let Err(e) = make(from, to, new[i]) {
                unmade.lock().unwrap_or_else(|e| e.into_inner()).insert(i, said(&e, from));
            }
        });
        done.wrong.extend(unmade.into_inner().unwrap_or_else(|e| e.into_inner()).into_values());
        let next = AtomicUsize::new(0);
        let failed = Mutex::new(Vec::new());
        // Making files in one folder is done one after the other by Windows: each goes to a folder of its own.
        let turns = turns(&self.files, at_once);
        let work = || {
            while let Some(one) = turns.get(next.fetch_add(1, Relaxed)) {
                // Keep paths borrowed on success. Only a retry needs its own copy
                // and the state of a move whose source removal failed.
                let one = &self.files[*one as usize];
                let mut copied = one.copied;
                if let Err(e) = one_file(one, self.cut, job, &mut copied) {
                    if job.is_some_and(Job::ended) {
                        return;
                    }
                    let retry = One { copied, ..one.clone() };
                    failed.lock().unwrap_or_else(|e| e.into_inner()).push((said(&e, &one.from), retry));
                }
            }
        };
        std::thread::scope(|s| {
            for _ in 1..at_once.min(self.files.len()) {
                s.spawn(work);
            }
            work();
        });
        // The deepest first: making something in a folder changes its date.
        by_depth(&self.dirs, true, at_once, &|i| {
            let (from, to, times) = &self.dirs[i];
            let ended = self.cut && job.is_some_and(Job::ended);
            if new[i] && !ended {
                date(to, *times);
            }
            if self.cut && !ended {
                // Only an empty folder goes, and only where its other one was made.
                if to.is_dir() {
                    let _ = fs::remove_dir(from);
                }
            }
        });
        let failed = failed.into_inner().unwrap_or_else(|e| e.into_inner());
        if !self.cut {
            // A file that could not be made is not ours, whatever has its name.
            let made = |f: &&(PathBuf, PathBuf)| exists(&f.1) && !failed.iter().any(|x| x.1.to == f.1);
            done.copied = self.fresh.iter().filter(made).map(|f| f.1.to_string_lossy().into_owned()).collect();
        }
        if !failed.is_empty() {
            let files = failed.iter().map(|f| f.1.clone()).collect();
            done.again = Some(Plan { files, ..self.clone() });
            done.wrong.extend(failed.into_iter().map(|f| f.0));
        }
        if self.cut {
            let gone = |f: &&(PathBuf, PathBuf)| !exists(&f.0) && exists(&f.1);
            done.moved = self.fresh.iter().filter(gone).map(|(a, b)| (a.to_string_lossy().into_owned(), b.to_string_lossy().into_owned())).collect();
        }
        done
    }

    /// How many at once suits the drives of what is left.
    pub fn at_once(&self) -> usize {
        let mut drives: Vec<char> = self.files.iter().flat_map(|f| [&f.from, &f.to]).filter_map(|p| letter(&p.to_string_lossy())).collect();
        drives.sort_unstable();
        drives.dedup();
        self.parallelism(threads(&drives))
    }

    fn parallelism(&self, workers: usize) -> usize {
        if workers <= 2 {
            return workers;
        }
        // Independent folders let more small writes overlap on SSDs. Avoid
        // adding contention for a single directory or several large streams.
        let dirs = self.dirs.len();
        if dirs >= 64 && self.files.len() / dirs < 8 {
            16
        } else if dirs >= 12 && self.files.len() >= 512 && self.files.iter().all(|f| !f.rename && f.size <= 256 << 10) {
            12
        } else {
            workers
        }
    }
}

/// What a thing is like now, so that it is known later whether anyone changed it: every name,
/// size and date in it. Links are not followed.
pub fn stamp(path: &Path) -> Option<u64> {
    fn walk(path: &Path, meta: &Metadata, sum: &mut DefaultHasher) -> Option<()> {
        meta.file_type().hash(sum);
        if meta.is_file() {
            (meta.len(), meta.last_write_time()).hash(sum);
        }
        if meta.is_dir() {
            let mut all: Vec<_> = fs::read_dir(path).ok()?.collect::<Result<_>>().ok()?;
            all.sort_by_key(|e| e.file_name());
            for e in all {
                e.file_name().hash(sum);
                walk(&e.path(), &e.metadata().ok()?, sum)?;
            }
        }
        Some(())
    }
    let mut sum = DefaultHasher::new();
    walk(path, &fs::symlink_metadata(path).ok()?, &mut sum)?;
    Some(sum.finish())
}

/// Which file or folder this is, whatever it is called: by opening it, which follows links.
fn identity(p: &Path) -> Option<(u32, u64)> {
    let f = File::options().access_mode(0).custom_flags(BACKUP_SEMANTICS).open(p).ok()?;
    let mut i = BY_HANDLE_FILE_INFORMATION::default();
    // SAFETY: an open handle and a structure to be filled.
    unsafe { GetFileInformationByHandle(HANDLE(f.as_raw_handle()), &mut i).ok()? };
    Some((i.dwVolumeSerialNumber, u64::from(i.nFileIndexHigh) << 32 | u64::from(i.nFileIndexLow)))
}

/// The folders that are not thrown away: Windows' own, those of programs and of the user, and the
/// one we run from.
fn needed() -> Vec<PathBuf> {
    let var = |v: &&str| std::env::var_os(v).map(PathBuf::from);
    let mut all: Vec<PathBuf> = ["SystemRoot", "USERPROFILE", "PUBLIC", "ProgramFiles", "ProgramFiles(x86)", "ProgramW6432", "ProgramData"].iter().filter_map(var).collect();
    all.extend(std::env::current_exe().ok().and_then(|p| p.parent().map(Path::to_path_buf)));
    for known in [&FOLDERID_Desktop, &FOLDERID_Documents, &FOLDERID_Downloads, &FOLDERID_Pictures, &FOLDERID_Music, &FOLDERID_Videos] {
        // SAFETY: the string is copied, then given back.
        unsafe {
            if let Ok(p) = SHGetKnownFolderPath(known, KF_FLAG_DONT_VERIFY, None) {
                all.extend(p.to_string().ok().map(PathBuf::from));
                CoTaskMemFree(Some(p.0.cast()));
            }
        }
    }
    all
}

/// Whether one of `paths` is one of these folders or holds one, however it is written.
fn holds_one(paths: &[String], needed: &[PathBuf]) -> bool {
    // Each of them and every folder above it, as they really lie.
    let kept: HashSet<(u32, u64)> = needed.iter().filter_map(|n| fs::canonicalize(n).ok()).flat_map(|n| n.ancestors().filter_map(identity).collect::<Vec<_>>()).collect();
    paths.iter().any(|p| {
        let p = Path::new(p);
        // A folder that cannot be looked at is not risked.
        fs::metadata(p).is_ok_and(|m| m.is_dir()) && identity(p).is_none_or(|i| kept.contains(&i))
    })
}

/// Whether this may not be thrown away, to the bin or for good.
pub fn keeps(paths: &[String]) -> bool {
    holds_one(paths, &needed())
}

/// Never a drive's root, and nothing that is Windows' to ask about.
pub fn may_wipe(paths: &[String]) -> bool {
    paths.iter().all(|p| ours(p) && Path::new(p).parent().is_some() && Path::new(p).file_name().is_some())
}

/// Deletes one thing that may be a folder. A link goes itself, never what it leads to. What can
/// not be deleted is noted and the rest goes on.
fn gone(path: &Path, wrong: &Mutex<Vec<String>>, job: Option<&Job>) {
    if job.is_some_and(Job::ended) {
        return;
    }
    let note = |e: Error| wrong.lock().unwrap_or_else(|e| e.into_inner()).push(said(&e, path));
    let meta = match fs::symlink_metadata(path) {
        Ok(m) => m,
        Err(e) => return note(e),
    };
    let done = if meta.file_type().is_symlink() {
        // A link to a folder is taken away as a folder, one to a file as a file.
        if meta.file_attributes() & 16 != 0 { fs::remove_dir(path) } else { fs::remove_file(path) }
    } else if meta.is_dir() {
        // The quick way follows no link either; where it stops, one by one says why.
        fs::remove_dir_all(path).or_else(|_| {
            for e in fs::read_dir(path)? {
                gone(&e?.path(), wrong, job);
            }
            if meta.permissions().readonly() {
                read_only(path, false);
            }
            // Something left in it was said already.
            match fs::remove_dir(path) {
                Err(e) if e.kind() == ErrorKind::DirectoryNotEmpty => Ok(()),
                done => done,
            }
        })
    } else {
        fs::remove_file(path).or_else(|e| {
            if !meta.permissions().readonly() {
                return Err(e);
            }
            read_only(path, false);
            fs::remove_file(path).inspect_err(|_| read_only(path, true))
        })
    };
    if let Err(e) = done {
        note(e);
    }
}

/// Deletes for good, several at once. Folders are opened up until there is enough to share out.
pub fn wipe(paths: &[String], job: Option<&Arc<Job>>) -> Vec<String> {
    let job = job.map(|j| &**j);
    let (mut todo, mut opened): (Vec<PathBuf>, Vec<PathBuf>) = (paths.iter().map(PathBuf::from).collect(), Vec::new());
    for _ in 0..3 {
        if todo.len() >= 256 {
            break;
        }
        let mut next = Vec::new();
        for p in todo {
            let folder = fs::symlink_metadata(&p).is_ok_and(|m| m.is_dir());
            match fs::read_dir(&p).ok().filter(|_| folder).and_then(|d| d.collect::<Result<Vec<_>>>().ok()) {
                Some(all) => {
                    next.extend(all.iter().map(|e| e.path()));
                    opened.push(p);
                }
                None => next.push(p),
            }
        }
        todo = next;
    }
    let (next, did, wrong) = (AtomicUsize::new(0), AtomicUsize::new(0), Mutex::new(Vec::new()));
    let work = || {
        while let Some(p) = todo.get(next.fetch_add(1, Relaxed)) {
            gone(p, &wrong, job);
            if let Some(j) = job {
                // Steps, not bytes.
                j.plain.store(false, Relaxed);
                j.set(did.fetch_add(1, Relaxed) as u64 + 1, todo.len() as u64);
            }
        }
    };
    let at_once = paths.first().map_or(2, |p| at_once(Path::new(p))).min(todo.len());
    std::thread::scope(|s| {
        for _ in 1..at_once {
            s.spawn(work);
        }
        work();
    });
    // The folders that were opened, the deepest first.
    for p in opened.iter().rev() {
        if job.is_some_and(Job::ended) {
            break;
        }
        let locked = fs::symlink_metadata(p).is_ok_and(|m| m.permissions().readonly());
        if locked {
            read_only(p, false);
        }
        if let Err(e) = fs::remove_dir(p)
            && e.kind() != ErrorKind::DirectoryNotEmpty
        {
            wrong.lock().unwrap_or_else(|e| e.into_inner()).push(said(&e, p));
        }
    }
    wrong.into_inner().unwrap_or_else(|e| e.into_inner())
}

/// Copies or moves `files` into `into`. `apart`: moves as between two drives.
pub fn put(files: &[String], into: &str, cut: bool, way: Way, apart: bool, job: Option<&Arc<Job>>) -> Done {
    let refused = |why| Done { wrong: vec![why], ..Default::default() };
    let mut p = match plan(files, into, cut, way, apart) {
        Ok(p) => p,
        Err(why) => return refused(why),
    };
    if let Err(why) = room(&p.plan, Path::new(into)) {
        return refused(why);
    }
    let at_once = p.plan.at_once();
    let mut done = p.plan.run(job, at_once);
    p.wrong.append(&mut done.wrong);
    done.wrong = p.wrong;
    done
}

#[cfg(test)]
#[path = "copier_tests.rs"]
mod tests;

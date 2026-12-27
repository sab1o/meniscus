//! What is done to files, each on a thread of its own: Windows' own file operations, with its undo,
//! its bin and its questions, while our windows go on.

use std::path::Path;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};
use windows::Win32::Foundation::{ERROR_ACCESS_DENIED, ERROR_ALREADY_EXISTS, GlobalFree, HANDLE, HGLOBAL, HWND, POINT};
use windows::Win32::Storage::FileSystem::MoveFileW;
use windows::Win32::UI::WindowsAndMessaging::IsWindow;
use windows::Win32::System::Com::*;
use windows::Win32::System::DataExchange::*;
use windows::Win32::System::Memory::*;
use windows::Win32::UI::Shell::*;
use crate::files::folder::{Got, Post};
use crate::job::{self, Job};
use windows::Win32::Graphics::Gdi::{BI_RGB, BITMAPINFOHEADER};
use std::sync::Arc;
use windows::Win32::UI::Shell::PropertiesSystem::PDOPSTATUS;
use windows_core::{Error, HRESULT, HSTRING, PCWSTR, Ref, Result, implement, w};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum File {
    Cut,
    Copy,
    Paste(String),
    Delete,
    /// For good, past the bin. The user was asked before.
    Wipe,
    /// Empties the bin. The user was asked before.
    EmptyNow,
    /// To this name, beside the old one.
    Rename(String),
    /// Renames several items in one undoable step: `(old_path, new_name)`.
    RenameMany(Vec<(String, String)>),
    Folder(String),
    /// A new folder in this directory with the given items moved into it.
    FolderWith(String),
    /// A new empty text file in this folder.
    Text(String),
    Properties,
    OpenWith,
    Administrator,
    Names,
    /// Puts these words on the clipboard.
    Words(String),
    /// Into this folder; true to move them.
    Put(String, bool),
    /// The last of these, as if it had not been done.
    Undo,
}

/// What can be taken back without anything being lost: what was copied or made is deleted only to
enum Back {
    Deleted(Vec<String>),
    /// Where each was, and where it is now.
    Moved(Vec<(String, String)>),
    /// An archive that was changed, and where it is kept as it was.
    Changed(String, String),
    /// Files that were made of what was on the clipboard.
    Made(Vec<String>),
    /// A folder created to hold items moved into it: `(folder_path, moved)`.
    Grouped(String, Vec<(String, String)>),
    /// Pictures rotated in place (re-run inverse action on undo).
    Rotated(crate::files::picture::Action, Vec<String>),
    /// What a copy made, and what it was like then.
    Copied(Vec<(String, u64)>),
}

static DONE: Mutex<Vec<Back>> = Mutex::new(Vec::new());

fn done(what: Back) {
    let some = match &what {
        Back::Deleted(v) => !v.is_empty(),
        Back::Moved(v) => !v.is_empty(),
        Back::Changed(..) => true,
        Back::Made(v) => !v.is_empty(),
        Back::Grouped(..) => true,
        Back::Rotated(_, v) => !v.is_empty(),
        Back::Copied(v) => !v.is_empty(),
    };
    if let (true, Ok(mut all)) = (some, DONE.lock()) {
        all.push(what);
        if all.len() > 50 {
            all.remove(0);
        }
    }
}

/// Records a completed picture action so Ctrl+Z can undo it.
pub fn record_picture(what: crate::files::picture::Done) {
    match what {
        crate::files::picture::Done::Rotated(action, paths) => done(Back::Rotated(action, paths)),
        crate::files::picture::Done::Created(paths) => done(Back::Made(paths)),
    }
}

/// What Undo would do now, in a word or two.
pub fn undoes() -> Option<&'static str> {
    Some(match DONE.lock().ok()?.last()? {
        Back::Deleted(_) => "Undo delete",
        Back::Moved(v) if v.len() == 1 && Path::new(&v[0].0).parent() == Path::new(&v[0].1).parent() => "Undo rename",
        Back::Moved(_) => "Undo move",
        Back::Changed(..) => "Undo change",
        Back::Made(_) => "Undo paste",
        Back::Grouped(..) => "Undo new folder",
        Back::Rotated(..) => "Undo rotate",
        Back::Copied(_) => "Undo copy",
    })
}

const CF_HDROP: u32 = 15;
const CF_DIB: u32 = 8;
const CF_UNICODETEXT: u32 = 13;

thread_local! {
    /// The window of this thread that shows what is done to files and asks what is not clear. Without
    /// one, Windows does both.
    static TELLS: std::cell::RefCell<Option<Post>> = const { std::cell::RefCell::new(None) };
}

pub fn tells(post: Option<Post>) {
    TELLS.set(post);
}

/// What becomes of a thing that comes to where another one has its name.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Way {
    #[default]
    Ask,
    Replace,
    Both,
    Skip,
}

thread_local! {
    /// What the operation of this thread leaves to be tried once more.
    static AGAIN: std::cell::RefCell<Option<crate::busy::Again>> = const { std::cell::RefCell::new(None) };
}

static WORK: AtomicUsize = AtomicUsize::new(0);

/// Held while something is done to files: the program does not end before.
pub struct Work;

impl Work {
    pub fn new() -> Self {
        WORK.fetch_add(1, Ordering::AcqRel);
        Self
    }
}

impl Drop for Work {
    fn drop(&mut self) {
        WORK.fetch_sub(1, Ordering::AcqRel);
    }
}

/// Whether something is being done to files.
pub fn busy() -> bool {
    WORK.load(Ordering::Acquire) > 0
}

/// Waits until all of it is done: a copy goes on after the window it was started in is closed.
pub fn finish() {
    while WORK.load(Ordering::Acquire) > 0 {
        std::thread::sleep(std::time::Duration::from_millis(40));
    }
}

/// Windows tells it how far a copy is, and asks whether to go on.
#[implement(IOperationsProgressDialog)]
struct Teller(Arc<Job>);

impl IOperationsProgressDialog_Impl for Teller_Impl {
    fn UpdateProgress(&self, points: u64, all_points: u64, size: u64, all_size: u64, _: u64, _: u64) -> Result<()> {
        // A move on the same drive has no bytes, only steps.
        self.0.plain.store(all_size > 0, Ordering::Relaxed);
        if all_size > 0 { self.0.set(size, all_size) } else { self.0.set(points, all_points) }
        Ok(())
    }

    fn GetOperationStatus(&self) -> Result<PDOPSTATUS> {
        Ok(PDOPSTATUS(if self.0.ended() { 3 } else { 1 }))
    }

    fn StartProgressDialog(&self, _: HWND, _: u32) -> Result<()> { Ok(()) }
    fn StopProgressDialog(&self) -> Result<()> { Ok(()) }
    fn SetOperation(&self, _: SPACTION) -> Result<()> { Ok(()) }
    fn SetMode(&self, _: u32) -> Result<()> { Ok(()) }
    fn UpdateLocations(&self, _: Ref<IShellItem>, _: Ref<IShellItem>, _: Ref<IShellItem>) -> Result<()> { Ok(()) }
    fn ResetTimer(&self) -> Result<()> { Ok(()) }
    fn PauseTimer(&self) -> Result<()> { Ok(()) }
    fn ResumeTimer(&self) -> Result<()> { Ok(()) }

    fn GetMilliseconds(&self, went: *mut u64, left: *mut u64) -> Result<()> {
        // SAFETY: Windows' own two numbers, where it asks for them.
        unsafe {
            if !went.is_null() { *went = (self.0.seconds() * 1000.0) as u64; }
            if !left.is_null() { *left = 0; }
        }
        Ok(())
    }
}

/// What the window says while it is done.
fn title(what: &File, paths: &[String]) -> Option<String> {
    let verb = match what {
        File::Put(_, true) => "Moving",
        File::Put(..) => "Copying",
        File::Delete | File::Wipe => "Deleting",
        File::EmptyNow => return Some("Emptying the Recycle Bin".into()),
        File::Rename(_) | File::RenameMany(_) => "Renaming",
        File::Undo => return Some("Undoing".into()),
        _ => return None,
    };
    let one = Path::new(paths.first()?).file_name()?.to_string_lossy().into_owned();
    Some(if paths.len() == 1 { format!("{verb} {one}") } else { format!("{verb} {} items", paths.len()) })
}

/// Those of `files` whose names `into` has already, unless they are these very files.
fn clash(files: &[String], into: &str) -> Vec<String> {
    let there = |f: &&String| {
        let p = Path::new(f);
        let here = p.parent().is_some_and(|p| p.as_os_str().eq_ignore_ascii_case(into.trim_end_matches('\\')));
        !here && p.file_name().is_some_and(|n| std::fs::symlink_metadata(Path::new(into).join(n)).is_ok())
    };
    files.iter().filter(there).cloned().collect()
}

pub fn run(what: File, paths: Vec<String>) {
    run_as(what, paths, Way::Ask, false);
}

/// `clip`: what was cut leaves the clipboard once it was moved.
pub fn run_as(what: File, paths: Vec<String>, way: Way, clip: bool) {
    let window = TELLS.with_borrow(Clone::clone);
    // Where no window of ours can ask, both are kept.
    let way = if window.is_none() && way == Way::Ask { Way::Both } else { way };
    let tell = window.clone().unwrap_or_else(crate::busy::post);
    let work = Work::new();
    let _ = std::thread::Builder::new().name("files".into()).spawn(move || {
        // SAFETY: COM of this thread, balanced below.
        unsafe {
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE);
            let done = perform(what, &paths, way, clip, Some(&tell));
            if let Err(e) = done
                // Ended by the user, here or in a question of Windows'.
                && ![0x8027_0000u32, 0x8007_04c7, 0x8000_4004].contains(&(e.code().0 as u32))
            {
                // A window that was closed meanwhile cannot say it.
                match (AGAIN.take(), &window) {
                    (Some(again), _) => crate::busy::failed(e.message(), Some(again)),
                    (None, Some(w)) if IsWindow(Some(HWND(w.to as _))).as_bool() => w.give(Got::Failed(e.message())),
                    _ => crate::busy::error(e.message()),
                }
            }
            CoUninitialize();
        }
        drop(work);
    });
}

/// Our own copy or move, and what of it did not work kept for another try.
fn own(done: crate::copier::Done, clip: bool) -> Result<()> {
    let words = done.words();
    let ended = job::current().is_some_and(|j| j.ended());
    self::done(Back::Moved(done.moved));
    copied(done.copied);
    if let Some(plan) = done.again {
        AGAIN.set(Some(Box::new(move || again(plan))));
    }
    match words {
        Some(words) => Err(said(words)),
        None => {
            if clip && !ended && let Some(_open) = Clipboard::open() {
                // SAFETY: the clipboard is open.
                let _ = unsafe { EmptyClipboard() };
            }
            Ok(())
        }
    }
}

/// Notes what a copy made, for Undo.
fn copied(made: Vec<String>) {
    let stamped = |p: String| crate::copier::stamp(Path::new(&p)).map(|s| (p, s));
    done(Back::Copied(made.into_iter().filter_map(stamped).collect()));
}

/// Of what a copy made: what Undo may take away, and the first that was changed since. What is
/// gone already is neither.
fn untouched(all: Vec<(String, u64)>) -> (Vec<String>, Option<String>) {
    let (mut same, mut changed) = (Vec::new(), None);
    for (path, was) in all {
        match crate::copier::stamp(Path::new(&path)) {
            Some(now) if now == was => same.push(path),
            Some(_) => _ = changed.get_or_insert_with(|| named_of(&path)),
            None => {}
        }
    }
    (same, changed)
}

/// What did not work, once more.
fn again(plan: crate::copier::Plan) {
    let work = Work::new();
    let tell = crate::busy::post();
    let _ = std::thread::Builder::new().name("files".into()).spawn(move || {
        let running = Job::start("Trying again".into(), &tell);
        let done = plan.run(Some(&running.0), plan.at_once());
        job::within(Some(running.0.clone()), || {
            if let Err(e) = own(done, false) {
                crate::busy::failed(e.message(), AGAIN.take());
            }
        });
        drop(work);
    });
}

/// What became of the things of one operation.
#[derive(Default)]
struct Outcome {
    /// The first that could not be done: why, and which.
    wrong: Option<(HRESULT, String)>,
    /// Where each thing that moved was, and where it is now.
    moved: Vec<(String, String)>,
}

fn path_of(item: &Ref<IShellItem>) -> Option<String> {
    // SAFETY: the string is copied, then given back.
    unsafe {
        let p = item.as_ref()?.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
        let s = p.to_string().ok();
        CoTaskMemFree(Some(p.0.cast()));
        s
    }
}

#[implement(IFileOperationProgressSink)]
struct Sink(Arc<Mutex<Outcome>>);

impl Sink {
    /// Where a thing was and where it, or its copy, is now.
    fn went(&self, status: HRESULT, from: &Ref<IShellItem>, to: &Ref<IShellItem>) {
        if status.is_ok()
            && status != COPYENGINE_S_USER_IGNORED
            && let (Some(was), Some(now)) = (path_of(from), path_of(to))
            && let Ok(mut all) = self.0.lock()
        {
            all.moved.push((was, now));
        }
    }

    fn note(&self, status: HRESULT, from: Ref<IShellItem>) {
        let ended = [0x8027_0000u32, 0x8007_04c7].contains(&(status.0 as u32));
        if (status.is_err() && !ended || status == COPYENGINE_S_USER_IGNORED)
            && let Ok(mut all) = self.0.lock()
        {
            all.wrong.get_or_insert_with(|| (status, path_of(&from).map_or_else(String::new, |p| named_of(&p))));
        }
    }
}

impl IFileOperationProgressSink_Impl for Sink_Impl {
    fn PostMoveItem(&self, _: u32, from: Ref<IShellItem>, _: Ref<IShellItem>, _: &PCWSTR, status: HRESULT, to: Ref<IShellItem>) -> Result<()> {
        self.went(status, &from, &to);
        self.note(status, from);
        Ok(())
    }
    fn PostRenameItem(&self, _: u32, from: Ref<IShellItem>, _: &PCWSTR, status: HRESULT, _: Ref<IShellItem>) -> Result<()> {
        self.note(status, from);
        Ok(())
    }
    fn PostCopyItem(&self, _: u32, from: Ref<IShellItem>, _: Ref<IShellItem>, _: &PCWSTR, status: HRESULT, to: Ref<IShellItem>) -> Result<()> {
        self.went(status, &from, &to);
        self.note(status, from);
        Ok(())
    }
    fn PostDeleteItem(&self, _: u32, from: Ref<IShellItem>, status: HRESULT, _: Ref<IShellItem>) -> Result<()> {
        self.note(status, from);
        Ok(())
    }
    fn PostNewItem(&self, _: u32, at: Ref<IShellItem>, _: &PCWSTR, _: &PCWSTR, _: u32, status: HRESULT, _: Ref<IShellItem>) -> Result<()> {
        self.note(status, at);
        Ok(())
    }
    fn StartOperations(&self) -> Result<()> { Ok(()) }
    fn FinishOperations(&self, _: HRESULT) -> Result<()> { Ok(()) }
    fn PreRenameItem(&self, _: u32, _: Ref<IShellItem>, _: &PCWSTR) -> Result<()> { Ok(()) }
    fn PreMoveItem(&self, _: u32, _: Ref<IShellItem>, _: Ref<IShellItem>, _: &PCWSTR) -> Result<()> { Ok(()) }
    fn PreCopyItem(&self, _: u32, _: Ref<IShellItem>, _: Ref<IShellItem>, _: &PCWSTR) -> Result<()> { Ok(()) }
    fn PreDeleteItem(&self, _: u32, _: Ref<IShellItem>) -> Result<()> { Ok(()) }
    fn PreNewItem(&self, _: u32, _: Ref<IShellItem>, _: &PCWSTR) -> Result<()> { Ok(()) }
    fn UpdateProgress(&self, _: u32, _: u32) -> Result<()> { Ok(()) }
    fn ResetTimer(&self) -> Result<()> { Ok(()) }
    fn PauseTimer(&self) -> Result<()> { Ok(()) }
    fn ResumeTimer(&self) -> Result<()> { Ok(()) }
}

/// An operation of the shell that shows no progress, conflict or error window of Windows': the job
/// of this thread takes the progress and `perform` tells what failed. The question for an
/// administrator's rights stays Windows'.
pub struct Operation {
    pub op: IFileOperation,
    outcome: Arc<Mutex<Outcome>>,
}

impl Operation {
    pub fn new(flags: FILEOPERATION_FLAGS) -> Result<Self> {
        // SAFETY: shell objects of this thread's apartment.
        unsafe {
            let op: IFileOperation = CoCreateInstance(&FileOperation, None, CLSCTX_ALL)?;
            let mut all = FOF_ALLOWUNDO | FOF_NOCONFIRMMKDIR | FOF_NOERRORUI | FOFX_SHOWELEVATIONPROMPT | flags;
            match job::current() {
                Some(j) => {
                    let teller: IOperationsProgressDialog = Teller(j).into();
                    op.SetProgressDialog(&teller)?;
                }
                None => all |= FOF_SILENT,
            }
            op.SetOperationFlags(all)?;
            let outcome = Arc::new(Mutex::new(Outcome::default()));
            let sink: IFileOperationProgressSink = Sink(outcome.clone()).into();
            op.Advise(&sink)?;
            Ok(Self { op, outcome })
        }
    }

    /// Does it. What moved, also when not all of it could be done.
    pub fn perform(&self) -> (Vec<(String, String)>, Result<()>) {
        // SAFETY: as above.
        let done = unsafe { self.op.PerformOperations() };
        let all = self.outcome.lock().map(|mut o| std::mem::take(&mut *o)).unwrap_or_default();
        let done = match all.wrong {
            Some((code, what)) => Err(said(why(code, &what))),
            None => done,
        };
        (all.moved, done)
    }
}

fn item(path: &str) -> Result<IShellItem> {
    // SAFETY: a shell item of this thread.
    unsafe { SHCreateItemFromParsingName(&HSTRING::from(path), None) }
}

/// Things in an archive: its own code changes it, and what leaves it becomes a real file first.
/// None when no archive has to do with it.
fn within(what: &File, paths: &[String]) -> Option<std::io::Result<()>> {
    use crate::files::zip::inside;
    let whole = |n: &str| Some(n.to_string());
    let into = |into: &str, files: &[String]| {
        let (archive, dir) = inside::split(into)?;
        Some(inside::change(&archive, &dir, files, None, &whole).map(|old| done(Back::Changed(archive, old))))
    };
    match what {
        File::Paste(to) => {
            inside::split(to)?;
            into(to, &taken()?.0)
        }
        File::Put(to, _) => into(to, paths),
        File::Folder(to) => {
            let (archive, dir) = inside::split(to)?;
            let had = inside::list(&archive, &dir).unwrap_or_default();
            let name = (1..).map(|n| if n == 1 { "New folder".into() } else { format!("New folder ({n})") }).find(|n: &String| !had.iter().any(|r| r.name().eq_ignore_ascii_case(n)))?;
            Some(inside::change(&archive, &dir, &[], Some(&name), &whole).map(|old| done(Back::Changed(archive, old))))
        }
        File::Delete | File::Rename(_) => {
            let (archive, first) = inside::split(paths.first()?).filter(|s| !s.1.is_empty())?;
            let old = if let File::Rename(name) = what {
                inside::change(&archive, "", &[], None, &inside::renamed(&first, name))
            } else {
                let gone: Vec<String> = paths.iter().filter_map(|p| inside::split(p)).map(|s| s.1).filter(|s| !s.is_empty()).collect();
                inside::change(&archive, "", &[], None, &inside::without(&gone))
            };
            Some(old.map(|old| done(Back::Changed(archive, old))))
        }
        _ => None,
    }
}

fn perform(what: File, paths: &[String], way: Way, clip: bool, tell: Option<&Post>) -> Result<()> {
    // Looked at before anything is touched: with one such folder among them, all of them stay.
    if matches!(what, File::Delete | File::Wipe) && crate::copier::keeps(paths) {
        return Err(said("Windows needs this folder, so it stays.".into()));
    }
    // What is on the clipboard becomes something to be put somewhere.
    let brought;
    let (what, paths, clip) = match what {
        File::Paste(into) => {
            if let Some((files, cut)) = taken() {
                brought = files;
                (File::Put(into, cut), brought.as_slice(), cut)
            } else if crate::files::zip::inside::split(&into).is_some() {
                // Into an archive goes what is a file already.
                static NEXT: AtomicUsize = AtomicUsize::new(0);
                let dir = std::env::temp_dir().join("Meniscus").join(format!("paste-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed)));
                std::fs::create_dir_all(&dir)?;
                brought = crate::brought::bring(&dir)?;
                (File::Put(into, false), brought.as_slice(), false)
            } else {
                let made = counted(tell.map(|t| Job::start("Pasting".into(), t)), || crate::brought::bring(Path::new(&into)))?;
                if let (Some(post), Some(first)) = (tell, made.first()) {
                    post.give(Got::Edit(first.clone()));
                }
                done(Back::Made(made));
                return Ok(());
            }
        }
        what => (what, paths, clip),
    };
    let said = title(&what, paths);
    let start = || Some(Job::start(said.clone()?, tell?));
    {
        let packs = |p: &str| crate::files::zip::inside::split(p).is_some();
        let running = if matches!(&what, File::Put(to, _) if packs(to)) || matches!(what, File::Delete) && paths.first().is_some_and(|p| packs(p)) { start() } else { None };
        if let Some(done) = job::within(running.as_ref().map(|r| r.0.clone()), || within(&what, paths)) {
            return done.or_else(|e| if running.is_some_and(|r| r.0.ended()) { Ok(()) } else { Err(e.into()) });
        }
    }
    let real;
    let (what, paths) = if matches!(what, File::Cut | File::Copy | File::OpenWith | File::Administrator)
        && paths.first().is_some_and(|p| crate::files::zip::inside::split(p).is_some_and(|s| !s.1.is_empty()))
    {
        real = crate::files::zip::inside::out(paths)?;
        (if what == File::Cut { File::Copy } else { what }, real.as_slice())
    } else {
        (what, paths)
    };
    // Asked before anything begins.
    if let (File::Put(into, _), Way::Ask, Some(t)) = (&what, way, tell) {
        let double = clash(paths, into);
        if !double.is_empty() {
            t.give(Got::Clash(what.clone(), paths.to_vec(), double, clip));
            return Ok(());
        }
    }
    if let File::FolderWith(ref into) = what {
        let created = folder_with(into, paths)?;
        if let Some(post) = tell {
            post.give(Got::Edit(created));
        }
        return Ok(());
    }
    counted(start(), || act(what, paths, way, clip))
}

/// Does it for the job, if there is one. Ended by the user is no failure.
fn counted<T: Default>(running: Option<job::Running>, what: impl FnOnce() -> Result<T>) -> Result<T> {
    let job = running.as_ref().map(|r| r.0.clone());
    let done = job::within(job.clone(), what);
    done.or_else(|e| if job.is_some_and(|j| j.ended()) { Ok(T::default()) } else { Err(e) })
}

fn act(what: File, paths: &[String], way: Way, clip: bool) -> Result<()> {
    // SAFETY: shell calls of this thread's apartment.
    unsafe {
        match what {
            File::Cut => put(paths, true),
            File::Copy => put(paths, false),
            File::Names => say(&paths.iter().map(|p| format!("\"{p}\"")).collect::<Vec<_>>().join("\r\n")),
            File::Words(words) => say(&words),
            File::Paste(_) => {}
            File::Put(ref into, cut) => {
                let (into, mut files) = (into.clone(), paths.to_vec());
                let double = clash(&files, &into);
                if way == Way::Skip {
                    files.retain(|f| !double.contains(f));
                }
                if files.is_empty() {
                    return Ok(());
                }
                if crate::copier::takes(&files, &into, cut) {
                    let done = crate::copier::put(&files, &into, cut, way, false, job::current().as_ref());
                    return own(done, cut && clip);
                }
                let to = item(&into)?;
                // Never Windows' own question: where nothing was said, both are kept.
                let op = Operation::new(if way == Way::Replace { FOF_NOCONFIRMATION } else { FOF_RENAMEONCOLLISION })?;
                for f in &files {
                    // Beside itself a copy gets a name of its own.
                    let here = Path::new(f).parent().is_some_and(|p| p.as_os_str().eq_ignore_ascii_case(into.trim_end_matches('\\')));
                    match (cut, here) {
                        (true, true) => {}
                        (true, false) => op.op.MoveItem(&item(f)?, &to, None, None)?,
                        _ => op.op.CopyItem(&item(f)?, &to, None, None)?,
                    }
                }
                let (mut went, failed) = op.perform();
                // One that was there already is not ours to take away again.
                if cut {
                    went.retain(|(was, now)| !(way == Way::Replace && double.contains(was)) && !Path::new(was).exists() && Path::new(now).exists());
                    done(Back::Moved(went));
                } else {
                    // Only what lies right in the folder, and was not there before.
                    let new = |(was, now): &(String, String)| !(way == Way::Replace && double.contains(was)) && Path::new(now).parent() == Path::new(&into).components().as_path().into();
                    copied(went.into_iter().filter(new).map(|w| w.1).collect());
                }
                failed?;
                if cut && clip && let Some(_open) = Clipboard::open() {
                    let _ = EmptyClipboard();
                }
            }
            File::Delete => {
                // To the bin, without a question: it can be taken back. Windows does what is not plainly fine.
                let rest = crate::files::bin::throw(paths);
                let mut failed = Ok(());
                if !rest.is_empty() && !job::current().is_some_and(|j| j.ended()) {
                    let op = Operation::new(FOF_NOCONFIRMATION | FOF_WANTNUKEWARNING | FOFX_ADDUNDORECORD | FOFX_RECYCLEONDELETE)?;
                    for p in &rest {
                        op.op.DeleteItem(&item(p)?, None)?;
                    }
                    failed = op.perform().1;
                }
                done(Back::Deleted(paths.iter().filter(|p| !Path::new(p).exists()).cloned().collect()));
                failed?;
            }
            File::Wipe => {
                if crate::copier::may_wipe(paths) {
                    let mut wrong = crate::copier::wipe(paths, job::current().as_ref());
                    if !wrong.is_empty() {
                        let more = wrong.len() - 1;
                        let first = wrong.swap_remove(0);
                        return Err(said(if more == 0 { first } else { format!("{first} And {more} more.") }));
                    }
                } else {
                    let op = Operation::new(FILEOPERATION_FLAGS(0))?;
                    // Without the flag that keeps it: past the bin.
                    op.op.SetOperationFlags(FOF_NOCONFIRMATION | FOF_NOERRORUI | FOF_SILENT | FOFX_SHOWELEVATIONPROMPT)?;
                    for p in paths {
                        op.op.DeleteItem(&item(p)?, None)?;
                    }
                    op.perform().1?;
                }
            }
            File::EmptyNow => {
                // Ours first, which can be ended; what is left Windows sweeps without a window.
                if crate::files::bin::empty() {
                    let _ = SHEmptyRecycleBinW(None, None, SHERB_NOCONFIRMATION | SHERB_NOPROGRESSUI);
                }
            }
            File::Rename(name) => {
                if let Some(p) = paths.first() {
                    rename(p, &name)?;
                }
            }
            File::RenameMany(pairs) => {
                let (moved, failed) = crate::files::batch::execute(&pairs);
                done(Back::Moved(moved));
                if !failed.is_empty() {
                    return Err(said(crate::files::batch::failure_message(&failed)));
                }
            }
            File::Folder(into) => folder(&into)?,
        File::FolderWith(_) => {}
            File::Text(into) => {
                // Only a file that is not there yet is made.
                let made = (1..100).any(|n| {
                    let name = if n == 1 { "New text file.txt".into() } else { format!("New text file ({n}).txt") };
                    std::fs::File::create_new(Path::new(&into).join(name)).is_ok()
                });
                if !made {
                    return Err(windows::Win32::Foundation::E_ACCESSDENIED.into());
                }
            }
            File::Undo => {
                let last = DONE.lock().ok().and_then(|mut all| all.pop());
                match last {
                    Some(Back::Deleted(was)) => crate::files::bin::restore(&was)?,
                    Some(Back::Moved(all)) => {
                        if !all.is_empty() && crate::files::batch::same_folder(&all) {
                            let pairs: Vec<(String, String)> = all
                                .iter()
                                .filter_map(|(was, now)| Some((now.clone(), Path::new(was).file_name()?.to_string_lossy().into_owned())))
                                .collect();
                            let (_, failed) = crate::files::batch::execute(&pairs);
                            if !failed.is_empty() {
                                return Err(said(crate::files::batch::failure_message(&failed)));
                            }
                        } else {
                            let op = Operation::new(FOF_RENAMEONCOLLISION)?;
                            for (was, now) in &all {
                                let was = Path::new(was);
                                if let (Some(dir), Some(name)) = (was.parent(), was.file_name()) {
                                    op.op.MoveItem(&item(now)?, &item(&dir.to_string_lossy())?, &HSTRING::from(name), None)?;
                                }
                            }
                            op.perform().1?;
                        }
                    }
                    Some(Back::Made(made)) => {
                        // To the bin: something may have been written into them since.
                        let op = Operation::new(FOF_NOCONFIRMATION | FOF_WANTNUKEWARNING | FOFX_RECYCLEONDELETE)?;
                        for p in made.iter().filter(|p| Path::new(p).exists()) {
                            op.op.DeleteItem(&item(p)?, None)?;
                        }
                        op.perform().1?;
                    }
                    Some(Back::Copied(all)) => {
                        let (same, changed) = untouched(all);
                        if !same.is_empty() {
                            // To the bin, as what was pasted.
                            let op = Operation::new(FOF_NOCONFIRMATION | FOF_WANTNUKEWARNING | FOFX_RECYCLEONDELETE)?;
                            for p in &same {
                                op.op.DeleteItem(&item(p)?, None)?;
                            }
                            op.perform().1?;
                        }
                        if let Some(name) = changed {
                            return Err(said(format!("\u{201c}{name}\u{201d} was changed since it was copied and was left.")));
                        }
                    }
                    Some(Back::Changed(archive, old)) => {
                        std::fs::copy(old, archive)?;
                    }
                    Some(Back::Grouped(dir, all)) => {
                        let op = Operation::new(FOF_RENAMEONCOLLISION)?;
                        for (was, now) in all.iter().rev() {
                            let was_p = Path::new(was);
                            if let (Some(parent), Some(name)) = (was_p.parent(), was_p.file_name()) {
                                if Path::new(now).exists() {
                                    op.op.MoveItem(&item(now)?, &item(&parent.to_string_lossy())?, &HSTRING::from(name), None)?;
                                }
                            }
                        }
                        op.perform().1?;
                        let _ = std::fs::remove_dir(&dir);
                    }
                    Some(Back::Rotated(action, paths)) => {
                        if let Some(inv) = action.inverse() {
                            for p in &paths {
                                crate::files::picture::apply_one(Path::new(p), inv)?;
                            }
                        }
                    }
                    None => {}
                }
            }
            File::Properties => {
                if let Some(p) = paths.first() {
                    shown(p, w!("properties"))?;
                }
            }
            File::OpenWith => {
                if let Some(p) = paths.first() {
                    shown(p, w!("openas"))?;
                }
            }
            File::Administrator => {
                if let Some(p) = paths.first() {
                    shown(p, w!("runas"))?;
                }
            }
        }
    }
    Ok(())
}

fn said(words: String) -> Error {
    Error::new(windows::Win32::Foundation::E_FAIL, words)
}

/// Why something could not be done to `what`, in our words.
pub fn why(code: HRESULT, what: &str) -> String {
    match code.0 as u32 {
        0x8007_0020 | 0x8007_0021 | 0x8027_0027 | 0x8027_0028 => format!("\u{201c}{what}\u{201d} is in use by another program."),
        0x8007_0005 | 0x8027_0021 | 0x8027_0022 => format!("You are not allowed to change \u{201c}{what}\u{201d}."),
        0x8007_0070 | 0x8027_000e | 0x8027_0032 | 0x8027_0033 => format!("There is not enough room for \u{201c}{what}\u{201d}."),
        _ => format!("That could not be done with \u{201c}{what}\u{201d}."),
    }
}

fn named_of(path: &str) -> String {
    Path::new(path).file_name().map_or_else(|| path.to_string(), |n| n.to_string_lossy().into_owned())
}

/// By the file system, which is at once; through the shell only where rights are missing, which
/// asks for them.
fn rename(path: &str, name: &str) -> Result<()> {
    let from = Path::new(path);
    let to = from.with_file_name(name);
    if from.as_os_str() == to.as_os_str() {
        return Ok(());
    }
    if name.is_empty() || name.contains(['\\', '/', ':', '*', '?', '"', '<', '>', '|']) {
        return Err(said("A name cannot have any of these: \\ / : * ? \" < > |".into()));
    }
    let (old, new) = (HSTRING::from(from), HSTRING::from(to.as_path()));
    // SAFETY: two paths that outlive the calls. Without flags nothing is ever written over.
    match unsafe { MoveFileW(&old, &new) } {
        Ok(()) => {
            let what = if to.is_dir() { SHCNE_RENAMEFOLDER } else { SHCNE_RENAMEITEM };
            // SAFETY: as above.
            unsafe { SHChangeNotify(what, SHCNF_PATHW, Some(old.as_ptr().cast()), Some(new.as_ptr().cast())) };
        }
        Err(e) if e.code() == ERROR_ACCESS_DENIED.to_hresult() => {
            let op = Operation::new(FILEOPERATION_FLAGS(0))?;
            // SAFETY: shell calls of this thread's apartment.
            unsafe { op.op.RenameItem(&item(path)?, &HSTRING::from(name), None)? };
            op.perform().1?;
        }
        Err(e) if e.code() == ERROR_ALREADY_EXISTS.to_hresult() => return Err(said(format!("There is something with the name \u{201c}{name}\u{201d} already."))),
        Err(e) => return Err(said(why(e.code(), &named_of(path)))),
    }
    if to.exists() {
        done(Back::Moved(vec![(path.to_string(), to.to_string_lossy().into_owned())]));
    }
    Ok(())
}

/// A new folder with the first name that is free.
fn folder(into: &str) -> Result<()> {
    for n in 1..1000 {
        let name = if n == 1 { "New folder".into() } else { format!("New folder ({n})") };
        match std::fs::create_dir(Path::new(into).join(&name)) {
            Ok(()) => return Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
            // The shell asks for the rights it takes.
            Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied => {
                let op = Operation::new(FOF_RENAMEONCOLLISION)?;
                // SAFETY: shell calls of this thread's apartment.
                unsafe { op.op.NewItem(&item(into)?, 0x10, w!("New folder"), None, None)? };
                return op.perform().1;
            }
            Err(e) => return Err(e.into()),
        }
    }
    Err(said("That folder is full of new folders.".into()))
}

/// Creates a new folder in `into`, moves `paths` into it, records one undo step,
/// and returns the new folder's path.
fn folder_with(into: &str, paths: &[String]) -> Result<String> {
    let dir_path = (1..1000)
        .find_map(|n| {
            let name = if n == 1 { "New folder".into() } else { format!("New folder ({n})") };
            let candidate = Path::new(into).join(name);
            match std::fs::create_dir(&candidate) {
                Ok(()) => Some(Ok(candidate)),
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => None,
                Err(e) => Some(Err(e)),
            }
        })
        .ok_or_else(|| said("That folder is full of new folders.".into()))?
        .map_err(Error::from)?;
    let dir_s = dir_path.to_string_lossy().into_owned();
    let op = Operation::new(FOF_RENAMEONCOLLISION)?;
    // SAFETY: shell calls of this thread's apartment.
    unsafe {
        let to = item(&dir_s)?;
        for p in paths {
            if !p.eq_ignore_ascii_case(&dir_s) {
                op.op.MoveItem(&item(p)?, &to, None, None)?;
            }
        }
    }
    let (moved, failed) = op.perform();
    let moved: Vec<(String, String)> = moved
        .into_iter()
        .filter(|(was, now)| !Path::new(was).exists() && Path::new(now).exists())
        .collect();
    if !moved.is_empty() || failed.is_ok() {
        done(Back::Grouped(dir_s.clone(), moved));
    }
    failed?;
    Ok(dir_s)
}

/// A verb of the shell that shows a window: this thread serves it until it closes.
unsafe fn shown(path: &str, verb: windows_core::PCWSTR) -> Result<()> {
    use windows::Win32::UI::WindowsAndMessaging::*;
    // SAFETY: the strings outlive the call; the loop is of this thread and ends by itself.
    unsafe {
        let path = HSTRING::from(path);
        let mut info = SHELLEXECUTEINFOW {
            cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
            fMask: SEE_MASK_INVOKEIDLIST,
            lpVerb: verb,
            lpFile: windows_core::PCWSTR(path.as_ptr()),
            nShow: SW_SHOWNORMAL.0,
            ..Default::default()
        };
        ShellExecuteExW(&mut info)?;
        // The sheet of properties lives on this thread.
        let thread = windows::Win32::System::Threading::GetCurrentThreadId();
        let mut msg = MSG::default();
        let mut quiet = 0;
        while quiet < 20 {
            while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
            let mut seen = false;
            let _ = EnumThreadWindows(thread, Some(any), windows::Win32::Foundation::LPARAM(&raw mut seen as isize));
            quiet = if seen { 0 } else { quiet + 1 };
            let _ = MsgWaitForMultipleObjects(None, false, 200, QS_ALLINPUT);
        }
    }
    Ok(())
}

unsafe extern "system" fn any(h: HWND, seen: windows::Win32::Foundation::LPARAM) -> windows_core::BOOL {
    // SAFETY: the bool of the caller, alive during the enumeration.
    unsafe {
        if windows::Win32::UI::WindowsAndMessaging::IsWindowVisible(h).as_bool() {
            *(seen.0 as *mut bool) = true;
        }
    }
    true.into()
}

/// Files that were let go of over a folder: moved on the same drive, copied to another one, as Windows
/// does it. `copy`: always copied.
pub fn moves(files: &[String], into: &str, copy: bool) -> bool {
    let drive = |p: &str| p.get(..2).map(str::to_lowercase);
    // Into an archive everything is copied.
    let archive = crate::files::zip::inside::split(into).is_some();
    !copy && !archive && files.first().is_some_and(|f| drive(f) == drive(into))
}

pub struct Clipboard;

impl Clipboard {
    pub fn open() -> Option<Self> {
        for _ in 0..10 {
            // SAFETY: closed when this is dropped.
            if unsafe { OpenClipboard(None) }.is_ok() {
                return Some(Self);
            }
            std::thread::sleep(std::time::Duration::from_millis(15));
        }
        None
    }
}

impl Drop for Clipboard {
    fn drop(&mut self) {
        // SAFETY: opened by `open`.
        let _ = unsafe { CloseClipboard() };
    }
}

fn effect() -> u32 {
    named("Preferred DropEffect")
}

/// A kind of thing on the clipboard by its name.
pub fn named(name: &str) -> u32 {
    // SAFETY: a string that outlives the call.
    unsafe { RegisterClipboardFormatW(&HSTRING::from(name)) }
}

/// Hands a block to the open clipboard.
unsafe fn give(format: u32, bytes: &[u8]) {
    // SAFETY: a block of the right size, written before it is given away.
    unsafe {
        let Ok(block) = GlobalAlloc(GMEM_MOVEABLE, bytes.len()) else { return };
        let to = GlobalLock(block).cast::<u8>();
        if !to.is_null() {
            to.copy_from_nonoverlapping(bytes.as_ptr(), bytes.len());
            let _ = GlobalUnlock(block);
            let _ = SetClipboardData(format, Some(HANDLE(block.0)));
        }
    }
}

/// A picture for whatever takes one: as a PNG, and in the way every program knows.
pub fn give_picture(png: &[u8], w: u32, h: u32, bgra: &[u8]) {
    let head = BITMAPINFOHEADER { biSize: size_of::<BITMAPINFOHEADER>() as u32, biWidth: w as i32, biHeight: h as i32, biPlanes: 1, biBitCount: 32, biCompression: BI_RGB.0, biSizeImage: w * h * 4, ..Default::default() };
    let first = size_of::<BITMAPINFOHEADER>();
    // SAFETY: the bytes of a plain structure; a block of our own, cleared and as large as the slice over it,
    // which goes to the clipboard or is freed; a clipboard that is open.
    unsafe {
        // Written where the clipboard takes it from: a second one beside it would be 16 MB for two screens.
        let plain = GlobalAlloc(GMEM_MOVEABLE | GMEM_ZEROINIT, first + bgra.len()).ok().filter(|block| {
            let to = GlobalLock(*block).cast::<u8>();
            if to.is_null() {
                let _ = GlobalFree(Some(*block));
                return false;
            }
            let all = std::slice::from_raw_parts_mut(to, first + bgra.len());
            all[..first].copy_from_slice(std::slice::from_raw_parts((&raw const head).cast::<u8>(), first));
            upended(bgra, w as usize, &mut all[first..]);
            let _ = GlobalUnlock(*block);
            true
        });
        // Another program may hold it for a moment.
        for _ in 0..20 {
            if let Some(_open) = Clipboard::open() {
                let _ = EmptyClipboard();
                give(RegisterClipboardFormatW(w!("PNG")), png);
                if let Some(block) = plain
                    && SetClipboardData(CF_DIB, Some(HANDLE(block.0))).is_err()
                {
                    let _ = GlobalFree(Some(block));
                }
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(15));
        }
        if let Some(block) = plain {
            let _ = GlobalFree(Some(block));
        }
    }
}

/// The rows of a picture `w` wide with the lowest one first; what is clear is white there.
fn upended(bgra: &[u8], w: usize, to: &mut [u8]) {
    for (row, to) in bgra.chunks_exact(w * 4).rev().zip(to.chunks_exact_mut(w * 4)) {
        for (p, to) in row.chunks_exact(4).zip(to.chunks_exact_mut(4)) {
            let a = u32::from(p[3]);
            (0..3).for_each(|i| to[i] = ((u32::from(p[i]) * a + 255 * (255 - a)) / 255) as u8);
            to[3] = 255;
        }
    }
}

pub fn say(words: &str) {
    let words: Vec<u16> = words.encode_utf16().chain([0]).collect();
    // SAFETY: a clipboard that is open, and the bytes of numbers.
    unsafe {
        if let Some(_open) = Clipboard::open() {
            let _ = EmptyClipboard();
            give(CF_UNICODETEXT, words.align_to::<u8>().1);
        }
    }
}

fn put(paths: &[String], cut: bool) {
    let mut names: Vec<u16> = paths.iter().flat_map(|p| p.encode_utf16().chain([0])).collect();
    names.push(0);
    let head = DROPFILES { pFiles: size_of::<DROPFILES>() as u32, pt: POINT::default(), fNC: false.into(), fWide: true.into() };
    // SAFETY: the bytes of a plain structure and of numbers.
    unsafe {
        let mut bytes = std::slice::from_raw_parts((&raw const head).cast::<u8>(), size_of::<DROPFILES>()).to_vec();
        bytes.extend_from_slice(names.align_to::<u8>().1);
        if let Some(_open) = Clipboard::open() {
            let _ = EmptyClipboard();
            give(CF_HDROP, &bytes);
            give(effect(), &(if cut { 2u32 } else { 5 }).to_le_bytes());
        }
    }
}

/// Whether there is something to paste: files, or what files can be made of.
pub fn ready() -> bool {
    files() || crate::brought::ready()
}

pub fn files() -> bool {
    // SAFETY: a plain query.
    unsafe { IsClipboardFormatAvailable(CF_HDROP) }.is_ok()
}

/// The files on the clipboard, and whether they are to be moved.
fn taken() -> Option<(Vec<String>, bool)> {
    let _open = Clipboard::open()?;
    // SAFETY: the clipboard's own blocks, read while it is open.
    unsafe {
        let drop = HDROP(GetClipboardData(CF_HDROP).ok()?.0);
        let n = DragQueryFileW(drop, u32::MAX, None);
        let files = (0..n)
            .map(|i| {
                let mut name = vec![0u16; DragQueryFileW(drop, i, None) as usize + 1];
                let len = DragQueryFileW(drop, i, Some(&mut name)) as usize;
                String::from_utf16_lossy(&name[..len])
            })
            .collect();
        let cut = GetClipboardData(effect()).ok().is_some_and(|h| {
            let block = HGLOBAL(h.0);
            let at = GlobalLock(block).cast::<u32>();
            let cut = !at.is_null() && *at & 2 != 0;
            let _ = GlobalUnlock(block);
            cut
        });
        Some((files, cut))
    }
}

#[cfg(test)]
mod tests {
    /// What was done is one list: the tests that do things take turns, and each starts with it empty.
    fn turn() -> std::sync::MutexGuard<'static, ()> {
        static TURN: std::sync::Mutex<()> = std::sync::Mutex::new(());
        let turn = TURN.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        super::DONE.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clear();
        turn
    }

    #[test]
    fn a_picture_stands_on_its_head_for_the_clipboard() {
        let px = [[1, 2, 3, 255], [4, 5, 6, 255], [7, 8, 9, 255], [10, 11, 12, 0]].concat();
        let mut to = vec![0; 16];
        super::upended(&px, 2, &mut to);
        assert_eq!(to, [[7, 8, 9, 255], [255, 255, 255, 255], [1, 2, 3, 255], [4, 5, 6, 255]].concat());
        super::upended(&[0, 0, 0, 51], 1, &mut to[..4]);
        assert_eq!(to[..4], [204, 204, 204, 255], "a fifth of black over white");
    }

    /// A window that shows and asks: names that are taken are asked about, each answer does what it
    /// says, and a large copy tells how far it is and ends when it is told to.
    #[test]
    fn asks_tells_and_ends() {
        let _turn = turn();
        use super::*;
        // SAFETY: COM of this thread, balanced at the end.
        unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok().unwrap() };
        let dir = std::env::temp_dir().join(format!("meniscus-asks-{}", std::process::id()));
        let to = dir.join("to");
        std::fs::create_dir_all(&to).unwrap();
        let s = |p: &Path| p.to_string_lossy().into_owned();
        let read = |n: &str| std::fs::read_to_string(to.join(n)).unwrap_or_default();
        std::fs::write(dir.join("a.txt"), "new").unwrap();
        std::fs::write(dir.join("b.txt"), "other").unwrap();
        std::fs::write(to.join("a.txt"), "old").unwrap();
        let (send, got) = std::sync::mpsc::channel();
        let post = Post { to: 0, send };
        let files = [s(&dir.join("a.txt")), s(&dir.join("b.txt"))];
        let put = |way, files: &[String]| perform(File::Put(s(&to), false), files, way, false, Some(&post)).unwrap();
        put(Way::Ask, &files);
        let Ok(Got::Clash(File::Put(_, false), all, taken, false)) = got.try_recv() else { panic!("not asked") };
        assert_eq!((all.len(), taken), (2, vec![files[0].clone()]));
        assert!(read("a.txt") == "old" && !to.join("b.txt").exists());
        put(Way::Skip, &files);
        assert!(read("a.txt") == "old" && read("b.txt") == "other");
        put(Way::Both, &files[..1]);
        assert!(read("a.txt") == "old" && std::fs::read_dir(&to).unwrap().count() == 3);
        put(Way::Replace, &files[..1]);
        assert_eq!(read("a.txt"), "new");
        // Held by us at its first progress, so it cannot be through before it is looked at.
        let large = dir.join("large.bin");
        std::fs::write(&large, vec![7u8; 64 << 20]).unwrap();
        got.try_iter().count();
        crate::job::HOLD.set(true);
        let (seen, ended) = std::thread::scope(|t| {
            let watch = t.spawn(move || {
                let wait = std::time::Duration::from_secs(20);
                let job = loop {
                    if let Got::Job(j) = got.recv_timeout(wait).expect("no job") {
                        break j;
                    }
                };
                let since = std::time::Instant::now();
                while !job.paused() && !job.is_over() && since.elapsed() < wait {
                    std::thread::sleep(std::time::Duration::from_millis(5));
                }
                assert_eq!(windows_own(), None);
                let seen = job.part();
                job.end();
                (seen, job.ended())
            });
            let _ = perform(File::Put(s(&to), false), &[s(&large)], Way::Ask, false, Some(&post));
            watch.join().unwrap()
        });
        crate::job::HOLD.set(false);
        let whole = to.join("large.bin").exists();
        std::fs::remove_dir_all(&dir).unwrap();
        // SAFETY: as above.
        unsafe { CoUninitialize() };
        assert!(seen.is_some_and(|p| p > 0.0 && p < 1.0), "never told how far it is: {seen:?}");
        assert!(ended && !whole, "did not end");
    }

    use super::*;

    /// A window of Windows' own of this process: its progress, its questions, its errors.
    fn windows_own() -> Option<String> {
        use windows::Win32::UI::WindowsAndMessaging::*;
        unsafe extern "system" fn one(h: HWND, to: windows::Win32::Foundation::LPARAM) -> windows_core::BOOL {
            // SAFETY: queries, and the string of the caller, alive during the enumeration.
            unsafe {
                let (mut pid, mut class) = (0, [0u16; 64]);
                GetWindowThreadProcessId(h, Some(&mut pid));
                let n = GetClassNameW(h, &mut class).max(0) as usize;
                let class = String::from_utf16_lossy(&class[..n]);
                if pid == std::process::id() && IsWindowVisible(h).as_bool() && ["OperationStatusWindow", "#32770"].contains(&class.as_str()) {
                    *(to.0 as *mut Option<String>) = Some(class);
                }
            }
            true.into()
        }
        let mut found = None;
        // SAFETY: as above.
        let _ = unsafe { EnumWindows(Some(one), windows::Win32::Foundation::LPARAM(&raw mut found as isize)) };
        found
    }

    /// Renaming is at once and never writes over; where nobody can ask, both are kept and both come
    /// back; what cannot be done is said in our words, and Windows shows nothing.
    #[test]
    fn done_without_a_window_of_windows() {
        let _turn = turn();
        use std::os::windows::fs::OpenOptionsExt;
        // SAFETY: COM of the test's thread.
        let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
        let dir = std::env::temp_dir().join(format!("meniscus-quiet-{}", std::process::id()));
        let to = dir.join("to");
        std::fs::create_dir_all(&to).unwrap();
        let s = |p: &Path| p.to_string_lossy().into_owned();
        let read = |p: &Path| std::fs::read_to_string(p).unwrap_or_default();
        let (a, b) = (dir.join("a.txt"), dir.join("b.txt"));
        std::fs::write(&a, "a").unwrap();
        std::fs::write(&b, "b").unwrap();
        let (send, _got) = std::sync::mpsc::channel();
        let post = Post { to: 0, send };
        let go = |what, path: &Path, way| perform(what, &[s(path)], way, false, Some(&post));
        let why = go(File::Rename("b.txt".into()), &a, Way::Ask).unwrap_err().message();
        assert!(why.contains("already") && read(&a) == "a" && read(&b) == "b", "{why}");
        assert!(go(File::Rename("x:y".into()), &a, Way::Ask).is_err() && a.exists());
        go(File::Rename("A.txt".into()), &a, Way::Ask).unwrap();
        assert!(std::fs::read_dir(&dir).unwrap().flatten().any(|e| e.file_name() == "A.txt"));
        // Onto one of the same name: both stay, and undo brings the moved one back.
        std::fs::write(to.join("b.txt"), "old").unwrap();
        go(File::Put(s(&to), true), &b, Way::Both).unwrap();
        assert!(!b.exists() && read(&to.join("b.txt")) == "old" && std::fs::read_dir(&to).unwrap().count() == 2);
        go(File::Undo, &b, Way::Ask).unwrap();
        assert!(read(&b) == "b" && std::fs::read_dir(&to).unwrap().count() == 1);
        // Held by someone.
        let held = std::fs::OpenOptions::new().read(true).share_mode(0).open(&b).unwrap();
        let why = go(File::Put(s(&to), true), &b, Way::Both).unwrap_err().message();
        assert!(why.contains("in use") && why.contains("b.txt"), "{why}");
        let why = go(File::Rename("c.txt".into()), &b, Way::Ask).unwrap_err().message();
        assert!(why.contains("in use"), "{why}");
        drop(held);
        assert_eq!(windows_own(), None);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// Without the clipboard, which is the user's.
    #[test]
    fn a_file_is_renamed_and_a_folder_made() {
        let _turn = turn();
        // SAFETY: COM of the test's thread.
        let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
        let dir = std::env::temp_dir().join(format!("meniscus-ops-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let a = dir.join("a.txt");
        std::fs::write(&a, "x").unwrap();
        let s = |p: &Path| p.to_string_lossy().into_owned();
        perform(File::Rename("b.txt".into()), &[s(&a)], Way::Ask, false, None).unwrap();
        assert!(dir.join("b.txt").exists() && !a.exists());
        perform(File::Folder(s(&dir)), &[], Way::Ask, false, None).unwrap();
        assert!(dir.join("New folder").is_dir());
        perform(File::Text(s(&dir)), &[], Way::Ask, false, None).unwrap();
        perform(File::Text(s(&dir)), &[], Way::Ask, false, None).unwrap();
        assert!(dir.join("New text file.txt").is_file() && dir.join("New text file (2).txt").is_file());
        // Each of these can be taken back, the last one first.
        assert_eq!(undoes(), Some("Undo rename"));
        let text = dir.join("b.txt").to_string_lossy().into_owned();
        perform(File::Delete, &vec![text.clone()], Way::Ask, false, None).unwrap();
        assert!(!dir.join("b.txt").exists());
        assert_eq!(undoes(), Some("Undo delete"));
        perform(File::Undo, &Vec::new(), Way::Ask, false, None).unwrap();
        assert!(dir.join("b.txt").exists());
        perform(File::Put(dir.join("New folder").to_string_lossy().into_owned(), true), &vec![text], Way::Ask, false, None).unwrap();
        assert!(dir.join("New folder").join("b.txt").exists());
        assert_eq!(undoes(), Some("Undo move"));
        perform(File::Undo, &Vec::new(), Way::Ask, false, None).unwrap();
        perform(File::Undo, &Vec::new(), Way::Ask, false, None).unwrap();
        assert!(dir.join("a.txt").exists() && undoes().is_none());
        std::fs::remove_file(dir.join("a.txt")).unwrap();
        for made in ["New text file.txt", "New text file (2).txt"] {
            std::fs::remove_file(dir.join(made)).unwrap();
        }
        std::fs::remove_dir(dir.join("New folder")).unwrap();
        std::fs::remove_dir(&dir).unwrap();
    }

    #[test]
    fn new_folder_with_items_undoes_in_one_step() {
        let _turn = turn();
        // SAFETY: COM of this thread.
        let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
        let dir = std::env::temp_dir().join(format!("meniscus-group-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let a = dir.join("one.txt");
        let b = dir.join("two.txt");
        std::fs::write(&a, "1").unwrap();
        std::fs::write(&b, "2").unwrap();
        let s = |p: &Path| p.to_string_lossy().into_owned();
        perform(File::FolderWith(s(&dir)), &[s(&a), s(&b)], Way::Ask, false, None).unwrap();
        let made = dir.join("New folder");
        assert!(made.is_dir());
        assert!(made.join("one.txt").exists() && made.join("two.txt").exists());
        assert!(!a.exists() && !b.exists());
        assert_eq!(undoes(), Some("Undo new folder"));
        perform(File::Undo, &[], Way::Ask, false, None).unwrap();
        assert!(a.exists() && b.exists() && !made.exists());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}

/// How many things lie in the bin of all drives, and how large they are.
pub fn in_bin() -> (u64, u64) {
    let mut info = SHQUERYRBINFO { cbSize: size_of::<SHQUERYRBINFO>() as u32, ..Default::default() };
    // SAFETY: a query into a sized local.
    let _ = unsafe { SHQueryRecycleBinW(windows_core::PCWSTR::null(), &mut info) };
    (info.i64NumItems.max(0) as u64, info.i64Size.max(0) as u64)
}

#[cfg(test)]
mod undo_tests {
    use super::*;

    /// Without the bin: what Undo of a copy would take away.
    #[test]
    fn only_what_is_as_it_was_made_is_taken() {
        let dir = std::env::temp_dir().join(format!("meniscus-untouched-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("d")).unwrap();
        std::fs::write(dir.join("a"), "a").unwrap();
        std::fs::write(dir.join("b"), "b").unwrap();
        let s = |n: &str| dir.join(n).to_string_lossy().into_owned();
        let all: Vec<(String, u64)> = ["a", "b", "d"].iter().map(|n| (s(n), crate::copier::stamp(&dir.join(n)).unwrap())).collect();
        std::fs::write(dir.join("d").join("mine"), "mine").unwrap();
        std::fs::remove_file(dir.join("b")).unwrap();
        assert_eq!(untouched(all), (vec![s("a")], Some("d".into())));
        std::fs::remove_dir_all(dir).unwrap();
    }
}

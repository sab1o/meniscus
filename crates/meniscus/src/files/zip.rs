//! Files into an archive and out of it. ZIP is written and read here: the archiver that comes with
//! Windows falls over names with letters of another language. It does read the other kinds.

pub mod inside;
mod joined;
mod other;

use super::folder::{Got, Post};
use crate::job::{self, Counted, Job};
use flate2::{CrcWriter, read::DeflateDecoder};
use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::io::{BufReader, BufWriter, Error, Read, Result, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use std::sync::mpsc::{SyncSender, sync_channel};
use std::sync::{Condvar, Mutex, MutexGuard, OnceLock};
use std::time::{Duration, SystemTime};
use ui::Icon;
use windows::Win32::Foundation::{ERROR_CANCELLED, FILETIME, HWND};
use windows::Win32::Globalization::{CP_OEMCP, MULTI_BYTE_TO_WIDE_CHAR_FLAGS, MultiByteToWideChar};
use windows::Win32::Storage::FileSystem::{FILE_ATTRIBUTE_HIDDEN, FileTimeToLocalFileTime, LocalFileTimeToFileTime, SetFileAttributesW};
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize};
use windows::Win32::System::WindowsProgramming::{DosDateTimeToFileTime, FileTimeToDosDateTime};
use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
use windows::Win32::UI::Shell::{FOS_FORCEFILESYSTEM, FOS_PICKFOLDERS, FileOpenDialog, FileSaveDialog, IFileDialog, IShellItem, SHCreateItemFromParsingName, SIGDN_FILESYSPATH};
use windows_core::{HSTRING, w};

const LOCAL: u32 = 0x0403_4b50;
const CENTRAL: u32 = 0x0201_4b50;
const END: u32 = 0x0605_4b50;
const END64: u32 = 0x0606_4b50;
const FIND64: u32 = 0x0706_4b50;
/// Names are UTF-8.
const UTF8: u16 = 1 << 11;
const FULL: u32 = u32::MAX;
/// 100 ns steps from the year 1601 to 1970.
const EPOCH: u64 = 116_444_736_000_000_000;

/// What a menu can have done with files.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum How {
    /// Into a ZIP beside them.
    Pack,
    /// The same, but the name, the place and the kind are asked for.
    PackTo,
    /// Out of an archive, right beside it.
    Here,
    /// Into a new folder beside it that is called like it.
    Folder,
    /// Into a folder that is asked for.
    OutTo,
}

/// The one row for it in the menu of something, everywhere the same: an archive is taken apart, anything else is packed.
pub fn row(archive: bool) -> (Icon, &'static str) {
    (Icon::Zip, if archive { "Extract" } else { "Compress" })
}

/// What lies behind that row.
pub fn offers(archive: bool) -> &'static [(Icon, &'static str, How)] {
    if archive {
        &[(Icon::Down, "Here", How::Here), (Icon::Folder, "To a new folder", How::Folder), (Icon::Open, "Choose where\u{2026}", How::OutTo)]
    } else {
        &[(Icon::Zip, "To ZIP", How::Pack), (Icon::Open, "Choose type and place\u{2026}", How::PackTo)]
    }
}

/// The way a command of ours is named after, as `meniscus:here`.
pub fn said(verb: &str) -> Option<How> {
    let all = [How::Pack, How::PackTo, How::Here, How::Folder, How::OutTo];
    all.into_iter().find(|h| verb.eq_ignore_ascii_case(&format!("meniscus:{h:?}")))
}

/// Whether all of these are archives, by their names.
pub fn archives<S: AsRef<str>>(paths: &[S]) -> bool {
    !paths.is_empty() && paths.iter().all(|p| known(&super::folder::ending(p.as_ref())))
}

/// Whether it can be taken apart.
pub fn known(ext: &str) -> bool {
    matches!(ext, "zip" | "7z" | "rar" | "tar" | "gz" | "tgz" | "bz2" | "tbz2" | "xz" | "txz" | "zst" | "cab")
}

/// `name` in `dir`, or `name 2` and so on where that is taken.
fn free(dir: &Path, stem: &str, ending: &str) -> PathBuf {
    (1..).map(|n| dir.join(if n == 1 { format!("{stem}{ending}") } else { format!("{stem} {n}{ending}") })).find(|p| !p.exists()).unwrap_or_default()
}

fn stem(p: &Path) -> String {
    let s = if p.is_dir() { p.file_name() } else { p.file_stem() }.map_or_else(|| "Archive".into(), |s| s.to_string_lossy().into_owned());
    s.strip_suffix(".tar").map_or(s.clone(), str::to_string)
}

fn wrong(why: &str) -> Error {
    Error::other(why.to_string())
}

fn dos(t: SystemTime) -> (u16, u16) {
    let ticks = t.duration_since(SystemTime::UNIX_EPOCH).map_or(0, |d| d.as_nanos() as u64 / 100) + EPOCH;
    let (utc, mut here) = (FILETIME { dwLowDateTime: ticks as u32, dwHighDateTime: (ticks >> 32) as u32 }, FILETIME::default());
    let (mut date, mut time) = (0x21, 0);
    // SAFETY: plain sums on local values. A time it cannot say stays the first of 1980.
    unsafe {
        let _ = FileTimeToLocalFileTime(&utc, &mut here).and_then(|()| FileTimeToDosDateTime(&here, &mut date, &mut time));
    }
    (date, time)
}

fn undos(date: u16, time: u16) -> Option<SystemTime> {
    let (mut here, mut utc) = (FILETIME::default(), FILETIME::default());
    // SAFETY: as above.
    unsafe { DosDateTimeToFileTime(date, time, &mut here).and_then(|()| LocalFileTimeToFileTime(&here, &mut utc)).ok()? };
    let ticks = (u64::from(utc.dwHighDateTime) << 32 | u64::from(utc.dwLowDateTime)).checked_sub(EPOCH)?;
    Some(SystemTime::UNIX_EPOCH + Duration::from_nanos(ticks * 100))
}

// ---- in

struct Entry {
    name: String,
    how: u16,
    crc: u32,
    packed: u64,
    size: u64,
    at: u64,
    when: (u16, u16),
    dir: bool,
}

struct Writer<W: Write + Seek> {
    out: W,
    list: Vec<Entry>,
}

fn n16(v: &mut Vec<u8>, all: &[u16]) {
    all.iter().for_each(|n| v.extend(n.to_le_bytes()));
}

fn n32(v: &mut Vec<u8>, all: &[u32]) {
    all.iter().for_each(|n| v.extend(n.to_le_bytes()));
}

fn n64(v: &mut Vec<u8>, all: &[u64]) {
    all.iter().for_each(|n| v.extend(n.to_le_bytes()));
}

impl<W: Write + Seek> Writer<W> {
    fn local(&mut self, e: &Entry) -> Result<()> {
        self.header(e, e.size > SMALL || e.packed >= u64::from(FULL))
    }

    /// Streamed entries need room to patch both sizes. Buffered entries already know them.
    fn header(&mut self, e: &Entry, streamed: bool) -> Result<()> {
        let mut v = Vec::with_capacity(64 + e.name.len());
        n32(&mut v, &[LOCAL]);
        n16(&mut v, &[if streamed { 45 } else { 20 }, UTF8, e.how, e.when.1, e.when.0]);
        n32(&mut v, &[e.crc]);
        n32(&mut v, &if streamed { [FULL, FULL] } else { [e.packed as u32, e.size as u32] });
        n16(&mut v, &[e.name.len() as u16, if streamed { 20 } else { 0 }]);
        v.extend(e.name.as_bytes());
        if streamed {
            n16(&mut v, &[1, 16]);
            n64(&mut v, &[e.size, e.packed]);
        }
        self.out.write_all(&v)
    }

    fn dir(&mut self, name: String, when: (u16, u16)) -> Result<()> {
        let e = Entry { name, how: 0, crc: 0, packed: 0, size: 0, at: self.out.stream_position()?, when, dir: true };
        self.local(&e)?;
        self.list.push(e);
        Ok(())
    }

    /// A file whose contents are packed already.
    fn whole(&mut self, name: String, p: Packed) -> Result<()> {
        let e = Entry { name, how: p.how, crc: p.crc, packed: p.bytes.len() as u64, size: p.size, at: self.out.stream_position()?, when: p.when, dir: false };
        self.local(&e)?;
        self.out.write_all(&p.bytes)?;
        self.list.push(e);
        Ok(())
    }

    /// A large file, packed on its way into the archive.
    fn large(&mut self, name: String, file: File) -> Result<()> {
        let at = self.out.stream_position()?;
        let mut e = Entry { how: how(&name), name, crc: 0, packed: 0, size: 0, at, when: dos(file.metadata()?.modified().unwrap_or(SystemTime::UNIX_EPOCH)), dir: false };
        self.header(&e, true)?;
        let start = self.out.stream_position()?;
        (e.size, e.crc) = if e.how == 0 { store(file, &mut self.out)? } else { spread(file, &mut self.out)? };
        let end = self.out.stream_position()?;
        e.packed = end - start;
        self.out.seek(SeekFrom::Start(at))?;
        self.header(&e, true)?;
        self.out.seek(SeekFrom::Start(end))?;
        self.list.push(e);
        Ok(())
    }

    fn finish(mut self) -> Result<()> {
        let start = self.out.stream_position()?;
        for e in &self.list {
            let mut v = Vec::with_capacity(80 + e.name.len());
            n32(&mut v, &[CENTRAL]);
            let big = e.size > SMALL || e.packed >= u64::from(FULL) || e.at >= u64::from(FULL);
            n16(&mut v, &[45, if big { 45 } else { 20 }, UTF8, e.how, e.when.1, e.when.0]);
            n32(&mut v, &[e.crc]);
            n32(&mut v, &if big { [FULL, FULL] } else { [e.packed as u32, e.size as u32] });
            n16(&mut v, &[e.name.len() as u16, if big { 28 } else { 0 }, 0, 0, 0]);
            n32(&mut v, &[if e.dir { 0x10 } else { 0x20 }, if big { FULL } else { e.at as u32 }]);
            v.extend(e.name.as_bytes());
            if big {
                n16(&mut v, &[1, 24]);
                n64(&mut v, &[e.size, e.packed, e.at]);
            }
            self.out.write_all(&v)?;
        }
        let end = self.out.stream_position()?;
        let n = self.list.len() as u64;
        let mut v = Vec::new();
        if n < u64::from(u16::MAX) && end < u64::from(FULL) {
            n32(&mut v, &[END]);
            n16(&mut v, &[0, 0, n as u16, n as u16]);
            n32(&mut v, &[(end - start) as u32, start as u32]);
            n16(&mut v, &[0]);
            self.out.write_all(&v)?;
            return self.out.flush();
        }
        n32(&mut v, &[END64]);
        n64(&mut v, &[44]);
        n16(&mut v, &[45, 45]);
        n32(&mut v, &[0, 0]);
        n64(&mut v, &[n, n, end - start, start]);
        n32(&mut v, &[FIND64, 0]);
        n64(&mut v, &[end]);
        n32(&mut v, &[1, END]);
        n16(&mut v, &[0, 0, u16::MAX, u16::MAX]);
        n32(&mut v, &[FULL, FULL]);
        n16(&mut v, &[0]);
        self.out.write_all(&v)?;
        self.out.flush()
    }
}

/// What is packed already gets no smaller, only later.
fn how(name: &str) -> u16 {
    let ext = super::folder::ending(name);
    let packed = matches!(ext.as_str(), "jpg" | "jpeg" | "png" | "webp" | "gif" | "heic" | "mp4" | "mkv" | "mov" | "webm" | "mp3" | "m4a" | "aac" | "ogg" | "flac" | "docx" | "xlsx" | "pptx" | "jar" | "apk") || known(&ext);
    if packed { 0 } else { 8 }
}

/// libdeflate's usual level, for all files. See `benchmarks/methodology/zip.md`.
fn compressor() -> libdeflater::Compressor {
    libdeflater::Compressor::new(libdeflater::CompressionLvl::default())
}

/// So much of a large file is packed by itself.
const PART: usize = 1 << 20;

/// A part of a large file on its way: what it was, what it became, its sum, and whether it is the last one.
#[derive(Default)]
struct Part {
    plain: Vec<u8>,
    packed: Vec<u8>,
    sum: flate2::Crc,
    last: bool,
}

impl Part {
    fn pack(&mut self, with: &mut libdeflater::Compressor, joiner: &mut joined::Joiner) -> Result<()> {
        self.sum = flate2::Crc::new();
        self.sum.update(&self.plain);
        self.packed.resize(with.deflate_compress_bound(self.plain.len()), 0);
        let n = with.deflate_compress(&self.plain, &mut self.packed).map_err(|_| wrong("not packed"))?;
        self.packed.truncate(n);
        // Each but the last ends on a whole byte, so that the next one can follow it as if one had packed them all.
        if self.last { Ok(()) } else { joiner.open(&mut self.packed).ok_or_else(|| wrong("not packed")) }
    }
}

/// Everything of a large file into `out`, packed by all cores in parts. Gives how much there was, and its sum.
fn spread(from: impl Read + Send, out: &mut impl Write) -> Result<(u64, u32)> {
    let threads = std::thread::available_parallelism().map_or(4, |n| n.get()).min(16);
    // Only so many are on their way: nobody reads on while the writing waits for an earlier one.
    let (back, empty) = sync_channel::<Part>(threads * 2);
    for _ in 0..threads * 2 {
        let _ = back.send(Part::default());
    }
    let (send, packed) = sync_channel::<(usize, Result<Part>)>(threads * 2);
    let source = Mutex::new((from, empty, 0, false));
    let next = || {
        let mut s = source.lock().unwrap_or_else(|e| e.into_inner());
        let (from, empty, i, over) = &mut *s;
        if *over {
            return None;
        }
        let mut part = empty.recv().ok()?;
        part.plain.clear();
        let read = from.by_ref().take(PART as u64).read_to_end(&mut part.plain);
        part.last = part.plain.len() < PART;
        *over = part.last || read.is_err();
        *i += 1;
        Some((*i - 1, read.map(|_| part)))
    };
    std::thread::scope(|s| {
        for _ in 0..threads {
            let (send, next) = (send.clone(), &next);
            s.spawn(move || {
                let (mut with, mut joiner) = (compressor(), joined::Joiner::default());
                while let Some((i, part)) = next() {
                    let part = part.and_then(|mut p| p.pack(&mut with, &mut joiner).map(|()| p));
                    if send.send((i, part)).is_err() {
                        break;
                    }
                }
            });
        }
        drop(send);
        // Dropped with the end of this, also when something went wrong: then the threads end too.
        let (back, packed) = (back, packed);
        // The sum counts in 32 bits only.
        let (mut early, mut sum, mut size) = (HashMap::new(), flate2::Crc::new(), 0);
        for i in 0.. {
            let part = loop {
                if let Some(part) = early.remove(&i) {
                    break part;
                }
                let (n, part) = packed.recv().map_err(|_| wrong("not packed"))?;
                early.insert(n, part);
            }?;
            out.write_all(&part.packed)?;
            sum.combine(&part.sum);
            size += part.plain.len() as u64;
            job::did(part.plain.len() as u64)?;
            if part.last {
                break;
            }
            let _ = back.send(part);
        }
        Ok((size, sum.sum()))
    })
}

/// Everything of `from` into `out`, as it is. Gives how much there was, and its sum.
fn store(mut from: impl Read, out: &mut impl Write) -> Result<(u64, u32)> {
    let mut sum = CrcWriter::new(out);
    Ok((copy(&mut from, &mut sum)?, sum.crc().sum()))
}

fn copy(from: &mut impl Read, to: &mut impl Write) -> Result<u64> {
    std::io::copy(&mut BufReader::with_capacity(1 << 17, Counted(from)), to)
}

/// Something that goes into the archive, in the order it stands there.
enum Item {
    Dir(String, (u16, u16)),
    File(PathBuf, String),
}

fn gather(path: PathBuf, name: String, out: &mut Vec<Item>) -> Result<()> {
    let meta = std::fs::symlink_metadata(&path)?;
    let when = dos(meta.modified().unwrap_or(SystemTime::UNIX_EPOCH));
    if meta.is_file() {
        job::more(meta.len());
    }
    below_of(path, name, meta.file_type(), when, out)
}

fn below_of(path: PathBuf, name: String, kind: std::fs::FileType, when: (u16, u16), out: &mut Vec<Item>) -> Result<()> {
    // A link leads out of here, or around in a circle.
    if kind.is_symlink() {
        return Ok(());
    }
    let name = if kind.is_dir() { name + "/" } else { name };
    if name.len() > u16::MAX as usize {
        return Err(wrong("a name is too long"));
    }
    if !kind.is_dir() {
        out.push(Item::File(path, name));
        return Ok(());
    }
    out.push(Item::Dir(name.clone(), when));
    for child in std::fs::read_dir(&path)? {
        let child = child?;
        let (kind, name) = (child.file_type()?, format!("{name}{}", child.file_name().to_string_lossy()));
        if kind.is_dir() {
            gather(child.path(), name, out)?;
        } else {
            // Known from the folder: the file is not opened for it.
            job::more(child.metadata().map_or(0, |m| m.len()));
            below_of(child.path(), name, kind, (0, 0), out)?;
        }
    }
    Ok(())
}

struct Packed {
    how: u16,
    crc: u32,
    size: u64,
    when: (u16, u16),
    bytes: Vec<u8>,
}

enum Ready {
    /// With the room it took while it waited.
    Whole(Packed, u64),
    /// Too large to be held in memory.
    Large(File),
}

/// A file up to this size is packed in memory, and only so much waits there to be written.
const SMALL: u64 = 16 << 20;
const HELD: u64 = 64 << 20;
const AHEAD: usize = 256;

#[derive(Default)]
struct Shelf {
    /// The next one to be packed.
    next: usize,
    ready: HashMap<usize, Result<Ready>>,
    written: usize,
    held: u64,
}

#[derive(Default)]
struct Packer {
    shelf: Mutex<Shelf>,
    done: Condvar,
    room: Condvar,
}

impl Packer {
    fn hold(&self) -> MutexGuard<'_, Shelf> {
        self.shelf.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Waits while `full`, until something was written.
    fn wait(&self, full: impl Fn(&Shelf) -> bool) -> MutexGuard<'_, Shelf> {
        self.room.wait_while(self.hold(), |s| full(s)).unwrap_or_else(|e| e.into_inner())
    }

    fn squeezed(&self, i: usize, path: &Path, name: &str, codec: &mut Option<libdeflater::Compressor>) -> Result<Ready> {
        let file = File::open(path)?;
        let meta = file.metadata()?;
        let len = meta.len();
        if len > SMALL {
            return Ok(Ready::Large(file));
        }
        // The one that is written next waits for nobody.
        self.wait(|s| s.held + len > HELD && s.written < i).held += len;
        let mut bytes = Vec::with_capacity(len as usize);
        // Of one that is being written to, as a log, what was there when it was opened, or less.
        Counted(file).take(len).read_to_end(&mut bytes)?;
        let size = bytes.len() as u64;
        let crc = libdeflater::crc32(&bytes);
        let mut method = 0;
        if size > 8 && how(name) == 8 {
            // A bounded destination turns incompressible data into a stored entry.
            // Keep the match tables for the lifetime of the worker.
            let deflate = codec.get_or_insert_with(compressor);
            let mut packed = vec![0; bytes.len() - 1];
            if let Ok(n) = deflate.deflate_compress(&bytes, &mut packed) {
                packed.truncate(n);
                bytes = packed;
                method = 8;
            }
        }
        let when = dos(meta.modified().unwrap_or(SystemTime::UNIX_EPOCH));
        Ok(Ready::Whole(Packed { how: method, crc, size, when, bytes }, len))
    }

    fn work(&self, items: &[Item]) {
        let mut codec = None;
        loop {
            let mut s = self.wait(|s| s.next < items.len() && s.next >= s.written.saturating_add(AHEAD));
            let i = s.next;
            let Some(item) = items.get(i) else { return };
            s.next += 1;
            drop(s);
            if let Item::File(path, name) = item {
                let ready = self.squeezed(i, path, name, &mut codec);
                self.hold().ready.insert(i, ready);
                self.done.notify_one();
            }
        }
    }

    fn write(&self, items: &[Item], w: &mut Writer<impl Write + Seek>) -> Result<()> {
        for (i, item) in items.iter().enumerate() {
            match item {
                Item::Dir(name, when) => w.dir(name.clone(), *when)?,
                Item::File(_, name) => {
                    let mut s = self.done.wait_while(self.hold(), |s| !s.ready.contains_key(&i)).unwrap_or_else(|e| e.into_inner());
                    let ready = s.ready.remove(&i);
                    drop(s);
                    match ready.ok_or_else(|| wrong("not packed"))?? {
                        Ready::Whole(p, len) => {
                            w.whole(name.clone(), p)?;
                            self.hold().held -= len;
                        }
                        Ready::Large(f) => w.large(name.clone(), f)?,
                    }
                }
            }
            self.hold().written = i + 1;
            self.room.notify_all();
        }
        Ok(())
    }
}

/// Several threads pack the files, this one writes them down in their order.
fn fill(w: &mut Writer<impl Write + Seek>, items: &[Item]) -> Result<()> {
    let (packer, job) = (Packer::default(), job::current());
    let threads = std::thread::available_parallelism().map_or(4, |n| n.get()).min(items.len()).min(16);
    std::thread::scope(|s| {
        for _ in 0..threads {
            s.spawn(|| job::within(job.clone(), || packer.work(items)));
        }
        let end = packer.write(items, w);
        // Whatever went wrong, the threads have nothing left to do.
        {
            let mut s = packer.hold();
            (s.next, s.written) = (items.len(), usize::MAX);
        }
        packer.room.notify_all();
        end
    })
}

/// Where an archive of these goes by itself: its folder and its name.
fn usual(paths: &[String]) -> Result<(&Path, String)> {
    let first = Path::new(paths.first().ok_or_else(|| wrong("nothing"))?);
    let dir = first.parent().ok_or_else(|| wrong("a drive"))?;
    Ok((dir, if paths.len() == 1 { stem(first) } else { "Archive".into() }))
}

pub fn pack(paths: &[String]) -> Result<PathBuf> {
    let (dir, name) = usual(paths)?;
    let to = free(dir, &name, ".zip");
    pack_as(paths, &to, &to)?;
    Ok(to)
}

/// Into a new file of this name, whose ending says of what kind it is. `over`: what it takes the place of afterwards.
fn pack_as(paths: &[String], to: &Path, over: &Path) -> Result<()> {
    let made = File::create_new(to).and_then(|f| {
        let mut items = Vec::new();
        for p in paths.iter().map(Path::new) {
            gather(p.into(), p.file_name().unwrap_or_default().to_string_lossy().into_owned(), &mut items)?;
        }
        // It may lie within what is packed: not itself, nor what it takes the place of.
        items.retain(|i| !matches!(i, Item::File(p, _) if p == to || p == over));
        let kind = super::folder::ending(&to.to_string_lossy());
        if kind != "zip" {
            drop(f);
            return other::pack(&items, to, &kind);
        }
        let mut w = Writer { out: BufWriter::with_capacity(1 << 20, f), list: Vec::with_capacity(items.len()) };
        fill(&mut w, &items)?;
        w.finish()
    });
    if made.is_err() {
        let _ = std::fs::remove_file(to);
    }
    made
}

/// What an archive can be made as, and how the names of those end.
const KINDS: [(&str, COMDLG_FILTERSPEC); 4] = [
    (".zip", COMDLG_FILTERSPEC { pszName: w!("ZIP"), pszSpec: w!("*.zip") }),
    (".7z", COMDLG_FILTERSPEC { pszName: w!("7z, smaller but slower"), pszSpec: w!("*.7z") }),
    (".tar", COMDLG_FILTERSPEC { pszName: w!("TAR, not compressed"), pszSpec: w!("*.tar") }),
    (".tar.gz", COMDLG_FILTERSPEC { pszName: w!("TAR.GZ"), pszSpec: w!("*.tar.gz") }),
];

/// The name with the ending of the kind that was picked, unless it has one of them already.
fn ended(name: &str, kind: usize) -> String {
    let small = name.to_lowercase();
    if KINDS.iter().any(|k| small.ends_with(k.0)) || small.ends_with(".tgz") { name.into() } else { format!("{name}{}", KINDS[kind.min(KINDS.len() - 1)].0) }
}

/// Asks for the archive to be made. The window asks by itself before one takes the place of another.
fn pack_where(paths: &[String], owner: HWND) -> Result<PathBuf> {
    let (dir, name) = usual(paths)?;
    let filters = KINDS.map(|k| k.1);
    // SAFETY: a dialog of this thread, whose COM is entered.
    let (path, kind) = unsafe {
        let d: IFileDialog = CoCreateInstance(&FileSaveDialog, None, CLSCTX_INPROC_SERVER)?;
        d.SetTitle(w!("Compress to"))?;
        d.SetOkButtonLabel(w!("Compress"))?;
        d.SetFileTypes(&filters)?;
        d.SetFileName(&HSTRING::from(format!("{name}.zip")))?;
        d.SetDefaultExtension(w!("zip"))?;
        (asked(&d, dir, owner)?, d.GetFileTypeIndex()?)
    };
    Ok(ended(&path, kind.saturating_sub(1) as usize).into())
}

/// Asks for the folder something is extracted into.
fn out_where(dir: &Path, owner: HWND) -> Result<PathBuf> {
    // SAFETY: as above.
    unsafe {
        let d: IFileDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER)?;
        d.SetTitle(w!("Extract to"))?;
        d.SetOkButtonLabel(w!("Extract"))?;
        d.SetOptions(d.GetOptions()? | FOS_PICKFOLDERS)?;
        asked(&d, dir, owner).map(Into::into)
    }
}

/// Shows the window, at first in `dir`, and gives what was picked.
///
/// # Safety
/// On the thread that made it.
unsafe fn asked(d: &IFileDialog, dir: &Path, owner: HWND) -> Result<String> {
    unsafe {
        if let Ok(item) = SHCreateItemFromParsingName::<_, _, IShellItem>(&HSTRING::from(dir), None) {
            d.SetFolder(&item)?;
        }
        d.SetOptions(d.GetOptions()? | FOS_FORCEFILESYSTEM)?;
        d.Show(Some(owner).filter(|o| !o.is_invalid()))?;
        let name = d.GetResult()?.GetDisplayName(SIGDN_FILESYSPATH)?;
        let path = name.to_string();
        CoTaskMemFree(Some(name.0.cast()));
        path.map_err(|_| wrong("no name"))
    }
}

/// Packs into a file that was asked for. One of that name is only gone once the new one is whole.
fn pack_over(paths: &[String], to: &Path) -> Result<()> {
    if !to.exists() {
        return pack_as(paths, to, to);
    }
    let (dir, name) = (to.parent().ok_or_else(|| wrong("a drive"))?, to.file_name().unwrap_or_default().to_string_lossy());
    let kind = KINDS.iter().map(|k| k.0).find(|k| name.to_lowercase().ends_with(k)).unwrap_or(".tar.gz");
    let new = free(dir, &format!(".{}", stem(to)), kind);
    pack_as(paths, &new, to)?;
    renamed(&new, to).inspect_err(|_| drop(std::fs::remove_file(&new)))
}

// ---- out

fn at16(b: &[u8], i: usize) -> Result<u16> {
    b.get(i..i + 2).map(|b| u16::from_le_bytes([b[0], b[1]])).ok_or_else(|| wrong("cut off"))
}

fn at32(b: &[u8], i: usize) -> Result<u32> {
    Ok(u32::from(at16(b, i)?) | u32::from(at16(b, i + 2)?) << 16)
}

fn at64(b: &[u8], i: usize) -> Result<u64> {
    Ok(u64::from(at32(b, i)?) | u64::from(at32(b, i + 4)?) << 32)
}

fn name(raw: &[u8]) -> String {
    if let Ok(s) = std::str::from_utf8(raw) {
        return s.into();
    }
    let mut wide = vec![0u16; raw.len() + 1];
    // SAFETY: both buffers live through the call and say how long they are.
    let n = unsafe { MultiByteToWideChar(CP_OEMCP, MULTI_BYTE_TO_WIDE_CHAR_FLAGS(0), raw, Some(&mut wide)) };
    String::from_utf16_lossy(&wide[..n.max(0) as usize])
}

/// Its place below `to`. None for a name that leads anywhere else.
fn below(to: &Path, name: &str) -> Option<PathBuf> {
    let mut out = to.to_path_buf();
    for part in name.split(['/', '\\']).filter(|p| !p.is_empty() && *p != ".") {
        let part: String = part.chars().map(|c| if c.is_control() || "<>:\"|?*".contains(c) { '_' } else { c }).collect();
        // Windows takes dots and blanks off the end of a name: "..." and ".. " are ways up too.
        let part = part.trim_end_matches(['.', ' ']);
        if part.is_empty() {
            return None;
        }
        out.push(part);
    }
    (out != to).then_some(out)
}

fn read(from: &Path) -> Result<Vec<Entry>> {
    let mut f = File::open(from)?;
    let len = f.metadata()?.len();
    let tail = len.min(66_000);
    f.seek(SeekFrom::Start(len - tail))?;
    let mut b = Vec::new();
    f.read_to_end(&mut b)?;
    let i = (0..b.len().saturating_sub(21)).rev().find(|i| at32(&b, *i).is_ok_and(|n| n == END)).ok_or_else(|| wrong("no zip"))?;
    let (mut n, mut size, mut start) = (u64::from(at16(&b, i + 10)?), u64::from(at32(&b, i + 12)?), u64::from(at32(&b, i + 16)?));
    if i >= 20 && at32(&b, i - 20)? == FIND64 {
        f.seek(SeekFrom::Start(at64(&b, i - 12)?))?;
        let mut big = [0; 56];
        f.read_exact(&mut big)?;
        if at32(&big, 0)? == END64 {
            (n, size, start) = (at64(&big, 32)?, at64(&big, 40)?, at64(&big, 48)?);
        }
    }
    if size > len || start > len - size {
        return Err(wrong("cut off"));
    }
    f.seek(SeekFrom::Start(start))?;
    let mut b = vec![0; size as usize];
    f.read_exact(&mut b)?;
    let (mut i, mut list) = (0, Vec::new());
    for _ in 0..n {
        if at32(&b, i)? != CENTRAL {
            return Err(wrong("cut off"));
        }
        if at16(&b, i + 8)? & 1 != 0 {
            return Err(wrong("password"));
        }
        let (long, extra, note) = (at16(&b, i + 28)? as usize, at16(&b, i + 30)? as usize, at16(&b, i + 32)? as usize);
        let name = name(b.get(i + 46..i + 46 + long).ok_or_else(|| wrong("cut off"))?);
        let mut e = Entry {
            how: at16(&b, i + 10)?,
            when: (at16(&b, i + 14)?, at16(&b, i + 12)?),
            crc: at32(&b, i + 16)?,
            packed: at32(&b, i + 20)?.into(),
            size: at32(&b, i + 24)?.into(),
            at: at32(&b, i + 42)?.into(),
            dir: name.ends_with(['/', '\\']),
            name,
        };
        let (mut x, end) = (i + 46 + long, i + 46 + long + extra);
        while x + 4 <= end {
            let next = x + 4 + at16(&b, x + 2)? as usize;
            if at16(&b, x)? == 1 {
                let mut y = x + 4;
                for v in [&mut e.size, &mut e.packed, &mut e.at] {
                    if *v == u64::from(FULL) && y + 8 <= next {
                        (*v, y) = (at64(&b, y)?, y + 8);
                    }
                }
            }
            x = next;
        }
        list.push(e);
        i = end + note;
    }
    Ok(list)
}

/// The contents of those files in a ZIP whose names are `wanted`, no more than `most` bytes in all.
pub fn parts(from: &Path, wanted: &dyn Fn(&str) -> bool, most: u64) -> Result<Vec<Vec<u8>>> {
    let mut f = File::open(from)?;
    let (mut out, mut left) = (Vec::new(), most);
    for e in read(from)?.iter().filter(|e| !e.dir && wanted(&e.name)) {
        f.seek(SeekFrom::Start(e.at))?;
        let mut head = [0; 30];
        f.read_exact(&mut head)?;
        f.seek(SeekFrom::Current(i64::from(at16(&head, 26)?) + i64::from(at16(&head, 28)?)))?;
        let packed = (&mut f).take(e.packed);
        let mut bytes = Vec::new();
        match e.how {
            0 => packed.take(left).read_to_end(&mut bytes)?,
            8 => DeflateDecoder::new(packed).take(left).read_to_end(&mut bytes)?,
            _ => return Err(wrong("packed in another way")),
        };
        left -= bytes.len() as u64;
        out.push(bytes);
    }
    Ok(out)
}

/// Where the archive came from, for what comes out of it: Windows asks before it runs.
fn zone_of(archive: &Path) -> Option<Vec<u8>> {
    let mut stream = archive.as_os_str().to_owned();
    stream.push(":Zone.Identifier");
    std::fs::read(stream).ok()
}

/// The last of a new file, while it is still open: the mark of where it came from, and then its
/// own date, which writing the mark would change.
fn finish(file: &File, to: &Path, date: Option<SystemTime>, zone: Option<&[u8]>) -> Result<()> {
    if let Some(zone) = zone {
        let mut stream = to.as_os_str().to_owned();
        stream.push(":Zone.Identifier");
        // A drive without streams says the name is wrong and keeps none; anything else must be told.
        match std::fs::write(stream, zone) {
            Err(e) if !matches!(e.raw_os_error(), Some(1 | 50 | 87 | 123)) => return Err(e),
            _ => {}
        }
    }
    if let Some(t) = date {
        let _ = file.set_modified(t);
    }
    Ok(())
}

/// Up to this size a file is unpacked in memory and written at once.
const AT_ONCE: u64 = 8 << 20;

/// What a thread unpacks with, used again for every file.
struct Bench {
    packed: Vec<u8>,
    out: Vec<u8>,
    inflate: libdeflater::Decompressor,
}

impl Bench {
    fn new() -> Self {
        Self { packed: Vec::new(), out: Vec::new(), inflate: libdeflater::Decompressor::new() }
    }

    /// The whole of a small entry, from where `f` stands. No more of it than was said.
    fn whole(&mut self, f: &mut File, e: &Entry) -> Result<()> {
        self.packed.resize(e.packed as usize, 0);
        f.read_exact(&mut self.packed)?;
        if e.how == 0 {
            std::mem::swap(&mut self.packed, &mut self.out);
        } else {
            self.out.resize(e.size as usize + 1, 0);
            let n = self.inflate.deflate_decompress(&self.packed, &mut self.out).map_err(|_| wrong("damaged"))?;
            self.out.truncate(n);
        }
        if self.out.len() as u64 != e.size || libdeflater::crc32(&self.out) != e.crc {
            return Err(wrong("damaged"));
        }
        job::did(e.size)
    }
}

fn seek_data(f: &mut File, e: &Entry) -> Result<()> {
    f.seek(SeekFrom::Start(e.at))?;
    let mut head = [0; 30];
    f.read_exact(&mut head)?;
    if at32(&head, 0)? != LOCAL {
        return Err(wrong("cut off"));
    }
    f.seek(SeekFrom::Current(i64::from(at16(&head, 26)?) + i64::from(at16(&head, 28)?)))?;
    if !matches!(e.how, 0 | 8) {
        return Err(wrong("packed in another way"));
    }
    Ok(())
}

/// Writes one file, no more of it than was said. It is left open for `finish`.
fn take(f: &mut File, e: &Entry, to: &Path, bench: &mut Bench) -> Result<File> {
    seek_data(f, e)?;
    if e.size <= AT_ONCE && e.packed <= AT_ONCE * 2 {
        bench.whole(f, e)?;
        let mut out = File::options().write(true).create_new(true).open(to)?;
        out.write_all(&bench.out)?;
        return Ok(out);
    }
    let packed = BufReader::with_capacity(PIECE, f.take(e.packed));
    let out = File::create_new(to)?;
    let (size, sum) = match e.how {
        0 => pour(Counted(packed.take(e.size + 1)), &out)?,
        _ => pour(Counted(flate2::bufread::DeflateDecoder::new(packed).take(e.size + 1)), &out)?,
    };
    if size != e.size || sum != e.crc {
        return Err(wrong("damaged"));
    }
    Ok(out)
}

/// What is unpacked, checked and written of a large file at a time: with 8 KB it takes half as long again.
const PIECE: usize = 1 << 19;

/// Writes all of `from`, and tells how much that was and its sum. The next piece is unpacked while the last one is
/// written.
fn pour(mut from: impl Read, mut to: &File) -> Result<(u64, u32)> {
    let (full, pieces) = sync_channel::<Vec<u8>>(2);
    let (back, empty) = sync_channel::<Vec<u8>>(4);
    for _ in 0..4 {
        let _ = back.send(vec![0; PIECE]);
    }
    std::thread::scope(|s| {
        let writes = s.spawn(move || {
            let (mut size, mut sum) = (0, flate2::Crc::new());
            for piece in pieces {
                sum.update(&piece);
                to.write_all(&piece)?;
                size += piece.len() as u64;
                let _ = back.send(piece);
            }
            Ok((size, sum.sum()))
        });
        let mut read = Ok(());
        // None left: the writing ended early, and says why.
        while let Ok(mut piece) = empty.recv() {
            piece.resize(PIECE, 0);
            let mut n = 0;
            while n < PIECE && read.is_ok() {
                match from.read(&mut piece[n..]) {
                    Ok(0) => break,
                    Ok(more) => n += more,
                    Err(e) => read = Err(e),
                }
            }
            piece.truncate(n);
            if n == 0 || read.is_err() || full.send(piece).is_err() {
                break;
            }
        }
        drop(full);
        let written = writes.join().unwrap_or_else(|_| Err(wrong("not written")));
        read.and(written)
    })
}

/// Folders first, then several files at once, each thread with its own hand on the archive. Marked
/// files are closed by threads of their own, so that unpacking never waits for it; all of them are
/// closed when this is back.
fn unzip(from: &Path, to: &Path) -> Result<()> {
    let list = read(from)?;
    // Looked at before the first one is written.
    let places = list.iter().map(|e| below(to, &e.name).ok_or_else(|| wrong("leads elsewhere"))).collect::<Result<Vec<_>>>()?;
    let all = list.iter().fold(0u64, |n, e| n.saturating_add(e.size));
    if !crate::copier::fits(all, to) {
        return Err(std::io::ErrorKind::StorageFull.into());
    }
    job::more(all);
    let mut files = Vec::with_capacity(list.len());
    let mut made = HashSet::new();
    for (e, place) in list.iter().zip(&places) {
        let folder = if e.dir { Some(place.as_path()) } else { place.parent() };
        if let Some(f) = folder.filter(|f| made.insert(*f)) {
            std::fs::create_dir_all(f)?;
        }
        if !e.dir {
            files.push((e, place));
        }
    }
    let (next, job, wrong) = (AtomicUsize::new(0), job::current(), OnceLock::new());
    let zone = zone_of(from);
    let zone = zone.as_deref();
    let drive = crate::copier::at_once(to);
    let small = drive >= 8 && files.len() >= 512 && files.iter().all(|(e, _)| e.size <= 256 << 10 && e.packed <= 512 << 10);
    let at_once = if small { 16 } else { drive.min(files.len()) };
    // On SSDs spread a large batch over the output folders. Adjacent archive entries
    // often contend for the very same directory index.
    if small && made.len() > 1 {
        let span = files.len().div_ceil(at_once);
        files = (0..span).flat_map(|i| files.iter().skip(i).step_by(span).copied()).collect();
    }
    // A mark is a second file to make and to have looked at, at the close.
    let closers = if zone.is_some() { files.len().min(16) } else { 0 };
    let (send, finished) = sync_channel::<(File, &Entry, &PathBuf)>(closers * 4);
    let finished = Mutex::new(finished);
    let end = |f: File, e: &Entry, place: &Path| {
        if let Err(e) = finish(&f, place, undos(e.when.0, e.when.1), zone) {
            let _ = wrong.set(e);
        }
    };
    let work = |send: SyncSender<_>| {
        let done = job::within(job.clone(), || {
            let (mut f, mut bench) = (File::open(from)?, Bench::new());
            while let Some(&(e, place)) = files.get(next.fetch_add(1, Relaxed)).filter(|_| wrong.get().is_none()) {
                let made = take(&mut f, e, place, &mut bench)?;
                if closers == 0 {
                    end(made, e, place);
                } else {
                    send.send((made, e, place)).map_err(|_| self::wrong("refused"))?;
                }
            }
            Ok::<_, Error>(())
        });
        if let Err(e) = done {
            let _ = wrong.set(e);
        }
    };
    let work = &work;
    std::thread::scope(|s| {
        for _ in 0..closers {
            s.spawn(|| {
                loop {
                    let one = finished.lock().unwrap_or_else(|e| e.into_inner()).recv();
                    let Ok((f, e, place)) = one else { break };
                    end(f, e, place);
                }
            });
        }
        for _ in 0..at_once {
            let send = send.clone();
            s.spawn(move || work(send));
        }
        // The closers end when the last unpacker has let go.
        drop(send);
    });
    wrong.into_inner().map_or(Ok(()), Err)
}

/// What is extracted: whole archives, or some of what lies in one.
struct Source<'a> {
    /// The archive, or the first of them.
    archive: PathBuf,
    paths: &'a [String],
    inner: bool,
}

impl<'a> Source<'a> {
    fn of(paths: &'a [String]) -> Result<Self> {
        let first = paths.first().ok_or_else(|| wrong("nothing"))?;
        let within = inside::split(first).filter(|s| !s.1.is_empty());
        Ok(Self { inner: within.is_some(), archive: within.map_or_else(|| first.clone(), |s| s.0).into(), paths })
    }

    fn dir(&self) -> Result<&Path> {
        self.archive.parent().ok_or_else(|| wrong("a drive"))
    }

    /// Each into a folder of its own beside it. Gives the first of them.
    fn folders(&self) -> Result<PathBuf> {
        if self.inner {
            return inside::beside(self.paths);
        }
        let mut first = None;
        for p in self.paths {
            let made = unpack(p)?;
            first.get_or_insert(made);
        }
        first.ok_or_else(|| wrong("nothing"))
    }

    /// All of it right into `dir`. What has a name that is taken there gets another one.
    fn loose(&self, dir: &Path) -> Result<PathBuf> {
        if self.inner {
            return through(dir, &self.archive, |half| inside::some(self.paths, half));
        }
        let mut first = None;
        for p in self.paths.iter().map(Path::new) {
            let made = through(dir, p, |half| whole(p, half))?;
            first.get_or_insert(made);
        }
        first.ok_or_else(|| wrong("nothing"))
    }
}

fn whole(from: &Path, to: &Path) -> Result<()> {
    if super::folder::ending(&from.to_string_lossy()) == "zip" { unzip(from, to) } else { inside::whole(from, to) }
}

/// Has it extracted into a hidden folder in `dir` first and moves it out of there once it is whole, so that nothing
/// is written over and nothing half made is left. Gives the first thing that came out.
fn through(dir: &Path, archive: &Path, fill: impl FnOnce(&Path) -> Result<()>) -> Result<PathBuf> {
    let half = free(dir, &format!(".{}", stem(archive)), ".part");
    std::fs::create_dir(&half)?;
    let wide = HSTRING::from(half.as_path());
    // SAFETY: a name of our own. Seen or not, it works.
    let _ = unsafe { SetFileAttributesW(&wide, FILE_ATTRIBUTE_HIDDEN) };
    let mut moved: Vec<(PathBuf, PathBuf)> = Vec::new();
    let done = fill(&half).and_then(|()| {
        let mut all = std::fs::read_dir(&half)?.collect::<Result<Vec<_>>>()?;
        all.sort_by_key(|e| e.file_name());
        for e in all {
            let (at, name) = (e.path(), e.file_name().to_string_lossy().into_owned());
            let dot = name.rfind('.').filter(|i| *i > 0 && !at.is_dir()).unwrap_or(name.len());
            let to = free(dir, &name[..dot], &name[dot..]);
            renamed(&at, &to)?;
            moved.push((at, to));
        }
        Ok(())
    });
    if done.is_err() {
        for (at, to) in &moved {
            let _ = std::fs::rename(to, at);
        }
    }
    // Our own folder, made just now.
    let _ = std::fs::remove_dir_all(&half);
    done?;
    moved.into_iter().next().map(|m| m.1).ok_or_else(|| wrong("nothing"))
}

/// Something new is often still being looked at by another program for a moment: then it cannot be moved yet.
fn renamed(from: &Path, to: &Path) -> Result<()> {
    let mut left = 20;
    loop {
        match std::fs::rename(from, to) {
            Err(e) if left > 0 && matches!(e.raw_os_error(), Some(5 | 32)) => left -= 1,
            done => return done,
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

fn unpack(path: &str) -> Result<PathBuf> {
    let from = Path::new(path);
    let to = free(from.parent().ok_or_else(|| wrong("a drive"))?, &stem(from), "");
    std::fs::create_dir(&to)?;
    if let Err(e) = whole(from, &to) {
        // Our own folder, made just now: half of an archive helps nobody.
        let _ = std::fs::remove_dir_all(&to);
        return Err(e);
    }
    Ok(to)
}

/// Does it on a thread of its own and tells what came of it. `shows`: where nobody would see what was made, a window
/// of Files shows it.
pub fn run(paths: Vec<String>, how: How, post: Post, shows: bool) {
    let work = crate::fileops::Work::new();
    std::thread::spawn(move || {
        let _work = work;
        let out = matches!(how, How::Here | How::Folder | How::OutTo);
        // Asked for before anything begins. The card in the corner is no window to stand before.
        let owner = if shows || post.to == crate::busy::post().to { HWND::default() } else { HWND(post.to as _) };
        // SAFETY: COM for this thread only, balanced right after.
        let place = unsafe {
            let com = CoInitializeEx(None, COINIT_APARTMENTTHREADED).is_ok();
            let place = match how {
                How::PackTo => pack_where(&paths, owner).map(Some),
                How::OutTo => Source::of(&paths).and_then(|s| out_where(s.dir()?, owner)).map(Some),
                _ => Ok(None),
            };
            if com {
                CoUninitialize();
            }
            place
        };
        let place = match place {
            Ok(place) => place,
            Err(e) => {
                let closed = e.raw_os_error() == Some(ERROR_CANCELLED.to_hresult().0);
                return post.give(Got::Packed(Err(if closed { "" } else { "Could not ask where to put it" })));
            }
        };
        let what = |p: &String| Path::new(p).file_name().unwrap_or_default().to_string_lossy().into_owned();
        let title = match paths.as_slice() {
            [one] => format!("{} {}", if out { "Extracting" } else { "Compressing" }, what(one)),
            all => format!("{} {} items", if out { "Extracting" } else { "Compressing" }, all.len()),
        };
        let running = Job::start(title, &post);
        let made = job::within(Some(running.0.clone()), || match (how, &place) {
            (How::PackTo, Some(to)) => pack_over(&paths, to).map(|()| to.clone()),
            (How::OutTo, Some(dir)) => Source::of(&paths)?.loose(dir),
            (How::Here, _) => Source::of(&paths).and_then(|s| s.loose(s.dir()?)),
            (How::Folder, _) => Source::of(&paths)?.folders(),
            _ => pack(&paths),
        });
        let ended = running.0.ended();
        drop(running);
        let made = match made {
            Ok(path) if shows || place.is_some() => {
                crate::open::reveal(&path.to_string_lossy());
                return post.give(Got::Packed(Err("")));
            }
            made => made,
        };
        post.give(Got::Packed(made.map(|p| p.to_string_lossy().into_owned()).map_err(|e| match (out, e.to_string().as_str()) {
            // As asked.
            _ if ended => "",
            _ if e.kind() == std::io::ErrorKind::StorageFull => "There is not enough room for this.",
            (_, "password") => "Could not open it: it has a password",
            (true, "leads elsewhere") => "Could not extract it: it wants to write outside of its folder",
            (true, _) => "Could not extract this",
            _ => "Could not compress this",
        })));
    });
}

/// For measurements: into a folder that is there, without a window.
#[cfg(test)]
pub fn into(zip: &Path, to: &Path) -> Result<()> {
    unzip(zip, to)
}

#[cfg(test)]
mod hard_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    /// The test's folder goes. What was just written may still be looked at by the antivirus for a moment; a file that we
    /// left open would stay in use, and fail here.
    fn gone(dir: impl AsRef<Path>) {
        let start = std::time::Instant::now();
        while let Err(e) = std::fs::remove_dir_all(&dir) {
            assert!(e.raw_os_error() == Some(32) && start.elapsed() < Duration::from_secs(2), "{e}");
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    fn dir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("meniscus-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn a_large_file_in_parts_is_one_stream() {
        let mut seed = 5u64;
        for size in [0, 1, PART - 1, PART, PART + 1, PART * 40 + 7] {
            // Words, and every fourth part something that cannot be made smaller.
            let plain: Vec<u8> = (0..size)
                .map(|i| {
                    seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
                    if i / PART % 4 == 3 { (seed >> 40) as u8 } else { b"some words "[(i + (seed >> 61) as usize) % 11] }
                })
                .collect();
            let (mut packed, mut again) = (Vec::new(), Vec::new());
            let (long, sum) = spread(&plain[..], &mut packed).unwrap();
            let mut one = flate2::bufread::DeflateDecoder::new(&packed[..]);
            one.read_to_end(&mut again).unwrap();
            assert!(again == plain, "{size}");
            assert_eq!(one.total_in(), packed.len() as u64);
            // And by the library that most others read with.
            let mut room = vec![0; size + 1];
            assert_eq!(libdeflater::Decompressor::new().deflate_decompress(&packed, &mut room).unwrap(), size);
            assert!(room[..size] == plain, "{size}");
            let mut whole = flate2::Crc::new();
            whole.update(&plain);
            assert_eq!((long, sum), (size as u64, whole.sum()));
        }
    }

    #[test]
    fn a_large_file_that_cannot_be_read_or_written_ends_it() {
        struct Fails(usize);
        impl Read for Fails {
            fn read(&mut self, b: &mut [u8]) -> Result<usize> {
                self.0 = self.0.checked_sub(b.len()).ok_or_else(|| wrong("gone"))?;
                b.fill(7);
                Ok(b.len())
            }
        }
        impl Write for Fails {
            fn write(&mut self, b: &[u8]) -> Result<usize> {
                self.0 = self.0.checked_sub(b.len()).ok_or_else(|| wrong("full"))?;
                Ok(b.len())
            }
            fn flush(&mut self) -> Result<()> {
                Ok(())
            }
        }
        assert_eq!(spread(Fails(PART * 50), &mut Vec::new()).unwrap_err().to_string(), "gone");
        assert_eq!(spread(std::io::repeat(1).take(200 << 20), &mut Fails(20_000)).unwrap_err().to_string(), "full");
    }

    #[test]
    fn what_has_no_room_is_not_begun() {
        let dir = dir("room");
        let (zip, to) = (dir.join("a.zip"), dir.join("to"));
        std::fs::create_dir(&to).unwrap();
        let mut w = Writer { out: File::create_new(&zip).unwrap(), list: Vec::new() };
        w.whole("a/b.txt".into(), Packed { how: 0, crc: 0, size: 1, when: (0, 0), bytes: vec![1] }).unwrap();
        w.list[0].size = 1 << 60;
        w.finish().unwrap();
        assert_eq!(unzip(&zip, &to).unwrap_err().kind(), std::io::ErrorKind::StorageFull);
        assert_eq!(std::fs::read_dir(&to).unwrap().count(), 0);
        gone(dir);
    }

    #[test]
    fn a_batch_keeps_times_and_a_bad_last_crc_leaves_no_output() {
        let dir = dir("zip-batch");
        let old = SystemTime::UNIX_EPOCH + Duration::from_secs(1_500_000_000);
        for bad in [false, true] {
            let zip = dir.join(if bad { "bad.zip" } else { "good.zip" });
            let mut w = Writer { out: File::create_new(&zip).unwrap(), list: Vec::new() };
            for i in 0..260 {
                let bytes = vec![i as u8; i * 5];
                let crc = libdeflater::crc32(&bytes) ^ u32::from(bad && i == 259);
                w.whole(format!("folder/file {i}.txt"), Packed { how: 0, crc, size: bytes.len() as u64, when: dos(old), bytes }).unwrap();
            }
            w.finish().unwrap();
            let result = unpack(&zip.to_string_lossy());
            if bad {
                assert!(result.is_err());
                assert!(!dir.join("bad").exists());
            } else {
                let to = result.unwrap();
                for i in 0..260 {
                    let file = to.join(format!("folder/file {i}.txt"));
                    assert_eq!(std::fs::read(&file).unwrap(), vec![i as u8; i * 5]);
                    assert_eq!(file.metadata().unwrap().modified().unwrap(), old);
                }
            }
        }
        gone(dir);
    }

    #[test]
    fn what_goes_in_comes_out() {
        let dir = dir("zip");
        let inner = dir.join("a folder");
        std::fs::create_dir_all(inner.join("empty")).unwrap();
        std::fs::write(inner.join("caf\u{e9} \u{4f60}.txt"), "words ".repeat(9000)).unwrap();
        std::fs::write(inner.join("nothing.txt"), "").unwrap();
        std::fs::write(dir.join("-x.png"), [1, 2, 3, 0, 255]).unwrap();
        let old = SystemTime::UNIX_EPOCH + Duration::from_secs(1_500_000_000);
        File::options().write(true).open(dir.join("-x.png")).unwrap().set_modified(old).unwrap();
        let all = [inner.clone(), dir.join("-x.png")].map(|p| p.to_string_lossy().into_owned());
        let zip = pack(&all).unwrap();
        assert_eq!(zip.file_name().unwrap(), "Archive.zip");
        assert!(zip.metadata().unwrap().len() < 3000);
        assert_eq!(pack(&all).unwrap().file_name().unwrap(), "Archive 2.zip");
        std::fs::write(format!("{}:Zone.Identifier", zip.display()), "[ZoneTransfer]\r\nZoneId=3\r\n").unwrap();
        let to = unpack(&zip.to_string_lossy()).unwrap();
        let text = to.join("a folder").join("caf\u{e9} \u{4f60}.txt");
        assert_eq!(std::fs::read_to_string(&text).unwrap(), "words ".repeat(9000));
        assert!(std::fs::read_to_string(format!("{}:Zone.Identifier", text.display())).unwrap().contains("ZoneId=3"));
        assert_eq!(std::fs::read(to.join("-x.png")).unwrap(), [1, 2, 3, 0, 255]);
        assert_eq!(to.join("-x.png").metadata().unwrap().modified().unwrap(), old);
        assert!(to.join("a folder").join("empty").is_dir());
        assert!(std::fs::read(to.join("a folder").join("nothing.txt")).unwrap().is_empty());
        // No archive, or a damaged one: nothing is left behind.
        std::fs::write(dir.join("bad.zip"), "not one").unwrap();
        assert!(unpack(&dir.join("bad.zip").to_string_lossy()).is_err());
        let mut bytes = std::fs::read(&zip).unwrap();
        let i = bytes.windows(5).position(|w| w == [1, 2, 3, 0, 255]).unwrap();
        bytes[i] = 9;
        std::fs::write(dir.join("bad.zip"), bytes).unwrap();
        assert!(unpack(&dir.join("bad.zip").to_string_lossy()).is_err());
        assert!(!dir.join("bad").exists());
        gone(dir);
    }

    /// Every kind that can be made comes out again, right here, and never over what is there.
    #[test]
    fn every_kind_comes_out_loose() {
        let dir = dir("loose");
        let (from, to) = (dir.join("from"), dir.join("to"));
        std::fs::create_dir_all(from.join("a folder").join("empty")).unwrap();
        std::fs::create_dir_all(&to).unwrap();
        let long = "words ".repeat(300_000);
        std::fs::write(from.join("a folder").join("caf\u{e9} \u{4f60}.txt"), &long).unwrap();
        std::fs::write(from.join("one.tar.txt"), "one").unwrap();
        std::fs::write(from.join("none"), "").unwrap();
        let old = SystemTime::UNIX_EPOCH + Duration::from_secs(1_500_000_000);
        File::options().write(true).open(from.join("one.tar.txt")).unwrap().set_modified(old).unwrap();
        let all = ["a folder", "one.tar.txt", "none"].map(|n| from.join(n).to_string_lossy().into_owned());
        let there = || {
            let mut v: Vec<String> = std::fs::read_dir(&to).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
            v.sort();
            v
        };
        for (n, name) in ["x.zip", "x.7z", "x.tar", "x.tar.gz", "x.tgz"].iter().enumerate() {
            let archive = dir.join(name);
            pack_over(&all, &archive).unwrap();
            // Once more, over the old one.
            pack_over(&all, &archive).unwrap();
            let paths = [archive.to_string_lossy().into_owned()];
            let first = Source::of(&paths).unwrap().loose(&to).unwrap();
            let is = |s: &str| if n == 0 { s.to_string() } else { s.replacen('|', &format!(" {}|", n + 1), 1) };
            let named = |s: &str| to.join(is(s).replace('|', ""));
            assert_eq!(first, named("a folder|"), "{name}");
            assert_eq!(std::fs::read_to_string(first.join("caf\u{e9} \u{4f60}.txt")).unwrap(), long, "{name}");
            assert!(first.join("empty").is_dir(), "{name}");
            assert_eq!(std::fs::read_to_string(named("one.tar|.txt")).unwrap(), "one", "{name}");
            assert_eq!(named("one.tar|.txt").metadata().unwrap().modified().unwrap(), old, "{name}");
            assert_eq!(named("none|").metadata().unwrap().len(), 0, "{name}");
            assert_eq!(there().len(), 3 * (n + 1), "{name}: {:?}", there());
        }
        assert!(dir.join("x.tar.gz").metadata().unwrap().len() < dir.join("x.tar").metadata().unwrap().len() / 20);
        // Some of what lies in one.
        let some = [dir.join("x.7z").join("one.tar.txt").to_string_lossy().into_owned()];
        assert_eq!(Source::of(&some).unwrap().loose(&dir).unwrap(), dir.join("one.tar.txt"));
        // An archive in what it packs does not hold itself, and a damaged one leaves nothing.
        let own = from.join("own.tar");
        pack_over(&[from.to_string_lossy().into_owned()], &own).unwrap();
        pack_over(&[from.to_string_lossy().into_owned()], &own).unwrap();
        assert!(inside::list(&own.to_string_lossy(), "from").unwrap().iter().all(|r| !r.name().contains("own")));
        std::fs::write(dir.join("bad.zip"), "not one").unwrap();
        let (bad, before) = ([dir.join("bad.zip").to_string_lossy().into_owned()], there());
        assert!(Source::of(&bad).unwrap().loose(&to).is_err());
        assert_eq!(there(), before);
        assert_eq!((ended("a.b", 1), ended("a.TAR.GZ", 0), ended("a.zip", 2)), ("a.b.7z".into(), "a.TAR.GZ".into(), "a.zip".into()));
        gone(dir);
    }

    /// More files than wait at once, some too large for memory, and one that cannot be read.
    #[test]
    fn many_and_large_ones_keep_their_order() {
        let dir = dir("many");
        let from = dir.join("in");
        std::fs::create_dir_all(&from).unwrap();
        let body = |i: usize| if i % 200 == 7 { vec![i as u8; SMALL as usize + i] } else { format!("{i} ").repeat(i % 90).into_bytes() };
        for i in 0..700 {
            std::fs::write(from.join(format!("{i}.txt")), body(i)).unwrap();
        }
        let all = [from.to_string_lossy().into_owned()];
        // Both ways it is known how much there is, and in the end it is all done.
        let (send, _got) = std::sync::mpsc::channel();
        let post = Post { to: 0, send };
        let job = Job::start("in".into(), &post);
        let zip = job::within(Some(job.0.clone()), || pack(&all)).unwrap();
        let (done, of) = job.0.bytes();
        assert!(done == of && of > 1_000_000, "{done} of {of}");
        assert_eq!(read(&zip).unwrap().len(), 701);
        let job = Job::start("out".into(), &post);
        let to = job::within(Some(job.0.clone()), || unpack(&zip.to_string_lossy())).unwrap();
        assert_eq!(job.0.bytes(), (of, of));
        // Ended half way: an error, and nothing half made stays.
        let job = Job::start("in".into(), &post);
        job.0.end();
        let there = || std::fs::read_dir(&dir).unwrap().count();
        let before = there();
        assert!(job::within(Some(job.0.clone()), || pack(&all)).is_err());
        assert!(job::within(Some(job.0.clone()), || unpack(&zip.to_string_lossy())).is_err());
        assert_eq!(there(), before);
        assert!((0..700).all(|i| std::fs::read(to.join("in").join(format!("{i}.txt"))).unwrap() == body(i)));
        // Marked: all of them carry it when unpacking is back, whoever closed them.
        let mut mark = zip.clone().into_os_string();
        mark.push(":Zone.Identifier");
        std::fs::write(&mark, "[ZoneTransfer]\r\nZoneId=3\r\n").unwrap();
        let marked = unpack(&zip.to_string_lossy()).unwrap();
        for i in 0..700 {
            let file = marked.join("in").join(format!("{i}.txt"));
            assert!(std::fs::read(&file).unwrap() == body(i));
            let mut its = file.into_os_string();
            its.push(":Zone.Identifier");
            assert!(std::fs::read_to_string(its).unwrap().contains("ZoneId=3"), "{i}");
        }
        std::fs::remove_file(zip).unwrap();
        use std::os::windows::fs::OpenOptionsExt;
        let locked = File::options().read(true).share_mode(0).open(from.join("300.txt")).unwrap();
        assert!(pack(&all).is_err() && !dir.join("in.zip").exists());
        drop(locked);
        gone(dir);
    }

    /// Packs the folder in MENISCUS_PACK: `cargo test -- --ignored --nocapture packing`.
    #[test]
    #[ignore = "a measurement"]
    fn packing() {
        let from = std::env::var("MENISCUS_PACK").unwrap();
        for i in 0..5 {
            let t = std::time::Instant::now();
            let zip = pack(std::slice::from_ref(&from)).unwrap();
            println!("{:?} {} bytes", t.elapsed(), zip.metadata().unwrap().len());
            if i < 4 {
                std::fs::remove_file(zip).unwrap();
            }
        }
    }

    /// Where the time goes with 5,000 files nobody has opened yet: `cargo test -- --ignored --nocapture unopened`.
    #[test]
    #[ignore = "a measurement"]
    fn unopened() {
        use std::time::Instant;
        let top = dir("unopened");
        let mut seed = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).unwrap().as_nanos() as u64;
        for round in 0..1 {
            for threads in [2usize, 8, 16, 0] {
                let from = top.join(format!("r{round}-{threads}"));
                for i in 0..5000 {
                    let mut text = String::new();
                    while text.len() < 8000 {
                        seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
                        text += &format!("line {} of {}\n", seed >> 40, seed >> 58);
                    }
                    let at = from.join(format!("{}", i / 100));
                    if i % 100 == 0 {
                        std::fs::create_dir_all(&at).unwrap();
                    }
                    std::fs::write(at.join(format!("file {i}.{}", ["txt", "js", "json", "css"][i % 4])), text).unwrap();
                }
                if threads == 0 {
                    let t = Instant::now();
                    let zip = pack(&[from.to_string_lossy().into_owned()]).unwrap();
                    println!("{round} all of it: {:.0?}, {} bytes", t.elapsed(), zip.metadata().unwrap().len());
                    let t = Instant::now();
                    std::fs::remove_file(zip).unwrap();
                    pack(&[from.to_string_lossy().into_owned()]).unwrap();
                    println!("{round} again: {:.0?}", t.elapsed());
                    continue;
                }
                let t = Instant::now();
                let mut items = Vec::new();
                gather(from.clone(), "x".into(), &mut items).unwrap();
                let list = t.elapsed();
                let next = std::sync::atomic::AtomicUsize::new(0);
                let sums = Mutex::new([Duration::ZERO; 4]);
                let t = Instant::now();
                std::thread::scope(|s| {
                    for _ in 0..threads {
                        s.spawn(|| {
                            let mut all = [Duration::ZERO; 4];
                            while let Some(item) = items.get(next.fetch_add(1, std::sync::atomic::Ordering::Relaxed)) {
                                let Item::File(p, _) = item else { continue };
                                let a = Instant::now();
                                let mut f = File::open(p).unwrap();
                                let b = Instant::now();
                                let mut v = Vec::new();
                                f.read_to_end(&mut v).unwrap();
                                let c = Instant::now();
                                drop(f);
                                let d = Instant::now();
                                compressor().deflate_compress(&v, &mut vec![0; v.len() + 1024]).unwrap();
                                let e = Instant::now();
                                for (to, took) in all.iter_mut().zip([b - a, c - b, d - c, e - d]) {
                                    *to += took;
                                }
                            }
                            let mut sums = sums.lock().unwrap();
                            for (to, took) in sums.iter_mut().zip(all) {
                                *to += took / threads as u32;
                            }
                        });
                    }
                });
                println!("{round} {threads} threads: list {list:.0?}, rest {:.0?}; each: open, read, close, squeeze {:.0?}", t.elapsed(), sums.lock().unwrap());
            }
        }
        gone(top);
    }

    /// 5,000 files of 160 MB made up here, in and out again:
    /// `cargo test -- --ignored --nocapture five_thousand`.
    #[test]
    #[ignore = "a measurement"]
    fn five_thousand() {
        let top = dir("five");
        let from = top.join("small");
        let mut seed = 1u64;
        for i in 0..5000 {
            let mut bytes = Vec::with_capacity(32 << 10);
            while bytes.len() < 32 << 10 {
                seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
                bytes.extend_from_slice(format!("line {} of {}\n", seed >> 40, seed >> 58).as_bytes());
            }
            let at = from.join(format!("{}", i / 100));
            std::fs::create_dir_all(&at).unwrap();
            std::fs::write(at.join(format!("file {i}.txt")), bytes).unwrap();
        }
        // The other kinds are made by the archiver that comes with Windows.
        let zone = "[ZoneTransfer]\r\nZoneId=3\r\n";
        for (kind, marked) in [("zip", true), ("tar", false), ("tar", true), ("7z", false)] {
            let archive = if kind == "zip" { pack(&[from.to_string_lossy().into_owned()]).unwrap() } else {
                let to = top.join(format!("other.{kind}"));
                let made = std::process::Command::new(r"C:\Windows\System32\tar.exe").arg("-a").arg("-cf").arg(&to).arg("-C").arg(&top).arg("small").status().unwrap();
                assert!(made.success());
                to
            };
            if marked {
                std::fs::write(format!("{}:Zone.Identifier", archive.display()), zone).unwrap();
            }
            let mut took = Vec::new();
            for _ in 0..3 {
                let t = std::time::Instant::now();
                let out = unpack(&archive.to_string_lossy()).unwrap();
                took.push(t.elapsed());
                gone(out);
            }
            took.sort();
            println!("unpack {kind}, mark {marked}: median {:.2?} of {took:.2?}", took[1]);
            std::fs::remove_file(archive).unwrap();
        }
        let (mut packed, mut unpacked) = (Vec::new(), Vec::new());
        for _ in 0..3 {
            let t = std::time::Instant::now();
            let zip = pack(&[from.to_string_lossy().into_owned()]).unwrap();
            packed.push(t.elapsed());
            let t = std::time::Instant::now();
            let out = unpack(&zip.to_string_lossy()).unwrap();
            unpacked.push(t.elapsed());
            println!("{} bytes", zip.metadata().unwrap().len());
            gone(out);
            std::fs::remove_file(zip).unwrap();
        }
        packed.sort();
        unpacked.sort();
        println!("pack: median {:.2?} of {packed:.2?}\nunpack: median {:.2?} of {unpacked:.2?}", packed[1], unpacked[1]);
        gone(top);
    }

    /// What making 5,000 empty files takes by how they are called and where they lie.
    #[test]
    #[ignore = "a measurement"]
    fn names() {
        let top = dir("names");
        for round in 0..2 {
            for (kind, name) in [("long", (|i| format!("file {i}.txt")) as fn(usize) -> String), ("short", |i| format!("F{i}.TXT"))] {
                for (folders, threads) in [(50, 1), (50, 8), (5000, 8)] {
                    let at = top.join(format!("{round}{kind}{folders}{threads}"));
                    (0..folders).for_each(|i| std::fs::create_dir_all(at.join(i.to_string())).unwrap());
                    let next = AtomicUsize::new(0);
                    let t = std::time::Instant::now();
                    std::thread::scope(|s| {
                        for _ in 0..threads {
                            s.spawn(|| {
                                loop {
                                    let i = next.fetch_add(1, Relaxed);
                                    if i >= 5000 {
                                        break;
                                    }
                                    drop(File::options().write(true).create_new(true).open(at.join((i * folders / 5000).to_string()).join(name(i))).unwrap());
                                }
                            });
                        }
                    });
                    println!("{kind} names, {folders} folders, {threads} threads: {:.2?}", t.elapsed());
                }
            }
        }
        // With something in them, and each thread with a folder to itself or all of them anywhere.
        let mut seed = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).unwrap().as_nanos() as u64;
        for round in 0..2 {
            for (own, threads) in [(false, 1), (false, 16), (true, 4), (true, 8), (true, 16)] {
                let bodies: Vec<Vec<u8>> = (0..5000).map(|_| {
                    let mut v = Vec::with_capacity(33 << 10);
                    while v.len() < 32 << 10 {
                        seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
                        v.extend_from_slice(format!("line {} of {}\n", seed >> 40, seed >> 58).as_bytes());
                    }
                    v
                }).collect();
                let at = top.join(format!("b{round}{own}{threads}"));
                (0..50).for_each(|i| std::fs::create_dir_all(at.join(i.to_string())).unwrap());
                let next = AtomicUsize::new(0);
                let t = std::time::Instant::now();
                std::thread::scope(|s| {
                    for _ in 0..threads {
                        s.spawn(|| {
                            let one = if own { 100 } else { 1 };
                            loop {
                                let n = next.fetch_add(one, Relaxed);
                                if n >= 5000 {
                                    break;
                                }
                                for i in n..n + one {
                                    // Spread over the folders where none is anyone's own.
                                    let i = if own { i } else { i * 313 % 5000 };
                                    File::options().write(true).create_new(true).open(at.join((i / 100).to_string()).join(format!("file {i}.txt"))).unwrap().write_all(&bodies[i]).unwrap();
                                }
                            }
                        });
                    }
                });
                println!("filled, a folder each {own}, {threads} threads: {:.2?}", t.elapsed());
            }
        }
        gone(top);
    }

    /// Where the time of making 5,000 small files goes.
    #[test]
    #[ignore = "a measurement"]
    fn making() {
        use std::io::Write as _;
        use std::time::Instant;
        let top = dir("making");
        let mut seed = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).unwrap().as_nanos() as u64;
        let mut body = || {
            let mut v = Vec::with_capacity(33 << 10);
            while v.len() < 32 << 10 {
                seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
                v.extend_from_slice(format!("line {} of {}\n", seed >> 40, seed >> 58).as_bytes());
            }
            v
        };
        for (round, ext, threads) in [(0, "txt", 8), (1, "bin", 8), (2, "txt", 16), (3, "txt", 1)] {
            let all: Vec<Vec<u8>> = (0..5000).map(|_| body()).collect();
            let at = top.join(format!("r{round}"));
            for i in 0..50 {
                std::fs::create_dir_all(at.join(i.to_string())).unwrap();
            }
            let next = AtomicUsize::new(0);
            let sums = Mutex::new([Duration::ZERO; 4]);
            let t = Instant::now();
            std::thread::scope(|s| {
                for _ in 0..threads {
                    s.spawn(|| {
                        let mut mine = [Duration::ZERO; 4];
                        loop {
                            let i = next.fetch_add(1, Relaxed);
                            let Some(b) = all.get(i) else { break };
                            let a = Instant::now();
                            let mut f = File::create_new(at.join((i / 100).to_string()).join(format!("{i}.{ext}"))).unwrap();
                            let c = Instant::now();
                            f.write_all(b).unwrap();
                            let d = Instant::now();
                            f.set_modified(SystemTime::UNIX_EPOCH + Duration::from_secs(1_500_000_000)).unwrap();
                            let e = Instant::now();
                            drop(f);
                            for (to, took) in mine.iter_mut().zip([c - a, d - c, e - d, e.elapsed()]) {
                                *to += took;
                            }
                        }
                        let mut sums = sums.lock().unwrap();
                        for (to, took) in sums.iter_mut().zip(mine) {
                            *to += took / threads;
                        }
                    });
                }
            });
            println!(".{ext} {threads} threads: {:.2?}; each: create, write, date, close {:.2?}", t.elapsed(), sums.lock().unwrap());
        }
        gone(top);
    }

    /// The other kinds: small files are made behind the unpacking, large ones as they come; the
    /// mark of the internet and the date stay with both.
    #[test]
    fn another_kind_keeps_dates_and_mark() {
        let top = dir("other-mark");
        std::fs::create_dir_all(top.join("in")).unwrap();
        let old = SystemTime::UNIX_EPOCH + Duration::from_secs(1_500_000_000);
        let bodies = [("small.txt", vec![b'a'; 10]), ("large.bin", vec![7u8; (9 << 20) + 5]), ("nothing", Vec::new())];
        for (name, body) in &bodies {
            std::fs::write(top.join("in").join(name), body).unwrap();
            File::options().write(true).open(top.join("in").join(name)).unwrap().set_modified(old).unwrap();
        }
        let tar = top.join("a.tar");
        let made = std::process::Command::new("tar.exe").arg("-cf").arg(&tar).arg("-C").arg(&top).arg("in").status().unwrap();
        assert!(made.success());
        std::fs::write(format!("{}:Zone.Identifier", tar.display()), "[ZoneTransfer]\r\nZoneId=3\r\n").unwrap();
        let to = unpack(&tar.to_string_lossy()).unwrap().join("in");
        for (name, body) in &bodies {
            assert!(std::fs::read(to.join(name)).unwrap() == *body, "{name}");
            assert!(std::fs::read_to_string(format!("{}:Zone.Identifier", to.join(name).display())).unwrap().contains("ZoneId=3"));
            assert_eq!(to.join(name).metadata().unwrap().modified().unwrap(), old);
        }
        // The scanner of the PC may still hold one of them for a moment.
        let _ = std::fs::remove_dir_all(top);
    }

    /// The same 5,000 files out of the same archive by us and by what Windows brings along:
    /// `cargo test -- --ignored --nocapture against_windows`.
    #[test]
    #[ignore = "a measurement"]
    fn against_windows() {
        use windows::Win32::System::Com::*;
        use windows::Win32::UI::Shell::*;
        use windows_core::HSTRING;
        // SAFETY: COM of the test's thread.
        let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
        let top = dir("against");
        let from = top.join("small");
        let (mut seed, mut whole) = (7u64, 0);
        for i in 0..5000 {
            let mut bytes = Vec::with_capacity(32 << 10);
            while bytes.len() < 32 << 10 {
                seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
                bytes.extend_from_slice(format!("line {} of {}\n", seed >> 40, seed >> 58).as_bytes());
            }
            whole += bytes.len() as u64;
            let at = from.join(format!("{}", i / 100));
            std::fs::create_dir_all(&at).unwrap();
            std::fs::write(at.join(format!("file {i}.txt")), bytes).unwrap();
        }
        let zip = pack(&[from.to_string_lossy().into_owned()]).unwrap();
        std::fs::remove_dir_all(&from).unwrap();
        let out = top.join("out");
        let run = |who: usize| {
            std::fs::create_dir_all(&out).unwrap();
            let t = std::time::Instant::now();
            match who {
                0 | 1 => unzip(&zip, &out).unwrap(),
                2 => assert!(std::process::Command::new(r"C:\Windows\System32\tar.exe").arg("-xf").arg(&zip).arg("-C").arg(&out).status().unwrap().success()),
                3 => {
                    let words = format!("$ProgressPreference='SilentlyContinue'; Expand-Archive -LiteralPath '{}' -DestinationPath '{}'", zip.display(), out.display());
                    assert!(std::process::Command::new("powershell.exe").args(["-NoProfile", "-NonInteractive", "-Command", &words]).status().unwrap().success());
                }
                _ => {
                    // Windows' own reading of a ZIP as a folder, without any window.
                    let item = |p: PathBuf| -> IShellItem {
                        // SAFETY: a shell item of this thread.
                        unsafe { SHCreateItemFromParsingName(&HSTRING::from(p.as_path()), None).unwrap() }
                    };
                    let op = crate::fileops::Operation::new(FOF_NOCONFIRMATION).unwrap();
                    // SAFETY: as above.
                    unsafe { op.op.CopyItem(&item(zip.join("small")), &item(out.clone()), None, None).unwrap() };
                    op.perform().1.unwrap();
                }
            }
            let took = t.elapsed();
            let all: Vec<_> = (0..50).flat_map(|d| std::fs::read_dir(out.join("small").join(d.to_string())).unwrap()).map(|e| e.unwrap().metadata().unwrap().len()).collect();
            assert_eq!((all.len(), all.iter().sum::<u64>()), (5000, whole));
            std::fs::remove_dir_all(&out).unwrap();
            took
        };
        let others = std::env::var_os("MENISCUS_OURS").is_none();
        let mut mark = zip.clone().into_os_string();
        mark.push(":Zone.Identifier");
        for (who, name) in ["ours", "ours, marked", "tar -xf", "Expand-Archive", "Windows' zip folder"].iter().enumerate().take(if others { 5 } else { 2 }) {
            if who == 1 {
                std::fs::write(&mark, "[ZoneTransfer]\r\nZoneId=3\r\n").unwrap();
            } else if who == 2 {
                let _ = std::fs::remove_file(&mark);
            }
            let mut took: Vec<_> = (0..5).map(|_| run(who)).collect();
            took.sort();
            println!("{name}: median {:.2?} of {took:.2?}", took[2]);
        }
        gone(top);
    }

    #[test]
    #[ignore = "a measurement"]
    fn large_and_mixed() {
        let top = dir("large");
        let mut seed = 1u64;
        let mut noise = |n: usize| {
            let mut v = Vec::with_capacity(n + 64);
            while v.len() < n {
                seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
                v.extend_from_slice(format!("line {} of {}\n", seed >> 40, seed >> 58).as_bytes());
            }
            v.truncate(n);
            v
        };
        for (name, sizes) in [("one", vec![1usize << 30]), ("mixed", (0..2000).map(|i| match i % 100 { 0 => 4 << 20, 1..10 => 300 << 10, _ => 1000 + i * 7 }).collect())] {
            let from = top.join(name);
            std::fs::create_dir_all(&from).unwrap();
            for (i, n) in sizes.iter().enumerate() {
                std::fs::write(from.join(format!("{i}.txt")), noise(*n)).unwrap();
            }
            let zip = pack(&[from.to_string_lossy().into_owned()]).unwrap();
            std::fs::remove_dir_all(&from).unwrap();
            let mut mark = zip.clone().into_os_string();
            mark.push(":Zone.Identifier");
            for marked in [false, true] {
                if marked {
                    std::fs::write(&mark, "[ZoneTransfer]\r\nZoneId=3\r\n").unwrap();
                }
                let mut took: Vec<_> = (0..5)
                    .map(|_| {
                        let start = std::time::Instant::now();
                        let to = unpack(&zip.to_string_lossy()).unwrap();
                        let t = start.elapsed();
                        gone(to);
                        t
                    })
                    .collect();
                took.sort();
                println!("{name} marked {marked}: median {:.2?} ({:.2?}..{:.2?})", took[2], took[0], took[4]);
            }
            let out = top.join("tar");
            let mut took: Vec<_> = (0..3)
                .map(|_| {
                    std::fs::create_dir_all(&out).unwrap();
                    let start = std::time::Instant::now();
                    assert!(std::process::Command::new(r"C:\Windows\System32\tar.exe").arg("-xf").arg(&zip).arg("-C").arg(&out).status().unwrap().success());
                    let t = start.elapsed();
                    std::fs::remove_dir_all(&out).unwrap();
                    t
                })
                .collect();
            took.sort();
            println!("{name} by Windows' tar: median {:.2?} ({:.2?}..{:.2?})", took[1], took[0], took[2]);
            std::fs::remove_file(zip).unwrap();
        }
        gone(top);
    }

    #[test]
    fn no_name_leads_out() {
        let to = Path::new(r"C:\x");
        for bad in ["../a", r"..\a", "a/../../b", ".. /a", ".../a", "", "/", "a/ /b"] {
            assert_eq!(below(to, bad), None, "{bad}");
        }
        assert_eq!(below(to, "/a/b.txt").unwrap(), Path::new(r"C:\x\a\b.txt"));
        assert_eq!(below(to, r"C:\a").unwrap(), Path::new(r"C:\x\C_\a"));
        assert_eq!(below(to, "a:b").unwrap(), Path::new(r"C:\x\a_b"));
    }
}

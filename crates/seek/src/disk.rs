//! What Windows tells a normal user about a drive: what is in a folder, by its number, and which folders
//! changed since a point in time. No administrator rights, no service.

use std::collections::{HashMap, HashSet};
use std::sync::{Condvar, Mutex};
use windows::Win32::Foundation::*;
use windows::Win32::Storage::FileSystem::*;
use windows::Win32::System::IO::DeviceIoControl;
use windows::Win32::System::Ioctl::*;
use windows_core::HSTRING;

pub const DIR: u8 = 1;
pub const HIDDEN: u8 = 2;

/// What is in a folder: the names one after the other, and about each where it ends.
#[derive(Default, Clone)]
pub struct Listing {
    pub names: String,
    pub rows: Vec<Row>,
}

#[derive(Clone, Copy)]
pub struct Row {
    pub end: u32,
    /// Seconds since 1970.
    pub time: u32,
    pub flags: u8,
    /// Its number, for a folder that can be entered.
    pub id: u64,
}

impl Listing {
    pub fn iter(&self) -> impl Iterator<Item = (&str, Row)> {
        let mut at = 0;
        self.rows.iter().map(move |r| {
            let name = &self.names[at..r.end as usize];
            at = r.end as usize;
            (name, *r)
        })
    }
}

/// A drive with NTFS that is not taken out while in use.
pub struct Disk {
    top: HANDLE,
    pub letter: char,
    pub root: u64,
    pub serial: u32,
}

// SAFETY: the handle is only read through, which any thread may do.
unsafe impl Send for Disk {}
unsafe impl Sync for Disk {}

impl Drop for Disk {
    fn drop(&mut self) {
        // SAFETY: our own handle.
        let _ = unsafe { CloseHandle(self.top) };
    }
}

/// Where the journal of a drive stands.
#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub struct Mark {
    pub journal: u64,
    pub usn: i64,
}

const SHARE: FILE_SHARE_MODE = FILE_SHARE_MODE(FILE_SHARE_READ.0 | FILE_SHARE_WRITE.0 | FILE_SHARE_DELETE.0);

/// The letters of the drives that can be kept an index of.
pub fn letters() -> Vec<char> {
    // SAFETY: plain queries with buffers of their size.
    unsafe {
        let all = GetLogicalDrives();
        let fits = |c: &char| {
            let top = HSTRING::from(format!("{c}:\\"));
            let mut kind = [0u16; 16];
            const FIXED: u32 = 3;
            GetDriveTypeW(&top) == FIXED && GetVolumeInformationW(&top, None, None, None, None, Some(&mut kind)).is_ok() && String::from_utf16_lossy(&kind).starts_with("NTFS")
        };
        (0..26u8).filter(|i| all >> i & 1 == 1).map(|i| char::from(b'A' + i)).filter(fits).collect()
    }
}

impl Disk {
    pub fn open(letter: char) -> Option<Self> {
        // SAFETY: the handle is closed by drop.
        unsafe {
            let top = CreateFileW(&HSTRING::from(format!(r"\\?\{letter}:\")), FILE_LIST_DIRECTORY.0 | SYNCHRONIZE.0, SHARE, None, OPEN_EXISTING, FILE_FLAG_BACKUP_SEMANTICS, None).ok()?;
            let mut about = BY_HANDLE_FILE_INFORMATION::default();
            let known = GetFileInformationByHandle(top, &mut about);
            let disk = Self { top, letter, root: u64::from(about.nFileIndexHigh) << 32 | u64::from(about.nFileIndexLow), serial: about.dwVolumeSerialNumber };
            known.ok().map(|()| disk)
        }
    }

    /// The number of a folder. None for one on another drive, as behind a link.
    pub fn number(&self, path: &str) -> Option<u64> {
        // SAFETY: the handle is closed here.
        unsafe {
            let h = CreateFileW(&HSTRING::from(path), FILE_READ_ATTRIBUTES.0, SHARE, None, OPEN_EXISTING, FILE_FLAG_BACKUP_SEMANTICS, None).ok()?;
            let mut about = BY_HANDLE_FILE_INFORMATION::default();
            let known = GetFileInformationByHandle(h, &mut about);
            let _ = CloseHandle(h);
            known.ok()?;
            (about.dwVolumeSerialNumber == self.serial).then_some(u64::from(about.nFileIndexHigh) << 32 | u64::from(about.nFileIndexLow))
        }
    }

    /// What is in the folder of this number: nothing where it is gone, None where it is closed to us.
    fn list(&self, id: u64, buf: &mut [u64]) -> Option<Listing> {
        let which = FILE_ID_DESCRIPTOR { dwSize: size_of::<FILE_ID_DESCRIPTOR>() as u32, Type: FileIdType, Anonymous: FILE_ID_DESCRIPTOR_0 { FileId: id as i64 } };
        // What is in the cloud only stays there: a folder tells what is on the drive.
        let how = FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT;
        let mut out = Listing::default();
        // SAFETY: Windows writes whole records into the buffer and says where the next one is.
        unsafe {
            let h = match OpenFileById(self.top, &which, FILE_LIST_DIRECTORY.0 | SYNCHRONIZE.0, SHARE, None, how) {
                Ok(h) => h,
                Err(e) if [ERROR_INVALID_PARAMETER, ERROR_FILE_NOT_FOUND, ERROR_PATH_NOT_FOUND].iter().any(|k| e.code() == k.to_hresult()) => return Some(out),
                Err(_) => return None,
            };
            while GetFileInformationByHandleEx(h, FileIdBothDirectoryInfo, buf.as_mut_ptr().cast(), size_of_val(buf) as u32).is_ok() {
                let mut p = buf.as_ptr().cast::<u8>();
                loop {
                    let e = &*p.cast::<FILE_ID_BOTH_DIR_INFO>();
                    let name = std::slice::from_raw_parts(e.FileName.as_ptr(), e.FileNameLength as usize / 2);
                    if name != [46] && name != [46, 46] {
                        out.names.extend(char::decode_utf16(name.iter().copied()).map(|c| c.unwrap_or(char::REPLACEMENT_CHARACTER)));
                        let dir = e.FileAttributes & FILE_ATTRIBUTE_DIRECTORY.0 != 0;
                        // Links lead elsewhere, but the cloud's folders are marked as such too.
                        let link = e.FileAttributes & FILE_ATTRIBUTE_REPARSE_POINT.0 != 0 && e.EaSize & 0xFFFF_0FFF != 0x9000_001A;
                        out.rows.push(Row {
                            end: out.names.len() as u32,
                            time: (e.LastWriteTime / 10_000_000 - 11_644_473_600).clamp(0, i64::from(u32::MAX)) as u32,
                            flags: if dir { DIR } else { 0 } | if e.FileAttributes & FILE_ATTRIBUTE_HIDDEN.0 != 0 { HIDDEN } else { 0 },
                            id: if dir && !link { e.FileId as u64 } else { 0 },
                        });
                    }
                    if e.NextEntryOffset == 0 {
                        break;
                    }
                    p = p.add(e.NextEntryOffset as usize);
                }
            }
            let _ = CloseHandle(h);
        }
        Some(out)
    }

    /// What is in these folders, and in those below that `known` knows nothing of.
    pub fn walk(&self, from: Vec<u64>, threads: usize, known: &(dyn Fn(u64) -> bool + Sync)) -> HashMap<u64, Listing> {
        struct Work {
            left: Vec<u64>,
            busy: usize,
            seen: HashSet<u64>,
        }
        let seen = from.iter().copied().collect();
        let work = (Mutex::new(Work { left: from, busy: 0, seen }), Condvar::new());
        let one = || {
            let (mut out, mut buf, mut mine) = (HashMap::new(), vec![0u64; 1 << 13], Vec::new());
            loop {
                if mine.is_empty() {
                    let mut w = work.0.lock().unwrap_or_else(|e| e.into_inner());
                    while w.left.is_empty() {
                        if w.busy == 0 {
                            work.1.notify_all();
                            return out;
                        }
                        w = work.1.wait(w).unwrap_or_else(|e| e.into_inner());
                    }
                    let n = (w.left.len() / threads).clamp(1, 64);
                    let at = w.left.len() - n;
                    mine = w.left.split_off(at);
                    w.busy += 1;
                }
                let mut found = Vec::new();
                for id in mine.drain(..) {
                    let Some(l) = self.list(id, &mut buf) else { continue };
                    found.extend(l.rows.iter().map(|r| r.id).filter(|id| *id != 0 && !known(*id)));
                    out.insert(id, l);
                }
                let mut w = work.0.lock().unwrap_or_else(|e| e.into_inner());
                w.busy -= 1;
                found.retain(|id| w.seen.insert(*id));
                w.left.extend(found);
                drop(w);
                work.1.notify_all();
            }
        };
        std::thread::scope(|s| {
            let all: Vec<_> = (1..threads).map(|_| s.spawn(one)).collect();
            let mut out = one();
            for t in all {
                out.extend(t.join().unwrap_or_default());
            }
            out
        })
    }

    fn control(&self, what: u32, ask: &[u8], out: &mut [u64]) -> Option<usize> {
        let mut n = 0;
        // SAFETY: both buffers are as long as said.
        unsafe { DeviceIoControl(self.top, what, (!ask.is_empty()).then_some(ask.as_ptr().cast()), ask.len() as u32, Some(out.as_mut_ptr().cast()), size_of_val(out) as u32, Some(&mut n), None) }.ok()?;
        Some(n as usize)
    }

    /// Where the journal is now, and the oldest it still has.
    pub fn now(&self) -> Option<(Mark, i64)> {
        let mut out = [0u64; 16];
        self.control(FSCTL_QUERY_USN_JOURNAL, &[], &mut out)?;
        // SAFETY: a plain record at the start of a buffer that is longer.
        let j = unsafe { out.as_ptr().cast::<USN_JOURNAL_DATA_V0>().read() };
        Some((Mark { journal: j.UsnJournalID, usn: j.NextUsn }, j.FirstUsn))
    }

    /// The folders in which something came, went or was written since then, and moves the mark along.
    /// `written` says for which of them a write counts. None: the journal does not go back that far.
    pub fn changed(&self, since: &mut Mark, written: &dyn Fn(u64) -> bool) -> Option<Vec<u64>> {
        let (now, first) = self.now()?;
        if now.journal != since.journal || since.usn < first {
            return None;
        }
        const NAMES: u32 = USN_REASON_FILE_CREATE | USN_REASON_FILE_DELETE | USN_REASON_RENAME_NEW_NAME | USN_REASON_RENAME_OLD_NAME | USN_REASON_HARD_LINK_CHANGE;
        const DATA: u32 = USN_REASON_DATA_EXTEND | USN_REASON_DATA_OVERWRITE | USN_REASON_DATA_TRUNCATION | USN_REASON_BASIC_INFO_CHANGE;
        let mut out = HashSet::new();
        let mut asked = HashMap::new();
        let mut buf = vec![0u64; 1 << 15];
        while since.usn < now.usn {
            let ask = READ_USN_JOURNAL_DATA_V0 { StartUsn: since.usn, ReasonMask: NAMES | DATA, ReturnOnlyOnClose: 0, Timeout: 0, BytesToWaitFor: 0, UsnJournalID: since.journal };
            // SAFETY: a plain record, all of whose bytes are set.
            let ask = unsafe { std::slice::from_raw_parts((&raw const ask).cast::<u8>(), size_of_val(&ask)) };
            let n = self.control(FSCTL_READ_UNPRIVILEGED_USN_JOURNAL, ask, &mut buf)?;
            let mut at = 8;
            while at + size_of::<USN_RECORD_V2>() <= n {
                // SAFETY: Windows wrote whole records, each with its length.
                let r = unsafe { &*buf.as_ptr().cast::<u8>().add(at).cast::<USN_RECORD_V2>() };
                let folder = r.ParentFileReferenceNumber;
                if r.Reason & NAMES != 0 || *asked.entry(folder).or_insert_with(|| written(folder)) {
                    out.insert(folder);
                }
                at += (r.RecordLength as usize).max(8);
            }
            let next = buf[0] as i64;
            if n < 8 || next <= since.usn {
                break;
            }
            since.usn = next;
        }
        since.usn = since.usn.max(now.usn);
        Some(out.into_iter().collect())
    }
}

/// How much of the real drives a walk sees, and what stood in its way. Tells no names:
/// `cargo test -p seek -- --ignored --nocapture what_a_walk_sees`.
#[cfg(test)]
#[test]
#[ignore = "reads all folders of this PC"]
fn what_a_walk_sees() {
    for disk in letters().into_iter().filter_map(Disk::open) {
        for threads in [6, 1] {
            let t = std::time::Instant::now();
            let all = disk.walk(vec![disk.root], threads, &|_| false);
            let rows = || all.values().flat_map(|l| &l.rows);
            let (dirs, inside) = (rows().filter(|r| r.flags & DIR != 0).count(), rows().filter(|r| r.id != 0).count());
            let unread: Vec<u64> = rows().map(|r| r.id).filter(|id| *id != 0 && !all.contains_key(id)).collect();
            println!("{} threads: {} names, {dirs} folders, {inside} to be entered, {} entered, {} not, {} empty, {:?}", threads, rows().count(), all.len(), unread.len(), all.values().filter(|l| l.rows.is_empty()).count(), t.elapsed());
            let mut why = HashMap::new();
            for id in &unread {
                let which = FILE_ID_DESCRIPTOR { dwSize: size_of::<FILE_ID_DESCRIPTOR>() as u32, Type: FileIdType, Anonymous: FILE_ID_DESCRIPTOR_0 { FileId: *id as i64 } };
                // SAFETY: a handle that is closed here.
                let e = unsafe { OpenFileById(disk.top, &which, FILE_LIST_DIRECTORY.0 | SYNCHRONIZE.0, SHARE, None, FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT).map(|h| CloseHandle(h).is_ok()).map_err(|e| e.code().0) };
                *why.entry(format!("{e:x?}")).or_insert(0) += 1;
            }
            println!("  opened now: {why:?}");
            if threads == 1 {
                continue;
            }
            // The same folders by their paths, the ordinary way: where the two part.
            let mut left = vec![(format!("{}:/", disk.letter), disk.root)];
            let mut parted = 0;
            while let Some((path, id)) = left.pop() {
                let Some(l) = all.get(&id) else { continue };
                let plain = std::fs::read_dir(&path).into_iter().flatten().flatten().count();
                if plain.abs_diff(l.rows.len()) > 20 {
                    parted += 1;
                    let short: Vec<&str> = path.split('/').take(6).collect();
                    println!("  {} deep, below {}: {} here, {plain} the plain way", path.matches('/').count(), short.join("/"), l.rows.len());
                    if parted > 40 {
                        break;
                    }
                }
                left.extend(l.iter().filter(|r| r.1.id != 0).map(|(name, r)| (format!("{}/{name}", path.trim_end_matches('/')), r.id)));
            }
        }
    }
}

/// Reads ahead what will be looked through, without waiting for it.
#[allow(dead_code)]
pub fn soon(bytes: &[u8]) {
    use windows::Win32::System::Memory::{PrefetchVirtualMemory, WIN32_MEMORY_RANGE_ENTRY};
    let all = [WIN32_MEMORY_RANGE_ENTRY { VirtualAddress: bytes.as_ptr().cast_mut().cast(), NumberOfBytes: bytes.len() }];
    // SAFETY: a hint about memory that is there.
    let _ = unsafe { PrefetchVirtualMemory(windows::Win32::System::Threading::GetCurrentProcess(), &all, 0) };
}

/// True for the first program that asks, for as long as it runs.
pub fn alone() -> bool {
    use windows::Win32::System::Threading::{BELOW_NORMAL_PRIORITY_CLASS, CreateMutexW, GetCurrentProcess, SetPriorityClass};
    // SAFETY: a name of our own; the handle ends with the program.
    unsafe {
        let _ = SetPriorityClass(GetCurrentProcess(), BELOW_NORMAL_PRIORITY_CLASS);
        let mine = CreateMutexW(None, true, windows_core::w!("Local\\meniscus.index"));
        mine.is_ok() && GetLastError() != ERROR_ALREADY_EXISTS
    }
}


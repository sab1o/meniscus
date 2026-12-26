//! The names of a drive in one file, which is only mapped, never read in. Folders stand in the order of the
//! tree, so all that is below one of them is one stretch, and what is in a folder is one stretch of names.
//!
//! In it, one after the other: the names in small letters, each ended by a zero; those that are written
//! otherwise, the same way; for each name where it starts, where its own writing is, when it was changed and
//! its flags; the folders; and the folders by their numbers.

use crate::disk::{DIR, Disk, HIDDEN, Listing, Mark, Row};
use crate::fold;
use memmap2::Mmap;
use std::collections::HashMap;
use std::io::{BufWriter, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

const MAGIC: u64 = 0x31_6b65_6573_6e6d;

/// How near a folder is to its user: their own, anything else, what belongs to programs.
pub const OWN: u32 = 0;
pub const ELSE: u32 = 1;
pub const NOISE: u32 = 2;
/// In the flags of a folder, over how near it is: it or one above it is hidden.
pub const WITHIN: u32 = 4;

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Folder {
    id: [u32; 2],
    /// The name of its own.
    pub own: u32,
    /// The first name in it. Its last one is before the first of the next folder.
    pub first: u32,
    pub parent: u32,
    /// The first folder that is not below it.
    pub end: u32,
    pub flags: u32,
}

impl Folder {
    pub fn id(&self) -> u64 {
        u64::from(self.id[1]) << 32 | u64::from(self.id[0])
    }
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct Head {
    magic: u64,
    journal: u64,
    usn: i64,
    /// The length of the whole file.
    all: u64,
    /// Bytes in small letters and as written, names and folders.
    low: u64,
    own: u64,
    names: u64,
    folders: u64,
}

pub struct Base {
    map: Mmap,
    head: Head,
    at: [usize; 8],
}

fn places(h: &Head) -> [usize; 8] {
    let n = h.names as usize;
    let long = [size_of::<Head>(), h.low as usize, h.own as usize, 4 * (n + 1), 4 * n, 4 * n, n, size_of::<Folder>() * (h.folders as usize + 1)];
    let mut at = 0;
    long.map(|l| {
        at = (at + l).next_multiple_of(8);
        at
    })
}

impl Base {
    pub fn open(path: &Path) -> Option<Self> {
        let file = std::fs::File::open(path).ok()?;
        // SAFETY: nobody writes to a file that has its name already.
        let map = unsafe { Mmap::map(&file) }.ok()?;
        let head = map.get(..size_of::<Head>())?;
        // SAFETY: a plain record; the map begins on a page.
        let head = unsafe { head.as_ptr().cast::<Head>().read() };
        if head.magic != MAGIC || head.all != map.len() as u64 {
            return None;
        }
        let at = places(&head);
        (at[7] + 4 * head.folders as usize == map.len()).then_some(Self { map, head, at })
    }

    pub fn mark(&self) -> Mark {
        Mark { journal: self.head.journal, usn: self.head.usn }
    }

    fn part<T: Copy>(&self, i: usize, n: usize) -> &[T] {
        let from = &self.map[self.at[i]..][..n * size_of::<T>()];
        // SAFETY: plain numbers, on places that eight divides, as many as were just measured.
        unsafe { std::slice::from_raw_parts(from.as_ptr().cast(), n) }
    }

    /// All names in small letters.
    pub fn low(&self) -> &[u8] {
        self.part(0, self.head.low as usize)
    }
    /// Where each name starts among them, and where the last one ends.
    pub fn starts(&self) -> &[u32] {
        self.part(2, self.head.names as usize + 1)
    }
    pub fn times(&self) -> &[u32] {
        self.part(4, self.head.names as usize)
    }
    pub fn flags(&self) -> &[u8] {
        self.part(5, self.head.names as usize)
    }
    /// The folders, and one more that ends the last.
    pub fn folders(&self) -> &[Folder] {
        self.part(6, self.head.folders as usize + 1)
    }

    /// A name as it is written.
    pub fn name(&self, i: usize) -> &str {
        let from = match self.part::<u32>(3, self.head.names as usize)[i] {
            0 => &self.low()[self.starts()[i] as usize..],
            at => &self.part::<u8>(1, self.head.own as usize)[at as usize..],
        };
        let n = memchr::memchr(0, from).unwrap_or(0);
        std::str::from_utf8(&from[..n]).unwrap_or_default()
    }

    /// The folder of this number.
    pub fn folder(&self, id: u64) -> Option<u32> {
        let n = self.head.folders as usize;
        let (all, by) = (self.folders(), self.part::<u32>(7, n));
        by.binary_search_by_key(&id, |f| all[*f as usize].id()).ok().map(|i| by[i])
    }

    /// What was in a folder. `below` are all folders in the order of their own names.
    fn listing(&self, f: usize, below: &[u32]) -> Listing {
        let all = self.folders();
        let mut out = Listing::default();
        for i in all[f].first..all[f + 1].first {
            let at = i as usize;
            out.names.push_str(self.name(at));
            let flags = self.flags()[at];
            // A link is marked as a folder too, and is none here.
            let inside = (flags & DIR != 0).then(|| below.binary_search_by_key(&i, |f| all[*f as usize].own).ok()).flatten();
            out.rows.push(Row { end: out.names.len() as u32, time: self.times()[at], flags, id: inside.map_or(0, |k| all[below[k] as usize].id()) });
        }
        out
    }
}

/// How near what is in a folder of this name is, inside one that is `above`.
pub fn near(name: &str, hidden: bool, top: bool, above: u32) -> u32 {
    // What is built or kept only to be faster counts with them.
    const PROGRAMS: [&str; 11] = ["appdata", "node_modules", "target", "__pycache__", "site-packages", "cache", "caches", "temp", "tmp", "obj", "dist"];
    const SYSTEM: [&str; 6] = ["windows", "program files", "program files (x86)", "programdata", "recovery", "windows.old"];
    let is = |all: &[&str]| all.iter().any(|a| name.eq_ignore_ascii_case(a));
    let noise = hidden || name.starts_with(['.', '$']) || is(&PROGRAMS) || top && is(&SYSTEM);
    if noise { NOISE } else { above }
}

/// What is written as it comes, and how much of it there is.
struct Long {
    to: BufWriter<std::fs::File>,
    len: usize,
}

impl Long {
    fn put(&mut self, b: &[u8]) -> std::io::Result<()> {
        self.len += b.len();
        self.to.write_all(b)
    }
}

/// A file that is only needed on the way.
struct Gone(PathBuf);

impl Drop for Gone {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

/// Writes the names of a drive: what `new` has, and the rest as it was in `old`.
pub fn write(disk: &Disk, mark: Mark, new: &HashMap<u64, Listing>, old: Option<&Base>, home: &str, to: &Path) -> std::io::Result<()> {
    let known = old.map_or(0, |o| o.head.folders as usize);
    let mut below: Vec<u32> = (1..known as u32).collect();
    if let Some(o) = old {
        below.sort_unstable_by_key(|f| o.folders()[*f as usize].own);
    }
    // All that there is of each name goes to the disk as it comes: there are millions, and none is looked at again.
    let part = to.with_extension("new");
    let gone = ["own", "starts", "other", "times", "flags"].map(|e| Gone(to.with_extension(e)));
    let far = |p: &Path, room: usize| std::fs::File::options().read(true).write(true).create(true).truncate(true).open(p).map(|f| Long { to: BufWriter::with_capacity(room, f), len: 0 });
    let side = |i: usize| far(&gone[i].0, 1 << 16);
    let (mut low, mut own, mut starts, mut other, mut times, mut flags) = (far(&part, 1 << 18)?, side(0)?, side(1)?, side(2)?, side(3)?, side(4)?);
    low.to.write_all(&[0u8; size_of::<Head>()])?;
    own.put(&[0])?;
    let mut names = 0u32;
    // A little more than there were: a list that is full takes twice its room.
    let mut folders: Vec<Folder> = Vec::with_capacity(known + known / 32 + 1024);
    // The steps to the user's folder that are still to be taken.
    let home: Vec<String> = home.strip_prefix(&format!("{}:\\", disk.letter)).unwrap_or_default().split('\\').filter(|s| !s.is_empty()).map(str::to_lowercase).collect();
    enum Next {
        Enter { id: u64, own: u32, parent: u32, flags: u32, step: usize },
        Leave(usize),
    }
    let mut left = vec![Next::Enter { id: disk.root, own: 0, parent: 0, flags: ELSE, step: 1 }];
    // Those there were before are a bit each.
    let (mut seen, mut had) = (std::collections::HashSet::new(), vec![0u64; known.div_ceil(64)]);
    while let Some(next) = left.pop() {
        let (id, my, parent, mine, step) = match next {
            Next::Leave(f) => {
                folders[f].end = folders.len() as u32;
                continue;
            }
            Next::Enter { id, own, parent, flags, step } => (id, own, parent, flags, step),
        };
        let was = old.and_then(|o| Some((o, o.folder(id)?)));
        // One folder stands in one place, whatever changed while it was read.
        let first = match was {
            Some((_, f)) => {
                let (word, bit) = (&mut had[f as usize / 64], 1 << (f % 64));
                let first = *word & bit == 0;
                *word |= bit;
                first
            }
            None => seen.insert(id),
        };
        if !first {
            continue;
        }
        let kept;
        let listing = match (new.get(&id), was) {
            (Some(l), _) => l,
            (None, Some((o, f))) => {
                kept = o.listing(f as usize, &below);
                &kept
            }
            // Closed to us.
            (None, None) => continue,
        };
        let f = folders.len();
        folders.push(Folder { id: [id as u32, (id >> 32) as u32], own: my, first: names, parent, end: 0, flags: mine });
        let mut inside = vec![Next::Leave(f)];
        for (name, row) in listing.iter() {
            let i = names;
            names += 1;
            starts.put(&(low.len as u32).to_ne_bytes())?;
            let folded = fold(name);
            other.put(&if folded == name { 0 } else { own.len as u32 }.to_ne_bytes())?;
            if folded != name {
                own.put(name.as_bytes())?;
                own.put(&[0])?;
            }
            low.put(folded.as_bytes())?;
            low.put(&[0])?;
            times.put(&row.time.to_ne_bytes())?;
            flags.put(&[row.flags])?;
            if row.id != 0 {
                let hidden = row.flags & HIDDEN != 0;
                let on = step > 0 && home.get(step - 1).is_some_and(|h| *h == name.to_lowercase());
                let above = if on && step == home.len() { OWN } else { mine & 3 };
                let within = if hidden { WITHIN } else { mine & WITHIN };
                inside.push(Next::Enter { id: row.id, own: i, parent: f as u32, flags: near(name, hidden, f == 0, above) | within, step: if on { step + 1 } else { 0 } });
            }
        }
        // The first is taken next.
        let from = left.len();
        left.append(&mut inside);
        left[from + 1..].reverse();
    }
    starts.put(&(low.len as u32).to_ne_bytes())?;
    let n = folders.len();
    folders.push(Folder { first: names, end: n as u32, ..Default::default() });
    let mut by: Vec<u32> = (0..n as u32).collect();
    by.sort_unstable_by_key(|f| folders[*f as usize].id());

    if low.len.max(own.len) > u32::MAX as usize || n == 0 {
        return Err(std::io::ErrorKind::InvalidData.into());
    }
    let mut head = Head { magic: MAGIC, journal: mark.journal, usn: mark.usn, all: 0, low: low.len as u64, own: own.len as u64, names: u64::from(names), folders: n as u64 };
    let at = places(&head);
    head.all = (at[7] + 4 * n) as u64;
    fn bytes<T: Copy>(v: &[T]) -> &[u8] {
        // SAFETY: records of plain numbers without gaps between them.
        unsafe { std::slice::from_raw_parts(v.as_ptr().cast(), size_of_val(v)) }
    }
    let mut file = low.to.into_inner().map_err(|e| e.into_error())?;
    // Each part begins where `places` says.
    let mut done = size_of::<Head>() + low.len;
    let mut piece = vec![0u8; 1 << 18];
    for (long, at) in [own, starts, other, times, flags].into_iter().zip(&at[1..]) {
        file.write_all(&[0u8; 8][..at - done])?;
        done = at + long.len;
        let mut from = long.to.into_inner().map_err(|e| e.into_error())?;
        from.seek(SeekFrom::Start(0))?;
        loop {
            match from.read(&mut piece)? {
                0 => break,
                n => file.write_all(&piece[..n])?,
            }
        }
    }
    for (b, at) in [bytes(&folders), bytes(&by)].into_iter().zip(&at[6..]) {
        file.write_all(&[0u8; 8][..at - done])?;
        file.write_all(b)?;
        done = at + b.len();
    }
    file.seek(SeekFrom::Start(0))?;
    file.write_all(bytes(&[head]))?;
    file.sync_all()?;
    drop(file);
    std::fs::rename(&part, to)
}

const _: () = assert!(size_of::<Folder>() == 28 && size_of::<Head>() == 64 && DIR == 1);

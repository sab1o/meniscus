//! The names of a drive in one file, which is only mapped, never read in. Folders stand in the order of the
//! tree, so all that is below one of them is one stretch, and what is in a folder is one stretch of names.
//!
//! In it, one after the other: the names in small letters, each ended by a zero (and one at the start so
//! every name sits between zeros); those that are written otherwise, the same way; for each name where it
//! starts, where its own writing is, when it was changed and its flags; the folders; the folders by their
//! numbers; contiguous folder names for fast multi-word ancestor matching; a recency-sorted hot table of
//! the newest user-tier names for sub-millisecond common/extension/typo early-exit; and compact block
//! bitsets (tier masks, separator-dot masks, 3-hash boundary-aware trigrams, exact bigrams, exact stems,
//! and 2-hash folder trigrams) so queries inspect only the blocks that can match.

use crate::disk::{DIR, Disk, HIDDEN, Listing, Mark, Row};
use crate::fold;
use memmap2::Mmap;
use std::collections::HashMap;
use std::io::{BufWriter, Write};
use std::path::Path;

const MAGIC: u64 = 0x34_6b65_6573_6e6d;

/// How near a folder is to its user: their own, anything else, what belongs to programs.
pub const OWN: u32 = 0;
pub const ELSE: u32 = 1;
pub const NOISE: u32 = 2;
/// In the flags of a folder, over how near it is: it or one above it is hidden.
pub const WITHIN: u32 = 4;

/// Target number of names per uniform-tier block.
pub const BLOCK_TARGET: usize = 512;
/// 3-hash Bloom filter buckets for 3-byte trigrams (including leading/trailing `\0`) per file block.
pub const TRI_BUCKETS: usize = 32_768;
/// Alphabet classes for exact 2-byte bigrams (`\0`, `a..=z`, `0..=9`, `.`, `_`, and other).
pub const BI_ALPHA: usize = 40;
pub const BI_BUCKETS: usize = BI_ALPHA * BI_ALPHA;
/// 2-hash Bloom filter buckets for exact full names and stems per file block.
pub const STEM_BUCKETS: usize = 4096;
/// Folders per folder-trigram block (64).
pub const FBLOCK_SHIFT: usize = 6;
/// 2-hash Bloom filter buckets for folder trigrams per folder block.
pub const FTRI_BUCKETS: usize = 2048;
/// Maximum number of newest `OWN` non-noise entries kept sorted by `time DESC` in the hot table.
const HOT_CAP: usize = 65_536;

#[inline]
pub fn tri_buckets(a: u8, b: u8, c: u8) -> (usize, usize, usize) {
    let mut x = u32::from(a) | (u32::from(b) << 8) | (u32::from(c) << 16);
    x ^= x >> 16;
    x = x.wrapping_mul(0x7feb_352d);
    x ^= x >> 15;
    let h1 = (x >> 17) as usize;
    let y = x.wrapping_mul(0x846c_a68b);
    let h2 = ((y ^ (y >> 16)) >> 17) as usize;
    let z = y.wrapping_mul(0x9e37_79b1);
    let h3 = ((z ^ (z >> 15)) >> 17) as usize;
    (h1, h2, h3)
}

#[inline]
pub fn ftri_buckets(a: u8, b: u8, c: u8) -> (usize, usize) {
    let mut x = u32::from(a) | (u32::from(b) << 8) | (u32::from(c) << 16);
    x ^= x >> 16;
    x = x.wrapping_mul(0x7feb_352d);
    x ^= x >> 15;
    let h1 = (x >> 21) as usize;
    let y = x.wrapping_mul(0x846c_a68b);
    let h2 = ((y ^ (y >> 16)) >> 21) as usize;
    (h1, h2)
}

#[inline]
fn bi_class(b: u8) -> usize {
    match b {
        0 => 0,
        b'a'..=b'z' => 1 + (b - b'a') as usize,
        b'0'..=b'9' => 27 + (b - b'0') as usize,
        b'.' => 37,
        b'_' => 38,
        _ => 39,
    }
}

#[inline]
pub fn bi_bucket(a: u8, b: u8) -> usize {
    bi_class(a) * BI_ALPHA + bi_class(b)
}

#[inline]
pub fn stem_buckets(s: &[u8]) -> (usize, usize) {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for &b in s {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    let h2 = h.wrapping_mul(0x9e37_79b9_7f4a_7c15);
    (((h >> 53) as usize) & (STEM_BUCKETS - 1), ((h2 >> 53) as usize) & (STEM_BUCKETS - 1))
}

#[inline]
fn is_sep(b: u8) -> bool {
    b" -._()/\\,&:'[]+".contains(&b)
}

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
    /// Bytes in small letters and as written, names, folders, file blocks and folder blocks.
    low: u64,
    own: u64,
    names: u64,
    folders: u64,
    blocks: u64,
    fblocks: u64,
    /// Contiguous folder-name bytes, hot-table name bytes, hot-table count.
    flow: u64,
    hot_low: u64,
    hot_count: u64,
    /// Maximum timestamp of any eligible `OWN` entry not included in `hot` (valid when `hot_complete == 0`).
    hot_cutoff: u32,
    /// `1` if every eligible `OWN` entry fits in `hot`, `0` otherwise.
    hot_complete: u32,
}

const SECTIONS: usize = 20;

pub struct Base {
    map: Mmap,
    head: Head,
    at: [usize; SECTIONS],
}

fn places(h: &Head) -> [usize; SECTIONS] {
    let n = h.names as usize;
    let nf = h.folders as usize;
    let nb = h.blocks as usize;
    let bw = nb.div_ceil(64);
    let hc = h.hot_count as usize;
    let long = [
        size_of::<Head>(),
        h.low as usize,               // 0: low
        h.own as usize,               // 1: own
        4 * (n + 1),                  // 2: starts
        4 * n,                        // 3: other
        4 * n,                        // 4: times
        n,                            // 5: flags
        size_of::<Folder>() * (nf + 1), // 6: folders
        4 * nf,                       // 7: by
        4 * (nb + 1),                 // 8: block_folders
        8 * 3 * bw,                   // 9: tier_masks
        8 * bw,                       // 10: sep_dot_mask
        8 * TRI_BUCKETS * bw,         // 11: tri_bits
        8 * BI_BUCKETS * bw,          // 12: bi_bits
        8 * STEM_BUCKETS * bw,        // 13: stem_bits
        h.flow as usize,              // 14: folder_low
        4 * nf,                       // 15: folder_starts (nf entries covering folders 1..nf)
        8 * FTRI_BUCKETS * (h.fblocks as usize).div_ceil(64), // 16: ftri_bits
        h.hot_low as usize,           // 17: hot_low
        4 * (hc + 1),                 // 18: hot_starts
    ];
    let mut at = 0;
    let mut out = [0usize; SECTIONS];
    for (i, l) in long.into_iter().enumerate() {
        at = (at + l).next_multiple_of(8);
        out[i] = at;
    }
    out
}

fn total_len(h: &Head, at: &[usize; SECTIONS]) -> usize {
    let hc = h.hot_count as usize;
    at[19] + 8 * hc // 19: hot_entries ([u32; 2] = (folder, name_idx))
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
        (total_len(&head, &at) == map.len()).then_some(Self { map, head, at })
    }

    pub fn mark(&self) -> Mark {
        Mark { journal: self.head.journal, usn: self.head.usn }
    }

    #[inline]
    fn part<T: Copy>(&self, i: usize, n: usize) -> &[T] {
        let from = &self.map[self.at[i]..][..n * size_of::<T>()];
        // SAFETY: plain numbers, on places that eight divides, as many as were just measured.
        unsafe { std::slice::from_raw_parts(from.as_ptr().cast(), n) }
    }

    /// All names in small letters.
    #[inline]
    pub fn low(&self) -> &[u8] {
        self.part(0, self.head.low as usize)
    }
    /// Where each name starts among them, and where the last one ends.
    #[inline]
    pub fn starts(&self) -> &[u32] {
        self.part(2, self.head.names as usize + 1)
    }
    #[inline]
    pub fn times(&self) -> &[u32] {
        self.part(4, self.head.names as usize)
    }
    #[inline]
    pub fn flags(&self) -> &[u8] {
        self.part(5, self.head.names as usize)
    }
    /// The folders, and one more that ends the last.
    #[inline]
    pub fn folders(&self) -> &[Folder] {
        self.part(6, self.head.folders as usize + 1)
    }
    /// Folder boundary of each block (`blocks + 1` entries).
    #[inline]
    pub fn block_folders(&self) -> &[u32] {
        self.part(8, self.head.blocks as usize + 1)
    }
    #[inline]
    pub fn block_count(&self) -> usize {
        self.head.blocks as usize
    }
    #[inline]
    pub fn block_words(&self) -> usize {
        self.block_count().div_ceil(64)
    }
    #[inline]
    pub fn fblock_count(&self) -> usize {
        self.head.fblocks as usize
    }
    #[inline]
    pub fn fblock_words(&self) -> usize {
        self.fblock_count().div_ceil(64)
    }
    #[inline]
    pub fn tier_mask(&self, tier: u32) -> &[u64] {
        let w = self.block_words();
        let all = self.part::<u64>(9, 3 * w);
        &all[tier as usize * w..(tier as usize + 1) * w]
    }
    #[inline]
    pub fn sep_dot_mask(&self) -> &[u64] {
        self.part(10, self.block_words())
    }
    #[inline]
    pub fn tri_row(&self, bucket: usize) -> &[u64] {
        let w = self.block_words();
        let all = self.part::<u64>(11, TRI_BUCKETS * w);
        &all[bucket * w..(bucket + 1) * w]
    }
    #[inline]
    pub fn bi_row(&self, bucket: usize) -> &[u64] {
        let w = self.block_words();
        let all = self.part::<u64>(12, BI_BUCKETS * w);
        &all[bucket * w..(bucket + 1) * w]
    }
    #[inline]
    pub fn stem_row(&self, bucket: usize) -> &[u64] {
        let w = self.block_words();
        let all = self.part::<u64>(13, STEM_BUCKETS * w);
        &all[bucket * w..(bucket + 1) * w]
    }
    /// Contiguous `\0`-bracketed lowercase names of folders `1..nf`.
    #[inline]
    pub fn folder_low(&self) -> &[u8] {
        self.part(14, self.head.flow as usize)
    }
    /// Starts of folders `1..nf` in `folder_low` (`folder_starts[f - 1]..folder_starts[f] - 1` for `f >= 1`).
    #[inline]
    pub fn folder_starts(&self) -> &[u32] {
        self.part(15, self.head.folders as usize)
    }
    #[inline]
    pub fn ftri_row(&self, bucket: usize) -> &[u64] {
        let w = self.fblock_words();
        let all = self.part::<u64>(16, FTRI_BUCKETS * w);
        &all[bucket * w..(bucket + 1) * w]
    }
    #[inline]
    pub fn hot_low(&self) -> &[u8] {
        self.part(17, self.head.hot_low as usize)
    }
    #[inline]
    pub fn hot_starts(&self) -> &[u32] {
        self.part(18, self.head.hot_count as usize + 1)
    }
    #[inline]
    pub fn hot_entries(&self) -> &[[u32; 2]] {
        self.part(19, self.head.hot_count as usize)
    }
    #[inline]
    pub fn hot_count(&self) -> usize {
        self.head.hot_count as usize
    }
    /// Minimum timestamp that strictly beats every excluded `OWN` entry (`None` if all `OWN` entries are in `hot`).
    #[inline]
    pub fn hot_cutoff(&self) -> Option<u32> {
        (self.head.hot_complete == 0).then_some(self.head.hot_cutoff)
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
    const PROGRAMS: [&str; 11] = ["appdata", "node_modules", "target", "__pycache__", "site-packages", "cache", "caches", "temp", "tmp", "obj", "dist"];
    const SYSTEM: [&str; 6] = ["windows", "program files", "program files (x86)", "programdata", "recovery", "windows.old"];
    let is = |all: &[&str]| all.iter().any(|a| name.eq_ignore_ascii_case(a));
    let noise = hidden || name.starts_with(['.', '$']) || is(&PROGRAMS) || top && is(&SYSTEM);
    if noise { NOISE } else { above }
}

/// Writes the names of a drive: what `new` has, and the rest as it was in `old`.
pub fn write(disk: &Disk, mark: Mark, new: &HashMap<u64, Listing>, old: Option<&Base>, home: &str, to: &Path) -> std::io::Result<()> {
    let known = old.map_or(0, |o| o.head.folders as usize);
    let known_names = old.map_or(0, |o| o.head.names as usize);
    let mut below: Vec<u32> = (1..known as u32).collect();
    if let Some(o) = old {
        below.sort_unstable_by_key(|f| o.folders()[*f as usize].own);
    }
    let mut low: Vec<u8> = Vec::with_capacity(old.map_or(1 << 20, |o| o.head.low as usize + 65_536));
    let mut own: Vec<u8> = Vec::with_capacity(old.map_or(1 << 18, |o| o.head.own as usize + 16_384));
    let mut starts: Vec<u32> = Vec::with_capacity(known_names + 4096);
    let mut other: Vec<u32> = Vec::with_capacity(known_names + 4096);
    let mut times: Vec<u32> = Vec::with_capacity(known_names + 4096);
    let mut flags: Vec<u8> = Vec::with_capacity(known_names + 4096);
    // Leading sentinel zero so every name is bracketed by zeros (`\0name\0`).
    low.push(0);
    own.push(0);
    let mut names = 0u32;
    let mut folders: Vec<Folder> = Vec::with_capacity(known + known / 32 + 1024);
    let home: Vec<String> = home.strip_prefix(&format!("{}:\\", disk.letter)).unwrap_or_default().split('\\').filter(|s| !s.is_empty()).map(str::to_lowercase).collect();
    enum Next {
        Enter { id: u64, own: u32, parent: u32, flags: u32, step: usize },
        Leave(usize),
    }
    let mut left = vec![Next::Enter { id: disk.root, own: 0, parent: 0, flags: ELSE, step: 1 }];
    let (mut seen, mut had) = (std::collections::HashSet::new(), vec![0u64; known.div_ceil(64)]);
    let mut folded_buf = String::new();
    while let Some(next) = left.pop() {
        let (id, my, parent, mine, step) = match next {
            Next::Leave(f) => {
                folders[f].end = folders.len() as u32;
                continue;
            }
            Next::Enter { id, own, parent, flags, step } => (id, own, parent, flags, step),
        };
        let was = old.and_then(|o| Some((o, o.folder(id)?)));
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
            (None, None) => continue,
        };
        let f = folders.len();
        folders.push(Folder { id: [id as u32, (id >> 32) as u32], own: my, first: names, parent, end: 0, flags: mine });
        let mut inside = vec![Next::Leave(f)];
        for (name, row) in listing.iter() {
            let i = names;
            names += 1;
            starts.push(low.len() as u32);
            if name.is_ascii() {
                if name.bytes().any(|b| b.is_ascii_uppercase()) {
                    other.push(own.len() as u32);
                    own.extend_from_slice(name.as_bytes());
                    own.push(0);
                    low.extend(name.bytes().map(|b| b.to_ascii_lowercase()));
                } else {
                    other.push(0);
                    low.extend_from_slice(name.as_bytes());
                }
            } else {
                folded_buf.clear();
                folded_buf.push_str(&fold(name));
                if folded_buf == name {
                    other.push(0);
                } else {
                    other.push(own.len() as u32);
                    own.extend_from_slice(name.as_bytes());
                    own.push(0);
                }
                low.extend_from_slice(folded_buf.as_bytes());
            }
            low.push(0);
            times.push(row.time);
            flags.push(row.flags);
            if row.id != 0 {
                let hidden = row.flags & HIDDEN != 0;
                let on = step > 0 && home.get(step - 1).is_some_and(|h| h.eq_ignore_ascii_case(name) || *h == name.to_lowercase());
                let above = if on && step == home.len() { OWN } else { mine & 3 };
                let within = if hidden { WITHIN } else { mine & WITHIN };
                inside.push(Next::Enter { id: row.id, own: i, parent: f as u32, flags: near(name, hidden, f == 0, above) | within, step: if on { step + 1 } else { 0 } });
            }
        }
        let from = left.len();
        left.append(&mut inside);
        left[from + 1..].reverse();
    }
    starts.push(low.len() as u32);
    let nf = folders.len();
    folders.push(Folder { first: names, end: nf as u32, ..Default::default() });
    let mut by: Vec<u32> = (0..nf as u32).collect();
    by.sort_unstable_by_key(|f| folders[*f as usize].id());

    if low.len().max(own.len()) > u32::MAX as usize || nf == 0 {
        return Err(std::io::ErrorKind::InvalidData.into());
    }

    // Partition folders into contiguous uniform-tier blocks of ~BLOCK_TARGET names.
    let mut block_folders: Vec<u32> = Vec::with_capacity((names as usize / BLOCK_TARGET) + 64);
    let mut cur_names = 0usize;
    let mut cur_tier = u32::MAX;
    for f in 0..nf {
        let tier = folders[f].flags & 3;
        let f_names = (folders[f + 1].first - folders[f].first) as usize;
        if block_folders.is_empty() || tier != cur_tier || cur_names >= BLOCK_TARGET {
            block_folders.push(f as u32);
            cur_names = f_names;
            cur_tier = tier;
        } else {
            cur_names += f_names;
        }
    }
    let nb = block_folders.len();
    block_folders.push(nf as u32);
    let bw = nb.div_ceil(64);
    let fblocks = nf.div_ceil(1 << FBLOCK_SHIFT);
    let fw = fblocks.div_ceil(64);

    let mut tier_masks = vec![0u64; 3 * bw];
    for b in 0..nb {
        let f0 = block_folders[b] as usize;
        let tier = (folders[f0].flags & 3).min(2) as usize;
        tier_masks[tier * bw + (b >> 6)] |= 1u64 << (b & 63);
    }

    // Build file-block bitsets (3-hash boundary-aware trigrams, exact bigrams, 2-hash stems, sep-dot mask)
    // in parallel by 64-block word for L2 cache locality.
    let mut tri_bits = vec![0u64; TRI_BUCKETS * bw];
    let mut bi_bits = vec![0u64; BI_BUCKETS * bw];
    let mut stem_bits = vec![0u64; STEM_BUCKETS * bw];
    let mut sep_dot_mask = vec![0u64; bw];
    let workers = crate::threads().min(bw.max(1));
    let word_results: Vec<(usize, u64, Vec<u64>, Vec<u64>, Vec<u64>)> = {
        let next_w = std::sync::atomic::AtomicUsize::new(0);
        let low_ref = &low;
        let starts_ref = &starts;
        let flags_ref = &flags;
        let folders_ref = &folders;
        let bf_ref = &block_folders;
        let run = || {
            let mut mine = Vec::new();
            loop {
                let w = next_w.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                if w >= bw {
                    break;
                }
                let mut tri = vec![0u64; TRI_BUCKETS];
                let mut bi = vec![0u64; BI_BUCKETS];
                let mut stem = vec![0u64; STEM_BUCKETS];
                let mut sep_dot = 0u64;
                let b_from = w * 64;
                let b_to = (b_from + 64).min(nb);
                for b in b_from..b_to {
                    let bit = 1u64 << (b & 63);
                    let f0 = bf_ref[b] as usize;
                    let f1 = bf_ref[b + 1] as usize;
                    let i0 = folders_ref[f0].first as usize;
                    let i1 = folders_ref[f1].first as usize;
                    for i in i0..i1 {
                        let s0 = starts_ref[i] as usize;
                        let s1 = starts_ref[i + 1] as usize - 1;
                        let name = &low_ref[s0..s1];
                        let len = name.len();
                        if len == 0 {
                            continue;
                        }
                        bi[bi_bucket(0, name[0])] |= bit;
                        bi[bi_bucket(name[len - 1], 0)] |= bit;
                        if len == 1 {
                            let (a, c, d) = tri_buckets(0, name[0], 0);
                            tri[a] |= bit;
                            tri[c] |= bit;
                            tri[d] |= bit;
                        } else {
                            let (a, c, d) = tri_buckets(0, name[0], name[1]);
                            tri[a] |= bit;
                            tri[c] |= bit;
                            tri[d] |= bit;
                            let (a, c, d) = tri_buckets(name[len - 2], name[len - 1], 0);
                            tri[a] |= bit;
                            tri[c] |= bit;
                            tri[d] |= bit;
                            for k in 0..len - 1 {
                                bi[bi_bucket(name[k], name[k + 1])] |= bit;
                            }
                            if len >= 3 {
                                for k in 0..len - 2 {
                                    let (a, c, d) = tri_buckets(name[k], name[k + 1], name[k + 2]);
                                    tri[a] |= bit;
                                    tri[c] |= bit;
                                    tri[d] |= bit;
                                }
                            }
                        }
                        let (h1, h2) = stem_buckets(name);
                        stem[h1] |= bit;
                        stem[h2] |= bit;
                        if let Some(dot) = memchr::memrchr(b'.', name)
                            && dot > 0
                        {
                            let (h1, h2) = stem_buckets(&name[..dot]);
                            stem[h1] |= bit;
                            stem[h2] |= bit;
                            if flags_ref[i] & (DIR | HIDDEN) == 0 && !matches!(name[0], b'.' | b'$' | b'~') && is_sep(name[dot - 1]) {
                                sep_dot |= bit;
                            }
                        }
                    }
                }
                mine.push((w, sep_dot, tri, bi, stem));
            }
            mine
        };
        if workers <= 1 {
            run()
        } else {
            std::thread::scope(|s| {
                let others: Vec<_> = (1..workers).map(|_| s.spawn(run)).collect();
                let mut all = run();
                for t in others {
                    all.extend(t.join().unwrap_or_default());
                }
                all
            })
        }
    };
    for (w, sd, tri, bi, stem) in word_results {
        sep_dot_mask[w] = sd;
        for (bucket, &val) in tri.iter().enumerate() {
            tri_bits[bucket * bw + w] = val;
        }
        for (bucket, &val) in bi.iter().enumerate() {
            bi_bits[bucket * bw + w] = val;
        }
        for (bucket, &val) in stem.iter().enumerate() {
            stem_bits[bucket * bw + w] = val;
        }
    }

    // Build contiguous folder names (`folder_low` + `folder_starts`) and 2-hash folder-trigram bitset.
    let mut folder_low: Vec<u8> = Vec::with_capacity(nf * 16 + 1);
    let mut folder_starts: Vec<u32> = Vec::with_capacity(nf);
    folder_low.push(0);
    let mut ftri_bits = vec![0u64; FTRI_BUCKETS * fw];
    for f in 1..nf {
        folder_starts.push(folder_low.len() as u32);
        let own_i = folders[f].own as usize;
        let name = &low[starts[own_i] as usize..starts[own_i + 1] as usize - 1];
        folder_low.extend_from_slice(name);
        folder_low.push(0);
        if name.len() >= 3 {
            let fb = f >> FBLOCK_SHIFT;
            let w = fb >> 6;
            let bit = 1u64 << (fb & 63);
            for k in 0..name.len() - 2 {
                let (a, c) = ftri_buckets(name[k], name[k + 1], name[k + 2]);
                ftri_bits[a * fw + w] |= bit;
                ftri_bits[c * fw + w] |= bit;
            }
        }
    }
    folder_starts.push(folder_low.len() as u32);

    // Build recency-sorted `hot` table of the newest eligible `OWN` entries (`noise == OWN`).
    let mut own_items: Vec<(u32, u32, u32)> = Vec::new();
    for f in 0..nf {
        if folders[f].flags & 3 != OWN {
            continue;
        }
        let i0 = folders[f].first as usize;
        let i1 = folders[f + 1].first as usize;
        for i in i0..i1 {
            if flags[i] & HIDDEN != 0 {
                continue;
            }
            let s0 = starts[i] as usize;
            let first_b = low[s0];
            if matches!(first_b, 0 | b'.' | b'$' | b'~') {
                continue;
            }
            own_items.push((times[i], f as u32, i as u32));
        }
    }
    let (hot_complete, hot_cutoff) = if own_items.len() <= HOT_CAP {
        own_items.sort_unstable_by(|a, b| b.0.cmp(&a.0).then_with(|| a.2.cmp(&b.2)));
        (1u32, 0u32)
    } else {
        let (_, _, rest) = own_items.select_nth_unstable_by(HOT_CAP - 1, |a, b| b.0.cmp(&a.0).then_with(|| a.2.cmp(&b.2)));
        let cutoff = rest.iter().map(|x| x.0).max().unwrap_or(0);
        own_items.truncate(HOT_CAP);
        own_items.sort_unstable_by(|a, b| b.0.cmp(&a.0).then_with(|| a.2.cmp(&b.2)));
        (0u32, cutoff)
    };
    let hot_count = own_items.len();
    let mut hot_low: Vec<u8> = Vec::with_capacity(hot_count * 24 + 1);
    let mut hot_starts: Vec<u32> = Vec::with_capacity(hot_count + 1);
    let mut hot_entries: Vec<[u32; 2]> = Vec::with_capacity(hot_count);
    hot_low.push(0);
    for &(_, f, i) in &own_items {
        hot_starts.push(hot_low.len() as u32);
        let s0 = starts[i as usize] as usize;
        let s1 = starts[i as usize + 1] as usize - 1;
        hot_low.extend_from_slice(&low[s0..s1]);
        hot_low.push(0);
        hot_entries.push([f, i]);
    }
    hot_starts.push(hot_low.len() as u32);

    if folder_low.len().max(hot_low.len()) > u32::MAX as usize {
        return Err(std::io::ErrorKind::InvalidData.into());
    }

    let mut head = Head {
        magic: MAGIC,
        journal: mark.journal,
        usn: mark.usn,
        all: 0,
        low: low.len() as u64,
        own: own.len() as u64,
        names: u64::from(names),
        folders: nf as u64,
        blocks: nb as u64,
        fblocks: fblocks as u64,
        flow: folder_low.len() as u64,
        hot_low: hot_low.len() as u64,
        hot_count: hot_count as u64,
        hot_cutoff,
        hot_complete,
    };
    let at = places(&head);
    head.all = total_len(&head, &at) as u64;

    fn bytes<T: Copy>(v: &[T]) -> &[u8] {
        // SAFETY: records of plain numbers without gaps between them.
        unsafe { std::slice::from_raw_parts(v.as_ptr().cast(), size_of_val(v)) }
    }

    let part = to.with_extension("new");
    let file = std::fs::File::options().write(true).create(true).truncate(true).open(&part)?;
    let mut out = BufWriter::with_capacity(1 << 20, file);
    out.write_all(bytes(&[head]))?;
    let mut done = size_of::<Head>();
    let sections: [&[u8]; SECTIONS] = [
        &low,
        &own,
        bytes(&starts),
        bytes(&other),
        bytes(&times),
        &flags,
        bytes(&folders),
        bytes(&by),
        bytes(&block_folders),
        bytes(&tier_masks),
        bytes(&sep_dot_mask),
        bytes(&tri_bits),
        bytes(&bi_bits),
        bytes(&stem_bits),
        &folder_low,
        bytes(&folder_starts),
        bytes(&ftri_bits),
        &hot_low,
        bytes(&hot_starts),
        bytes(&hot_entries),
    ];
    for (data, &off) in sections.into_iter().zip(&at) {
        if off > done {
            out.write_all(&[0u8; 8][..off - done])?;
        }
        out.write_all(data)?;
        done = off + data.len();
    }
    let file = out.into_inner().map_err(|e| e.into_error())?;
    file.sync_all()?;
    drop(file);
    std::fs::rename(&part, to)
}

const _: () = assert!(size_of::<Folder>() == 28 && size_of::<Head>() == 112 && DIR == 1);

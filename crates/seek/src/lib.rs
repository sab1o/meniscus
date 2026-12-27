//! Finds files by their names on whole drives, without a service, without administrator rights and with
//! nothing that keeps running. The names stand in a file (`base`). Before a search, the journal that Windows
//! keeps anyway says which folders changed since the file was written: those are read again (`disk`). When
//! there are many of them, a program that ends right after writes the file anew.
#![cfg(windows)]

mod base;
mod disk;
mod query;
pub mod typo;
mod made;
#[cfg(test)]
mod measure;

#[doc(hidden)]
pub use made::{made_again, made_up};

use base::{Base, ELSE, FBLOCK_SHIFT, NOISE, OWN, WITHIN, bi_bucket, ftri_buckets, stem_buckets, tri_buckets};
use disk::{DIR, Disk, HIDDEN, Listing, Mark};
pub use query::{Clock, Query, Term, Want, date};
use memchr::memmem::Finder;
use std::cmp::Reverse;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering::Relaxed};
use std::sync::{Arc, Condvar, Mutex, OnceLock};

/// So many folders read again before a search are enough to write the file anew.
const MANY: usize = 600;
/// With so many it is not worth it to read them just for now.
const TOO_MANY: usize = 20_000;

/// Small letters without accents, so that a name is found however it is typed.
pub fn fold(s: &str) -> String {
    if s.is_ascii() {
        return s.to_ascii_lowercase();
    }
    let mut out = String::with_capacity(s.len());
    for l in s.chars().flat_map(char::to_lowercase) {
        out.push(match l {
            '\u{E0}'..='\u{E5}' => 'a',
            'ç' => 'c',
            '\u{E8}'..='\u{EB}' => 'e',
            '\u{EC}'..='\u{EF}' => 'i',
            'ñ' => 'n',
            '\u{F2}'..='\u{F6}' => 'o',
            '\u{F9}'..='\u{FC}' => 'u',
            'ý' | 'ÿ' => 'y',
            '’' => '\'',
            c => c,
        });
    }
    out
}

/// The parts of a query. A star stands for anything, which is what is looked for already.
pub fn words(q: &str) -> Vec<String> {
    fold(q).split([' ', '*']).filter(|w| !w.is_empty()).map(str::to_string).collect()
}

pub struct Ask<'a> {
    /// What is typed: see [`Query`].
    pub words: &'a str,
    /// Only what is below this folder.
    pub under: Option<&'a str>,
    /// Also what is hidden, or below something hidden.
    pub hidden: bool,
    pub most: usize,
    /// What belongs to programs only where its whole name was typed.
    pub quiet: bool,
    /// The newest question there is, and this one's number: an old one is given up.
    pub live: Option<(&'a AtomicU64, u64)>,
}

impl Ask<'_> {
    fn stale(&self) -> bool {
        self.live.is_some_and(|(now, mine)| now.load(Relaxed) != mine)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Hit {
    pub path: String,
    pub dir: bool,
    /// When it was changed, in seconds since 1970.
    pub time: u32,
    /// Its size, where large ones were asked for.
    pub size: Option<u64>,
}

/// How well something fits: how near it is (a whole name before all), how its name fits, and what
/// changed last comes first.
type Fit = (u32, u8, Reverse<u32>);

/// A name that was typed a little wrong.
const TYPO: u8 = 6;

/// Where a hit stands: a name of the file, or one of a folder that was read again.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum At {
    Base(u32, u32),
    New(u64, u32),
}

/// A lightweight parked worker pool scoped to an [`Index`]: zero threads at rest until a large query needs
/// them, zero CPU while idle, and cleanly joined when the index is dropped.
struct PoolJob {
    func: fn(*const (), usize),
    data: *const (),
    workers: usize,
}

// SAFETY: `Pool::run` blocks on the completion condvar until every worker finishes reading `data`.
unsafe impl Send for PoolJob {}

struct PoolState {
    epoch: u64,
    job: Option<PoolJob>,
    left: usize,
    stop: bool,
}

pub(crate) struct Pool {
    shared: Arc<(Mutex<PoolState>, Condvar, Condvar)>,
    handles: Vec<std::thread::JoinHandle<()>>,
    turn: Mutex<()>,
}

impl Pool {
    fn new(count: usize) -> Self {
        let count = count.saturating_sub(1);
        let shared = Arc::new((Mutex::new(PoolState { epoch: 0, job: None, left: 0, stop: false }), Condvar::new(), Condvar::new()));
        let mut handles = Vec::with_capacity(count);
        for id in 1..=count {
            let s = shared.clone();
            if let Ok(h) = std::thread::Builder::new().name(format!("seek {id}")).spawn(move || {
                let mut seen = 0u64;
                let mut st = s.0.lock().unwrap_or_else(|e| e.into_inner());
                loop {
                    while !st.stop && (st.epoch == seen || st.job.as_ref().is_none_or(|j| id >= j.workers)) {
                        st = s.1.wait(st).unwrap_or_else(|e| e.into_inner());
                    }
                    if st.stop {
                        return;
                    }
                    seen = st.epoch;
                    let (func, data) = match &st.job {
                        Some(j) => (j.func, j.data),
                        None => continue,
                    };
                    drop(st);
                    func(data, id);
                    st = s.0.lock().unwrap_or_else(|e| e.into_inner());
                    st.left -= 1;
                    if st.left == 0 {
                        s.2.notify_one();
                    }
                }
            }) {
                handles.push(h);
            }
        }
        Self { shared, handles, turn: Mutex::new(()) }
    }

    /// Runs `f(worker_id)` on up to `n` threads (including the calling thread as `0`).
    fn run<F: Fn(usize) + Sync>(&self, n: usize, f: F) {
        let total = n.min(self.handles.len() + 1).max(1);
        if total <= 1 {
            f(0);
            return;
        }
        let _guard = self.turn.lock().unwrap_or_else(|e| e.into_inner());
        fn trampoline<F: Fn(usize) + Sync>(ptr: *const (), id: usize) {
            // SAFETY: `f` lives on the caller's stack until `left == 0`.
            let f = unsafe { &*ptr.cast::<F>() };
            f(id);
        }
        {
            let mut st = self.shared.0.lock().unwrap_or_else(|e| e.into_inner());
            st.epoch += 1;
            st.left = total - 1;
            st.job = Some(PoolJob { func: trampoline::<F>, data: (&raw const f).cast(), workers: total });
            self.shared.1.notify_all();
        }
        f(0);
        let mut st = self.shared.0.lock().unwrap_or_else(|e| e.into_inner());
        while st.left > 0 {
            st = self.shared.2.wait(st).unwrap_or_else(|e| e.into_inner());
        }
        st.job = None;
    }
}

impl Drop for Pool {
    fn drop(&mut self) {
        {
            let mut st = self.shared.0.lock().unwrap_or_else(|e| e.into_inner());
            st.stop = true;
            self.shared.1.notify_all();
        }
        for h in self.handles.drain(..) {
            let _ = h.join();
        }
    }
}

/// The words of a question, ready to be looked for.
struct Words {
    query: Query,
    all: u32,
    plain: u32,
    /// Met by a folder of the word as by the file.
    place: u32,
    /// The words, the longest first: the best to look for.
    order: Vec<usize>,
    each: Vec<Finder<'static>>,
    whole: Finder<'static>,
    /// `\0<query.all>` for fast prefix-only scanning.
    prefix_whole: Finder<'static>,
    /// For a single `.ext` query: `.<ext>\0` matches only files with that exact ending.
    dot_end: Option<Finder<'static>>,
}

/// What a file is, beside its name.
#[derive(Clone, Copy)]
struct About {
    dir: bool,
    time: u32,
    /// The words that its folders meet.
    folder: u32,
}

impl Words {
    fn new(q: &str, clock: Clock) -> Option<Self> {
        let query = Query::new(q, clock);
        let terms = &query.terms;
        let mask = |f: &dyn Fn(&Term) -> bool| terms.iter().enumerate().filter(|t| f(t.1)).fold(0u32, |m, t| m | 1 << t.0);
        let (all, plain, place) = (mask(&|_| true), mask(&Term::plain), mask(&|t| t.want == Some(Want::Place)));
        let mut order: Vec<usize> = (0..terms.len()).collect();
        order.sort_by_key(|&i| Reverse(terms[i].word.len()));
        let each = terms.iter().map(|t| Finder::new(t.word.as_bytes()).into_owned()).collect();
        let whole = Finder::new(query.all.as_bytes()).into_owned();
        let mut pbuf = Vec::with_capacity(query.all.len() + 1);
        pbuf.push(0);
        pbuf.extend_from_slice(query.all.as_bytes());
        let prefix_whole = Finder::new(&pbuf).into_owned();
        let dot_end = (terms.len() == 1 && terms[0].word.starts_with('.') && terms[0].written()).then(|| {
            let mut ebuf = Vec::with_capacity(terms[0].word.len() + 1);
            ebuf.extend_from_slice(terms[0].word.as_bytes());
            ebuf.push(0);
            Finder::new(&ebuf).into_owned()
        });
        (!terms.is_empty()).then_some(Self { query, all, plain, place, order, each, whole, prefix_whole, dot_end })
    }

    /// One word to be written in the name: nothing else to ask.
    fn simple(&self) -> bool {
        self.query.terms.len() == 1 && self.query.terms[0].plain()
    }

    /// The words that the name of a folder meets.
    fn folder(&self, name: &[u8]) -> u32 {
        (0..self.each.len()).filter(|&i| (self.plain | self.place) >> i & 1 == 1 && self.each[i].find(name).is_some()).fold(0, |m, i| m | 1 << i)
    }

    /// The words the file meets by itself.
    fn own(&self, name: &[u8], about: About, of: u32) -> u32 {
        let has = |i: usize| self.query.terms[i].met(name, about.dir, about.time, || self.each[i].find(name).is_some());
        (0..self.each.len()).filter(|&i| of >> i & 1 == 1 && has(i)).fold(about.folder & self.place, |m, i| m | 1 << i)
    }

    /// Whether all words are met, one at least by the file itself.
    fn meets(&self, name: &[u8], about: About) -> bool {
        let folders = about.folder & (self.plain | self.place);
        let need = self.all & !folders;
        let own = self.own(name, about, need);
        need & !own == 0 && (own != 0 || self.own(name, about, folders) != 0)
    }

    /// How a name fits: it is what was typed, it starts so, a word in it does, it is somewhere in it, it
    /// has the words apart, or it is met otherwise.
    fn fit(&self, name: &[u8]) -> u8 {
        let long = self.query.all.len();
        let (mut best, mut at) = (5, 0);
        while best > 2 && let Some(i) = self.whole.find(&name[at..]).map(|i| at + i) {
            at = i + 1;
            let rest = &name[i + long..];
            let is = match i {
                0 if rest.is_empty() || rest[0] == b'.' && !rest[1..].contains(&b'.') => 0,
                0 => 1,
                _ if b" -._()/\\,&:'[]+".contains(&name[i - 1]) => 2,
                _ => 3,
            };
            best = best.min(is);
        }
        if best == 5 && self.each.iter().all(|w| w.find(name).is_some()) { 4 } else { best }
    }

    /// Fit when `name` is already known to start with `self.query.all`.
    #[inline]
    fn fit_prefix(&self, name: &[u8]) -> u8 {
        let rest = &name[self.query.all.len()..];
        if rest.is_empty() || rest[0] == b'.' && !rest[1..].contains(&b'.') { 0 } else { 1 }
    }

    /// The longest word that may be typed wrong, with how wrong.
    fn mistaken(&self) -> Option<(usize, usize)> {
        let i = self.order.iter().copied().find(|&i| self.query.terms[i].plain())?;
        let most = typo::most(&self.query.terms[i].word);
        (most > 0).then_some((i, most))
    }

    /// Whether the word `i` is close to some word in the name, and the others are met.
    fn nearly(&self, name: &[u8], about: About, (i, most): (usize, usize)) -> bool {
        let others = self.all & !(1 << i) & !(about.folder & (self.plain | self.place));
        others & !self.own(name, about, others) == 0 && self.each[i].find(name).is_none() && typo::close(name, self.query.terms[i].word.as_bytes(), most)
    }
}

/// The best so many of any number.
struct Best {
    most: usize,
    all: Vec<(Fit, At)>,
    /// The last of the best so many, once there were more: nothing after it is among them.
    worst: Fit,
}

impl Best {
    fn new(most: usize) -> Self {
        Self { most: most.max(1), all: Vec::new(), worst: (u32::MAX, u8::MAX, Reverse(0)) }
    }

    fn with_floor(most: usize, worst: Fit) -> Self {
        Self { most: most.max(1), all: Vec::new(), worst }
    }

    /// Takes it, unless enough nearer ones are there. `near`: how near its folder and itself are.
    #[inline]
    fn take(&mut self, near: u32, at: At, time: u32, quiet: bool, fit: impl FnOnce() -> Option<u8>) {
        if near >= NOISE && near + 1 > self.worst.0 && !quiet {
            return;
        }
        let Some(fit) = fit() else { return };
        if quiet && near >= NOISE && fit > 0 {
            return;
        }
        let class = if fit == 0 && near < NOISE { 0 } else { near + 1 };
        if (class, fit, Reverse(time)) <= self.worst {
            self.add((class, fit, Reverse(time)), at);
        }
    }

    #[inline]
    fn add(&mut self, fit: Fit, at: At) {
        self.all.push((fit, at));
        if self.all.len() >= self.most * 2 + 128 {
            self.cut();
        }
    }

    fn cut(&mut self) {
        if self.all.len() > self.most {
            let cut_worst = self.all.select_nth_unstable(self.most - 1).1.0;
            if cut_worst < self.worst {
                self.worst = cut_worst;
            }
            self.all.truncate(self.most);
        }
    }

    fn tighten(&mut self) {
        if self.all.len() >= self.most {
            let cut_worst = self.all.select_nth_unstable(self.most - 1).1.0;
            if cut_worst < self.worst {
                self.worst = cut_worst;
            }
            self.all.truncate(self.most);
        }
    }
}

/// Non-overlapping folder intervals `(start, end, word_mask)` for a stretch of the tree.
struct FolderHits {
    /// Sorted disjoint intervals `(from_folder, to_folder, met_mask)`.
    runs: Vec<(u32, u32, u32)>,
    /// Per term `i`: file-block bitmask of blocks containing any folder that meets term `i` (built lazily).
    term_blocks: Vec<Vec<u64>>,
}

impl FolderHits {
    fn empty(terms: usize) -> Self {
        Self { runs: Vec::new(), term_blocks: vec![Vec::new(); terms] }
    }

    /// Populates `term_blocks` from `runs` if not yet built.
    fn ensure_term_blocks(&mut self, base: &Base, terms: usize) {
        if self.runs.is_empty() || self.term_blocks.iter().any(|v| !v.is_empty()) {
            return;
        }
        let bf = base.block_folders();
        let bw = base.block_words();
        let nb = base.block_count();
        self.term_blocks = vec![vec![0u64; bw]; terms];
        for &(start, end, mask) in &self.runs {
            let b0 = bf.partition_point(|&x| x <= start).saturating_sub(1);
            let b1 = bf.partition_point(|&x| x < end).min(nb);
            if b0 < b1 {
                let mut m = mask;
                while m != 0 {
                    let ti = m.trailing_zeros() as usize;
                    set_bit_range(&mut self.term_blocks[ti], b0, b1);
                    m &= m - 1;
                }
            }
        }
    }

    #[inline]
    fn met(&self, f: u32) -> u32 {
        let i = self.runs.partition_point(|r| r.1 <= f);
        match self.runs.get(i) {
            Some(&(s, _, m)) if s <= f => m,
            _ => 0,
        }
    }

    /// Calls `each((sub_start, sub_end), folder_met)` for contiguous folder sub-ranges of `(a, b)`
    /// that share the same ancestor-folder match mask.
    fn split(&self, (a, b): (usize, usize), mut each: impl FnMut((usize, usize), u32)) {
        if self.runs.is_empty() {
            each((a, b), 0);
            return;
        }
        let mut cur = a;
        let mut idx = self.runs.partition_point(|r| (r.1 as usize) <= a);
        while cur < b {
            if idx >= self.runs.len() {
                each((cur, b), 0);
                break;
            }
            let (rs, re, mask) = (self.runs[idx].0 as usize, self.runs[idx].1 as usize, self.runs[idx].2);
            if rs >= b {
                each((cur, b), 0);
                break;
            }
            if cur < rs {
                each((cur, rs), 0);
                cur = rs;
            }
            let to = re.min(b);
            if cur < to {
                each((cur, to), mask);
                cur = to;
            }
            if re <= cur {
                idx += 1;
            }
        }
    }
}

// ---- bitset helpers

fn set_bit_range(bits: &mut [u64], from: usize, to: usize) {
    if from >= to {
        return;
    }
    let w0 = from >> 6;
    let w1 = (to - 1) >> 6;
    if w0 == w1 {
        let lo = !0u64 << (from & 63);
        let hi = !0u64 >> (63 - ((to - 1) & 63));
        bits[w0] |= lo & hi;
    } else {
        bits[w0] |= !0u64 << (from & 63);
        for w in &mut bits[w0 + 1..w1] {
            *w = !0u64;
        }
        bits[w1] |= !0u64 >> (63 - ((to - 1) & 63));
    }
}

#[inline]
fn and_slice(dst: &mut [u64], src: &[u64]) -> bool {
    let mut any = 0u64;
    for (d, &s) in dst.iter_mut().zip(src) {
        *d &= s;
        any |= *d;
    }
    any != 0
}

#[inline]
fn or_slice(dst: &mut [u64], src: &[u64]) {
    for (d, &s) in dst.iter_mut().zip(src) {
        *d |= s;
    }
}

fn popcount(bits: &[u64]) -> usize {
    bits.iter().map(|w| w.count_ones() as usize).sum()
}

/// Intersects `out` with all 3-hash trigrams (or exact bigram) of `bytes`.
fn bytes_mask(base: &Base, bytes: &[u8], out: &mut [u64]) -> bool {
    if bytes.len() >= 3 {
        for w in bytes.windows(3) {
            let (a, b, c) = tri_buckets(w[0], w[1], w[2]);
            if !and_slice(out, base.tri_row(a)) || (b != a && !and_slice(out, base.tri_row(b))) || (c != a && c != b && !and_slice(out, base.tri_row(c))) {
                return false;
            }
        }
        true
    } else if bytes.len() == 2 {
        and_slice(out, base.bi_row(bi_bucket(bytes[0], bytes[1])))
    } else {
        out.iter().any(|&v| v != 0)
    }
}

fn prefix_mask(base: &Base, word: &[u8], out: &mut [u64]) -> bool {
    if word.is_empty() {
        return out.iter().any(|&v| v != 0);
    }
    if word.len() == 1 {
        return and_slice(out, base.bi_row(bi_bucket(0, word[0])));
    }
    let (a, b, c) = tri_buckets(0, word[0], word[1]);
    and_slice(out, base.tri_row(a)) && (b == a || and_slice(out, base.tri_row(b))) && (c == a || c == b || and_slice(out, base.tri_row(c)))
}

fn suffix_mask(base: &Base, word: &[u8], out: &mut [u64]) -> bool {
    if word.len() < 2 {
        return word.first().is_none_or(|&c| and_slice(out, base.bi_row(bi_bucket(c, 0))));
    }
    let n = word.len();
    let (a, b, c) = tri_buckets(word[n - 2], word[n - 1], 0);
    and_slice(out, base.tri_row(a)) && (b == a || and_slice(out, base.tri_row(b))) && (c == a || c == b || and_slice(out, base.tri_row(c)))
}

fn stem_mask(base: &Base, word: &[u8], out: &mut [u64]) -> bool {
    let (h1, h2) = stem_buckets(word);
    if !and_slice(out, base.stem_row(h1)) || (h1 != h2 && !and_slice(out, base.stem_row(h2))) {
        return false;
    }
    if word.is_empty() {
        return true;
    }
    let bw = out.len();
    let n = word.len();
    // Any exact full-name or stem match must match `\0<w>\0` or `\0<w>.<ext>\0`.
    let (t0, t1) = if n == 1 {
        (tri_buckets(0, word[0], 0), tri_buckets(0, word[0], b'.'))
    } else {
        if !prefix_mask(base, word, out) {
            return false;
        }
        (tri_buckets(word[n - 2], word[n - 1], 0), tri_buckets(word[n - 2], word[n - 1], b'.'))
    };
    let mut any = 0u64;
    let (r0a, r0b, r0c) = (base.tri_row(t0.0), base.tri_row(t0.1), base.tri_row(t0.2));
    let (r1a, r1b, r1c) = (base.tri_row(t1.0), base.tri_row(t1.1), base.tri_row(t1.2));
    for i in 0..bw {
        let m0 = r0a[i] & r0b[i] & r0c[i];
        let m1 = r1a[i] & r1b[i] & r1c[i];
        let v = out[i] & (m0 | m1);
        out[i] = v;
        any |= v;
    }
    any != 0
}

fn ftri_any(base: &Base, word: &[u8], span_fb: &[u64], buf: &mut [u64]) -> bool {
    buf.copy_from_slice(span_fb);
    if word.len() >= 3 {
        for w in word.windows(3) {
            let (a, b) = ftri_buckets(w[0], w[1], w[2]);
            if !and_slice(buf, base.ftri_row(a)) || (a != b && !and_slice(buf, base.ftri_row(b))) {
                return false;
            }
        }
    }
    buf.iter().any(|&v| v != 0)
}

/// Converts a block bitmask into merged contiguous `(first_block, end_block)` runs capped at `max_run` blocks.
fn block_runs(mask: &[u64], max_blocks: usize, max_run: usize, out: &mut Vec<(usize, usize)>) {
    out.clear();
    let mut start: Option<usize> = None;
    let mut end = 0usize;
    for (wi, &word) in mask.iter().enumerate() {
        let mut w = word;
        while w != 0 {
            let tz = w.trailing_zeros() as usize;
            let b = (wi << 6) + tz;
            if b >= max_blocks {
                if let Some(s) = start {
                    out.push((s, end));
                }
                return;
            }
            match start {
                Some(s) if b == end && end - s < max_run => end = b + 1,
                Some(s) => {
                    out.push((s, end));
                    start = Some(b);
                    end = b + 1;
                }
                None => {
                    start = Some(b);
                    end = b + 1;
                }
            }
            w &= w - 1;
        }
    }
    if let Some(s) = start {
        out.push((s, end));
    }
}

/// One drive: its file, and what changed since.
struct Drive {
    disk: Disk,
    base: Base,
    mark: Mark,
    /// Folders read again, by their numbers.
    new: HashMap<u64, Listing>,
    /// The folders in those: in which one, and as which.
    at: HashMap<u64, (u64, u32)>,
    lost: bool,
}

impl Drive {
    fn open(letter: char) -> Option<Self> {
        let disk = Disk::open(letter)?;
        let base = newest(disk.serial)?;
        Some(Self { mark: base.mark(), disk, base, new: HashMap::new(), at: HashMap::new(), lost: false })
    }

    /// Reads again what changed.
    fn refresh(&mut self) {
        let base = &self.base;
        let written = |id| base.folder(id).is_some_and(|f| base.folders()[f as usize].flags & 3 != NOISE);
        let Some(changed) = self.disk.changed(&mut self.mark, &written) else {
            self.lost = true;
            return;
        };
        if changed.len() > TOO_MANY {
            self.lost = true;
            return;
        }
        if changed.is_empty() {
            return;
        }
        let threads = (changed.len() / 40).clamp(1, 4);
        let new = &self.new;
        let known = |id| new.contains_key(&id) || base.folder(id).is_some();
        let found = self.disk.walk(changed, threads, &known);
        for id in found.keys() {
            if let Some(l) = self.new.get(id) {
                for r in l.rows.iter().filter(|r| r.id != 0) {
                    if self.at.get(&r.id).is_some_and(|a| a.0 == *id) {
                        self.at.remove(&r.id);
                    }
                }
            }
        }
        for (id, l) in found {
            for (i, r) in l.rows.iter().enumerate().filter(|r| r.1.id != 0) {
                self.at.insert(r.id, (id, i as u32));
            }
            self.new.insert(id, l);
        }
    }

    /// The path of a folder. None where it is gone.
    fn path(&self, id: u64) -> Option<String> {
        let (mut names, mut id) = (Vec::new(), id);
        while id != self.disk.root {
            if names.len() > 512 {
                return None;
            }
            if let Some((parent, i)) = self.at.get(&id) {
                names.push(self.new.get(parent)?.iter().nth(*i as usize)?.0);
                id = *parent;
            } else {
                let f = self.base.folders()[self.base.folder(id)? as usize];
                id = self.base.folders()[f.parent as usize].id();
                if self.new.contains_key(&id) {
                    return None;
                }
                names.push(self.base.name(f.own as usize));
            }
        }
        let mut out = format!("{}:", self.disk.letter);
        for n in names.iter().rev() {
            out.push('\\');
            out.push_str(n);
        }
        Some(out)
    }

    /// Fast path resolution directly via `Folder::parent` when no folders have been refreshed.
    fn path_of_base(&self, f: u32) -> Option<String> {
        if !self.new.is_empty() {
            return self.path(self.base.folders()[f as usize].id());
        }
        let all = self.base.folders();
        let mut names: Vec<&str> = Vec::with_capacity(8);
        let mut cur = f;
        while cur != 0 {
            if names.len() > 512 {
                return None;
            }
            let folder = all[cur as usize];
            names.push(self.base.name(folder.own as usize));
            cur = folder.parent;
        }
        let mut out = String::with_capacity(64);
        out.push(self.disk.letter);
        out.push(':');
        for n in names.iter().rev() {
            out.push('\\');
            out.push_str(n);
        }
        Some(out)
    }

    #[cfg(test)]
    fn find(&self, words: &Words, ask: &Ask) -> Vec<(Fit, Hit)> {
        self.find_with(words, ask, None)
    }

    fn find_with(&self, words: &Words, ask: &Ask, pool: Option<&OnceLock<Pool>>) -> Vec<(Fit, Hit)> {
        let all = self.base.folders();
        let n = all.len() - 1;
        let mut spans = vec![(0, n)];
        let mut within = false;
        let mut under = None;
        if let Some(path) = ask.under {
            let Some(id) = self.disk.number(path) else { return Vec::new() };
            let Some(real) = self.path(id).filter(|p| p.trim_end_matches('\\').eq_ignore_ascii_case(path.trim_end_matches('\\'))) else { return Vec::new() };
            let f = self.base.folder(id);
            spans = f.map(|f| (f as usize, all[f as usize].end as usize)).into_iter().collect();
            within = f.is_some_and(|f| all[f as usize].flags & WITHIN != 0) || real.split('\\').skip(1).any(|n| base::near(n, false, false, OWN) == NOISE);
            let moved: Vec<_> = self
                .at
                .iter()
                .filter_map(|(id, (to, _))| {
                    let f = self.base.folder(*id)?;
                    let was = all[all[f as usize].parent as usize].id();
                    (was != *to && !spans.iter().any(|s| s.0 <= f as usize && (f as usize) < s.1)).then_some((f as usize, all[f as usize].end as usize))
                })
                .collect();
            spans.extend(moved);
            under = Some(format!("{}\\", real.trim_end_matches('\\')));
        }
        let hide = !ask.hidden && !within;
        let mut old: Vec<u32> = self.new.keys().filter_map(|id| self.base.folder(*id)).collect();
        old.sort_unstable();
        let extra = if self.new.is_empty() && ask.under.is_none() { 0 } else { 256 };
        let most = (if words.query.big() { ask.most.max(400) } else { ask.most } + extra).max(1);
        let mut folder_hits: Option<FolderHits> = None;
        let mut best = self.pass(words, ask, &spans, &mut folder_hits, hide, &old, most, None, pool);
        if let Some(wrong) = words.mistaken().filter(|_| best.len() < ask.most) {
            let mut near = self.pass(words, ask, &spans, &mut folder_hits, hide, &old, most, Some(wrong), pool);
            near.sort_unstable_by_key(|h| h.1);
            near.dedup_by_key(|h| h.1);
            best.extend(near);
        }
        best.sort_unstable();
        self.told(best, under.as_deref(), words, ask)
    }

    fn span_fblocks(&self, spans: &[(usize, usize)]) -> Vec<u64> {
        let nf = self.base.folders().len() - 1;
        let fw = self.base.fblock_words();
        let mut span_fb = vec![0u64; fw];
        if spans.len() == 1 && spans[0] == (0, nf) {
            set_bit_range(&mut span_fb, 0, self.base.fblock_count());
        } else {
            for &(from, to) in spans {
                let a = (from + 1).min(to);
                if a < to {
                    set_bit_range(&mut span_fb, a >> FBLOCK_SHIFT, ((to - 1) >> FBLOCK_SHIFT) + 1);
                }
            }
        }
        span_fb
    }

    /// Finds folders matching any plain/place query word using `ftri_bits` + contiguous SIMD `memmem` over `folder_low`.
    fn compute_folder_hits(&self, words: &Words, spans: &[(usize, usize)], pool: Option<&OnceLock<Pool>>) -> FolderHits {
        let terms = words.query.terms.len();
        if words.simple() || words.plain | words.place == 0 || spans.is_empty() {
            return FolderHits::empty(terms);
        }
        let all = self.base.folders();
        let nf = all.len() - 1;
        if nf <= 1 {
            return FolderHits::empty(terms);
        }
        let whole_drive = spans.len() == 1 && spans[0] == (0, nf);
        let span_fb = self.span_fblocks(spans);
        let fblocks = self.base.fblock_count();
        let flow = self.base.folder_low();
        let fstarts = self.base.folder_starts();

        let mut raw: Vec<(u32, u32)> = Vec::new();
        let mut fmask = vec![0u64; span_fb.len()];
        let mut fruns: Vec<(usize, usize)> = Vec::new();
        for ti in 0..terms {
            if (words.plain | words.place) >> ti & 1 == 0 {
                continue;
            }
            if !ftri_any(&self.base, words.query.terms[ti].word.as_bytes(), &span_fb, &mut fmask) {
                continue;
            }
            let total_fb = popcount(&fmask);
            let use_threads = if total_fb <= 256 { 1 } else { (total_fb / 256).clamp(1, threads()) };
            let max_run = if use_threads <= 1 { 512 } else { (total_fb / (use_threads * 2)).clamp(64, 256) };
            block_runs(&fmask, fblocks, max_run, &mut fruns);
            let bit = 1u32 << ti;
            let finder = &words.each[ti];
            let scan_run = |(fb0, fb1): (usize, usize), out: &mut Vec<(u32, u32)>| {
                let f0 = (fb0 << FBLOCK_SHIFT).max(1);
                let f1 = (fb1 << FBLOCK_SHIFT).min(nf);
                if f0 >= f1 {
                    return;
                }
                let end = fstarts[f1 - 1] as usize;
                let mut f = f0;
                let mut at = fstarts[f0 - 1] as usize;
                while at < end {
                    let Some(p) = finder.find(&flow[at..end]) else { break };
                    let hit = at + p;
                    let mut step = 1;
                    while f + step < f1 && fstarts[f + step - 1] as usize <= hit {
                        f += step;
                        step *= 2;
                    }
                    let slice = &fstarts[f - 1..(f + step).min(f1)];
                    f += slice.partition_point(|s| *s as usize <= hit) - 1;
                    at = fstarts[f] as usize;
                    if whole_drive || spans.iter().any(|&(s0, s1)| f > s0 && f < s1) {
                        out.push((f as u32, bit));
                    }
                }
            };
            if use_threads <= 1 || fruns.len() <= 1 {
                for &run in &fruns {
                    scan_run(run, &mut raw);
                }
            } else {
                let next = AtomicUsize::new(0);
                let found: Mutex<Vec<(u32, u32)>> = Mutex::new(Vec::new());
                let runs = fruns.as_slice();
                let work = |_| {
                    let mut local = Vec::new();
                    loop {
                        let idx = next.fetch_add(1, Relaxed);
                        if idx >= runs.len() {
                            break;
                        }
                        scan_run(runs[idx], &mut local);
                    }
                    if !local.is_empty() {
                        found.lock().unwrap_or_else(|e| e.into_inner()).extend(local);
                    }
                };
                if let Some(pool) = pool {
                    pool.get_or_init(|| Pool::new(threads())).run(use_threads, work);
                } else {
                    std::thread::scope(|s| {
                        let others: Vec<_> = (1..use_threads).map(|id| s.spawn(move || work(id))).collect();
                        work(0);
                        for t in others {
                            let _ = t.join();
                        }
                    });
                }
                raw.extend(found.into_inner().unwrap_or_else(|e| e.into_inner()));
            }
        }
        if raw.is_empty() {
            return FolderHits::empty(terms);
        }
        raw.sort_unstable_by_key(|x| x.0);
        let mut merged: Vec<(u32, u32)> = Vec::with_capacity(raw.len());
        for (f, b) in raw {
            if let Some(last) = merged.last_mut().filter(|l| l.0 == f) {
                last.1 |= b;
            } else {
                merged.push((f, b));
            }
        }
        let mut runs: Vec<(u32, u32, u32)> = Vec::with_capacity(merged.len() * 2);
        let mut stack: Vec<(u32, u32)> = Vec::new();
        let mut cursor = 0u32;
        for &(f, bit) in &merged {
            while let Some(&(end, mask)) = stack.last() {
                if end > f {
                    break;
                }
                if end > cursor && mask != 0 {
                    runs.push((cursor, end, mask));
                }
                cursor = end;
                stack.pop();
            }
            if let Some(&(_, mask)) = stack.last()
                && f > cursor
                && mask != 0
            {
                runs.push((cursor, f, mask));
            }
            cursor = f;
            let acc = stack.last().map_or(0, |s| s.1) | bit;
            let end = all[f as usize].end;
            if end > f {
                stack.push((end, acc));
            }
        }
        while let Some((end, mask)) = stack.pop() {
            if end > cursor && mask != 0 {
                runs.push((cursor, end, mask));
            }
            cursor = end;
        }
        FolderHits { runs, term_blocks: vec![Vec::new(); terms] }
    }

    /// A name of the file in small letters.
    #[inline]
    fn written(&self, i: usize) -> &[u8] {
        let starts = self.base.starts();
        &self.base.low()[starts[i] as usize..starts[i + 1] as usize - 1]
    }

    /// Candidate file-block bitmask for one query term matched by filenames alone.
    fn term_file_mask(&self, term: &Term, span_mask: &[u64]) -> Vec<u64> {
        let bw = span_mask.len();
        match &term.want {
            None => {
                let mut m = span_mask.to_vec();
                bytes_mask(&self.base, term.word.as_bytes(), &mut m);
                m
            }
            Some(Want::Ends(all)) if *all == term.word.trim_start_matches('.') => {
                let mut m = span_mask.to_vec();
                if term.word.starts_with('.') {
                    bytes_mask(&self.base, term.word.as_bytes(), &mut m);
                    suffix_mask(&self.base, term.word.as_bytes(), &mut m);
                } else {
                    bytes_mask(&self.base, term.word.as_bytes(), &mut m);
                }
                m
            }
            Some(Want::Ends(all)) => {
                let mut union = vec![0u64; bw];
                let mut buf = [0u8; 32];
                let mut em = vec![0u64; bw];
                for ext in all.split(' ') {
                    if ext.is_empty() || ext.len() + 2 > buf.len() {
                        return span_mask.to_vec();
                    }
                    buf[0] = b'.';
                    buf[1..1 + ext.len()].copy_from_slice(ext.as_bytes());
                    buf[1 + ext.len()] = 0;
                    em.copy_from_slice(span_mask);
                    if bytes_mask(&self.base, &buf[..2 + ext.len()], &mut em) {
                        or_slice(&mut union, &em);
                    }
                }
                if !term.word.starts_with('.') {
                    em.copy_from_slice(span_mask);
                    if bytes_mask(&self.base, term.word.as_bytes(), &mut em) {
                        or_slice(&mut union, &em);
                    }
                }
                union
            }
            Some(Want::Place) => {
                let mut m = span_mask.to_vec();
                bytes_mask(&self.base, term.word.as_bytes(), &mut m);
                m
            }
            Some(Want::Time(..) | Want::Big) => span_mask.to_vec(),
        }
    }

    /// Collects all exact `fit == 0` hits (`class == 0`) in `OWN` + `ELSE` using `stem_mask`.
    fn collect_exact_stem(
        &self,
        words: &Words,
        cand: &[u64],
        spans: &[(usize, usize)],
        whole_drive: bool,
        hide: bool,
        old: &[u32],
        ask: &Ask,
        pool: Option<&OnceLock<Pool>>,
        best: &mut Best,
    ) {
        let nb = self.base.block_count();
        let bw = self.base.block_words();
        let mut sm = vec![0u64; bw];
        let own_t = self.base.tier_mask(OWN);
        let else_t = self.base.tier_mask(ELSE);
        let mut any = 0u64;
        for i in 0..bw {
            let v = cand[i] & (own_t[i] | else_t[i]);
            sm[i] = v;
            any |= v;
        }
        if any == 0 || !stem_mask(&self.base, words.query.all.as_bytes(), &mut sm) {
            return;
        }
        let empty_fh = FolderHits::empty(words.query.terms.len());
        let look = Look { drive: self, words, folder_hits: &empty_fh, spans, whole_drive, hide, old, quiet: ask.quiet, rarest_order: &words.order };
        let mut runs_buf = Vec::new();
        let mut tbuf = vec![0u64; bw];
        for tier in [OWN, ELSE] {
            let tm = self.base.tier_mask(tier);
            let mut has = 0u64;
            for i in 0..bw {
                let v = sm[i] & tm[i];
                tbuf[i] = v;
                has |= v;
            }
            if has != 0 {
                self.run_tier(&look, &tbuf, nb, &mut runs_buf, best, best.most, ask, pool, |run, local| {
                    look.scan_exact_run(run, tier, local);
                });
            }
        }
    }

    /// Runs through candidate blocks in tier order (`OWN` -> `ELSE` -> `NOISE`), using the recency-sorted
    /// `hot` table for exact early exit on high-frequency queries whenever `whole_drive` holds.
    #[allow(clippy::too_many_arguments)]
    fn pass(
        &self,
        words: &Words,
        ask: &Ask,
        spans: &[(usize, usize)],
        folder_hits_slot: &mut Option<FolderHits>,
        hide: bool,
        old: &[u32],
        most: usize,
        wrong: Option<(usize, usize)>,
        pool: Option<&OnceLock<Pool>>,
    ) -> Vec<(Fit, At)> {
        let nb = self.base.block_count();
        let bw = self.base.block_words();
        let bf = self.base.block_folders();
        let nf = self.base.folders().len() - 1;
        let whole_drive = spans.len() == 1 && spans[0] == (0, nf);

        let mut span_mask = vec![0u64; bw];
        if whole_drive {
            set_bit_range(&mut span_mask, 0, nb);
        } else {
            for &(from, to) in spans {
                if from < to {
                    let b0 = bf.partition_point(|&x| x <= from as u32).saturating_sub(1);
                    let b1 = bf.partition_point(|&x| x < to as u32).min(nb);
                    set_bit_range(&mut span_mask, b0, b1);
                }
            }
        }

        let mut best = Best::new(most);
        let fresh = self.fresh_parts();
        for part in &fresh {
            if ask.stale() {
                break;
            }
            self.fresh(part, words, ask, hide, wrong, &mut best);
        }
        best.tighten();

        if ask.stale() {
            best.cut();
            return best.all;
        }

        // ---- Typo pass
        if let Some((wi, max_ed)) = wrong {
            let mut raw_pieces = typo::pieces(&words.query.terms[wi].word);
            // Deduplicate identical piece byte slices (e.g. swap of equal adjacent letters).
            let mut dedup_pieces: Vec<(Vec<u8>, usize)> = Vec::with_capacity(raw_pieces.len());
            for p in raw_pieces.drain(..) {
                if !dedup_pieces.iter().any(|d| d.0 == p.0) {
                    dedup_pieces.push(p);
                }
            }
            let raw_pieces = dedup_pieces;
            let pieces: Vec<(Finder<'static>, usize)> = raw_pieces.iter().map(|p| (Finder::new(&p.0).into_owned(), p.1)).collect();

            // Check piece masks FIRST so dead typo words (like `zqxjvwkq`) exit in microseconds without touching folder_hits.
            let mut piece_masks: Vec<Vec<u64>> = Vec::with_capacity(raw_pieces.len());
            let mut piece_union = vec![0u64; bw];
            for (p, _) in &raw_pieces {
                let mut pm = span_mask.clone();
                if bytes_mask(&self.base, p, &mut pm) {
                    or_slice(&mut piece_union, &pm);
                }
                piece_masks.push(pm);
            }
            if piece_union.iter().all(|&v| v == 0) {
                best.cut();
                return best.all;
            }

            // For multi-word queries where the mistyped word's pieces only hit a bounded set of blocks
            // (e.g. `report zqxjvwkq`), check whether ANY file in those blocks is actually typo-close
            // before spending time computing `folder_hits` for the other common terms!
            let union_blocks = popcount(&piece_union);
            if words.query.terms.len() > 1 && union_blocks <= 1200 {
                let target_w = words.query.terms[wi].word.as_bytes();
                let any_close = std::sync::atomic::AtomicBool::new(false);
                let empty_fh = FolderHits::empty(words.query.terms.len());
                let check_look = Look { drive: self, words, folder_hits: &empty_fh, spans, whole_drive, hide, old, quiet: ask.quiet, rarest_order: &words.order };
                let mut tasks: Vec<(usize, (usize, usize))> = Vec::new();
                let mut check_runs = Vec::new();
                for (pn, pm) in piece_masks.iter().enumerate() {
                    block_runs(pm, nb, 32, &mut check_runs);
                    for &run in &check_runs {
                        tasks.push((pn, run));
                    }
                }
                let run_task = |(pn, run): (usize, (usize, usize))| {
                    if any_close.load(Relaxed) {
                        return;
                    }
                    check_look.each_folder_range(run, |range| {
                        check_look.found(range, &pieces[pn].0, |_, i| {
                            if any_close.load(Relaxed) {
                                return false;
                            }
                            let name = self.written(i);
                            if words.each[wi].find(name).is_none() && typo::close(name, target_w, max_ed) {
                                any_close.store(true, Relaxed);
                                return false;
                            }
                            true
                        });
                    });
                };
                if tasks.len() <= 2 {
                    for t in tasks {
                        run_task(t);
                    }
                } else {
                    let use_threads = (tasks.len() / 2).clamp(1, threads());
                    let next = AtomicUsize::new(0);
                    let tasks_ref = tasks.as_slice();
                    let work = |_| loop {
                        if any_close.load(Relaxed) {
                            break;
                        }
                        let idx = next.fetch_add(1, Relaxed);
                        if idx >= tasks_ref.len() {
                            break;
                        }
                        run_task(tasks_ref[idx]);
                    };
                    if let Some(pool) = pool {
                        pool.get_or_init(|| Pool::new(threads())).run(use_threads, work);
                    } else {
                        std::thread::scope(|s| {
                            let others: Vec<_> = (1..use_threads).map(|id| s.spawn(move || work(id))).collect();
                            work(0);
                            for t in others {
                                let _ = t.join();
                            }
                        });
                    }
                }
                if !any_close.load(Relaxed) {
                    best.cut();
                    return best.all;
                }
            }

            let mut base_cand = span_mask.clone();
            if words.query.terms.len() > 1 {
                let fh = folder_hits_slot.get_or_insert_with(|| self.compute_folder_hits(words, spans, pool));
                fh.ensure_term_blocks(&self.base, words.query.terms.len());
                for (ti, term) in words.query.terms.iter().enumerate() {
                    if ti == wi {
                        continue;
                    }
                    let mut tm = self.term_file_mask(term, &base_cand);
                    if (words.plain | words.place) >> ti & 1 == 1 && !fh.term_blocks[ti].is_empty() {
                        or_slice(&mut tm, &fh.term_blocks[ti]);
                    }
                    if !and_slice(&mut base_cand, &tm) {
                        best.cut();
                        return best.all;
                    }
                }
                for pm in &mut piece_masks {
                    and_slice(pm, &base_cand);
                }
            }

            let other_anchor = words.order.iter().copied().find(|&i| i != wi && words.query.terms[i].written());

            // Exact hot-table early exit for high-frequency single-term typo queries (`screenhsot`).
            // Only engage when `own_blocks > 500` so rare/dead typo words (`zqxjvwkq`, `quillf`) finish in ~20 us via block masks.
            if whole_drive && other_anchor.is_none() && words.query.terms.len() == 1 && self.base.hot_count() > 0 {
                let own_t = self.base.tier_mask(OWN);
                let own_blocks: usize = (0..bw).map(|i| (piece_union[i] & own_t[i]).count_ones() as usize).sum();
                if own_blocks > 500 {
                    let cutoff = self.base.hot_cutoff();
                    let hot_low = self.base.hot_low();
                    let hot_starts = self.base.hot_starts();
                    let hot_entries = self.base.hot_entries();
                    let hot_count = self.base.hot_count();
                    let times = self.base.times();
                    let target_w = words.query.terms[wi].word.as_bytes();
                    let mut hot_hits: Vec<(Fit, At)> = Vec::with_capacity(most);
                    let mut chunk_hits: Vec<usize> = Vec::new();
                    const CHUNK: usize = 4096;
                    let mut c0 = 0usize;
                    while c0 < hot_count && !ask.stale() {
                        let c1 = (c0 + CHUNK).min(hot_count);
                        let b0 = hot_starts[c0] as usize;
                        let b1 = hot_starts[c1] as usize;
                        chunk_hits.clear();
                        for (finder, _) in &pieces {
                            let mut hi = c0;
                            let mut at = b0;
                            while at < b1 {
                                let Some(p) = finder.find(&hot_low[at..b1]) else { break };
                                let hit = at + p;
                                let mut step = 1;
                                while hi + step < c1 && hot_starts[hi + step] as usize <= hit {
                                    hi += step;
                                    step *= 2;
                                }
                                hi += hot_starts[hi..(hi + step).min(c1)].partition_point(|s| *s as usize <= hit) - 1;
                                at = hot_starts[hi + 1] as usize;
                                chunk_hits.push(hi);
                            }
                        }
                        if !chunk_hits.is_empty() {
                            chunk_hits.sort_unstable();
                            chunk_hits.dedup();
                            for &hi in &chunk_hits {
                                let [f, i] = hot_entries[hi];
                                if !old.is_empty() && old.binary_search(&f).is_ok() {
                                    continue;
                                }
                                let name = &hot_low[hot_starts[hi] as usize..hot_starts[hi + 1] as usize - 1];
                                if words.each[wi].find(name).is_none() && typo::close(name, target_w, max_ed) {
                                    let time = times[i as usize];
                                    hot_hits.push(((1, TYPO, Reverse(time)), At::Base(f, i)));
                                    if hot_hits.len() >= most && cutoff.is_none_or(|cut| time > cut) {
                                        best.all.extend(hot_hits);
                                        best.cut();
                                        return best.all;
                                    }
                                }
                            }
                        }
                        if cutoff.is_some_and(|cut| times[hot_entries[c1 - 1][1] as usize] <= cut) {
                            break;
                        }
                        c0 = c1;
                    }
                }
            }

            let empty_fh = FolderHits::empty(words.query.terms.len());
            let fh_ref = folder_hits_slot.as_ref().unwrap_or(&empty_fh);
            let look = Look { drive: self, words, folder_hits: fh_ref, spans, whole_drive, hide, old, quiet: ask.quiet, rarest_order: &words.order };
            let mut tier_buf = vec![0u64; bw];
            let mut runs_buf: Vec<(usize, usize)> = Vec::new();
            for tier in [OWN, ELSE, NOISE] {
                if ask.stale() || (tier == NOISE && (best.worst.0 <= NOISE || ask.quiet)) || (tier == ELSE && best.worst.0 <= ELSE) {
                    continue;
                }
                let tmask = self.base.tier_mask(tier);
                if let Some(other) = other_anchor {
                    let mut union = vec![0u64; bw];
                    for pm in &piece_masks {
                        or_slice(&mut union, pm);
                    }
                    let mut any = 0u64;
                    for i in 0..bw {
                        let v = union[i] & tmask[i];
                        tier_buf[i] = v;
                        any |= v;
                    }
                    if any == 0 {
                        continue;
                    }
                    self.run_tier(&look, &tier_buf, nb, &mut runs_buf, &mut best, most, ask, pool, |run, local| {
                        look.scan_typo_other(run, (wi, max_ed), other, &pieces, local);
                    });
                } else {
                    for (pn, pm) in piece_masks.iter().enumerate() {
                        if ask.stale() || (tier == NOISE && best.worst.0 <= NOISE) || (tier == ELSE && best.worst.0 <= ELSE) {
                            break;
                        }
                        let mut any = 0u64;
                        for i in 0..bw {
                            let v = pm[i] & tmask[i];
                            tier_buf[i] = v;
                            any |= v;
                        }
                        if any == 0 {
                            continue;
                        }
                        self.run_tier(&look, &tier_buf, nb, &mut runs_buf, &mut best, most, ask, pool, |run, local| {
                            look.scan_typo_piece(run, (wi, max_ed), pn, &pieces, local);
                        });
                    }
                }
            }
            best.cut();
            return best.all;
        }

        // ---- Exact pass: Case 1 — simple single-word query
        if words.simple() {
            let mut cand = span_mask;
            let w = words.query.terms[0].word.as_bytes();
            if !bytes_mask(&self.base, w, &mut cand) || ask.stale() {
                best.cut();
                return best.all;
            }
            if whole_drive && self.base.hot_count() > 0 {
                let own_t = self.base.tier_mask(OWN);
                let own_blocks: usize = (0..bw).map(|i| (cand[i] & own_t[i]).count_ones() as usize).sum();
                if own_blocks > 48 {
                    let mut hot_best = Best::new(most);
                    hot_best.all.extend_from_slice(&best.all);
                    hot_best.tighten();
                    self.collect_exact_stem(words, &cand, spans, whole_drive, hide, old, ask, pool, &mut hot_best);
                    hot_best.tighten();
                    if hot_best.all.len() >= most && hot_best.worst.0 == 0 {
                        hot_best.cut();
                        return hot_best.all;
                    }
                    let strict_better = hot_best.all.iter().filter(|h| h.0.0 == 0 || (h.0.0 == 1 && h.0.1 == 0)).count();
                    let cutoff = self.base.hot_cutoff();
                    let hot_low = self.base.hot_low();
                    let hot_starts = self.base.hot_starts();
                    let hot_entries = self.base.hot_entries();
                    let hot_count = self.base.hot_count();
                    let times = self.base.times();
                    let end = hot_starts[hot_count] as usize;
                    let mut hi = 0usize;
                    let mut at = hot_starts[0] as usize - 1;
                    let mut hot_hits: Vec<(Fit, At)> = Vec::with_capacity(most);
                    while at < end && !ask.stale() {
                        let Some(p) = words.prefix_whole.find(&hot_low[at..end]) else { break };
                        let hit = at + p + 1;
                        let mut step = 1;
                        while hi + step < hot_count && hot_starts[hi + step] as usize <= hit {
                            hi += step;
                            step *= 2;
                        }
                        hi += hot_starts[hi..(hi + step).min(hot_count)].partition_point(|s| *s as usize <= hit) - 1;
                        at = hot_starts[hi + 1] as usize - 1;
                        let [f, i] = hot_entries[hi];
                        if !old.is_empty() && old.binary_search(&f).is_ok() {
                            continue;
                        }
                        let name = &hot_low[hot_starts[hi] as usize..hot_starts[hi + 1] as usize - 1];
                        if words.fit_prefix(name) == 0 {
                            continue;
                        }
                        let time = times[i as usize];
                        hot_hits.push(((1, 1, Reverse(time)), At::Base(f, i)));
                        if strict_better + hot_hits.len() >= most && cutoff.is_none_or(|cut| time > cut) {
                            hot_best.all.extend(hot_hits);
                            hot_best.cut();
                            return hot_best.all;
                        }
                        if cutoff.is_some_and(|cut| time <= cut) {
                            break;
                        }
                    }
                }
            }
            return self.run_tiers(words, ask, spans, whole_drive, hide, old, most, &cand, &words.order, None, &mut best, pool);
        }

        // ---- Exact pass: Case 2 — exact extension query (`.dll`, `.json`, `*.xlsx`)
        if let Some(dot_finder) = &words.dot_end {
            let mut cand = span_mask.clone();
            let w = words.query.terms[0].word.as_bytes();
            if !bytes_mask(&self.base, w, &mut cand) || !suffix_mask(&self.base, w, &mut cand) || ask.stale() {
                best.cut();
                return best.all;
            }
            if whole_drive && self.base.hot_count() > 0 {
                let own_t = self.base.tier_mask(OWN);
                let own_blocks: usize = (0..bw).map(|i| (cand[i] & own_t[i]).count_ones() as usize).sum();
                let target_fit = if words.query.all.starts_with('.') {
                    Some(3u8)
                } else if words.query.all.contains('*') {
                    let mut tmp = span_mask.clone();
                    (!bytes_mask(&self.base, words.query.all.as_bytes(), &mut tmp)).then_some(4u8)
                } else {
                    None
                };
                if own_blocks > 48
                    && let Some(tfit) = target_fit
                {
                    let mut hot_best = Best::new(most);
                    hot_best.all.extend_from_slice(&best.all);
                    hot_best.tighten();
                    if tfit == 3 {
                        // Collect any `fit == 2` (`<sep>.<ext>`) hits in `OWN` first (0 blocks in almost all drives).
                        let sd = self.base.sep_dot_mask();
                        let mut sd_mask = vec![0u64; bw];
                        let mut any_sd = 0u64;
                        for i in 0..bw {
                            let v = cand[i] & own_t[i] & sd[i];
                            sd_mask[i] = v;
                            any_sd |= v;
                        }
                        if any_sd != 0 {
                            let empty_fh = FolderHits::empty(1);
                            let look = Look { drive: self, words, folder_hits: &empty_fh, spans, whole_drive, hide, old, quiet: ask.quiet, rarest_order: &words.order };
                            let mut runs_buf = Vec::new();
                            self.run_tier(&look, &sd_mask, nb, &mut runs_buf, &mut hot_best, most, ask, pool, |run, local| {
                                look.scan_dot_end_fit2_run(run, OWN, local);
                            });
                            hot_best.tighten();
                            if hot_best.all.len() >= most && hot_best.worst.0 <= 1 && hot_best.worst.1 <= 2 {
                                hot_best.cut();
                                return hot_best.all;
                            }
                        }
                    }
                    let strict_better = hot_best.all.iter().filter(|h| h.0.0 == 0 || (h.0.0 == 1 && h.0.1 < tfit)).count();
                    let cutoff = self.base.hot_cutoff();
                    let hot_low = self.base.hot_low();
                    let hot_starts = self.base.hot_starts();
                    let hot_entries = self.base.hot_entries();
                    let hot_count = self.base.hot_count();
                    let times = self.base.times();
                    let flags = self.base.flags();
                    let end = hot_starts[hot_count] as usize;
                    let wlen = w.len();
                    let mut hi = 0usize;
                    let mut at = hot_starts[0] as usize;
                    let mut hot_hits: Vec<(Fit, At)> = Vec::with_capacity(most);
                    while at < end && !ask.stale() {
                        let Some(p) = dot_finder.find(&hot_low[at..end]) else { break };
                        let hit = at + p;
                        let mut step = 1;
                        while hi + step < hot_count && hot_starts[hi + step] as usize <= hit {
                            hi += step;
                            step *= 2;
                        }
                        hi += hot_starts[hi..(hi + step).min(hot_count)].partition_point(|s| *s as usize <= hit) - 1;
                        at = hot_starts[hi + 1] as usize;
                        let [f, i] = hot_entries[hi];
                        if flags[i as usize] & DIR != 0 || (!old.is_empty() && old.binary_search(&f).is_ok()) {
                            continue;
                        }
                        let name = &hot_low[hot_starts[hi] as usize..hot_starts[hi + 1] as usize - 1];
                        if name.len() <= wlen {
                            continue;
                        }
                        if tfit == 3 && words.fit(name) < 3 {
                            continue;
                        }
                        let time = times[i as usize];
                        hot_hits.push(((1, tfit, Reverse(time)), At::Base(f, i)));
                        if strict_better + hot_hits.len() >= most && cutoff.is_none_or(|cut| time > cut) {
                            hot_best.all.extend(hot_hits);
                            hot_best.cut();
                            return hot_best.all;
                        }
                        if cutoff.is_some_and(|cut| time <= cut) {
                            break;
                        }
                    }
                }
            }
            return self.run_tiers(words, ask, spans, whole_drive, hide, old, most, &cand, &words.order, None, &mut best, pool);
        }

        // ---- Exact pass: Case 3 — multi-word or special (`Want::Time`/`Big`/`Ends`/`Place`)
        // Fast dead-term check (longest/rarest term first) before spending any time on folder_hits!
        let span_fb = self.span_fblocks(spans);
        let mut fbuf = vec![0u64; span_fb.len()];
        let mut file_masks: Vec<Vec<u64>> = vec![Vec::new(); words.query.terms.len()];
        let mut term_counts = vec![usize::MAX; words.query.terms.len()];
        for &ti in &words.order {
            let term = &words.query.terms[ti];
            let fm = self.term_file_mask(term, &span_mask);
            let fc = popcount(&fm);
            term_counts[ti] = fc;
            if fc == 0 {
                let can_folder = (words.plain | words.place) >> ti & 1 == 1 && ftri_any(&self.base, term.word.as_bytes(), &span_fb, &mut fbuf);
                if !can_folder {
                    best.cut();
                    return best.all;
                }
            }
            file_masks[ti] = fm;
        }
        let mut rarest_order = words.order.clone();
        rarest_order.sort_by_key(|&i| (term_counts[i], Reverse(words.query.terms[i].word.len())));

        // Fast path for all-plain multi-word queries (`final report`, `report 2024`, `main config`, ...):
        // 1. Collect any `fit == 0` hits in `OWN` + `ELSE` via `stem_mask`.
        // 2. Scan `OWN` filename-only (`fit <= 4`) with pure contiguous SIMD `memmem` (zero `folder_hits.split`!).
        // 3. If `< most`, compute contiguous `folder_hits` and scan `hot_own` (`time DESC`) for `fit == 5` early exit!
        if whole_drive && words.all == words.plain && self.base.hot_count() > 0 {
            let own_t = self.base.tier_mask(OWN);
            let mut all_file_own = own_t.to_vec();
            let mut has_own_file = true;
            for fm in &file_masks {
                if !and_slice(&mut all_file_own, fm) {
                    has_own_file = false;
                    break;
                }
            }
            let mut fast_best = Best::new(most);
            fast_best.all.extend_from_slice(&best.all);
            fast_best.tighten();
            self.collect_exact_stem(words, &span_mask, spans, whole_drive, hide, old, ask, pool, &mut fast_best);
            if has_own_file {
                let empty_fh = FolderHits::empty(words.query.terms.len());
                let look = Look { drive: self, words, folder_hits: &empty_fh, spans, whole_drive, hide, old, quiet: ask.quiet, rarest_order: &rarest_order };
                let mut runs_buf = Vec::new();
                let anchor = rarest_order[0];
                self.run_tier(&look, &all_file_own, nb, &mut runs_buf, &mut fast_best, most, ask, pool, |run, local| {
                    look.scan_plain_file_only_run(run, OWN, anchor, local);
                });
            }
            fast_best.tighten();
            if fast_best.all.len() >= most && fast_best.worst.0 <= 1 {
                // Already have `most` `fit <= 4` hits in `OWN` (+ all `fit == 0` in `OWN`+`ELSE`)!
                fast_best.cut();
                return fast_best.all;
            }

            // Need `fit == 5` (folder-assisted) hits in `OWN`: compute fast contiguous `folder_hits`
            // and scan ONLY the folder runs where `folder_met != 0` and tier is `OWN` (typically ~2% of `OWN`!),
            // avoiding any second scan of the other 98% of `OWN`!
            let fh = folder_hits_slot.get_or_insert_with(|| self.compute_folder_hits(words, spans, pool));
            if !fh.runs.is_empty() {
                let folders = self.base.folders();
                // A run may begin with a folder of a program and go on with one beside it that is not.
                let own_runs: Vec<(u32, u32, u32)> =
                    fh.runs.iter().copied().filter(|&(rs, re, _)| folders[rs as usize..re as usize].iter().any(|f| f.flags & 3 == OWN)).collect();
                if !own_runs.is_empty() {
                    let look = Look { drive: self, words, folder_hits: fh, spans, whole_drive, hide, old, quiet: ask.quiet, rarest_order: &rarest_order };
                    let scan_f5 = |&(rs, re, fmet): &(u32, u32, u32), local: &mut Best| {
                        let sub = (rs as usize, re as usize);
                        let anchor = rarest_order.iter().copied().find(|&i| words.query.terms[i].written() && fmet >> i & 1 == 0);
                        let eval = |f: usize, i: usize, local: &mut Best| -> bool {
                            if folders[f].flags & 3 != OWN {
                                return false;
                            }
                            let base = &self.base;
                            let (flags, time) = (base.flags()[i], base.times()[i]);
                            if hide && flags & HIDDEN != 0 {
                                return true;
                            }
                            let name = self.written(i);
                            if noise(OWN, name, flags) != OWN {
                                return true;
                            }
                            if (1u32, 5u8, Reverse(time)) > local.worst {
                                return true;
                            }
                            let about = About { dir: flags & DIR != 0, time, folder: fmet };
                            if words.meets(name, about) && words.fit(name) == 5 {
                                local.add((1, 5, Reverse(time)), At::Base(f as u32, i as u32));
                            }
                            true
                        };
                        match anchor {
                            Some(w) => look.found(sub, &words.each[w], |f, i| eval(f, i, local)),
                            None => (sub.0..sub.1).filter(|&f| folders[f].flags & 3 == OWN && look.open(f)).for_each(|f| {
                                let _ = (folders[f].first as usize..folders[f + 1].first as usize).all(|i| eval(f, i, local));
                            }),
                        }
                    };
                    if own_runs.len() <= 64 {
                        for r in &own_runs {
                            if ask.stale() {
                                break;
                            }
                            scan_f5(r, &mut fast_best);
                        }
                    } else {
                        let use_threads = (own_runs.len() / 64).clamp(1, threads());
                        let next = AtomicUsize::new(0);
                        let floor = fast_best.worst;
                        let results: Mutex<Vec<(Fit, At)>> = Mutex::new(Vec::new());
                        let chunk = (own_runs.len() / (use_threads * 4)).clamp(16, 128);
                        let work = |_| {
                            let mut local = Best::with_floor(most, floor);
                            loop {
                                if ask.stale() {
                                    break;
                                }
                                let start = next.fetch_add(chunk, Relaxed);
                                if start >= own_runs.len() {
                                    break;
                                }
                                let end = (start + chunk).min(own_runs.len());
                                for r in &own_runs[start..end] {
                                    scan_f5(r, &mut local);
                                }
                            }
                            local.cut();
                            if !local.all.is_empty() {
                                results.lock().unwrap_or_else(|e| e.into_inner()).extend(local.all);
                            }
                        };
                        if let Some(pool) = pool {
                            pool.get_or_init(|| Pool::new(threads())).run(use_threads, work);
                        } else {
                            std::thread::scope(|s| {
                                let others: Vec<_> = (1..use_threads).map(|id| s.spawn(move || work(id))).collect();
                                work(0);
                                for t in others {
                                    let _ = t.join();
                                }
                            });
                        }
                        fast_best.all.extend(results.into_inner().unwrap_or_else(|e| e.into_inner()));
                    }
                    fast_best.tighten();
                    if fast_best.all.len() >= most && fast_best.worst.0 <= 1 {
                        fast_best.cut();
                        return fast_best.all;
                    }
                }
            }
        }

        let fh = folder_hits_slot.get_or_insert_with(|| self.compute_folder_hits(words, spans, pool));
        fh.ensure_term_blocks(&self.base, words.query.terms.len());
        let mut cand = span_mask;
        let mut own_any = vec![0u64; bw];
        for ti in 0..words.query.terms.len() {
            let fm = &mut file_masks[ti];
            or_slice(&mut own_any, fm);
            if (words.plain | words.place) >> ti & 1 == 1 && !fh.term_blocks[ti].is_empty() {
                if words.place >> ti & 1 == 1 {
                    or_slice(&mut own_any, &fh.term_blocks[ti]);
                }
                or_slice(fm, &fh.term_blocks[ti]);
            }
            if !and_slice(&mut cand, fm) {
                best.cut();
                return best.all;
            }
        }
        if !and_slice(&mut cand, &own_any) || ask.stale() {
            best.cut();
            return best.all;
        }
        self.run_tiers(words, ask, spans, whole_drive, hide, old, most, &cand, &rarest_order, Some(fh), &mut best, pool)
    }

    #[allow(clippy::too_many_arguments)]
    fn run_tiers(
        &self,
        words: &Words,
        ask: &Ask,
        spans: &[(usize, usize)],
        whole_drive: bool,
        hide: bool,
        old: &[u32],
        most: usize,
        cand: &[u64],
        rarest_order: &[usize],
        folder_hits: Option<&FolderHits>,
        best: &mut Best,
        pool: Option<&OnceLock<Pool>>,
    ) -> Vec<(Fit, At)> {
        let nb = self.base.block_count();
        let bw = self.base.block_words();
        let empty_fh = FolderHits::empty(words.query.terms.len());
        let fh_ref = folder_hits.unwrap_or(&empty_fh);
        let look = Look { drive: self, words, folder_hits: fh_ref, spans, whole_drive, hide, old, quiet: ask.quiet, rarest_order };
        let mut tier_buf = vec![0u64; bw];
        let mut runs_buf: Vec<(usize, usize)> = Vec::new();

        for tier in [OWN, ELSE, NOISE] {
            if ask.stale() {
                break;
            }
            if tier == NOISE && best.worst.0 <= NOISE {
                break;
            }
            let exact_only = (tier == ELSE && best.worst.0 <= ELSE) || (tier == NOISE && ask.quiet);
            let tmask = self.base.tier_mask(tier);
            let mut any = 0u64;
            for i in 0..bw {
                let v = cand[i] & tmask[i];
                tier_buf[i] = v;
                any |= v;
            }
            if any == 0 {
                continue;
            }
            if exact_only && !stem_mask(&self.base, words.query.all.as_bytes(), &mut tier_buf) {
                continue;
            }

            if !exact_only && words.simple() && popcount(&tier_buf) > 48 {
                let w = words.query.all.as_bytes();
                let mut seeded = 0usize;
                'probe: for wi in 0..bw {
                    let mut bits = tier_buf[wi];
                    while bits != 0 {
                        let tz = bits.trailing_zeros() as usize;
                        let b = (wi << 6) + tz;
                        if b >= nb {
                            break 'probe;
                        }
                        tier_buf[wi] &= !(1u64 << tz);
                        look.scan_written_run((b, b + 1), tier, best);
                        seeded += 1;
                        if best.all.len() >= best.most {
                            best.tighten();
                            if best.worst.0 <= tier + 1 && best.worst.1 <= 1 {
                                break 'probe;
                            }
                        }
                        if seeded >= 12 {
                            break 'probe;
                        }
                        bits &= bits - 1;
                    }
                }
                let prefix_only = best.worst.0 < tier + 1 || (best.worst.0 == tier + 1 && best.worst.1 <= 1);
                if prefix_only {
                    if best.worst.0 == 0 && best.worst.1 == 0 {
                        if !stem_mask(&self.base, w, &mut tier_buf) {
                            continue;
                        }
                    } else if !prefix_mask(&self.base, w, &mut tier_buf) {
                        continue;
                    }
                }
            }

            if tier_buf.iter().all(|&v| v == 0) {
                continue;
            }
            self.run_tier(&look, &tier_buf, nb, &mut runs_buf, best, most, ask, pool, |run, local| {
                if exact_only {
                    look.scan_exact_run(run, tier, local);
                } else if words.simple() {
                    look.scan_written_run(run, tier, local);
                } else if words.dot_end.is_some() {
                    look.scan_dot_end_run(run, tier, local);
                } else {
                    look.scan_met_run(run, local);
                }
            });
        }
        best.cut();
        std::mem::take(&mut best.all)
    }

    #[allow(clippy::too_many_arguments)]
    fn run_tier<F: Fn((usize, usize), &mut Best) + Sync>(
        &self,
        _look: &Look,
        mask: &[u64],
        nb: usize,
        runs_buf: &mut Vec<(usize, usize)>,
        best: &mut Best,
        most: usize,
        ask: &Ask,
        pool: Option<&OnceLock<Pool>>,
        scan: F,
    ) {
        let total_blocks = popcount(mask);
        if total_blocks == 0 {
            return;
        }
        let use_threads = if total_blocks <= 32 { 1 } else { (total_blocks / 16).clamp(1, threads()) };
        let max_run = if use_threads <= 1 { 256 } else { (total_blocks / (use_threads * 3)).clamp(8, 128) };
        block_runs(mask, nb, max_run, runs_buf);
        if runs_buf.is_empty() {
            return;
        }
        if use_threads <= 1 || runs_buf.len() <= 1 {
            for &run in runs_buf.iter() {
                if ask.stale() {
                    break;
                }
                scan(run, best);
            }
            best.tighten();
            return;
        }
        let next = AtomicUsize::new(0);
        let floor = best.worst;
        let runs = runs_buf.as_slice();
        let results: Mutex<Vec<(Fit, At)>> = Mutex::new(Vec::new());
        let work = |_| {
            let mut local = Best::with_floor(most, floor);
            loop {
                if ask.stale() {
                    break;
                }
                let idx = next.fetch_add(1, Relaxed);
                if idx >= runs.len() {
                    break;
                }
                scan(runs[idx], &mut local);
            }
            local.cut();
            if !local.all.is_empty() {
                results.lock().unwrap_or_else(|e| e.into_inner()).extend(local.all);
            }
        };
        if let Some(pool) = pool {
            pool.get_or_init(|| Pool::new(threads())).run(use_threads, work);
        } else {
            std::thread::scope(|s| {
                let others: Vec<_> = (1..use_threads).map(|id| s.spawn(move || work(id))).collect();
                work(0);
                for t in others {
                    let _ = t.join();
                }
            });
        }
        best.all.extend(results.into_inner().unwrap_or_else(|e| e.into_inner()));
        best.tighten();
    }

    /// The folders that were read again, in shares of about as many names.
    fn fresh_parts(&self) -> Vec<Vec<(&u64, &Listing)>> {
        const SHARE: usize = 4096;
        let mut out = Vec::new();
        let (mut part, mut names) = (Vec::new(), 0);
        for f in &self.new {
            part.push(f);
            names += f.1.rows.len() + 16;
            if names >= SHARE {
                out.push(std::mem::take(&mut part));
                names = 0;
            }
        }
        if !part.is_empty() {
            out.push(part);
        }
        out
    }

    /// The same in some folders that were read again.
    fn fresh(&self, part: &[(&u64, &Listing)], words: &Words, ask: &Ask, hide: bool, wrong: Option<(usize, usize)>, best: &mut Best) {
        let all = self.base.folders();
        let mut low = Vec::new();
        for &(id, l) in part {
            let mut near = *id;
            let flags = loop {
                match (self.base.folder(near), self.at.get(&near)) {
                    (Some(f), _) => break all[f as usize].flags,
                    (None, Some(a)) => near = a.0,
                    _ => break ELSE,
                }
            };
            if hide && flags & WITHIN != 0 {
                continue;
            }
            let folder = if words.simple() { 0 } else { self.below(*id, ask.under).split('\\').fold(0, |m, n| m | words.folder(fold(n).as_bytes())) };
            for (i, (name, r)) in l.iter().enumerate() {
                folded(name, &mut low);
                if hide && r.flags & HIDDEN != 0 {
                    continue;
                }
                let about = About { dir: r.flags & DIR != 0, time: r.time, folder };
                let fit = || match wrong {
                    Some(w) => words.nearly(&low, about, w).then_some(TYPO),
                    None => words.meets(&low, about).then(|| words.fit(&low)),
                };
                best.take(noise(flags & 3, &low, r.flags), At::New(*id, i as u32), r.time, ask.quiet, fit);
            }
        }
    }

    /// The folders of a folder, under the one that is searched.
    fn below(&self, id: u64, under: Option<&str>) -> String {
        let path = self.path(id).unwrap_or_default();
        let from = under.map_or(0, |u| u.trim_end_matches('\\').len()).min(path.len());
        path.get(from..).unwrap_or_default().to_string()
    }

    /// The paths of the best.
    fn told(&self, best: Vec<(Fit, At)>, under: Option<&str>, words: &Words, ask: &Ask) -> Vec<(Fit, Hit)> {
        let all = self.base.folders();
        let big = words.query.big();
        let want = if big { ask.most.max(400) } else { ask.most };
        let mut paths: HashMap<u64, Option<String>> = HashMap::new();
        let mut out = Vec::new();
        for (fit, at) in best {
            let (folder_key, base_f, name, flags, time) = match at {
                At::Base(f, i) => (all[f as usize].id(), Some(f), self.base.name(i as usize), self.base.flags()[i as usize], self.base.times()[i as usize]),
                At::New(id, i) => match self.new.get(&id).and_then(|l| l.iter().nth(i as usize)) {
                    Some((name, r)) => (id, None, name, r.flags, r.time),
                    None => continue,
                },
            };
            let Some(dir) = paths.entry(folder_key).or_insert_with(|| match base_f {
                Some(f) => self.path_of_base(f),
                None => self.path(folder_key),
            }) else {
                continue;
            };
            let path = format!("{dir}\\{name}");
            if under.is_some_and(|u| !path.get(..u.len()).is_some_and(|p| p.eq_ignore_ascii_case(u))) {
                continue;
            }
            let size = big.then(|| std::fs::metadata(&path).map_or(0, |m| m.len()));
            out.push((fit, Hit { path, dir: flags & DIR != 0, time, size }));
            if out.len() == want || ask.stale() {
                break;
            }
        }
        if big {
            out.sort_by_key(|h| Reverse(h.1.size));
            out.truncate(ask.most);
        }
        out
    }
}

/// One thread's look through a part of a drive.
struct Look<'a> {
    drive: &'a Drive,
    words: &'a Words,
    folder_hits: &'a FolderHits,
    spans: &'a [(usize, usize)],
    whole_drive: bool,
    hide: bool,
    old: &'a [u32],
    quiet: bool,
    rarest_order: &'a [usize],
}

impl Look<'_> {
    #[inline]
    fn open(&self, f: usize) -> bool {
        !(self.hide && self.drive.base.folders()[f].flags & WITHIN != 0 || !self.old.is_empty() && self.old.binary_search(&(f as u32)).is_ok())
    }

    #[inline]
    fn each_folder_range(&self, (b0, b1): (usize, usize), mut f: impl FnMut((usize, usize))) {
        let bf = self.drive.base.block_folders();
        let (fa, fb) = (bf[b0] as usize, bf[b1] as usize);
        if self.whole_drive {
            f((fa, fb));
        } else {
            for &(s0, s1) in self.spans {
                let a = fa.max(s0);
                let z = fb.min(s1);
                if a < z {
                    f((a, z));
                }
            }
        }
    }

    fn scan_exact_run(&self, run: (usize, usize), tier: u32, best: &mut Best) {
        self.each_folder_range(run, |range| {
            self.folder_hits.split(range, |sub, folder_met| {
                self.found_prefix(sub, |f, i| {
                    let base = &self.drive.base;
                    let (flags, time) = (base.flags()[i], base.times()[i]);
                    if self.hide && flags & HIDDEN != 0 {
                        return true;
                    }
                    let name = self.drive.written(i);
                    if self.words.fit_prefix(name) != 0 {
                        return true;
                    }
                    let near = noise(tier, name, flags);
                    if near >= NOISE && !self.quiet {
                        return true;
                    }
                    let class = if near < NOISE { 0 } else { near + 1 };
                    if (class, 0u8, Reverse(time)) > best.worst {
                        return true;
                    }
                    if !self.words.simple() {
                        let about = About { dir: flags & DIR != 0, time, folder: folder_met };
                        if !self.words.meets(name, about) {
                            return true;
                        }
                    }
                    best.add((class, 0, Reverse(time)), At::Base(f as u32, i as u32));
                    true
                });
            });
        });
    }

    fn scan_written_run(&self, run: (usize, usize), tier: u32, best: &mut Best) {
        let prefix_only = best.worst.0 < tier + 1 || (best.worst.0 == tier + 1 && best.worst.1 <= 1);
        self.each_folder_range(run, |range| {
            if prefix_only {
                self.found_prefix(range, |f, i| {
                    let base = &self.drive.base;
                    let (flags, time) = (base.flags()[i], base.times()[i]);
                    if self.hide && flags & HIDDEN != 0 {
                        return true;
                    }
                    let name = self.drive.written(i);
                    let near = noise(tier, name, flags);
                    let fit = self.words.fit_prefix(name);
                    if self.quiet && near >= NOISE && fit > 0 {
                        return true;
                    }
                    let class = if fit == 0 && near < NOISE { 0 } else { near + 1 };
                    if (class, fit, Reverse(time)) <= best.worst {
                        best.add((class, fit, Reverse(time)), At::Base(f as u32, i as u32));
                    }
                    true
                });
            } else {
                self.found(range, &self.words.each[0], |f, i| self.take(f, i, 0, best, 2, |name, _| Some(self.words.fit(name))));
            }
        });
    }

    /// Collects only `fit == 2` (`<sep>.<ext>`) hits in `OWN` before scanning `hot_own` for `fit == 3`.
    fn scan_dot_end_fit2_run(&self, run: (usize, usize), tier: u32, best: &mut Best) {
        let Some(finder) = &self.words.dot_end else { return };
        let wlen = self.words.query.terms[0].word.len();
        self.each_folder_range(run, |range| {
            self.found_with_zero(range, finder, |f, i| {
                let base = &self.drive.base;
                let (flags, time) = (base.flags()[i], base.times()[i]);
                if (self.hide && flags & HIDDEN != 0) || flags & DIR != 0 {
                    return true;
                }
                let name = self.drive.written(i);
                if name.len() <= wlen || noise(tier, name, flags) != tier {
                    return true;
                }
                let fit = self.words.fit(name);
                if fit < 3 {
                    let class = if fit == 0 { 0 } else { tier + 1 };
                    if (class, fit, Reverse(time)) <= best.worst {
                        best.add((class, fit, Reverse(time)), At::Base(f as u32, i as u32));
                    }
                }
                true
            });
        });
    }

    /// Fast path for exact extension queries (`.dll`, `.json`, `*.xlsx`): searches directly for `.<ext>\0`.
    fn scan_dot_end_run(&self, run: (usize, usize), tier: u32, best: &mut Best) {
        let Some(finder) = &self.words.dot_end else { return };
        let wlen = self.words.query.terms[0].word.len();
        self.each_folder_range(run, |range| {
            self.found_with_zero(range, finder, |f, i| {
                let base = &self.drive.base;
                let (flags, time) = (base.flags()[i], base.times()[i]);
                if (self.hide && flags & HIDDEN != 0) || flags & DIR != 0 {
                    return true;
                }
                let name = self.drive.written(i);
                if name.len() <= wlen {
                    return true;
                }
                let near = noise(tier, name, flags);
                if (near + 1, 2u8, Reverse(time)) > best.worst && !name.starts_with(self.words.query.all.as_bytes()) {
                    return near < NOISE || NOISE < best.worst.0 || self.quiet || tier != NOISE;
                }
                best.take(near, At::Base(f as u32, i as u32), time, self.quiet, || Some(self.words.fit(name)));
                true
            });
        });
    }

    /// Pure filename-only scan for all-plain multi-word queries (`fit <= 4`), skipping `fit == 0` (already collected).
    fn scan_plain_file_only_run(&self, run: (usize, usize), tier: u32, anchor: usize, best: &mut Best) {
        let words = self.words;
        let finder = &words.each[anchor];
        self.each_folder_range(run, |range| {
            self.found(range, finder, |f, i| {
                let base = &self.drive.base;
                let (flags, time) = (base.flags()[i], base.times()[i]);
                if self.hide && flags & HIDDEN != 0 {
                    return true;
                }
                let name = self.drive.written(i);
                let near = noise(tier, name, flags);
                if near != tier {
                    return true;
                }
                if (tier + 1, 1u8, Reverse(time)) > best.worst {
                    return true;
                }
                if !words.each.iter().enumerate().all(|(k, w)| k == anchor || w.find(name).is_some()) {
                    return true;
                }
                let fit = words.fit(name);
                if fit == 0 {
                    return true;
                }
                if (tier + 1, fit, Reverse(time)) <= best.worst {
                    best.add((tier + 1, fit, Reverse(time)), At::Base(f as u32, i as u32));
                }
                true
            });
        });
    }

    fn scan_met_run(&self, run: (usize, usize), best: &mut Best) {
        let (words, all) = (self.words, self.drive.base.folders());
        let fit = |name: &[u8], about| words.meets(name, about).then(|| words.fit(name));
        self.each_folder_range(run, |range| {
            // Coalesce adjacent folder sub-ranges sharing the same anchor so SIMD `memmem` stays contiguous.
            let mut cur_anchor: Option<Option<usize>> = None;
            let mut cur_span: (usize, usize) = (0, 0);
            let mut cur_uniform_mask: Option<u32> = None;
            let flush = |anchor: Option<usize>, span: (usize, usize), uniform_mask: Option<u32>, best: &mut Best| {
                match (anchor, uniform_mask) {
                    (Some(w), Some(fm)) => self.found(span, &words.each[w], |f, i| self.take(f, i, fm, best, 2, fit)),
                    (Some(w), None) => self.found(span, &words.each[w], |f, i| self.take(f, i, self.folder_hits.met(f as u32), best, 2, fit)),
                    (None, Some(fm)) => (span.0..span.1).filter(|&f| self.open(f)).for_each(|f| {
                        let _ = (all[f].first as usize..all[f + 1].first as usize).all(|i| self.take(f, i, fm, best, 2, fit));
                    }),
                    (None, None) => (span.0..span.1).filter(|&f| self.open(f)).for_each(|f| {
                        let fm = self.folder_hits.met(f as u32);
                        let _ = (all[f].first as usize..all[f + 1].first as usize).all(|i| self.take(f, i, fm, best, 2, fit));
                    }),
                }
            };
            self.folder_hits.split(range, |sub, folder_met| {
                let anchor = self.rarest_order.iter().copied().find(|&i| words.query.terms[i].written() && folder_met >> i & 1 == 0);
                if cur_anchor == Some(anchor) && cur_span.1 == sub.0 {
                    cur_span.1 = sub.1;
                    if cur_uniform_mask != Some(folder_met) {
                        cur_uniform_mask = None;
                    }
                } else {
                    if let Some(a) = cur_anchor {
                        flush(a, cur_span, cur_uniform_mask, best);
                    }
                    cur_anchor = Some(anchor);
                    cur_span = sub;
                    cur_uniform_mask = Some(folder_met);
                }
            });
            if let Some(a) = cur_anchor {
                flush(a, cur_span, cur_uniform_mask, best);
            }
        });
    }

    fn scan_typo_piece(&self, run: (usize, usize), wrong: (usize, usize), pn: usize, pieces: &[(Finder, usize)], best: &mut Best) {
        let words = self.words;
        let close = |name: &[u8], about| words.nearly(name, about, wrong).then_some(TYPO);
        let first = |name: &[u8]| pieces[..pn].iter().all(|p| p.0.find(name).is_none());
        self.each_folder_range(run, |range| {
            self.found(range, &pieces[pn].0, |f, i| self.take(f, i, self.folder_hits.met(f as u32), best, TYPO, |name, about| if first(name) { close(name, about) } else { None }));
        });
    }

    fn scan_typo_other(&self, run: (usize, usize), wrong: (usize, usize), other: usize, pieces: &[(Finder, usize)], best: &mut Best) {
        let words = self.words;
        let close = |name: &[u8], about| words.nearly(name, about, wrong).then_some(TYPO);
        self.each_folder_range(run, |range| {
            self.folder_hits.split(range, |sub, folder_met| {
                if folder_met >> other & 1 == 1 {
                    for (pn, (piece, _)) in pieces.iter().enumerate() {
                        let first = |name: &[u8]| pieces[..pn].iter().all(|p| p.0.find(name).is_none());
                        self.found(sub, piece, |f, i| self.take(f, i, folder_met, best, TYPO, |name, about| if first(name) { close(name, about) } else { None }));
                    }
                } else {
                    self.found(sub, &words.each[other], |f, i| self.take(f, i, folder_met, best, TYPO, close));
                }
            });
        });
    }

    #[inline]
    fn take(&self, f: usize, i: usize, folder_met: u32, best: &mut Best, good: u8, fit: impl FnOnce(&[u8], About) -> Option<u8>) -> bool {
        let base = &self.drive.base;
        let (flags, time) = (base.flags()[i], base.times()[i]);
        if self.hide && flags & HIDDEN != 0 {
            return true;
        }
        let name = self.drive.written(i);
        let near = noise(base.folders()[f].flags & 3, name, flags);
        if (near + 1, good, Reverse(time)) > best.worst && (good == TYPO || !name.starts_with(self.words.query.all.as_bytes())) {
            return near < NOISE || NOISE < best.worst.0 || self.quiet || base.folders()[f].flags & 3 != NOISE;
        }
        let about = About { dir: flags & DIR != 0, time, folder: folder_met };
        best.take(near, At::Base(f as u32, i as u32), time, self.quiet, || fit(name, about));
        true
    }

    fn found_prefix(&self, (a, b): (usize, usize), mut each: impl FnMut(usize, usize) -> bool) {
        let (all, starts, low) = (self.drive.base.folders(), self.drive.base.starts(), self.drive.base.low());
        let (last, end) = (all[b].first as usize, starts[all[b].first as usize] as usize);
        let (mut f, mut i) = (a, all[a].first as usize);
        if i >= last {
            return;
        }
        let mut at = starts[i] as usize - 1;
        let finder = &self.words.prefix_whole;
        while at < end {
            let Some(p) = finder.find(&low[at..end]) else { return };
            let hit = at + p + 1;
            let mut step = 1;
            while i + step < last && starts[i + step] as usize <= hit {
                i += step;
                step *= 2;
            }
            i += starts[i..(i + step).min(last)].partition_point(|s| *s as usize <= hit) - 1;
            at = starts[i + 1] as usize - 1;
            step = 1;
            while f + step < b && all[f + step].first as usize <= i {
                f += step;
                step *= 2;
            }
            f += all[f..(f + step).min(b)].partition_point(|x| x.first as usize <= i) - 1;
            if !self.open(f) || !each(f, i) {
                i = all[f + 1].first as usize;
                if i >= last {
                    return;
                }
                at = starts[i] as usize - 1;
            }
        }
    }

    /// Searches `&low[starts[i]..end]` including the trailing `\0` of the last name (`end`).
    fn found_with_zero(&self, (a, b): (usize, usize), word: &Finder, mut each: impl FnMut(usize, usize) -> bool) {
        let (all, starts, low) = (self.drive.base.folders(), self.drive.base.starts(), self.drive.base.low());
        let (last, end) = (all[b].first as usize, starts[all[b].first as usize] as usize);
        let (mut f, mut i) = (a, all[a].first as usize);
        if i >= last {
            return;
        }
        let mut at = starts[i] as usize;
        while at < end {
            let Some(p) = word.find(&low[at..end]) else { return };
            let hit = at + p;
            let mut step = 1;
            while i + step < last && starts[i + step] as usize <= hit {
                i += step;
                step *= 2;
            }
            i += starts[i..(i + step).min(last)].partition_point(|s| *s as usize <= hit) - 1;
            at = starts[i + 1] as usize;
            step = 1;
            while f + step < b && all[f + step].first as usize <= i {
                f += step;
                step *= 2;
            }
            f += all[f..(f + step).min(b)].partition_point(|x| x.first as usize <= i) - 1;
            if !self.open(f) || !each(f, i) {
                i = all[f + 1].first as usize;
                if i >= last {
                    return;
                }
                at = starts[i] as usize;
            }
        }
    }

    fn found(&self, (a, b): (usize, usize), word: &Finder, each: impl FnMut(usize, usize) -> bool) {
        self.found_with_zero((a, b), word, each);
    }
}

/// How many look at once, for a few milliseconds: most of what there is, eight at most.
pub(crate) fn threads() -> usize {
    std::thread::available_parallelism().map_or(2, |n| n.get()).clamp(1, 8)
}

/// Small letters into a buffer that is kept.
fn folded(name: &str, out: &mut Vec<u8>) {
    out.clear();
    if name.is_ascii() {
        out.extend(name.bytes().map(|b| b.to_ascii_lowercase()));
    } else {
        out.extend(fold(name).as_bytes());
    }
}

/// What begins with a dot or is hidden belongs to programs, wherever it is.
#[inline]
fn noise(near: u32, name: &[u8], flags: u8) -> u32 {
    if flags & HIDDEN != 0 || matches!(name.first(), Some(b'.' | b'$' | b'~')) { NOISE } else { near }
}

fn place() -> Option<PathBuf> {
    Some(PathBuf::from(std::env::var_os("LOCALAPPDATA")?).join("Meniscus").join("names"))
}

/// The files of a drive with their numbers, the newest last.
fn files(serial: u32) -> Vec<(u32, PathBuf)> {
    let first = format!("{serial:08x}-");
    let mut all: Vec<(u32, PathBuf)> = place()
        .and_then(|p| std::fs::read_dir(p).ok())
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| Some((e.file_name().to_str()?.strip_prefix(&first)?.strip_suffix(".names")?.parse().ok()?, e.path())))
        .collect();
    all.sort();
    all
}

fn newest(serial: u32) -> Option<Base> {
    files(serial).into_iter().rev().find_map(|f| Base::open(&f.1))
}

/// Writes the files of all drives anew, reading as little as possible. For a program that does nothing else.
/// `whole`: as if there were none yet.
pub fn build(whole: bool) {
    if !disk::alone() {
        return;
    }
    let home = std::env::var("USERPROFILE").unwrap_or_default();
    for disk in disk::letters().into_iter().filter_map(Disk::open) {
        let _ = write(&disk, whole, &home);
    }
}

fn write(disk: &Disk, whole: bool, home: &str) -> Option<()> {
    let folder = place()?;
    std::fs::create_dir_all(&folder).ok()?;
    let mut old = newest(disk.serial).filter(|_| !whole);
    let mut mark = disk.now().map(|n| n.0).unwrap_or_default();
    let changed = old.as_ref().and_then(|o| {
        let mut since = o.mark();
        let all = disk.changed(&mut since, &|id| o.folder(id).is_some_and(|f| o.folders()[f as usize].flags & 3 != NOISE))?;
        mark = since;
        Some(all)
    });
    if changed.is_none() {
        old = None;
    }
    let from = changed.unwrap_or_else(|| vec![disk.root]);
    let new = disk.walk(from, if old.is_none() { threads() } else { 3 }, &|id| old.as_ref().is_some_and(|o| o.folder(id).is_some()));
    let have = files(disk.serial);
    let n = have.last().map_or(0, |f| f.0) + 1;
    base::write(disk, mark, &new, old.as_ref(), home, &folder.join(format!("{:08x}-{n}.names", disk.serial))).ok()?;
    drop(old);
    for (_, f) in have {
        let _ = std::fs::remove_file(f);
    }
    Some(())
}

/// The names of all drives, for as long as somebody searches.
pub struct Index(Vec<Drive>, OnceLock<Pool>);

impl Index {
    /// None until there is a file for each drive: `build` writes them.
    pub fn open() -> Option<Self> {
        let all: Option<Vec<Drive>> = disk::letters().into_iter().map(Drive::open).collect();
        let mut index = Self(all.filter(|a| !a.is_empty())?, OnceLock::new());
        index.refresh();
        Some(index)
    }

    /// Takes in what changed since the last time.
    pub fn refresh(&mut self) {
        for d in &mut self.0 {
            if !d.lost {
                d.refresh();
            }
        }
    }

    /// Whether it is time for `build`.
    pub fn old(&self) -> bool {
        self.0.iter().any(|d| d.lost || d.new.len() > MANY)
    }

    /// What fits best comes first.
    pub fn find(&self, ask: &Ask) -> Vec<Hit> {
        let Some(words) = Words::new(ask.words, Clock::now()) else { return Vec::new() };
        let letter = ask.under.and_then(|u| u.chars().next()).map(|c| c.to_ascii_uppercase());
        let mut all: Vec<_> = self.0.iter().filter(|d| letter.is_none_or(|l| l == d.disk.letter)).flat_map(|d| d.find_with(&words, ask, Some(&self.1))).collect();
        if words.query.big() {
            all.sort_by_key(|h| Reverse(h.1.size));
        } else {
            all.sort_by_key(|h| h.0);
        }
        all.truncate(ask.most);
        all.into_iter().map(|h| h.1).collect()
    }

    /// Whether it knows what is below this folder.
    pub fn knows(&self, folder: &str) -> bool {
        let Some(letter) = folder.chars().next().map(|c| c.to_ascii_uppercase()) else { return false };
        self.0.iter().find(|d| d.disk.letter == letter).is_some_and(|d| {
            let path = d.disk.number(folder).and_then(|id| if d.new.contains_key(&id) || d.base.folder(id).is_some() { d.path(id) } else { None });
            path.is_some_and(|p| p.trim_end_matches('\\').eq_ignore_ascii_case(folder.trim_end_matches('\\')))
        })
    }
}

#[cfg(test)]
mod tests;

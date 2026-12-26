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

use base::{Base, ELSE, NOISE, OWN, WITHIN};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering::Relaxed};
use disk::{DIR, Disk, HIDDEN, Listing, Mark};
pub use query::{Clock, Query, Term, Want, date};
use memchr::memmem::Finder;
use std::cmp::Reverse;
use std::collections::HashMap;
use std::path::PathBuf;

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
        (!terms.is_empty()).then_some(Self { query, all, plain, place, order, each, whole })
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
        // What no folder has must be the file's.
        let need = self.all & !folders;
        let own = self.own(name, about, need);
        need & !own == 0 && (own != 0 || self.own(name, about, folders) != 0)
    }

    /// How a name fits: it is what was typed, it starts so, a word in it does, it is somewhere in it, it
    /// has the words apart, or it is met otherwise.
    fn fit(&self, name: &[u8]) -> u8 {
        let long = self.query.all.len();
        let (mut best, mut at) = (5, 0);
        // Only at the start it can be better than a word.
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
        Self { most, all: Vec::new(), worst: (u32::MAX, u8::MAX, Reverse(0)) }
    }

    /// Takes it, unless enough nearer ones are there. `near`: how near its folder and itself are.
    fn take(&mut self, near: u32, at: At, time: u32, quiet: bool, fit: impl FnOnce() -> Option<u8>) {
        // A whole name stands before all else, so only what belongs to programs can be told off at once.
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

    fn add(&mut self, fit: Fit, at: At) {
        self.all.push((fit, at));
        if self.all.len() >= self.most * 2 + 1024 {
            self.cut();
        }
    }
    fn cut(&mut self) {
        if self.all.len() > self.most {
            self.worst = self.all.select_nth_unstable(self.most - 1).1.0;
            self.all.truncate(self.most);
        }
    }
}

/// Folders and the words they meet, for one stretch of the tree.
struct Span {
    from: usize,
    to: usize,
    /// For each folder of the stretch. Empty where it is not asked.
    met: Vec<u32>,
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
        disk::soon(base.low());
        Some(Self { mark: base.mark(), disk, base, new: HashMap::new(), at: HashMap::new(), lost: false })
    }

    /// Reads again what changed.
    fn refresh(&mut self) {
        let base = &self.base;
        // Of what belongs to programs nobody asks when it was written.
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
                // It was in there, and is not any more.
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

    fn find(&self, words: &Words, ask: &Ask) -> Vec<(Fit, Hit)> {
        let all = self.base.folders();
        let n = all.len() - 1;
        let mut spans = vec![(0, n)];
        let mut within = false;
        let mut under = None;
        if let Some(path) = ask.under {
            let Some(id) = self.disk.number(path) else { return Vec::new() };
            // By another name, as through a link, all of it would be told under the wrong one.
            let Some(real) = self.path(id).filter(|p| p.trim_end_matches('\\').eq_ignore_ascii_case(path.trim_end_matches('\\'))) else { return Vec::new() };
            let f = self.base.folder(id);
            spans = f.map(|f| (f as usize, all[f as usize].end as usize)).into_iter().collect();
            within = f.is_some_and(|f| all[f as usize].flags & WITHIN != 0) || real.split('\\').skip(1).any(|n| base::near(n, false, false, OWN) == NOISE);
            // And the folders that moved in here since.
            let moved: Vec<_> = self.at.iter().filter_map(|(id, (to, _))| {
                let f = self.base.folder(*id)?;
                let was = all[all[f as usize].parent as usize].id();
                (was != *to && !spans.iter().any(|s| s.0 <= f as usize && (f as usize) < s.1)).then_some((f as usize, all[f as usize].end as usize))
            }).collect();
            spans.extend(moved);
            under = Some(format!("{}\\", real.trim_end_matches('\\')));
        }
        let hide = !ask.hidden && !within;
        let mut old: Vec<u32> = self.new.keys().filter_map(|id| self.base.folder(*id)).collect();
        old.sort_unstable();
        // Some of them turn out to be gone. Of the largest, many more are weighed.
        let most = if words.query.big() { ask.most.max(400) } else { ask.most } + 256;
        let spans: Vec<Span> = spans.into_iter().map(|(from, to)| self.span(words, from, to)).collect();
        let mut best = self.pass(words, ask, &spans, hide, &old, most, None);
        // Only where little is written as typed is it looked for written a little wrong.
        if let Some(wrong) = words.mistaken().filter(|_| best.len() < ask.most) {
            let mut near = self.pass(words, ask, &spans, hide, &old, most, Some(wrong));
            // One name may hold several of the pieces.
            near.sort_unstable_by_key(|h| h.1);
            near.dedup_by_key(|h| h.1);
            best.extend(near);
        }
        best.sort_unstable();
        self.told(best, under.as_deref(), words, ask)
    }

    /// What the folders of a stretch of the tree meet, the folder it begins with not counted.
    fn span(&self, words: &Words, from: usize, to: usize) -> Span {
        let all = self.base.folders();
        let mut met = Vec::new();
        // A word for a kind or a time is the file's alone to meet.
        if !words.simple() && words.plain | words.place != 0 {
            met = vec![0; to - from];
            // What each name meets, on several threads: there are a great many folders.
            let each = met.len().div_ceil(threads()).max(1);
            std::thread::scope(|s| {
                for (k, part) in met.chunks_mut(each).enumerate() {
                    s.spawn(move || {
                        let first = from + k * each;
                        for (f, m) in (first..).zip(part).filter(|f| f.0 > from) {
                            *m = words.folder(self.written(all[f].own as usize));
                        }
                    });
                }
            });
            // A folder stands after the one it is in.
            for f in from + 1..to {
                met[f - from] |= met.get((all[f].parent as usize).wrapping_sub(from)).copied().unwrap_or(0);
            }
        }
        Span { from, to, met }
    }

    /// A name of the file in small letters.
    fn written(&self, i: usize) -> &[u8] {
        let starts = self.base.starts();
        &self.base.low()[starts[i] as usize..starts[i + 1] as usize - 1]
    }

    /// Once through the names, on a few threads while this lasts. `wrong`: for a word typed wrong.
    #[allow(clippy::too_many_arguments)]
    fn pass(&self, words: &Words, ask: &Ask, spans: &[Span], hide: bool, old: &[u32], most: usize, wrong: Option<(usize, usize)>) -> Vec<(Fit, At)> {
        let (all, starts) = (self.base.folders(), self.base.starts());
        let pieces: Vec<(Finder<'static>, usize)> = wrong.map(|w| typo::pieces(&words.query.terms[w.0].word).iter().map(|p| (Finder::new(&p.0).into_owned(), p.1)).collect()).unwrap_or_default();
        // Equal parts of names, not of folders.
        let mut parts = Vec::new();
        for span in spans {
            let (a, b) = (span.from, span.to);
            let (from, to) = (starts[all[a].first as usize] as usize, starts[all[b].first as usize] as usize);
            let k = ((to - from) >> 21).clamp(1, 32);
            let cut = |i: usize| match i {
                0 => a,
                i if i == k => b,
                i => a + all[a..b].partition_point(|f| (starts[f.first as usize] as usize) < from + (to - from) / k * i),
            };
            parts.extend((0..k).map(|i| (span, cut(i), cut(i + 1))).filter(|p| p.1 < p.2));
        }
        let fresh = self.fresh_parts();
        let next = AtomicUsize::new(0);
        let one = || {
            let mut best = Best::new(most);
            loop {
                let n = next.fetch_add(1, Relaxed);
                if ask.stale() {
                    break;
                }
                let Some(&(span, a, b)) = parts.get(n) else {
                    let Some(part) = fresh.get(n - parts.len()) else { break };
                    self.fresh(part, words, ask, hide, wrong, &mut best);
                    continue;
                };
                let look = Look { drive: self, words, span, hide, old, quiet: ask.quiet };
                match wrong {
                    Some(w) => look.nearly((a, b), w, &pieces, &mut best),
                    None if words.simple() => look.written((a, b), &mut best),
                    None => look.met((a, b), &mut best),
                }
            }
            best.cut();
            best.all
        };
        let threads = (parts.len() + fresh.len()).min(threads());
        let mut best = Best::new(most);
        std::thread::scope(|s| {
            let others: Vec<_> = (1..threads).map(|_| s.spawn(one)).collect();
            best.all = one();
            for t in others {
                best.all.extend(t.join().unwrap_or_default());
            }
        });
        best.cut();
        best.all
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
            // As near as it was, or as the one is that it is new in.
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
            let (folder, name, flags, time) = match at {
                At::Base(f, i) => (all[f as usize].id(), self.base.name(i as usize), self.base.flags()[i as usize], self.base.times()[i as usize]),
                At::New(id, i) => match self.new.get(&id).and_then(|l| l.iter().nth(i as usize)) {
                    Some((name, r)) => (id, name, r.flags, r.time),
                    None => continue,
                },
            };
            let Some(dir) = paths.entry(folder).or_insert_with(|| self.path(folder)) else { continue };
            let path = format!("{dir}\\{name}");
            if under.is_some_and(|u| !path.get(..u.len()).is_some_and(|p| p.eq_ignore_ascii_case(u))) {
                continue;
            }
            // The index keeps no sizes: they are read of the best only.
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
    span: &'a Span,
    hide: bool,
    /// Folders that were read again.
    old: &'a [u32],
    quiet: bool,
}

impl Look<'_> {
    /// Whether this folder is looked in at all.
    fn open(&self, f: usize) -> bool {
        !(self.hide && self.drive.base.folders()[f].flags & WITHIN != 0 || self.old.binary_search(&(f as u32)).is_ok())
    }

    /// Takes the name if it is good enough. False once nothing in its folder can be: all of it belongs to
    /// programs, and enough is there that does not. `good`: how well a name fits at best that does not begin with
    /// what was typed.
    fn take(&self, f: usize, i: usize, best: &mut Best, good: u8, fit: impl FnOnce(&[u8], About) -> Option<u8>) -> bool {
        let base = &self.drive.base;
        let (flags, time) = (base.flags()[i], base.times()[i]);
        if self.hide && flags & HIDDEN != 0 {
            return true;
        }
        let name = self.drive.written(i);
        let near = noise(base.folders()[f].flags & 3, name, flags);
        // Where the best a name could do is already behind what is there, it is not looked at: one that does
        // not begin with what was typed is a word in it at best.
        if (near + 1, good, Reverse(time)) > best.worst && (good == TYPO || !name.starts_with(self.words.query.all.as_bytes())) {
            return near < NOISE || NOISE < best.worst.0 || self.quiet || base.folders()[f].flags & 3 != NOISE;
        }
        let about = About { dir: flags & DIR != 0, time, folder: self.span.met.get(f - self.span.from).copied().unwrap_or(0) };
        best.take(near, At::Base(f as u32, i as u32), time, self.quiet, || fit(name, about));
        true
    }

    /// Every name in these folders that has this written in it. Where `each` says no, the rest of that folder
    /// is left out.
    fn found(&self, (a, b): (usize, usize), word: &Finder, mut each: impl FnMut(usize, usize) -> bool) {
        let (all, starts, low) = (self.drive.base.folders(), self.drive.base.starts(), self.drive.base.low());
        let (last, end) = (all[b].first as usize, starts[all[b].first as usize] as usize);
        let (mut f, mut i) = (a, all[a].first as usize);
        let mut at = starts[i] as usize;
        while at < end {
            let Some(p) = word.find(&low[at..end]) else { return };
            let hit = at + p;
            // The name it is in: near the last one mostly, so the steps grow.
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
                at = starts[i] as usize;
            }
        }
    }

    /// One word: only the names that have it.
    fn written(&self, part: (usize, usize), best: &mut Best) {
        self.found(part, &self.words.each[0], |f, i| self.take(f, i, best, 2, |name, _| Some(self.words.fit(name))));
    }

    /// Several words, or one that asks for more than letters.
    fn met(&self, (a, b): (usize, usize), best: &mut Best) {
        let (words, all) = (self.words, self.drive.base.folders());
        let fit = |name: &[u8], about| words.meets(name, about).then(|| words.fit(name));
        // A word that the folders lack and only letters meet: only names with it can do.
        let anchor = |f: usize| {
            let met = self.span.met.get(f - self.span.from).copied().unwrap_or(0);
            words.order.iter().copied().find(|&i| words.query.terms[i].written() && met >> i & 1 == 0)
        };
        self.runs((a, b), anchor, |part, by| match by {
            Some(w) => self.found(part, &words.each[w], |f, i| self.take(f, i, best, 2, fit)),
            None => (part.0..part.1).filter(|&f| self.open(f)).for_each(|f| {
                let _ = (all[f].first as usize..all[f + 1].first as usize).all(|i| self.take(f, i, best, 2, fit));
            }),
        });
    }

    /// Names close to the word. Where another word has to be written in them, those with that one are looked
    /// at; else those with a piece of the word.
    fn nearly(&self, (a, b): (usize, usize), wrong: (usize, usize), pieces: &[(Finder, usize)], best: &mut Best) {
        let words = self.words;
        let close = |name: &[u8], about| words.nearly(name, about, wrong).then_some(TYPO);
        let in_pieces = |part, best: &mut Best| {
            for (n, (piece, _)) in pieces.iter().enumerate() {
                // One that has a piece before this one too was looked at with that. Counted twice it would
                // take the place of another.
                let first = |name: &[u8]| pieces[..n].iter().all(|p| p.0.find(name).is_none());
                self.found(part, piece, |f, i| self.take(f, i, best, TYPO, |name, about| if first(name) { close(name, about) } else { None }));
            }
        };
        let Some(other) = words.order.iter().copied().find(|&i| i != wrong.0 && words.query.terms[i].written()) else {
            return in_pieces((a, b), best);
        };
        let has = |f: usize| self.span.met.get(f - self.span.from).is_some_and(|met| met >> other & 1 == 1);
        self.runs((a, b), has, |part, has| {
            if has {
                in_pieces(part, best);
            } else {
                self.found(part, &words.each[other], |f, i| self.take(f, i, best, TYPO, close));
            }
        });
    }

    /// Folders beside one another that are looked through the same way go in one: to begin anew for each of
    /// a great many small ones takes longer than the looking.
    fn runs<K: PartialEq>(&self, (a, b): (usize, usize), way: impl Fn(usize) -> K, mut each: impl FnMut((usize, usize), K)) {
        let mut from = a;
        while from < b {
            let this = way(from);
            let to = (from + 1..b).find(|&f| way(f) != this).unwrap_or(b);
            each((from, to), this);
            from = to;
        }
    }
}

/// How many look at once, for a few milliseconds: most of what there is, six at most.
fn threads() -> usize {
    std::thread::available_parallelism().map_or(2, |n| n.get() * 3 / 4).clamp(1, 6)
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
    // From before it is read: what changes meanwhile is read again by the next.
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
    // The first time somebody may be waiting for it: 3 s instead of 5 for two million files. Later it is a few folders.
    let new = disk.walk(from, if old.is_none() { threads() } else { 3 }, &|id| old.as_ref().is_some_and(|o| o.folder(id).is_some()));
    let have = files(disk.serial);
    let n = have.last().map_or(0, |f| f.0) + 1;
    base::write(disk, mark, &new, old.as_ref(), home, &folder.join(format!("{:08x}-{n}.names", disk.serial))).ok()?;
    drop(old);
    // One that is still in use stays until the next time.
    for (_, f) in have {
        let _ = std::fs::remove_file(f);
    }
    Some(())
}

/// The names of all drives, for as long as somebody searches.
pub struct Index(Vec<Drive>);

impl Index {
    /// None until there is a file for each drive: `build` writes them.
    pub fn open() -> Option<Self> {
        let all: Option<Vec<Drive>> = disk::letters().into_iter().map(Drive::open).collect();
        let mut index = Self(all.filter(|a| !a.is_empty())?);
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
        let mut all: Vec<_> = self.0.iter().filter(|d| letter.is_none_or(|l| l == d.disk.letter)).flat_map(|d| d.find(&words, ask)).collect();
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

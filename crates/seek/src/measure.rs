//! How long the index of names takes to be written, opened and asked, for `dev/benchmark.ps1`. How it is done, and why,
//! stands in `benchmarks/methodology`. Each look at the clock is one line of JSON in the file that SEEK_OUT names. No name
//! of a file of this PC is in it: only how many there are, and how many were found.
//!
//! `SEEK_OUT=runs.jsonl SEEK_MEASURE=made cargo test -p seek -- --ignored --exact measure::names`
//!
//! `made`: a drive that is made up, the same on every PC, and what is found is checked against a plain look at every name.
//! `build`: writes the names of the real drives below LOCALAPPDATA, which the script points to a folder of its own.
//! `real`: opens that and asks it.

use super::*;
use std::fmt::Write as _;
use std::io::Write as _;
use std::time::Instant;

fn number(name: &str, usual: usize) -> usize {
    std::env::var(name).ok().filter(|v| !v.is_empty()).map_or(usual, |v| v.parse().unwrap_or_else(|_| panic!("{name} is no number: {v}")))
}

/// SplitMix64, as in `meniscus::measure`: the same numbers for the same seed, on every PC.
struct Random(u64);

impl Random {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    fn under(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }

    /// The first ones much more often than the last ones, as words are used.
    fn often(&mut self, n: usize) -> usize {
        let u = self.under(1 << 20) as f64 / f64::from(1 << 20);
        (u * u * u * n as f64) as usize
    }
}

const COMMON: [&str; 24] = [
    "index", "report", "config", "image", "readme", "data", "photo", "invoice", "notes", "setup", "final", "budget", "holiday", "log", "main", "backup", "letter", "meeting", "summary", "lecture", "export", "module", "screenshot", "wallpaper",
];
const PARTS: [&str; 24] = ["ka", "lo", "mi", "ter", "an", "sol", "ve", "ri", "do", "pen", "la", "gu", "sta", "en", "bro", "ci", "ta", "ul", "ne", "for", "ma", "is", "che", "on"];
const ENDINGS: [&str; 20] = ["js", "dll", "txt", "json", "png", "html", "xml", "rs", "py", "jpg", "exe", "pdf", "log", "md", "docx", "mp4", "zip", "mp3", "xlsx", "pptx"];
/// Exactly one file has this in its name.
const ONCE: &str = "quillfeather";
/// 1 January 2026.
const WHEN: u32 = 1_767_225_600;

/// The made-up drive: `count` things, one in eight a folder.
struct Made {
    folders: Vec<String>,
    words: Vec<String>,
    r: Random,
    at: usize,
    count: usize,
}

impl Made {
    fn new(count: usize, seed: u64) -> Self {
        let mut r = Random(seed);
        let mut words: Vec<String> = COMMON.iter().map(|w| w.to_string()).collect();
        words.extend((0..20_000).map(|_| (0..2 + r.under(3)).map(|_| PARTS[r.under(PARTS.len())]).collect::<String>()));
        let mut folders: Vec<String> = ["Users", r"Users\me", r"Users\me\Documents", r"Users\me\Downloads", r"Users\me\Pictures", r"Users\me\code", r"Users\me\AppData", "Windows", "Program Files", "Games"].map(str::to_string).to_vec();
        for n in folders.len()..(count / 8).max(16) {
            // Half of them near the top, as folders are.
            let to = if r.under(2) == 0 { r.under(folders.len().min(2000)) } else { r.under(folders.len()) };
            let path = format!("{}\\{} {n}", folders[to], words[r.often(words.len())]);
            folders.push(path);
        }
        Self { folders, words, r, at: 0, count }
    }
}

impl Iterator for Made {
    type Item = (String, bool, u32);

    fn next(&mut self) -> Option<Self::Item> {
        let n = self.at;
        if n == self.count {
            return None;
        }
        self.at += 1;
        let time = WHEN - self.r.under(100_000_000) as u32;
        if let Some(f) = self.folders.get(n) {
            return Some((f.clone(), true, time));
        }
        let to = self.r.under(self.folders.len());
        let (a, b) = (self.r.often(self.words.len()), self.r.often(self.words.len()));
        let (a, b, e) = (&self.words[a], &self.words[b], ENDINGS[self.r.often(ENDINGS.len())]);
        let name = match self.r.under(4) {
            _ if n == self.count / 2 => format!("{ONCE}.txt"),
            0 => format!("{a}-{n}.{e}"),
            1 => format!("{a} {b} {}.{e}", 1990 + n % 40),
            2 => format!("{a}_{b}_{n}.{e}"),
            _ => format!("{a}{n}.{e}"),
        };
        Some((format!("{}\\{name}", self.folders[to]), false, time))
    }
}

/// How what is found can be told to be right.
#[derive(Clone, Copy, PartialEq)]
enum Right {
    /// Every word is in the path, and as many are found as there are, up to the most that are asked for.
    Words,
    /// It was typed wrong: this is what was meant, and it is found.
    Meant(&'static str),
    /// Nothing is found.
    Nothing,
}

/// What is asked: the kind of question, and what is typed.
const ASKED: [(&str, &str, Right); 30] = [
    ("one letter", "e", Right::Words),
    ("one letter", "r", Right::Words),
    ("two letters", "in", Right::Words),
    ("two letters", "re", Right::Words),
    ("three letters", "rep", Right::Words),
    ("three letters", "con", Right::Words),
    ("common word", "index", Right::Words),
    ("common word", "report", Right::Words),
    ("common word", "config", Right::Words),
    ("common word", "readme", Right::Words),
    ("less common word", "invoice", Right::Words),
    ("less common word", "wallpaper", Right::Words),
    ("less common word", "screenshot", Right::Words),
    ("rare word", ONCE, Right::Words),
    ("rare word", "quillf", Right::Words),
    ("ending", ".dll", Right::Words),
    ("ending", ".json", Right::Words),
    ("ending", "*.xlsx", Right::Words),
    ("whole name", "quillfeather.txt", Right::Words),
    ("several words", "final report", Right::Words),
    ("several words", "report 2024", Right::Words),
    ("several words", "holiday photo", Right::Words),
    ("several words", "meeting notes", Right::Words),
    ("several words", "main config", Right::Words),
    ("mistake", "quilfeather", Right::Meant(ONCE)),
    ("mistake", "quillfaether", Right::Meant(ONCE)),
    ("mistake", "screenhsot", Right::Meant("screenshot")),
    ("nothing", "zqxjvwkq", Right::Nothing),
    ("nothing", "zzzyyyxxxwww", Right::Nothing),
    ("nothing", "report zqxjvwkq", Right::Nothing),
];

const MOST: usize = 50;

struct Out(std::fs::File);

impl Out {
    /// One line: the names and the values, which are numbers, true or false, or words without a quote in them.
    fn line(&mut self, all: &[(&str, String)]) {
        let mut l = String::from("{");
        for (i, (name, value)) in all.iter().enumerate() {
            let plain = value.parse::<f64>().is_ok_and(f64::is_finite) || value == "true" || value == "false";
            let _ = write!(l, "{}\"{name}\":{}", if i == 0 { "" } else { "," }, if plain { value.clone() } else { format!("{value:?}") });
        }
        writeln!(self.0, "{l}}}").unwrap();
    }
}

fn ms(t: Instant) -> String {
    format!("{:.4}", t.elapsed().as_secs_f64() * 1000.0)
}

fn text(s: &str) -> String {
    s.to_string()
}

/// The names in an index, and how many of them are folders. The top of a drive is not counted.
fn counts(index: &Index) -> (usize, usize) {
    index.0.iter().map(|d| (d.base.times().len(), d.base.folders().len().saturating_sub(2))).fold((0, 0), |a, b| (a.0 + b.0, a.1 + b.1))
}

/// Asks everything, in another order each round. The first round is told apart: what it reads was not read before.
fn asks(out: &mut Out, drive: &str, index: &mut Index, rounds: usize, seed: u64) -> Vec<(usize, Vec<Hit>)> {
    let mut r = Random(seed);
    let mut found = Vec::new();
    for round in 0..rounds {
        let mut order: Vec<usize> = (0..ASKED.len()).collect();
        for i in (1..order.len()).rev() {
            order.swap(i, r.under(i + 1));
        }
        for (turn, q) in order.into_iter().enumerate() {
            let (kind, words, _) = ASKED[q];
            let t = Instant::now();
            index.refresh();
            let fresh = ms(t);
            let t = Instant::now();
            let hits = index.find(&Ask { words, under: None, hidden: true, most: MOST, quiet: false, live: None });
            let took = ms(t);
            out.line(&[("kind", text("run")), ("bench", text("search")), ("drive", text(drive)), ("asked", text(words)), ("sort", text(kind)), ("round", (round + 1).to_string()), ("turn", (turn + 1).to_string()), ("first", (round == 0).to_string()), ("refresh_ms", fresh), ("ms", took), ("hits", hits.len().to_string()), ("ok", text("true"))]);
            if round == 0 {
                found.push((q, hits));
            }
        }
    }
    found
}

/// Looks at every name of the made-up drive, one after the other, and says what is wrong with what the index found.
fn wrong(found: &[(usize, Vec<Hit>)], count: usize, seed: u64) -> Vec<String> {
    let asked: Vec<Vec<String>> = ASKED.iter().map(|a| a.1.split([' ', '*']).filter(|w| !w.is_empty()).map(str::to_lowercase).collect()).collect();
    let mut named = vec![0usize; ASKED.len()];
    let mut there: HashMap<String, bool> = found.iter().flat_map(|f| &f.1).map(|h| (h.path[3..].to_lowercase(), false)).collect();
    for (path, _, _) in Made::new(count, seed) {
        let low = path.to_lowercase();
        let name = low.rsplit('\\').next().unwrap();
        for (n, words) in named.iter_mut().zip(&asked) {
            *n += usize::from(words.iter().all(|w| name.contains(w.as_str())));
        }
        if let Some(t) = there.get_mut(&low) {
            *t = true;
        }
    }
    let mut out = Vec::new();
    for (q, hits) in found {
        let (_, words, right) = ASKED[*q];
        let paths: Vec<String> = hits.iter().map(|h| h.path[3..].to_lowercase()).collect();
        if let Some(p) = paths.iter().find(|p| !there[*p]) {
            out.push(format!("{words}: {p} is not on the drive"));
        }
        let why = match right {
            Right::Words if !paths.iter().all(|p| asked[*q].iter().all(|w| p.contains(w.as_str()))) => "something without the words",
            Right::Words if paths.len() < named[*q].min(MOST) => "fewer than there are",
            Right::Words if paths.is_empty() => "nothing, and so it tells nothing",
            Right::Meant(m) if !paths.iter().any(|p| p.contains(m)) => "not what was meant",
            Right::Nothing if !paths.is_empty() => "something where nothing is",
            _ => continue,
        };
        out.push(format!("{words}: {why} ({} found, {} have it in their name)", paths.len(), named[*q]));
    }
    out
}

fn drive_letter() -> char {
    std::env::temp_dir().to_string_lossy().chars().next().unwrap()
}

#[test]
#[ignore = "a measurement: dev/benchmark.ps1"]
fn names() {
    let to = std::env::var_os("SEEK_OUT").expect("SEEK_OUT names the file for the results");
    let mut out = Out(std::fs::File::options().create(true).append(true).open(to).unwrap());
    let (seed, rounds, count) = (number("SEEK_SEED", 7) as u64, number("SEEK_ROUNDS", 21), number("SEEK_COUNT", 2_400_000));
    match std::env::var("SEEK_MEASURE").as_deref() {
        Ok("made") => {
            let file = std::env::temp_dir().join(format!("meniscus-seek-{}.names", std::process::id()));
            // Written by the way it is written for a real drive; only the names do not come from one.
            let t = Instant::now();
            drop(made_up(Made::new(count, seed), drive_letter(), r"Users\me", &file).expect("a file of names"));
            println!("the made-up drive is written after {} ms, with making up its names", ms(t));
            let mut index = None;
            for n in 0..11 {
                drop(index.take());
                let t = Instant::now();
                index = made_again(drive_letter(), &file);
                assert!(index.is_some());
                out.line(&[("kind", text("run")), ("bench", text("search-open")), ("drive", text("made")), ("round", (n + 1).to_string()), ("first", (n == 0).to_string()), ("ms", ms(t)), ("ok", text("true"))]);
            }
            let mut index = index.unwrap();
            let (all, folders) = counts(&index);
            out.line(&[("kind", text("index")), ("drive", text("made")), ("names", all.to_string()), ("folders", folders.to_string()), ("files", (all - folders).to_string()), ("bytes", std::fs::metadata(&file).unwrap().len().to_string()), ("seed", seed.to_string()), ("questions", ASKED.len().to_string())]);
            assert_eq!(all, count, "the index has lost or invented names");
            let found = asks(&mut out, "made", &mut index, rounds, seed);
            drop(index);
            std::fs::remove_file(file).unwrap();
            let bad = wrong(&found, count, seed);
            out.line(&[("kind", text("check")), ("bench", text("search")), ("drive", text("made")), ("ok", bad.is_empty().to_string()), ("wrong", bad.len().to_string())]);
            assert!(bad.is_empty(), "{bad:#?}");
        }
        Ok("build") => {
            // Each round as if there were none yet: all folders of all drives are read.
            let t = Instant::now();
            build(true);
            let took = ms(t);
            let there = Index::open();
            out.line(&[("kind", text("run")), ("bench", text("search-build")), ("drive", text("real")), ("round", number("SEEK_ROUND", 1).to_string()), ("ms", took), ("ok", there.is_some().to_string())]);
            assert!(there.is_some(), "no index of the drives: no NTFS drive, or another one is being written right now");
        }
        Ok("real") => {
            let t = Instant::now();
            let mut index = Index::open().expect("an index: `build` first");
            let took = ms(t);
            out.line(&[("kind", text("run")), ("bench", text("search-open")), ("drive", text("real")), ("round", text("1")), ("first", text("true")), ("ms", took), ("ok", text("true"))]);
            let (all, folders) = counts(&index);
            let bytes: u64 = place().and_then(|p| std::fs::read_dir(p).ok()).into_iter().flatten().flatten().filter_map(|e| e.metadata().ok()).map(|m| m.len()).sum();
            out.line(&[("kind", text("index")), ("drive", text("real")), ("names", all.to_string()), ("folders", folders.to_string()), ("files", (all - folders).to_string()), ("bytes", bytes.to_string()), ("drives", index.0.len().to_string()), ("questions", ASKED.len().to_string())]);
            asks(&mut out, "real", &mut index, rounds, seed);
        }
        other => panic!("SEEK_MEASURE is made, build or real, not {other:?}"),
    }
}

/// The measurement on a small drive: what it asks is answered, and rightly.
#[test]
fn a_small_drive_is_answered_rightly() {
    let file = std::env::temp_dir().join(format!("seek-measured-{}.names", std::process::id()));
    let out = file.with_extension("jsonl");
    let mut index = made_up(Made::new(200_000, 7), drive_letter(), r"Users\me", &file).unwrap();
    assert_eq!(counts(&index), (200_000, 25_000));
    let found = asks(&mut Out(std::fs::File::create(&out).unwrap()), "made", &mut index, 2, 7);
    assert_eq!(std::fs::read_to_string(&out).unwrap().lines().count(), 2 * ASKED.len());
    drop(index);
    for f in [file, out] {
        std::fs::remove_file(f).unwrap();
    }
    assert_eq!(wrong(&found, 200_000, 7), Vec::<String>::new());
    // And one that is not on the drive, or one too few, is seen.
    let mut bad = found.clone();
    bad[0].1[0].path.push('x');
    assert!(!wrong(&bad, 200_000, 7).is_empty());
    let mut few = found;
    few.iter_mut().find(|f| ASKED[f.0].1 == "e").unwrap().1.pop();
    assert_eq!(wrong(&few, 200_000, 7).len(), 1);
}

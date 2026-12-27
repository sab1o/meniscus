//! Copying, packing and unpacking measured next to what Windows has, for `dev/benchmark.ps1`. How it is done, and why,
//! stands in `benchmarks/methodology`.
//!
//! `suite` makes the files, the same ones every time, and starts each run as a process of its own (`one_run`, or Windows'
//! program), so that its processor time and its memory are its own. What came out is read back and compared byte for byte,
//! by its SHA-256, after the clock has stopped. Each run is one line of JSON in the file that MENISCUS_OUT names, the ones
//! that went wrong too.
//!
//! `MENISCUS_OUT=runs.jsonl MENISCUS_SUITE=copy cargo test -p meniscus -- --ignored --exact measure::suite`

use crate::copier::put;
use crate::files::zip;
use crate::fileops::Way;
use crate::update::seal;
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::ffi::OsString;
use std::fs::{self, File};
use std::io::{BufWriter, Read, Write};
use std::os::windows::io::AsRawHandle;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{FILETIME, HANDLE};
use windows::Win32::System::ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS};
use windows::Win32::System::Threading::GetProcessTimes;

fn var(name: &str) -> Option<String> {
    std::env::var(name).ok().filter(|v| !v.is_empty())
}

fn number(name: &str, usual: usize) -> usize {
    var(name).map_or(usual, |v| v.parse().unwrap_or_else(|_| panic!("{name} is no number: {v}")))
}

fn ms(t: Duration) -> f64 {
    (t.as_secs_f64() * 1e6).round() / 1000.0
}

// ---- the files

/// SplitMix64: the same numbers for the same seed, on every PC.
pub struct Random(u64);

impl Random {
    pub fn new(seed: u64) -> Self {
        Self(seed)
    }

    pub fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    pub fn under(&mut self, n: u64) -> u64 {
        self.next() % n
    }
}

/// What a file holds.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Kind {
    /// Numbered lines, as a log or an export: about two thirds of it after packing.
    Lines,
    /// Sentences of made-up words, some of them much more often than others, as people write.
    Prose,
    /// Rows of a table.
    Table,
    /// Nothing that could be made smaller.
    Noise,
}

/// Words of two to four syllables. The first ones are used most.
fn words(r: &mut Random) -> Vec<String> {
    const PARTS: [&str; 32] = [
        "ka", "lo", "mi", "ter", "an", "sol", "ve", "ri", "do", "pen", "la", "gu", "sta", "en", "bro", "ci", "ta", "ul", "ne", "for", "ma", "is", "che", "on", "wi", "ra", "del", "po", "eth", "su", "ing", "ex",
    ];
    (0..6000).map(|_| (0..2 + r.under(3)).map(|_| PARTS[r.under(32) as usize]).collect()).collect()
}

struct Maker {
    r: Random,
    words: Vec<String>,
}

impl Maker {
    fn new(seed: u64) -> Self {
        let mut r = Random::new(seed);
        let words = words(&mut r);
        Self { r, words }
    }

    /// A little more than `n` bytes at most is made at a time, and cut to `n`.
    fn fill(&mut self, kind: Kind, n: usize, out: &mut Vec<u8>) {
        out.clear();
        while out.len() < n {
            match kind {
                Kind::Lines => {
                    let a = self.r.next();
                    let _ = writeln!(out, "line {} of {}", a >> 40, a & 63);
                }
                Kind::Prose => {
                    for i in 0..6 + self.r.under(12) {
                        // Squared twice: the first words come up again and again.
                        let u = self.r.under(1 << 20) as f64 / f64::from(1 << 20);
                        let w = &self.words[(u.powi(4) * self.words.len() as f64) as usize];
                        out.extend_from_slice(if i == 0 { b"" } else { b" " });
                        out.extend_from_slice(w.as_bytes());
                    }
                    out.extend_from_slice(if self.r.under(5) == 0 { b".\r\n\r\n" } else { b". " });
                }
                Kind::Table => {
                    let (a, b, c) = (self.r.next(), self.r.under(6000) as usize, self.r.under(100_000));
                    let _ = write!(out, "{},{},2026-{:02}-{:02},{}.{:02}\r\n", a % 10_000_000, self.words[b], 1 + (a >> 32) % 12, 1 + (a >> 40) % 28, c / 100, c % 100);
                }
                Kind::Noise => out.extend_from_slice(&self.r.next().to_le_bytes()),
            }
        }
        out.truncate(n);
    }

    fn write(&mut self, at: &Path, kind: Kind, size: u64) {
        fs::create_dir_all(at.parent().unwrap()).unwrap();
        let mut f = BufWriter::new(File::create(at).unwrap());
        let (mut left, mut part) = (size as usize, Vec::new());
        while left > 0 {
            let n = left.min(1 << 20);
            self.fill(kind, n, &mut part);
            f.write_all(&part).unwrap();
            left -= n;
        }
        f.into_inner().unwrap().sync_all().unwrap();
    }
}

/// One file to be made: its name below the top, what is in it, how large it is.
type Made = (String, Kind, u64);

const KB: u64 = 1 << 10;
const MB: u64 = 1 << 20;

/// `small`: a hundredth of it, to try the measurement itself.
fn workload(name: &str, small: bool) -> Vec<Made> {
    let n = |usual: u64| if small { (usual / 100).max(2) } else { usual };
    let large = |usual: u64| if small { MB } else { usual };
    match name {
        "small-5000" => (0..n(5000)).map(|i| (format!("{}\\file {i}.txt", i / 100), Kind::Lines, 32 * KB)).collect(),
        "small-10000" => (0..n(10_000)).map(|i| (format!("{}\\file {i}.txt", i / 100), Kind::Lines, 4 * KB)).collect(),
        // 2,000 of many sizes: 20 of 4 MB, 180 of 300 KB, the rest of 1 to 15 KB.
        "mixed" => (0..n(2000))
            .map(|i| {
                let size = match i % 100 {
                    0 => 4 * MB,
                    1..10 => 300 * KB,
                    _ => 1000 + i * 7,
                };
                (format!("{}\\file {i}.txt", i / 40), Kind::Lines, size)
            })
            .collect(),
        // 50 chains of 20 folders, two files in each.
        "deep" => (0..n(50))
            .flat_map(|c| (1..=20).flat_map(move |d| (0..2).map(move |i| (format!("chain {c}\\{}file {i}.txt", (1..=d).map(|x| format!("d{x}\\")).collect::<String>()), Kind::Lines, 8 * KB))))
            .collect(),
        "one-large" => vec![("large.bin".into(), Kind::Noise, large(1 << 30))],
        "several-large" => (0..8).map(|i| (format!("large {i}.bin"), Kind::Noise, large(256 * MB))).collect(),
        "text" => (0..n(200)).map(|i| (format!("{}\\chapter {i}.txt", i / 20), Kind::Prose, 512 * KB)).collect(),
        // What a folder of documents holds: text, tables, and files that are packed already, as .docx, .pdf and .jpg are.
        "documents" => (0..n(1000))
            .map(|i| {
                let (end, kind, size) = match i % 10 {
                    0..3 => ("txt", Kind::Prose, 6 * KB + i * 40),
                    3..5 => ("csv", Kind::Table, 60 * KB + i * 100),
                    5..7 => ("docx", Kind::Noise, 40 * KB + i * 60),
                    7 | 8 => ("pdf", Kind::Noise, 180 * KB + i * 200),
                    _ => ("jpg", Kind::Noise, 700 * KB + i * 300),
                };
                (format!("{}\\document {i}.{end}", i / 50), kind, size)
            })
            .collect(),
        // Cannot be made smaller, and its name does not say so.
        "random" => (0..if small { 2 } else { 32 }).map(|i| (format!("random {i}.bin"), Kind::Noise, if small { MB } else { 4 * MB })).collect(),
        // Cannot be made smaller, and its name says so.
        "packed" => (0..if small { 3 } else { 48 }).map(|i| (format!("{i}.{}", ["jpg", "mp4", "zip"][i as usize % 3]), Kind::Noise, if small { MB } else { 3 * MB })).collect(),
        "few-large" => (0..3).map(|i| (format!("export {i}.txt"), Kind::Lines, large(256 * MB))).collect(),
        other => panic!("no such workload: {other}"),
    }
}

const COPY: [&str; 6] = ["small-5000", "small-10000", "mixed", "deep", "one-large", "several-large"];
const PACK: [&str; 7] = ["small-5000", "text", "documents", "source", "random", "packed", "few-large"];

/// Every file below `top` with its size and its SHA-256, and every folder, by its path below `top`.
type Tree = BTreeMap<String, Option<(u64, [u8; 32])>>;

fn tree(top: &Path) -> std::io::Result<Tree> {
    let (mut files, mut all) = (Vec::new(), Tree::new());
    let mut dirs = vec![top.to_path_buf()];
    while let Some(d) = dirs.pop() {
        for e in fs::read_dir(d)? {
            let e = e?;
            let name = e.path().strip_prefix(top).unwrap().to_string_lossy().into_owned();
            if e.file_type()?.is_dir() {
                dirs.push(e.path());
                all.insert(name, None);
            } else {
                files.push((name, e.path()));
            }
        }
    }
    let each = files.len().div_ceil(8).max(1);
    let parts: Vec<std::io::Result<Vec<_>>> = std::thread::scope(|s| {
        let all: Vec<_> = files
            .chunks(each)
            .map(|part| {
                s.spawn(move || {
                    part.iter()
                        .map(|(name, at)| {
                            let (sum, n) = seal::sha256(File::open(at)?, u64::MAX).ok_or_else(|| std::io::Error::other(format!("not read: {name}")))?;
                            Ok((name.clone(), Some((n, sum))))
                        })
                        .collect()
                })
            })
            .collect();
        all.into_iter().map(|t| t.join().unwrap()).collect()
    });
    for p in parts {
        all.extend(p?);
    }
    Ok(all)
}

/// The first few things that are not as they should be, or nothing.
fn unlike(want: &Tree, got: &Tree) -> Option<String> {
    let mut wrong: Vec<String> = Vec::new();
    for (name, w) in want {
        match got.get(name) {
            None => wrong.push(format!("missing: {name}")),
            Some(g) if g != w => wrong.push(format!("not the same: {name}")),
            _ => {}
        }
    }
    wrong.extend(got.keys().filter(|n| !want.contains_key(*n)).map(|n| format!("too much: {n}")));
    (!wrong.is_empty()).then(|| format!("{} wrong, first {}", wrong.len(), wrong[..wrong.len().min(3)].join("; ")))
}

fn hex(sum: &[u8]) -> String {
    sum.iter().map(|b| format!("{b:02x}")).collect()
}

/// One sum for a whole tree: over the names, sizes and sums of all that is in it.
fn digest(t: &Tree) -> String {
    let all: String = t.iter().map(|(name, f)| f.map_or(format!("{name}\\\n"), |(n, sum)| format!("{name}|{n}|{}\n", hex(&sum)))).collect();
    hex(&seal::sha256(all.as_bytes(), u64::MAX).unwrap().0)
}

struct Files {
    name: String,
    at: PathBuf,
    want: Tree,
    files: usize,
    bytes: u64,
}

/// Makes the files of a workload in `into`, reads them once, and says what they are. What is read once is in Windows'
/// file cache: every way finds it there.
fn make(name: &str, into: &Path, seed: u64, small: bool) -> Files {
    let at = into.join(name);
    if name == "source" {
        sources(&at, small);
    } else {
        let mut m = Maker::new(seed);
        for (file, kind, size) in workload(name, small) {
            m.write(&at.join(file), kind, size);
        }
    }
    let want = tree(&at).unwrap();
    let (files, bytes) = want.values().flatten().fold((0, 0), |a, f| (a.0 + 1, a.1 + f.0));
    Files { name: name.into(), at, want, files, bytes }
}

/// The Rust files of this program, eight times over: real source code that everybody can get.
fn sources(at: &Path, small: bool) {
    let from = var("MENISCUS_SOURCE").map_or_else(|| Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap().to_path_buf(), PathBuf::from);
    let mut all = Vec::new();
    let mut dirs = vec![from.clone()];
    while let Some(d) = dirs.pop() {
        for e in fs::read_dir(d).unwrap().flatten() {
            if e.file_type().unwrap().is_dir() {
                dirs.push(e.path());
            } else if e.path().extension().is_some_and(|x| x == "rs") {
                all.push(e.path());
            }
        }
    }
    all.sort();
    for n in 0..if small { 1 } else { 8 } {
        for f in &all {
            let to = at.join(format!("{n}")).join(f.strip_prefix(&from).unwrap());
            fs::create_dir_all(to.parent().unwrap()).unwrap();
            fs::copy(f, to).unwrap();
        }
    }
}

// ---- one run

/// How a run went. `ms` is the time of the work alone where it could be told apart, `whole` from start to end of its process.
struct Ran {
    ms: f64,
    whole: f64,
    cpu: f64,
    peak: usize,
    commit: usize,
    code: Option<i32>,
}

fn system(program: &str) -> PathBuf {
    PathBuf::from(var("SystemRoot").unwrap_or_else(|| r"C:\Windows".into())).join("System32").join(program)
}

/// Starts it, waits, and asks Windows what it used. `told`: it writes the milliseconds of its own work as `ms=`.
fn run(mut c: Command, told: bool, fine: impl Fn(Option<i32>) -> bool) -> Result<Ran, String> {
    let start = Instant::now();
    let child = c.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().map_err(|e| e.to_string())?;
    // Kept open beyond the end of the process, or there would be nobody left to ask.
    let held = std::os::windows::io::AsHandle::as_handle(&child).try_clone_to_owned().map_err(|e| e.to_string())?;
    let Output { status, stdout, stderr } = child.wait_with_output().map_err(|e| e.to_string())?;
    let whole = ms(start.elapsed());
    let (mut made, mut ended, mut kernel, mut user) = Default::default();
    let mut m = PROCESS_MEMORY_COUNTERS::default();
    let h = HANDLE(held.as_raw_handle());
    // SAFETY: a process that is held, and structures of their size.
    unsafe {
        GetProcessTimes(h, &mut made, &mut ended, &mut kernel, &mut user).map_err(|e| e.to_string())?;
        GetProcessMemoryInfo(h, &mut m, size_of_val(&m) as u32).map_err(|e| e.to_string())?;
    }
    let long = |t: FILETIME| (u64::from(t.dwHighDateTime) << 32 | u64::from(t.dwLowDateTime)) as f64 / 10_000.0;
    let said = String::from_utf8_lossy(&stdout);
    if !fine(status.code()) {
        let why: String = String::from_utf8_lossy(&stderr).chars().chain(said.chars()).take(300).collect();
        return Err(format!("ended with {:?}: {}", status.code(), why.trim()));
    }
    let own = said.lines().find_map(|l| l.split("ms=").nth(1)?.trim().parse().ok());
    if told && own.is_none() {
        return Err("did not say how long it took".into());
    }
    Ok(Ran { ms: if told { own.unwrap() } else { whole }, whole, cpu: long(kernel) + long(user), peak: m.PeakWorkingSetSize, commit: m.PeakPagefileUsage, code: status.code() })
}

/// This program again, for one piece of work.
fn own(what: &str, from: &Path, to: &Path) -> Command {
    let mut c = Command::new(std::env::current_exe().unwrap());
    c.args(["--ignored", "--exact", "--nocapture", "measure::one_run"]).env("MENISCUS_RUN", what).env("MENISCUS_FROM", from).env("MENISCUS_INTO", to);
    c
}

fn powershell(words: &str) -> Command {
    let mut c = Command::new(system(r"WindowsPowerShell\v1.0\powershell.exe"));
    // The part of PowerShell that packs is loaded before the clock starts.
    let all = format!("$ErrorActionPreference='Stop'; $ProgressPreference='SilentlyContinue'; Import-Module Microsoft.PowerShell.Archive; $t=[Diagnostics.Stopwatch]::StartNew(); {words}; 'ms='+$t.Elapsed.TotalMilliseconds.ToString([Globalization.CultureInfo]::InvariantCulture)");
    c.args(["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-Command", &all]);
    c
}

fn quoted(p: &Path) -> String {
    format!("'{}'", p.to_string_lossy().replace('\'', "''"))
}

/// What a run of its own does. Only the work is between the two looks at the clock.
#[test]
#[ignore = "a part of `suite`, which starts it"]
fn one_run() {
    use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx};
    use windows::Win32::UI::Shell::{FOF_NOCONFIRMATION, IShellItem, SHCreateItemFromParsingName};
    let (Some(what), Some(from), Some(to)) = (var("MENISCUS_RUN"), var("MENISCUS_FROM"), var("MENISCUS_INTO")) else { return };
    let (from, to) = (PathBuf::from(from), PathBuf::from(to));
    // SAFETY: COM of the test's thread.
    let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
    let name = |p: &Path| p.to_string_lossy().into_owned();
    let shell = |from: &Path| {
        let item = |p: &Path| -> IShellItem {
            // SAFETY: a shell item of this thread.
            unsafe { SHCreateItemFromParsingName(&windows_core::HSTRING::from(p), None).unwrap() }
        };
        let op = crate::fileops::Operation::new(FOF_NOCONFIRMATION).unwrap();
        // SAFETY: as above.
        unsafe { op.op.CopyItem(&item(from), &item(&to), None, None).unwrap() };
        op.perform().1.unwrap();
    };
    let start = Instant::now();
    match what.as_str() {
        "copy" => {
            let done = put(&[name(&from)], &name(&to), false, Way::Both, false, None);
            assert!(done.wrong.is_empty(), "{:?}", done.wrong);
        }
        "copy-shell" => shell(&from),
        // It says itself where it put the archive: next to the folder.
        "pack" => {
            let made = zip::pack(&[name(&from)]).unwrap();
            println!("ms={}", ms(start.elapsed()));
            fs::rename(made, to).unwrap();
            return;
        }
        "unpack" => zip::into(&from, &to).unwrap(),
        // Windows' own reading of a ZIP as a folder, without any window.
        "unpack-shell" => {
            let inside = var("MENISCUS_INSIDE").expect("the folder in the ZIP");
            shell(&from.join(inside));
        }
        other => panic!("no such work: {other}"),
    }
    println!("ms={}", ms(start.elapsed()));
}

/// The ways of each kind of work. The names are the ones in the results.
fn ways(suite: &str) -> &'static [&'static str] {
    match suite {
        "copy" => &["meniscus", "windows-shell", "robocopy-mt16"],
        // The first three as each of them is by itself. The others at the lightest level that they have, which is the one of ours.
        "pack" => &["meniscus", "tar", "compress-archive", "tar-level1", "compress-archive-fastest", "7-zip", "7-zip-fastest"],
        "unpack" => &["meniscus", "meniscus-marked", "tar", "expand-archive", "windows-zip-folder", "7-zip"],
        other => panic!("no such suite: {other}"),
    }
}

/// It takes part where somebody has installed it.
fn seven() -> Option<PathBuf> {
    std::env::var_os("ProgramFiles").map(|p| PathBuf::from(p).join("7-Zip").join("7z.exe")).filter(|p| p.exists())
}

fn command(way: &str, suite: &str, from: &Path, to: &Path) -> (Command, bool) {
    let tar = |args: &[OsString]| {
        let mut c = Command::new(system("tar.exe"));
        c.args(args);
        (c, false)
    };
    let (top, name) = (from.parent().unwrap().as_os_str().to_owned(), from.file_name().unwrap().to_owned());
    let to_os = to.as_os_str().to_owned();
    let seven = |args: &[OsString]| {
        let mut c = Command::new(seven().unwrap());
        // Nothing written to the screen, and nothing asked.
        c.args(args).args(["-bso0", "-bsp0", "-y"]);
        (c, false)
    };
    match (suite, way) {
        ("pack", "7-zip") => seven(&["a".into(), "-tzip".into(), to_os, from.as_os_str().to_owned()]),
        ("pack", "7-zip-fastest") => seven(&["a".into(), "-tzip".into(), "-mx=1".into(), to_os, from.as_os_str().to_owned()]),
        ("unpack", "7-zip") => {
            let mut out = OsString::from("-o");
            out.push(to_os);
            seven(&["x".into(), from.as_os_str().to_owned(), out])
        }
        ("copy", "meniscus") => (own("copy", from, to), true),
        ("copy", "windows-shell") => (own("copy-shell", from, to), true),
        ("copy", _) => {
            let mut c = Command::new(system("robocopy.exe"));
            c.arg(from).arg(to.join(name)).args(["/E", "/MT:16", "/R:0", "/W:0", "/NFL", "/NDL", "/NJH", "/NJS", "/NP"]);
            (c, false)
        }
        ("pack", "meniscus") => (own("pack", from, to), true),
        ("pack", "tar") => tar(&["-a".into(), "-cf".into(), to_os, "-C".into(), top, name]),
        ("pack", "tar-level1") => tar(&["--options".into(), "zip:compression-level=1".into(), "-a".into(), "-cf".into(), to_os, "-C".into(), top, name]),
        ("pack", "compress-archive") => (powershell(&format!("Compress-Archive -LiteralPath {} -DestinationPath {}", quoted(from), quoted(to))), true),
        ("pack", _) => (powershell(&format!("Compress-Archive -CompressionLevel Fastest -LiteralPath {} -DestinationPath {}", quoted(from), quoted(to))), true),
        ("unpack", "tar") => tar(&["-xf".into(), from.as_os_str().to_owned(), "-C".into(), to_os]),
        ("unpack", "expand-archive") => (powershell(&format!("Expand-Archive -LiteralPath {} -DestinationPath {}", quoted(from), quoted(to))), true),
        ("unpack", "windows-zip-folder") => (own("unpack-shell", from, to), true),
        ("unpack", _) => (own("unpack", from, to), true),
        _ => unreachable!(),
    }
}

/// robocopy says with 0 to 7 what it did, and with 8 and more that something went wrong. All others end with 0.
fn went_well(way: &str, code: Option<i32>) -> bool {
    if way.starts_with("robocopy") { code.is_some_and(|c| (0..8).contains(&c)) } else { code == Some(0) }
}

// ---- all runs

struct Suite {
    out: File,
    top: PathBuf,
    /// Where the copies and the unpacked files go: next to the source, or on another drive.
    to: PathBuf,
    place: &'static str,
    trials: usize,
    warmups: usize,
    seed: u64,
    rest: Duration,
    bad: usize,
}

impl Suite {
    fn line(&mut self, v: &Value) {
        writeln!(self.out, "{v}").unwrap();
        self.out.flush().unwrap();
    }

    fn made(&mut self, suite: &str, f: &Files) {
        let folders = f.want.len() - f.files;
        self.line(&json!({"kind": "files", "bench": suite, "workload": f.name, "files": f.files, "folders": folders, "bytes": f.bytes, "seed": self.seed, "sha256": digest(&f.want)}));
        println!("{suite} {}: {} files, {folders} folders, {} bytes", f.name, f.files, f.bytes);
    }

    /// Every way in turn, each round starting with another one. `check` looks at what came out, and says how large it is.
    fn rounds(&mut self, suite: &str, f: &Files, from: &Path, check: &dyn Fn(&Path) -> Result<u64, String>, before: &dyn Fn(&str)) {
        let ways: Vec<&str> = match var("MENISCUS_WAYS") {
            Some(only) => ways(suite).iter().copied().filter(|w| only.split(',').any(|o| o == *w)).collect(),
            None => ways(suite).to_vec(),
        };
        let ways: Vec<&str> = ways.into_iter().filter(|w| !w.starts_with("7-zip") || seven().is_some()).collect();
        for round in 0..self.warmups + self.trials {
            for turn in 0..ways.len() {
                let way = ways[(round + turn) % ways.len()];
                // A name of its own each time: nothing is written over anything.
                let to = self.to.join(format!("{suite}-{round}-{way}{}", if suite == "pack" { ".zip" } else { "" }));
                if suite != "pack" {
                    fs::create_dir_all(&to).unwrap();
                }
                before(way);
                std::thread::sleep(self.rest);
                let (mut c, told) = command(way, suite, from, &to);
                if way == "windows-zip-folder" {
                    c.env("MENISCUS_INSIDE", &f.name);
                }
                let ran = run(c, told, |code| went_well(way, code));
                let size = ran.as_ref().map_err(String::clone).and_then(|_| check(&to));
                let mut l = json!({
                    "kind": "run", "bench": suite, "workload": f.name, "way": way, "place": self.place, "round": round + 1, "turn": turn + 1,
                    "warmup": round < self.warmups, "ok": size.is_ok(),
                });
                match &ran {
                    Ok(r) => {
                        l["ms"] = json!(r.ms);
                        l["process_ms"] = json!(r.whole);
                        l["cpu_ms"] = json!(r.cpu);
                        l["peak_working_set"] = json!(r.peak);
                        l["peak_commit"] = json!(r.commit);
                        l["exit"] = json!(r.code);
                    }
                    Err(_) => l["ms"] = Value::Null,
                }
                match &size {
                    Ok(n) => l["out_bytes"] = json!(n),
                    // Without the folder it happened in: that one has the user's name in it.
                    Err(why) => {
                        let clean = [&self.to, &self.top].iter().fold(why.clone(), |w, p| w.replace(&*p.to_string_lossy(), "."));
                        l["error"] = json!(clean);
                        self.bad += 1;
                    }
                }
                self.line(&l);
                println!("  {}{way}: {}", if round < self.warmups { "(warm-up) " } else { "" }, size.map_or_else(|e| format!("WRONG: {e}"), |n| format!("{:.0} ms, {n} bytes, checked", ran.unwrap().ms)));
                let gone = if to.is_dir() { fs::remove_dir_all(&to) } else { fs::remove_file(&to) };
                if let Err(e) = gone.or_else(|e| if to.exists() { Err(e) } else { Ok(()) }) {
                    println!("  not taken away: {e}");
                }
            }
        }
    }

    fn copy(&mut self, f: &Files) {
        self.made("copy", f);
        let (want, name) = (&f.want, f.name.clone());
        self.rounds("copy", f, &f.at, &|to| same(want, &to.join(&name)), &|_| {});
    }

    /// An archive is right when another program than the one that made it takes the same files out of it:
    /// Windows' tar for ours, ours for all others.
    fn pack(&mut self, f: &Files) {
        self.made("pack", f);
        let (want, name, out) = (&f.want, f.name.clone(), self.top.join("looked at"));
        let check = |zip: &Path| {
            let size = fs::metadata(zip).map_err(|e| e.to_string())?.len();
            fs::create_dir_all(&out).map_err(|e| e.to_string())?;
            let ours = zip.to_string_lossy().ends_with("-meniscus.zip");
            let read = if ours {
                let end = Command::new(system("tar.exe")).arg("-xf").arg(zip).arg("-C").arg(&out).output().map_err(|e| e.to_string())?;
                if end.status.success() { Ok(()) } else { Err(format!("tar cannot read it: {}", String::from_utf8_lossy(&end.stderr))) }
            } else {
                zip::into(zip, &out).map_err(|e| format!("not read: {e}"))
            };
            let all = read.and_then(|()| same(want, &out.join(&name)));
            let _ = fs::remove_dir_all(&out);
            all.map(|_| size)
        };
        self.rounds("pack", f, &f.at, &check, &|_| {});
    }

    /// One archive for all ways, made by Windows' tar, so that none reads its own.
    fn unpack(&mut self, f: &Files) {
        self.made("unpack", f);
        let zip = self.top.join("to unpack.zip");
        let end = Command::new(system("tar.exe")).arg("-a").arg("-cf").arg(&zip).arg("-C").arg(f.at.parent().unwrap()).arg(&f.name).status().unwrap();
        assert!(end.success(), "the archive to unpack was not made");
        let mut sum = Vec::new();
        File::open(&zip).unwrap().read_to_end(&mut sum).unwrap();
        self.line(&json!({"kind": "archive", "bench": "unpack", "workload": f.name, "bytes": sum.len(), "made_by": "tar"}));
        drop(sum);
        let mut mark = zip.clone().into_os_string();
        mark.push(":Zone.Identifier");
        let before = |way: &str| {
            // As a downloaded one is marked: then every file that comes out has to be marked too.
            if way == "meniscus-marked" { fs::write(&mark, "[ZoneTransfer]\r\nZoneId=3\r\n").unwrap() } else { drop(fs::remove_file(&mark)) }
        };
        let (want, name) = (&f.want, f.name.clone());
        let check = |to: &Path| {
            let size = same(want, &to.join(&name))?;
            let bare = |n: &&String| fs::metadata(format!("{}:Zone.Identifier", to.join(&name).join(n).display())).is_err();
            match want.iter().filter(|f| f.1.is_some()).map(|f| f.0).find(bare) {
                Some(n) if to.to_string_lossy().ends_with("-marked") => Err(format!("not marked as downloaded: {n}")),
                _ => Ok(size),
            }
        };
        self.rounds("unpack", f, &zip, &check, &before);
        fs::remove_file(zip).unwrap();
    }
}

fn same(want: &Tree, at: &Path) -> Result<u64, String> {
    let got = tree(at).map_err(|e| format!("not read back: {e}"))?;
    match unlike(want, &got) {
        Some(why) => Err(why),
        None => Ok(got.values().flatten().map(|f| f.0).sum()),
    }
}

/// Ours, with everything that `suite` made in it. Gone at the end, also when something went wrong.
struct Ours(Vec<PathBuf>);

impl Drop for Ours {
    fn drop(&mut self) {
        for p in &self.0 {
            let _ = fs::remove_dir_all(p);
        }
    }
}

#[test]
#[ignore = "a measurement, for minutes: dev/benchmark.ps1"]
fn suite() {
    let Some(out) = var("MENISCUS_OUT") else { panic!("MENISCUS_OUT names the file for the results") };
    let which = var("MENISCUS_SUITE").expect("MENISCUS_SUITE: copy, pack or unpack");
    let small = var("MENISCUS_SMALL").is_some();
    let own = format!("meniscus-measure-{}", std::process::id());
    let top = std::env::temp_dir().join(&own);
    let other = var("MENISCUS_OTHER_DRIVE").map(|d| PathBuf::from(d).join(&own));
    fs::create_dir_all(&top).unwrap();
    let to = other.clone().unwrap_or_else(|| top.join("to"));
    let _gone = Ours([Some(top.clone()), other.clone()].into_iter().flatten().collect());
    fs::create_dir_all(&to).unwrap();
    let mut s = Suite {
        out: File::options().create(true).append(true).open(out).unwrap(),
        top: top.clone(),
        to,
        place: if other.is_some() { "other-drive" } else { "same-drive" },
        trials: number("MENISCUS_TRIALS", 5),
        warmups: number("MENISCUS_WARMUPS", 1),
        seed: number("MENISCUS_SEED", 7) as u64,
        rest: Duration::from_millis(number("MENISCUS_REST", 1000) as u64),
        bad: 0,
    };
    let usual: &[&str] = if which == "copy" { &COPY } else { &PACK };
    let all = var("MENISCUS_WORKLOADS").map_or_else(|| usual.iter().map(|s| s.to_string()).collect(), |v| v.split(',').map(str::to_string).collect::<Vec<_>>());
    for name in all {
        let f = make(&name, &top.join("from"), s.seed, small);
        match which.as_str() {
            "copy" => s.copy(&f),
            "pack" => s.pack(&f),
            _ => s.unpack(&f),
        }
        fs::remove_dir_all(&f.at).unwrap();
    }
    assert_eq!(s.bad, 0, "runs that went wrong: they are in the results as wrong, and count in no median");
}

// ---- that the measurement itself is right

#[test]
fn the_same_seed_makes_the_same_files() {
    let top = std::env::temp_dir().join(format!("meniscus-measured-{}", std::process::id()));
    let _gone = Ours(vec![top.clone()]);
    for name in ["small-5000", "mixed", "deep", "documents", "text", "packed"] {
        let (a, b) = (make(name, &top.join("a"), 7, true), make(name, &top.join("b"), 7, true));
        assert!(a.files > 1 && a.bytes > 0, "{name}");
        assert_eq!(digest(&a.want), digest(&b.want), "{name}");
        assert_ne!(digest(&a.want), digest(&make(name, &top.join("c"), 8, true).want), "{name}");
    }
}

#[test]
fn the_files_are_as_many_and_as_large_as_told() {
    let told = |name: &str| workload(name, false).iter().fold((0, 0), |a, f| (a.0 + 1, a.1 + f.2));
    assert_eq!(told("small-5000"), (5000, 163_840_000));
    assert_eq!(told("small-10000"), (10_000, 40_960_000));
    assert_eq!(told("deep"), (2000, 16_384_000));
    assert_eq!(told("one-large"), (1, 1 << 30));
    assert_eq!(told("several-large"), (8, 2 << 30));
    assert_eq!(told("few-large"), (3, 768 * MB));
    assert_eq!(told("mixed").0, 2000);
}

/// A copy with a byte that differs, a file too few or one too many counts as wrong, whatever its size and number.
#[test]
fn a_wrong_copy_is_seen() {
    let top = std::env::temp_dir().join(format!("meniscus-wrong-{}", std::process::id()));
    let _gone = Ours(vec![top.clone()]);
    let f = make("deep", &top.join("from"), 7, true);
    let to = top.join("to");
    fs::create_dir_all(&to).unwrap();
    let done = put(&[f.at.to_string_lossy().into_owned()], &to.to_string_lossy(), false, Way::Both, false, None);
    assert!(done.wrong.is_empty());
    let at = to.join("deep");
    assert_eq!(same(&f.want, &at), Ok(f.bytes));
    let one = at.join(r"chain 0\d1\file 0.txt");
    let whole = fs::read(&one).unwrap();
    let mut bad = whole.clone();
    bad[100] ^= 1;
    fs::write(&one, bad).unwrap();
    assert!(same(&f.want, &at).unwrap_err().starts_with("1 wrong, first not the same"));
    fs::write(&one, whole).unwrap();
    fs::write(at.join("more"), "").unwrap();
    assert!(same(&f.want, &at).unwrap_err().contains("too much: more"));
    fs::remove_file(at.join("more")).unwrap();
    fs::remove_file(&one).unwrap();
    fs::create_dir(at.join("empty")).unwrap();
    assert!(same(&f.want, &at).unwrap_err().starts_with("2 wrong"));
}

#[test]
fn what_a_program_ends_with_is_understood() {
    for fine in 0..8 {
        assert!(went_well("robocopy-mt16", Some(fine)));
    }
    assert!(!went_well("robocopy-mt16", Some(8)) && !went_well("robocopy-mt16", Some(16)) && !went_well("robocopy-mt16", None));
    assert!(went_well("tar", Some(0)) && !went_well("tar", Some(1)));
}

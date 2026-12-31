//! How long     find.set_apps(apps.iter().enumerate().map(|(i, a)| (a.clone(), format!("app{i}")))); key takes, over a drive, apps and picks that are made up:
//! `MENISCUS_BENCH=<folder> cargo test -p desk -- --ignored --nocapture keys`.

use super::*;
use crate::config::Config;
use crate::counted;
use windows::Win32::System::ProcessStatus::*;
use windows::Win32::System::Threading::GetCurrentProcess;

const WORDS: [&str; 40] = [
    "report", "invoice", "photo", "final", "exam", "notes", "draft", "budget", "holiday", "project", "setup", "config", "index", "main", "readme", "data", "image", "video", "music", "backup", "letter", "resume", "ticket", "receipt", "scan",
    "quarterly", "meeting", "plan", "summary", "chapter", "lecture", "assignment", "lab", "results", "export", "cache", "build", "module", "mth228", "screenshot",
];
const ENDINGS: [&str; 16] = ["txt", "pdf", "docx", "jpg", "png", "mp4", "zip", "rs", "js", "json", "dll", "log", "xlsx", "pptx", "mp3", "exe"];

struct Random(u64);

impl Random {
    fn under(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % n as u64) as usize
    }
    fn word(&mut self) -> &'static str {
        WORDS[self.under(WORDS.len())]
    }
}

const NOW: u32 = 1_800_000_000;

/// About a million things: the user's own folders, and many more of programs.
fn drive() -> Vec<(String, bool, u32)> {
    let mut r = Random(0x9e37_79b9_7f4a_7c15);
    let mut all = Vec::with_capacity(1_050_000);
    let mut folders: Vec<String> = Vec::new();
    for top in ["Users", r"Users\me", r"Users\me\Desktop", r"Users\me\Documents", r"Users\me\Downloads", r"Users\me\Pictures", r"Users\me\Videos", r"Users\me\AppData", r"Users\me\code", "Windows", "Program Files", "games"] {
        all.push((top.to_string(), true, NOW - 1000));
        if top != "Users" {
            folders.push(top.to_string());
        }
    }
    let own = folders.len();
    for n in 0..30_000 {
        let at = if n < 200 { r.under(own) } else { r.under(folders.len()) };
        let kind = match r.under(40) {
            0 => "node_modules".to_string(),
            1 => "target".to_string(),
            _ => format!("{} {n}", r.word()),
        };
        let path = format!("{}\\{kind}", folders[at]);
        all.push((path.clone(), true, NOW - r.under(30_000_000) as u32));
        folders.push(path);
    }
    let mut n = 0;
    while all.len() < 1_000_000 {
        let at = &folders[r.under(folders.len())];
        for _ in 0..r.under(64) {
            let (a, b, e) = (r.word(), r.word(), ENDINGS[r.under(ENDINGS.len())]);
            let name = match r.under(4) {
                0 => format!("{a}-{n}.{e}"),
                1 => format!("{a} {b} {}.{e}", 2000 + n % 30),
                2 => format!("{a}_{b}_{n}.{e}"),
                _ => format!("{}{n}.{e}", &a[..3]),
            };
            n += 1;
            all.push((format!("{at}\\{name}"), false, NOW - r.under(60_000_000) as u32));
        }
    }
    all
}

fn apps() -> Vec<String> {
    let mut r = Random(77);
    let firm = ["Visual", "Studio", "Code", "Power", "Note", "Paint", "Media", "Photo", "Game", "Cloud", "Music", "Task", "File", "Web", "Mail", "Disk", "Voice", "Key"];
    let mut all = ["Spotify", "Calculator", "Settings", "Discord", "Visual Studio Code", "File Explorer", "Windows Terminal", "Notepad", "Paint", "Steam"].map(str::to_string).to_vec();
    while all.len() < 300 {
        let name = format!("{} {}{}", firm[r.under(firm.len())], firm[r.under(firm.len())].to_lowercase(), if r.under(3) == 0 { format!(" {}", r.under(9)) } else { String::new() });
        all.push(name);
    }
    all
}

/// learned.txt as full as it gets.
fn picks() -> String {
    let mut r = Random(5);
    (0..300).map(|n| format!("2.00\t{}\t{}{}\ta:app{n}\n", NOW / 86_400, r.word(), n % 7)).collect()
}

fn memory() -> (usize, usize) {
    let mut m = PROCESS_MEMORY_COUNTERS_EX::default();
    // SAFETY: a structure of its size.
    let _ = unsafe { GetProcessMemoryInfo(GetCurrentProcess(), (&raw mut m).cast(), size_of_val(&m) as u32) };
    (m.WorkingSetSize >> 20, m.PrivateUsage >> 20)
}

fn ms(since: Instant) -> f64 {
    since.elapsed().as_secs_f64() * 1000.0
}

fn middle_and_worst(mut all: Vec<f64>) -> String {
    all.sort_by(f64::total_cmp);
    format!("{:7.3} {:7.3}", all[all.len() / 2], all[all.len() - 1])
}

struct Took {
    window: f64,
    asked: usize,
    files: f64,
    icons: f64,
}

struct Bench {
    find: Find,
    config: Config,
    asked: Asked,
    /// Real files of each ending, for their icons.
    real: PathBuf,
}

impl Bench {
    /// What one key costs: the window thread, then the files, then their icons.
    fn key(&mut self, q: &str) -> Took {
        let before = counted::asked();
        let t = Instant::now();
        std::hint::black_box(typed(&mut self.find, q, &self.config));
        let window = ms(t);
        let asked = counted::asked() - before;
        let t = Instant::now();
        let paths = if q.trim().chars().count() > 1 { files(q.trim()) } else { Vec::new() };
        let files = ms(t);
        let like: Vec<String> = paths.iter().map(|p| self.like(p)).collect();
        let t = Instant::now();
        let kinds: Vec<String> = like.iter().map(|p| kind(p)).collect();
        self.asked.fetch(&kinds, &like);
        std::hint::black_box(self.asked.have(&kinds));
        Took { window, asked, files, icons: ms(t) }
    }

    fn like(&self, path: &str) -> String {
        let ending = Path::new(path).extension().unwrap_or_default().to_string_lossy().into_owned();
        let file = self.real.join(format!("a.{ending}"));
        if !file.exists() {
            let _ = std::fs::write(&file, "x");
        }
        file.to_string_lossy().into_owned()
    }
}

fn line(name: &str, all: &[Took]) {
    let part = |f: fn(&Took) -> f64| middle_and_worst(all.iter().map(f).collect());
    let asked = all.iter().map(|t| t.asked).sum::<usize>() / all.len();
    println!("{name:14} window {} ms | files {} ms | icons {} ms | {asked} allocations", part(|t| t.window), part(|t| t.files), part(|t| t.icons));
}

#[test]
#[ignore = "a measurement"]
fn keys() {
    // SAFETY: COM of this thread.
    let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
    let at = PathBuf::from(std::env::var_os("MENISCUS_BENCH").expect("a scratch folder in MENISCUS_BENCH"));
    let real = at.join("kinds");
    std::fs::create_dir_all(&real).unwrap();
    let letter = at.to_string_lossy().chars().next().unwrap();
    let file = at.join("made.names");
    let t = Instant::now();
    let all = drive();
    let count = all.len();
    let index = seek::made_up(all.into_iter(), letter, r"Users\me", &file).unwrap();
    println!("{count} names, written in {:.1} s, {} MB", t.elapsed().as_secs_f64(), std::fs::metadata(&file).unwrap().len() >> 20);
    programs();
    PAGES.get_or_init(pages);
    println!("{} pages of settings", PAGES.get().map_or(0, Vec::len));
    crate::learned::made(&picks());
    drop(index);
    let none = memory();

    let t = Instant::now();
    crate::names::put(seek::made_again(letter, &file).unwrap());
    files("report");
    println!("first question after a rest: {:.1} ms", ms(t));
    let apps = apps();
    let mut find = Find::default();
    set_apps(&mut find, &apps);
    let mut b = Bench { find, config: Config::default(), asked: Asked::default(), real };

    for (name, q) in [("1 letter", "r"), ("2 letters", "re"), ("3 letters", "rep"), ("a word", "report"), ("two words", "invoice report"), ("a typo", "reprot"), ("app typo", "spotfy"), ("kind and time", "pdf last week"), ("nothing", "zqxjvw")] {
        let all: Vec<Took> = (0..9).map(|_| b.key(q)).collect();
        line(name, &all);
    }
    let whole = "quarterly report 2024";
    let on = (1..=whole.len()).chain((1..whole.len()).rev());
    let all: Vec<Took> = on.map(|n| b.key(&whole[..n])).collect();
    line("on and back", &all);
    println!("memory MB (working set, private): before {none:?}, while searching {:?}", memory());
    crate::names::rest();
    println!("after the rest {:?}", memory());
    let _ = std::fs::remove_dir_all(at.join("kinds"));
    let _ = std::fs::remove_file(file);
}

// ---- what differs from one way of searching to another

fn set_apps(find: &mut Find, apps: &[String]) {
    find.set_apps(apps.iter().enumerate().map(|(i, a)| (a.clone(), format!("app{i}"))));
}

/// All that the window thread does for a key: the rows, and the apps as the launcher orders them.
fn typed(find: &mut Find, query: &str, c: &Config) -> (usize, usize) {
    find.ask(query, c);
    (find.rows.len(), find.matched.len())
}

fn files(q: &str) -> Vec<String> {
    indexed(q, None, super::MOST).unwrap_or_default().into_iter().map(|h| h.path).collect()
}

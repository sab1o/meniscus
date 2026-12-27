use super::*;
use std::time::Instant;

fn ask(words: &str, most: usize) -> Ask<'_> {
    Ask { words, under: None, hidden: true, most, quiet: false, live: None }
}

#[test]
fn names_fit_as_they_are_typed() {
    let fit = |q: &str, name: &str| {
        let w = Words::new(q, Clock::now()).unwrap();
        let low = fold(name);
        w.meets(low.as_bytes(), About { dir: false, time: 0, folder: 0 }).then(|| w.fit(low.as_bytes()))
    };
    assert_eq!(fit("rapport", "Rapport.docx"), Some(0));
    assert_eq!(fit("rap", "Rapport final.docx"), Some(1));
    assert_eq!(fit("FINAL", "Rapport final.docx"), Some(2));
    assert_eq!(fit("final", "unfinalized.md"), Some(3));
    assert_eq!(fit("docx rapport", "Rapport final.docx"), Some(4));
    assert_eq!(fit("*.docx", "Rapport final.docx"), Some(4));
    assert_eq!(fit("ete", "Été 2026.jpg"), Some(1));
    assert_eq!(fit("budget", "notes.txt"), None);
    assert!(Words::new("  ", Clock::now()).is_none());
}

/// A drive of its own in a folder: written, changed, found.
#[test]
fn what_changes_is_found() {
    let top = std::env::temp_dir().join(format!("seek-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&top);
    for d in ["one/inner", "two", ".hidden"] {
        std::fs::create_dir_all(top.join(d)).unwrap();
    }
    for f in ["one/Plan Ä.txt", "one/inner/deep plan.txt", "two/plan.md", "two/other.md", ".hidden/plan.cfg"] {
        std::fs::write(top.join(f), "x").unwrap();
    }
    let real = std::fs::canonicalize(&top).unwrap().to_string_lossy().strip_prefix(r"\\?\").unwrap().to_string();
    let mut disk = Disk::open(real.chars().next().unwrap()).unwrap();
    // As if the drive began here.
    let whole = disk.root;
    disk.root = disk.number(&real).unwrap();
    let mark = disk.now().unwrap().0;
    let new = disk.walk(vec![disk.root], 2, &|_| false);
    let file = top.with_extension("names");
    base::write(&disk, mark, &new, None, "", &file).unwrap();
    assert_ne!(whole, disk.root);
    let mut d = Drive { mark, disk, base: Base::open(&file).unwrap(), new: HashMap::new(), at: HashMap::new(), lost: false };
    let find = |d: &Drive, q: &str| {
        let mut all: Vec<String> = d.find(&Words::new(q, Clock::now()).unwrap(), &ask(q, 50)).into_iter().map(|h| h.1.path[3..].to_string()).collect();
        all.sort();
        all
    };
    assert_eq!(find(&d, "plan"), [r".hidden\plan.cfg", r"one\Plan Ä.txt", r"one\inner\deep plan.txt", r"two\plan.md"]);
    assert_eq!(find(&d, "plan txt"), [r"one\Plan Ä.txt", r"one\inner\deep plan.txt"]);
    assert_eq!(d.find(&Words::new("plan", Clock::now()).unwrap(), &ask("plan", 1))[0].1.path, r"C:\two\plan.md".replace('C', &real[..1]));

    // A new one, one gone, one renamed, a folder moved with all in it, a new folder.
    std::fs::write(top.join("two/new plan.txt"), "x").unwrap();
    std::fs::remove_file(top.join("two/plan.md")).unwrap();
    std::fs::rename(top.join("one/Plan Ä.txt"), top.join("one/idea.txt")).unwrap();
    std::fs::rename(top.join("one/inner"), top.join("two/moved")).unwrap();
    std::fs::create_dir_all(top.join("three/four")).unwrap();
    std::fs::write(top.join("three/four/plan b.txt"), "x").unwrap();
    d.refresh();
    assert!(!d.lost);
    let after = [r".hidden\plan.cfg", r"three\four\plan b.txt", r"two\moved\deep plan.txt", r"two\new plan.txt"];
    assert_eq!(find(&d, "plan"), after);
    assert_eq!(find(&d, "idea"), [r"one\idea.txt"]);

    // The same from a file written anew with only that read again.
    let again = top.with_extension("again.names");
    base::write(&d.disk, d.mark, &d.new, Some(&d.base), "", &again).unwrap();
    let base = Base::open(&again).unwrap();
    let e = Drive { mark: d.mark, disk: d.disk_again(), base, new: HashMap::new(), at: HashMap::new(), lost: false };
    assert_eq!(find(&e, "plan"), after);

    // Where nothing changed it is the same to the last byte, and nothing that was needed on the way stays.
    let same = top.with_extension("same.names");
    base::write(&e.disk, e.mark, &HashMap::new(), Some(&e.base), "", &same).unwrap();
    assert!(std::fs::read(&again).unwrap() == std::fs::read(&same).unwrap());
    let ours = top.file_name().unwrap().to_string_lossy().into_owned() + ".";
    let left = std::fs::read_dir(top.parent().unwrap()).unwrap().flatten().filter(|f| f.file_name().to_string_lossy().starts_with(&ours)).count();
    assert_eq!(left, 3);
    drop((d, e));
    for f in [file, again, same] {
        std::fs::remove_file(f).unwrap();
    }
    std::fs::remove_dir_all(top).unwrap();
}

impl Drive {
    fn disk_again(&self) -> Disk {
        let mut d = Disk::open(self.disk.letter).unwrap();
        d.root = self.disk.root;
        d
    }
}

/// The real drives: `cargo test -p seek -- --ignored --nocapture whole`.
#[test]
#[ignore = "reads the names of whole drives, and keeps them"]
fn whole() {
    let t = Instant::now();
    build(std::env::var_os("SEEK_WHOLE").is_some());
    println!("written in {:?}", t.elapsed());
}

#[test]
#[ignore = "a measurement on the real drives"]
fn speed() {
    let t = Instant::now();
    let mut index = Index::open().unwrap();
    println!("open {:?}, {} folders read again, {} names", t.elapsed(), index.0.iter().map(|d| d.new.len()).sum::<usize>(), index.0.iter().map(|d| d.base.times().len()).sum::<usize>());
    let mut all = Vec::new();
    for round in 0..4 {
        for q in ["readme", "report", "notepad", "invoice", "e", "dll", "settings.json", "zqxjv", "photo", "config", "index", "main.rs", "setup", "log", "wallpaper"] {
            let t = Instant::now();
            index.refresh();
            let a = t.elapsed();
            let hits = index.find(&ask(q, 50));
            let b = t.elapsed();
            all.push(b.as_secs_f64() * 1000.0);
            if round == 0 || round == 3 {
                println!("{round} {q}: up to date {a:.1?}, found {b:.1?}, {} {:?}", hits.len(), hits.first().map(|h| h.path.rsplit('.').next().unwrap_or("").len()));
            }
        }
    }
    all.sort_by(f64::total_cmp);
    println!("median {:.1}, 95 % {:.1}, worst {:.1} ms", all[all.len() / 2], all[all.len() * 95 / 100], all[all.len() - 1]);
}

/// A made-up drive: words, folders, kinds, times, mistakes, and what belongs to programs.
#[test]
fn more_than_letters_is_found() {
    let now = Clock::now().now;
    let (day, old) = (now - 60, now - 400 * 86_400);
    let all = [
        ("Users", true, old), (r"Users\me", true, old), (r"Users\me\Downloads", true, old), (r"Users\me\Documents", true, old), (r"Users\me\Documents\MTH228", true, old),
        (r"Users\me\Downloads\holiday.mp4", false, old), (r"Users\me\Documents\holiday.mp4", false, old), (r"Users\me\Downloads\invoice 2024.pdf", false, day),
        (r"Users\me\Documents\MTH228\final exam.docx", false, old), (r"Users\me\Documents\today.txt", false, old), (r"Users\me\Documents\new.txt", false, day),
        (r"Users\me\Documents\calculator.txt", false, old), ("Windows", true, old), (r"Windows\calculator.dll", false, old), (r"Windows\unique_tool.exe", false, old),
    ];
    let file = std::env::temp_dir().join(format!("seek-made-{}.names", std::process::id()));
    let letter = std::env::temp_dir().to_string_lossy().chars().next().unwrap();
    let index = made_up(all.into_iter().map(|(p, d, t)| (p.to_string(), d, t)), letter, r"Users\me", &file).unwrap();
    let find = |q: &str| index.find(&Ask { quiet: true, ..ask(q, 6) }).into_iter().map(|h| h.path.rsplit('\\').next().unwrap().to_string()).collect::<Vec<_>>();
    assert_eq!(find("videos in downloads"), ["holiday.mp4"]);
    assert_eq!(find("mth228 final exam"), ["final exam.docx"]);
    assert_eq!(find("invoice 2024 pdf"), ["invoice 2024.pdf"]);
    assert_eq!(find("pdf today"), ["invoice 2024.pdf"]);
    assert_eq!(find("today")[0], "today.txt");
    assert!(find("today").contains(&"new.txt".into()));
    assert_eq!(find("invocie"), ["invoice 2024.pdf"]);
    assert_eq!(find("calcualtor"), ["calculator.txt"]);
    // What belongs to programs only by its whole name, and last.
    assert_eq!(find("calculator"), ["calculator.txt", "calculator.dll"]);
    assert_eq!(find("unique_tool"), ["unique_tool.exe"]);
    assert_eq!(find("calculator.dll"), ["calculator.dll"]);
    assert!(find("uniq").is_empty() && find("zzzz").is_empty());
    assert_eq!(find("big files").len(), 6);
    // A question that is old is given up.
    let now = AtomicU64::new(2);
    assert!(index.find(&Ask { live: Some((&now, 1)), ..ask("today", 6) }).is_empty());
    drop(index);
    std::fs::remove_file(file).unwrap();
}

/// A name with several pieces of a mistyped word in it takes one place, not that of others too.
#[test]
fn many_names_close_to_a_mistake_are_all_told() {
    let file = std::env::temp_dir().join(format!("seek-close-{}.names", std::process::id()));
    let all = (0..6000).map(|n| (format!("screenshot {n}.png"), false, 1_767_225_600 + n));
    let index = made_up(all, std::env::temp_dir().to_string_lossy().chars().next().unwrap(), "", &file).unwrap();
    let hits = index.find(&ask("screenshoot", 400));
    drop(index);
    std::fs::remove_file(file).unwrap();
    // The newest, each once.
    assert_eq!(hits.iter().map(|h| h.time - 1_767_225_600).collect::<Vec<_>>(), (5600..6000).rev().collect::<Vec<_>>());
}

#[test]
#[ignore = "a measurement on the real drives: the best of 25 of each, the slowest that are typed"]
fn slowest() {
    let index = Index::open().unwrap();
    let mut all = Vec::new();
    for q in ["readme", "report", "notepad", "invoice", "e", "dll", "settings.json", "zqxjv", "photo", "config", "index", "main.rs", "wallpaper", "final report", "exam pdf"] {
        let (mut best, mut n) = (f64::MAX, 0);
        for _ in 0..25 {
            let t = Instant::now();
            n = index.find(&ask(q, 50)).len();
            best = best.min(t.elapsed().as_secs_f64() * 1000.0);
        }
        println!("{q:14} {best:6.1} ms  {n}");
        all.push(best);
    }
    all.sort_by(f64::total_cmp);
    println!("median {:.1}, worst {:.1} ms", all[7], all[14]);
}

fn found_on(name: &str, all: &[(&str, bool, u32)], asked: &[(&str, usize, &str)]) {
    let file = std::env::temp_dir().join(format!("seek-{name}-{}.names", std::process::id()));
    let mut index = made_up(all.iter().map(|a| (a.0.to_string(), a.1, a.2)), 'C', r"Users\me", &file).unwrap();
    for (words, most, path) in asked {
        let hits = index.find(&ask(words, *most));
        assert_eq!(hits.first().map(|h| h.path.as_str()), Some(*path), "{words}");
    }
    index.0.clear();
    std::fs::remove_file(file).unwrap();
}

/// Folders beside one another are looked through in one, and the first of them may belong to a program.
#[test]
fn a_folder_after_a_hidden_one_is_looked_in() {
    let all = [
        ("Users", true, 1),
        (r"Users\me", true, 1),
        (r"Users\me\an", true, 1),
        (r"Users\me\an\tan", true, 1),
        (r"Users\me\an\.x", true, 1),
        (r"Users\me\an\work", true, 1),
        (r"Users\me\an\tan\roci old.txt", false, 5),
        (r"Users\me\an\work\broci new.txt", false, 9),
    ];
    found_on("beside", &all, &[("an roci", 1, r"C:\Users\me\an\work\broci new.txt")]);
}

#[test]
fn a_mistake_is_found_in_the_folder_that_was_named() {
    let all = [
        ("Users", true, 1),
        (r"Users\me", true, 1),
        (r"Users\me\Downloads", true, 1),
        (r"Users\me\Other", true, 1),
        (r"Users\me\Downloads\quillfeather.txt", false, 5),
        (r"Users\me\Other\quillfeather.txt", false, 9),
    ];
    found_on("named", &all, &[("quilfeather in downloads", 5, r"C:\Users\me\Downloads\quillfeather.txt")]);
}

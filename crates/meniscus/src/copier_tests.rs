use super::*;
use std::io::Write;
use std::os::windows::process::CommandExt;
use std::time::{Duration, Instant};

#[test]
fn extra_parallelism_is_for_independent_small_writes_on_ssds() {
    let file = One { from: "a".into(), to: "b".into(), size: 4096, replace: false, rename: false, copied: false };
    let mut plan = Plan { files: vec![file; 1024], ..Plan::default() };
    let dir = (PathBuf::new(), PathBuf::new(), FileTimes::new());
    plan.dirs.push(dir.clone());
    assert_eq!(plan.parallelism(8), 8);
    plan.dirs.resize(32, dir.clone());
    assert_eq!(plan.parallelism(2), 2);
    assert_eq!(plan.parallelism(8), 12);
    plan.files[0].size = 1 << 30;
    assert_eq!(plan.parallelism(8), 8);
    plan.files.truncate(0);
    plan.dirs.resize(128, dir);
    assert_eq!(plan.parallelism(8), 16);
    assert_eq!(plan.parallelism(2), 2);
}

/// The list of a folder has an old date for one in it that something was just written to.
#[test]
fn a_folder_that_was_just_written_to_keeps_its_date() {
    let t = Temp::new("dates");
    for i in 0..20 {
        fs::create_dir_all(t.at(&format!("from/all/{i}"))).unwrap();
    }
    std::thread::sleep(Duration::from_millis(60));
    for i in 0..20 {
        t.write(&format!("from/all/{i}/new.txt"), "new");
    }
    assert!(put(&[s(&t.at("from/all"))], &s(&t.at("to")), false, Way::Both, false, None).wrong.is_empty());
    let date = |p: String| fs::metadata(t.at(&p)).unwrap().modified().unwrap();
    for i in 0..20 {
        assert_eq!(date(format!("to/all/{i}")), date(format!("from/all/{i}")), "{i}");
    }
}

/// A folder of the test's own in the temp folder, gone when the test is through.
struct Temp(PathBuf);

impl Temp {
    fn new(name: &str) -> Self {
        let d = std::env::temp_dir().join(format!("meniscus-copy-{name}-{}", std::process::id()));
        fs::create_dir_all(d.join("from")).unwrap();
        fs::create_dir_all(d.join("to")).unwrap();
        Self(d)
    }

    fn at(&self, p: &str) -> PathBuf {
        self.0.join(p.replace('/', "\\"))
    }

    fn write(&self, p: &str, words: &str) -> String {
        let at = self.at(p);
        fs::create_dir_all(at.parent().unwrap()).unwrap();
        fs::write(&at, words).unwrap();
        s(&at)
    }

    fn read(&self, p: &str) -> String {
        fs::read_to_string(self.at(p)).unwrap_or_else(|e| e.to_string())
    }

    /// Every name in the folder, to see that nothing is left over.
    fn names(&self, p: &str) -> Vec<String> {
        let mut all: Vec<String> = fs::read_dir(self.at(p)).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
        all.sort();
        all
    }

    fn put(&self, files: &[String], cut: bool, way: Way) -> Done {
        put(files, &s(&self.at("to")), cut, way, false, None)
    }

    /// As between two drives.
    fn moves(&self, files: &[String], way: Way) -> Done {
        put(files, &s(&self.at("to")), true, way, true, None)
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn s(p: &Path) -> String {
    p.to_string_lossy().into_owned()
}

fn fine(d: Done) -> Done {
    assert!(d.wrong.is_empty(), "{:?}", d.wrong);
    d
}

#[test]
fn a_tree_is_copied_with_streams_times_and_empty_files() {
    let t = Temp::new("tree");
    let a = t.write("from/tree/a.txt", "words");
    t.write("from/tree/in/nothing.txt", "");
    fs::create_dir_all(t.at("from/tree/empty")).unwrap();
    fs::write(format!("{a}:extra"), "beside").unwrap();
    let old = std::time::SystemTime::UNIX_EPOCH + Duration::from_secs(1_500_000_000);
    File::options().write(true).open(&a).unwrap().set_modified(old).unwrap();
    assert!(takes(&[s(&t.at("from/tree"))], &s(&t.at("to")), false));
    let done = fine(t.put(&[s(&t.at("from/tree"))], false, Way::Both));
    assert!(done.moved.is_empty());
    assert_eq!(t.read("to/tree/a.txt"), "words");
    assert_eq!(fs::read_to_string(t.at("to/tree/a.txt:extra")).unwrap(), "beside");
    assert_eq!(fs::metadata(t.at("to/tree/a.txt")).unwrap().modified().unwrap(), old);
    assert_eq!(t.read("to/tree/in/nothing.txt"), "");
    assert!(t.at("to/tree/empty").is_dir() && t.at("from/tree/a.txt").exists());
}

#[test]
fn keep_both_skip_and_beside_itself() {
    let t = Temp::new("both");
    let a = t.write("from/a.txt", "new");
    let b = t.write("from/other/a.txt", "other");
    t.write("to/a.txt", "old");
    fine(t.put(&[a.clone()], false, Way::Skip));
    assert_eq!(t.names("to"), ["a.txt"]);
    // Two of one name never write over each other, whatever was said.
    fine(t.put(&[a.clone(), b.clone()], false, Way::Both));
    assert_eq!((t.read("to/a.txt"), t.read("to/a (2).txt"), t.read("to/a (3).txt")), ("old".into(), "new".into(), "other".into()));
    fs::remove_file(t.at("to/a.txt")).unwrap();
    fine(t.put(&[a.clone(), b], false, Way::Replace));
    assert_eq!(t.read("to/a.txt"), "new");
    fine(put(&[a.clone()], &s(&t.at("from")), false, Way::Replace, false, None));
    assert_eq!(t.read("from/a (2).txt"), "new");
    fine(put(&[a], &s(&t.at("from")), true, Way::Replace, false, None));
    assert_eq!(t.read("from/a.txt"), "new");
}

#[test]
fn replace_writes_over_only_what_was_allowed() {
    let t = Temp::new("replace");
    let a = t.write("from/a.txt", "new");
    t.write("to/a.txt", "old");
    fine(t.put(&[a.clone()], false, Way::Replace));
    assert_eq!(t.read("to/a.txt"), "new");
    assert_eq!(t.names("to"), ["a.txt"]);
    // A folder where a file would come stays as it is.
    let f = t.write("from/x", "file");
    t.write("to/x/keep", "kept");
    assert_eq!(t.put(&[f], false, Way::Replace).wrong.len(), 1);
    assert_eq!(t.read("to/x/keep"), "kept");
}

#[test]
fn a_read_only_target_is_kept() {
    let t = Temp::new("readonly");
    let a = t.write("from/a.txt", "new");
    let old = t.write("to/a.txt", "old");
    read_only(Path::new(&old), true);
    for cut in [false, true] {
        let done = t.put(&[a.clone()], cut, Way::Replace);
        assert!(done.wrong[0].contains("not allowed"), "{:?}", done.wrong);
        assert_eq!((t.read("to/a.txt"), t.read("from/a.txt")), ("old".into(), "new".into()));
    }
    read_only(Path::new(&old), false);
    // A read-only source moves, and stays read-only.
    fs::remove_file(&old).unwrap();
    read_only(Path::new(&a), true);
    fine(t.moves(&[a.clone()], Way::Both));
    assert!(!Path::new(&a).exists() && fs::metadata(&old).unwrap().permissions().readonly());
    read_only(Path::new(&old), false);
}

#[test]
fn a_locked_source_is_said_and_can_be_tried_again() {
    let t = Temp::new("locked");
    let held = t.write("from/d/held.txt", "held");
    t.write("from/d/free.txt", "free");
    let lock = File::options().read(true).share_mode(0).open(&held).unwrap();
    let done = t.moves(&[s(&t.at("from/d"))], Way::Both);
    assert!(done.wrong.len() == 1 && done.wrong[0].contains("in use"), "{:?}", done.wrong);
    // The rest went on; what did not is where it was.
    assert_eq!(t.read("to/d/free.txt"), "free");
    assert!(!t.at("from/d/free.txt").exists() && t.at("from/d/held.txt").exists() && done.moved.is_empty());
    drop(lock);
    let again = done.again.unwrap().run(None, 1);
    assert!(again.wrong.is_empty() && !t.at("from/d").exists());
    assert_eq!(t.read("to/d/held.txt"), "held");
    assert_eq!(again.moved, [(s(&t.at("from/d")), s(&t.at("to/d")))]);
}

#[test]
fn a_move_renames_on_one_drive_and_copies_between_two() {
    for apart in [false, true] {
        let t = Temp::new(if apart { "apart" } else { "same" });
        t.write("from/d/in/a", "a");
        t.write("from/d/b", "b");
        t.write("to/d/b", "old");
        t.write("to/d/c", "c");
        // Into a folder that is there, then one that is not.
        let done = fine(put(&[s(&t.at("from/d"))], &s(&t.at("to")), true, Way::Replace, apart, None));
        assert_eq!((t.read("to/d/in/a"), t.read("to/d/b"), t.read("to/d/c")), ("a".into(), "b".into(), "c".into()));
        assert!(!t.at("from/d").exists() && done.moved.is_empty());
        let e = t.write("from/e/a", "a");
        let done = fine(put(&[s(&t.at("from/e"))], &s(&t.at("to")), true, Way::Both, apart, None));
        assert!(!Path::new(&e).exists() && t.read("to/e/a") == "a");
        assert_eq!(done.moved, [(s(&t.at("from/e")), s(&t.at("to/e")))]);
    }
}

#[test]
fn a_folder_does_not_go_into_itself() {
    let t = Temp::new("self");
    t.write("from/d/a", "a");
    let d = s(&t.at("from/d"));
    for into in [t.at("from/d"), t.at("FROM/D")] {
        let done = put(&[d.clone()], &s(&into), false, Way::Both, false, None);
        assert!(done.wrong[0].contains("into itself"), "{:?}", done.wrong);
    }
    assert_eq!(t.names("from/d"), ["a"]);
    // Nor does a folder replace the one it is in.
    let t = Temp::new("self2");
    t.write("to/x/x/a", "a");
    assert!(!t.put(&[s(&t.at("to/x/x"))], true, Way::Replace).wrong.is_empty());
    assert_eq!(t.read("to/x/x/a"), "a");
}

#[test]
fn a_junction_is_left_out_and_not_followed() {
    let t = Temp::new("loop");
    t.write("from/d/a", "a");
    let made = std::process::Command::new("cmd").args(["/c", "mklink", "/J"]).arg(t.at("from/d/round")).arg(t.at("from/d")).creation_flags(0x0800_0000).output().unwrap();
    assert!(made.status.success());
    let done = t.moves(&[s(&t.at("from/d"))], Way::Both);
    assert!(done.wrong.len() == 1 && done.wrong[0].contains("link"), "{:?}", done.wrong);
    assert_eq!(t.names("to/d"), ["a"]);
    assert_eq!(t.names("from/d"), ["round"]);
    fs::remove_dir(t.at("from/d/round")).unwrap();
}

#[test]
fn paths_longer_than_260_work() {
    let t = Temp::new("long");
    let deep = format!("from/d/{0}/{0}/{0}/a.txt", "n".repeat(120));
    t.write(&deep, "deep");
    assert!(s(&t.at(&deep)).len() > 400);
    fine(t.moves(&[s(&t.at("from/d"))], Way::Both));
    assert_eq!(t.read(&deep.replacen("from", "to", 1)), "deep");
    assert!(!t.at("from/d").exists());
}

fn large(p: &Path, mb: usize) {
    let mut f = File::create(p).unwrap();
    for _ in 0..mb {
        f.write_all(&vec![7u8; 1 << 20]).unwrap();
    }
}

/// Ended in the middle of a large file: the old one under its name is untouched, the source stays,
/// nothing half made is left. Paused first: nothing moves until it goes on.
#[test]
fn paused_and_ended_in_the_middle() {
    let t = Temp::new("cancel");
    large(&t.at("from/big"), 600);
    t.write("to/big", "old");
    let (send, _got) = std::sync::mpsc::channel();
    let running = Job::start("Copying".into(), &crate::files::folder::Post { to: 0, send });
    let job = running.0.clone();
    job.pause(true);
    let files = [s(&t.at("from/big"))];
    std::thread::scope(|sc| {
        let going = sc.spawn(|| put(&files, &s(&t.at("to")), true, Way::Replace, true, Some(&running.0)));
        std::thread::sleep(Duration::from_millis(200));
        assert!(job.bytes().0 == 0 && !going.is_finished());
        job.pause(false);
        let t0 = Instant::now();
        while job.bytes().0 == 0 && t0.elapsed() < Duration::from_secs(20) {
            std::hint::spin_loop();
        }
        job.end();
        let done = going.join().unwrap();
        assert!(done.wrong.is_empty() && done.again.is_none(), "{:?}", done.wrong);
    });
    assert_eq!(t.read("to/big"), "old");
    assert_eq!(t.names("to"), ["big"]);
    assert_eq!(fs::metadata(t.at("from/big")).unwrap().len(), 600 << 20);
}

/// Ours against Windows' own, without a window:
/// `cargo test -- --ignored --nocapture copying`. For numbers to be shown: `dev/benchmark.ps1`.
#[test]
#[ignore = "a measurement"]
fn copying() {
    use windows::Win32::System::Com::*;
    use windows::Win32::UI::Shell::*;
    // SAFETY: COM of the test's thread.
    let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
    // So many files of so many bytes, as MENISCUS_COUNT and MENISCUS_BYTES say.
    let from_env = |name: &str, usual: usize| std::env::var(name).ok().and_then(|v| v.parse().ok()).unwrap_or(usual);
    let (count, size) = (from_env("MENISCUS_COUNT", 5000), from_env("MENISCUS_BYTES", 32 << 10));
    let t = Temp::new("bench");
    let mut seed = 1u64;
    for i in 0..count {
        let mut bytes = Vec::with_capacity(size);
        while bytes.len() < size {
            seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
            bytes.extend_from_slice(format!("line {} of {}\n", seed >> 40, seed >> 58).as_bytes());
        }
        let at = t.at(&format!("from/small/{}", i / 100));
        fs::create_dir_all(&at).unwrap();
        fs::write(at.join(format!("file {i}.txt")), bytes).unwrap();
    }
    large(&t.at("from/large.bin"), 1024);
    let shell = |from: &Path, to: &Path| {
        let item = |p: &Path| -> IShellItem {
            // SAFETY: a shell item of this thread.
            unsafe { SHCreateItemFromParsingName(&HSTRING::from(p), None).unwrap() }
        };
        let op = crate::fileops::Operation::new(FOF_NOCONFIRMATION).unwrap();
        // SAFETY: as above.
        unsafe { op.op.CopyItem(&item(from), &item(to), None, None).unwrap() };
        op.perform().1.unwrap();
    };
    let flags = [t.at("from")].map(|p| letter(&s(&p)).unwrap());
    println!("seeks: {:?}, at once: {}", seeks(flags[0]), threads(&flags));
    for name in ["small", "large.bin"] {
        let from = t.at(&format!("from/{name}"));
        let mut took = [Vec::new(), Vec::new()];
        for round in 0..6 {
            let who = (round + round / 2) % 2;
            let to = t.at(&format!("to/{round}"));
            fs::create_dir_all(&to).unwrap();
            let start = Instant::now();
            if who == 0 {
                fine(put(&[s(&from)], &s(&to), false, Way::Both, false, None));
            } else {
                shell(&from, &to);
            }
            took[who].push(start.elapsed());
            let made = if name == "small" { (0..count.div_ceil(100)).map(|d| fs::read_dir(to.join(format!("small\\{d}"))).unwrap().count()).sum() } else { fs::read_dir(&to).unwrap().count() };
            assert_eq!(made, if name == "small" { count } else { 1 });
            fs::remove_dir_all(&to).unwrap();
        }
        for (who, all) in ["ours", "Windows"].iter().zip(&mut took) {
            all.sort();
            println!("{name} {who}: median {:.2?} of {all:.2?}", all[1]);
        }
    }
    // How many at once is best for the small ones.
    for at_once in [4, 8, 16, 32] {
        let to = t.at(&format!("to/n{at_once}"));
        fs::create_dir_all(&to).unwrap();
        let p = plan(&[s(&t.at("from/small"))], &s(&to), false, Way::Both, false).unwrap();
        let start = Instant::now();
        fine(p.plan.run(None, at_once));
        println!("{at_once} at once: {:.2?}", start.elapsed());
        fs::remove_dir_all(&to).unwrap();
    }
}

#[test]
fn neighbours_go_to_different_folders() {
    let one = |d: usize, i: usize| One { from: PathBuf::from(format!("a/{d}/{i}")), to: PathBuf::from(format!("b/{d}/{i}")), size: 1, replace: false, rename: false, copied: false };
    let files: Vec<One> = [5, 1, 0, 9, 3].into_iter().enumerate().flat_map(|(d, n)| (0..n).map(move |i| one(d, i))).collect();
    let order = turns(&files, 3);
    let mut all = order.clone();
    all.sort_unstable();
    assert_eq!(all, (0..files.len() as u32).collect::<Vec<_>>());
    let folder = |i: u32| files[i as usize].to.parent().unwrap().to_path_buf();
    assert!(folder(order[0]) != folder(order[1]) && folder(order[1]) != folder(order[2]) && folder(order[0]) != folder(order[2]));
    assert_eq!(turns(&files, 2), (0..files.len() as u32).collect::<Vec<_>>());
    assert!(turns(&[], 8).is_empty());
}

/// 10,000 small files, 4 KB each, in 100 folders, next to `robocopy /MT:16`:
/// `cargo test -- --ignored --nocapture small_ones`. For numbers to be shown: `dev/benchmark.ps1`.
#[test]
#[ignore = "a measurement"]
fn small_ones() {
    let t = Temp::new("small");
    let mut bytes = 0;
    for i in 0..10_000 {
        let at = t.at(&format!("from/small/{}", i / 100));
        fs::create_dir_all(&at).unwrap();
        let words = format!("{i} ").repeat(4096 / (i.to_string().len() + 1));
        bytes += words.len() as u64;
        fs::write(at.join(format!("file {i}.txt")), words).unwrap();
    }
    let mut took = [Vec::new(), Vec::new()];
    for round in 0..5 {
        for who in [round % 2, 1 - round % 2] {
            let to = t.at(&format!("to/{round}-{who}"));
            fs::create_dir_all(&to).unwrap();
            let start = Instant::now();
            let mut code = Some(0);
            if who == 1 {
                code = std::process::Command::new("robocopy").args([&t.at("from/small"), &to.join("small")]).args(["/E", "/MT:16", "/R:0", "/W:0", "/NFL", "/NDL", "/NJH", "/NJS", "/NP"]).output().unwrap().status.code();
            } else {
                fine(put(&[s(&t.at("from/small"))], &s(&to), false, Way::Both, false, None));
            }
            took[who].push(start.elapsed().as_secs_f32());
            // Up to 7 it says what it did, from 8 on that something went wrong.
            assert!(code.is_some_and(|c| (0..8).contains(&c)), "robocopy ended with {code:?}");
            let all: Vec<_> = (0..100).flat_map(|d| fs::read_dir(to.join(format!("small\\{d}"))).unwrap()).map(|e| e.unwrap().metadata().unwrap().len()).collect();
            assert_eq!((all.len(), all.iter().sum::<u64>()), (10_000, bytes));
            fs::remove_dir_all(&to).unwrap();
        }
    }
    for (name, mut all) in ["ours", "robocopy"].iter().zip(took) {
        all.sort_by(f32::total_cmp);
        println!("{name}: median {:.2} s of {all:.2?}", all[2]);
    }
}

/// Read by someone who does not let it go: copied, not removed, and another try only removes it.
#[test]
fn a_source_that_cannot_be_removed_stays_and_goes_later() {
    let t = Temp::new("kept");
    let a = t.write("from/a.txt", "a");
    let lock = File::options().read(true).share_mode(1).open(&a).unwrap();
    let done = t.moves(&[a.clone()], Way::Both);
    assert_eq!(done.wrong.len(), 1);
    assert!(Path::new(&a).exists() && t.read("to/a.txt") == "a");
    drop(lock);
    fine(done.again.unwrap().run(None, 1));
    assert!(!Path::new(&a).exists() && t.names("to") == ["a.txt"]);
}

/// Undo takes only what the copy made, and only while it is as it was made.
#[test]
fn a_copy_says_what_it_made() {
    let t = Temp::new("made");
    let a = t.write("from/a.txt", "a");
    let b = t.write("from/b.txt", "b");
    t.write("from/d/in", "in");
    t.write("to/b.txt", "old");
    let done = fine(t.put(&[a, b, s(&t.at("from/d"))], false, Way::Replace));
    // What was replaced was there before.
    assert_eq!(done.copied, [s(&t.at("to/a.txt")), s(&t.at("to/d"))]);
    let before = stamp(&t.at("to/d")).unwrap();
    assert_eq!(stamp(&t.at("to/d")), Some(before));
    t.write("to/d/new", "mine");
    assert_ne!(stamp(&t.at("to/d")), Some(before));
    let file = stamp(&t.at("to/a.txt")).unwrap();
    t.write("to/a.txt", "changed");
    assert_ne!(stamp(&t.at("to/a.txt")), Some(file));
}

#[test]
fn wiped_for_good_without_following_links() {
    let t = Temp::new("wipe");
    t.write("to/kept/keep", "kept");
    for i in 0..300 {
        t.write(&format!("from/d/{}/{i}", i % 3), "x");
    }
    let locked = t.write("from/d/0/locked", "x");
    read_only(Path::new(&locked), true);
    let made = std::process::Command::new("cmd").args(["/c", "mklink", "/J"]).arg(t.at("from/d/round")).arg(t.at("to/kept")).creation_flags(0x0800_0000).output().unwrap();
    assert!(made.status.success());
    let held = t.write("from/e/held", "held");
    t.write("from/e/free", "free");
    let lock = File::options().read(true).share_mode(0).open(&held).unwrap();
    let wrong = wipe(&[s(&t.at("from/d")), s(&t.at("from/e"))], None);
    assert!(wrong.len() == 1 && wrong[0].contains("in use"), "{wrong:?}");
    assert!(!t.at("from/d").exists() && t.read("to/kept/keep") == "kept");
    assert_eq!(t.names("from/e"), ["held"]);
    drop(lock);
    assert!(!may_wipe(&[r"C:\".into()]) && !may_wipe(&[s(&t.at("from")), r"D:\".into()]));
    assert!(may_wipe(&[s(&t.at("from"))]));
}

/// Deleting 5,000 small files, ours against Windows:
/// `cargo test -- --ignored --nocapture deleting`. The bin: one folder goes in and is brought back.
#[test]
#[ignore = "a measurement"]
fn deleting() {
    use windows::Win32::System::Com::*;
    use windows::Win32::UI::Shell::*;
    // SAFETY: COM of the test's thread.
    let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
    let t = Temp::new("deleting");
    let fill = |flat: bool| {
        for i in 0..5000 {
            let at = if flat { t.at("from/d") } else { t.at("from/d").join((i / 100).to_string()) };
            fs::create_dir_all(&at).unwrap();
            fs::write(at.join(format!("file {i}.txt")), [b'x'; 2000]).unwrap();
        }
    };
    let windows = |paths: &[PathBuf], flags: FILEOPERATION_FLAGS| {
        let op = crate::fileops::Operation::new(FOF_NOCONFIRMATION).unwrap();
        // SAFETY: shell calls of this thread.
        unsafe {
            op.op.SetOperationFlags(flags).unwrap();
            for p in paths {
                let item: IShellItem = SHCreateItemFromParsingName(&HSTRING::from(p.as_path()), None).unwrap();
                op.op.DeleteItem(&item, None).unwrap();
            }
        }
        op.perform().1.unwrap();
    };
    let quiet = FOF_NOCONFIRMATION | FOF_SILENT | FOF_NOERRORUI;
    for flat in [false, true] {
        let mut took = [Vec::new(), Vec::new()];
        for round in 0..6 {
            let who = (round + round / 2) % 2;
            fill(flat);
            // All the files picked, as after Ctrl+A.
            let picked: Vec<PathBuf> = fs::read_dir(t.at("from/d")).unwrap().map(|e| e.unwrap().path()).collect();
            let start = Instant::now();
            if who == 0 {
                assert!(wipe(&picked.iter().map(|p| s(p)).collect::<Vec<_>>(), None).is_empty());
            } else {
                windows(&picked, quiet);
            }
            took[who].push(start.elapsed());
            assert_eq!(fs::read_dir(t.at("from/d")).unwrap().count(), 0);
        }
        for (who, all) in ["ours", "Windows"].iter().zip(&mut took) {
            all.sort();
            println!("for good, flat {flat}, {who}: median {:.2?} of {all:.2?}", all[1]);
        }
    }
    let mut took = Vec::new();
    for _ in 0..3 {
        fill(false);
        let start = Instant::now();
        windows(&[t.at("from/d")], quiet | FOF_ALLOWUNDO | FOFX_RECYCLEONDELETE);
        took.push(start.elapsed());
        assert!(!t.at("from/d").exists());
        // Out of the bin again, so that nothing of ours stays there.
        crate::files::bin::restore(&[s(&t.at("from/d"))]).unwrap();
        assert!(t.at("from/d").is_dir());
        assert!(wipe(&[s(&t.at("from/d"))], None).is_empty());
    }
    took.sort();
    println!("to the bin, one folder of 5,000: median {:.2?} of {took:.2?}", took[1]);
}

/// Only the decision is asked here: nothing of this is ever deleted.
#[test]
fn folders_that_are_needed_are_kept_however_they_are_written() {
    let var = |v: &str| std::env::var(v).unwrap();
    let windows = var("SystemRoot");
    let profile = var("USERPROFILE");
    let users = s(Path::new(&profile).parent().unwrap());
    let here = s(std::env::current_exe().unwrap().parent().unwrap());
    for p in [&windows, &profile, &users, &var("ProgramFiles"), &var("ProgramData"), &here, &r"C:\".to_string()] {
        for written in [p.clone(), p.to_uppercase(), p.to_lowercase(), format!(r"{}\", p.trim_end_matches('\\')), format!(r"\\?\{p}")] {
            assert!(keeps(std::slice::from_ref(&written)), "{written}");
        }
    }
    // The short name of Program Files, where the drive has short names.
    if Path::new(r"C:\PROGRA~1").is_dir() {
        assert!(keeps(&[r"C:\PROGRA~1".into()]));
    }
    // Wherever they were moved to.
    use windows::Win32::UI::Shell::{FOLDERID_Desktop, FOLDERID_Documents, FOLDERID_Downloads, FOLDERID_Music, FOLDERID_Pictures, FOLDERID_Videos, KF_FLAG_DEFAULT, SHGetKnownFolderPath};
    for id in [&FOLDERID_Desktop, &FOLDERID_Documents, &FOLDERID_Downloads, &FOLDERID_Pictures, &FOLDERID_Music, &FOLDERID_Videos] {
        // SAFETY: a query; the few bytes of the string are left to the end of the test.
        let p = unsafe { SHGetKnownFolderPath(id, KF_FLAG_DEFAULT, None).ok().and_then(|p| p.to_string().ok()) };
        if let Some(p) = p.filter(|p| Path::new(p).is_dir()) {
            assert!(keeps(std::slice::from_ref(&p)), "{p}");
            assert!(keeps(&[p.to_uppercase()]), "{p}");
        }
    }
    // What lies in them is not them; a file is no folder.
    let t = Temp::new("needed");
    let file = t.write("from/a.txt", "a");
    assert!(!keeps(&[s(&t.at("from")), file.clone(), format!(r"{windows}\explorer.exe")]));
    // One of these among others keeps all of them.
    assert!(keeps(&[file, windows]));
}

/// Through a link and from above, with folders of our own standing in.
#[test]
fn what_holds_a_needed_folder_is_kept_too() {
    let t = Temp::new("holds");
    t.write("from/top/mid/needed/a", "a");
    t.write("from/other/a", "a");
    let needed = [t.at("from/top/mid/needed")];
    let made = std::process::Command::new("cmd").args(["/c", "mklink", "/J"]).arg(t.at("from/way")).arg(t.at("from/top")).creation_flags(0x0800_0000).output().unwrap();
    assert!(made.status.success());
    for kept in ["from/top", "from/TOP/Mid", "from/way", "from/way/mid/needed", "from"] {
        assert!(holds_one(&[s(&t.at(kept))], &needed), "{kept}");
    }
    assert!(!holds_one(&[s(&t.at("from/other")), s(&t.at("from/top/mid/needed/a"))], &needed));
    fs::remove_dir(t.at("from/way")).unwrap();
}

/// 2,000 files in 50 chains of 20 folders, next to robocopy: `cargo test -- --ignored --nocapture many_folders`.
#[test]
#[ignore = "a measurement"]
fn many_folders() {
    let top = std::env::temp_dir().join(format!("meniscus-deep-{}", std::process::id()));
    let from = top.join("from");
    for a in 0..50 {
        let mut at = from.join(format!("chain {a}"));
        for b in 0..20 {
            at.push(format!("d{b}"));
            fs::create_dir_all(&at).unwrap();
            (0..2).for_each(|i| fs::write(at.join(format!("file {i}.txt")), format!("{a} {b} {i} ").repeat(1000)).unwrap());
        }
    }
    let mut took = [Vec::new(), Vec::new()];
    for round in 0..21 {
        for who in [round % 2, 1 - round % 2] {
            let to = top.join(format!("to{round}{who}"));
            fs::create_dir(&to).unwrap();
            let t = std::time::Instant::now();
            if who == 0 {
                let done = put(&[from.to_string_lossy().into_owned()], &to.to_string_lossy(), false, Way::Skip, false, None);
                assert!(done.wrong.is_empty(), "{:?}", done.wrong);
            } else {
                std::process::Command::new("robocopy").arg(&from).arg(to.join("from")).args(["/E", "/MT:16", "/NFL", "/NDL", "/NJH", "/NJS", "/NP"]).output().unwrap();
            }
            took[who].push(t.elapsed());
            fs::remove_dir_all(to).unwrap();
        }
    }
    for (mut all, who) in took.into_iter().zip(["ours", "robocopy"]) {
        all.sort();
        println!("{who}: median {:.0?}, {:.0?} to {:.0?}", all[10], all[0], all[20]);
    }
    fs::remove_dir_all(top).unwrap();
}

/// Folders enough to be made by several hands: all are there with their dates, and a move leaves none behind.
#[test]
fn many_folders_at_once() {
    let t = Temp::new("folders");
    let long_ago = std::time::SystemTime::UNIX_EPOCH + Duration::from_secs(1_000_000_000);
    let mut dirs = vec![t.at("from/all")];
    for a in 0..12 {
        for b in 0..4 {
            dirs.push(t.at(&format!("from/all/{a}/{b}/last")));
        }
    }
    for d in &dirs {
        fs::create_dir_all(d).unwrap();
        fs::write(d.join("one.txt"), "one").unwrap();
    }
    for d in dirs.iter().rev() {
        File::options().access_mode(0x100).custom_flags(BACKUP_SEMANTICS).open(d).unwrap().set_modified(long_ago).unwrap();
    }
    let from = t.at("from/all").to_string_lossy().into_owned();
    for (cut, into) in [(false, "to"), (true, "to/moved")] {
        fs::create_dir_all(t.at(into)).unwrap();
        // As if between two drives, so that a move is made of copies as well.
        let done = put(&[from.clone()], &t.at(into).to_string_lossy(), cut, Way::Skip, true, None);
        assert!(done.wrong.is_empty(), "{:?}", done.wrong);
        for d in &dirs {
            let there = t.at(into).join(d.strip_prefix(t.at("from")).unwrap());
            assert_eq!(fs::read_to_string(there.join("one.txt")).unwrap(), "one");
            assert_eq!(fs::metadata(&there).unwrap().modified().unwrap(), long_ago, "{}", there.display());
        }
        assert_eq!(exists(Path::new(&from)), !cut);
    }
}

/// A tree as `Planner` writes it down: each folder before those in it, all below it right after it.
fn made_up(seed: &mut u64, at: PathBuf, deep: usize, out: &mut Vec<(PathBuf, PathBuf, FileTimes)>) {
    out.push((at.clone(), at.clone(), FileTimes::new()));
    if deep == 0 {
        return;
    }
    let roll = |seed: &mut u64| {
        *seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
        (*seed >> 33) as usize
    };
    for i in 0..roll(seed) % 6 {
        let d = if roll(seed) % 3 == 0 { 0 } else { deep - 1 };
        made_up(seed, at.join(format!("{i}")), d, out);
    }
}

#[test]
fn folders_wait_for_the_one_above_and_for_nothing_else() {
    use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
    let mut seed = 11;
    for round in 0..60 {
        let mut dirs = Vec::new();
        // One thing at the top, or several.
        for top in 0..1 + round % 3 {
            made_up(&mut seed, PathBuf::from(format!(r"C:\to\{top}")), 6, &mut dirs);
        }
        let done: Vec<AtomicBool> = dirs.iter().map(|_| AtomicBool::new(false)).collect();
        for up in [false, true] {
            done.iter().for_each(|d| d.store(false, SeqCst));
            by_depth(&dirs, up, 8, &|i| {
                for (j, d) in dirs.iter().enumerate().filter(|(j, _)| *j != i) {
                    let first = if up { d.1.starts_with(&dirs[i].1) } else { dirs[i].1.starts_with(&d.1) };
                    assert!(!first || done[j].load(SeqCst), "{} before {}", dirs[i].1.display(), d.1.display());
                }
                assert!(!done[i].swap(true, SeqCst), "twice");
            });
            assert!(done.iter().all(|d| d.load(SeqCst)), "{round} {up}: {} folders", dirs.len());
        }
    }
}

/// Most of a project lies in one of its folders. That one is not left to a single hand, and one that fails holds nobody up.
#[test]
fn a_heavy_branch_is_shared_out() {
    let mut dirs = vec![(PathBuf::from(r"C:\to"), PathBuf::from(r"C:\to"), FileTimes::new())];
    let mut add = |p: String| dirs.push((PathBuf::from(&p), PathBuf::from(&p), FileTimes::new()));
    (0..20).for_each(|i| add(format!(r"C:\to\a{i}")));
    add(r"C:\to\modules".into());
    for i in 0..40 {
        add(format!(r"C:\to\modules\{i}"));
        (0..4).for_each(|j| add(format!(r"C:\to\modules\{i}\{j}")));
    }
    for up in [false, true] {
        let (now, most, did) = (AtomicUsize::new(0), AtomicUsize::new(0), AtomicUsize::new(0));
        by_depth(&dirs, up, 8, &|i| {
            did.fetch_add(1, Relaxed);
            if dirs[i].1.starts_with(r"C:\to\modules") {
                most.fetch_max(now.fetch_add(1, Relaxed) + 1, Relaxed);
                std::thread::sleep(std::time::Duration::from_millis(1));
                now.fetch_sub(1, Relaxed);
            }
            if i == 30 {
                std::panic::resume_unwind(Box::new("on purpose"));
            }
        });
        assert_eq!(did.load(Relaxed), dirs.len());
        assert!(most.load(Relaxed) >= 4, "{up}: only {} at once", most.load(Relaxed));
    }
}

/// Read by several at once it is what one alone reads, in the same order.
#[test]
fn a_tree_read_at_once_is_the_same() {
    let top = std::env::temp_dir().join(format!("meniscus-look-{}", std::process::id()));
    let _ = fs::remove_dir_all(&top);
    let from = top.join("from");
    for i in 0..30 {
        let at = from.join(if i % 2 == 0 { format!("{i}") } else { format!(r"heavy\{i}\{}", i % 7) });
        fs::create_dir_all(&at).unwrap();
        for j in 0..i % 4 {
            fs::write(at.join(format!("{j}.txt")), "x".repeat(i)).unwrap();
        }
    }
    let meta = fs::symlink_metadata(&from).unwrap();
    let read = |at_once| {
        let mut p = Planner { plan: Plan::default(), wrong: Vec::new(), seen: look(&from, &meta, at_once) };
        assert_eq!(p.seen.len(), 1 + 15 + 1 + 15 + 15);
        p.walk(from.clone(), top.join("to"), &meta, false, false, false);
        assert!(p.seen.is_empty() && p.wrong.is_empty());
        let files: Vec<_> = p.plan.files.into_iter().map(|f| (f.from, f.to, f.size)).collect();
        (p.plan.dirs.into_iter().map(|d| (d.0, d.1)).collect::<Vec<_>>(), files)
    };
    assert_eq!(read(1), read(8));
    fs::remove_dir_all(top).unwrap();
}

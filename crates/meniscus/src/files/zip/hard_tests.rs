//! Archives that are odd, damaged or made to do harm, and batches that end in the middle. Whoever writes the files, all of them have
//! to come out, or it has to be told. All of it lies in folders made for it.

use super::*;
use std::collections::BTreeMap;

struct Play(PathBuf);

impl Play {
    fn new(name: &str) -> Self {
        let d = std::env::temp_dir().join(format!("meniscus-hard-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        Self(d)
    }
}

impl Drop for Play {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

const DAY: (u16, u16) = (0x5a21, 0x6c4f);

fn body(i: usize) -> Vec<u8> {
    match i % 5 {
        0 => Vec::new(),
        1 => vec![i as u8; 1 + i % 700],
        2 => format!("line {i} ").repeat(40 + i % 300).into_bytes(),
        // Cannot be made smaller.
        3 => (0..511 + i % 3).scan(i as u32 | 1, |s, _| { *s = s.wrapping_mul(1_664_525).wrapping_add(1_013_904_223); Some((*s >> 24) as u8) }).collect(),
        _ => vec![b'x'; 40_000],
    }
}

/// A ZIP of these, small ones packed where that makes them smaller. `spoil` changes what is written down about each.
fn zip_of(at: &Path, all: &[(String, Vec<u8>)], spoil: &dyn Fn(usize, &mut Packed)) {
    let mut w = Writer { out: BufWriter::new(File::create_new(at).unwrap()), list: Vec::new() };
    let mut deflate = libdeflater::Compressor::new(libdeflater::CompressionLvl::new(6).unwrap());
    for (i, (name, plain)) in all.iter().enumerate() {
        let mut p = Packed { how: 0, crc: libdeflater::crc32(plain), size: plain.len() as u64, when: DAY, bytes: plain.clone() };
        let mut room = vec![0; deflate.deflate_compress_bound(plain.len())];
        let n = deflate.deflate_compress(plain, &mut room).unwrap();
        if n < plain.len() {
            room.truncate(n);
            (p.how, p.bytes) = (8, room);
        }
        spoil(i, &mut p);
        w.whole(name.clone(), p).unwrap();
    }
    w.finish().unwrap();
}

fn many(n: usize) -> Vec<(String, Vec<u8>)> {
    (0..n).map(|i| (format!("top/{}/file {i}.txt", i / 40), body(i))).collect()
}

fn tree(top: &Path) -> BTreeMap<String, (Vec<u8>, Option<SystemTime>)> {
    let (mut all, mut dirs) = (BTreeMap::new(), vec![top.to_path_buf()]);
    while let Some(d) = dirs.pop() {
        for e in std::fs::read_dir(d).unwrap() {
            let e = e.unwrap();
            let name = e.path().strip_prefix(top).unwrap().to_string_lossy().into_owned();
            if e.file_type().unwrap().is_dir() {
                all.insert(name, (Vec::new(), None));
                dirs.push(e.path());
            } else {
                all.insert(name, (std::fs::read(e.path()).unwrap(), Some(e.metadata().unwrap().modified().unwrap())));
            }
        }
    }
    all
}

#[test]
fn all_of_it_comes_out_with_its_date() {
    let play = Play::new("all");
    let (zip, to) = (play.0.join("a.zip"), play.0.join("to"));
    let mut all = many(900);
    // Long ones, odd ones, other letters, a large one, and one that Windows calls differently.
    all.push((format!("top/{}file.txt", "a folder/".repeat(15)), body(7)));
    all.push(("top/@types/[id]/+page (1) #2 & 'x'.ts".into(), body(12)));
    all.push(("top/0/caf\u{e9} \u{4f60}.txt".into(), body(3)));
    all.push(("top/0/large.txt".into(), b"0123456789".repeat(400_000)));
    all.push(("top/0/dots...".into(), body(4)));
    zip_of(&zip, &all, &|_, _| {});
    std::fs::create_dir(&to).unwrap();
    unzip(&zip, &to).unwrap();
    let got = tree(&to);
    assert_eq!(got.values().filter(|f| f.1.is_some()).count(), all.len());
    let old = undos(DAY.0, DAY.1);
    assert!(got.values().all(|f| f.1.is_none() || f.1 == old));
    for (name, plain) in &all {
        assert!(got[name.replace('/', "\\").trim_end_matches('.')].0 == *plain, "{name}");
    }
}

/// A program that knows only the letters of one language takes the nearest letter for all others.
#[test]
fn a_folder_with_any_letters_gets_its_own_files() {
    let play = Play::new("letters");
    let zip = play.0.join("a.zip");
    zip_of(&zip, &many(300), &|_, _| {});
    let (to, near) = (play.0.join("\u{100}"), play.0.join("A"));
    std::fs::create_dir(&to).unwrap();
    std::fs::create_dir(&near).unwrap();
    unzip(&zip, &to).unwrap();
    assert!(tree(&near).is_empty(), "written into another folder");
    assert_eq!(tree(&to).values().filter(|f| f.1.is_some()).count(), 300);
}

/// A file that has the name of a folder cannot be there with it: nobody may say that all of it came out.
#[test]
fn a_file_called_like_a_folder_is_told() {
    let play = Play::new("both");
    let (zip, to) = (play.0.join("a.zip"), play.0.join("to"));
    let mut all = many(300);
    all.push(("top/both".into(), b"a file".to_vec()));
    all.push(("top/both/in it.txt".into(), b"in a folder".to_vec()));
    zip_of(&zip, &all, &|_, _| {});
    std::fs::create_dir(&to).unwrap();
    assert!(unzip(&zip, &to).is_err());
}

/// Whatever lies there already stays, and is not taken for what was in the archive.
#[test]
fn what_is_there_is_not_written_over_and_told() {
    let play = Play::new("there");
    let (zip, to) = (play.0.join("a.zip"), play.0.join("to"));
    zip_of(&zip, &many(300), &|_, _| {});
    std::fs::create_dir_all(to.join("top/0")).unwrap();
    std::fs::write(to.join("top/0/file 2.txt"), "mine").unwrap();
    assert!(unzip(&zip, &to).is_err());
    assert_eq!(std::fs::read(to.join("top/0/file 2.txt")).unwrap(), b"mine");
}

#[test]
fn a_damaged_one_is_told_and_leaves_nothing() {
    let play = Play::new("damaged");
    let spoils: [(&str, fn(&mut Packed)); 5] =
        [("sum", |p| p.crc ^= 1), ("short", |p| p.size += 1), ("long", |p| p.size -= 1), ("cut", |p| { let n = p.bytes.len(); p.bytes.truncate(n - 5) }), ("way", |p| p.how = 12)];
    for (name, spoil) in spoils {
        let zip = play.0.join(format!("{name}.zip"));
        zip_of(&zip, &many(400), &|i, p| if i == 377 { spoil(p) });
        let to = play.0.join("to");
        std::fs::create_dir(&to).unwrap();
        assert!(unzip(&zip, &to).is_err(), "{name}");
        std::fs::remove_dir_all(&to).unwrap();
        assert!(unpack(&zip.to_string_lossy()).is_err(), "{name}");
        assert!(!play.0.join(name).exists(), "{name}");
    }
}

/// Ended by the user in the middle: an error, and nobody is left that would go on. The folder can be taken away at once.
#[test]
fn ended_in_the_middle() {
    let play = Play::new("ended");
    let (zip, to) = (play.0.join("a.zip"), play.0.join("to"));
    zip_of(&zip, &many(2000), &|_, _| {});
    let (send, _got) = std::sync::mpsc::channel();
    let job = Job::start("x".into(), &Post { to: 0, send });
    std::fs::create_dir(&to).unwrap();
    let done = std::thread::scope(|s| {
        let (zip, to, it) = (&zip, &to, job.0.clone());
        let run = s.spawn(move || job::within(Some(it), || unzip(zip, to)));
        while job.0.bytes().0 == 0 && !run.is_finished() {
            std::thread::yield_now();
        }
        job.0.end();
        run.join().unwrap()
    });
    assert!(done.is_err());
    std::fs::remove_dir_all(&to).unwrap();
}

/// How far it is stays right.
#[test]
fn it_is_counted_once() {
    let play = Play::new("counted");
    let (zip, to) = (play.0.join("a.zip"), play.0.join("to"));
    let mut all = many(500);
    all.push(("top/0/\u{4f60}.txt".into(), body(4)));
    zip_of(&zip, &all, &|_, _| {});
    let (send, _got) = std::sync::mpsc::channel();
    let job = Job::start("x".into(), &Post { to: 0, send });
    std::fs::create_dir(&to).unwrap();
    job::within(Some(job.0.clone()), || unzip(&zip, &to)).unwrap();
    let whole = all.iter().map(|f| f.1.len() as u64).sum();
    assert_eq!(job.0.bytes(), (whole, whole));
}

#[test]
fn several_at_the_same_time() {
    let play = Play::new("several");
    let zip = play.0.join("a.zip");
    zip_of(&zip, &many(600), &|_, _| {});
    let want = many(600);
    std::thread::scope(|s| {
        for n in 0..4 {
            let (zip, to, want) = (&zip, play.0.join(format!("to {n}")), &want);
            s.spawn(move || {
                std::fs::create_dir(&to).unwrap();
                unzip(zip, &to).unwrap();
                let got = tree(&to);
                assert!(want.iter().all(|(name, plain)| got[&name.replace('/', "\\")].0 == *plain));
            });
        }
    });
}

/// Names twice in one archive, also in other letters, are never written over one another.
#[test]
fn a_name_twice_is_told() {
    let play = Play::new("twice");
    let (zip, to) = (play.0.join("a.zip"), play.0.join("to"));
    let mut all = many(300);
    all.push(("TOP/0/FILE 1.TXT".into(), b"another".to_vec()));
    zip_of(&zip, &all, &|_, _| {});
    std::fs::create_dir(&to).unwrap();
    assert!(unzip(&zip, &to).is_err());
    assert!(unpack(&zip.to_string_lossy()).is_err());
    assert!(!play.0.join("a").exists());
}

/// More of them than a ZIP counts without its large form, in and out; and one that ends exactly where that form begins.
#[test]
#[ignore = "takes a while: 65,536 files"]
fn more_than_65535() {
    for n in [65_534usize, 65_535, 65_536] {
        let play = Play::new("count");
        let (zip, to) = (play.0.join("a.zip"), play.0.join("to"));
        let all: Vec<_> = (0..n).map(|i| (format!("{}/{i}", i / 500), Vec::new())).collect();
        zip_of(&zip, &all, &|_, _| {});
        assert_eq!(read(&zip).unwrap().len(), n);
        if n == 65_536 {
            std::fs::create_dir(&to).unwrap();
            unzip(&zip, &to).unwrap();
            assert_eq!(tree(&to).values().filter(|f| f.1.is_some()).count(), n);
        }
    }
}

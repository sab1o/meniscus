use super::seal::{Pair, hex};
use super::*;
use std::collections::HashMap;
use std::io::Read;
use std::net::TcpListener;
use std::sync::Arc;

/// A folder of this test alone, gone however it ends.
struct Trial(PathBuf);

impl Trial {
    fn new(name: &str) -> Self {
        let at = std::env::temp_dir().join(format!("meniscus-update-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&at);
        std::fs::create_dir_all(&at).unwrap();
        Self(at)
    }

    fn shelf(&self, pair: &Pair) -> Shelf<'static> {
        Shelf { at: self.0.join("update"), key: pair.public(), own: "0.3.0" }
    }
}

impl Drop for Trial {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

type Files = Arc<Mutex<HashMap<String, Vec<u8>>>>;

/// GitHub, for a test: gives the files it holds, on this PC alone. It says a length of `more` than there is.
struct Server {
    files: Files,
    asked: Arc<Mutex<Vec<String>>>,
    more: Arc<Mutex<usize>>,
    place: Place,
}

impl Server {
    fn new() -> Self {
        let on = TcpListener::bind("127.0.0.1:0").unwrap();
        let place = Place::local(on.local_addr().unwrap().port());
        let (files, asked, more): (Files, Arc<Mutex<Vec<String>>>, Arc<Mutex<usize>>) = Default::default();
        let (f, a, m) = (files.clone(), Arc::clone(&asked), Arc::clone(&more));
        std::thread::spawn(move || {
            for mut s in on.incoming().flatten() {
                let (mut got, mut part) = (Vec::new(), [0; 1024]);
                while !got.windows(4).any(|w| w == b"\r\n\r\n") {
                    match s.read(&mut part) {
                        Ok(n) if n > 0 => got.extend(&part[..n]),
                        _ => break,
                    }
                }
                let line = String::from_utf8_lossy(&got).split_whitespace().nth(1).unwrap_or_default().trim_start_matches('/').to_string();
                let file = f.lock().unwrap().get(&line).cloned();
                a.lock().unwrap().push(line);
                let _ = match file {
                    Some(all) => write!(s, "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", all.len() + *m.lock().unwrap()).and_then(|()| s.write_all(&all)),
                    None => write!(s, "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"),
                };
            }
        });
        Self { files, asked, more, place }
    }

    fn put(&self, name: &str, all: &[u8]) {
        self.files.lock().unwrap().insert(name.into(), all.into());
    }

    /// What dev/release.ps1 puts out.
    fn release(&self, pair: &Pair, version: &str, setup: &[u8]) {
        let words = words(version, setup);
        self.put(NEWS, &words);
        self.put(SEAL, hex(&pair.signs(&words)).as_bytes());
        self.put("Meniscus-Setup.exe", setup);
    }

    fn asked(&self) -> Vec<String> {
        std::mem::take(&mut *self.asked.lock().unwrap())
    }
}

fn words(version: &str, setup: &[u8]) -> Vec<u8> {
    let sum = hex(&seal::sha256(setup, u64::MAX).unwrap().0);
    json!({ "version": version, "file": "Meniscus-Setup.exe", "size": setup.len(), "sha256": sum, "notes": "Quicker.\nAnd nicer." }).to_string().into_bytes()
}

#[test]
fn only_a_higher_version_is_newer() {
    for (a, b) in [("0.4.0", "0.3.0"), ("0.3.1", "0.3.0"), ("1.0.0", "0.99.99"), ("0.10.0", "0.9.0")] {
        assert!(newer(a, b) && !newer(b, a), "{a} {b}");
    }
    assert!(!newer("0.3.0", "0.3.0"));
    for odd in ["", "0.4", "0.4.0.1", "v0.4.0", "0.4.0-beta", "9.9.x", "+9.0.0", " 9.0.0", "09.0.0", "9..0", "99999999999.0.0", "-1.0.0"] {
        assert!(!newer(odd, "0.3.0") && !newer("0.4.0", odd), "{odd}");
    }
}

#[test]
fn news_are_read_only_with_our_signature_and_whole() {
    let (ours, theirs) = (Pair::new(), Pair::new());
    let (key, good) = (ours.public(), words("0.4.0", b"a setup"));
    let sig = |pair: &Pair, w: &[u8]| hex(&pair.signs(w)).into_bytes();
    let news = News::read(&good, &sig(&ours, &good), &key).unwrap();
    assert_eq!((news.version.as_str(), news.notes.as_str(), news.size), ("0.4.0", "Quicker. And nicer.", 7));
    assert_eq!(News::read(&good, &sig(&theirs, &good), &key), Err(Wrong::Fake), "another key");
    let changed = String::from_utf8(good.clone()).unwrap().replace("0.4.0", "0.5.0").into_bytes();
    assert_eq!(News::read(&changed, &sig(&ours, &good), &key), Err(Wrong::Fake), "changed after it was signed");
    for none in [&b""[..], b"00", &[0xff; 128]] {
        assert_eq!(News::read(&good, none, &key), Err(Wrong::Fake));
    }
    // Signed, and still nothing that is not as it has to be.
    let odd = |name: &str, to: Value| {
        let mut v: Value = serde_json::from_slice(&good).unwrap();
        v[name] = to;
        let w = v.to_string().into_bytes();
        News::read(&w, &sig(&ours, &w), &key)
    };
    assert!(odd("notes", json!(null)).is_ok_and(|n| n.notes.is_empty()));
    for (name, to) in [
        ("version", json!("newest")),
        ("version", json!(4)),
        ("file", json!(r"..\evil.exe")),
        ("file", json!("a/b.exe")),
        ("file", json!("C:evil.exe")),
        ("file", json!(".exe")),
        ("file", json!("setup.cmd")),
        ("size", json!(0)),
        ("size", json!(MOST + 1)),
        ("size", json!("7")),
        ("sha256", json!("abc")),
    ] {
        assert_eq!(odd(name, to.clone()), Err(Wrong::Fake), "{name} {to}");
    }
}

#[test]
fn a_setup_is_held_only_if_it_is_the_signed_one() {
    let t = Trial::new("held");
    let at = t.0.join("s.exe");
    let news = News::of(&words("0.4.0", b"a setup")).unwrap();
    assert_eq!(news.hold(&at).err(), Some(Wrong::Disk), "not there");
    for (what, is) in [(&b"a setup"[..], None), (b"a Setup", Some(Wrong::Fake)), (b"a setup ", Some(Wrong::Fake)), (b"a set", Some(Wrong::Fake)), (b"", Some(Wrong::Fake))] {
        std::fs::write(&at, what).unwrap();
        assert_eq!(news.hold(&at).err(), is, "{what:?}");
    }
    std::fs::write(&at, b"a setup").unwrap();
    let held = news.hold(&at).unwrap();
    assert!(std::fs::write(&at, b"b setup").is_err() && std::fs::remove_file(&at).is_err() && std::fs::rename(&at, t.0.join("b.exe")).is_err());
    assert!(std::fs::rename(&t.0, t.0.with_extension("away")).is_err(), "nor can its folder be put elsewhere");
    drop(held);
    std::fs::write(&at, b"b setup").unwrap();
}

/// From the question to the setup that runs, with a server on this PC in place of GitHub.
#[test]
fn an_update_from_end_to_end() {
    let (t, ours, server) = (Trial::new("whole"), Pair::new(), Server::new());
    let shelf = t.shelf(&ours);
    assert_eq!(shelf.ask(&server.place), Err(Wrong::Server), "no release yet");

    // This very version, or an older one: nothing is kept, nothing fetched.
    for version in ["0.3.0", "0.2.9"] {
        server.release(&ours, version, b"old");
        assert_eq!(shelf.ask(&server.place), Ok(None));
    }
    assert!(!shelf.at.exists() && !server.asked().contains(&"Meniscus-Setup.exe".to_string()));

    // A program that is there anyway stands in for the setup.
    let setup = std::fs::read(std::env::current_exe().unwrap()).unwrap();
    server.release(&ours, "0.4.0", &setup);
    let news = shelf.ask(&server.place).unwrap().unwrap();
    assert_eq!((shelf.known().as_ref(), shelf.ready()), (Some(&news), None), "known, and not here yet");
    shelf.fetch(&server.place, &news).unwrap();
    assert_eq!(shelf.ready().as_ref(), Some(&news));
    server.asked();
    shelf.fetch(&server.place, &news).unwrap();
    assert!(server.asked().is_empty(), "it is fetched once");
    let mut child = shelf.run(&news, &["--list", "nothing is called this"]).unwrap();
    assert!(child.wait().unwrap().success());

    // Changed on the drive, with the size it had: it does not run, and goes.
    let at = shelf.setup(&news);
    let mut other = setup.clone();
    *other.last_mut().unwrap() ^= 1;
    std::fs::write(&at, &other).unwrap();
    assert_eq!(shelf.run(&news, &[]).err(), Some(Wrong::Fake));
    assert!(!at.exists());
    // So are news that were changed there.
    shelf.fetch(&server.place, &news).unwrap();
    std::fs::write(shelf.at.join(NEWS), words("0.4.0", &other)).unwrap();
    assert_eq!(shelf.known(), None);
    assert_eq!(shelf.run(&news, &[]).err(), Some(Wrong::Fake));
    // Once this version is the one that was fetched, it is no news any more.
    shelf.ask(&server.place).unwrap();
    assert!(shelf.known().is_some() && Shelf { own: "0.4.0", at: shelf.at.clone(), key: shelf.key }.known().is_none());
}

#[test]
fn what_a_server_gives_wrong_is_not_kept() {
    let (t, ours, theirs, server) = (Trial::new("wrong"), Pair::new(), Pair::new(), Server::new());
    let shelf = t.shelf(&ours);
    server.release(&theirs, "0.4.0", b"theirs");
    assert_eq!(shelf.ask(&server.place), Err(Wrong::Fake));
    assert!(!shelf.at.exists());
    server.put(NEWS, &vec![b' '; MOST_NEWS + 1]);
    assert_eq!(shelf.ask(&server.place), Err(Wrong::Server), "far too long");

    server.release(&ours, "0.4.0", b"a setup");
    let news = shelf.ask(&server.place).unwrap().unwrap();
    for (what, is) in [(&b"b setup"[..], Wrong::Fake), (b"a setup that goes on", Wrong::Fake), (b"a set", Wrong::Offline)] {
        server.put("Meniscus-Setup.exe", what);
        assert_eq!(shelf.fetch(&server.place, &news), Err(is), "{what:?}");
    }
    // Cut off on its way.
    server.put("Meniscus-Setup.exe", b"a set");
    *server.more.lock().unwrap() = 2;
    assert_eq!(shelf.fetch(&server.place, &news), Err(Wrong::Offline));
    let left: Vec<_> = std::fs::read_dir(&shelf.at).unwrap().flatten().map(|e| e.file_name()).collect();
    assert_eq!(left.len(), 2, "the news and their signature: {left:?}");
    assert_eq!(shelf.ready(), None);
    // Nobody there at all.
    let gone = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    assert_eq!(shelf.ask(&Place::local(gone)), Err(Wrong::Offline));
}

#[test]
fn it_installs_by_itself_only_while_nobody_is_there() {
    let away = Now { alone: true, tried: false, idle: AWAY, open: false, full: false, busy: false };
    assert!(installs(&away) && AWAY >= Duration::from_secs(600));
    for n in [
        Now { alone: false, ..away.clone() },
        Now { tried: true, ..away.clone() },
        Now { idle: AWAY - Duration::from_secs(1), ..away.clone() },
        Now { open: true, ..away.clone() },
        Now { full: true, ..away.clone() },
        Now { busy: true, ..away.clone() },
    ] {
        assert!(!installs(&n), "{n:?}");
    }
}

#[test]
fn it_asks_after_the_start_and_then_every_six_hours() {
    let t = 1_800_000_000;
    let due = |on, up, first, ago: u64| due(on, up, first, t - ago, t);
    assert!(due(true, SETTLED, true, t) && due(true, SETTLED, true, HOUR) && due(true, SETTLED, false, EVERY));
    // One that starts again and again does not ask each time.
    assert!(!due(true, SETTLED, true, HOUR - 1) && !due(true, SETTLED, false, EVERY - 1));
    assert!(!due(true, SETTLED - Duration::from_secs(1), true, t) && !due(false, SETTLED, true, t));
    assert!(super::due(true, SETTLED, false, t + 5, t), "the clock was set back");
    // Without an answer in an hour.
    let asked = t - (EVERY - HOUR);
    assert!(!super::due(true, SETTLED, false, asked, t + HOUR - 1) && super::due(true, SETTLED, false, asked, t + HOUR));
}

#[test]
fn what_is_remembered_is_read_back() {
    let p = Past { ran: "0.3.0".into(), said: "0.4.0".into(), asked: 7 };
    assert_eq!(Past::of(&p.json()), p);
    assert_eq!(Past::of(&json!(null)), Past::default());
    assert_eq!(Past::of(&json!({ "ran": 3, "asked": "x" })), Past::default());
}

#[test]
fn every_end_has_its_words() {
    for w in Wrong::ALL {
        assert_eq!(Wrong::of(Some(w.code())), w);
        // As long as fits beside its button in the smallest window.
        assert!(w.code() != NEWER && w.words().len() <= 32, "{}", w.words());
    }
    assert_eq!((Wrong::of(None), Wrong::of(Some(101))), (Wrong::Start, Wrong::Start));
}

#[test]
fn a_release_is_looked_at_before_it_goes_out() {
    let (t, ours, theirs) = (Trial::new("verify"), Pair::new(), Pair::new());
    let put = |name: &str, all: &[u8]| std::fs::write(t.0.join(name), all).unwrap();
    let w = words("0.4.0", b"a setup");
    put(NEWS, &w);
    put(SEAL, hex(&ours.signs(&w)).as_bytes());
    put("Meniscus-Setup.exe", b"a setup");
    assert_eq!(verify(&t.0, &ours.public(), "0.4.0"), Ok(()));
    assert_eq!(verify(&t.0, &ours.public(), "0.3.0"), Err(Wrong::Fake), "it says another version than the program has");
    assert_eq!(verify(&t.0, &theirs.public(), "0.4.0"), Err(Wrong::Fake));
    put("Meniscus-Setup.exe", b"b setup");
    assert_eq!(verify(&t.0, &ours.public(), "0.4.0"), Err(Wrong::Fake));
}

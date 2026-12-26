//! What was picked for what was typed, so that it comes first the next time. Old picks fade.
//! A key says what was picked: `a:` an app, `p:` a page, `f:` a file, `c:` an action.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

const MOST: usize = 300;
/// A pick counts half as much after so many days.
const HALF: f32 = 30.0;
/// Below this it was too long ago, or too far from what is typed, to matter.
pub const MATTERS: f32 = 0.2;
/// How much of what was typed is kept.
const LONG: usize = 40;

#[derive(Clone, Debug, PartialEq)]
struct Line {
    weight: f32,
    day: u32,
    query: String,
    key: String,
}

impl Line {
    fn now(&self, day: u32) -> f32 {
        self.weight * 0.5_f32.powf(day.saturating_sub(self.day) as f32 / HALF)
    }
}

/// Kept in the order of what was picked, so that one is found at once.
#[derive(Clone, Default, Debug)]
pub struct Learned(Vec<Line>);

/// As it is kept: folded, on one line, not too long.
fn plain(q: &str) -> String {
    start::search::fold(q.trim()).replace(['\t', '\r', '\n'], " ").chars().take(LONG).collect()
}

impl Learned {
    fn parse(text: &str) -> Self {
        let line = |l: &str| {
            let mut p = l.splitn(4, '\t');
            Some(Line { weight: p.next()?.parse().ok()?, day: p.next()?.parse().ok()?, query: p.next()?.into(), key: p.next()?.into() })
        };
        let mut all: Vec<Line> = text.lines().filter_map(line).take(MOST).collect();
        all.sort_by(|a, b| a.key.cmp(&b.key));
        Self(all)
    }

    fn text(&self) -> String {
        self.0.iter().map(|l| format!("{:.2}\t{}\t{}\t{}\n", l.weight, l.day, l.query, l.key)).collect()
    }

    fn note(&mut self, query: &str, key: &str, day: u32) {
        let query = plain(query);
        if key.contains(['\t', '\r', '\n']) {
            return;
        }
        match self.0.iter_mut().find(|l| l.query == query && l.key == key) {
            Some(l) => (l.weight, l.day) = (l.now(day) + 1.0, day),
            None => {
                let at = self.0.partition_point(|l| l.key.as_str() <= key);
                self.0.insert(at, Line { weight: 1.0, day, query, key: key.into() });
            }
        }
        // The faintest makes room.
        if self.0.len() > MOST {
            self.0.sort_by(|a, b| b.now(day).total_cmp(&a.now(day)).then(b.day.cmp(&a.day)));
            self.0.truncate(MOST);
            self.0.sort_by(|a, b| a.key.cmp(&b.key));
        }
    }

    fn of(&self, key: &str) -> &[Line] {
        let from = self.0.partition_point(|l| l.key.as_str() < key);
        let n = self.0[from..].iter().take_while(|l| l.key == key).count();
        &self.0[from..from + n]
    }

    /// How much these picks of one thing say that it is what is meant by `q`: picked for just this, for a
    /// longer word that begins so, or for a shorter one that it continues.
    fn like(lines: &[Line], q: &str, day: u32) -> f32 {
        let long = |s: &str, n| s.chars().count() >= n;
        let like = |l: &Line| {
            if l.query == q {
                1.0
            } else if long(q, 2) && l.query.starts_with(q) {
                0.6
            } else if long(&l.query, 3) && q.starts_with(&l.query) {
                0.4
            } else {
                0.0
            }
        };
        if q.is_empty() {
            return 0.0;
        }
        lines.iter().map(|l| l.now(day) * like(l)).sum()
    }
}

/// The picks, asked about one thing typed: it is folded once, and nothing is copied per row.
pub struct Picks {
    all: Arc<Learned>,
    query: String,
    day: u32,
}

impl Picks {
    pub fn score(&self, key: &str) -> f32 {
        Learned::like(self.all.of(key), &self.query, self.day)
    }

    /// How often it was picked at all, lately.
    pub fn uses(&self, key: &str) -> f32 {
        self.all.of(key).iter().map(|l| l.now(self.day)).sum()
    }

    /// What the words most likely mean.
    pub fn best(&self) -> Option<&str> {
        let all = self.all.0.chunk_by(|a, b| a.key == b.key).map(|l| (Learned::like(l, &self.query, self.day), l[0].key.as_str()));
        all.filter(|s| s.0 >= MATTERS).max_by(|a, b| a.0.total_cmp(&b.0)).map(|s| s.1)
    }
}

/// What was read when the launcher opened: a pick changes the order only the next time, so that
/// nothing changes places while it goes. None until then: a picture of it learns nothing.
static NOW: Mutex<Option<Arc<Learned>>> = Mutex::new(None);
/// One writer at a time.
static WRITES: Mutex<()> = Mutex::new(());

fn place() -> Option<PathBuf> {
    Some(crate::boot::home()?.join("learned.txt"))
}

fn today() -> u32 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| (d.as_secs() / 86_400) as u32)
}

fn read() -> Learned {
    Learned::parse(&place().and_then(|p| std::fs::read_to_string(p).ok()).unwrap_or_default())
}

fn keep(new: Learned) {
    if let Ok(mut n) = NOW.lock() {
        *n = Some(Arc::new(new));
    }
}

/// Reads it anew: there are new picks, or the window of settings let it be forgotten.
pub fn open() {
    keep(read());
}

/// Writes a pick down, beside the drawing.
pub fn note(query: &str, key: &str) {
    if NOW.lock().is_ok_and(|n| n.is_none()) {
        return;
    }
    let (query, key) = (query.to_string(), key.to_string());
    std::thread::spawn(move || {
        let Ok(_one) = WRITES.lock() else { return };
        let mut all = read();
        all.note(&query, &key, today());
        let Some(to) = place() else { return };
        let _ = crate::config::write_atomic(&to, all.text().as_bytes());
    });
}

/// The picks for what is typed. None of them where they are not to count.
pub fn picks(q: &str, count: bool) -> Picks {
    let all = NOW.lock().ok().filter(|_| count).and_then(|n| n.clone()).unwrap_or_default();
    Picks { all, query: plain(q), day: today() }
}

pub fn forget() {
    if NOW.lock().is_ok_and(|n| n.is_some()) {
        keep(Learned::default());
    }
    if let Some(p) = place() {
        let _ = std::fs::remove_file(p);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    impl Learned {
        fn best(&self, q: &str, day: u32) -> Option<String> {
            Picks { all: Arc::new(self.clone()), query: plain(q), day }.best().map(str::to_string)
        }

        fn uses(&self, key: &str, day: u32) -> f32 {
            Picks { all: Arc::new(self.clone()), query: String::new(), day }.uses(key)
        }
    }

    #[test]
    fn a_pick_holds_for_the_beginning_of_the_word_too() {
        let mut l = Learned::default();
        l.note("Security", "p:threat", 100);
        for q in ["security", "secu", "sec", "se", "securityx"] {
            assert_eq!(l.best(q, 100).as_deref(), Some("p:threat"), "{q}");
        }
        assert_eq!(l.best("s", 100), None);
        assert_eq!(l.best("sound", 100), None);
    }

    #[test]
    fn older_picks_weigh_less_and_go() {
        let mut l = Learned::default();
        for _ in 0..3 {
            l.note("ed", "a:old", 0);
        }
        l.note("ed", "a:new", 90);
        assert_eq!(l.best("ed", 90).as_deref(), Some("a:new"));
        assert!((l.uses("a:old", 90) - 0.375).abs() < 0.01);
        assert_eq!(l.best("ed", 400), None);
    }

    #[test]
    fn it_stays_small_and_is_read_back() {
        let mut l = Learned::default();
        l.note("keep", "a:x", 10);
        l.note("keep", "a:x", 10);
        for n in 0..MOST + 50 {
            l.note(&format!("q{n}"), "a:y", 10);
        }
        assert_eq!(l.0.len(), MOST);
        assert_eq!(l.best("keep", 10).as_deref(), Some("a:x"));
        assert_eq!(Learned::parse(&l.text()).0, l.0);
        assert!(Learned::parse("nonsense\n1\t2\n").0.is_empty());
    }
}

/// Picks that are made up, for measurements and tests: nothing is read or written.
#[cfg(test)]
pub fn made(text: &str) {
    if let Ok(mut n) = NOW.lock() {
        *n = Some(Arc::new(Learned::parse(text)));
    }
}

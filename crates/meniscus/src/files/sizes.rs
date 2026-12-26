//! How much folders hold. Several threads count at once, each folder is told as soon as it is known,
//! and what is known stays known for a while: a folder looked at again has its sizes at once.

use super::folder::{Got, Post};
use std::collections::HashMap;
use std::os::windows::fs::MetadataExt;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering::*};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use windows::Win32::System::Threading::*;

/// A folder whose size nobody asked for, and one that is still being counted.
pub const NONE: u64 = u64::MAX - 1;
pub const SOON: u64 = u64::MAX;

const AT_ONCE: usize = 4;
/// Counted anew after this long; until then what was counted last is shown.
const OLD: Duration = Duration::from_secs(30);

static KNOWN: Mutex<Option<HashMap<String, (u64, Instant)>>> = Mutex::new(None);

pub fn known(path: &str) -> Option<u64> {
    KNOWN.lock().ok()?.as_ref()?.get(path).map(|k| k.0)
}

/// Everything is counted anew when it is looked at next.
pub fn forget() {
    if let Ok(mut all) = KNOWN.lock() {
        *all = None;
    }
}

fn keep(path: &str, size: u64) {
    if let Ok(mut all) = KNOWN.lock() {
        let all = all.get_or_insert_default();
        if all.len() > 20_000 {
            all.clear();
        }
        all.insert(path.to_string(), (size, Instant::now()));
    }
}

/// What is counted together.
struct Count {
    names: Vec<String>,
    /// Folders not looked into yet, each with the one it belongs to. The first one asked for is on top.
    left: Mutex<Vec<(usize, PathBuf)>>,
    /// Of each: how many folders are not done, and the bytes so far.
    each: Vec<(AtomicUsize, AtomicU64)>,
    open: AtomicUsize,
}

impl Count {
    fn new(names: Vec<String>) -> Self {
        let left = names.iter().enumerate().rev().map(|(i, n)| (i, PathBuf::from(n))).collect();
        let each = names.iter().map(|_| (AtomicUsize::new(1), AtomicU64::new(0))).collect();
        Self { left: Mutex::new(left), each, open: AtomicUsize::new(names.len()), names }
    }

    fn work(&self, active: &dyn Fn() -> bool, tell: &dyn Fn(&str, u64)) {
        while active() && self.open.load(Acquire) > 0 {
            let Some((i, dir)) = self.left.lock().ok().and_then(|mut l| l.pop()) else {
                std::thread::sleep(Duration::from_millis(2));
                continue;
            };
            let (mut sum, mut below) = (0, Vec::new());
            for m in std::fs::read_dir(dir).into_iter().flatten().flatten() {
                // It came with the listing: no file is opened. Links lead elsewhere.
                let Ok(d) = m.metadata() else { continue };
                if d.file_attributes() & 0x410 == 0x10 {
                    below.push((i, m.path()));
                } else {
                    sum += d.file_size();
                }
            }
            let (more, bytes) = &self.each[i];
            bytes.fetch_add(sum, AcqRel);
            more.fetch_add(below.len(), AcqRel);
            if let (false, Ok(mut l)) = (below.is_empty(), self.left.lock()) {
                l.extend(below);
            }
            if more.fetch_sub(1, AcqRel) == 1 {
                let all = bytes.load(Acquire);
                keep(&self.names[i], all);
                tell(&self.names[i], all);
                self.open.fetch_sub(1, AcqRel);
            }
        }
    }
}

/// Counts these for as long as `now` is still `turn`.
pub fn count(paths: Vec<String>, turn: u64, now: Arc<AtomicU64>, post: Post) {
    let old = |p: &String| KNOWN.lock().ok().and_then(|k| Some(k.as_ref()?.get(p)?.1.elapsed() > OLD)).unwrap_or(true);
    let paths: Vec<String> = paths.into_iter().filter(old).collect();
    if paths.is_empty() {
        return;
    }
    let all = Arc::new(Count::new(paths));
    for _ in 0..AT_ONCE {
        let (all, now, post) = (all.clone(), now.clone(), post.clone());
        std::thread::spawn(move || {
            // SAFETY: only this thread: it gives way to everything the user does.
            unsafe {
                let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_LOWEST);
            }
            all.work(&|| now.load(Relaxed) == turn, &|path, n| post.give(Got::Weight(turn, path.to_string(), n)));
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_that_lies_below_counts_once() {
        let dir = std::env::temp_dir().join(format!("meniscus-sizes-{}", std::process::id()));
        for (d, n) in [("a/b/c", 100), ("a/d", 7), ("e", 0)] {
            std::fs::create_dir_all(dir.join(d)).unwrap();
            for i in 0..n {
                std::fs::write(dir.join(d).join(format!("{i}")), vec![1; i]).unwrap();
            }
        }
        let names: Vec<String> = ["a", "e"].iter().map(|n| dir.join(n).to_string_lossy().into_owned()).collect();
        let all = Count::new(names.clone());
        let told = Mutex::new(Vec::new());
        std::thread::scope(|s| {
            for _ in 0..4 {
                s.spawn(|| all.work(&|| true, &|p, n| told.lock().unwrap().push((p.to_string(), n))));
            }
        });
        let mut told = told.into_inner().unwrap();
        told.sort();
        assert_eq!(told, [(names[0].clone(), 4950 + 21), (names[1].clone(), 0)]);
        assert_eq!(known(&names[0]), Some(4971));
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// `cargo test -p desk drive_is_counted -- --ignored --nocapture`
    #[test]
    #[ignore = "reads the whole drive"]
    fn drive_is_counted() {
        let names: Vec<String> = std::fs::read_dir(r"C:\").unwrap().flatten().filter(|e| e.metadata().is_ok_and(|m| m.file_attributes() & 0x410 == 0x10)).map(|e| e.path().to_string_lossy().into_owned()).collect();
        let all = Count::new(names);
        let from = Instant::now();
        std::thread::scope(|s| {
            for _ in 0..AT_ONCE {
                s.spawn(|| all.work(&|| true, &|p, n| println!("{:6} ms {:8} MB {p}", from.elapsed().as_millis(), n >> 20)));
            }
        });
    }
}

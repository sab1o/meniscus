//! The index of file names (`seek`), as the launcher and the Files windows ask it: there while somebody
//! searches, and written anew by a program of its own that ends when it is done.

use seek::Index;
use std::process::Command;
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// For a program that only writes the index anew.
pub const WRITE: &str = "--index";

static INDEX: Mutex<Option<Index>> = Mutex::new(None);
static ASKED: Mutex<Option<Instant>> = Mutex::new(None);
static TOLD: Mutex<Option<Instant>> = Mutex::new(None);
/// When the index last took in what changed.
static TAKEN: Mutex<Option<Instant>> = Mutex::new(None);

/// Writes it anew, unless that was just begun.
pub fn write() {
    // A test would start itself.
    if cfg!(test) {
        return;
    }
    let mut told = TOLD.lock().unwrap_or_else(|e| e.into_inner());
    if told.is_some_and(|t| t.elapsed() < Duration::from_secs(60)) {
        return;
    }
    *told = Some(Instant::now());
    if let Ok(exe) = std::env::current_exe() {
        let _ = Command::new(exe).arg(WRITE).spawn();
    }
}

/// Asks the index as the drives are now. None while there is none yet.
pub fn ask<R>(what: impl FnOnce(&Index) -> R) -> Option<R> {
    *ASKED.lock().unwrap_or_else(|e| e.into_inner()) = Some(Instant::now());
    let mut slot = INDEX.lock().unwrap_or_else(|e| e.into_inner());
    // Not at every letter: what changed a moment ago can wait that long.
    let mut taken = TAKEN.lock().unwrap_or_else(|e| e.into_inner());
    match &mut *slot {
        Some(index) if taken.is_none_or(|t| t.elapsed() >= Duration::from_secs(1)) => index.refresh(),
        Some(_) => return Some(found(slot.as_ref()?, what)),
        none => *none = Index::open(),
    }
    *taken = Some(Instant::now());
    let Some(index) = &*slot else {
        write();
        return None;
    };
    Some(found(index, what))
}

fn found<R>(index: &Index, what: impl FnOnce(&Index) -> R) -> R {
    let out = what(index);
    if index.old() {
        write();
    }
    out
}

/// Nobody searched for a moment. The index stays, so that the next question only takes in what changed: opened
/// anew it takes 5 MB and 15 ms, used again hardly any. For one that was due to be written anew the new one is
/// opened now, while nobody waits. True when that was so.
pub fn doze() -> bool {
    let mut slot = INDEX.lock().unwrap_or_else(|e| e.into_inner());
    let old = slot.as_ref().is_some_and(Index::old);
    if old {
        // First: a file that is in use cannot be tidied away.
        *slot = None;
        *slot = Index::open();
        *TAKEN.lock().unwrap_or_else(|e| e.into_inner()) = Some(Instant::now());
    }
    old
}

/// Nobody searches any more: nothing is held on to.
pub fn rest() {
    let had = INDEX.lock().unwrap_or_else(|e| e.into_inner()).take();
    if had.is_some() {
        drop(had);
        render::settle();
    }
}

/// The same when nobody asked for a while. Waits for that, so only on a thread with nothing else to do.
pub fn rest_soon() {
    const WHILE: Duration = Duration::from_secs(20);
    std::thread::sleep(WHILE);
    if ASKED.lock().unwrap_or_else(|e| e.into_inner()).is_none_or(|t| t.elapsed() >= WHILE) {
        rest();
    }
}

/// A made-up one, for measurements.
#[cfg(test)]
pub fn put(index: Index) {
    *INDEX.lock().unwrap_or_else(|e| e.into_inner()) = Some(index);
}

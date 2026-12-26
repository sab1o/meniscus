//! Where a frame's CPU time goes, by part, for the measurement of `--shots .../cpu`. Parts may lie within one
//! another: the time of the inner one is not counted for the outer one. Off, it costs one look at a flag.

use std::cell::RefCell;
use std::sync::atomic::{AtomicBool, Ordering};

static ON: AtomicBool = AtomicBool::new(false);

windows_core::link!("kernel32.dll" "system" fn QueryThreadCycleTime(thread: isize, cycles: *mut u64) -> i32);

/// The processor cycles this thread has run for: nothing of what it waited.
pub fn cycles() -> u64 {
    let mut c = 0;
    // SAFETY: -2 stands for the thread that asks; the result is a local.
    unsafe { QueryThreadCycleTime(-2, &mut c) };
    c
}

/// A part's name, its cycles and how often it was entered.
pub type Total = (&'static str, u64, u32);

#[derive(Default)]
struct State {
    at: u64,
    inside: Vec<usize>,
    totals: Vec<Total>,
}

impl State {
    /// What ran since the last change belongs to the innermost part.
    fn charge(&mut self) {
        let now = cycles();
        if let Some(&i) = self.inside.last() {
            self.totals[i].1 += now - self.at;
        }
        self.at = now;
    }

    fn enter(&mut self, name: &'static str) {
        self.charge();
        let i = self.totals.iter().position(|t| t.0 == name).unwrap_or_else(|| {
            self.totals.push((name, 0, 0));
            self.totals.len() - 1
        });
        self.totals[i].2 += 1;
        self.inside.push(i);
    }
}

thread_local! {
    static STATE: RefCell<State> = RefCell::default();
}

/// Counts for `name` until it is dropped.
pub struct Part(bool);

pub fn part(name: &'static str) -> Part {
    let on = ON.load(Ordering::Relaxed);
    if on {
        STATE.with_borrow_mut(|s| s.enter(name));
    }
    Part(on)
}

impl Drop for Part {
    fn drop(&mut self) {
        if self.0 {
            STATE.with_borrow_mut(|s| {
                s.charge();
                s.inside.pop();
            });
        }
    }
}

pub fn start() {
    STATE.set(State::default());
    ON.store(true, Ordering::Relaxed);
}

/// What was counted since [`start`], and stops counting.
pub fn take() -> Vec<Total> {
    ON.store(false, Ordering::Relaxed);
    STATE.take().totals
}

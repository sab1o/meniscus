//! The caret of every field and of Notepad: when it is lit, and when its window has to draw it again. It blinks
//! for some seconds after the last key and then stays lit, as Windows' own does: a window that waits in the
//! background draws nothing.

use std::cell::Cell;
use std::time::Instant;
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::WindowsAndMessaging::{KillTimer, SetTimer};

/// So long it is lit, and so long it is not, in milliseconds.
const HALF: u128 = 530;
/// After so many of them it stays lit. An even number: it ends lit.
const HALVES: u128 = 10;

thread_local! {
    /// The caret drawn in this frame changes after so many milliseconds.
    static DUE: Cell<Option<u32>> = const { Cell::new(None) };
}

/// Whether a caret that stands since then is lit, and how long it stays as it is; None: from now on.
fn at(stood: u128) -> (bool, Option<u32>) {
    let n = stood / HALF;
    (n >= HALVES || n.is_multiple_of(2), (n < HALVES).then(|| (HALF - stood % HALF) as u32))
}

/// Whether to draw a caret that stands where it does since then. `still`: it does not blink.
pub fn lit(since: Instant, still: bool) -> bool {
    if still {
        return true;
    }
    let (lit, due) = at(since.elapsed().as_millis());
    DUE.set(due);
    lit
}

/// After every frame of a window: its timer `id` comes when the caret in it changes, or never.
pub fn next(hwnd: HWND, id: usize) {
    // SAFETY: a timer of the caller's own window.
    unsafe {
        match DUE.take() {
            // A little late rather than a little early, when nothing would have changed.
            Some(ms) => drop(SetTimer(Some(hwnd), id, ms + 8, None)),
            None => drop(KillTimer(Some(hwnd), id)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_blinks_after_a_key_and_then_stays() {
        assert_eq!(at(0), (true, Some(530)));
        assert_eq!(at(600), (false, Some(460)));
        assert_eq!(at(1_060), (true, Some(530)));
        assert_eq!(at(5_299), (false, Some(1)), "the last time it is dark");
        assert_eq!(at(5_300), (true, None));
        assert_eq!(at(900_000), (true, None), "a window left open draws nothing");
    }
}

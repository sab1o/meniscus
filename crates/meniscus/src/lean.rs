//! Memory is handed back once a program of ours has come to rest: what was needed to open something lies
//! about unused afterwards, and Windows only takes it when it runs out itself.

use std::cell::Cell;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering::Relaxed};
use windows::Win32::Foundation::HWND;
use windows::Win32::System::Memory::*;
use windows::Win32::System::ProcessStatus::*;
use windows::Win32::System::SystemInformation::GetTickCount;
use windows::Win32::System::Threading::{GetCurrentProcess, SetProcessWorkingSetSize};
use windows::Win32::UI::WindowsAndMessaging::{KillTimer, SetTimer};

/// So long after something was drawn it is looked at. What an animation needed is several times what a panel that
/// stands open needs, and the first frame after it pays 1.5 ms for what it takes back.
const REST: u32 = 400;
/// So long after it was handed back, what came back by itself is what is needed all the time.
const KNOWN: u32 = 3_000;
/// A frame that moved this short a time ago says that something is on its way.
const MOVES: u32 = 150;
/// Below this there is nothing to win.
const LITTLE: u64 = 3 << 19;

/// When the last frame of something moving was drawn.
static MOVED: AtomicU32 = AtomicU32::new(0);
/// The window draws again and again by itself, as one that shows what is measured: it needs its pages back at once,
/// and keeps them at least so long. 0: it does not.
static STEADY: AtomicU32 = AtomicU32::new(0);
const KEEPS: u32 = 5_000;
/// A film needs the same ones for each picture, all of its time.
const FILM: u32 = 3_600_000;
/// When memory was handed back last at all.
static LAST: AtomicU32 = AtomicU32::new(0);

/// When memory was handed back, until the next look; and what is needed while nothing is opened.
static SHED: AtomicU32 = AtomicU32::new(0);
static NEEDS: AtomicU64 = AtomicU64::new(0);
/// It was handed back a second time in this rest: what tidies up once all is still brought some of it back.
static TWICE: AtomicBool = AtomicBool::new(false);

thread_local! {
    /// The timer that waits, and when it comes.
    static WAITS: Cell<Option<(usize, u32)>> = const { Cell::new(None) };
}

/// Every window says so after each frame. Costs nothing while something moves, and one timer afterwards: no
/// frames, no timer.
pub fn drew(moving: bool) {
    // SAFETY: a number.
    let now = unsafe { GetTickCount() };
    if moving {
        MOVED.store(now, Relaxed);
    }
    look(REST);
}

/// Says whether this process shows figures that change by themselves.
pub fn steady(on: bool) {
    STEADY.store(if on { KEEPS } else { 0 }, Relaxed);
}

/// Says whether it plays a film.
pub fn plays(on: bool) {
    STEADY.store(if on { FILM } else { 0 }, Relaxed);
}

/// Something large was let go of just now: it is looked at once what moves has come to rest, not after [`REST`].
pub fn soon() {
    look(700);
}

/// What is needed all the time is not known any more. Learned while something was just being loaded it is far too
/// much, and all that is held afterwards would seem to be in use.
fn forget() {
    NEEDS.store(0, Relaxed);
    TWICE.store(false, Relaxed);
}

/// Whether nothing moved for a while.
pub fn still() -> bool {
    // SAFETY: a number.
    unsafe { GetTickCount() }.wrapping_sub(MOVED.load(Relaxed)) > REST
}

/// The same from a thread beside the windows, once work nobody waited for is done: at once, unless something moves.
pub fn aside() {
    forget();
    if still() && !short() {
        shed();
    }
}

fn look(after: u32) {
    // SAFETY: a number.
    let due = unsafe { GetTickCount() }.wrapping_add(after);
    let waits = WAITS.get();
    if waits.is_some_and(|w| !before(due, w.1)) {
        return;
    }
    // SAFETY: timers of this thread: the one that would come too late goes, and the new one is ended by itself
    // the first time it comes.
    let id = unsafe {
        if let Some((late, _)) = waits {
            let _ = KillTimer(None, late);
        }
        SetTimer(None, 0, after, Some(rested))
    };
    WAITS.set((id != 0).then_some((id, due)));
}

/// Whether one time of the system's counter, which begins anew after 49 days, comes before another.
fn before(a: u32, b: u32) -> bool {
    a.wrapping_sub(b) > u32::MAX / 2
}

unsafe extern "system" fn rested(_: HWND, _: u32, id: usize, now: u32) {
    // SAFETY: the timer that called.
    let _ = unsafe { KillTimer(None, id) };
    WAITS.set(None);
    if now.wrapping_sub(MOVED.load(Relaxed)) < MOVES {
        return look(300);
    }
    match SHED.load(Relaxed) {
        0 => {}
        shed_at => match since(now, shed_at, MOVED.load(Relaxed)) {
            Since::Early(rest) => return look(rest),
            Since::Nothing if STEADY.load(Relaxed) == 0 && holds() > LITTLE && !short() && !TWICE.swap(true, Relaxed) => {
                shed();
                SHED.store(now.max(1), Relaxed);
                LAST.store(now.max(1), Relaxed);
                return look(KNOWN);
            }
            Since::Nothing => {
                // What came back is what is really used, and is left where it is.
                NEEDS.store(holds(), Relaxed);
                return SHED.store(0, Relaxed);
            }
            Since::Something => {
                SHED.store(0, Relaxed);
                TWICE.store(false, Relaxed);
            }
        },
    }
    let wait = left(now, LAST.load(Relaxed), STEADY.load(Relaxed));
    if wait > 0 {
        return look(wait);
    }
    if worth(holds(), NEEDS.load(Relaxed)) && !short() {
        TWICE.store(false, Relaxed);
        shed();
        SHED.store(now.max(1), Relaxed);
        LAST.store(now.max(1), Relaxed);
        look(REST);
    }
}

/// How long is still to be waited before memory is handed back again, when it was at `last`; 0: never yet.
fn left(now: u32, last: u32, keeps: u32) -> u32 {
    if last != 0 { keeps.saturating_sub(now.wrapping_sub(last)) } else { 0 }
}

#[derive(Debug, PartialEq)]
enum Since {
    /// Nothing was opened.
    Nothing,
    Something,
    /// Too soon to say: another thread of ours handed back a moment ago. So long is still to be waited.
    Early(u32),
}

/// What went on since memory was handed back at `shed_at`, when something moved last at `moved`.
fn since(now: u32, shed_at: u32, moved: u32) -> Since {
    let rested = now.wrapping_sub(shed_at);
    if before(shed_at, moved) {
        Since::Something
    } else if rested < KNOWN - 500 {
        Since::Early(KNOWN - rested)
    } else {
        Since::Nothing
    }
}

/// Whether handing back pays: only what is clearly more than is used all the time.
fn worth(holds: u64, needs: u64) -> bool {
    holds > LITTLE && holds > needs + needs / 3 + (1 << 20)
}

/// What this process has in memory for itself alone.
pub fn holds() -> u64 {
    let mut m = PROCESS_MEMORY_COUNTERS_EX2 { cb: size_of::<PROCESS_MEMORY_COUNTERS_EX2>() as u32, ..Default::default() };
    // SAFETY: a query into a local of the size told. An older Windows does not know it: then nothing is known.
    let _ = unsafe { GetProcessMemoryInfo(GetCurrentProcess(), (&raw mut m).cast(), m.cb) };
    m.PrivateWorkingSetSize as u64
}

/// What Windows keeps room for, in RAM or not.
pub fn commits() -> u64 {
    let mut m = PROCESS_MEMORY_COUNTERS_EX2 { cb: size_of::<PROCESS_MEMORY_COUNTERS_EX2>() as u32, ..Default::default() };
    // SAFETY: a query into a local of the size told.
    let _ = unsafe { GetProcessMemoryInfo(GetCurrentProcess(), (&raw mut m).cast(), m.cb) };
    m.PrivateUsage as u64
}

/// Memory is short on this PC: what is handed back now may be written to the disk, and ours would wait for it
/// the next time something opens.
fn short() -> bool {
    use windows::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
    let mut m = MEMORYSTATUSEX { dwLength: size_of::<MEMORYSTATUSEX>() as u32, ..Default::default() };
    // SAFETY: fills a local of the size told.
    unsafe { GlobalMemoryStatusEx(&mut m) }.is_ok() && m.dwMemoryLoad >= 88
}

/// Opening a panel touches 15 MB, each frame of it only 2: beyond this the rest is handed back on the way.
const MUCH: u64 = 10 << 20;
/// Not more often than this, or the same pages would come and go.
const APART: u32 = 300;
/// When that was last.
static CUT: AtomicU32 = AtomicU32::new(0);

/// After each frame of the dock while something moves. Beside the drawing: the next frame pays for the pages it
/// still needs.
pub fn cut() {
    // SAFETY: a number.
    let now = unsafe { GetTickCount() };
    if now.wrapping_sub(CUT.load(Relaxed)) < APART || crate::replay::joined() || holds() <= MUCH || short() {
        return;
    }
    CUT.store(now, Relaxed);
    crate::helper::soon(|| {
        // SAFETY: asks Windows to take the pages of this process until they are touched again.
        let _ = unsafe { SetProcessWorkingSetSize(GetCurrentProcess(), usize::MAX, usize::MAX) };
    });
}

/// A panel is on its way out: what is needed without one shows at the next rest.
pub fn closes() {
    forget();
}

/// Hands back at once: free pages of the heaps for good, and those that nobody touches until they are.
pub fn shed() {
    // The film that is kept, and what makes it, is needed sixty times a second.
    if crate::replay::joined() {
        return render::settle();
    }
    // HEAP_OPTIMIZE_RESOURCES_INFORMATION: its version and no flags.
    let all = [1u32, 0];
    // SAFETY: a struct of the size told, for all heaps of this process; the second asks Windows to take the
    // pages of this process until they are touched again.
    unsafe {
        let _ = HeapSetInformation(None, HeapOptimizeResources, Some((&raw const all).cast()), size_of_val(&all));
        let _ = SetProcessWorkingSetSize(GetCurrentProcess(), usize::MAX, usize::MAX);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_what_is_not_used_is_handed_back() {
        let mb = |n: u64| n << 20;
        assert!(worth(mb(40), 0), "after opening something");
        assert!(!worth(mb(1), 0), "too little to bother");
        assert!(!worth(mb(13), mb(12)), "it is used all the time");
        assert!(worth(mb(30), mb(12)), "something was opened since");
    }

    #[test]
    fn what_was_learned_at_a_bad_moment_does_not_stay() {
        // Learned while the search was being loaded: 9 MB seemed to be in use at every rest from then on.
        NEEDS.store(8 << 20, Relaxed);
        assert!(!worth(9 << 20, NEEDS.load(Relaxed)));
        forget();
        assert!(worth(9 << 20, NEEDS.load(Relaxed)), "after the next panel");
    }

    #[test]
    fn a_look_that_is_wanted_sooner_does_not_wait_for_the_late_one() {
        assert!(before(1_700, 8_000), "let go of something 1 s after the first frame");
        assert!(!before(9_000, 8_000) && !before(8_000, 8_000), "one frame after another changes nothing");
        assert!(before(u32::MAX - 100, 500) && !before(500, u32::MAX - 100), "over the end of the counter");
    }

    #[test]
    fn what_is_needed_is_known_after_a_whole_rest() {
        assert_eq!(since(18_000, 10_000, 9_000), Since::Nothing);
        assert_eq!(since(18_000, 10_000, 12_000), Since::Something, "opened after it");
        // The dock's own timer, 300 ms after the thread of a screenshot emptied the program.
        assert_eq!(since(10_300, 10_000, 9_000), Since::Early(2_700));
        assert_eq!(since(7_000, u32::MAX - 1_000, u32::MAX - 2_000), Since::Nothing, "over the end of the counter");
    }

    #[test]
    fn a_window_that_draws_every_second_keeps_what_it_needs() {
        assert_eq!(left(9_000, 0, KEEPS), 0, "once, after opening");
        assert_eq!(left(12_000, 10_000, KEEPS), 3_000);
        assert_eq!(left(80_000, 10_000, KEEPS), 0);
        assert_eq!(left(15_000, 10_000, 0), 0, "the dock hands back whenever it rests");
    }

    #[test]
    fn what_lay_about_is_gone_and_comes_back_whole() {
        let mut lies = vec![7u8; 24 << 20];
        let before = holds();
        shed();
        let after = holds();
        assert!(before > mb(20) && after < before / 2, "{before} -> {after}");
        lies[12 << 20] += 1;
        assert!(lies.iter().map(|b| *b as u64).sum::<u64>() == 7 * lies.len() as u64 + 1);
        fn mb(n: u64) -> u64 {
            n << 20
        }
    }
}

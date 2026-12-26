//! Something that is done to files and can take a while: how far it is, and a way to end it. The
//! window it was started in shows it.

use crate::files::folder::{Got, Post, bytes};
use render::glass::Canvas;
use render::glass::board::Pane;
use render::glass::recipe::Recipe;
use std::cell::RefCell;
use std::io::{Read, Result};
use std::os::windows::io::{FromRawHandle, OwnedHandle};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::time::{Duration, Instant};
use ui::ink::faded;
use ui::{Icon, Rect, Side, Ui, Weight, id, point};
use windows::Win32::System::Threading::{CreateEventW, OpenEventW, SYNCHRONIZATION_SYNCHRONIZE};

pub struct Job {
    pub n: u64,
    pub title: String,
    since: Instant,
    /// Bytes, or steps of another kind where `plain` is not set.
    done: AtomicU64,
    all: AtomicU64,
    pub plain: AtomicBool,
    stop: AtomicBool,
    /// A test's: what does it waits at its first progress until the test says.
    #[cfg(test)]
    pub hold: bool,
    /// Whether what does it can wait in the middle.
    pausable: AtomicBool,
    /// Since when it waits, and how long it has waited before.
    held: Mutex<(Option<Instant>, Duration)>,
    freed: Condvar,
    over: AtomicBool,
    /// Another program does it, which nothing here can end: its card can only be put away.
    fixed: AtomicBool,
    hidden: AtomicBool,
    /// When the window was last told, in ms since the beginning.
    told: AtomicU64,
    post: Post,
}

/// There while any of our programs has a job: each holds it open. The setup looks for it too.
const WORK: windows_core::PCWSTR = windows_core::w!("Local\\meniscus.work");

fn work() -> Option<OwnedHandle> {
    // SAFETY: an event nobody waits for, owned from here on.
    unsafe { CreateEventW(None, true, false, WORK).ok().map(|h| OwnedHandle::from_raw_handle(h.0)) }
}

/// Whether any of our programs has one.
pub fn any() -> bool {
    // SAFETY: a look for the event, owned and so closed at once.
    unsafe { OpenEventW(SYNCHRONIZATION_SYNCHRONIZE, false, WORK).map(|h| OwnedHandle::from_raw_handle(h.0)).is_ok() }
}

/// Ends the job when what does it is through, however it ended.
pub struct Running(pub Arc<Job>, #[allow(dead_code)] Option<OwnedHandle>);

impl Drop for Running {
    fn drop(&mut self) {
        self.0.over.store(true, Relaxed);
        self.0.post.give(Got::Step);
    }
}

#[cfg(test)]
thread_local! {
    /// Jobs started by this thread are held open.
    pub static HOLD: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

thread_local! {
    static NOW: RefCell<Option<Arc<Job>>> = const { RefCell::new(None) };
}

impl Job {
    pub fn start(title: String, post: &Post) -> Running {
        static N: AtomicU64 = AtomicU64::new(1);
        let new = |v| AtomicU64::new(v);
        let job = Arc::new(Self {
            n: N.fetch_add(1, Relaxed),
            title,
            since: Instant::now(),
            done: new(0),
            all: new(0),
            plain: AtomicBool::new(true),
            stop: AtomicBool::new(false),
            #[cfg(test)]
            hold: HOLD.get(),
            pausable: AtomicBool::new(false),
            held: Mutex::default(),
            freed: Condvar::new(),
            over: AtomicBool::new(false),
            fixed: AtomicBool::new(false),
            hidden: AtomicBool::new(false),
            told: new(0),
            post: post.clone(),
        });
        post.give(Got::Job(job.clone()));
        Running(job, work())
    }

    pub fn set(&self, done: u64, all: u64) {
        self.done.store(done, Relaxed);
        self.all.store(all, Relaxed);
        self.tell();
    }

    /// Often enough for a bar that moves, and no more.
    fn tell(&self) {
        let now = self.since.elapsed().as_millis() as u64;
        let told = self.told.load(Relaxed);
        if now >= told + 40 && self.told.compare_exchange(told, now, Relaxed, Relaxed).is_ok() {
            self.post.give(Got::Step);
        }
    }

    /// So much more of it is done.
    pub fn add(&self, done: u64) {
        self.done.fetch_add(done, Relaxed);
        self.tell();
    }

    pub fn cannot_end(&self) {
        self.fixed.store(true, Relaxed);
    }

    /// Its card is not to be seen any more: it is through, or was put away.
    pub fn is_gone(&self) -> bool {
        self.is_over() || self.hidden.load(Relaxed)
    }

    /// What the cross of its card does.
    fn cross(&self) {
        if self.fixed.load(Relaxed) { self.hidden.store(true, Relaxed) } else { self.end() }
    }

    pub fn can_pause(&self) {
        self.pausable.store(true, Relaxed);
    }

    pub fn pausable(&self) -> bool {
        self.pausable.load(Relaxed)
    }

    fn held(&self) -> MutexGuard<'_, (Option<Instant>, Duration)> {
        self.held.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn paused(&self) -> bool {
        self.held().0.is_some()
    }

    pub fn pause(&self, on: bool) {
        let mut held = self.held();
        match (on, held.0) {
            (true, None) => held.0 = Some(Instant::now()),
            (false, Some(since)) => *held = (None, held.1 + since.elapsed()),
            _ => {}
        }
        drop(held);
        self.freed.notify_all();
    }

    /// Sleeps while it is paused. False once it was ended.
    pub fn goes_on(&self) -> bool {
        let _held = self.freed.wait_while(self.held(), |h| h.0.is_some() && !self.ended()).unwrap_or_else(|e| e.into_inner());
        !self.ended()
    }

    /// The time it has worked, without the time it waited.
    pub fn worked(&self) -> f32 {
        let held = self.held();
        (self.since.elapsed() - held.1 - held.0.map_or(Duration::ZERO, |s| s.elapsed())).as_secs_f32()
    }

    pub fn end(&self) {
        self.stop.store(true, Relaxed);
        // Who waits must not miss it.
        drop(self.held());
        self.freed.notify_all();
    }

    pub fn ended(&self) -> bool {
        self.stop.load(Relaxed)
    }

    pub fn is_over(&self) -> bool {
        self.over.load(Relaxed)
    }

    pub fn seconds(&self) -> f32 {
        self.since.elapsed().as_secs_f32()
    }

    pub fn bytes(&self) -> (u64, u64) {
        (self.done.load(Relaxed), self.all.load(Relaxed))
    }

    /// From 0 to 1, once it is known how much there is to do.
    pub fn part(&self) -> Option<f32> {
        let (done, all) = self.bytes();
        (all > 0).then(|| (done as f64 / all as f64).min(1.0) as f32)
    }
}

/// How long it still takes, from how long it took so far.
pub fn left(part: f32, seconds: f32) -> Option<String> {
    if part < 0.02 || seconds < 1.5 {
        return None;
    }
    let s = (seconds / part * (1.0 - part)).round() as u64;
    Some(match s {
        0..=1 => "almost done".into(),
        2..=59 => format!("{s} s left"),
        60..=3599 => format!("{} min left", (s + 30) / 60),
        _ => format!("{} h {} min left", s / 3600, s % 3600 / 60),
    })
}

/// How large the card of a job is.
pub const CARD: (f32, f32) = (316.0, 82.0);

/// A card for each job that has gone on for `after` seconds, stacked upwards from `floor` with their
/// right edge at `right`. `under`: what their glass bends where the window has nothing of its own.
/// Gives where the cards are and where the next one above them would end. A job that is over and
/// whose card is gone leaves `jobs`.
pub fn cards(ui: &Ui, jobs: &mut Vec<Arc<Job>>, under: Option<&Canvas>, right: f32, floor: f32, after: f32) -> (Vec<Rect>, f32) {
    let b = ui.board.bounds();
    let (mut y, mut stand) = (floor, Vec::new());
    jobs.retain(|job| {
        let key = id(("job", job.n));
        let part = job.part();
        // What is through in a moment needs no card.
        let on = !job.is_gone() && job.seconds() > after;
        let seen = ui.spring_from(key, 0, 0.0, if on { 1.0 } else { 0.0 }, 0.28, 1.0).clamp(0.0, 1.0);
        if seen < 0.01 {
            return !job.is_gone();
        }
        let stands = ui.spring_from(key, 1, b.bottom() - y, b.bottom() - y, 0.3, 0.9);
        let r = Rect::new(right - CARD.0, b.bottom() - stands - CARD.1 + 14.0 * (1.0 - seen), CARD.0, CARD.1);
        y -= (CARD.1 + 10.0) * seen;
        stand.push(r);
        glass(ui, under, r, seen);
        let (text, second) = (faded(ui.ink.text, seen), faded(ui.ink.text, 0.68 * seen));
        // Room for the second button where it can wait.
        let room = if job.pausable() { 98.0 } else { 66.0 };
        if job.pausable() {
            let (icon, says) = if job.paused() { (Icon::Play, "Go on") } else { (Icon::Pause, "Pause") };
            if round(ui, key.with("pause"), r, 56.0, seen, icon, says) {
                job.pause(!job.paused());
                ui.go_on(true);
            }
        }
        let fixed = job.fixed.load(Relaxed);
        if close(ui, key.with("end"), r, seen, if fixed { "Hide" } else { "Stop" }) {
            job.cross();
            ui.go_on(true);
        }
        let line = Rect::new(r.x + 18.0, r.y + 12.0, r.w - room, 24.0);
        // Beside two buttons the title has the room; the bar and the sizes say how far it is.
        let (say, wide) = part.filter(|_| !job.ended() && !job.pausable()).map_or((String::new(), 0.0), |p| (format!("{:.0}%", p * 100.0), 44.0));
        let title = if job.ended() { "Stopping\u{2026}" } else if job.paused() { "Paused" } else { &job.title };
        ui.paint.text(Rect { w: line.w - wide, ..line }, title, 15.0, Weight::Bold, Side::Left, text);
        ui.paint.text(line, &say, 13.5, Weight::Medium, Side::Right, second);
        let bar = Rect::new(r.x + 18.0, r.y + 45.0, r.w - 36.0, 4.0);
        ui.paint.plate(bar, 2.0, faded(ui.ink.track, seen));
        match part {
            Some(p) => {
                let p = ui.spring_from(key, 2, 0.0, if job.is_over() && !job.ended() { 1.0 } else { p }, 0.25, 1.0).clamp(0.0, 1.0);
                ui.paint.plate(Rect { w: (bar.w * p).max(4.0), ..bar }, 2.0, faded(ui.ink.lit, seen));
            }
            None => {
                // Not known yet: a piece of it wanders along.
                let at = (job.worked() * 0.7).fract() * 1.4 - 0.4;
                let (from, to) = (at.max(0.0), (at + 0.4).min(1.0));
                ui.paint.plate(Rect::new(bar.x + bar.w * from, bar.y, (bar.w * (to - from)).max(4.0), bar.h), 2.0, faded(ui.ink.lit, seen));
                ui.go_on(true);
            }
        }
        let (done, all) = job.bytes();
        let mut about = if fixed { "Keeps going when you hide this".into() } else if all == 0 { "Getting ready".into() } else if job.plain.load(Relaxed) { format!("{} of {}", bytes(done.min(all)), bytes(all)) } else { String::new() };
        // How fast, for bytes that are counted here.
        let worked = job.worked();
        if job.pausable() && !job.paused() && done > 0 && worked > 1.0 {
            about = format!("{about}  \u{b7}  {}/s", bytes((done as f32 / worked) as u64));
        }
        if let Some(left) = part.filter(|_| !job.paused()).and_then(|p| left(p, worked)) {
            about = if about.is_empty() { left } else { format!("{about}  \u{b7}  {left}") };
        }
        ui.paint.text(Rect::new(r.x + 18.0, r.y + 54.0, r.w - 36.0, 20.0), &about, 12.5, Weight::Regular, Side::Left, second);
        true
    });
    (stand, y)
}

/// The pane of such a card.
pub fn glass(ui: &Ui, under: Option<&Canvas>, r: Rect, seen: f32) {
    let pane = Pane { look: Recipe::panel(ui.tone()), opacity: seen, ..Pane::new(r, 22.0, ui.tone()) };
    let _ = ui.board.pane(&match under {
        Some(u) => pane.over(u),
        None => pane,
    });
}

/// The round button in the corner of such a card. True when it was clicked.
pub fn close(ui: &Ui, key: ui::Id, r: Rect, seen: f32, says: &str) -> bool {
    round(ui, key, r, 24.0, seen, Icon::Close, says)
}

/// One so far from the right edge.
fn round(ui: &Ui, key: ui::Id, r: Rect, inset: f32, seen: f32, icon: Icon, says: &str) -> bool {
    let x = Rect::around(point(r.right() - inset, r.y + 24.0), 28.0, 28.0);
    let t = ui.touch(key, x);
    ui.paint.disc(x.center(), 13.0, faded(ui.ink.fill, seen));
    ui.paint.disc(x.center(), 13.0, faded(ui.ink.hover, t.wash * seen));
    ui.paint.icon(x.center(), icon, 11.0, faded(ui.ink.text, seen), 0.0);
    ui.hint(&t, says, x);
    t.clicked
}

/// What `f` does on this thread counts for `job`.
pub fn within<R>(job: Option<Arc<Job>>, f: impl FnOnce() -> R) -> R {
    let was = NOW.replace(job);
    let r = f();
    NOW.set(was);
    r
}

pub fn current() -> Option<Arc<Job>> {
    NOW.with_borrow(Clone::clone)
}

/// There is so much more to do.
pub fn more(bytes: u64) {
    NOW.with_borrow(|j| j.as_ref().map(|j| j.all.fetch_add(bytes, Relaxed)));
}

/// So much more is done. An error once the user ended it.
pub fn did(bytes: u64) -> Result<()> {
    NOW.with_borrow(|j| {
        let Some(j) = j else { return Ok(()) };
        if j.ended() {
            return Err(std::io::Error::other("ended"));
        }
        j.done.fetch_add(bytes, Relaxed);
        j.tell();
        Ok(())
    })
}

/// Is at `done` of `all`.
pub fn at(done: u64, all: u64) {
    NOW.with_borrow(|j| j.as_ref().map(|j| j.set(done, all)));
}

/// Counts what is read from it.
pub struct Counted<R>(pub R);

impl<R: Read> Read for Counted<R> {
    fn read(&mut self, buf: &mut [u8]) -> Result<usize> {
        let n = self.0.read(buf)?;
        did(n as u64)?;
        Ok(n)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_counts_and_ends() {
        let (send, got) = std::sync::mpsc::channel();
        let run = Job::start("Copying".into(), &Post { to: 0, send });
        let job = run.0.clone();
        let copy = |words: &[u8]| within(Some(job.clone()), || std::io::copy(&mut Counted(words), &mut std::io::sink()));
        within(Some(job.clone()), || more(8));
        assert_eq!(job.part(), Some(0.0));
        copy(b"four").unwrap();
        assert_eq!(job.part(), Some(0.5));
        job.end();
        assert!(copy(b"four").is_err() && !job.is_over());
        drop(run);
        assert!(job.is_over() && got.try_iter().count() >= 2);
        // Without a job nothing is counted, and nothing ends.
        assert!(did(9).is_ok() && current().is_none());
    }

    #[test]
    fn the_card_of_what_cannot_be_ended_is_put_away() {
        let (send, _got) = std::sync::mpsc::channel();
        let run = Job::start("Uninstalling".into(), &Post { to: 0, send });
        run.0.cannot_end();
        assert!(!run.0.is_gone());
        run.0.cross();
        assert!(run.0.is_gone() && !run.0.ended() && !run.0.is_over());
    }

    #[test]
    fn what_is_left() {
        assert_eq!(left(0.5, 1.0), None);
        assert_eq!(left(0.5, 10.0).unwrap(), "10 s left");
        assert_eq!(left(0.1, 60.0).unwrap(), "9 min left");
    }
}

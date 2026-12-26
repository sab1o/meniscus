//! What is behind an open menu, as it changes. Windows wakes us when something there does; nothing is asked
//! while nothing moves. Our glass is part of the screen that is watched, so it steps out of pictures of the
//! screen for as long as something moves behind it, and comes back right after.

use render::Device;
use render::glass::{Eyes, Piece, Watch};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, Weak};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{HWND, LPARAM, RECT, WPARAM};
use windows::Win32::System::Performance::QueryPerformanceCounter;
use windows::Win32::UI::WindowsAndMessaging::{IsWindow, PostMessageW, SetWindowDisplayAffinity, WDA_EXCLUDEFROMCAPTURE, WDA_NONE};

/// So long nothing moved: the glass is part of pictures again.
const RESTS: Duration = Duration::from_millis(180);
/// No more pictures than this: a screen can show more than the eye sees through frosted glass.
const PACE: Duration = Duration::from_millis(5);
/// What the window is told: there is a new picture; it is to draw once; all has come to rest.
pub const NEW: usize = 2;
pub const DRAW: usize = 3;
pub const REST: usize = 4;
/// A frame this soon after one of ours was drawn may be ours.
const OURS: u64 = 40;
/// So long after a change that was no doubt one, those that may be ours count too.
const BOTH: Duration = Duration::from_millis(40);

#[derive(Default)]
struct Shared {
    /// The box looked at, in screen pixels, while something is open.
    area: Mutex<Option<RECT>>,
    wake: Condvar,
    piece: Mutex<Option<Arc<Piece>>>,
    told: AtomicBool,
    gone: AtomicBool,
    /// The pointer is near: something may be opened any moment.
    near: AtomicBool,
    /// It cannot be watched: the window looks for itself.
    blind: AtomicBool,
    drew: AtomicU64,
    /// When it last drew for a reason of its own, and when a panel was last on its way.
    moves: AtomicU64,
    opens: AtomicU64,
}

pub struct Eye(Arc<Shared>);

/// What looking needs, while no eye looks: one for all screens, as something is open on one of them at a time. It is
/// kept between openings: anew it takes 20 ms, used again 1 ms. After a while without any it goes, and is made
/// again when the pointer comes near: a second device takes 15 MB of a driver's.
static READY: Mutex<Option<Eyes>> = Mutex::new(None);
/// So long after the last look, or after the pointer was near.
const KEEPS: Duration = Duration::from_secs(20);

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

fn now() -> u64 {
    static SINCE: std::sync::LazyLock<Instant> = std::sync::LazyLock::new(Instant::now);
    SINCE.elapsed().as_millis() as u64 + 1000
}

/// Of how many screens the pointer is near the dock.
static NEAR: AtomicU32 = AtomicU32::new(0);
/// How many look now, all that there are, and when a key went down that may open something.
static LOOK: AtomicU32 = AtomicU32::new(0);
static EYES: Mutex<Vec<Weak<Shared>>> = Mutex::new(Vec::new());
static KEY: AtomicU64 = AtomicU64::new(0);

/// The Windows key went down: what looking needs is made now, as making it while a panel opens may take a frame of it.
/// From any thread.
pub fn ahead() {
    if LOOK.load(Relaxed) > 0 {
        return;
    }
    KEY.store(now(), Relaxed);
    crate::helper::soon(|| {
        lock(&EYES).retain(|e| {
            let Some(s) = e.upgrade() else { return false };
            let _area = lock(&s.area);
            s.wake.notify_one();
            true
        });
    });
}

/// How many want a window of ours out of pictures of the screen: those others take, too, as a screen that is shared.
static OUT: Mutex<Vec<(isize, u32)>> = Mutex::new(Vec::new());

impl Eye {
    /// `glass` is the window left out of the pictures; `to` hears of each new one with `message`.
    pub fn open(dev: &Device, screen: RECT, glass: HWND, to: HWND, message: u32) -> Self {
        let shared = Arc::new(Shared::default());
        lock(&EYES).push(Arc::downgrade(&shared));
        let (dev, s, glass, to) = (dev.clone(), shared.clone(), glass.0 as isize, to.0 as isize);
        let made = std::thread::Builder::new().name("eye".into()).spawn(move || {
            while let Some(first) = waits(&s, &dev) {
                LOOK.fetch_add(1, Relaxed);
                let ready = lock(&READY).take();
                let own = ready.map_or_else(|| Eyes::new(&dev), Ok);
                let eyes = own.as_ref().ok().cloned();
                let seen = own.and_then(|own| Watch::of(&dev, own, screen)).and_then(|mut w| watch(&s, &mut w, first, screen, glass, (to, message)));
                if seen.is_ok() {
                    *lock(&READY) = eyes;
                } else {
                    s.blind.store(true, Relaxed);
                    *lock(&s.area) = None;
                }
                *lock(&s.piece) = None;
                LOOK.fetch_sub(1, Relaxed);
            }
        });
        shared.blind.store(made.is_err(), Relaxed);
        Self(shared)
    }

    /// What to look at from now on. None: nothing. False when it cannot.
    pub fn at(&self, area: Option<RECT>) -> bool {
        if self.0.blind.load(Relaxed) {
            return false;
        }
        let mut was = lock(&self.0.area);
        if *was != area {
            *was = area;
            self.0.wake.notify_one();
        }
        true
    }

    /// The pointer came near, or left.
    pub fn near(&self, near: bool) {
        if self.0.near.swap(near, Relaxed) != near {
            if near { NEAR.fetch_add(1, Relaxed) } else { NEAR.fetch_sub(1, Relaxed) };
            // Under the lock: who is about to wait must not miss it.
            let _area = lock(&self.0.area);
            self.0.wake.notify_one();
        }
    }

    /// The window drew.
    pub fn drew(&self) {
        self.0.drew.store(now(), Relaxed);
    }

    /// The frame just drawn moves something of the window's own, and maybe a panel on its way.
    pub fn moves(&self, opens: bool) {
        self.0.moves.store(now(), Relaxed);
        if opens {
            self.0.opens.store(now(), Relaxed);
        }
    }

    /// Something new was opened: a screen that could not be watched before may be now.
    pub fn again(&self) {
        self.0.blind.store(false, Relaxed);
    }

    /// The newest picture.
    pub fn piece(&self) -> Option<Arc<Piece>> {
        self.0.told.store(false, Relaxed);
        lock(&self.0.piece).clone()
    }
}

impl Drop for Eye {
    fn drop(&mut self) {
        self.near(false);
        self.0.gone.store(true, Relaxed);
        self.at(None);
        self.0.wake.notify_one();
    }
}

/// Sleeps until there is something to look at, and has what that needs ready once the pointer was near.
/// None: the window is gone.
fn waits(s: &Shared, dev: &Device) -> Option<RECT> {
    let mut area = lock(&s.area);
    let mut tried = false;
    loop {
        if s.gone.load(Relaxed) {
            return None;
        }
        if area.is_some() {
            return *area;
        }
        let near = s.near.load(Relaxed);
        if (near || now().saturating_sub(KEY.load(Relaxed)) < 1000) && !tried {
            drop(area);
            // Under its lock: two docks made ready at once wait for one.
            let mut ready = lock(&READY);
            if ready.is_none() {
                *ready = Eyes::new(dev).ok();
            }
            drop(ready);
            tried = true;
            area = lock(&s.area);
            continue;
        }
        if near || lock(&READY).is_none() {
            area = s.wake.wait(area).unwrap_or_else(|e| e.into_inner());
        } else {
            let (back, slept) = s.wake.wait_timeout(area, KEEPS).unwrap_or_else(|e| e.into_inner());
            area = back;
            // Not while something moves: it would wait for the driver.
            if slept.timed_out() && area.is_none() && NEAR.load(Relaxed) == 0 && crate::lean::still() {
                drop(area);
                let eyes = lock(&READY).take();
                if let Some(eyes) = eyes {
                    eyes.end();
                    dev.trim();
                    crate::lean::aside();
                }
                area = lock(&s.area);
            }
        }
        tried = false;
    }
}

fn touches(a: RECT, b: RECT) -> bool {
    a.left < b.right && b.left < a.right && a.top < b.bottom && b.top < a.bottom
}

/// Whether what changed at `at` concerns `area`. Our glass is as large as the screen, and drawing it changes all
/// of that at once: `ours` says that it was drawn a moment ago.
fn matters(at: &[RECT], area: RECT, screen: RECT, ours: bool) -> bool {
    at.iter().any(|r| touches(*r, area) && !(ours && *r == screen))
}

/// The glass, out of pictures of the screen for as long as this lives.
pub struct Out(isize);

impl Out {
    /// None where Windows does not let it: then a picture would show the glass itself.
    pub fn new(glass: isize) -> Option<Self> {
        let mut out = lock(&OUT);
        match out.iter_mut().find(|o| o.0 == glass) {
            Some(o) => o.1 += 1,
            None => {
                // SAFETY: a window of this process.
                unsafe { SetWindowDisplayAffinity(HWND(glass as _), WDA_EXCLUDEFROMCAPTURE) }.ok()?;
                out.push((glass, 1));
            }
        }
        crate::window::LOOKING.fetch_add(1, Relaxed);
        Some(Self(glass))
    }
}

impl Drop for Out {
    fn drop(&mut self) {
        let mut out = lock(&OUT);
        crate::window::LOOKING.fetch_sub(1, Relaxed);
        let Some(i) = out.iter().position(|o| o.0 == self.0) else { return };
        out[i].1 -= 1;
        if out[i].1 > 0 {
            return;
        }
        out.swap_remove(i);
        let glass = HWND(self.0 as _);
        // Left out by a fault, it would be missing in every shared screen from then on.
        for again in 0..4 {
            // SAFETY: a window of this process, or none any more.
            if unsafe { SetWindowDisplayAffinity(glass, WDA_NONE).is_ok() || !IsWindow(Some(glass)).as_bool() } {
                return;
            }
            std::thread::sleep(Duration::from_millis(5 << again));
        }
    }
}

fn watch(s: &Shared, w: &mut Watch, first: RECT, screen: RECT, glass: isize, to: (isize, u32)) -> windows_core::Result<()> {
    let mut area = first;
    // Since when the glass is out, and whether a picture was taken without it.
    let mut out: Option<(Out, i64, bool)> = None;
    let (mut moved, mut taken) = (Instant::now(), Instant::now());
    let tell = |what| {
        // SAFETY: a post without pointers.
        let _ = unsafe { PostMessageW(Some(HWND(to.0 as _)), to.1, WPARAM(what), LPARAM(0)) };
    };
    loop {
        let changed = w.next(if out.is_some() { 25 } else { 250 })?;
        let Some(goal) = *lock(&s.area) else { return Ok(()) };
        // A screenshot is being taken: with the glass.
        if crate::snip::frozen() {
            if out.take().is_some() {
                s.drew.store(now(), Relaxed);
            }
            continue;
        }
        // Another place is looked at anew where the glass is out already; else the window took a photo of it.
        let elsewhere = std::mem::replace(&mut area, goal) != goal;
        let ours = now() - s.drew.load(Relaxed) < OURS;
        let news = changed.as_ref().is_some_and(|c| matters(&c.at, area, screen, ours));
        // Drawn in one frame with ours, a change cannot be told from it: while something moves it is one.
        let mixed = !news && changed.as_ref().is_some_and(|c| matters(&c.at, area, screen, false));
        let both = mixed && moved.elapsed() < BOTH;
        // While we move ourselves, every frame is such a one, and a page scrolled meanwhile would stand still. We
        // draw anyway then, so each counts: always while a panel opens, else where something moved already.
        let since = if out.is_some() { &s.moves } else { &s.opens };
        let news = news || mixed && now() - since.load(Relaxed) < OURS;
        if news {
            moved = Instant::now();
        }
        match &mut out {
            None if news => {
                let mut since = 0;
                s.drew.store(now(), Relaxed);
                let Some(gone) = Out::new(glass) else { continue };
                // SAFETY: a number.
                let _ = unsafe { QueryPerformanceCounter(&mut since) };
                out = Some((gone, since, false));
                // Where nothing else moves, no frame without the glass would come.
                tell(DRAW);
            }
            None => {}
            Some((_, since, clean)) => {
                if let Some(c) = &changed
                    && c.when >= *since
                    && (news || both || elsewhere || !*clean)
                {
                    *clean = true;
                    let old = lock(&s.piece).clone();
                    let piece = w.take(area, old)?;
                    *lock(&s.piece) = Some(piece);
                    w.let_go();
                    if !s.told.swap(true, Relaxed) {
                        tell(NEW);
                    }
                    std::thread::sleep(PACE.saturating_sub(taken.elapsed()));
                    taken = Instant::now();
                } else if moved.elapsed() > RESTS {
                    out = None;
                    s.drew.store(now(), Relaxed);
                    tell(REST);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// However many look at once, and in whatever order they end, the glass is back in pictures after the last.
    #[test]
    fn the_glass_is_back_in_pictures_after_the_last_look() {
        use windows::Win32::UI::WindowsAndMessaging::{CreateWindowExW, DestroyWindow, GetWindowDisplayAffinity, WINDOW_EX_STYLE, WS_POPUP};
        let how = |h: HWND| {
            let mut a = 0;
            // SAFETY: a window of this test.
            unsafe { GetWindowDisplayAffinity(h, &mut a) }.unwrap();
            a
        };
        // SAFETY: a window that is never shown.
        let h = unsafe { CreateWindowExW(WINDOW_EX_STYLE(0), windows_core::w!("STATIC"), None, WS_POPUP, 0, 0, 10, 10, None, None, None, None) }.unwrap();
        let g = h.0 as isize;
        let (a, b) = (Out::new(g).unwrap(), Out::new(g).unwrap());
        assert_eq!(how(h), WDA_EXCLUDEFROMCAPTURE.0);
        drop(a);
        assert_eq!(how(h), WDA_EXCLUDEFROMCAPTURE.0, "one still looks");
        // On another thread, as photos do.
        std::thread::spawn(move || drop(b)).join().unwrap();
        assert_eq!(how(h), WDA_NONE.0);
        let late = Out::new(g).unwrap();
        // SAFETY: as above.
        unsafe { DestroyWindow(h) }.unwrap();
        drop(late);
        assert!(Out::new(g).is_none(), "a window that is gone");
        assert!(!lock(&OUT).iter().any(|o| o.0 == g));
    }

    /// What it costs to be ready to look.
    #[test]
    #[ignore = "a measurement"]
    fn what_being_ready_holds() {
        let dev = Device::new().unwrap();
        let mb = |a: u64, b: u64| (b as f64 - a as f64) / 1048576.0;
        for _ in 0..3 {
            let (before, t) = (crate::lean::holds(), std::time::Instant::now());
            let eyes = Eyes::new(&dev).unwrap();
            let (ms, with) = (t.elapsed().as_secs_f64() * 1000.0, crate::lean::holds());
            drop(eyes);
            std::thread::sleep(Duration::from_millis(300));
            println!("ready in {ms:.1} ms, holds {:.1} MB, still {:.1} MB once let go of", mb(before, with), mb(before, crate::lean::holds()));
        }
        // From nothing, as when a panel is opened after a rest: made anew, against kept and only used again.
        let commit = || crate::lean::commits() as f64 / 1048576.0;
        crate::lean::shed();
        let (before, c) = (crate::lean::holds(), commit());
        let mut eyes = Eyes::new(&dev).ok();
        println!("after a rest: made anew takes {:.1} MB, commits {:.1} MB", mb(before, crate::lean::holds()), commit() - c);
        let screen = RECT { left: 0, top: 0, right: 1920, bottom: 1080 };
        for kept in [false, true, true] {
            crate::lean::shed();
            let (before, t) = (crate::lean::holds(), std::time::Instant::now());
            let own = if kept { eyes.clone().unwrap() } else { Eyes::new(&dev).unwrap() };
            let mut w = Watch::of(&dev, own, screen).unwrap();
            let ms = t.elapsed().as_secs_f64() * 1000.0;
            let ready = crate::lean::holds();
            for _ in 0..5 {
                let _ = w.next(50);
            }
            println!("kept {kept}: watches after {ms:.1} ms, took {:.1} MB, {:.1} MB with some frames", mb(before, ready), mb(before, crate::lean::holds()));
        }
        for _ in 0..3 {
            let was = commit();
            if let Some(eyes) = eyes.take() {
                eyes.end();
            }
            dev.trim();
            std::thread::sleep(Duration::from_millis(200));
            let without = commit();
            let t = std::time::Instant::now();
            eyes = Eyes::new(&dev).ok();
            println!("ended: commits {was:.1} MB, then {without:.1} MB; made again in {:.1} ms, {:.1} MB", t.elapsed().as_secs_f64() * 1000.0, commit());
        }
    }

    #[test]
    fn our_own_drawing_is_no_news() {
        let r = |left, top, right, bottom| RECT { left, top, right, bottom };
        let (screen, area) = (r(0, 0, 1920, 1080), r(1400, 0, 1920, 1000));
        assert!(!matters(&[screen], area, screen, true));
        assert!(matters(&[screen], area, screen, false), "a game or a film fills it too");
        assert!(matters(&[screen, r(0, 40, 1920, 1000)], area, screen, true));
        assert!(!matters(&[r(0, 0, 1400, 1080)], area, screen, false), "beside it");
        assert!(!matters(&[], area, screen, false));
    }
}

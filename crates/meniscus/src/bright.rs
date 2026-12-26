//! How bright each screen is. A monitor that listens (DDC/CI, or a laptop's own panel) is told by a
//! thread of its own, since one such call takes tens of milliseconds; one that does not is dimmed by
//! a black pane of ours over it, which is only there while it dims. Either walks to a new value.

use std::sync::Mutex;
use std::sync::mpsc::{RecvTimeoutError, Sender, channel};
use std::time::{Duration, Instant};
use windows::Win32::Devices::Display::*;
use windows::Win32::Foundation::{CloseHandle, COLORREF, HANDLE, HWND, LPARAM, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{BLACK_BRUSH, EnumDisplayMonitors, GetStockObject, HBRUSH, HDC, HMONITOR};
use windows::Win32::Storage::FileSystem::{CreateFileW, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING};
use windows::Win32::System::IO::DeviceIoControl;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows_core::{BOOL, w};

use render::style;

/// The monitor's own setting for brightness.
const LIGHT: u8 = 0x10;
/// Writes wear the monitor's memory a little: so far apart at least, the last one always made.
const APART: Duration = Duration::from_millis(66);
/// The darkest our pane makes a screen: how much of it is left to see is the rest of 255.
const DARKEST: f32 = 0.8 * 255.0;
/// The longest walk to a new value: about eight writes.
const WALK: Duration = Duration::from_millis(8 * 66);
/// What one write covers at least, so that a small change takes fewer of them.
const STRIDE: f32 = 0.04;
/// A wish so soon after the last one is from a hand that still moves the slider.
const HAND: Duration = Duration::from_millis(150);
/// A monitor is told once the hand has rested this long on the slider: told of every move on the way it answers
/// unevenly, and the light jitters.
const SETTLES: Duration = Duration::from_millis(120);
/// The timer of our pane, only there while it changes.
const GLIDE: usize = 1;
const FRAME: Duration = Duration::from_millis(15);

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum How {
    /// By our pane.
    #[default]
    Dim,
    Ddc,
    /// The panel of a laptop.
    Lcd,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Screen {
    /// Where it stands, in pixels: left, top, right, bottom.
    pub at: [i32; 4],
    pub level: f32,
    pub how: How,
}

/// As last read, from left to right. Kept, so that the slider is there at once.
static SCREENS: Mutex<Vec<Screen>> = Mutex::new(Vec::new());
static WORKER: Mutex<Option<Sender<Job>>> = Mutex::new(None);

enum Job {
    /// Read them all, then tell this window.
    Read(isize, u32),
    Set([i32; 4], f32),
}

pub fn screens() -> Vec<Screen> {
    SCREENS.lock().map(|s| s.clone()).unwrap_or_default()
}

/// On its way from one level to another. It goes by the clock, so that all screens arrive together,
/// however long each of them takes to be told.
#[derive(Clone, Copy, Debug)]
struct Walk {
    from: f32,
    to: f32,
    /// Where it stands.
    now: f32,
    begun: Instant,
    ends: Instant,
    wished: Option<Instant>,
}

impl Walk {
    fn new(level: f32, t: Instant) -> Self {
        Walk { from: level, to: level, now: level, begun: t, ends: t, wished: None }
    }

    /// From where it stands to the newest wish. While the hand still moves the time left stays as it
    /// was: the walk catches up with it, and from then on goes along.
    fn wish(&mut self, to: f32, t: Instant, still: bool) {
        let lasts = if still {
            Duration::ZERO
        } else if self.wished.is_some_and(|w| t.saturating_duration_since(w) < HAND) {
            self.ends.saturating_duration_since(t)
        } else {
            WALK.mul_f32(((to - self.now).abs() / (8.0 * STRIDE)).min(1.0))
        };
        *self = Walk { from: self.now, to, now: self.now, begun: t, ends: t + lasts, wished: Some(t) };
    }

    /// The next value, if the one after it comes `ahead` from now.
    fn step(&mut self, t: Instant, ahead: Duration) -> f32 {
        let (gone, lasts) = (t.saturating_duration_since(self.begun) + ahead, self.ends - self.begun);
        self.now = if gone >= lasts { self.to } else { self.from + (self.to - self.from) * gone.div_duration_f32(lasts) };
        self.now
    }

    fn rests(&self) -> bool {
        self.now == self.to
    }
}

/// What was wished of the monitors while the hand still moves.
#[derive(Default)]
struct Later {
    wishes: Vec<([i32; 4], f32)>,
    due: Option<Instant>,
}

impl Later {
    fn wish(&mut self, at: [i32; 4], v: f32, t: Instant) {
        self.wishes.push((at, v));
        self.due = Some(t + SETTLES);
    }

    /// The last wish for each screen, once the hand rests.
    fn settled(&mut self, t: Instant) -> Vec<([i32; 4], f32)> {
        if self.due.take_if(|d| t >= *d).is_none() {
            return Vec::new();
        }
        newest(std::mem::take(&mut self.wishes))
    }

    fn nap(&self, t: Instant) -> Option<Duration> {
        self.due.map(|d| d.saturating_duration_since(t))
    }
}

fn send(job: Job) {
    let Ok(mut worker) = WORKER.lock() else { return };
    let tx = worker.get_or_insert_with(|| {
        let (tx, rx) = channel::<Job>();
        std::thread::spawn(move || {
            let mut held: Vec<Held> = Vec::new();
            let mut read = None;
            let mut later = Later::default();
            loop {
                // Sleeps until something is wished, until the hand rests, or until a screen is due.
                let t = Instant::now();
                let first = match wait(&held, read.is_some() && later.due.is_none(), t).into_iter().chain(later.nap(t)).min() {
                    None => rx.recv().map_err(|_| RecvTimeoutError::Disconnected),
                    Some(t) => rx.recv_timeout(t),
                };
                if matches!(first, Err(RecvTimeoutError::Disconnected)) {
                    return;
                }
                for job in first.into_iter().chain(rx.try_iter()) {
                    match job {
                        Job::Read(to, msg) => read = Some((to, msg)),
                        Job::Set(at, v) => later.wish(at, v, Instant::now()),
                    }
                }
                for (at, v) in later.settled(Instant::now()) {
                    if let Some(h) = held.iter_mut().find(|h| h.at == at) {
                        // The hand rests: a walk of its own, not the end of the last one.
                        h.walk.wished = None;
                        h.walk.wish(v, Instant::now(), !style::motion());
                    }
                }
                for h in &mut held {
                    h.step(Instant::now());
                }
                // Not in the middle of a walk: what is read then is not what was wished.
                if later.due.is_none()
                    && wait(&held, true, Instant::now()) == Some(Duration::ZERO)
                    && held.iter().all(|h| h.walk.rests())
                    && let Some((to, msg)) = read.take()
                {
                    held = look();
                    // SAFETY: a post without pointers to our own window, which may be gone.
                    let _ = unsafe { PostMessageW(Some(HWND(to as _)), msg, WPARAM(0), LPARAM(0)) };
                }
            }
        });
        tx
    });
    let _ = tx.send(job);
}

/// How long the thread may sleep: till the first screen on its way is due, or till all of them have
/// taken in their last value if they are `to_read`. For good if there is nothing to do.
fn wait(held: &[Held], to_read: bool, t: Instant) -> Option<Duration> {
    let due = |h: &Held| h.next.saturating_duration_since(t);
    let walks = held.iter().filter(|h| !h.walk.rests()).map(due).min();
    walks.or_else(|| to_read.then(|| held.iter().map(due).max().unwrap_or_default()))
}

/// Of many wishes for a screen only the last counts.
fn newest(all: Vec<([i32; 4], f32)>) -> Vec<([i32; 4], f32)> {
    let mut out: Vec<([i32; 4], f32)> = Vec::new();
    for wish in all {
        out.retain(|o| o.0 != wish.0);
        out.push(wish);
    }
    out
}

/// Reads them all anew, then posts `msg`.
pub fn read(hwnd: HWND, msg: u32) {
    send(Job::Read(hwnd.0 as isize, msg));
}

/// Sets one screen, 0 to 1. Called on the thread that draws: a pane of ours belongs to it.
pub fn set(at: [i32; 4], level: f32) {
    let level = level.clamp(0.0, 1.0);
    let Ok(mut all) = SCREENS.lock() else { return };
    let Some(s) = all.iter_mut().find(|s| s.at == at) else { return };
    s.level = level;
    let how = s.how;
    drop(all);
    if how == How::Dim { dim(at, level, Instant::now(), !style::motion()) } else { send(Job::Set(at, level)) }
}

/// How thick the pane is for a level.
fn shade(level: f32) -> u8 {
    ((1.0 - level.clamp(0.0, 1.0)) * DARKEST).round() as u8
}

/// A screen that can be told: a monitor that answered and its full setting, or the laptop's panel.
struct Held {
    at: [i32; 4],
    handle: Option<HANDLE>,
    most: u32,
    walk: Walk,
    /// What it was told last, and when it may be told again.
    told: u32,
    next: Instant,
}

impl Held {
    fn new(at: [i32; 4], handle: Option<HANDLE>, now: u32, most: u32) -> Self {
        let t = Instant::now();
        Held { at, handle, most, walk: Walk::new(now as f32 / most as f32, t), told: now, next: t }
    }

    /// Goes on if it is time to, and gives what the screen has to be told, unless it is that already.
    fn due(&mut self, t: Instant) -> Option<u32> {
        if self.walk.rests() || t < self.next {
            return None;
        }
        self.next = t + APART;
        let v = (self.walk.step(t, APART) * self.most as f32).round() as u32;
        (std::mem::replace(&mut self.told, v) != v).then_some(v)
    }

    fn step(&mut self, t: Instant) {
        match (self.due(t), self.handle) {
            // SAFETY: a handle of our own.
            (Some(v), Some(h)) => drop(unsafe { SetVCPFeature(h, LIGHT, v) }),
            (Some(v), None) => set_panel(v as u8),
            (None, _) => {}
        }
    }
}

impl Drop for Held {
    fn drop(&mut self) {
        if let Some(h) = self.handle {
            // SAFETY: a handle of our own.
            let _ = unsafe { DestroyPhysicalMonitor(h) };
        }
    }
}

fn places() -> Vec<(HMONITOR, [i32; 4])> {
    unsafe extern "system" fn one(m: HMONITOR, _: HDC, r: *mut RECT, to: LPARAM) -> BOOL {
        // SAFETY: `to` is the caller's list, `r` the monitor's place.
        unsafe {
            let r = *r;
            (*(to.0 as *mut Vec<(HMONITOR, [i32; 4])>)).push((m, [r.left, r.top, r.right, r.bottom]));
        }
        true.into()
    }
    let mut out: Vec<(HMONITOR, [i32; 4])> = Vec::new();
    // SAFETY: the callback runs within the call.
    let _ = unsafe { EnumDisplayMonitors(None, None, Some(one), LPARAM(&raw mut out as isize)) };
    out.sort_by_key(|m| (m.1[0], m.1[1]));
    out
}

/// What a monitor says of its brightness over its cable.
fn asked(handle: HANDLE) -> Option<(u32, u32)> {
    let (mut now, mut most) = (0, 0);
    // SAFETY: a query into locals.
    let done = unsafe { GetVCPFeatureAndVCPFeatureReply(handle, LIGHT, None, &mut now, Some(&mut most)) };
    (done != 0 && most > 0).then_some((now, most))
}

fn physical(m: HMONITOR) -> Vec<HANDLE> {
    let mut n = 0;
    // SAFETY: queries into locals of the size told.
    unsafe {
        if GetNumberOfPhysicalMonitorsFromHMONITOR(m, &mut n).is_err() {
            return Vec::new();
        }
        let mut all = vec![PHYSICAL_MONITOR::default(); n as usize];
        if GetPhysicalMonitorsFromHMONITOR(m, &mut all).is_err() {
            return Vec::new();
        }
        all.into_iter().map(|p| p.hPhysicalMonitor).collect()
    }
}

/// Reads every screen into [`SCREENS`], and gives the monitors that can be told.
fn look() -> Vec<Held> {
    let (mut held, mut out) = (Vec::new(), Vec::new());
    let mut lcd = panel_level();
    let before = screens();
    for (m, at) in places() {
        let mut screen = None;
        for handle in physical(m) {
            match asked(handle).filter(|_| screen.is_none()) {
                Some((now, most)) => {
                    held.push(Held::new(at, Some(handle), now, most));
                    screen = Some(Screen { at, level: now as f32 / most as f32, how: How::Ddc });
                }
                // SAFETY: a handle of our own, not wanted.
                None => drop(unsafe { DestroyPhysicalMonitor(handle) }),
            }
        }
        out.push(screen.unwrap_or_else(|| match lcd.take() {
            Some(now) => {
                held.push(Held::new(at, None, now, 100));
                Screen { at, level: now as f32 / 100.0, how: How::Lcd }
            }
            // Ours stays as it was left.
            None => Screen { at, level: before.iter().find(|s| s.at == at && s.how == How::Dim).map_or(1.0, |s| s.level), how: How::Dim },
        }));
    }
    if let Ok(mut all) = SCREENS.lock() {
        keep(&mut out, &before, &all);
        *all = out;
    }
    held
}

/// What was wished while the screens were read counts, not what they said.
fn keep(read: &mut [Screen], before: &[Screen], now: &[Screen]) {
    let level = |all: &[Screen], at| all.iter().find(|s| s.at == at).map(|s| s.level);
    for s in read {
        let wish = level(now, s.at);
        if wish != level(before, s.at) {
            s.level = wish.unwrap_or(s.level);
        }
    }
}

const QUERY_PANEL: u32 = 0x0023_0498;
const SET_PANEL: u32 = 0x0023_049c;

/// Asks or tells the laptop's own panel.
fn panel(code: u32, give: &[u8], take: &mut [u8]) -> bool {
    // SAFETY: a handle of our own, and buffers of the sizes told.
    unsafe {
        let Ok(h) = CreateFileW(w!(r"\\.\LCD"), 0, FILE_SHARE_READ | FILE_SHARE_WRITE, None, OPEN_EXISTING, Default::default(), None) else { return false };
        let mut got = 0;
        let done = DeviceIoControl(h, code, Some(give.as_ptr().cast()), give.len() as u32, Some(take.as_mut_ptr().cast()), take.len() as u32, Some(&mut got), None);
        let _ = CloseHandle(h);
        done.is_ok()
    }
}

fn panel_level() -> Option<u32> {
    // Which of the two counts, on the mains, on the battery: all in percent.
    let mut out = [0u8; 3];
    panel(QUERY_PANEL, &[], &mut out).then(|| u32::from(if out[0] == 2 { out[2] } else { out[1] }))
}

fn set_panel(v: u8) {
    panel(SET_PANEL, &[3, v, v], &mut []);
}

/// A pane of ours, and how thick it is.
struct Pane {
    at: [i32; 4],
    hwnd: HWND,
    walk: Walk,
    shade: u8,
}

thread_local! {
    static PANES: std::cell::RefCell<Vec<Pane>> = const { std::cell::RefCell::new(Vec::new()) };
}

unsafe extern "system" fn pane_proc(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> windows::Win32::Foundation::LRESULT {
    if msg == WM_TIMER && w.0 == GLIDE {
        glide(hwnd, Instant::now());
        return Default::default();
    }
    // SAFETY: the default for every message.
    unsafe { DefWindowProcW(hwnd, msg, w, l) }
}

/// A black pane over the screen that lets every click through, and is not in pictures taken of it.
fn pane(at: [i32; 4]) -> Option<Pane> {
    // SAFETY: a window of our own class on this thread.
    unsafe {
        let class = w!("meniscus.dim");
        RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(pane_proc), lpszClassName: class, hbrBackground: HBRUSH(GetStockObject(BLACK_BRUSH).0), ..Default::default() });
        let how = WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE;
        let hwnd = CreateWindowExW(how, class, None, WS_POPUP, at[0], at[1], at[2] - at[0], at[3] - at[1], None, None, None, None).ok()?;
        let _ = SetWindowDisplayAffinity(hwnd, WDA_EXCLUDEFROMCAPTURE);
        // As thin as nothing at first.
        let _ = SetLayeredWindowAttributes(hwnd, COLORREF(0), 0, LWA_ALPHA);
        Some(Pane { at, hwnd, walk: Walk::new(1.0, Instant::now()), shade: 0 })
    }
}

fn dim(at: [i32; 4], level: f32, t: Instant, still: bool) {
    let hwnd = PANES.with_borrow_mut(|all| {
        let i = all.iter().position(|p| p.at == at).or_else(|| {
            all.push((shade(level) > 0).then(|| pane(at)).flatten()?);
            Some(all.len() - 1)
        })?;
        all[i].walk.wish(level, t, still);
        // SAFETY: our own window on its thread; the timer ends when the pane is as wished.
        unsafe {
            let _ = SetWindowPos(all[i].hwnd, Some(HWND_TOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW);
            if SetTimer(Some(all[i].hwnd), GLIDE, FRAME.as_millis() as u32, None) == 0 {
                all[i].walk.ends = t;
            }
        }
        Some(all[i].hwnd)
    });
    if let Some(hwnd) = hwnd {
        glide(hwnd, t);
    }
}

/// The next frame of a pane on its way. The last one ends its timer, and the pane if nothing is left of it.
fn glide(hwnd: HWND, t: Instant) {
    PANES.with_borrow_mut(|all| {
        let Some(i) = all.iter().position(|p| p.hwnd == hwnd) else { return };
        let p = &mut all[i];
        let now = shade(p.walk.step(t, FRAME));
        // SAFETY: our own window on its thread.
        unsafe {
            if std::mem::replace(&mut p.shade, now) != now {
                let _ = SetLayeredWindowAttributes(hwnd, COLORREF(0), now, LWA_ALPHA);
            }
            if p.walk.rests() {
                let _ = KillTimer(Some(hwnd), GLIDE);
                if now == 0 {
                    let _ = DestroyWindow(all.remove(i).hwnd);
                }
            }
        }
    });
}

/// Takes away the panes of screens that are gone. On the thread that draws.
pub fn tidy() {
    let all = screens();
    PANES.with_borrow_mut(|panes| {
        panes.retain(|p| {
            let there = all.iter().any(|s| s.at == p.at && s.how == How::Dim);
            if !there {
                // SAFETY: our own window on its thread.
                let _ = unsafe { DestroyWindow(p.hwnd) };
            }
            there
        });
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_last_wish_for_each_screen_counts() {
        let (a, b) = ([0, 0, 100, 100], [-100, 0, 0, 100]);
        assert_eq!(newest(vec![(a, 0.2), (b, 0.5), (a, 0.3), (a, 0.9)]), [(b, 0.5), (a, 0.9)]);
    }

    #[test]
    fn a_monitor_is_told_once_the_hand_rests() {
        let (mut later, start) = (Later::default(), Instant::now());
        let at = |ms| start + Duration::from_millis(ms);
        // A hand that slides for a second: nothing is told until it rests, then only where it stopped.
        for n in 0..=100 {
            later.wish(A, n as f32 / 100.0, at(10 * n));
            assert!(later.settled(at(10 * n + 9)).is_empty());
        }
        assert_eq!(later.nap(at(1000)), Some(SETTLES));
        assert_eq!(later.settled(at(1000) + SETTLES), [(A, 1.0)]);
        assert_eq!(later.nap(at(2000)), None, "and nothing wakes the thread afterwards");
    }

    #[test]
    fn a_pane_never_takes_the_whole_screen() {
        assert_eq!([shade(1.0), shade(0.5), shade(0.0), shade(-3.0)], [0, 102, 204, 204]);
    }

    const A: [i32; 4] = [0, 0, 100, 100];

    /// All that a screen of `most` is told, and when, if it is `wished` this at these milliseconds and a
    /// write takes `slow`.
    fn told(now: u32, most: u32, wished: &[(u64, f32)], slow: u64) -> Vec<(u64, u32)> {
        let mut h = Held::new(A, None, now, most);
        let start = h.next;
        let (mut out, mut wished, mut free) = (Vec::new(), wished.iter().peekable(), 0);
        for ms in 0..5000 {
            let t = start + Duration::from_millis(ms);
            if ms < free {
                continue;
            }
            while let Some((_, v)) = wished.next_if(|w| w.0 <= ms) {
                h.walk.wish(*v, t, false);
            }
            if let Some(v) = h.due(t) {
                out.push((ms, v));
                free = ms + slow;
            }
        }
        assert_eq!(wait(&[h], false, start + Duration::from_secs(5)), None, "it does not come to rest");
        out
    }

    #[test]
    fn a_screen_walks_to_its_value_in_eight_steps() {
        let up = told(20, 100, &[(0, 1.0)], 0);
        assert_eq!(up.iter().map(|s| s.1).collect::<Vec<_>>(), [30, 40, 50, 60, 70, 80, 90, 100]);
        assert_eq!(up[0].0, 0, "the first at once");
        assert!(up.windows(2).all(|s| s[1].0 - s[0].0 >= 66), "{up:?}");
        let down = told(90, 100, &[(0, 0.0)], 0);
        assert_eq!((down.len(), down[7].1), (8, 0));
        assert!(down.windows(2).all(|s| s[1].1 < s[0].1), "{down:?}");
        // One that is slow to listen gets fewer, and still arrives in time.
        let slow = told(20, 100, &[(0, 1.0)], 160);
        assert!(slow.len() < 5 && slow.last().is_some_and(|s| s.1 == 100 && s.0 < 640), "{slow:?}");
    }

    #[test]
    fn a_small_change_takes_few_writes_and_none_twice() {
        assert_eq!(told(50, 100, &[(0, 0.52)], 0), [(0, 52)]);
        assert_eq!(told(50, 100, &[(0, 0.6)], 0).len(), 3);
        assert_eq!(told(50, 100, &[(0, 0.503)], 0), []);
        // A screen that knows three values only is told each of them once.
        assert_eq!(told(0, 3, &[(0, 1.0)], 0).iter().map(|s| s.1).collect::<Vec<_>>(), [1, 2, 3]);
    }

    #[test]
    fn a_new_wish_counts_from_where_the_walk_stands() {
        let turned = told(20, 100, &[(0, 1.0), (300, 0.2)], 0);
        let top = turned.iter().map(|s| s.1).max().unwrap();
        let i = turned.iter().position(|s| s.1 == top).unwrap();
        assert!((60..=80).contains(&top) && turned.last().unwrap().1 == 20, "{turned:?}");
        assert!(turned[..=i].is_sorted_by(|a, b| a.1 < b.1) && turned[i..].is_sorted_by(|a, b| a.1 > b.1), "{turned:?}");
        assert!(turned.windows(2).all(|s| s[1].0 - s[0].0 >= 66), "{turned:?}");
    }

    #[test]
    fn a_walk_keeps_up_with_the_hand() {
        // From 0.1 to 0.9 in 1.6 s, one wish a frame.
        let hand = |ms: u64| 0.1 + 0.8 * (ms.min(1600) as f32 / 1600.0);
        let wished: Vec<_> = (0..=1600).step_by(16).map(|ms| (ms, hand(ms))).collect();
        for slow in [0, 50] {
            for (ms, v) in told(10, 100, &wished, slow) {
                assert!((v as f32 / 100.0 - hand(ms)).abs() < 0.03, "{v} at {ms}");
            }
        }
        // Clicked far away, then moved on at once: caught up with after one walk.
        let wished: Vec<_> = (0..=1600).step_by(16).map(|ms| (ms, 0.9 - 0.2 * (ms as f32 / 1600.0))).collect();
        let all = told(10, 100, &wished, 0);
        assert!(all[0].1 < 25, "no jump: {all:?}");
        assert!(all.iter().filter(|s| s.0 >= 528).all(|s| (s.1 as f32 / 100.0 - (0.9 - 0.2 * (s.0 as f32 / 1600.0))).abs() < 0.03), "{all:?}");
    }

    #[test]
    fn without_motion_it_is_there_at_once() {
        let mut h = Held::new(A, None, 10, 100);
        h.walk.wish(0.9, h.next, true);
        assert_eq!(h.due(h.next), Some(90));
        assert!(h.walk.rests());
    }

    #[test]
    fn it_is_read_only_when_all_have_arrived() {
        let mut held = [Held::new(A, None, 10, 100), Held::new([100, 0, 200, 100], None, 10, 100)];
        let t = held[1].next;
        assert_eq!((wait(&held, false, t), wait(&held, true, t)), (None, Some(Duration::ZERO)));
        held[1].walk.wish(0.12, t, false);
        assert_eq!(held[1].due(t), Some(12));
        assert_eq!((wait(&held, false, t), wait(&held, true, t)), (None, Some(APART)), "it takes in its value first");
        held[0].walk.wish(0.9, t, false);
        held[0].due(t);
        assert_eq!(wait(&held, true, t + APART / 2), Some(APART / 2));
        assert!(!held[0].walk.rests());
    }

    #[test]
    fn what_is_wished_while_they_are_read_stays() {
        let screen = |level| Screen { at: A, level, how: How::Ddc };
        let mut read = [screen(0.4)];
        keep(&mut read, &[screen(0.6)], &[screen(0.6)]);
        assert_eq!(read[0].level, 0.4, "changed at the monitor itself");
        keep(&mut read, &[screen(0.6)], &[screen(0.8)]);
        assert_eq!(read[0].level, 0.8);
        keep(&mut read, &[], &[]);
        assert_eq!(read[0].level, 0.8);
    }

    /// Our pane comes, thickens frame by frame, and goes with its timer when nothing is left of it.
    #[test]
    fn our_pane_glides_and_ends() {
        let (at, t) = ([0, 0, 40, 40], Instant::now());
        let shown = || PANES.with_borrow(|all| all.first().map(|p| (p.shade, p.walk.rests())));
        let hwnd = || PANES.with_borrow(|all| all.first().map(|p| p.hwnd));
        dim(at, 0.5, t, false);
        let h = hwnd().expect("the dimming pane must open");
        let mut last = 0;
        for ms in (15..=600).step_by(15) {
            glide(h, t + Duration::from_millis(ms));
            let now = shown().unwrap().0;
            assert!(now >= last && now - last < 8, "{last} to {now}");
            last = now;
        }
        assert_eq!(shown(), Some((102, true)));
        dim(at, 1.0, t + Duration::from_secs(1), false);
        assert!(shown().is_some_and(|p| p.0 > 90 && !p.1));
        glide(h, t + Duration::from_secs(2));
        assert_eq!(shown(), None);
        dim(at, 0.0, t, true);
        assert_eq!(shown(), Some((204, true)), "at once without motion");
        dim(at, 1.0, t, true);
        assert_eq!(shown(), None);
    }

    #[test]
    #[ignore = "briefly changes brightness on connected monitors and restores it"]
    fn connected_screens_glide_and_return() {
        let mut held = look();
        assert!(!held.is_empty());
        let original: Vec<_> = held.iter().map(|h| h.told).collect();
        let query = |h: &Held| match h.handle {
            Some(handle) => asked(handle).map(|v| v.0),
            None => panel_level(),
        };
        let mut results = Vec::new();
        for back in [false, true] {
            let start = Instant::now();
            for (h, &v) in held.iter_mut().zip(&original) {
                let was = v as f32 / h.most as f32;
                h.walk.wish(if back { was } else if was > 0.5 { was - 0.18 } else { was + 0.18 }, start, false);
            }
            while let Some(delay) = wait(&held, false, Instant::now()) {
                std::thread::sleep(delay);
                for h in &mut held { h.step(Instant::now()); }
            }
            std::thread::sleep(Duration::from_millis(240));
            for h in &held {
                results.push((h.told, query(h)));
            }
        }
        println!("before {original:?}, targets and readings {results:?}");
        assert!(results.iter().all(|(v, reading)| Some(*v) == *reading));
    }

    /// The second screen, left of the first: set, read back, and set as it was, whatever happens.
    #[test]
    #[ignore = "changes the brightness of the left monitor for a moment"]
    fn the_left_monitor_listens() {
        let Some((m, _)) = places().into_iter().find(|p| p.1[0] == -1920) else { return };
        let all = physical(m);
        let handle = all[0];
        let (was, most) = asked(handle).expect("no answer");
        struct Back(HANDLE, u32);
        impl Drop for Back {
            fn drop(&mut self) {
                // SAFETY: the handle still lives.
                unsafe { SetVCPFeature(self.0, LIGHT, self.1) };
                std::thread::sleep(Duration::from_millis(200));
                println!("back to {:?}", asked(self.0));
                // SAFETY: as above.
                let _ = unsafe { DestroyPhysicalMonitor(self.0) };
            }
        }
        let _back = Back(handle, was);
        println!("was {was} of {most}");
        let t = Instant::now();
        // SAFETY: a handle of our own.
        assert!(unsafe { SetVCPFeature(handle, LIGHT, 90 * most / 100) } != 0);
        println!("write took {:?}", t.elapsed());
        std::thread::sleep(Duration::from_millis(200));
        assert_eq!(asked(handle).map(|r| r.0), Some(90 * most / 100));
    }
}

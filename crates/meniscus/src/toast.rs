//! What apps tell the user, the moment they do: cards of glass at the lower right. One thread waits
//! for the store of the notifications to change, which costs nothing, and has a window only while a
//! card stands. The pop-ups of whoever else shows them are kept from the screen meanwhile.

mod open;
mod page;
pub mod store;

use crate::notes;
use notify::model::{self, Banner};
use notify::seen::Seen;
use notify::system;
use page::{Do, EDGE, Faces, LEFT, Page, WIDE};
use render::glass::Canvas;
use render::{Device, Surface, style};
use std::cell::RefCell;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, Ordering::Relaxed};
use std::time::{Duration, Instant};
use store::Rich;
use ui::{Ui, point};
use windows::UI::Notifications::Management::{UserNotificationListener as Listener, UserNotificationListenerAccessStatus as Access};
use windows::UI::Notifications::NotificationKinds;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::{DWMWA_CLOAKED, DwmFlush, DwmGetWindowAttribute};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::Storage::FileSystem::*;
use windows::Win32::System::Com::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows_core::{HSTRING, Result, w};

/// To the thread: what the store holds was read.
const NEWS: u32 = WM_APP + 1;
/// To the window: its photo of the screen is there.
const BEHIND: u32 = WM_APP + 2;
/// To the thread: a card is on its way, others need not show theirs.
const SOON: u32 = WM_APP + 3;
const DUE: usize = 1;
const FOLLOW: usize = 2;
const LEFT_IT: u32 = 0x02A3;
/// How wide the window is.
pub const ROOM: f32 = LEFT + WIDE + EDGE;
/// Room for three tall cards.
const HIGH: f32 = 620.0;
/// How often the glass looks at what is behind it, in ms: while that moves, and while it does not.
const LIVELY: u32 = 90;
const CALM: u32 = 900;

static ON: AtomicBool = AtomicBool::new(false);
/// Seconds; 0: until it is closed.
static STAYS: AtomicU8 = AtomicU8::new(3);
static THREAD: AtomicU32 = AtomicU32::new(0);
pub const TIMES: [&str; 4] = ["3 s", "5 s", "8 s", "Until I close it"];

pub fn settings(c: &crate::config::Config) {
    ON.store(c.toasts, Relaxed);
    STAYS.store([3, 5, 8, 0][c.toast_stay.min(3)], Relaxed);
}

/// The shortest time between two looks at the store.
const GAP: Duration = Duration::from_millis(200);
/// When the listener is asked after the store changed.
const AGAIN: [Duration; 4] = [Duration::ZERO, Duration::from_millis(120), Duration::from_millis(400), Duration::from_millis(1500)];

/// Waits for notifications from now on, on a thread of its own.
pub fn start() {
    let _ = std::thread::Builder::new().name("toasts".into()).spawn(|| {
        // SAFETY: COM of this thread, which lives as long as the program.
        unsafe {
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
            wait();
        }
    });
}

struct New {
    note: notes::Note,
    rich: Rich,
    faces: Faces,
}

struct Got {
    new: Vec<New>,
    /// All that are on the list now. None for our own cards (e.g. USB).
    all: Option<Vec<u32>>,
}

static SEEN: Mutex<Option<Seen>> = Mutex::new(None);
static GOT: Mutex<Vec<Got>> = Mutex::new(Vec::new());

/// What the store holds that was not there before, on a thread of its own.
fn read(thread: u32) {
    std::thread::spawn(move || {
        // SAFETY: COM for this thread, let go once everything of it is dropped.
        unsafe {
            let com = CoInitializeEx(None, COINIT_MULTITHREADED).is_ok();
            let got = look().unwrap_or(Got { new: Vec::new(), all: Some(Vec::new()) });
            if let Ok(mut to) = GOT.lock() {
                to.push(got);
            }
            let _ = PostThreadMessageW(thread, NEWS, WPARAM(0), LPARAM(0));
            if com {
                CoUninitialize();
            }
        }
    });
}

fn look() -> Option<Got> {
    let l = Listener::Current().ok()?;
    if l.GetAccessStatus().ok()? != Access::Allowed {
        return None;
    }
    let found: Vec<_> = l.GetNotificationsAsync(NotificationKinds::Toast).ok()?.join().ok()?.into_iter().filter_map(|n| Some((n.Id().ok()?, n))).collect();
    let all: Vec<u32> = found.iter().map(|n| n.0).collect();
    let added = {
        let mut seen = SEEN.lock().ok()?;
        match seen.as_mut() {
            Some(s) => s.update(all.iter().copied()).added,
            None => {
                *seen = Some(Seen::start(all.iter().copied()));
                Vec::new()
            }
        }
    };
    let mut new = Vec::new();
    if ON.load(Relaxed) {
        let mut shown = Vec::new();
        let quiet = crate::quiet::on();
        for (id, n) in found.iter().filter(|n| added.contains(&n.0)) {
            let Ok(note) = notes::read(n) else { continue };
            if model::banner(system::user_state(), system::settings(&note.from)) == Banner::Show {
                let rich = store::read(*id).unwrap_or_default();
                // While Do not disturb is on, only calls, alarms and reminders come through.
                if !quiet || rich.waits {
                    shown.push((id, note, rich));
                }
            }
        }
        if !shown.is_empty() {
            // SAFETY: a post without pointers. Its pictures take a while to read.
            let _ = unsafe { PostThreadMessageW(THREAD.load(Relaxed), SOON, WPARAM(0), LPARAM(0)) };
        }
        for (id, note, mut rich) in shown {
            let _ = id;
            let app = || crate::face::of(&note.from);
            let sender = rich.face.as_ref().and_then(|f| crate::viewer::small(&f.0, 128));
            let faces = match sender {
                Some(s) => Faces { face: Some(s), mark: app() },
                None => {
                    rich.face = None;
                    Faces { face: app(), mark: None }
                }
            };
            new.push(New { note, rich, faces });
        }
    }
    Some(Got { new, all: Some(all) })
}

/// First id reserved for Meniscus's own transient cards (USB drives).
pub const OWN_BASE: u32 = 0xF000_0000;
static OWN_ID: AtomicU32 = AtomicU32::new(OWN_BASE);

/// Shows a quiet glass card for a newly connected removable drive: "Open · Eject".
pub fn usb_card(title: &str, body: &str, root: &str) {
    if !ON.load(Relaxed) || crate::quiet::on() {
        return;
    }
    let way = |does: &str| store::Way { to: store::To::App, says: format!("{does}:{root}") };
    own_card("USB drive", title, body, way("open"), vec![("Open".into(), way("open")), ("Eject".into(), way("eject"))], root);
}

/// What became of a replay that was asked for, and where it is: shown whatever is quiet, as it was asked for just now.
pub fn clip_card(title: &str, body: &str, path: Option<&str>) {
    let own = std::env::current_exe().unwrap_or_default();
    let (way, buttons) = match path {
        Some(p) => {
            let way = |does: &str| store::Way { to: store::To::App, says: format!("{does}:{p}") };
            (way("play"), vec![("Play".into(), way("play")), ("Show in Files".into(), way("show")), ("Delete".into(), way(DELETE))])
        }
        None => (store::Way { to: store::To::App, says: String::new() }, Vec::new()),
    };
    own_card("Instant Replay", title, body, way, buttons, path.unwrap_or(&own.to_string_lossy()));
}

/// What there is to say of an update. `does`: the button that has it run; a click beside that opens the page about it.
pub fn update_card(title: &str, body: &str, does: Option<&str>) {
    let way = |says: &str| store::Way { to: store::To::App, says: says.into() };
    let own = std::env::current_exe().unwrap_or_default();
    own_card("Update", title, body, way(ABOUT), does.map(|d| (d.to_string(), way(UPDATE))).into_iter().collect(), &own.to_string_lossy());
}

/// What the button with the bin says, before the path.
pub const DELETE: &str = "delete";
const ABOUT: &str = "about";
const UPDATE: &str = "update";

/// A card of our own, which looks like the file or drive `looks`.
fn own_card(app: &str, title: &str, body: &str, click: store::Way, buttons: Vec<(String, store::Way)>, looks: &str) {
    let id = OWN_ID.fetch_add(1, Relaxed);
    let note = notes::Note { id, app: app.into(), from: "meniscus:usb".into(), title: title.into(), body: body.into(), at: notes::now() };
    let rich = Rich { click, buttons, ..Default::default() };
    // SAFETY: COM for this short thread, let go once the picture is there.
    let com = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }.is_ok();
    let faces = Faces { face: shelldata::icons::icon_for_path(looks, 64), mark: None };
    if com {
        // SAFETY: as above.
        unsafe { CoUninitialize() };
    }
    if let Ok(mut to) = GOT.lock() {
        to.push(Got { new: vec![New { note, rich, faces }], all: None });
    }
    let thread = THREAD.load(Relaxed);
    if thread != 0 {
        // SAFETY: a post without pointers.
        let _ = unsafe { PostThreadMessageW(thread, NEWS, WPARAM(0), LPARAM(0)) };
    }
}

fn own_action(says: &str) {
    if says == ABOUT {
        crate::config::open_settings_at("About");
    } else if says == UPDATE {
        crate::update::from_card();
    } else if let Some(path) = says.strip_prefix("play:") {
        crate::open::start(&crate::open::Start::Path(path.to_string()));
    } else if let Some(path) = says.strip_prefix("show:") {
        crate::open::reveal(path);
    } else if let Some(path) = says.strip_prefix(DELETE).and_then(|p| p.strip_prefix(':')) {
        crate::fileops::run(crate::fileops::File::Delete, vec![path.to_string()]);
    } else if let Some(root) = says.strip_prefix("open:") {
        crate::files::open(&[root]);
    } else if let Some(root) = says.strip_prefix("eject:") {
        let root = root.to_string();
        std::thread::spawn(move || {
            let _ = crate::files::eject::eject(&root);
        });
    }
}

/// Drive letters set in a `DEV_BROADCAST_VOLUME::dbcv_unitmask` bitmask.
pub fn drive_letters(mask: u32) -> Vec<char> {
    (0..26).filter(|i| mask & (1u32 << i) != 0).map(|i| (b'A' + i as u8) as char).collect()
}

/// A notification in the list was clicked: its app is told what it wrote into it.
pub fn click(id: u32, app: String, way: Option<store::Way>) {
    std::thread::spawn(move || {
        // SAFETY: COM for this thread.
        unsafe {
            let com = CoInitializeEx(None, COINIT_MULTITHREADED).is_ok();
            let way = way.unwrap_or_else(|| store::read(id).unwrap_or_default().click);
            open::go(&app, &way);
            notes::drop_these(vec![id], crate::window::primary());
            if com {
                CoUninitialize();
            }
        }
    });
}

/// The pop-ups of Windows that were made invisible, to be put right once they are away.
#[derive(Default)]
struct Hush {
    until: Option<Instant>,
    dimmed: Vec<HWND>,
}

impl Hush {
    /// What there is of them now. How soon to look again.
    fn look(&mut self) -> Option<Duration> {
        let now = Instant::now();
        // SAFETY: queries and plain calls on windows of others that may be gone.
        unsafe {
            if self.until.is_some_and(|t| now < t) {
                let mut h = HWND::default();
                while let Ok(next) = FindWindowExW(None, Some(h), w!("Windows.UI.Core.CoreWindow"), None) {
                    h = next;
                    if seen(h) && !self.dimmed.contains(&h) && pops(h) {
                        dim(h, true);
                        self.dimmed.push(h);
                    }
                }
            } else {
                self.until = None;
            }
            self.dimmed.retain(|h| {
                let there = IsWindow(Some(*h)).as_bool();
                if there && !seen(*h) {
                    dim(*h, false);
                }
                there && seen(*h)
            });
        }
        match self.until {
            Some(t) if t.saturating_duration_since(now) > Duration::from_millis(1100) => Some(Duration::from_millis(2)),
            Some(_) => Some(Duration::from_millis(40)),
            None => (!self.dimmed.is_empty()).then_some(Duration::from_millis(500)),
        }
    }
}

unsafe fn seen(h: HWND) -> bool {
    let mut cloaked = 0u32;
    // SAFETY: a query into a sized local.
    unsafe {
        let _ = DwmGetWindowAttribute(h, DWMWA_CLOAKED, (&raw mut cloaked).cast(), 4);
        IsWindowVisible(h).as_bool() && cloaked == 0
    }
}

/// Windows' own pop-up: a window of its shell in the lower right corner, as large as one.
unsafe fn pops(h: HWND) -> bool {
    // SAFETY: queries into sized locals.
    unsafe {
        let mut r = RECT::default();
        let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
        let _ = GetWindowRect(h, &mut r);
        let _ = GetMonitorInfoW(MonitorFromWindow(h, MONITOR_DEFAULTTONEAREST), &mut info);
        let (m, scale) = (info.rcWork, windows::Win32::UI::HiDpi::GetDpiForWindow(h).max(96) as f32 / 96.0);
        model::is_toast_popup((r.left, r.top, r.right, r.bottom), (m.left, m.top, m.right, m.bottom), scale)
            && {
                let mut pid = 0;
                GetWindowThreadProcessId(h, Some(&mut pid));
                shelldata::items::process_path(pid).is_some_and(|p| p.to_lowercase().ends_with("shellexperiencehost.exe"))
            }
    }
}

unsafe fn dim(h: HWND, on: bool) {
    // SAFETY: plain values of a window; undone once it is away.
    unsafe {
        let was = GetWindowLongW(h, GWL_EXSTYLE) as u32;
        let bits = WS_EX_LAYERED.0 | WS_EX_TRANSPARENT.0;
        SetWindowLongW(h, GWL_EXSTYLE, if on { was | bits } else { was & !bits } as i32);
        if on {
            let _ = SetLayeredWindowAttributes(h, COLORREF(0), 0, LWA_ALPHA);
        }
    }
}

struct Window {
    hwnd: HWND,
    page: Page,
    surface: Surface,
    /// Where it stands, and what is behind it as it was seen last.
    area: RECT,
    sum: u64,
    taking: bool,
    wait: u32,
    region: Vec<RECT>,
    last: Option<Instant>,
}

thread_local! {
    static WINDOW: RefCell<Option<Window>> = const { RefCell::new(None) };
}

type Photo = (isize, Vec<u8>);
static PHOTO: Mutex<Option<Photo>> = Mutex::new(None);

fn with<R>(f: impl FnOnce(&mut Window) -> R) -> Option<R> {
    WINDOW.with(|w| w.try_borrow_mut().ok()?.as_mut().map(f))
}

unsafe fn wait() {
    let Some(folder) = store::folder() else { return };
    // SAFETY: a handle of this thread, waited on together with its messages.
    unsafe {
        let thread = GetCurrentThreadId();
        THREAD.store(thread, Relaxed);
        let Ok(change) = FindFirstChangeNotificationW(&HSTRING::from(folder.as_path()), false, FILE_NOTIFY_CHANGE_LAST_WRITE | FILE_NOTIFY_CHANGE_SIZE) else { return };
        let (mut reading, mut again) = (true, false);
        let mut there = store::all();
        // Windows writes into the store without end; one look at it serves all of a moment.
        let mut looked = Instant::now();
        let mut due = false;
        // The listener knows of a new one a moment after the store does: it is asked again.
        let mut asks: Vec<Instant> = Vec::new();
        read(thread);
        let mut hush = Hush::default();
        let mut next: Option<Duration> = None;
        loop {
            let until = due.then(|| GAP.saturating_sub(looked.elapsed())).into_iter().chain(asks.first().map(|t| t.saturating_duration_since(Instant::now())));
            let how = MsgWaitForMultipleObjectsEx(Some(&[change]), next.into_iter().chain(until).min().map_or(u32::MAX, |d| d.as_millis() as u32 + 1), QS_ALLINPUT, MWMO_INPUTAVAILABLE);
            if how == WAIT_OBJECT_0 {
                let _ = FindNextChangeNotification(change);
                due = true;
            } else if how == WAIT_FAILED {
                return;
            }
            if due && looked.elapsed() >= GAP {
                (due, looked) = (false, Instant::now());
                let now = store::all();
                if now.is_none() || now != there {
                    there = now;
                    asks = AGAIN.iter().map(|d| looked + *d).collect();
                }
            }
            if asks.first().is_some_and(|t| *t <= Instant::now()) {
                asks.remove(0);
                if std::mem::replace(&mut reading, true) {
                    again = true;
                } else {
                    read(thread);
                }
            }
            let mut msg = MSG::default();
            while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                if msg.hwnd.is_invalid() && msg.message == SOON {
                    hush.until = Some(Instant::now() + Duration::from_millis(1500));
                    next = hush.look();
                    continue;
                }
                if msg.hwnd.is_invalid() && msg.message == NEWS {
                    reading = std::mem::take(&mut again);
                    if reading {
                        read(thread);
                    }
                    for got in GOT.lock().map(|mut g| std::mem::take(&mut *g)).unwrap_or_default() {
                        news(got);
                    }
                    continue;
                }
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
            if next.is_some() {
                next = hush.look();
            }
        }
    }
}

fn news(got: Got) {
    // Windows' notification service still plays its own sound while we dim its pop-up visually.
    if !got.new.is_empty() && with(|_| ()).is_none() && make().is_err() {
        return;
    }
    with(|w| {
        if let Some(all) = &got.all {
            w.page.gone(all);
        }
        for n in got.new {
            let stays = match STAYS.load(Relaxed) {
                _ if n.rich.waits => None,
                _ if n.note.id >= OWN_BASE => Some(Duration::from_secs(6)),
                0 => None,
                s => Some(Duration::from_secs(s.into())),
            };
            w.page.add(n.note, n.rich, n.faces, stays);
        }
        w.again();
    });
}

fn make() -> Result<()> {
    let Some((_, work, scale)) = crate::window::monitors().into_iter().find(|m| m.0.left <= 0 && m.0.top <= 0 && m.0.right > 0 && m.0.bottom > 0) else { return Ok(()) };
    let px = |v: f32| (v * scale).round() as i32;
    let area = RECT { left: work.right - px(ROOM), top: (work.bottom - px(HIGH)).max(work.top), ..work };
    let (w, h) = (area.right - area.left, area.bottom - area.top);
    // SAFETY: a class and a window of this thread.
    unsafe {
        let instance = GetModuleHandleW(None)?;
        let class = WNDCLASSW { lpfnWndProc: Some(proc), hInstance: instance.into(), lpszClassName: w!("meniscus.Toast"), hCursor: LoadCursorW(None, IDC_ARROW)?, ..Default::default() };
        RegisterClassW(&class);
        let ex = WS_EX_NOREDIRECTIONBITMAP | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE;
        let hwnd = CreateWindowExW(ex, class.lpszClassName, w!("Notifications"), WS_POPUP, area.left, area.top, w, h, None, None, Some(instance.into()), None)?;
        let made = (|| -> Result<_> {
            let dev = Device::new()?;
            let surface = Surface::on(&dev, hwnd, w as u32, h as u32, 2)?;
            let mut ui = Ui::new(&dev, (w as u32, h as u32), scale, style::dark())?;
            ui.still = !style::motion();
            let mut page = Page::new(ui);
            page.under = Canvas::of_screen(&dev, area).ok();
            Ok((surface, page))
        })();
        match made {
            Ok((surface, page)) => {
                let none = CreateRectRgn(0, 0, 0, 0);
                if !none.is_invalid() && SetWindowRgn(hwnd, Some(none), false) == 0 {
                    let _ = DeleteObject(none.into());
                }
                WINDOW.with(|slot| *slot.borrow_mut() = Some(Window { hwnd, page, surface, area, sum: 0, taking: false, wait: LIVELY, region: Vec::new(), last: None }));
                let _ = ShowWindow(hwnd, SW_SHOWNA);
                SetTimer(Some(hwnd), FOLLOW, LIVELY, None);
                Ok(())
            }
            Err(e) => {
                let _ = DestroyWindow(hwnd);
                Err(e)
            }
        }
    }
}

impl Window {
    fn again(&self) {
        // SAFETY: our own window.
        let _ = unsafe { InvalidateRect(Some(self.hwnd), None, false) };
    }

    fn draw(&mut self) -> Vec<Do> {
        let now = Instant::now();
        let dt = self.last.map_or(1.0 / 120.0, |t| (now - t).as_secs_f32());
        let (moving, act) = self.page.frame(dt).unwrap_or_default();
        self.outline();
        let _ = self.page.ui.board.show(&self.surface);
        self.last = moving.then_some(now);
        crate::lean::drew(moving);
        if moving {
            self.again();
        }
        // SAFETY: a timer of our own window.
        unsafe {
            if let Some(due) = self.page.due() {
                SetTimer(Some(self.hwnd), DUE, due.as_millis() as u32 + 16, None);
            }
        }
        act
    }

    /// Only the cards are window: a click beside them is one on what lies there.
    fn outline(&mut self) {
        let s = self.page.ui.board.scale;
        let now: Vec<RECT> = self.page.stand.iter().map(|r| RECT { left: (r.x * s) as i32, top: (r.y * s) as i32, right: (r.right() * s) as i32, bottom: (r.bottom() * s) as i32 }).collect();
        if now == self.region {
            return;
        }
        // SAFETY: regions made here; the whole belongs to the window once it is set.
        unsafe {
            let whole = CreateRectRgn(0, 0, 0, 0);
            for r in &now {
                let one = CreateRectRgnIndirect(r);
                CombineRgn(Some(whole), Some(whole), Some(one), RGN_OR);
                let _ = DeleteObject(one.into());
            }
            if SetWindowRgn(self.hwnd, Some(whole), false) == 0 {
                let _ = DeleteObject(whole.into());
            }
        }
        self.region = now;
    }

    fn photograph(&mut self) {
        if crate::snip::frozen() {
            // SAFETY: a timer of our own window.
            unsafe { SetTimer(Some(self.hwnd), FOLLOW, LIVELY, None) };
            return;
        }
        if std::mem::replace(&mut self.taking, true) {
            return;
        }
        let (to, area) = (self.hwnd.0 as isize, self.area);
        // SAFETY: our own window; undone when the photo is there.
        let _ = unsafe { SetWindowDisplayAffinity(self.hwnd, WDA_EXCLUDEFROMCAPTURE) };
        crate::window::LOOKING.fetch_add(1, Relaxed);
        crate::helper::soon(move || {
            // SAFETY: waits for the compositor, then a post without pointers.
            unsafe {
                let _ = DwmFlush();
                if let (Some(px), Ok(mut slot)) = (render::glass::grab(area), PHOTO.lock()) {
                    *slot = Some((to, px));
                }
                let _ = PostMessageW(Some(HWND(to as _)), BEHIND, WPARAM(0), LPARAM(0));
            }
        });
    }

    fn seen_behind(&mut self) {
        self.taking = false;
        // SAFETY: as above, and a timer of our own window.
        unsafe {
            let _ = SetWindowDisplayAffinity(self.hwnd, WDA_NONE);
            crate::window::LOOKING.fetch_sub(1, Relaxed);
            let taken = PHOTO.lock().ok().and_then(|mut p| p.take()).filter(|p| p.0 == self.hwnd.0 as isize);
            let mut news = false;
            if let Some((_, px)) = taken {
                let sum = crate::window::sum(&px);
                if std::mem::replace(&mut self.sum, sum) != sum {
                    let (w, h) = ((self.area.right - self.area.left) as u32, (self.area.bottom - self.area.top) as u32);
                    let dev = self.page.ui.board.device().clone();
                    match &self.page.under {
                        Some(u) => drop(u.patch(&dev, (0, 0), (w, h), &px)),
                        None => self.page.under = Canvas::of_pixels(&dev, w, h, &px).ok(),
                    }
                    self.page.shot += 1;
                    news = true;
                    self.again();
                }
            }
            self.wait = if news { LIVELY } else { (self.wait * 2).min(CALM) };
            SetTimer(Some(self.hwnd), FOLLOW, self.wait, None);
        }
    }

    fn pointer(&mut self, lparam: LPARAM, down: Option<bool>) {
        let scale = self.page.ui.board.scale;
        let at = |v: isize| f32::from(v as i16) / scale;
        let to = Some(point(at(lparam.0), at(lparam.0 >> 16)));
        let p = &mut self.page.ui.pointer;
        if down.is_none() && p.at == to {
            return;
        }
        p.at = to;
        if let Some(down) = down {
            p.down = down;
            if down { p.pressed = true } else { p.released = true }
        }
        self.again();
    }
}

/// What a frame asked for, done with nothing borrowed.
fn settle(hwnd: HWND, act: Vec<Do>) {
    for act in act {
        match act {
            Do::Go(_, app, way) if app == "meniscus:usb" => own_action(&way.says),
            Do::Drop(id) if id >= OWN_BASE => {}
            Do::Go(id, app, way) => click(id, app, Some(way)),
            Do::Drop(id) => notes::drop_these(vec![id], crate::window::primary()),
        }
    }
    if with(|w| w.page.cards.is_empty()) == Some(true) {
        let gone = WINDOW.with(|w| w.borrow_mut().take());
        // SAFETY: our own window.
        let _ = unsafe { DestroyWindow(hwnd) };
        if let Some(gone) = gone {
            let dev = gone.page.ui.board.device().clone();
            drop(gone);
            dev.trim();
        }
    }
}

extern "system" fn proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    // SAFETY: the usual calls of a window procedure on its own window.
    unsafe {
        match msg {
            WM_PAINT => {
                let mut ps = PAINTSTRUCT::default();
                BeginPaint(hwnd, &mut ps);
                let _ = EndPaint(hwnd, &ps);
                let act = with(Window::draw).unwrap_or_default();
                settle(hwnd, act);
            }
            WM_TIMER => {
                let _ = KillTimer(Some(hwnd), wparam.0);
                with(|w| if wparam.0 == FOLLOW { w.photograph() } else { w.again() });
            }
            BEHIND => drop(with(Window::seen_behind)),
            WM_MOUSEACTIVATE => return LRESULT(MA_NOACTIVATE as isize),
            WM_MOUSEMOVE => {
                let mut track = TRACKMOUSEEVENT { cbSize: size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: hwnd, dwHoverTime: 0 };
                let _ = TrackMouseEvent(&mut track);
                with(|w| w.pointer(lparam, None));
            }
            LEFT_IT => {
                with(|w| {
                    w.page.ui.pointer.at = None;
                    w.again();
                });
            }
            WM_LBUTTONDOWN => {
                SetCapture(hwnd);
                with(|w| w.pointer(lparam, Some(true)));
            }
            WM_LBUTTONUP => {
                let _ = ReleaseCapture();
                with(|w| w.pointer(lparam, Some(false)));
            }
            WM_ERASEBKGND => return LRESULT(1),
            _ if crate::config::looks_anew(msg, wparam) => drop(with(|w| { w.page.ui.still = !style::motion(); if w.page.ui.set_night(style::dark()) { w.again() } })),
            _ => return DefWindowProcW(hwnd, msg, wparam, lparam),
        }
    }
    LRESULT(0)
}

/// The same from a program of its own, for `seconds`.
pub fn alone(seconds: u64) {
    settings(&crate::config::Config::load());
    start();
    std::thread::sleep(Duration::from_secs(seconds));
}

/// Pictures of made-up cards over a made-up screen.
/// Builds a toast `Page` with a single made-up USB drive card (for test pictures).
pub fn test_usb_page(ui: Ui, dev: &Device, px: &[u8], (w, h): (u32, u32)) -> Page {
    let mut p = Page::new(ui);
    p.under = Canvas::of_pixels(dev, w, h, px).ok();
    let note = notes::Note { id: OWN_BASE, app: "USB drive".into(), from: "meniscus:usb".into(), title: "Kingston (E:) is ready".into(), body: "Removable drive connected".into(), at: notes::now() };
    let rich = Rich {
        click: store::Way { to: store::To::App, says: "open:E:\\".into() },
        buttons: vec![
            ("Open".into(), store::Way { to: store::To::App, says: "open:E:\\".into() }),
            ("Eject".into(), store::Way { to: store::To::App, says: "eject:E:\\".into() }),
        ],
        ..Default::default()
    };
    p.add(note, rich, Faces { face: shelldata::icons::icon_for_path(r"C:\", 64), mark: None }, None);
    p
}

pub fn film(dev: &Device, dark: bool, px: &[u8], (w, h): (u32, u32), save: &dyn Fn(&str, &Ui) -> Result<()>) -> Result<()> {
    const STEP: f32 = 1.0 / 60.0;
    let mut p = Page::new(Ui::new(dev, (w, h), 1.0, dark)?);
    p.under = Some(Canvas::of_pixels(dev, w, h, px)?);
    let run = |p: &mut Page, n: usize| -> Result<Vec<Do>> {
        let mut out = Vec::new();
        for _ in 0..n {
            out.extend(p.frame(STEP)?.1);
        }
        Ok(out)
    };
    let note = |id, app: &str, title: &str, body: &str| notes::Note { id, app: app.into(), from: "app".into(), title: title.into(), body: body.into(), at: notes::now() };
    let icon = |path: &str| shelldata::icons::icon_for_path(path, 64);
    let folder = std::env::var("SystemRoot").unwrap_or_default();
    let faces = || Faces { face: icon(&format!(r"{folder}\System32\notepad.exe")), mark: None };
    let stays = Some(Duration::from_secs(60));
    p.add(note(1, "Notepad", "Your file was saved", ""), Rich::default(), faces(), stays);
    run(&mut p, 5)?;
    save("t-0-comes", &p.ui)?;
    run(&mut p, 80)?;
    let way = |says: &str| store::Way { to: store::To::App, says: says.into() };
    let rich = Rich { buttons: vec![("Like".into(), way("like")), ("Open the chat".into(), way("chat"))], face: Some((String::new(), true)), ..Default::default() };
    let sender = Faces { face: crate::viewer::small(&format!(r"{folder}\Web\Wallpaper\Windows\img0.jpg"), 128), mark: icon(&format!(r"{folder}\System32\notepad.exe")) };
    p.add(note(2, "Messages", "Somebody you know", "Are you coming tonight? We meet at eight and then go on from there, so tell me early if you will be late or if there is anything you would like me to bring along for you, as the shop closes at seven today and I will not get another chance after that."), rich, sender, stays);
    run(&mut p, 7)?;
    save("t-1-second", &p.ui)?;
    run(&mut p, 80)?;
    p.add(note(3, "Calendar", "Dentist in 15 minutes", "Main street 4"), Rich::default(), Faces { face: None, mark: None }, stays);
    run(&mut p, 90)?;
    save("t-2-three", &p.ui)?;
    let over = p.stand[1].center();
    p.ui.pointer.at = Some(point(over.x, over.y - 30.0));
    run(&mut p, 40)?;
    save("t-3-over", &p.ui)?;
    // A click tells the app what it wrote into it, and only that card goes.
    p.ui.pointer.pressed = true;
    p.ui.pointer.down = true;
    run(&mut p, 1)?;
    p.ui.pointer.released = true;
    p.ui.pointer.down = false;
    let act = run(&mut p, 1)?;
    assert!(matches!(act.as_slice(), [Do::Go(2, _, w)] if w.says.is_empty()), "a click on a card is one on its notification");
    p.ui.pointer = Default::default();
    run(&mut p, 7)?;
    save("t-4-goes", &p.ui)?;
    run(&mut p, 60)?;
    assert_eq!(p.cards.iter().map(|c| c.note.id).collect::<Vec<_>>(), [3, 1]);
    // Pulled away by the hand.
    let at = p.stand[0].center();
    for i in 0..12 {
        p.ui.pointer = ui::touch::Pointer { at: Some(point(at.x + 10.0 * i as f32, at.y)), down: true, pressed: i == 0, ..Default::default() };
        run(&mut p, 1)?;
    }
    save("t-5-pulled", &p.ui)?;
    p.ui.pointer = ui::touch::Pointer { at: Some(point(at.x + 110.0, at.y)), released: true, ..Default::default() };
    let act = run(&mut p, 2)?;
    assert!(matches!(act.as_slice(), [Do::Drop(3)]), "one that is pulled away is dropped, not opened");
    run(&mut p, 60)?;
    assert_eq!(p.cards.len(), 1);
    // An update, and that it is there.
    let own = std::env::current_exe().unwrap_or_default();
    p.add(note(5, "Update", "Updated to 0.4.0", "Files opens folders faster."), Rich::default(), Faces { face: icon(&own.to_string_lossy()), mark: None }, stays);
    let rich = Rich { buttons: vec![("Update now".into(), way(UPDATE))], ..Default::default() };
    p.add(note(6, "Update", "Meniscus 0.4.0 is ready", "Files opens folders faster."), rich, Faces { face: icon(&own.to_string_lossy()), mark: None }, stays);
    run(&mut p, 90)?;
    save("t-6-update", &p.ui)?;
    let rich = Rich { buttons: vec![("Play".into(), way("play:")), ("Show in Files".into(), way("show:")), ("Delete".into(), way("delete:"))], ..Default::default() };
    p.add(note(OWN_BASE, "Instant Replay", "Replay saved", "37 s · 26 MB"), rich, Faces { face: icon(&own.to_string_lossy()), mark: None }, stays);
    run(&mut p, 90)?;
    save("t-7-clip", &p.ui)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn drive_mask_extracts_letters() {
        assert_eq!(drive_letters(0b1_0001), vec!['A', 'E']);
        assert!(drive_letters(0).is_empty());
    }
}

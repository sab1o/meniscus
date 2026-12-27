//! The small windows in which programs ask or tell something, in glass. Nothing is put into the programs: Windows
//! tells when such a window comes to the front, it is made clear, read from outside, and what is chosen on ours is
//! pressed on it. Whatever cannot be read whole stays Windows' own, and what was made clear is seen again as soon as
//! ours is gone.

use crate::float::{self, Act, ROOM, View};
use render::Device;
use std::cell::{Cell, RefCell};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
use std::time::{Duration, Instant};
use ui::ink::faded;
use ui::{Icon, Rect, Ui, Weight, id, point};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Direct2D::ID2D1Bitmap1;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::Storage::Xps::{PRINT_WINDOW_FLAGS, PrintWindow};
use windows::Win32::System::Com::*;

use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::Accessibility::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows_core::{BOOL, PCWSTR, Result, w};

const CLASS: &str = "#32770";
/// A window of theirs that we made clear carries this, so that whoever comes after us can undo it.
const MARK: PCWSTR = w!("meniscus.Clear");
/// To the thread: something was read; the thread is to end.
const READ: u32 = WM_APP + 1;
/// Pressed on a task dialog from outside, by number.
const TASK_BUTTON: u32 = WM_USER + 102;
const TASK_RADIO: u32 = WM_USER + 110;
const TASK_CHECK: u32 = WM_USER + 113;
/// The picture of a part of a dialog (STM_GETICON).
const PART_ICON: u32 = 0x171;
const NOTE_LENGTH: u32 = 0x160B;
/// Longer than this nobody waits for the reading: the window is seen as Windows draws it.
const PATIENCE: Duration = Duration::from_millis(700);

const WIDTH: f32 = 440.0;
const PAD: f32 = 26.0;
const PICTURE: f32 = 38.0;
const BUTTON: f32 = 40.0;
const GAP: f32 = 10.0;

/// What a choice does to the window it was read from.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Press {
    Plain(i32),
    Task(i32),
    Radio(i32),
    Check(bool),
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Choice {
    pub name: String,
    pub note: String,
    pub id: i32,
}

/// All that such a window says.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Asks {
    pub task: bool,
    pub title: String,
    pub head: String,
    pub text: String,
    pub more: String,
    pub foot: String,
    pub links: Vec<Choice>,
    pub radios: Vec<Choice>,
    pub radio: Option<i32>,
    pub check: Option<(String, bool)>,
    pub buttons: Vec<Choice>,
    /// The one Return presses.
    pub first: i32,
    pub picture: Option<(u32, Vec<u8>)>,
}

/// The letter behind a single `&`, and the words without it.
fn plain(s: &str) -> (String, Option<char>) {
    let (mut out, mut key, mut all) = (String::new(), None, s.chars());
    while let Some(c) = all.next() {
        if c != '&' {
            out.push(c);
        } else if let Some(n) = all.next() {
            if n != '&' && key.is_none() {
                key = n.to_lowercase().next();
            }
            out.push(n);
        }
    }
    (out, key)
}

/// The glass one.
pub struct Boxed {
    pub asks: Asks,
    picture: Option<ID2D1Bitmap1>,
    /// Which of [`Boxed::stops`] the keys are on, once they were used.
    on: Option<usize>,
    chosen: Vec<Press>,
    done: bool,
}

impl Boxed {
    pub fn new(asks: Asks) -> Self {
        Self { asks, picture: None, on: None, chosen: Vec::new(), done: false }
    }

    /// Something else is said in the same window now.
    fn says(&mut self, asks: Asks) {
        *self = Self::new(asks);
    }

    fn press(&self, id: i32) -> Press {
        if self.asks.task { Press::Task(id) } else { Press::Plain(id) }
    }

    /// The buttons and the large choices: what the arrows go through.
    fn stops(&self) -> Vec<i32> {
        self.asks.links.iter().chain(&self.asks.buttons).map(|c| c.id).collect()
    }

    fn choose(&mut self, press: Press) {
        if self.done {
            return;
        }
        match press {
            Press::Radio(id) => self.asks.radio = Some(id),
            Press::Check(on) => self.asks.check = self.asks.check.take().map(|c| (c.0, on)),
            _ => self.done = true,
        }
        self.chosen.push(press);
    }

    pub fn key(&mut self, vk: VIRTUAL_KEY) {
        let all = self.stops();
        if all.is_empty() {
            return;
        }
        let at = self.on.unwrap_or_else(|| all.iter().position(|i| *i == self.asks.first).unwrap_or(0));
        // SAFETY: a query about a key.
        let back = matches!(vk, VK_LEFT | VK_UP) || vk == VK_TAB && unsafe { GetKeyState(VK_SHIFT.0.into()) } < 0;
        match vk {
            VK_TAB | VK_RIGHT | VK_DOWN | VK_LEFT | VK_UP => self.on = Some((at + if back { all.len() - 1 } else { 1 }) % all.len()),
            VK_RETURN | VK_SPACE => self.choose(self.press(all[at.min(all.len() - 1)])),
            // As Windows does: only where it can be cancelled.
            VK_ESCAPE if all.contains(&IDCANCEL.0) => self.choose(self.press(IDCANCEL.0)),
            _ => {}
        }
    }

    pub fn typed(&mut self, c: char) {
        let c = c.to_lowercase().next();
        if let Some(b) = self.asks.links.iter().chain(&self.asks.buttons).find(|b| plain(&b.name).1 == c && c.is_some()) {
            self.choose(self.press(b.id));
        }
    }

    /// Beside or below each other, and how wide each is.
    fn buttons(&self, ui: &Ui, wide: f32) -> (bool, f32) {
        let each: Vec<f32> = self.asks.buttons.iter().map(|b| (ui.paint.width(&plain(&b.name).0, 15.0, Weight::Bold) + 44.0).max(100.0)).collect();
        // As wide as each other where the longest fits.
        let share = (wide - GAP * each.len().saturating_sub(1) as f32) / each.len().max(1) as f32;
        (each.iter().all(|w| *w <= share), share)
    }

    pub fn size(&self, ui: &Ui) -> (f32, f32) {
        (WIDTH, self.lay(ui, Rect::new(0.0, 0.0, WIDTH, 0.0), false).0)
    }

    /// Goes through all of it from top to bottom, and draws it if asked to. How high it is, and what was pressed.
    fn lay(&self, ui: &Ui, r: Rect, draw: bool) -> (f32, Option<Press>) {
        let (a, ink) = (&self.asks, ui.ink);
        let mut hit = None;
        let left = r.x + PAD + if a.picture.is_some() { PICTURE + 16.0 } else { 0.0 };
        let wide = r.right() - PAD - left;
        let mut y = r.y + PAD - 4.0;
        let words = |y: &mut f32, s: &str, size: f32, weight: Weight, c: ui::ink::Rgba, below: f32| {
            if !s.is_empty() {
                let h = ui.paint.high(s, size, weight, wide);
                if draw {
                    ui.paint.lines(Rect::new(left, *y, wide, h + 2.0), s, size, weight, c);
                }
                *y += h + below;
            }
        };
        let from = y;
        // What the program calls the window says who asks; it stands alone where there is no head.
        words(&mut y, &a.title, 13.0, Weight::Bold, ink.second, 6.0);
        words(&mut y, &a.head, 18.0, Weight::Bold, ink.text, 8.0);
        words(&mut y, &a.text, 15.0, Weight::Regular, ink.text, 8.0);
        words(&mut y, &a.more, 13.5, Weight::Regular, ink.second, 8.0);
        if let (Some(p), true) = (&self.picture, draw) {
            ui.paint.image(Rect::new(r.x + PAD, from + 2.0, PICTURE, PICTURE), p, 1.0);
        }
        if a.picture.is_some() {
            y = y.max(from + PICTURE + 6.0);
        }
        let (x, full) = (r.x + PAD - 8.0, r.w - 2.0 * PAD + 16.0);
        let lit = self.on.and_then(|i| self.stops().get(i).copied());
        for c in &a.links {
            y += 6.0;
            let name = plain(&c.name).0;
            let (tw, nh) = (full - 58.0, ui.paint.high(&name, 15.0, Weight::Bold, full - 58.0));
            let sh = if c.note.is_empty() { 0.0 } else { ui.paint.high(&c.note, 13.5, Weight::Regular, tw) + 3.0 };
            let row = Rect::new(x, y, full, nh + sh + 24.0);
            if draw {
                let t = ui.touch(id(("box-link", c.id)), row);
                ui::controls::tile(ui, row, 18.0, ink.fill, 1.0);
                ui.paint.plate(row, 18.0, faded(ink.hover, t.wash.max(if lit == Some(c.id) { 1.0 } else { 0.0 })));
                ui.paint.icon(point(row.x + 24.0, row.y + 12.0 + nh / 2.0), Icon::Right, 14.0, ink.second, 0.0);
                ui.paint.lines(Rect::new(row.x + 44.0, row.y + 12.0, tw, nh + 2.0), &name, 15.0, Weight::Bold, ink.text);
                if !c.note.is_empty() {
                    ui.paint.lines(Rect::new(row.x + 44.0, row.y + 15.0 + nh, tw, sh), &c.note, 13.5, Weight::Regular, ink.second);
                }
                if t.clicked {
                    hit = Some(self.press(c.id));
                }
            }
            y = row.bottom();
        }
        let marks = a.radios.iter().map(|c| (&c.name, a.radio == Some(c.id), Press::Radio(c.id))).chain(a.check.iter().map(|c| (&c.0, c.1, Press::Check(!c.1))));
        for (i, (name, on, press)) in marks.enumerate() {
            y += if i == 0 { 8.0 } else { 0.0 };
            let name = plain(name).0;
            let tw = full - 48.0;
            let h = ui.paint.high(&name, 15.0, Weight::Regular, tw);
            let row = Rect::new(x, y, full, h + 14.0);
            if draw {
                let key = id(("box-mark", i));
                let t = ui.touch(key, row);
                ui.paint.plate(row, 14.0, faded(ink.hover, t.wash));
                let spot = Rect::around(point(row.x + 20.0, row.y + 7.0 + h.min(20.0) / 2.0), 20.0, 20.0);
                let k = ui.spring(key, 5, if on { 1.0 } else { 0.0 }, 0.2, 1.0).clamp(0.0, 1.0);
                let round = if matches!(press, Press::Radio(_)) { 10.0 } else { 6.0 };
                ui.paint.ring(spot, round, 1.5, ink.third);
                ui.paint.plate(spot, round, faded(ink.lit, k));
                if matches!(press, Press::Radio(_)) {
                    ui.paint.disc(spot.center(), 4.0 * k, ink.on_lit);
                } else {
                    ui.paint.icon(spot.center(), Icon::Check, 12.0, faded(ink.on_lit, k), 0.0);
                }
                ui.paint.lines(Rect::new(row.x + 40.0, row.y + 7.0, tw, h + 2.0), &name, 15.0, Weight::Regular, ink.text);
                if t.clicked && !(on && matches!(press, Press::Radio(_))) {
                    hit = Some(press);
                }
            }
            y = row.bottom();
        }
        if !a.foot.is_empty() {
            y += 8.0;
            let h = ui.paint.high(&a.foot, 13.0, Weight::Regular, full - 16.0);
            if draw {
                ui.paint.lines(Rect::new(r.x + PAD, y, full - 16.0, h + 2.0), &a.foot, 13.0, Weight::Regular, ink.second);
            }
            y += h;
        }
        if !a.buttons.is_empty() {
            y += 18.0;
            let (row, w) = self.buttons(ui, full);
            let mut bx = x;
            for b in &a.buttons {
                let at = if row { Rect::new(bx, y, w, BUTTON) } else { Rect::new(x, y, full, BUTTON) };
                if draw {
                    let filled = lit.unwrap_or(a.first) == b.id;
                    if ui::controls::button(ui, id(("box-button", b.id)), at, &plain(&b.name).0, filled) {
                        hit = Some(self.press(b.id));
                    }
                }
                if row { bx += w + GAP } else { y += BUTTON + 8.0 }
            }
            y += if row { BUTTON } else { -8.0 };
        }
        (y + PAD - 8.0 - r.y, hit)
    }

    pub fn draw(&mut self, ui: &Ui, r: Rect) -> Act {
        if self.picture.is_none()
            && let Some((px, bgra)) = &self.asks.picture
        {
            self.picture = ui.paint.picture(*px, *px, bgra).ok();
        }
        if let (_, Some(press)) = self.lay(ui, r, true) {
            self.choose(press);
        }
        if self.done { Act::Close } else { Act::None }
    }
}

// What follows is about the windows of the other programs.

/// A string some window tells, without waiting for one that hangs.
fn text_of(h: HWND) -> Option<String> {
    let (mut buf, mut n) = (vec![0u16; 8192], 0usize);
    // SAFETY: the buffer is as long as is said; Windows carries this message to other programs.
    let ok = unsafe { SendMessageTimeoutW(h, WM_GETTEXT, WPARAM(buf.len()), LPARAM(buf.as_mut_ptr() as isize), SMTO_ABORTIFHUNG, 200, Some(&mut n)) };
    (ok.0 != 0).then(|| String::from_utf16_lossy(&buf[..n.min(buf.len())]))
}

fn number(h: HWND, msg: u32) -> usize {
    let mut n = 0usize;
    // SAFETY: a message without pointers.
    unsafe { SendMessageTimeoutW(h, msg, WPARAM(0), LPARAM(0), SMTO_ABORTIFHUNG, 200, Some(&mut n)) };
    n
}

fn class_of(h: HWND) -> String {
    let mut buf = [0u16; 64];
    // SAFETY: a query into a local.
    let n = unsafe { GetClassNameW(h, &mut buf) }.max(0) as usize;
    String::from_utf16_lossy(&buf[..n])
}

/// All that stands on a window: what it is, its number, and its style.
fn parts(h: HWND) -> Vec<(HWND, String, i32, u32)> {
    unsafe extern "system" fn each(h: HWND, to: LPARAM) -> BOOL {
        // SAFETY: the list outlives the call below.
        let to = unsafe { &mut *(to.0 as *mut Vec<HWND>) };
        to.push(h);
        (to.len() < 200).into()
    }
    // Its styles, but seen only where what it stands on is.
    // SAFETY: plain queries.
    let style = |h: HWND| unsafe {
        let is = GetWindowLongW(h, GWL_STYLE) as u32;
        if IsWindowVisible(h).as_bool() { is } else { is & !WS_VISIBLE.0 }
    };
    let mut all: Vec<HWND> = Vec::new();
    // SAFETY: plain queries about windows that may be gone by now.
    unsafe {
        let _ = EnumChildWindows(Some(h), Some(each), LPARAM((&raw mut all) as isize));
        all.into_iter().map(|h| (h, class_of(h), GetDlgCtrlID(h), style(h))).collect()
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Kind {
    Plain,
    Task,
}

/// By what stands on it: a message box, a task dialog, or a window of the program's own, which stays as it is.
fn kind(parts: &[(HWND, String, i32, u32)]) -> Option<Kind> {
    let count = |class: &str, id: std::ops::RangeInclusive<i32>| parts.iter().filter(|p| p.1 == class && id.contains(&p.2)).count();
    let (buttons, icons, texts) = (count("Button", 1..=11), count("Static", 20..=20), count("Static", 65535..=65535) + count("Static", -1..=-1));
    if buttons > 0 && buttons <= 4 && texts == 1 && icons <= 1 && buttons + icons + texts == parts.len() {
        return Some(Kind::Plain);
    }
    let seen = |p: &(HWND, String, i32, u32)| p.3 & WS_VISIBLE.0 != 0;
    let known = |p: &(HWND, String, i32, u32)| match p.1.as_str() {
        "DirectUIHWND" | "CtrlNotifySink" | "Button" => true,
        // A link in its words, or a bar that moves: those stay Windows' own.
        "ScrollBar" | "SysLink" | "msctls_progress32" => !seen(p) || p.1 == "ScrollBar",
        _ => false,
    };
    (parts.first().is_some_and(|p| p.1 == "DirectUIHWND") && parts.iter().all(known)).then_some(Kind::Task)
}

/// A warning, a question, a mistake, a word, the shield: how programs ask for them, and their numbers in the library with
/// the sharp ones.
const ICONS: [(PCWSTR, i32); 5] = [(IDI_WARNING, 84), (IDI_QUESTION, 99), (IDI_ERROR, 98), (IDI_INFORMATION, 81), (IDI_SHIELD, 78)];

/// The one all programs share, by its handle.
fn shared(which: usize) -> isize {
    // SAFETY: an icon that stays with Windows.
    unsafe { LoadIconW(None, ICONS[which].0) }.map_or(0, |i| i.0 as isize)
}

/// One of the icons of Windows, sharp at this size. Taking one out of its library takes a while: it is kept.
pub fn own_icon(which: usize, px: i32) -> Option<Vec<u8>> {
    static KEPT: Mutex<Vec<((usize, i32), Vec<u8>)>> = Mutex::new(Vec::new());
    if let Some(is) = KEPT.lock().ok()?.iter().find(|k| k.0 == (which, px)) {
        return Some(is.1.clone());
    }
    let mut path = [0u16; 260];
    let root = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into());
    path.iter_mut().zip(format!(r"{root}\System32\imageres.dll").encode_utf16().take(259)).for_each(|(to, c)| *to = c);
    let mut icon = [HICON::default()];
    // SAFETY: an icon of our own, freed after it was drawn.
    let drawn = unsafe {
        PrivateExtractIconsW(&path, -ICONS[which].1, px, px, Some(&mut icon), None, 0);
        let drawn = taskbar::icon_image(icon[0].0 as isize, px)?;
        let _ = DestroyIcon(icon[0]);
        drawn.to_premultiplied_bgra()
    };
    KEPT.lock().ok()?.push(((which, px), drawn.clone()));
    Some(drawn)
}

/// A window's icon in its corner, sharp where it is one of Windows' own.
fn picture(bgra: &[u8], px: u32, scale: f32) -> Option<(u32, Vec<u8>)> {
    let want = (PICTURE * scale).round().max(16.0) as i32;
    // What lies behind it is in its corner.
    let back = [bgra[0] as i32, bgra[1] as i32, bgra[2] as i32];
    let far = |mine: &[u8]| {
        let sum: i64 = bgra.chunks_exact(4).zip(mine.chunks_exact(4)).map(|(a, b)| (0..3).map(|c| i64::from((a[c] as i32 - (b[c] as i32 + back[c] * (255 - b[3] as i32) / 255)).abs())).sum::<i64>()).sum();
        sum / i64::from(px * px * 3)
    };
    let best = (0..ICONS.len()).filter_map(|w| Some((far(&taskbar::icon_image(shared(w), px as i32)?.to_premultiplied_bgra()), w))).min_by_key(|b| b.0).filter(|b| b.0 < 20);
    match best {
        Some((_, which)) => own_icon(which, want).map(|p| (want as u32, p)),
        None => Some((px, bgra.to_vec())),
    }
}

fn read_plain(h: HWND, parts: &[(HWND, String, i32, u32)], scale: f32) -> Option<Asks> {
    let mut asks = Asks { title: text_of(h)?, ..Default::default() };
    for (h, class, id, style) in parts {
        if class == "Button" {
            // One that cannot be pressed yet, or at all.
            if style & WS_DISABLED.0 != 0 {
                return None;
            }
            asks.buttons.push(Choice { name: text_of(*h)?, note: String::new(), id: *id });
            if style & 0xf == BS_DEFPUSHBUTTON as u32 {
                asks.first = *id;
            }
        } else if *id == 20 {
            let (icon, want) = (number(*h, PART_ICON) as isize, (PICTURE * scale).round().max(16.0) as i32);
            let own = (0..ICONS.len()).find(|w| icon == shared(*w)).and_then(|w| own_icon(w, want));
            asks.picture = Some((want as u32, own.or_else(|| taskbar::icon_image(icon, want).map(|i| i.to_premultiplied_bgra()))?));
        } else {
            asks.text = text_of(*h)?;
        }
    }
    if asks.first == 0 {
        asks.first = asks.buttons.first()?.id;
    }
    Some(asks)
}

/// The part of a window at `r` of the screen, though it is clear.
fn seen_at(h: HWND, r: RECT) -> Option<(u32, Vec<u8>)> {
    let mut all = RECT::default();
    // SAFETY: GDI objects made, used and freed here.
    unsafe {
        GetWindowRect(h, &mut all).ok()?;
        let (w, t) = (all.right - all.left, all.bottom - all.top);
        let px = (r.right - r.left).min(r.bottom - r.top);
        let (x, y) = (r.left - all.left, r.top - all.top);
        if !(12..=256).contains(&px) || x < 0 || y < 0 || x + px > w || y + px > t || w > 4000 || t > 4000 {
            return None;
        }
        let info = BITMAPINFO { bmiHeader: BITMAPINFOHEADER { biSize: size_of::<BITMAPINFOHEADER>() as u32, biWidth: w, biHeight: -t, biPlanes: 1, biBitCount: 32, ..Default::default() }, ..Default::default() };
        let dc = CreateCompatibleDC(None);
        let mut bits = std::ptr::null_mut();
        let out = CreateDIBSection(None, &info, DIB_RGB_COLORS, &mut bits, None, 0).ok().and_then(|section| {
            let before = SelectObject(dc, section.into());
            let drawn = PrintWindow(h, dc, PRINT_WINDOW_FLAGS(2)).as_bool();
            let _ = GdiFlush();
            let from = std::slice::from_raw_parts(bits.cast::<u8>(), (w * t * 4) as usize);
            let cut = drawn.then(|| (y..y + px).flat_map(|row| from[((row * w + x) * 4) as usize..][..(px * 4) as usize].chunks_exact(4).flat_map(|p| [p[0], p[1], p[2], 255])).collect());
            SelectObject(dc, before);
            let _ = DeleteObject(section.into());
            cut
        });
        let _ = DeleteDC(dc);
        Some((px as u32, out?))
    }
}

/// A task dialog, as programs for blind people read it. None where something stands on it that ours does not have.
fn read_task(h: HWND, scale: f32) -> Option<Asks> {
    // SAFETY: COM of this thread, which has no windows, for as long as it reads.
    unsafe {
        let uia: IUIAutomation = CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER).ok()?;
        let root = uia.ElementFromHandle(h).ok()?;
        let every = uia.CreateTrueCondition().ok()?;
        let find = || root.FindAll(TreeScope_Descendants, &every).ok();
        let ids = |all: &IUIAutomationElementArray| -> Option<Vec<(String, IUIAutomationElement)>> {
            (0..all.Length().ok()?).map(|i| all.GetElement(i).ok().and_then(|e| Some((e.CurrentAutomationId().ok()?.to_string(), e)))).collect()
        };
        let mut all = ids(&find()?)?;
        let there = |all: &[(String, IUIAutomationElement)], id: &str| all.iter().any(|e| e.0 == id);
        // What is folded away is said as well: ours shows it at once.
        if there(&all, "ExpandoButton") && !there(&all, "ExpandedInformationText") {
            let e = &all.iter().find(|e| e.0 == "ExpandoButton")?.1;
            e.GetCurrentPatternAs::<IUIAutomationInvokePattern>(UIA_InvokePatternId).ok()?.Invoke().ok()?;
            std::thread::sleep(Duration::from_millis(40));
            all = ids(&find()?)?;
            if !there(&all, "ExpandedInformationText") {
                return None;
            }
        }
        let mut asks = Asks { task: true, title: text_of(h)?, ..Default::default() };
        let mut notes = 0;
        // The window menu and the cross are a part of every window.
        let bar = all.iter().find(|(_, e)| e.CurrentControlType().is_ok_and(|t| t == UIA_TitleBarControlTypeId)).and_then(|(_, e)| e.CurrentBoundingRectangle().ok()).unwrap_or_default();
        for (id, e) in &all {
            if e.CurrentBoundingRectangle().is_ok_and(|r| r.bottom <= bar.bottom) {
                continue;
            }
            let name = || e.CurrentName().map(|n| n.to_string()).unwrap_or_default();
            let after = |start: &str| id.strip_prefix(start).and_then(|n| n.parse::<i32>().ok());
            let able = || e.CurrentIsEnabled().is_ok_and(|e| e.as_bool());
            match id.as_str() {
                "MainInstruction" => asks.head = name(),
                "ContentText" => asks.text = name(),
                "ExpandedInformationText" => asks.more = name(),
                "FootnoteText" => asks.foot = name(),
                "MainIcon" => asks.picture = e.CurrentBoundingRectangle().ok().and_then(|r| seen_at(h, r)).and_then(|(px, b)| picture(&b, px, scale)),
                "VerificationCheckBox" => {
                    let on = e.GetCurrentPatternAs::<IUIAutomationTogglePattern>(UIA_TogglePatternId).ok()?.CurrentToggleState().ok()? == ToggleState_On;
                    asks.check = Some((name(), on));
                }
                "FootnoteIcon" | "ExpandoButton" => {}
                // What Windows builds it from, which says nothing.
                "" if e.CurrentControlType().is_ok_and(|t| [UIA_PaneControlTypeId, UIA_ScrollBarControlTypeId, UIA_GroupControlTypeId, UIA_ThumbControlTypeId].contains(&t)) => {}
                _ => {
                    if !able() {
                        return None;
                    }
                    if let Some(id) = after("CommandLink_") {
                        let note = e.CurrentHelpText().map(|n| n.to_string()).unwrap_or_default();
                        notes += usize::from(!note.is_empty());
                        asks.links.push(Choice { name: name(), note, id });
                    } else if let Some(id) = after("CommandButton_") {
                        asks.buttons.push(Choice { name: name(), note: String::new(), id });
                    } else if let Some(id) = after("RadioButton_") {
                        if e.GetCurrentPatternAs::<IUIAutomationSelectionItemPattern>(UIA_SelectionItemPatternId).ok().and_then(|s| s.CurrentIsSelected().ok()).is_some_and(|on| on.as_bool()) {
                            asks.radio = Some(id);
                        }
                        asks.radios.push(Choice { name: name(), note: String::new(), id });
                    } else {
                        return None;
                    }
                    if asks.first == 0 && e.CurrentHasKeyboardFocus().is_ok_and(|f| f.as_bool()) {
                        asks.first = after("CommandLink_").or(after("CommandButton_")).unwrap_or(0);
                    }
                }
            }
        }
        // Words under a choice that cannot be read from here must not be left out.
        if parts(h).iter().filter(|p| p.1 == "Button" && matches!(p.3 & 0xf, 0xe | 0xf) && number(p.0, NOTE_LENGTH) > 0).count() > notes {
            return None;
        }
        if asks.first == 0 {
            asks.first = asks.buttons.first().or(asks.links.first())?.id;
        }
        (!asks.head.is_empty() || !asks.text.is_empty()).then_some(asks)
    }
}

/// Makes it clear, unless it plays with that itself or may not be touched.
fn hide(h: HWND) -> bool {
    // SAFETY: styles of a window that may be gone; without the right to change it nothing happens.
    unsafe {
        let ex = GetWindowLongW(h, GWL_EXSTYLE) as u32;
        if ex & WS_EX_LAYERED.0 != 0 || SetPropW(h, MARK, Some(HANDLE(1 as _))).is_err() {
            return false;
        }
        SetWindowLongW(h, GWL_EXSTYLE, (ex | WS_EX_LAYERED.0) as i32);
        if SetLayeredWindowAttributes(h, COLORREF(0), 0, LWA_ALPHA).is_err() {
            unhide(h);
            return false;
        }
    }
    true
}

fn unhide(h: HWND) {
    // SAFETY: as in `hide`, for one that carries our mark.
    unsafe {
        if GetPropW(h, MARK).is_invalid() {
            return;
        }
        let _ = SetLayeredWindowAttributes(h, COLORREF(0), 255, LWA_ALPHA);
        SetWindowLongW(h, GWL_EXSTYLE, (GetWindowLongW(h, GWL_EXSTYLE) as u32 & !WS_EX_LAYERED.0) as i32);
        let _ = RemovePropW(h, MARK);
        let _ = RedrawWindow(Some(h), None, None, RDW_ERASE | RDW_INVALIDATE | RDW_FRAME | RDW_ALLCHILDREN);
    }
}

/// Whoever made windows clear and went without a word: they are seen again.
fn sweep() {
    unsafe extern "system" fn each(h: HWND, _: LPARAM) -> BOOL {
        unhide(h);
        true.into()
    }
    // SAFETY: the callback only looks at each window.
    let _ = unsafe { EnumWindows(Some(each), LPARAM(0)) };
}

struct Open {
    theirs: HWND,
    kind: Kind,
    ours: Option<HWND>,
    /// It was in front, so ours comes there.
    front: bool,
    asked: Instant,
    reading: bool,
}

struct Read {
    theirs: isize,
    asks: Option<Asks>,
}

static THREAD: AtomicU32 = AtomicU32::new(0);
static DONE: Mutex<Vec<Read>> = Mutex::new(Vec::new());

thread_local! {
    static ALL: RefCell<Vec<Open>> = const { RefCell::new(Vec::new()) };
    static DEVICE: RefCell<Option<Device>> = const { RefCell::new(None) };
    static TIMER: Cell<usize> = const { Cell::new(0) };
}

/// Starts or ends it, as the settings say.
pub fn settings(c: &crate::config::Config) {
    static WAS: Mutex<Option<std::thread::JoinHandle<()>>> = Mutex::new(None);
    let Ok(mut was) = WAS.lock() else { return };
    if c.boxes == was.is_some() {
        return;
    }
    if let Some(t) = was.take() {
        // SAFETY: a message to our own thread, which has its queue before its number is known.
        let _ = unsafe { PostThreadMessageW(THREAD.swap(0, Relaxed), WM_QUIT, WPARAM(0), LPARAM(0)) };
        let _ = t.join();
        return;
    }
    let (tell, told) = std::sync::mpsc::channel();
    *was = std::thread::Builder::new().name("boxes".into()).spawn(move || run(&tell)).ok();
    // Its queue is there: an end asked for right away reaches it.
    let _ = told.recv_timeout(Duration::from_secs(2));
}

/// The same from a program of its own, for the tests of it.
pub fn alone() {
    run(&std::sync::mpsc::channel().0);
}

fn run(tell: &std::sync::mpsc::Sender<()>) {
    // SAFETY: hooks and messages of this thread alone.
    unsafe {
        let mut msg = MSG::default();
        let _ = PeekMessageW(&mut msg, None, WM_USER, WM_USER, PM_NOREMOVE);
        THREAD.store(GetCurrentThreadId(), Relaxed);
        let _ = tell.send(());
        sweep();
        let hook = |e| SetWinEventHook(e, e, None, Some(came), 0, 0, WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS);
        // These are rare: nothing runs while no window of this kind comes.
        let hooks = [EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_DIALOGSTART, EVENT_SYSTEM_DIALOGEND].map(hook);
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            if msg.hwnd.is_invalid() && msg.message == READ {
                for r in DONE.lock().map(|mut d| std::mem::take(&mut *d)).unwrap_or_default() {
                    arrived(HWND(r.theirs as _), r.asks);
                }
                continue;
            }
            if msg.hwnd.is_invalid() && msg.message == WM_TIMER {
                look();
                continue;
            }
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        for h in hooks {
            let _ = UnhookWinEvent(h);
        }
        for o in ALL.take() {
            unhide(o.theirs);
        }
        float::forget_all();
        DEVICE.take();
    }
}

unsafe extern "system" fn came(_: HWINEVENTHOOK, event: u32, h: HWND, _: i32, _: i32, _: u32, _: u32) {
    let known = ALL.with_borrow(|all| all.iter().find(|o| o.theirs == h).map(|o| o.ours));
    match (known, event) {
        (Some(_), EVENT_SYSTEM_DIALOGEND) => look(),
        // Clicked in the program behind, or picked while switching: ours stands for it.
        (Some(Some(ours)), EVENT_SYSTEM_FOREGROUND) if float::with(ours, |f| f.is_open()) == Some(true) => crate::window::front_us(ours),
        (None, EVENT_SYSTEM_FOREGROUND | EVENT_SYSTEM_DIALOGSTART) if class_of(h) == CLASS => begin(h),
        _ => {}
    }
}

/// Whether a program reads the screen aloud: it needs the window that is really there.
fn read_aloud() -> bool {
    let mut on = BOOL(0);
    // SAFETY: a query into a local.
    let _ = unsafe { SystemParametersInfoW(SPI_GETSCREENREADER, 0, Some((&raw mut on).cast()), SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0)) };
    on.as_bool()
}

fn begin(h: HWND) {
    // SAFETY: a query about a window.
    if unsafe { !IsWindowVisible(h).as_bool() } || read_aloud() {
        return;
    }
    let Some(kind) = kind(&parts(h)) else { return };
    if !hide(h) {
        return;
    }
    // SAFETY: a query.
    let front = unsafe { GetForegroundWindow() } == h;
    ALL.with_borrow_mut(|all| all.push(Open { theirs: h, kind, ours: None, front, asked: Instant::now(), reading: true }));
    clock(true);
    read(h, kind);
}

/// Reads it on a thread of its own: another program is waited for.
fn read(h: HWND, kind: Kind) {
    let (h, to, scale) = (h.0 as isize, THREAD.load(Relaxed), scale_at(h));
    let read = move || {
        let theirs = HWND(h as _);
        let asks = match kind {
            Kind::Plain => read_plain(theirs, &parts(theirs), scale),
            // SAFETY: COM of this thread, balanced.
            Kind::Task => unsafe {
                let com = CoInitializeEx(None, COINIT_MULTITHREADED).is_ok();
                let asks = read_task(theirs, scale);
                if com {
                    CoUninitialize();
                }
                asks
            },
        };
        if let Ok(mut d) = DONE.lock() {
            d.push(Read { theirs: h, asks });
        }
        // SAFETY: a message without pointers.
        let _ = unsafe { PostThreadMessageW(to, READ, WPARAM(0), LPARAM(0)) };
    };
    let _ = std::thread::Builder::new().name("box".into()).spawn(read);
}

fn scale_at(h: HWND) -> f32 {
    let mut r = RECT::default();
    // SAFETY: a query into a local.
    let _ = unsafe { GetWindowRect(h, &mut r) };
    float::monitor_at(POINT { x: (r.left + r.right) / 2, y: (r.top + r.bottom) / 2 }).1
}

fn arrived(theirs: HWND, asks: Option<Asks>) {
    let Some((ours, front)) = ALL.with_borrow_mut(|all| all.iter_mut().find(|o| o.theirs == theirs).map(|o| {
        o.reading = false;
        (o.ours, o.front)
    })) else {
        return;
    };
    let Some(asks) = asks else { return give_up(theirs) };
    // Nothing new in it.
    if ours.is_some_and(|h| float::with(h, |f| f.is_open() && matches!(&f.view, View::Box(b) if b.asks == asks)) == Some(true)) {
        return;
    }
    if show(theirs, ours, asks, front).is_err() {
        give_up(theirs);
    }
}

fn show(theirs: HWND, ours: Option<HWND>, asks: Asks, front: bool) -> Result<()> {
    let ours = match ours {
        Some(h) => {
            float::with(h, |f| if let View::Box(b) = &mut f.view { b.says(asks) });
            h
        }
        None => {
            let dev = DEVICE.with_borrow_mut(|d| match d {
                Some(d) => Ok(d.clone()),
                None => Device::new().inspect(|n| *d = Some(n.clone())),
            })?;
            let h = float::make(&dev, false, |_| View::Box(Boxed::new(asks)))?;
            ALL.with_borrow_mut(|all| all.iter_mut().filter(|o| o.theirs == theirs).for_each(|o| o.ours = Some(h)));
            h
        }
    };
    let mut r = RECT::default();
    // SAFETY: a query into a local.
    unsafe { GetWindowRect(theirs, &mut r)? };
    let middle = POINT { x: (r.left + r.right) / 2, y: (r.top + r.bottom) / 2 };
    let (screen, scale) = float::monitor_at(middle);
    let fits = float::with(ours, |f| -> Result<bool> {
        f.ready_for(scale)?;
        let View::Box(b) = &f.view else { return Ok(false) };
        let size = b.size(f.ui_ref());
        // Longer than the screen: Windows can scroll it.
        if (size.1 + 2.0 * ROOM) * scale > (screen.bottom - screen.top) as f32 {
            return Ok(false);
        }
        let half = |v: f32| ((v / 2.0 + ROOM) * scale) as i32;
        f.show_at(size, POINT { x: middle.x - half(size.0), y: middle.y - half(size.1) })?;
        Ok(true)
    });
    if !matches!(fits, Some(Ok(true))) {
        return Err(E_FAIL.into());
    }
    // SAFETY: our own window: over the programs only where theirs is too.
    unsafe {
        if GetWindowLongW(theirs, GWL_EXSTYLE) as u32 & WS_EX_TOPMOST.0 == 0 {
            let _ = SetWindowPos(ours, Some(HWND_NOTOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
        }
        if front || GetForegroundWindow() == theirs {
            crate::window::front_us(ours);
        }
    }
    Ok(())
}

/// Windows' own window is seen again, and ours goes.
fn give_up(theirs: HWND) {
    let Some(o) = ALL.with_borrow_mut(|all| all.iter().position(|o| o.theirs == theirs).map(|i| all.swap_remove(i))) else { return };
    unhide(theirs);
    if let Some(ours) = o.ours {
        float::forget(ours);
        if o.front {
            crate::window::front_us(theirs);
        }
    }
    rest();
}

/// What was chosen on ours, pressed on theirs. It comes to the front first: Windows then gives the front back to the
/// window behind it, as ever.
fn press(theirs: HWND, all: Vec<Press>) {
    // SAFETY: messages without pointers to a window that may be gone.
    unsafe {
        for p in all {
            let (msg, w, l) = match p {
                Press::Plain(id) => (WM_COMMAND, id as usize, 0),
                Press::Task(id) => (TASK_BUTTON, id as usize, 0),
                Press::Radio(id) => (TASK_RADIO, id as usize, 0),
                Press::Check(on) => (TASK_CHECK, usize::from(on), 0),
            };
            if matches!(p, Press::Plain(_) | Press::Task(_)) {
                crate::window::front_us(theirs);
            }
            let _ = PostMessageW(Some(theirs), msg, WPARAM(w), LPARAM(l));
        }
    }
}

/// After a frame of one of ours: what was chosen on it.
pub fn settle(ours: HWND) {
    let chosen = float::with(ours, |f| if let View::Box(b) = &mut f.view { std::mem::take(&mut b.chosen) } else { Vec::new() }).unwrap_or_default();
    if chosen.is_empty() {
        return;
    }
    let theirs = ALL.with_borrow_mut(|all| {
        all.iter_mut().find(|o| o.ours == Some(ours)).map(|o| {
            o.asked = Instant::now();
            o.theirs
        })
    });
    if let Some(theirs) = theirs {
        press(theirs, chosen);
    }
}

/// While any is open, four times a second: whether theirs is still there, and says the same.
fn look() {
    let all: Vec<(HWND, Kind, Option<HWND>, Instant, bool)> = ALL.with_borrow(|all| all.iter().map(|o| (o.theirs, o.kind, o.ours, o.asked, o.reading)).collect());
    for (theirs, kind, ours, asked, reading) in all {
        // SAFETY: queries about a window that may be gone.
        let (there, able) = unsafe { (IsWindow(Some(theirs)).as_bool() && IsWindowVisible(theirs).as_bool(), IsWindowEnabled(theirs).as_bool()) };
        let (open, shown) = ours.and_then(|h| float::with(h, |f| (f.is_open(), f.is_shown()))).unwrap_or_default();
        if !there {
            if let Some(h) = ours.filter(|_| open) {
                float::with(h, float::Float::close);
            } else if !shown {
                if let Some(h) = ours {
                    float::forget(h);
                }
                ALL.with_borrow_mut(|all| all.retain(|o| o.theirs != theirs));
            }
        } else if reading {
            if asked.elapsed() > PATIENCE {
                give_up(theirs);
            }
        } else if able && asked.elapsed() > Duration::from_millis(900) {
            // Other words by now, or it did not go when it was pressed: it asks again.
            ALL.with_borrow_mut(|all| all.iter_mut().filter(|o| o.theirs == theirs).for_each(|o| (o.asked, o.reading) = (Instant::now(), true)));
            read(theirs, kind);
        }
    }
    rest();
}

fn clock(on: bool) {
    // SAFETY: a timer of this thread without a window.
    unsafe {
        if on && TIMER.get() == 0 {
            TIMER.set(SetTimer(None, 0, 250, None));
        } else if !on && TIMER.get() != 0 {
            let _ = KillTimer(None, TIMER.replace(0));
        }
    }
}

/// With none open nothing is held and nothing runs.
fn rest() {
    if ALL.with_borrow(Vec::is_empty) {
        clock(false);
        if let Some(d) = DEVICE.take() {
            d.trim();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn part(class: &str, id: i32, style: u32) -> (HWND, String, i32, u32) {
        (HWND::default(), class.into(), id, style)
    }

    #[test]
    fn only_what_is_known_whole_is_taken() {
        let ask = [part("Button", 6, 1), part("Button", 7, 0), part("Static", 20, 0), part("Static", 65535, 0)];
        assert_eq!(kind(&ask), Some(Kind::Plain));
        // A window of a program with a field, a box to tick or words of its own.
        for more in [part("Edit", 100, 0), part("Button", 1001, 3), part("Static", 1002, 0)] {
            assert_eq!(kind(&[&ask[..], &[more]].concat()), None);
        }
        assert_eq!(kind(&[]), None);
        let task = [part("DirectUIHWND", 0, WS_VISIBLE.0), part("CtrlNotifySink", 0, 0), part("SysLink", 0, 0), part("Button", 0, WS_VISIBLE.0)];
        assert_eq!(kind(&task), Some(Kind::Task));
        for more in [part("SysLink", 0, WS_VISIBLE.0), part("msctls_progress32", 0, WS_VISIBLE.0), part("Edit", 0, 0)] {
            assert_eq!(kind(&[&task[..], &[more]].concat()), None);
        }
    }

    #[test]
    fn keys_go_through_the_buttons() {
        let choice = |name: &str, id| Choice { name: name.into(), id, ..Default::default() };
        let asks = Asks { buttons: vec![choice("&Yes", 6), choice("&No", 7), choice("Cancel", 2)], first: 7, ..Default::default() };
        let pressed = |keys: &[VIRTUAL_KEY]| {
            let mut b = Boxed::new(asks.clone());
            keys.iter().for_each(|k| b.key(*k));
            b.chosen
        };
        assert_eq!(pressed(&[VK_RETURN]), [Press::Plain(7)]);
        assert_eq!(pressed(&[VK_RIGHT, VK_RETURN, VK_RETURN]), [Press::Plain(2)], "once only");
        assert_eq!(pressed(&[VK_RIGHT, VK_RIGHT, VK_RETURN]), [Press::Plain(6)]);
        assert_eq!(pressed(&[VK_ESCAPE]), [Press::Plain(2)]);
        let mut b = Boxed::new(Asks { buttons: asks.buttons[..2].to_vec(), ..asks.clone() });
        b.key(VK_ESCAPE);
        assert!(b.chosen.is_empty(), "yes or no cannot be cancelled");
        b.typed('Y');
        assert_eq!(b.chosen, [Press::Plain(6)]);
        assert_eq!(plain("Save && &quit"), ("Save & quit".into(), Some('q')));
    }
}

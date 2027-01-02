//! The page of Notepad: tabs at the top, the words, and glass for what floats over them.

use super::keep;
use super::text::{Pos, Text};
use crate::config::Config;
use crate::field::{Field, held};
use crate::tabs;
use render::Device;
use render::glass::board::Pane;
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::time::{Instant, SystemTime};
use ui::alert::{Alert, Tone};
use ui::controls::{bar, button, orb};
use ui::ink::{Ink, faded};
use ui::list::{Act, List, act, choice};
use ui::paint::Block;
use ui::popup::Popup;
use ui::{Icon, Point, Rect, Side, Ui, Weight, id, point};
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows_core::Result;

const TOP: f32 = 62.0;
const LOW: f32 = 58.0;
const PAD: f32 = 26.0;
/// A line longer than two of these is laid out in pieces of it, however wide the window is.
const PIECE: usize = 2048;
const TWICE: (f32, f32) = (0.45, 5.0);
/// So many places are looked for.
const MANY: usize = 20_000;
/// More than this is only kept when the window closes, not every few seconds.
const HEAVY: usize = 8 << 20;

pub enum Do {
    Min,
    Max,
    Close,
    Open,
    OpenPath(String),
    /// Asks where to, then goes on to close the tab if that was wanted.
    SaveAs(u64, bool),
}

/// A line and one of its pieces.
type Unit = (usize, usize);

pub struct Tab {
    pub n: u64,
    pub path: Option<String>,
    pub text: Text,
    /// What stands at the top of the page, and how far it is pushed out.
    top: (Unit, f32),
    left: f32,
    /// Where up and down want to go.
    goal: Option<f32>,
    /// The file as this knows it.
    time: Option<SystemTime>,
    pub loading: bool,
}

impl Tab {
    fn new(path: Option<String>, text: Text) -> Self {
        static COUNT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
        let n = COUNT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        Self { n, time: path.as_deref().and_then(time_of), path, text, top: ((0, 0), 0.0), left: 0.0, goal: None, loading: false }
    }

    pub fn name(&self) -> String {
        self.path.as_ref().and_then(|p| std::path::Path::new(p).file_name()).map_or("Untitled".into(), |n| n.to_string_lossy().into_owned())
    }

    fn empty(&self) -> bool {
        self.path.is_none() && !self.loading && self.text.lines.len() == 1 && self.text.lines[0].is_empty()
    }

    /// Its words would be lost.
    pub fn wants(&self) -> bool {
        !self.loading && !self.empty() && self.text.dirty()
    }
}

pub fn time_of(path: &str) -> Option<SystemTime> {
    std::fs::metadata(path).ok()?.modified().ok()
}

/// What lies behind a row that has more: the files that were open lately.
fn behind(pick: Pick, recent: &[String]) -> Option<List<'static, Pick>> {
    let name = |p: &String| std::path::Path::new(p).file_name().map_or_else(|| p.clone(), |n| n.to_string_lossy().into_owned());
    (pick == Pick::Recent).then(|| List::default().and(recent.iter().enumerate().map(|(i, p)| act(Icon::List, name(p), Pick::Lately(i)))).and([act(Icon::Trash, "Clear", Pick::Forget).red(true)]))
}

#[derive(Clone, Copy, PartialEq)]
enum Typing {
    Text,
    Find,
    With,
    GoTo,
}

#[derive(Clone, Copy, PartialEq)]
enum Pick {
    New,
    Open,
    Recent,
    /// One of the files that were open lately; none of them.
    Lately(usize),
    Forget,
    Save,
    SaveAs,
    Find,
    Replace,
    GoTo,
    Duplicate,
    Wrap,
    Larger,
    Smaller,
    Reveal,
    Settings,
    Undo,
    Redo,
    Cut,
    Copy,
    Paste,
    All,
    Code(usize),
    End(usize),
}

#[derive(Default)]
struct Find {
    open: bool,
    replace: bool,
    what: Field,
    with: Field,
    hits: Vec<(Pos, Pos)>,
    /// For which tab, words and state of them.
    known: (u64, u64, String),
    now: usize,
    last: Rect,
}

#[derive(Clone, Copy, PartialEq)]
enum Asks {
    /// The tab closes with words that are not saved.
    Shut,
    /// The file changed since it was read.
    Over(bool),
}

pub struct Page {
    pub ui: Ui,
    pub maximized: bool,
    pub focused: bool,
    pub conf: Config,
    pub tabs: Vec<Tab>,
    pub now: usize,
    strip: tabs::Strip,
    typing: Typing,
    blocks: RefCell<(u64, HashMap<Unit, Rc<Block>>)>,
    /// What was drawn last, and where its top was.
    seen: Vec<(Unit, f32)>,
    /// How far the page still has to go.
    owed: f32,
    find: Find,
    /// Go-to-line bar (`Ctrl+G`).
    goto_open: bool,
    goto_field: Field,
    recent: Vec<String>,
    menu: Popup<Pick>,
    ask: Option<(Asks, Alert<usize>)>,
    /// The last press, how many in a row, and what it took.
    press: Option<(Instant, Point, u8)>,
    hand: Option<(Pos, Pos, u8)>,
    /// The scroll bar is in the hand, this far from its top.
    bar: Option<f32>,
    pill: Rect,
    since: Instant,
    pub note: Option<String>,
    /// The first half of a letter that comes in two.
    half: Option<u16>,
    kept: u64,
    frame: u64,
    act: Vec<Do>,
}

fn inside(r: Rect, p: Point) -> bool {
    p.x >= r.x && p.x < r.right() && p.y >= r.y && p.y < r.bottom()
}

fn pieces(l: &str) -> usize {
    if l.len() <= 2 * PIECE { 1 } else { l.len().div_ceil(PIECE) }
}

fn cut(l: &str, k: usize) -> usize {
    let mut at = (k * PIECE).min(l.len());
    while !l.is_char_boundary(at) {
        at -= 1;
    }
    at
}

fn span(l: &str, k: usize) -> (usize, usize) {
    if pieces(l) == 1 { (0, l.len()) } else { (cut(l, k), cut(l, k + 1)) }
}

/// Letters in UTF-16 before a byte.
fn units(s: &str, byte: usize) -> usize {
    s[..byte.min(s.len())].chars().map(char::len_utf16).sum()
}

fn byte(s: &str, units: usize) -> usize {
    let mut n = 0;
    s.char_indices().find(|(_, c)| { let here = n >= units; n += c.len_utf16(); here }).map_or(s.len(), |(i, _)| i)
}

/// Letters that would break the line, or that nothing shows, get a sign.
fn shown(s: &str) -> Vec<u16> {
    let one = |c: char| match c {
        '\t' => c,
        c if (c as u32) < 0x20 => char::from_u32(0x2400 + c as u32).unwrap_or(' '),
        '\u{85}' | '\u{2028}' | '\u{2029}' => '\u{2424}',
        c => c,
    };
    let mut b = [0; 2];
    s.chars().flat_map(|c| one(c).encode_utf16(&mut b).to_vec()).collect()
}

fn paste() -> Option<String> {
    start::sources::clipboard_text(Default::default())
}

fn copy(s: &str) -> bool {
    // SAFETY: a plain query; the clipboard wants a window that owns what is put there.
    !s.is_empty() && start::sources::copy_text(unsafe { GetActiveWindow() }, &s.replace('\n', "\r\n"))
}

impl Page {
    pub fn new(dev: &Device, size: (u32, u32), scale: f32, dark: bool) -> Result<Self> {
        let mut ui = Ui::new(dev, size, scale, dark)?;
        ui.ink = Ink::page(dark);
        let mut tabs: Vec<Tab> = keep::read().into_iter().map(|(p, t)| Tab::new(p, t)).collect();
        if tabs.is_empty() {
            tabs.push(Tab::new(None, Text::default()));
        }
        Ok(Self {
            ui,
            maximized: false,
            focused: true,
            conf: Config::load(),
            now: tabs.len() - 1,
            tabs,
            strip: tabs::Strip::default(),
            typing: Typing::Text,
            blocks: RefCell::default(),
            seen: Vec::new(),
            owed: 0.0,
            find: Find::default(),
            goto_open: false,
            goto_field: Field::default(),
            recent: Vec::new(),
            menu: Popup::default(),
            ask: None,
            press: None,
            hand: None,
            bar: None,
            pill: Rect::default(),
            since: Instant::now(),
            note: None,
            half: None,
            kept: 0,
            frame: 0,
            act: Vec::new(),
        })
    }

    fn tab(&self) -> &Tab {
        &self.tabs[self.now]
    }

    fn text(&mut self) -> &mut Text {
        &mut self.tabs[self.now].text
    }

    pub fn open_goto_film(&mut self) {
        self.pick(Pick::GoTo);
    }

    pub fn title(&self) -> String {
        let t = self.tab();
        format!("{}{} - Notepad", if t.wants() { "*" } else { "" }, t.name())
    }

    // ---- tabs and files

    /// Shows a file, in the tab it already has or in a new one. Gives that tab when it has yet to be read.
    pub fn open(&mut self, path: &str) -> Option<u64> {
        if let Some(i) = self.tabs.iter().position(|t| t.path.as_ref().is_some_and(|p| p.eq_ignore_ascii_case(path))) {
            self.show(i);
            return None;
        }
        let mut new = Tab::new(Some(path.to_string()), Text::default());
        // A file that is not there yet is made by saving it.
        new.loading = std::path::Path::new(path).exists();
        let n = new.loading.then_some(new.n);
        if self.tab().empty() {
            self.tabs[self.now] = new;
        } else {
            self.tabs.insert(self.now + 1, new);
            self.now += 1;
        }
        self.show(self.now);
        n
    }

    pub fn loaded(&mut self, n: u64, got: std::result::Result<Text, String>) {
        let Some(i) = self.tabs.iter().position(|t| t.n == n) else { return };
        match got {
            Ok(text) => {
                let t = &mut self.tabs[i];
                (t.text, t.loading, t.top, t.left) = (text, false, ((0, 0), 0.0), 0.0);
            }
            Err(why) => {
                self.drop_tab(i);
                self.note = Some(why);
            }
        }
        self.blocks.get_mut().1.clear();
    }

    /// The window comes to the front: files that other programs changed are read again, unless
    /// something in them is not saved here. Gives those to read.
    pub fn look_again(&mut self) -> Vec<(u64, String)> {
        let mut out = Vec::new();
        for t in self.tabs.iter_mut().filter(|t| !t.loading && !t.text.dirty()) {
            let Some(p) = &t.path else { continue };
            let new = time_of(p);
            if new.is_some() && new != t.time {
                t.time = new;
                out.push((t.n, p.clone()));
            }
        }
        out
    }

    /// Read again: the caret and the page stay where they were as far as they can.
    pub fn reloaded(&mut self, n: u64, text: Text) {
        let Some(t) = self.tabs.iter_mut().find(|t| t.n == n && !t.text.dirty()) else { return };
        let last = text.lines.len() - 1;
        let line = t.text.at.0.min(last);
        t.text = text;
        t.text.put((line, 0), false);
        if t.top.0.0 > last {
            t.top = ((last, 0), 0.0);
        }
        t.top.0.1 = t.top.0.1.min(pieces(&t.text.lines[t.top.0.0]) - 1);
        self.blocks.get_mut().1.clear();
    }

    fn show(&mut self, i: usize) {
        self.now = i.min(self.tabs.len() - 1);
        (self.owed, self.hand, self.typing, self.since) = (0.0, None, Typing::Text, Instant::now());
    }

    pub fn new_tab(&mut self) {
        self.tabs.push(Tab::new(None, Text::default()));
        self.show(self.tabs.len() - 1);
    }

    fn shut(&mut self, i: usize) {
        if self.tabs[i].wants() {
            self.show(i);
            self.asks(Asks::Shut);
        } else {
            self.drop_tab(i);
        }
    }

    fn drop_tab(&mut self, i: usize) {
        self.tabs.remove(i);
        if self.tabs.is_empty() {
            self.tabs.push(Tab::new(None, Text::default()));
            self.act.push(Do::Close);
        }
        let now = if i < self.now || self.now >= self.tabs.len() { self.now.saturating_sub(1) } else { self.now };
        self.show(now);
    }

    fn asks(&mut self, what: Asks) {
        // A question grows out of the tab it is about.
        let from = self.strip.at.get(self.now).copied().unwrap_or_default();
        let (title, about, picks) = match what {
            Asks::Shut => (format!("Save \u{201c}{}\u{201d}?", self.tab().name()), "What you wrote is not saved yet.", ["Save", "Don\u{2019}t save"]),
            Asks::Over(_) => ("Another program changed this file".into(), "Saving puts your version in its place.", ["Save anyway", "Save as\u{2026}"]),
        };
        let picks = [("Cancel", Tone::Cancel, 2), (picks[1], Tone::Plain, 1), (picks[0], Tone::Main, 0)];
        self.ask = Some((what, Alert::new(&self.ui, from, title, about, picks)));
    }

    fn save(&mut self, shut: bool) {
        let t = self.tab();
        let Some(path) = t.path.clone() else { return self.act.push(Do::SaveAs(t.n, shut)) };
        if t.loading {
            return;
        }
        if t.time.is_some() && time_of(&path).is_some_and(|new| Some(new) != t.time) {
            return self.asks(Asks::Over(shut));
        }
        self.write(shut);
    }

    fn write(&mut self, shut: bool) {
        let i = self.now;
        let t = &mut self.tabs[i];
        let Some(path) = t.path.clone() else { return };
        match super::save(&path, &t.text.bytes()) {
            Ok(()) => {
                t.text.is_saved();
                t.time = time_of(&path);
                self.note = None;
                if shut {
                    self.drop_tab(i);
                }
            }
            Err(e) => {
                self.note = Some(match e.kind() {
                    std::io::ErrorKind::PermissionDenied => "Could not save: you don\u{2019}t have permission to change this file or folder.".into(),
                    std::io::ErrorKind::NotFound => "Could not save: its folder isn\u{2019}t there anymore.".into(),
                    std::io::ErrorKind::StorageFull => "Could not save: the disk is full. Free some space and try again.".into(),
                    _ => "Could not save this file. Check that it isn\u{2019}t open elsewhere and try again.".into(),
                });
            }
        }
    }

    /// The place that was chosen for a tab.
    pub fn save_to(&mut self, n: u64, path: String, shut: bool) {
        let Some(i) = self.tabs.iter().position(|t| t.n == n) else { return };
        self.now = i;
        let t = &mut self.tabs[i];
        (t.path, t.time) = (Some(path), None);
        self.write(shut);
    }

    /// Something changed that is not kept yet.
    pub fn to_keep(&self) -> bool {
        self.state() != self.kept
    }

    fn state(&self) -> u64 {
        self.tabs.iter().filter(|t| t.wants()).fold(0, |s, t| s.wrapping_mul(31).wrapping_add(t.n * 7919 + t.text.version + 1))
    }

    pub fn keep(&mut self, closing: bool) {
        let all = || self.tabs.iter().filter(|t| t.wants());
        if !closing && all().map(|t| t.text.lines.iter().map(String::len).sum::<usize>()).sum::<usize>() > HEAVY {
            return;
        }
        let new = self.state();
        if new == self.kept && !closing {
            return;
        }
        let picture = keep::picture(all().map(|t| (t.path.as_deref(), &t.text)));
        self.kept = new;
        if closing {
            keep::write(&picture);
        } else {
            std::thread::spawn(move || keep::write(&picture));
        }
    }

    /// The settings may have changed.
    pub fn again(&mut self) {
        self.conf = Config::load();
    }

    fn set(&mut self, f: impl FnOnce(&mut Config)) {
        self.conf = Config::change(f);
    }

    // ---- how the lines lie

    fn area(&self) -> Rect {
        let b = self.ui.board.bounds();
        Rect::new(PAD, TOP, (b.w - 2.0 * PAD - 6.0).max(40.0), (b.h - TOP - LOW).max(40.0))
    }

    fn size(&self) -> f32 {
        self.conf.letters as f32
    }

    fn block(&self, u: Unit) -> Rc<Block> {
        let t = self.tab();
        let a = self.area();
        let sum = [t.n, t.text.version, a.w.to_bits().into(), self.size().to_bits().into(), self.conf.wrap.into()].iter().fold(7u64, |s, v| s.wrapping_mul(0x9E37_79B9_7F4A_7C15).rotate_left(23) ^ v);
        let mut known = self.blocks.borrow_mut();
        if known.0 != sum || known.1.len() > 800 {
            known.1.clear();
            known.0 = sum;
        }
        let l = &t.text.lines[u.0];
        known.1.entry(u).or_insert_with(|| {
            let (from, to) = span(l, u.1);
            let wide = (self.conf.wrap || pieces(l) > 1).then_some(a.w);
            Rc::new(self.ui.paint.block(&shown(&l[from..to]), self.size(), wide).unwrap_or_else(|| self.ui.paint.block(&[], self.size(), None).expect("an empty line can be laid out")))
        }).clone()
    }

    fn unit(&self, p: Pos) -> Unit {
        let l = &self.tab().text.lines[p.0];
        let n = pieces(l);
        if n == 1 {
            return (p.0, 0);
        }
        let k = (p.1 / PIECE).min(n - 1);
        (p.0, if k + 1 < n && cut(l, k + 1) <= p.1 { k + 1 } else { k })
    }

    fn next(&self, u: Unit) -> Option<Unit> {
        let lines = &self.tab().text.lines;
        if u.1 + 1 < pieces(&lines[u.0]) { Some((u.0, u.1 + 1)) } else { (u.0 + 1 < lines.len()).then_some((u.0 + 1, 0)) }
    }

    fn prev(&self, u: Unit) -> Option<Unit> {
        if u.1 > 0 { Some((u.0, u.1 - 1)) } else { u.0.checked_sub(1).map(|l| (l, pieces(&self.tab().text.lines[l]) - 1)) }
    }

    fn up(&self, (mut u, mut off): (Unit, f32), by: f32) -> (Unit, f32) {
        off -= by;
        while off < 0.0 {
            match self.prev(u) {
                Some(p) => (u, off) = (p, off + self.block(p).h),
                None => return (u, 0.0),
            }
        }
        (u, off)
    }

    /// The page moved by so much from there. It ends with the last line.
    fn roll(&self, from: (Unit, f32), by: f32) -> (Unit, f32) {
        let (mut u, mut off) = if by < 0.0 { self.up(from, -by) } else { (from.0, from.1 + by) };
        loop {
            let h = self.block(u).h;
            match self.next(u) {
                Some(n) if off >= h => (u, off) = (n, off - h),
                _ => break,
            }
        }
        let need = self.area().h;
        let (mut y, mut v) = (-off, u);
        loop {
            y += self.block(v).h;
            if y >= need {
                return (u, off);
            }
            match self.next(v) {
                Some(n) => v = n,
                None => return self.up((u, off), need - y),
            }
        }
    }

    /// Where the caret stands on the page: its place in the block, and the block's top when it is in sight.
    fn caret(&self, p: Pos) -> (Unit, (f32, f32, f32), Option<f32>) {
        let u = self.unit(p);
        let l = &self.tab().text.lines[u.0];
        let (from, to) = span(l, u.1);
        let at = self.block(u).caret(units(&l[from..to], p.1 - from));
        let (top, off) = self.tab().top;
        let (mut y, mut v) = (-off, top);
        let need = self.area().h;
        while y < need && v <= u {
            if v == u {
                return (u, at, Some(y));
            }
            y += self.block(v).h;
            match self.next(v) {
                Some(n) => v = n,
                None => break,
            }
        }
        (u, at, None)
    }

    /// Brings the caret into sight.
    fn reveal(&mut self) {
        self.since = Instant::now();
        self.owed = 0.0;
        let need = self.area().h;
        let (u, (x, y, h), top) = self.caret(self.tab().text.at);
        let new = match top {
            Some(t) if t + y < 0.0 => self.roll((u, y), 0.0),
            Some(t) if t + y + h > need => self.roll(self.tab().top, t + y + h - need),
            Some(_) => self.tab().top,
            None if self.prev(self.tab().top.0) == Some(u) => self.roll((u, y), 0.0),
            None => {
                let from = self.up((u, y), need * 0.4);
                self.roll(from, 0.0)
            }
        };
        let w = self.area().w;
        let wraps = self.conf.wrap || pieces(&self.tab().text.lines[u.0]) > 1;
        let t = &mut self.tabs[self.now];
        t.top = new;
        t.left = if wraps { 0.0 } else { t.left.clamp((x - w + 40.0).max(0.0), (x - 20.0).max(0.0)) };
    }

    fn hit(&self, p: Point) -> Pos {
        let a = self.area();
        let x = if self.ui.board.mirrored() { 2.0 * a.center().x - p.x } else { p.x };
        let i = self.seen.partition_point(|s| s.1 <= p.y).saturating_sub(1);
        let Some(&(u, y)) = self.seen.get(i) else { return (0, 0) };
        let l = &self.tab().text.lines[u.0];
        let (from, to) = span(l, u.1);
        let n = self.block(u).at(x - a.x + self.tab().left, p.y - y);
        (u.0, from + byte(&l[from..to], n))
    }

    // ---- keys

    fn edit(&mut self, f: impl FnOnce(&mut Text)) {
        if self.tab().loading {
            return;
        }
        f(self.text());
        self.tabs[self.now].goal = None;
        self.note = None;
        self.reveal();
    }

    fn go(&mut self, to: Pos, choose: bool) {
        self.edit(|t| t.put(to, choose));
    }

    fn vertical(&mut self, by: f32, choose: bool) {
        let at = self.tab().text.at;
        let (mut u, (x, y, h), _) = self.caret(at);
        let x = self.tab().goal.unwrap_or(x);
        let mut y = y + h / 2.0 + by;
        let to = loop {
            let b = self.block(u);
            if y < 0.0 {
                match self.prev(u) {
                    Some(p) => (u, y) = (p, y + self.block(p).h),
                    None => break Some((0, 0)),
                }
            } else if y >= b.h {
                match self.next(u) {
                    Some(n) => (u, y) = (n, y - b.h),
                    None => break Some(self.tab().text.end()),
                }
            } else {
                break None;
            }
        };
        let to = to.unwrap_or_else(|| {
            let l = &self.tab().text.lines[u.0];
            let (from, to) = span(l, u.1);
            (u.0, from + byte(&l[from..to], self.block(u).at(x, y)))
        });
        self.go(to, choose);
        self.tabs[self.now].goal = Some(x);
    }

    /// A letter, or what Ctrl makes of one.
    pub fn typed(&mut self, unit: u16) {
        let c = match (self.half.take(), unit) {
            (_, 0xD800..=0xDBFF) => return self.half = Some(unit),
            (Some(h), _) => char::decode_utf16([h, unit]).next().and_then(std::result::Result::ok),
            _ => char::from_u32(unit.into()),
        };
        let Some(c) = c else { return };
        let ctrl = held(VK_CONTROL);
        // Ctrl+H, Ctrl+I, Ctrl+J and Ctrl+M look like other keys here.
        if self.ask.is_some() || self.menu.is_open() || ctrl && matches!(c, '\u{8}' | '\t' | '\n' | '\r') {
            return;
        }
        match self.typing {
            Typing::Find if c != '\r' && c != '\t' => {
                self.find.what.typed(c);
                self.look(true);
            }
            Typing::With if c != '\r' && c != '\t' => self.find.with.typed(c),
            Typing::GoTo if c.is_ascii_digit() || c == '\u{8}' => self.goto_field.typed(c),
            Typing::Text => self.write_letter(c),
            _ => {}
        }
    }

    fn write_letter(&mut self, c: char) {
        match c {
            '\u{1}' => {
                let end = self.tab().text.end();
                (self.text().from, self.text().at) = ((0, 0), end);
            }
            '\u{3}' => drop(copy(&self.tab().text.chosen())),
            '\u{18}' => {
                if copy(&self.tab().text.chosen()) {
                    self.edit(|t| t.insert(""));
                }
            }
            '\u{16}' => {
                if let Some(s) = paste() {
                    self.edit(|t| t.insert(&s));
                }
            }
            '\u{19}' => self.edit(|t| t.back(true)),
            '\u{1a}' => {
                let again = held(VK_SHIFT);
                self.edit(|t| t.back(again));
            }
            '\u{8}' | '\u{7f}' => self.edit(|t| {
                let (mut a, b) = t.part();
                if a == b {
                    a = if c == '\u{8}' { t.beside(b, false) } else { t.leap(b, false) };
                }
                t.replace(a, b, "", false);
            }),
            // The next line begins where this one does.
            '\r' => self.edit(|t| {
                let (a, _) = t.part();
                let l = &t.lines[a.0][..a.1];
                let new = format!("\n{}", &l[..l.len() - l.trim_start_matches([' ', '\t']).len()]);
                t.insert(&new);
            }),
            '\t' => self.push_in(held(VK_SHIFT)),
            c if !c.is_control() => self.edit(|t| t.insert(c.encode_utf8(&mut [0; 4]))),
            _ => {}
        }
    }

    /// Tab: several lines are pushed in, or out again.
    fn push_in(&mut self, out: bool) {
        self.edit(|t| {
            let (a, b) = t.part();
            if !out && a.0 == b.0 {
                return t.insert("\t");
            }
            let last = if b.0 > a.0 && b.1 == 0 { b.0 - 1 } else { b.0 };
            let new: Vec<String> = t.lines[a.0..=last]
                .iter()
                .map(|l| match out {
                    true => l.strip_prefix('\t').unwrap_or_else(|| &l[l.bytes().take(4).take_while(|c| *c == b' ').count()..]).to_string(),
                    false if l.is_empty() => String::new(),
                    false => format!("\t{l}"),
                })
                .collect();
            let end = (last, t.lines[last].len());
            t.replace((a.0, 0), end, &new.join("\n"), false);
            if a != b {
                t.from = (a.0, 0);
            }
        });
    }

    pub fn key(&mut self, k: VIRTUAL_KEY, alt: bool) {
        let shift = held(VK_SHIFT);
        let ctrl = held(VK_CONTROL) && !held(VK_MENU);
        if let Some((what, alert)) = self.ask.as_mut().filter(|a| a.1.is_open()) {
            let what = *what;
            let n = match k {
                VK_ESCAPE => alert.escape(),
                VK_RETURN => alert.enter(),
                _ => None,
            };
            if let Some(n) = n {
                self.answer(what, n);
            }
            return;
        }
        if self.menu.key(&self.ui, k, &|p| behind(p, &self.recent)) {
            return;
        }
        if alt {
            match k {
                VK_Z => self.pick(Pick::Wrap),
                VK_UP if self.typing == Typing::Text => self.edit(|t| { t.move_lines(false); }),
                VK_DOWN if self.typing == Typing::Text => self.edit(|t| { t.move_lines(true); }),
                _ => {}
            }
            return;
        }
        match k {
            VK_N | VK_T if ctrl => return self.new_tab(),
            VK_O if ctrl => return self.pick(Pick::Open),
            VK_S if ctrl => return self.pick(if shift { Pick::SaveAs } else { Pick::Save }),
            VK_W | VK_F4 if ctrl => return self.shut(self.now),
            VK_TAB if ctrl => {
                let n = self.tabs.len();
                return self.show((self.now + if shift { n - 1 } else { 1 }) % n);
            }
            VK_F if ctrl => return self.pick(Pick::Find),
            VK_H if ctrl => return self.pick(Pick::Replace),
            VK_G if ctrl => return self.pick(Pick::GoTo),
            VK_D if ctrl && self.typing == Typing::Text => return self.pick(Pick::Duplicate),
            VK_OEM_PLUS | VK_ADD if ctrl => return self.pick(Pick::Larger),
            VK_OEM_MINUS | VK_SUBTRACT if ctrl => return self.pick(Pick::Smaller),
            VK_0 | VK_NUMPAD0 if ctrl => return self.set(|c| c.letters = Config::default().letters),
            VK_F3 => return self.step(!shift),
            _ => {}
        }
        if self.typing == Typing::GoTo {
            match k {
                VK_ESCAPE => (self.goto_open, self.typing) = (false, Typing::Text),
                VK_RETURN => {
                    if let Ok(line) = self.goto_field.words().trim().parse::<usize>() {
                        self.edit(|t| t.go_to_line(line));
                    }
                    (self.goto_open, self.typing) = (false, Typing::Text);
                }
                _ => drop(self.goto_field.key(k, ctrl, shift)),
            }
            return;
        }
        if self.typing != Typing::Text {
            match k {
                VK_ESCAPE => self.close_find(),
                VK_RETURN if self.typing == Typing::With => self.replace(false),
                VK_RETURN => self.step(!shift),
                VK_TAB if self.find.replace => self.typing = if self.typing == Typing::Find { Typing::With } else { Typing::Find },
                _ if self.typing == Typing::Find => {
                    self.find.what.key(k, ctrl, shift);
                    self.look(true);
                }
                _ => drop(self.find.with.key(k, ctrl, shift)),
            }
            return;
        }
        let t = &self.tab().text;
        let (a, b) = t.part();
        let at = t.at;
        let line = t.lines[at.0].len();
        let page = self.area().h - self.size() * 3.0;
        let row = (self.size() * 1.5).round();
        match k {
            VK_ESCAPE if self.find.open => self.close_find(),
            VK_ESCAPE if a != b => self.go(at, false),
            VK_LEFT if a != b && !shift && !ctrl => self.go(a, false),
            VK_RIGHT if a != b && !shift && !ctrl => self.go(b, false),
            VK_LEFT | VK_RIGHT => {
                let on = k == VK_RIGHT;
                let to = if ctrl { t.leap(at, on) } else { t.beside(at, on) };
                self.go(to, shift);
            }
            // The page moves, the caret stays.
            VK_UP if ctrl => self.owed -= row * 2.0,
            VK_DOWN if ctrl => self.owed += row * 2.0,
            VK_UP => self.vertical(-row, shift),
            VK_DOWN => self.vertical(row, shift),
            VK_PRIOR => self.vertical(-page, shift),
            VK_NEXT => self.vertical(page, shift),
            VK_HOME if ctrl => self.go((0, 0), shift),
            VK_END if ctrl => self.go(t.end(), shift),
            VK_HOME => {
                let first = line - t.lines[at.0].trim_start().len();
                self.go((at.0, if at.1 == first { 0 } else { first }), shift);
            }
            VK_END => self.go((at.0, line), shift),
            VK_DELETE if shift => self.pick(Pick::Cut),
            VK_INSERT if shift => self.pick(Pick::Paste),
            VK_INSERT if ctrl => self.pick(Pick::Copy),
            VK_DELETE => self.edit(|t| {
                let b = if a != b { b } else if ctrl { t.leap(a, true) } else { t.beside(a, true) };
                t.replace(a, b, "", false);
            }),
            _ => {}
        }
    }

    pub fn wheel(&mut self, by: f32) {
        if self.ask.is_some() || self.menu.wheel(by) {
            return;
        }
        if held(VK_CONTROL) {
            self.pick(if by > 0.0 { Pick::Larger } else { Pick::Smaller });
        } else if held(VK_SHIFT) && !self.conf.wrap {
            let t = &mut self.tabs[self.now];
            t.left = (t.left - by * 90.0).max(0.0);
        } else {
            self.owed -= by * 3.0 * (self.size() * 1.5).round();
        }
    }

    // ---- finding

    /// Finds the words again when they or the text changed. `jump`: goes to the nearest.
    fn look(&mut self, jump: bool) {
        let words = self.find.what.words();
        let t = self.tab();
        let known = (t.n, t.text.version, words);
        if known != self.find.known {
            self.find.hits = t.text.find(&known.2, MANY);
            self.find.known = known;
            let from = self.tab().text.part().0;
            self.find.now = self.find.hits.partition_point(|h| h.0 < from);
            if jump {
                self.to_hit();
            }
        }
    }

    fn to_hit(&mut self) {
        let n = self.find.hits.len();
        if n == 0 {
            return;
        }
        self.find.now %= n;
        let (a, b) = self.find.hits[self.find.now];
        let t = self.text();
        t.put(a, false);
        t.put(b, true);
        self.reveal();
    }

    fn step(&mut self, on: bool) {
        self.look(false);
        let n = self.find.hits.len();
        if n == 0 {
            return;
        }
        let (a, b) = self.tab().text.part();
        self.find.now = if on {
            let i = self.find.hits.partition_point(|h| h.0 < a);
            // The one that is chosen now is behind us.
            if self.find.hits.get(i) == Some(&(a, b)) { i + 1 } else { i }
        } else {
            self.find.hits.partition_point(|h| h.0 < a) + n - 1
        };
        self.to_hit();
    }

    fn replace(&mut self, all: bool) {
        self.look(false);
        let (what, with) = (self.find.what.words(), self.find.with.words());
        if all {
            let n = self.text().replace_all(&what, &with);
            self.reveal();
            self.note = Some(format!("{n} replaced"));
            return;
        }
        let part = self.tab().text.part();
        if self.find.hits.contains(&part) {
            self.edit(|t| t.replace(part.0, part.1, &with, false));
        }
        self.step(true);
    }

    fn close_find(&mut self) {
        (self.find.open, self.typing) = (false, Typing::Text);
    }

    // ---- the menu

    fn pick(&mut self, pick: Pick) {
        match pick {
            Pick::New => self.new_tab(),
            Pick::Open => self.act.push(Do::Open),
            Pick::Recent => {}
            Pick::Lately(i) => self.act.extend(self.recent.get(i).cloned().map(Do::OpenPath)),
            Pick::Forget => keep::clear_recent(),
            Pick::Save => self.save(false),
            Pick::SaveAs => self.act.push(Do::SaveAs(self.tab().n, false)),
            Pick::Find | Pick::Replace => {
                let s = self.tab().text.chosen();
                if !s.is_empty() && !s.contains('\n') || !self.find.open {
                    let s = if s.is_empty() || s.contains('\n') { self.find.what.words() } else { s };
                    self.find.what = Field::new(&s, s.chars().count());
                }
                (self.find.open, self.typing) = (true, Typing::Find);
                self.find.replace = pick == Pick::Replace;
                self.look(false);
            }
            Pick::GoTo => {
                let cur = (self.tab().text.at.0 + 1).to_string();
                let n = cur.len();
                self.goto_field = Field::new(&cur, n);
                (self.goto_open, self.typing) = (true, Typing::GoTo);
            }
            Pick::Duplicate => self.edit(Text::duplicate_lines),
            Pick::Wrap => {
                self.set(|c| c.wrap = !c.wrap);
                self.reveal();
            }
            Pick::Larger => self.set(|c| c.letters = (c.letters + 1).min(40)),
            Pick::Smaller => self.set(|c| c.letters = (c.letters - 1).max(10)),
            Pick::Reveal => {
                if let Some(p) = &self.tab().path {
                    crate::open::reveal(p);
                }
            }
            Pick::Settings => crate::config::open_settings_at("Notepad"),
            Pick::Undo => self.write_letter('\u{1a}'),
            Pick::Redo => self.write_letter('\u{19}'),
            Pick::Cut => self.write_letter('\u{18}'),
            Pick::Copy => self.write_letter('\u{3}'),
            Pick::Paste => self.write_letter('\u{16}'),
            Pick::All => self.write_letter('\u{1}'),
            Pick::Code(i) => {
                let t = self.text();
                if t.code != keep::codes()[i] {
                    t.code = keep::codes()[i];
                    t.unsaved();
                }
            }
            Pick::End(i) => {
                let t = self.text();
                if t.end != keep::ENDS[i] {
                    t.end = keep::ENDS[i];
                    t.unsaved();
                }
            }
        }
    }

    fn main_menu(&mut self, from: Rect) {
        let filed = self.tab().path.is_some();
        self.recent = keep::recent();
        let has_recent = !self.recent.is_empty();
        let rows = List::new([act(Icon::Add, "New", Pick::New), act(Icon::Folder, "Open", Pick::Open), act(Icon::Clipboard, "Save", Pick::Save)])
            .and([
                act(Icon::Recent, "Recent", Pick::Recent).on(has_recent).more(),
                act(Icon::Pen, "Save as\u{2026}", Pick::SaveAs).keys("Ctrl+Shift+S"),
                act(Icon::Reveal, "Show in Files", Pick::Reveal).on(filed),
            ])
            .and([
                act(Icon::Search, "Find", Pick::Find).keys("Ctrl+F"),
                act(Icon::Refresh, "Replace", Pick::Replace).keys("Ctrl+H"),
                act(Icon::Right, "Go to line\u{2026}", Pick::GoTo).keys("Ctrl+G"),
                act(Icon::Add, "Duplicate line", Pick::Duplicate).keys("Ctrl+D"),
            ])
            .and([
                Act { checked: self.conf.wrap, ..act(Icon::List, "Wrap long lines", Pick::Wrap).keys("Alt+Z") },
                act(Icon::Letters, "Larger letters", Pick::Larger).keys("Ctrl++"),
                act(Icon::Min, "Smaller letters", Pick::Smaller).keys("Ctrl+-"),
            ])
            .and([act(Icon::Gear, "Settings", Pick::Settings)]);
        self.menu.open(&self.ui, from, rows, 234.0);
    }

    fn text_menu(&mut self, at: Point) {
        let some = self.tab().text.at != self.tab().text.from;
        let rows = List::new([act(Icon::Scissors, "Cut", Pick::Cut).on(some), act(Icon::Clipboard, "Copy", Pick::Copy).on(some), act(Icon::Pen, "Paste", Pick::Paste)])
            .and([act(Icon::Undo, "Undo", Pick::Undo).keys("Ctrl+Z"), act(Icon::Redo, "Redo", Pick::Redo).keys("Ctrl+Y")])
            .and([act(Icon::Marquee, "Select all", Pick::All).keys("Ctrl+A"), act(Icon::Add, "Duplicate line", Pick::Duplicate).keys("Ctrl+D"), act(Icon::Search, "Find", Pick::Find).keys("Ctrl+F")]);
        self.menu.ask(&self.ui, at, rows, 234.0);
    }

    fn kind_menu(&mut self, from: Rect) {
        let t = &self.tab().text;
        let codes: Vec<_> = keep::codes().into_iter().enumerate().map(|(i, c)| choice(c.name(), c == t.code, Pick::Code(i))).collect();
        let ends = ["Windows lines (CRLF)", "Unix lines (LF)", "Old Mac lines (CR)"];
        let ends: Vec<_> = ends.into_iter().enumerate().map(|(i, name)| choice(name, t.end == keep::ENDS[i], Pick::End(i))).collect();
        let rows = List::default().and(codes).and(ends);
        self.menu.open(&self.ui, from, rows, 234.0);
    }

    pub fn left(&mut self) {
        self.close_menu();
        self.focused = false;
    }

    pub fn close_menu(&mut self) {
        self.menu.close();
    }

    /// The middle button closes a tab.
    pub fn middle(&mut self) {
        let Some(p) = self.ui.pointer.at else { return };
        if let Some(i) = self.strip.at.iter().position(|r| inside(*r, p)) {
            self.shut(i);
        }
    }

    /// The window is moved here.
    pub fn handle(&self, x: f32, y: f32) -> bool {
        let b = self.ui.board.bounds();
        let end = self.strip.end().unwrap_or(0.0);
        !self.menu.is_open() && self.ask.is_none() && y < TOP - 10.0 && x < b.w - 250.0 && (y < 10.0 || x > end)
    }

    /// The pointer is over words.
    pub fn on_text(&self, p: Point) -> bool {
        !self.menu.is_open() && self.text_at(p)
    }

    fn text_at(&self, p: Point) -> bool {
        let b = self.ui.board.bounds();
        self.ask.is_none() && p.y > TOP - 8.0 && p.x < b.right() - 18.0 && !inside(self.pill, p) && !(self.find.open && inside(self.find.last, p))
    }

    // ---- drawing

    pub fn frame(&mut self, dt: f32) -> Result<(bool, Vec<Do>)> {
        self.ui.mirror(ui::say::from_the_right());
        self.ui.advance(dt);
        self.frame += 1;
        self.menu.step(&mut self.ui, &|p| behind(p, &self.recent));
        self.ui.begin();
        let whole = self.ui.board.bounds();
        self.ui.paint.plate(whole, 0.0, self.ui.ink.page);
        // A right click beside the open menu asks for another one there.
        let menu = self.menu.is_open() && !(self.ui.pointer.menu && self.ui.pointer.at.is_some_and(|p| !self.menu.covers(p)));
        let over = menu || self.ask.as_ref().is_some_and(|a| a.1.is_open());
        self.ui.covered.set(over.then_some(whole));
        if !over {
            self.mouse();
        }
        self.words();
        self.header();
        self.below();
        self.draw_goto();
        self.draw_find();
        self.ui.covered.set(None);
        self.draw_menu();
        self.draw_ask();
        self.ui.show_hint();
        Ok((self.ui.end()?, std::mem::take(&mut self.act)))
    }

    fn mouse(&mut self) {
        let p = self.ui.pointer;
        let Some(at) = p.at else { return };
        if p.menu && self.text_at(at) {
            let to = self.hit(at);
            let (a, b) = self.tab().text.part();
            if to < a || to > b || a == b {
                self.text().put(to, false);
            }
            self.typing = Typing::Text;
            return self.text_menu(at);
        }
        if p.pressed && self.on_text(at) {
            self.note = None;
            self.typing = Typing::Text;
            let to = self.hit(at);
            let times = self.press.filter(|(t, q, _)| t.elapsed().as_secs_f32() < TWICE.0 && (q.x - at.x).abs() < TWICE.1 && (q.y - at.y).abs() < TWICE.1).map_or(1, |q| q.2 % 3 + 1);
            self.press = Some((Instant::now(), at, times));
            let from = if times == 1 && held(VK_SHIFT) { self.tab().text.from } else { to };
            let (a, b) = self.taken(from, times);
            self.hand = Some((a, b, times));
            self.pull(to);
        } else if p.down && self.hand.is_some() {
            // Beyond the edge the page comes along.
            let r = self.area();
            let past = if at.y < r.y { at.y - r.y } else { (at.y - r.bottom()).max(0.0) };
            if past != 0.0 {
                self.owed = past * 0.4;
                self.ui.go_on(true);
            }
            let to = self.hit(at);
            if to != self.tab().text.at || past != 0.0 {
                self.pull(to);
            }
        }
        if !p.down {
            self.hand = None;
        }
    }

    /// The word or the line at a point, for two presses and three.
    fn taken(&self, p: Pos, times: u8) -> (Pos, Pos) {
        let t = &self.tab().text;
        match times {
            1 => (p, p),
            2 => t.word(p),
            _ => ((p.0, 0), if p.0 + 1 < t.lines.len() { (p.0 + 1, 0) } else { (p.0, t.lines[p.0].len()) }),
        }
    }

    fn pull(&mut self, to: Pos) {
        let Some((a, b, times)) = self.hand else { return };
        let (x, y) = self.taken(to, times);
        let t = self.text();
        let (from, at) = if x < a { (b, x) } else { (a, y.max(b)) };
        t.put(from, false);
        t.put(at, true);
        self.tabs[self.now].goal = None;
        self.since = Instant::now();
    }

    fn words(&mut self) {
        let a = self.area();
        if self.find.open {
            self.look(false);
        }
        // What the page still has to go, more of it at first.
        if self.owed != 0.0 {
            let step = if self.owed.abs() < 0.6 || self.ui.still { self.owed } else { self.owed * (1.0 - (-self.ui.dt() * 20.0).exp()) };
            let old = self.tab().top;
            let new = self.roll(old, step);
            self.owed = if new == old { 0.0 } else { self.owed - step };
            self.tabs[self.now].top = new;
            self.ui.go_on(self.owed != 0.0);
        } else {
            let top = self.tab().top;
            let line = top.0.0.min(self.tab().text.lines.len() - 1);
            let piece = top.0.1.min(pieces(&self.tab().text.lines[line]) - 1);
            let new = self.roll(((line, piece), top.1), 0.0);
            self.tabs[self.now].top = new;
        }
        let b = self.ui.board.bounds();
        let (mut u, off) = self.tab().top;
        let mut y = a.y - off;
        // Under the row of tabs it goes on, and fades.
        while y > 0.0 {
            match self.prev(u) {
                Some(p) => (u, y) = (p, y - self.block(p).h),
                None => break,
            }
        }
        let t = self.tab();
        let left = if self.conf.wrap { 0.0 } else { t.left };
        let (from, to) = t.text.part();
        let caret = self.unit(t.text.at);
        let ui = &self.ui;
        let s = ui.board.scale;
        let lit = self.focused && self.typing == Typing::Text;
        let mut seen = Vec::new();
        // What is written is the user's, and runs as it does everywhere.
        ui.paint.clipped(Rect::new(0.0, 0.0, b.w, b.h), || ui.paint.upright(a, || {
            loop {
                let block = self.block(u);
                let l = &t.text.lines[u.0];
                let (start, end) = span(l, u.1);
                let piece = &l[start..end];
                let whole = pieces(l) > 1;
                let at = point(a.x - if whole { 0.0 } else { left }, (y * s).round() / s);
                // Both ends of a stretch within this piece, in UTF-16.
                let within = |x: Pos, z: Pos| {
                    if z <= (u.0, start) || x > (u.0, end) {
                        return None;
                    }
                    let p = if x.0 < u.0 { 0 } else { units(piece, x.1.max(start) - start) };
                    let q = if z.0 > u.0 { units(piece, piece.len()) } else { units(piece, z.1.min(end) - start) };
                    Some((p, q))
                };
                if self.find.open {
                    let first = self.find.hits.partition_point(|h| h.1 <= (u.0, start));
                    for h in self.find.hits[first..].iter().take_while(|h| h.0 < (u.0, end)) {
                        for m in within(h.0, h.1).into_iter().flat_map(|(p, q)| block.marks(p, q)) {
                            ui.paint.plate(m.shifted(at.x, at.y).grown(1.0), 5.0, faded(ui.ink.yellow, 0.32));
                        }
                    }
                }
                if from < to && let Some((p, q)) = within(from, to) {
                    let ink = faded(ui.ink.accent, if self.focused { 0.36 } else { 0.2 });
                    if q > p {
                        for m in block.marks(p, q) {
                            ui.paint.plate(m.shifted(at.x, at.y), 3.0, ink);
                        }
                    }
                    // The end of the line is chosen too.
                    if to.0 > u.0 && end == l.len() {
                        let (x, y, h) = block.caret(units(piece, piece.len()));
                        ui.paint.plate(Rect::new(at.x + x, at.y + y, 6.0, h), 3.0, ink);
                    }
                }
                ui.paint.block_at(at, &block, ui.ink.text);
                if u == caret && lit && crate::blink::lit(self.since, ui.still) {
                    let (x, y, h) = block.caret(units(piece, t.text.at.1 - start));
                    ui.paint.plate(Rect::new(at.x + x - 1.0, at.y + y + h * 0.1, 2.0, h * 0.8), 1.0, ui.ink.accent);
                }
                seen.push((u, y));
                y += block.h;
                match self.next(u) {
                    Some(n) if y < b.h => u = n,
                    _ => break,
                }
            }
        }));
        if t.loading {
            let wait = ui::controls::wait_seen(ui, id("note-wait"));
            if wait > 0.01 {
                for i in 0..6 {
                    let w = (a.w * [0.58, 0.72, 0.44, 0.68, 0.36, 0.52][i]).min(520.0);
                    ui.paint.plate(Rect::new(a.x + 28.0, a.y + 24.0 + i as f32 * 26.0, w, 10.0), 5.0, faded(ui.ink.fill, wait));
                }
            }
        }
        self.seen = seen;
        self.scroll_bar(a);
    }

    fn scroll_bar(&mut self, a: Rect) {
        let b = self.ui.board.bounds();
        let mut grab = self.bar;
        let lines = &self.tab().text.lines;
        let n = lines.len() as f32;
        let part = |u: Unit, off: f32| u.0 as f32 + (u.1 as f32 + off / self.block(u).h.max(1.0)) / pieces(&lines[u.0]) as f32;
        let top = self.tab().top;
        let first = part(top.0, top.1);
        let Some(last) = self.seen.iter().rfind(|s| s.1 < a.bottom()).map(|s| part(s.0, (a.bottom() - s.1).min(self.block(s.0).h))) else { return };
        let shown = ((last - first) / n).clamp(0.0, 1.0);
        if shown > 0.995 {
            return self.bar = None;
        }
        let h = (a.h * shown).max(36.0);
        let track = a.h - h;
        let most = (n - (last - first)).max(0.001);
        let r = Rect::new(b.right() - 14.0, a.y + track * (first / most).min(1.0), 14.0, h);
        let t = self.ui.touch(id("note-bar"), Rect::new(r.x, a.y, r.w, a.h));
        let p = self.ui.pointer;
        if let (true, Some(at)) = (t.held, p.at) {
            if p.pressed {
                grab = Some(if inside(r, at) { at.y - r.y } else { h / 2.0 });
            }
            if let Some(grab) = grab {
                let to = ((at.y - grab - a.y) / track.max(1.0)).clamp(0.0, 1.0) * most;
                let line = (to as usize).min(lines.len() - 1);
                let k = pieces(&lines[line]);
                let in_line = to.fract() * k as f32;
                let unit = (line, (in_line as usize).min(k - 1));
                let new = self.roll((unit, in_line.fract() * self.block(unit).h), 0.0);
                self.owed = 0.0;
                if new != top {
                    self.tabs[self.now].top = new;
                    self.ui.go_on(true);
                }
            }
        } else {
            grab = None;
        }
        self.bar = grab;
        let w = 4.0 + 3.0 * t.wash;
        let ink = faded(self.ui.ink.text, 0.22 + 0.2 * t.wash);
        self.ui.paint.plate(Rect::new(r.right() - 4.0 - w, r.y, w, r.h), w / 2.0, ink);
    }

    fn header(&mut self) {
        let b = self.ui.board.bounds();
        let top = self.tab().top;
        let off = self.ui.length(ui::id("note-edge"), 0, if top.0 == (0, 0) { top.1.min(72.0) } else { 72.0 }, 0.18, 1.0);
        ui::edge::above(&self.ui, Rect::new(0.0, 0.0, b.w, TOP + 30.0), TOP - 20.0, off);
        let win = Rect::new(b.right() - 14.0 - 126.0, 9.0, 126.0, 40.0);
        let icons = [Icon::Min, if self.maximized { Icon::Restore } else { Icon::Max }, Icon::Close];
        match bar(&self.ui, "window", win, &icons) {
            Some(Icon::Min) => self.act.push(Do::Min),
            Some(Icon::Close) => self.act.push(Do::Close),
            Some(_) => self.act.push(Do::Max),
            None => {}
        }
        let dots = Rect::around(point(win.x - 30.0, 29.0), 40.0, 40.0);
        let t = orb(&self.ui, "note-dots", dots.center(), 40.0, Icon::Dots);
        self.ui.hint(&t, "Menu", dots);
        if t.clicked {
            self.main_menu(dots);
        }
        let find = self.glass();
        let t = orb(&self.ui, "note-find", find.center(), 40.0, Icon::Search);
        if !self.find.open {
            self.ui.hint(&t, "Find and replace", find);
        }
        if t.clicked {
            if self.find.open { self.close_find() } else { self.pick(Pick::Find) }
        }
        let tabs: Vec<tabs::Look> = self
            .tabs
            .iter()
            .map(|t| tabs::Look { n: t.n, icon: Icon::List, name: t.name(), full: t.path.as_deref().unwrap_or("Not saved yet"), dot: t.wants(), aimed: false })
            .collect();
        match self.strip.draw(&self.ui, Rect::new(14.0, 11.0, find.x - 24.0, 36.0), &tabs, self.now) {
            Some(tabs::Act::Shut(i)) => self.shut(i),
            Some(tabs::Act::Show(i)) if i != self.now => self.show(i),
            Some(tabs::Act::Add) => self.new_tab(),
            Some(tabs::Act::Move(from, to)) => {
                let front = self.tab().n;
                let tab = self.tabs.remove(from);
                self.tabs.insert(to, tab);
                self.now = self.tabs.iter().position(|t| t.n == front).unwrap_or(0);
            }
            _ => {}
        }
    }

    /// The button that finds.
    fn glass(&self) -> Rect {
        Rect::around(point(self.ui.board.bounds().right() - 14.0 - 126.0 - 78.0, 29.0), 40.0, 40.0)
    }

    fn below(&mut self) {
        let b = self.ui.board.bounds();
        let t = &self.tab().text;
        let words = self.note.clone().unwrap_or_else(|| {
            let at = t.lines[t.at.0][..t.at.1].chars().count() + 1;
            let (lines, letters, words_n) = t.selection_counts();
            let place = if lines == 0 {
                format!("Line {}, column {at}", t.at.0 + 1)
            } else {
                let ch = if letters == 1 { "char" } else { "chars" };
                let wd = if words_n == 1 { "word" } else { "words" };
                if lines == 1 {
                    format!("{letters} {ch}, {words_n} {wd} selected")
                } else {
                    format!("{lines} lines \u{b7} {letters} {ch}, {words_n} {wd} selected")
                }
            };
            let end = match t.end { "\n" => "LF", "\r" => "CR", _ => "CRLF" };
            format!("{place}  \u{b7}  {}  \u{b7}  {end}", t.code.name())
        });
        let w = self.ui.spring(id("note-pill"), 0, self.ui.paint.width(&words, 13.0, Weight::Medium) + 30.0, 0.3, 0.85);
        let r = Rect::new(b.right() - 20.0 - w, b.bottom() - 44.0, w, 30.0);
        self.pill = r;
        let touch = self.ui.touch(id("note-pill"), r);
        let says = words.clone();
        if !self.ui.turns(id("note-pill"), r, touch.clicked, Some(Pane::new(r, r.h / 2.0, self.ui.tone()).look), move |ui, r| ui.paint.text(r, &says, 13.0, Weight::Medium, Side::Middle, ui.ink.text)) {
            let light = self.ui.light(id("note-pill").with("light"), r);
            let r = self.ui.give(id("note-pill"), &touch, r);
            let _ = self.ui.board.pane(&Pane { light, ..Pane::new(r, r.h / 2.0, self.ui.tone()) });
            self.ui.paint.plate(r, r.h / 2.0, faded(self.ui.ink.hover, touch.wash));
            self.ui.paint.text(r, &words, 13.0, Weight::Medium, Side::Middle, self.ui.ink.text);
        }
        if touch.clicked && self.note.take().is_none() {
            self.kind_menu(r);
        }
    }

    fn draw_goto(&mut self) {
        let key = id("note-goto");
        let open = self.goto_open;
        let ui = &self.ui;
        let from = self.pill;
        let w = 260.0;
        let full = Rect::new(from.right() - w, (from.y - 54.0).max(TOP), w, 46.0);
        let Some(s) = ui::sheet::sheet(ui, key, from, full, 23.0, open, None) else { return };
        let mut go = false;
        let total = self.tab().text.lines.len();
        s.show(ui, |full| {
            let field_r = Rect::new(full.x + 18.0, full.y, full.w - 92.0, full.h);
            self.goto_field.mouse(ui, full, field_r, 15.0, Side::Left);
            self.goto_field.draw(ui, field_r, 15.0, Side::Left, &format!("Line 1\u{2013}{total}"));
            if button(ui, key.with("go"), Rect::new(full.right() - 66.0, full.y + 8.0, 56.0, 30.0), "Go", true) {
                go = true;
            }
        });
        let away = open && ui.pointer.pressed && !ui.over(full) && !ui.over(from);
        if go {
            if let Ok(line) = self.goto_field.words().trim().parse::<usize>() {
                self.edit(|t| t.go_to_line(line));
            }
            (self.goto_open, self.typing) = (false, Typing::Text);
        } else if away {
            (self.goto_open, self.typing) = (false, Typing::Text);
        }
    }

    /// Grows out of its button and goes back into it.
    fn draw_find(&mut self) {
        let key = id("note-find-bar");
        let ui = &self.ui;
        let open = self.find.open;
        let k = ui.spring_from(key, 0, 0.0, if open { 1.0 } else { 0.0 }, if open { 0.34 } else { 0.22 }, if open { 0.8 } else { 1.0 });
        let more = ui.spring(key, 1, if self.find.replace { 1.0 } else { 0.0 }, 0.3, 0.86);
        if !open && k < 0.02 {
            return;
        }
        let b = ui.board.bounds();
        let from = self.glass();
        let w = 420.0_f32.min(b.w - 40.0);
        let full = Rect::new(b.right() - 20.0 - w, TOP + 2.0, w, 48.0 + 44.0 * more);
        let mix = |a: f32, b: f32| a + (b - a) * k;
        let (l, t) = (mix(from.x, full.x), mix(from.y, full.y));
        let r = Rect::new(l, t, mix(from.right(), full.right()) - l, mix(from.bottom(), full.bottom()) - t);
        self.find.last = full;
        let seen = (k * 1.6).clamp(0.0, 1.0);
        let round = 24.0_f32.min(r.shorter() / 2.0);
        let _ = ui.board.pane(&Pane { opacity: seen, ..Pane::new(r, round, ui.tone()) });
        let (typing, n, now) = (self.typing, self.find.hits.len(), self.find.now);
        let (mut act, mut to) = (None, None);
        let find = &mut self.find;
        ui.paint.rounded(r, round, seen, || {
            let dab = |name: &str, icon: Icon, x: f32, say: &str| {
                let c = Rect::around(point(x, full.y + 24.0), 34.0, 34.0);
                let t = if open { ui.touch(id(name), c) } else { Default::default() };
                ui.hint(&t, say, c);
                ui::controls::knob(ui, id(name), &t, c, (icon, if icon == Icon::Close { 11.0 } else { 16.0 }), ui::ink::white(0.0), 1.0);
                t.clicked
            };
            if dab("find-shut", Icon::Close, full.right() - 26.0, "Close") {
                act = Some(0);
            }
            if dab("find-next", Icon::Right, full.right() - 62.0, "Next (F3)") {
                act = Some(1);
            }
            if dab("find-back", Icon::Left, full.right() - 98.0, "Previous (Shift+F3)") {
                act = Some(2);
            }
            if dab("find-more", Icon::Refresh, full.x + 26.0, "Replace (Ctrl+H)") {
                act = Some(3);
            }
            let words = find.what.words();
            let count = match n {
                _ if words.is_empty() => String::new(),
                0 => "None".into(),
                MANY => format!("{MANY}+"),
                n => format!("{} of {n}", now % n + 1),
            };
            ui.paint.text(Rect::new(full.right() - 214.0, full.y, 92.0, 48.0), &count, 13.0, Weight::Medium, Side::Right, if n == 0 { ui.ink.red } else { ui.ink.second });
            let field = Rect::new(full.x + 50.0, full.y, full.w - 50.0 - 200.0, 48.0);
            let mut one = |f: &mut Field, r: Rect, me: Typing, none: &str| {
                f.mouse(ui, r, r, 15.0, Side::Left);
                if ui.pointer.pressed && ui.over(r) {
                    to = Some(me);
                }
                if typing == me {
                    f.draw(ui, r, 15.0, Side::Left, none);
                } else {
                    let w = f.words();
                    ui.paint.text(r, if w.is_empty() { none } else { &w }, 15.0, Weight::Medium, Side::Left, if w.is_empty() { ui.ink.second } else { ui.ink.text });
                }
            };
            one(&mut find.what, field, Typing::Find, "Find");
            if more > 0.02 {
                let y = full.y + 44.0;
                ui.paint.hairline(full.x + 50.0, full.right() - 20.0, y + 1.0, faded(ui.ink.line, more));
                one(&mut find.with, Rect::new(field.x, y, full.w - 50.0 - 180.0, 44.0), Typing::With, "Replace with");
                if button(ui, id("find-one"), Rect::new(full.right() - 168.0, y + 7.0, 90.0, 30.0), "Replace", false) {
                    act = Some(4);
                }
                if button(ui, id("find-all"), Rect::new(full.right() - 72.0, y + 7.0, 56.0, 30.0), "All", false) {
                    act = Some(5);
                }
            }
        });
        if let Some(to) = to.filter(|_| open) {
            self.typing = to;
        }
        match act {
            Some(0) => self.close_find(),
            Some(1) => self.step(true),
            Some(2) => self.step(false),
            Some(3) => {
                self.find.replace = !self.find.replace;
                self.typing = Typing::Find;
            }
            Some(n) => self.replace(n == 5),
            None => {}
        }
        self.ui.go_on(act.is_some());
    }

    fn draw_menu(&mut self) {
        let Some(pick) = self.menu.draw(&self.ui, &|p| behind(p, &self.recent)) else { return };
        // Letters grow and shrink a step at a time, with the menu open.
        if !matches!(pick, Pick::Larger | Pick::Smaller) {
            self.menu.close();
        }
        self.pick(pick);
        self.ui.go_on(true);
    }

    fn answer(&mut self, what: Asks, n: usize) {
        match (what, n) {
            (Asks::Shut, 0) => self.save(true),
            (Asks::Shut, 1) => self.drop_tab(self.now),
            (Asks::Over(shut), 0) => self.write(shut),
            (Asks::Over(_), 1) => {
                let t = self.tab();
                self.act.push(Do::SaveAs(t.n, false));
            }
            _ => {}
        }
    }

    fn draw_ask(&mut self) {
        let Some((what, alert)) = &mut self.ask else { return };
        let (what, mut done) = (*what, false);
        let n = alert.draw(&self.ui, &mut done);
        if done {
            self.ask = None;
        }
        if let Some(n) = n {
            self.answer(what, n);
        }
    }
}

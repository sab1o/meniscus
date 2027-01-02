//! Words being typed: the one text box of everything here. It does what every text box does, with
//! the keys and with the mouse.

use std::cell::Cell;
use std::time::Instant;
use ui::ink::faded;
use ui::{Id, Point, Rect, Side, Ui, Weight};
use windows::Win32::UI::Input::KeyboardAndMouse::*;

/// How soon a press after another one, and how near, counts with it.
const TWICE: (f32, f32) = (0.45, 5.0);
const LONGEST: usize = 2000;

/// A search field with less room for words than this shows none.
pub const NARROW: f32 = 30.0;

/// How much is to be seen of the words in a search field that is opening or closing.
pub fn room(words: Rect) -> f32 {
    ((words.w - NARROW) / 60.0).clamp(0.0, 1.0)
}

#[derive(Default)]
pub struct Field {
    /// Shown as dots, and not to be copied.
    pub secret: bool,
    text: Vec<char>,
    at: usize,
    /// Where the chosen part begins, or ends: the caret is its other end.
    from: usize,
    /// What it was before each change, and what was taken back.
    past: Vec<(Vec<char>, usize)>,
    next: Vec<(Vec<char>, usize)>,
    /// Letters typed in a row are one change.
    run: bool,
    /// Since when the caret stands where it does.
    since: Cell<Option<Instant>>,
    /// How far long words are pushed to the left.
    left: Cell<f32>,
    held: bool,
    /// The last press, and how many there were in a row.
    press: Option<(Instant, Point, u8)>,
}

fn word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

pub fn held(k: VIRTUAL_KEY) -> bool {
    // SAFETY: reads the keyboard's state as of this message.
    unsafe { GetKeyState(k.0.into()) < 0 }
}

/// Whether Ctrl is held for a shortcut. AltGr is told as Ctrl and Alt: it makes letters, and is no Ctrl.
pub fn ctrl() -> bool {
    held(VK_CONTROL) && !held(VK_MENU)
}

/// The letter a WM_CHAR brings. Emoji and rare letters come as two halves; `high` keeps the first.
pub fn character(high: &mut Option<u16>, unit: u16) -> Option<char> {
    let first = high.take();
    match unit {
        0xd800..=0xdbff => {
            *high = Some(unit);
            None
        }
        0xdc00..=0xdfff => char::decode_utf16([first?, unit]).next()?.ok(),
        _ => char::from_u32(unit.into()),
    }
}

/// [`character`] for the windows of this thread: one of them has the keyboard at a time.
pub fn letter(unit: usize) -> Option<char> {
    thread_local!(static HIGH: std::cell::Cell<Option<u16>> = const { std::cell::Cell::new(None) });
    let mut high = HIGH.take();
    let c = character(&mut high, unit as u16);
    HIGH.set(high);
    c
}

#[test]
fn a_pair_of_units_makes_one_letter() {
    let mut high = None;
    let letters: String = "é@字😀".encode_utf16().filter_map(|u| character(&mut high, u)).collect();
    assert_eq!(letters, "é@字😀");
    assert_eq!(character(&mut high, 0xd83d), None);
    assert_eq!(character(&mut high, 65), Some('A'));
    assert_eq!(character(&mut high, 0xde00), None);
    let letters: String = "a😀字".encode_utf16().filter_map(|u| letter(u.into())).collect();
    assert_eq!(letters, "a😀字");
}

impl Field {
    /// How it looks, to go on being drawn once it is not typed in any more.
    pub fn ghost(&self) -> Self {
        Self { secret: self.secret, text: self.text.clone(), at: self.at, from: self.from, left: self.left.clone(), ..Self::default() }
    }

    /// The first `chosen` letters of it are chosen.
    pub fn new(s: &str, chosen: usize) -> Self {
        let text: Vec<char> = s.chars().collect();
        Self { at: chosen.min(text.len()), text, ..Self::default() }
    }

    pub fn words(&self) -> String {
        self.text.iter().collect()
    }

    /// Something is chosen, or the caret stands in the middle: keys that move are meant for it.
    pub fn busy(&self) -> bool {
        self.at != self.from || self.at < self.text.len()
    }

    /// Other words altogether, the caret after them.
    pub fn say(&mut self, s: &str) {
        self.before(false);
        self.text = s.chars().collect();
        self.put(self.text.len(), false);
    }

    fn part(&self) -> (usize, usize) {
        (self.at.min(self.from), self.at.max(self.from))
    }

    fn put(&mut self, at: usize, on: bool) {
        self.at = at.min(self.text.len());
        if !on {
            self.from = self.at;
        }
        self.since.set(Some(Instant::now()));
    }

    /// A change comes. `letter`: one more of a row.
    fn before(&mut self, letter: bool) {
        if !(letter && self.run) {
            self.past.push((self.text.clone(), self.at));
            if self.past.len() > 100 {
                self.past.remove(0);
            }
        }
        self.next.clear();
        self.run = letter;
    }

    fn cut(&mut self) {
        let (a, b) = self.part();
        self.text.drain(a..b);
        self.put(a, false);
    }

    fn insert(&mut self, s: &str) {
        let new: Vec<char> = s.lines().next().unwrap_or_default().chars().filter(|c| !c.is_control()).take(LONGEST).collect();
        if new.is_empty() {
            return;
        }
        self.before(false);
        self.cut();
        let n = new.len();
        self.text.splice(self.at..self.at, new);
        self.put(self.at + n, false);
    }

    /// Where the word before or after the caret begins.
    fn leap(&self, on: bool) -> usize {
        let t = &self.text;
        let mut i = self.at;
        if on {
            while i < t.len() && word(t[i]) {
                i += 1;
            }
            while i < t.len() && !word(t[i]) {
                i += 1;
            }
        } else {
            while i > 0 && !word(t[i - 1]) {
                i -= 1;
            }
            while i > 0 && word(t[i - 1]) {
                i -= 1;
            }
        }
        i
    }

    fn back(&mut self, again: bool) {
        let (from, to) = if again { (&mut self.next, &mut self.past) } else { (&mut self.past, &mut self.next) };
        if let Some((text, at)) = from.pop() {
            to.push((std::mem::replace(&mut self.text, text), self.at));
            self.run = false;
            self.put(at, false);
        }
    }

    fn copy(&self) -> bool {
        let (a, b) = self.part();
        // SAFETY: a plain query; the clipboard wants a window that owns what is put there.
        !self.secret && a < b && start::sources::copy_text(unsafe { GetActiveWindow() }, &self.text[a..b].iter().collect::<String>())
    }

    /// Takes the caret's side: what lies from there to it goes.
    fn erase(&mut self, to: usize) {
        if self.at == self.from {
            self.from = to;
        }
        if self.at != self.from {
            self.before(false);
            self.cut();
        }
    }

    /// A letter, or what Ctrl makes of one: WM_CHAR brings Ctrl+A as 1, Ctrl+C as 3.
    pub fn typed(&mut self, c: char) {
        match c {
            '\u{1}' => (self.from, self.at) = (0, self.text.len()),
            '\u{3}' => drop(self.copy()),
            '\u{16}' => {
                if let Some(s) = start::sources::clipboard_text(Default::default()) {
                    self.insert(&s);
                }
            }
            '\u{18}' => {
                if self.copy() {
                    self.erase(self.at);
                }
            }
            '\u{19}' => self.back(true),
            '\u{1a}' => self.back(held(VK_SHIFT)),
            '\u{8}' => self.erase(self.at.saturating_sub(1)),
            '\u{7f}' => self.erase(self.leap(false)),
            c if !c.is_control() && self.text.len() < LONGEST => {
                self.before(self.at == self.from && !c.is_whitespace());
                self.cut();
                self.text.insert(self.at, c);
                self.put(self.at + 1, false);
            }
            _ => {}
        }
    }

    /// A key that is no letter. Whether it was one for a text box.
    pub fn key(&mut self, k: VIRTUAL_KEY, ctrl: bool, shift: bool) -> bool {
        let (a, b) = self.part();
        let k = match k {
            VK_LEFT if ui::say::from_the_right() && self.from_the_right() => VK_RIGHT,
            VK_RIGHT if ui::say::from_the_right() && self.from_the_right() => VK_LEFT,
            k => k,
        };
        match k {
            VK_LEFT if a < b && !shift && !ctrl => self.put(a, false),
            VK_RIGHT if a < b && !shift && !ctrl => self.put(b, false),
            VK_LEFT => self.put(if ctrl { self.leap(false) } else { self.at.saturating_sub(1) }, shift),
            VK_RIGHT => self.put(if ctrl { self.leap(true) } else { self.at + 1 }, shift),
            VK_HOME => self.put(0, shift),
            VK_END => self.put(self.text.len(), shift),
            VK_DELETE if shift => self.typed('\u{18}'),
            VK_DELETE => self.erase(if ctrl { self.leap(true) } else { (self.at + 1).min(self.text.len()) }),
            VK_INSERT if shift => self.typed('\u{16}'),
            VK_INSERT if ctrl => self.typed('\u{3}'),
            _ => return false,
        }
        self.run = false;
        true
    }

    /// The first `n` letters as they stand there.
    fn shown(&self, n: usize) -> String {
        let n = n.min(self.text.len());
        if self.secret { "\u{2022}".repeat(n) } else { self.text[..n].iter().collect() }
    }

    fn wide(&self, ui: &Ui, n: usize, size: f32) -> f32 {
        ui.paint.own_width(&self.shown(n), size, Weight::Medium)
    }

    /// Where its first letter stands. The caret stays in sight.
    fn left(&self, ui: &Ui, r: Rect, size: f32, side: Side) -> f32 {
        let wide = self.wide(ui, self.text.len(), size);
        if side == Side::Middle && wide <= r.w {
            return r.x + (r.w - wide) / 2.0;
        }
        let at = self.wide(ui, self.at, size);
        let most = (wide - r.w + 4.0).max(0.0);
        let left = self.left.get().clamp((at - r.w + 4.0).max(0.0), at).min(most);
        self.left.set(left);
        r.x - left
    }

    /// What the mouse does to it: a press sets the caret, pulling chooses, two presses choose a
    /// word and three all of it. `area`: where a press counts. Before `draw`.
    pub fn mouse(&mut self, ui: &Ui, area: Rect, r: Rect, size: f32, side: Side) {
        let Some(p) = ui.pointer.at.filter(|_| ui.pointer.down || ui.pointer.pressed) else {
            self.held = false;
            return;
        };
        let new = ui.pointer.pressed;
        if new && !ui.over(area) || !new && !self.held {
            return;
        }
        let x = if ui.board.mirrored() && !self.from_the_right() { 2.0 * r.center().x - p.x } else { p.x } - self.left(ui, r, size, side);
        let mut n = 0;
        let mut was = 0.0;
        while n < self.text.len() {
            let next = self.wide(ui, n + 1, size);
            if x < (was + next) / 2.0 {
                break;
            }
            (was, n) = (next, n + 1);
        }
        self.run = false;
        if new {
            let times = self.press.filter(|(t, q, _)| t.elapsed().as_secs_f32() < TWICE.0 && (q.x - p.x).abs() < TWICE.1).map_or(1, |q| q.2 % 3 + 1);
            self.press = Some((Instant::now(), p, times));
            // Only a single press goes on to choose while it is pulled.
            self.held = times == 1;
            match times {
                1 => self.put(n, held(VK_SHIFT)),
                2 => {
                    let kind = |i: usize| self.text.get(i).copied().map(word);
                    let this = kind(n.min(self.text.len().saturating_sub(1)));
                    let (mut a, mut b) = (n, n);
                    while a > 0 && kind(a - 1) == this {
                        a -= 1;
                    }
                    while b < self.text.len() && kind(b) == this {
                        b += 1;
                    }
                    self.from = a;
                    self.put(b, true);
                }
                _ => (self.from, self.at) = (0, self.text.len()),
            }
        } else if n != self.at {
            self.put(n, true);
        }
    }

    /// The field with the place it is typed in. `on`: what is typed goes here. True when it was pressed.
    pub fn well(&mut self, ui: &Ui, r: Rect, size: f32, on: bool, none: &str) -> bool {
        ui::controls::tile(ui, r, r.h / 2.0, ui.ink.fill, 1.0);
        let words = Rect::new(r.x + 16.0, r.y, r.w - 32.0, r.h);
        self.mouse(ui, r, words, size, Side::Left);
        if on {
            self.draw(ui, words, size, Side::Left, none);
        } else {
            let said = self.words();
            let (said, ink) = if said.is_empty() { (none, ui.ink.second) } else { (said.as_str(), ui.ink.text) };
            ui.paint.text(words, said, size, Weight::Medium, Side::Left, ink);
        }
        ui.pointer.pressed && ui.over(r)
    }

    /// What is typed in a search field. `on`: what is typed goes there; until then it says what it is for, and then
    /// `none`. One gives way to the other, and the place it is typed in comes up with that.
    pub fn seek(&mut self, ui: &Ui, id: Id, find: &ui::controls::Finder, size: f32, on: bool, none: &str) {
        let r = find.words;
        if on {
            self.mouse(ui, find.field, r, size, Side::Left);
        } else {
            self.since.set(None);
        }
        let k = ui.spring(id, 31, if on { 1.0 } else { 0.0 }, 0.3, 1.0).clamp(0.0, 1.0);
        let room = room(r);
        if self.text.is_empty() {
            let same = none == "Search";
            let said = |words: &str, y: f32, seen: f32| ui.paint.text(r.shifted(0.0, y), words, size, Weight::Regular, Side::Left, faded(ui.ink.second, seen * room));
            if same || k < 0.5 {
                said("Search", if same { 0.0 } else { -12.0 * k }, if same { 1.0 } else { 1.0 - 2.0 * k });
            } else {
                said(none, 12.0 * (1.0 - k), 2.0 * k - 1.0);
            }
        }
        self.drawn(ui, r, size, Side::Left, "", k * room);
    }

    /// `none`: what it says while it is empty.
    pub fn draw(&self, ui: &Ui, r: Rect, size: f32, side: Side, none: &str) {
        self.drawn(ui, r, size, side, none, 1.0);
    }

    /// `lit`: how much there is of the place it is typed in.
    fn drawn(&self, ui: &Ui, r: Rect, size: f32, side: Side, none: &str, lit: f32) {
        // In a mirrored window what runs from the left still does.
        if self.from_the_right() { self.laid(ui, r, size, side, none, lit) } else { ui.paint.upright(r, || self.laid(ui, r, size, side, none, lit)) }
    }

    /// Whether it begins with a letter that runs from the right, or is yet to begin.
    fn from_the_right(&self) -> bool {
        self.text.iter().find(|c| c.is_alphabetic()).map_or(self.text.is_empty(), |c| ui::say::runs_from_the_right(*c))
    }

    fn laid(&self, ui: &Ui, r: Rect, size: f32, side: Side, none: &str, lit: f32) {
        let words = self.shown(self.text.len());
        if words.is_empty() {
            ui.paint.text(r, none, size, Weight::Regular, side, ui.ink.second);
        }
        let x = self.left(ui, r, size, side);
        let to = |n: usize| self.wide(ui, n, size);
        let (a, b) = self.part();
        ui.paint.clipped(Rect::new(r.x - 5.0, r.y, r.w + 7.0, r.h), || {
            if a < b {
                let (from, till) = (to(a), to(b));
                ui.paint.plate(Rect::new(x + from - 1.0, r.center().y - size * 0.72, till - from + 2.0, size * 1.44), 4.0, faded(ui.ink.lit, 0.35 * lit));
            }
            ui.paint.own(Rect::new(x, r.y, to(self.text.len()) + 20.0, r.h), &words, size, Weight::Medium, Side::Left, ui.ink.text);
            let since = self.since.get().unwrap_or_else(|| {
                self.since.set(Some(Instant::now()));
                Instant::now()
            });
            if a == b && lit > 0.0 && crate::blink::lit(since, ui.still || ui.asleep.get()) {
                let gap = if words.is_empty() { -4.0 } else { 0.0 };
                ui.paint.plate(Rect::new((x + to(self.at) + gap).min(r.right() - 2.0), r.center().y - size * 0.64, 2.0, size * 1.28), 1.0, faded(ui.ink.lit, lit));
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write(f: &mut Field, s: &str) {
        s.chars().for_each(|c| f.typed(c));
    }

    #[test]
    fn typing_goes_over_what_is_chosen() {
        let mut f = Field::new("name.txt", 4);
        write(&mut f, "new");
        assert_eq!(f.words(), "new.txt");
        f.typed('\u{8}');
        f.key(VK_HOME, false, false);
        f.typed('x');
        assert_eq!(f.words(), "xne.txt");
    }

    #[test]
    fn all_of_it_goes_and_comes_back() {
        let mut f = Field::default();
        write(&mut f, "one two");
        f.typed('\u{1}');
        f.typed('\u{8}');
        assert_eq!(f.words(), "");
        f.back(false);
        assert_eq!(f.words(), "one two");
        f.back(false);
        assert_eq!(f.words(), "one ");
        f.back(true);
        f.back(true);
        assert_eq!(f.words(), "");
    }

    #[test]
    fn words_at_a_time() {
        let mut f = Field::default();
        write(&mut f, r"C:\Users\me");
        f.typed('\u{7f}');
        assert_eq!(f.words(), r"C:\Users\");
        f.key(VK_LEFT, true, true);
        assert_eq!(f.part(), (3, 9));
        f.typed('x');
        assert_eq!(f.words(), r"C:\x");
        f.key(VK_HOME, false, true);
        f.key(VK_RIGHT, false, false);
        assert_eq!((f.at, f.from, f.busy()), (4, 4, false));
    }
}

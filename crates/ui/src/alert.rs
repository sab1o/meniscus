//! A question in the middle of a window, over all of it. It grows out of what was clicked and answers
//! to Enter and Escape.

use crate::{Rect, Side, Ui, Weight, id, point};

const WIDE: f32 = 330.0;
const ROUND: f32 = 32.0;
const EDGE: f32 = 16.0;
const TEXT: f32 = 24.0;
const HIGH: f32 = 50.0;
const GAP: f32 = 10.0;
/// Between its two texts.
const LINES: f32 = 6.0;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Tone {
    /// Leaves everything as it is: Escape.
    Cancel,
    Plain,
    /// What is meant most: Enter.
    Main,
    /// The same where something is lost.
    Red,
}

pub struct Alert<T> {
    title: String,
    about: String,
    picks: Vec<(String, Tone, T)>,
    from: Rect,
    open: bool,
    /// Drawn before: what is clicked in its first frame was meant for something else.
    seen: bool,
}

impl<T: Copy> Alert<T> {
    /// `from`: what it grows out of. The first pick stands left, or lowest where they are stacked.
    pub fn new(ui: &Ui, from: Rect, title: impl Into<String>, about: impl Into<String>, picks: impl IntoIterator<Item = (&'static str, Tone, T)>) -> Self {
        crate::sheet::anew(ui, id("alert"));
        let picks = picks.into_iter().map(|(n, t, w)| (n.to_string(), t, w)).collect();
        Self { title: title.into(), about: about.into(), picks, from, open: true, seen: false }
    }

    pub fn is_open(&self) -> bool {
        self.open
    }

    fn take(&mut self, i: usize) -> Option<T> {
        self.open = false;
        self.picks.get(i).map(|p| p.2)
    }

    pub fn escape(&mut self) -> Option<T> {
        let i = self.picks.iter().position(|p| p.1 == Tone::Cancel).or_else(|| (self.picks.len() == 1).then_some(0))?;
        self.take(i)
    }

    pub fn enter(&mut self) -> Option<T> {
        let i = self.picks.iter().position(|p| matches!(p.1, Tone::Main | Tone::Red)).or_else(|| (self.picks.len() == 1).then_some(0))?;
        self.take(i)
    }

    /// How large it is in the end, how high its words are, and whether its buttons lie over one another.
    fn room(&self, ui: &Ui) -> ((f32, f32), [f32; 2], bool) {
        let inner = WIDE - 2.0 * TEXT;
        let of = |s: &str, size, weight| if s.is_empty() { 0.0 } else { ui.paint.tall(inner, s, size, weight) };
        let words = [of(&self.title, 18.0, Weight::Bold), of(&self.about, 16.0, Weight::Regular)];
        let half = (WIDE - 2.0 * EDGE - GAP) / 2.0;
        let stacked = self.picks.len() > 2 || self.picks.len() == 2 && self.picks.iter().any(|p| ui.paint.width(&p.0, 16.0, Weight::Bold) > half - 20.0);
        let lines = if stacked { self.picks.len() } else { 1 } as f32;
        let gap = if words[0] > 0.0 && words[1] > 0.0 { LINES } else { 0.0 };
        let h = TEXT + words[0] + gap + words[1] + 20.0 + lines * HIGH + (lines - 1.0) * GAP + EDGE;
        ((WIDE, h), words, stacked)
    }

    /// The size of the glass it needs, where another pane shows it.
    pub fn size(&self, ui: &Ui) -> (f32, f32) {
        self.room(ui).0
    }

    /// Only its words and buttons, on glass that is there already. What was picked.
    pub fn within(&mut self, ui: &Ui, full: Rect, seen: f32) -> Option<T> {
        let (_, words, stacked) = self.room(ui);
        let first = !std::mem::replace(&mut self.seen, true);
        let mut picked = None;
        ui.paint.rounded(full, ROUND, seen, || picked = self.inside(ui, full, words, stacked));
        let what = picked.filter(|_| self.open && !first).and_then(|i| self.take(i));
        ui.go_on(what.is_some());
        what
    }

    fn inside(&self, ui: &Ui, full: Rect, words: [f32; 2], stacked: bool) -> Option<usize> {
        let mut picked = None;
        let (left, wide) = (full.x + TEXT, WIDE - 2.0 * TEXT);
        let mut y = full.y + TEXT;
        for (words, tall, size, weight, ink) in [(&self.title, words[0], 18.0, Weight::Bold, ui.ink.text), (&self.about, words[1], 16.0, Weight::Regular, ui.ink.second)] {
            if tall > 0.0 {
                ui.paint.lines(Rect::new(left, y, wide, tall + 2.0), words, size, weight, ink);
                y += tall + LINES;
            }
        }
        let n = self.picks.len();
        let floor = full.bottom() - EDGE;
        for (i, (name, tone, _)) in self.picks.iter().enumerate() {
            let c = if stacked {
                Rect::new(full.x + EDGE, floor - HIGH - (HIGH + GAP) * i as f32, WIDE - 2.0 * EDGE, HIGH)
            } else {
                let w = (WIDE - 2.0 * EDGE - GAP * (n - 1) as f32) / n as f32;
                Rect::new(full.x + EDGE + (w + GAP) * i as f32, floor - HIGH, w, HIGH)
            };
            let t = ui.touch(id("alert").with(i), c);
            let main = *tone == Tone::Main;
            let c = crate::controls::pressed(ui, id("alert").with(i), &t, c, if main { ui.ink.lit } else { ui.ink.fill }, 1.0);
            let ink = match tone {
                Tone::Main => ui.ink.on_lit,
                Tone::Red => ui.ink.warn,
                _ => ui.ink.text,
            };
            ui.paint.text(c, name, 16.0, if main { Weight::Bold } else { Weight::Medium }, Side::Middle, ink);
            if t.clicked {
                picked = Some(i);
            }
        }
        picked
    }

    /// What was picked. `done`: it is gone and need not be drawn any more.
    pub fn draw(&mut self, ui: &Ui, done: &mut bool) -> Option<T> {
        let open = self.open;
        let ((w, h), words, stacked) = self.room(ui);
        let b = ui.board.bounds();
        let full = Rect::around(point(b.w / 2.0, (b.h * 0.46).max(h / 2.0 + 8.0)), w, h);
        // When it goes it only fades.
        let from = if open { self.from } else { Rect::default() };
        let s = crate::sheet::sheet(ui, id("alert"), from, full, ROUND, open, Some((b, 0.0)));
        *done = s.is_none();
        let s = s?;
        let mut picked = None;
        let first = !std::mem::replace(&mut self.seen, true);
        s.show(ui, |at| picked = self.inside(ui, at, words, stacked));
        ui.go_on(!open);
        let what = picked.filter(|_| open && !first).and_then(|i| self.take(i));
        ui.go_on(what.is_some());
        what
    }
}

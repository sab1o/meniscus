//! The words of the picture on show, taken with the hand as on a phone. Read once it was looked at,
//! and dropped with it. All places are in the picture, so zoom and turns do not matter.

use crate::ocr::{Caret, Grain, Read};
use std::time::{Duration, Instant};
use ui::{Point, Rect};

/// How long a picture is looked at before its words are read.
pub const LOOK: Duration = Duration::from_millis(300);

pub struct Live {
    pub path: String,
    since: Instant,
    asked: bool,
    pub read: Option<Read>,
    /// What is selected: where the hand took hold, and where it is.
    sel: Option<(Caret, Caret)>,
    /// The hand is selecting: by what, and what it took first.
    drag: Option<(Grain, (Caret, Caret), Point)>,
    /// The last press on text, and how many there were in a row.
    clicks: Option<(Instant, Point, u8)>,
    /// All of the text is shown.
    pub lit: bool,
    /// The bubble was used.
    pub done: bool,
}

impl Live {
    pub fn new(path: &str) -> Self {
        Self { path: path.to_string(), since: Instant::now(), asked: false, read: None, sel: None, drag: None, clicks: None, lit: false, done: false }
    }

    /// Its words are wanted now.
    pub fn at_once(self) -> Self {
        Self { since: self.since.checked_sub(LOOK).unwrap_or(self.since), ..self }
    }

    /// How long until it has to be read.
    pub fn due(&self) -> Option<Duration> {
        (!self.asked).then(|| LOOK.saturating_sub(self.since.elapsed()))
    }

    /// True once, when it was looked at for long enough.
    pub fn ask(&mut self) -> bool {
        let now = self.due().is_some_and(|d| d.is_zero());
        self.asked |= now;
        now
    }

    pub fn has_text(&self) -> bool {
        self.read.as_ref().is_some_and(|r| !r.words.is_empty())
    }

    /// The line at this place of the picture.
    pub fn line(&self, on: Point) -> Option<(usize, Rect)> {
        self.read.as_ref()?.line_under(on)
    }

    pub fn selecting(&self) -> bool {
        self.drag.is_some()
    }

    /// Something is marked.
    pub fn chosen(&self) -> bool {
        self.sel.is_some_and(|(a, b)| a != b)
    }

    pub fn all_chosen(&self) -> bool {
        let all = self.read.as_ref().and_then(Read::everything);
        self.sel.map(|(a, b)| (a.min(b), a.max(b))) == all
    }

    /// The hand presses on text. `at`: where in the window, `on`: where in the picture.
    pub fn press(&mut self, at: Point, on: Point, now: Instant) {
        let near = |q: Point| (q.x - at.x).abs() + (q.y - at.y).abs() < 6.0;
        let n = match self.clicks {
            Some((t, q, n)) if near(q) && now.duration_since(t) < Duration::from_millis(450) => n % 3 + 1,
            _ => 1,
        };
        self.clicks = Some((now, at, n));
        let grain = [Grain::Letter, Grain::Word, Grain::Line][usize::from(n - 1)];
        let Some(first) = self.read.as_ref().and_then(|r| r.grab(on, grain)) else { return };
        self.sel = Some(first);
        self.drag = Some((grain, first, at));
        self.done = false;
    }

    pub fn drag(&mut self, at: Point, on: Point) {
        let (Some((grain, (a, b), from)), Some(read)) = (self.drag, &self.read) else { return };
        // A click that trembles takes no letters.
        if grain == Grain::Letter && (from.x - at.x).abs() + (from.y - at.y).abs() < 4.0 && !self.chosen() {
            return;
        }
        if let Some((c, d)) = read.grab(on, grain) {
            // The first word or line stays taken, whichever way it goes on.
            self.sel = Some((a.min(c), b.max(d)));
        }
    }

    pub fn release(&mut self) {
        self.drag = None;
    }

    pub fn select_all(&mut self) {
        if let Some(all) = self.read.as_ref().and_then(Read::everything) {
            self.sel = Some(all);
            self.drag = None;
            self.done = false;
        }
    }

    /// Nothing is marked any more. False where nothing was.
    pub fn clear(&mut self) -> bool {
        let was = self.chosen() || self.lit;
        (self.sel, self.drag, self.lit) = (None, None, false);
        was
    }

    pub fn copy(&self) -> Option<String> {
        let text = self.read.as_ref()?.between(self.sel?);
        (!text.is_empty()).then_some(text)
    }

    pub fn marks(&self) -> Vec<Rect> {
        self.read.as_ref().zip(self.sel).map_or_else(Vec::new, |(r, s)| r.spans(s))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ui::point;

    #[test]
    fn one_two_and_three_clicks() {
        let mut l = Live::new("a");
        let word = |x: f32, t: &str| (t.to_string(), Rect::new(x, 10.0, 40.0, 14.0));
        l.read = Some(Read::of(vec![vec![word(10.0, "one"), word(56.0, "two")]]));
        let (at, on, now) = (point(70.0, 17.0), point(70.0, 17.0), Instant::now());
        l.press(at, on, now);
        l.release();
        assert!(!l.chosen(), "one click takes nothing");
        l.press(at, on, now);
        assert_eq!(l.copy().as_deref(), Some("two"));
        // By words from there.
        l.drag(point(20.0, 17.0), point(20.0, 17.0));
        assert_eq!(l.copy().as_deref(), Some("one two"));
        l.release();
        l.press(at, on, now);
        assert_eq!(l.copy().as_deref(), Some("one two"));
        assert!(l.all_chosen() && l.clear() && !l.clear());
        l.select_all();
        assert_eq!(l.marks().len(), 1);
    }

    #[test]
    fn it_is_read_once_after_a_look() {
        let mut l = Live::new("a");
        assert!(!l.ask());
        l.since -= LOOK;
        assert!(l.ask() && !l.ask() && l.due().is_none());
    }
}

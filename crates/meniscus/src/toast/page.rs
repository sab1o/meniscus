//! The cards: each comes in from the edge, waits while it is looked at, and can be flicked away.

use super::store::{Rich, Way};
use crate::notes::Note;
use windows_core::Result;
use render::glass::Canvas;
use render::glass::board::Pane;
use render::glass::recipe::Recipe;
use std::time::{Duration, Instant};
use ui::ink::faded;
use ui::pen::Icon;
use ui::{Point, Rect, Side, Ui, Weight, id, point};
use windows::Win32::Graphics::Direct2D::ID2D1Bitmap1;

pub const WIDE: f32 = 372.0;
/// Left of a card, for its shadow and its close button; and from it to the edge of the screen.
pub const LEFT: f32 = 44.0;
pub const EDGE: f32 = 14.0;
const GAP: f32 = 10.0;
const CORNER: f32 = 26.0;
const FACE: f32 = 42.0;
/// Four lines of it.
const LINES: f32 = 69.0;
pub const MOST: usize = 3;

/// How high the words are: the app's name, the title and what is said under it.
fn words(text: [f32; 2]) -> f32 {
    17.0 + text[0] + if text[1] > 0.0 { 2.0 + text[1] } else { 0.0 }
}

/// Words lower than the picture beside them stand in the middle of the card: how far down from the
/// top the picture and they go.
fn tops(text: [f32; 2]) -> (f32, f32) {
    let words = words(text);
    if words < FACE { (14.0, 14.0 + (FACE - words) / 2.0) } else { (15.0, 13.0) }
}

pub struct Card {
    pub note: Note,
    pub rich: Rich,
    /// The sender's picture or the app's; the app's small one beside a sender's.
    face: Option<ID2D1Bitmap1>,
    mark: Option<ID2D1Bitmap1>,
    high: f32,
    text: [f32; 2],
    until: Option<Instant>,
    leaving: bool,
    /// Pulled aside by the hand: where it was taken, and how far it is.
    pull: Option<Point>,
    by: f32,
}

pub enum Do {
    /// The app is told; the notification is done with.
    Go(u32, String, Way),
    /// Only taken off the list.
    Drop(u32),
}

pub struct Page {
    pub ui: Ui,
    pub cards: Vec<Card>,
    pub under: Option<Canvas>,
    /// Which picture of the screen that is.
    pub shot: u64,
    /// Where the cards stand now, for the window's outline.
    pub stand: Vec<Rect>,
}

pub struct Faces {
    pub face: Option<shelldata::Image>,
    pub mark: Option<shelldata::Image>,
}

impl Page {
    pub fn new(ui: Ui) -> Self {
        Self { ui, cards: Vec::new(), under: None, shot: 0, stand: Vec::new() }
    }

    pub fn add(&mut self, note: Note, rich: Rich, faces: Faces, stays: Option<Duration>) {
        let ui = &self.ui;
        let picture = |i: Option<shelldata::Image>| i.and_then(|i| ui.paint.picture(i.width, i.height, &i.to_premultiplied_bgra()).ok());
        let wide = WIDE - 16.0 - FACE - 13.0 - 18.0;
        let text = [
            ui.paint.tall(wide, &note.title, 15.0, Weight::Bold).min(40.0),
            if note.body.is_empty() { 0.0 } else { ui.paint.tall(wide, &note.body, 14.0, Weight::Regular).min(LINES) },
        ];
        let high = 14.0 + words(text).max(FACE) + 14.0 + if rich.buttons.is_empty() { 0.0 } else { 46.0 };
        self.cards.insert(0, Card { face: picture(faces.face), mark: picture(faces.mark), high, text, until: stays.map(|s| Instant::now() + s), leaving: false, pull: None, by: 0.0, note, rich });
        // No more than there is room for: the oldest goes.
        for c in self.cards.iter_mut().filter(|c| !c.leaving).skip(MOST) {
            c.leaving = true;
        }
    }

    /// Taken off the list elsewhere. Our own transient cards (`>= 0xF000_0000`) stay.
    pub fn gone(&mut self, still: &[u32]) {
        for c in self.cards.iter_mut().filter(|c| c.note.id < super::OWN_BASE && !still.contains(&c.note.id)) {
            c.leaving = true;
        }
    }

    pub fn due(&self) -> Option<Duration> {
        let now = Instant::now();
        self.cards.iter().filter(|c| !c.leaving).filter_map(|c| c.until).min().map(|t| t.saturating_duration_since(now))
    }

    fn face(ui: &Ui, card: &Card, at: Rect, seen: f32) {
        match &card.face {
            Some(p) if card.rich.face.is_some() => {
                // SAFETY: a plain query.
                let s = unsafe { p.GetSize() };
                let k = (at.w / s.width.max(1.0)).max(at.h / s.height.max(1.0));
                let round = if card.rich.face.as_ref().is_some_and(|f| f.1) { at.w / 2.0 } else { 11.0 };
                ui.paint.rounded(at, round, seen, || ui.paint.image(Rect::around(at.center(), s.width * k, s.height * k), p, 1.0));
                if let Some(m) = &card.mark {
                    ui.paint.image(Rect::around(point(at.right() - 4.0, at.bottom() - 4.0), 20.0, 20.0), m, seen);
                }
            }
            Some(p) => ui.paint.image(at, p, seen),
            None => {
                ui.paint.plate(at, 12.0, faded(ui.ink.fill, seen));
                ui.paint.icon(at.center(), Icon::Bell, 20.0, faded(ui.ink.second, seen), 0.0);
            }
        }
    }

    /// One frame. True while another one is needed.
    pub fn frame(&mut self, dt: f32) -> Result<(bool, Vec<Do>)> {
        self.ui.advance(dt);
        let whole = self.ui.board.bounds();
        // All the cards go by what the first one stands over.
        if let (Some(under), Some(card)) = (&self.under, self.cards.first()) {
            self.ui.look(under, self.shot, [id("cards")]);
            self.ui.stand(id("cards"), Rect::new(LEFT, whole.bottom() - EDGE - card.high, WIDE, card.high));
        }
        self.ui.begin();
        let ui = &self.ui;
        let now = Instant::now();
        let mut act = Vec::new();
        let mut floor = whole.bottom() - EDGE;
        self.stand.clear();
        let p = ui.pointer;
        // One that is looked at keeps the others too: they would slide away under the hand.
        let held = self.cards.iter().any(|c| c.pull.is_some()) || {
            let mut y = floor;
            self.cards.iter().filter(|c| !c.leaving).any(|c| {
                let r = Rect::new(LEFT, y - c.high, WIDE, c.high);
                y = r.y - GAP;
                ui.over(r.grown(GAP / 2.0))
            })
        };
        let mut busy = false;
        self.cards.retain_mut(|card| {
            let key = id(("toast", card.note.id));
            if held {
                card.until = card.until.map(|t| t.max(now + Duration::from_millis(2500)));
            } else if card.until.is_some_and(|t| now >= t) {
                card.leaving = true;
            }
            let k = ui.spring_from(key, 0, 0.0, if card.leaving { 0.0 } else { 1.0 }, if card.leaving { 0.26 } else { 0.46 }, if card.leaving { 1.0 } else { 0.8 });
            if card.leaving && k < 0.015 {
                return false;
            }
            let y = floor - card.high;
            let y = if card.leaving { ui.spring(key, 1, ui.spring_now(key, 1), 0.4, 1.0) } else { ui.spring_from(key, 1, y, y, 0.4, 0.86) };
            if !card.leaving {
                floor -= card.high + GAP;
            }
            // Pulled to the right it goes, to the left it only gives a little.
            if let Some(from) = card.pull {
                let by = p.at.map_or(0.0, |a| a.x - from.x);
                card.by = if by < 0.0 { -(-by).sqrt() * 1.5 } else { by };
                if !p.down {
                    card.pull = None;
                    if card.by > 70.0 {
                        card.leaving = true;
                        act.push(Do::Drop(card.note.id));
                    }
                }
            } else if !card.leaving {
                card.by = 0.0;
            }
            let by = if card.pull.is_some() || card.leaving { ui.put(key, 2, card.by); card.by } else { ui.spring(key, 2, 0.0, 0.32, 0.86) };
            let seen = (k * 1.5).clamp(0.0, 1.0) * (1.0 - (by / 260.0).clamp(0.0, 0.7));
            let far = if card.leaving { 70.0 } else { 120.0 };
            let size = 0.92 + 0.08 * k;
            let full = Rect::new(LEFT + by + far * (1.0 - k), y, WIDE, card.high);
            let r = Rect::around(full.center(), full.w * size, full.h * size);
            // The window ends there, so that clicks beside a card reach what lies below: its shadow has to fit.
            self.stand.push(r.grown(EDGE));
            let pane = Pane { look: Recipe { shadow: 0.0, ..Recipe::sheet(ui.tone()) }, opacity: seen, ..Pane::new(r, CORNER.min(r.shorter() / 2.0), ui.tone()) };
            let _ = match &self.under {
                Some(u) => ui.board.pane(&pane.over(u)),
                None => ui.board.pane(&pane),
            };
            // What lies on top of it is asked first.
            let live = !card.leaving && k > 0.6;
            let close = Rect::around(point(r.right() - 22.0, r.y + 21.0), 28.0, 28.0);
            let none = Default::default();
            let shut = if live { ui.touch(key.with("close"), close) } else { none };
            let mut pressed = shut.hover;
            // One that throws something away is a bin, as small as that, at the end.
            let bin = |way: &Way| card.note.id >= super::OWN_BASE && way.says.starts_with(super::DELETE);
            let bins = card.rich.buttons.iter().filter(|b| bin(&b.1)).count() as f32;
            let n = card.rich.buttons.len() as f32 - bins;
            for (i, (name, way)) in card.rich.buttons.iter().enumerate() {
                let w = (r.w - 24.0 - 42.0 * bins - 8.0 * (n - 1.0)) / n.max(1.0);
                let b = Rect::new(r.x + 12.0 + (w + 8.0) * i as f32, r.bottom() - 46.0, if bin(way) { 34.0 } else { w }, 34.0);
                let t = if live { ui.touch(key.with(("does", i)), b) } else { none };
                pressed |= t.hover;
                let b = ui::controls::pressed(ui, key.with(("does", i)), &t, b, ui.ink.fill, seen);
                if bin(way) {
                    ui.paint.icon(b.center(), Icon::Trash, 17.0, faded(ui.ink.warn, seen), t.t);
                } else {
                    ui.paint.text(b.grown(-6.0), name, 14.0, Weight::Medium, Side::Middle, faded(ui.ink.text, seen));
                }
                if t.clicked {
                    card.leaving = true;
                    act.push(Do::Go(card.note.id, card.note.from.clone(), way.clone()));
                }
            }
            let t = if live { ui.touch(key, r) } else { none };
            ui.paint.plate(r, CORNER, faded(ui.ink.hover, t.wash * 0.5 * seen));
            if live && p.pressed && ui.over(r) && !pressed {
                card.pull = p.at;
            }
            let (face_at, words_at) = tops(card.text);
            let face = Rect::new(r.x + 16.0, r.y + face_at, FACE, FACE);
            Self::face(ui, card, face, seen);
            let x = face.right() + 13.0;
            let wide = r.right() - 18.0 - x;
            let near = ui.spring(key, 3, if ui.over(r) && live { 1.0 } else { 0.0 }, 0.16, 1.0).clamp(0.0, 1.0);
            let top = Rect::new(x, r.y + words_at, wide, 16.0);
            ui.paint.text(Rect { w: wide - 34.0, ..top }, &card.note.app, 12.0, Weight::Medium, Side::Left, faded(ui.ink.second, seen));
            ui.paint.text(top, &crate::notes::ago(card.note.at, crate::notes::now()), 12.0, Weight::Medium, Side::Right, faded(ui.ink.third, seen * (1.0 - near)));
            let mut y = top.bottom() + 1.0;
            ui.paint.lines(Rect::new(x, y, wide, card.text[0] + 1.0), &card.note.title, 15.0, Weight::Bold, faded(ui.ink.text, seen));
            y += card.text[0] + 2.0;
            if card.text[1] > 0.0 {
                ui.paint.lines(Rect::new(x, y, wide, card.text[1] + 1.0), &card.note.body, 14.0, Weight::Regular, faded(ui.ink.text, 0.78 * seen));
            }
            ui::controls::knob(ui, key.with("close"), &shut, close, (Icon::Close, 11.0), ui.ink.fill, near * seen);
            if shut.clicked {
                card.leaving = true;
                act.push(Do::Drop(card.note.id));
            } else if t.clicked && !pressed && card.by.abs() < 6.0 && !card.leaving {
                card.leaving = true;
                act.push(Do::Go(card.note.id, card.note.from.clone(), card.rich.click.clone()));
            }
            busy |= card.leaving;
            true
        });
        let moving = self.ui.end()?;
        Ok((moving || busy, act))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_title_alone_stands_in_the_middle_of_its_card() {
        let text = [20.0, 0.0];
        let (face, top) = tops(text);
        let high = 14.0 + words(text).max(FACE) + 14.0;
        assert!((top + words(text) / 2.0 - high / 2.0).abs() < 0.5);
        assert!((face + FACE / 2.0 - high / 2.0).abs() < 0.5);
    }
}

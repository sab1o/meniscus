//! What stands in a menu: what is done most side by side on top, the rest in groups, what destroys
//! alone at the end. And the pane that grows out of one of its rows and lies over it.

use crate::ink::{Rgba, black, faded, white};
use crate::plate::{Plate, Way};
use crate::{Icon, Id, Rect, Side, Touch, Ui, Weight, point};
use render::glass::Canvas;
use std::borrow::Cow;
use render::glass::board::Pane;
use render::glass::recipe::{Recipe, Tone};
use windows::Win32::Graphics::Direct2D::ID2D1Bitmap1;

/// With the air between two of them.
pub const ROW: f32 = 40.0;
const AIR: f32 = 2.0;
/// Between two groups, with the line in it.
pub const LINE: f32 = 9.0;
const QUICK: f32 = 62.0;
/// From the edge of a row to the middle of its icon, and to its words.
pub const ICON: f32 = 21.0;
pub const WORDS: f32 = 40.0;
const SIZE: f32 = 14.0;
/// How large an icon is in a row, and its keys.
pub const PX: f32 = 17.0;
const KEYS: f32 = 12.0;
/// The corner of the plate behind a row.
pub const PLATE: f32 = 14.0;

/// The plate behind the rows of a menu: make it before them, and tell it the one the pointer is on.
pub fn plate<'a>(ui: &'a Ui, key: Id, r: Rect) -> Plate<'a> {
    let plate = Plate::new(ui, key.with("plate"), r.origin(), Way::Down);
    plate.draw(PLATE, ui.ink.plate);
    plate
}

/// The part of a row that its plate covers.
pub fn lies(row: Rect) -> Rect {
    Rect { y: row.y + AIR / 2.0, h: row.h - AIR, ..row }
}

/// The end of a long label shows once while the pointer is on it. At rest it asks for no frames.
pub fn label(ui: &Ui, key: Id, r: Rect, text: &str, size: f32, ink: Rgba, hover: bool) {
    if !slide(ui, key, r, text, size, Weight::Regular, ink, hover) {
        ui.paint.text(r, text, size, Weight::Regular, Side::Left, ink);
    }
}

/// The name of a row in a menu, whatever draws that.
pub fn named(ui: &Ui, key: Id, r: Rect, name: &str, ink: Rgba, hover: bool) {
    if !slide(ui, key, r, name, SIZE, Weight::Medium, ink, hover) {
        ui.paint.text(r, name, SIZE, Weight::Medium, Side::Left, ink);
    }
}

#[allow(clippy::too_many_arguments)]
pub fn slide(ui: &Ui, key: Id, r: Rect, text: &str, size: f32, weight: Weight, ink: Rgba, hover: bool) -> bool {
    if !hover || ui.still || ui.asleep.get() {
        if ui.spring_now(key, 21) > 0.0 {
            ui.put(key, 21, 0.0);
        }
        return false;
    }
    let elapsed = ui.kept(key, 21);
    if elapsed == 0.0 {
        ui.put(key, 22, ui.paint.width(text, size, weight).ceil() + 2.0);
    }
    let width = ui.kept(key, 22);
    let distance = width - r.w;
    if distance <= 0.0 {
        ui.put(key, 21, f32::MIN_POSITIVE);
        return false;
    }
    let travel = (distance / 50.0).max(0.55);
    let end = 0.35 + travel + 0.9 + 0.48;
    let t = (elapsed + ui.dt()).min(end);
    ui.put(key, 21, t);
    ui.go_on(t < end);
    if t < 0.35 || t >= end {
        return false;
    }
    let progress = ((t - 0.35) / travel).min(1.0) - ((t - end + 0.48) / 0.48).max(0.0);
    let x = r.x - distance * progress * progress * (3.0 - 2.0 * progress);
    ui.paint.clipped(r, || ui.paint.text(Rect::new(x, r.y, width, r.h), text, size, weight, Side::Left, ink));
    true
}

/// One thing to do.
#[derive(Clone)]
pub struct Act<'a, T> {
    /// None: the picture that belongs to it, or nothing.
    pub icon: Option<Icon>,
    pub name: Cow<'a, str>,
    pub keys: &'a str,
    pub what: T,
    pub on: bool,
    pub red: bool,
    pub checked: bool,
    /// There is more behind it.
    pub more: bool,
    /// What it is found by too, where one can search.
    pub also: String,
}

pub fn act<'a, T>(icon: Icon, name: impl Into<Cow<'a, str>>, what: T) -> Act<'a, T> {
    Act { icon: Some(icon), name: name.into(), keys: "", what, on: true, red: icon == Icon::Trash, checked: false, more: false, also: String::new() }
}

/// One of several choices.
pub fn choice<'a, T>(name: impl Into<Cow<'a, str>>, checked: bool, what: T) -> Act<'a, T> {
    Act { icon: None, checked, ..act(Icon::Check, name, what) }
}

impl<'a, T> Act<'a, T> {
    pub fn on(self, on: bool) -> Self {
        Self { on, ..self }
    }

    pub fn keys(self, keys: &'a str) -> Self {
        Self { keys, ..self }
    }

    pub fn red(self, red: bool) -> Self {
        Self { red, ..self }
    }

    pub fn also(self, also: String) -> Self {
        Self { also, ..self }
    }

    pub fn more(self) -> Self {
        Self { more: true, ..self }
    }
}

pub struct List<'a, T> {
    pub quick: Vec<Act<'a, T>>,
    groups: Vec<Vec<Act<'a, T>>>,
}

impl<T> Default for List<'_, T> {
    fn default() -> Self {
        Self { quick: Vec::new(), groups: Vec::new() }
    }
}

/// How it is drawn: whether it answers, the row that stays lit, and the pictures of rows without an
/// icon of ours.
pub struct Look<'a, T> {
    pub live: bool,
    pub lit: Option<T>,
    pub image: &'a dyn Fn(&T) -> Option<ID2D1Bitmap1>,
}

impl<T> Default for Look<'_, T> {
    fn default() -> Self {
        Self { live: true, lit: None, image: &|_| None }
    }
}

/// What the pointer did.
pub struct Did<T> {
    pub clicked: Option<T>,
    pub over: Option<T>,
}

impl<'a, T: Copy + PartialEq> List<'a, T> {
    pub fn new(quick: impl IntoIterator<Item = Act<'a, T>>) -> Self {
        Self { quick: quick.into_iter().collect(), groups: Vec::new() }
    }

    /// One more group below, unless there is nothing in it.
    pub fn and(mut self, group: impl IntoIterator<Item = Act<'a, T>>) -> Self {
        let group: Vec<_> = group.into_iter().collect();
        if !group.is_empty() {
            self.groups.push(group);
        }
        self
    }

    /// Those of its rows that have `words` in their names: what begins with them comes first.
    pub fn sought(&self, words: &str) -> Self {
        let words = words.trim().to_lowercase();
        let found = |a: &Act<T>| [&*a.name, &a.also].iter().filter_map(|n| n.to_lowercase().find(&words)).min();
        let mut rows: Vec<_> = self.acts().filter_map(|a| Some((found(a)?.min(1), a.clone()))).collect();
        rows.sort_by_key(|r| r.0);
        Self::default().and(rows.into_iter().map(|r| r.1))
    }

    pub fn acts(&self) -> impl Iterator<Item = &Act<'a, T>> {
        self.quick.iter().chain(self.groups.iter().flatten())
    }

    /// Every row with its place in `r`, and the lines between the groups.
    fn each<'s>(&'s self, r: Rect, mut row: impl FnMut(usize, &'s Act<'a, T>, Rect, bool), mut line: impl FnMut(f32)) {
        let (mut y, mut n) = (r.y, 0);
        if !self.quick.is_empty() {
            let w = r.w / self.quick.len() as f32;
            for a in &self.quick {
                row(n, a, Rect::new(r.x + w * n as f32, y, w, QUICK), true);
                n += 1;
            }
            y += QUICK;
        }
        for (g, group) in self.groups.iter().enumerate() {
            if g > 0 || n > 0 {
                line(y + LINE / 2.0);
                y += LINE;
            }
            for a in group {
                row(n, a, Rect::new(r.x, y, r.w, ROW), false);
                n += 1;
                y += ROW;
            }
        }
    }

    pub fn height(&self) -> f32 {
        let lines = (self.groups.len() + usize::from(!self.quick.is_empty())).saturating_sub(1);
        let quick = if self.quick.is_empty() { 0.0 } else { QUICK };
        quick + ROW * self.groups.iter().map(Vec::len).sum::<usize>() as f32 + LINE * lines as f32
    }

    /// How wide its rows must be for every name to fit: at least `least`, and no end of it.
    pub fn wide(&self, ui: &Ui, least: f32) -> f32 {
        let rows = self.groups.iter().flatten().map(|a| WORDS + right(ui, a) + room(ui, &a.name));
        let quick = self.quick.iter().map(|a| (ui.paint.width(&a.name, KEYS, Weight::Medium) + 14.0) * self.quick.len() as f32);
        rows.chain(quick).fold(least, f32::max).min(MOST)
    }

    /// Where the row that does `what` is.
    pub fn place(&self, r: Rect, what: T) -> Option<Rect> {
        let mut found = None;
        self.each(r, |_, a, at, _| found = found.or((a.what == what).then_some(at)), |_| ());
        found
    }

    pub fn draw(&self, ui: &Ui, key: Id, r: Rect, look: &Look<T>) -> Did<T> {
        let mut did = Did { clicked: None, over: None };
        // What is side by side has a plate of its own.
        let wide = Plate::new(ui, key.with("quick-plate"), r.origin(), Way::Across);
        wide.draw(PLATE + 4.0, ui.ink.plate);
        let high = plate(ui, key, r);
        let row = |i: usize, a: &Act<'a, T>, at: Rect, quick: bool| {
            let key = key.with(i);
            let t = if a.on && look.live { ui.touch(key, at) } else { Touch::default() };
            let ink = if !a.on { ui.ink.third } else if a.red { ui.ink.warn } else { ui.ink.text };
            if t.hover || look.lit == Some(a.what) && !ui.over(r) {
                if quick { wide.on(at.grown(-1.0)) } else { high.on(lies(at)) }
            }
            if quick {
                ui.paint.icon(point(at.center().x, at.y + 22.0), a.icon.unwrap_or(Icon::Dots), 19.0, ink, t.t);
                ui.paint.text(Rect::new(at.x, at.y + 36.0, at.w, 18.0), &a.name, KEYS, Weight::Medium, Side::Middle, ink);
            } else if !ui.lent(at) {
                let c = point(at.x + ICON, at.center().y);
                if a.checked {
                    ui.paint.icon(c, Icon::Check, 16.0, if ui.dark() { ui.ink.text } else { ui.ink.accent }, 0.0);
                } else if let Some(icon) = a.icon {
                    ui.paint.icon(c, icon, if icon == Icon::Close { 14.0 } else { PX }, ink, t.t);
                } else if let Some(p) = (look.image)(&a.what) {
                    ui.paint.image(Rect::around(c, 18.0, 18.0), &p, if a.on { 1.0 } else { 0.5 });
                }
                named(ui, key, Rect::new(at.x + WORDS, at.y, at.w - WORDS - right(ui, a), at.h), &a.name, ink, t.hover);
                if a.more {
                    ui.paint.icon(point(at.right() - 18.0, at.center().y), Icon::Right, 12.0, ui.ink.third, 0.0);
                } else if !a.keys.is_empty() {
                    let quiet = faded(ui.ink.second, if a.on { 1.0 } else { 0.5 });
                    ui.paint.text(Rect::new(at.x, at.y, at.w - 12.0, at.h), a.keys, KEYS, Weight::Regular, Side::Right, quiet);
                }
            }
            if t.hover || !a.on && look.live && ui.over(at) {
                did.over = Some(a.what);
            }
            if t.clicked {
                did.clicked = Some(a.what);
            }
        };
        self.each(r, row, |y| line(ui, r, y, 1.0));
        did
    }
}

/// How long the pointer has been away from a pane that came out of a menu: one that slips off it for a
/// moment keeps it, one that has left does not.
#[derive(Clone, Copy, Default, Debug)]
pub struct Leave(f32);

impl Leave {
    const NEAR: f32 = 26.0;
    const TIME: f32 = 0.3;

    /// Whether the pane at `r` may go now.
    pub fn left(&mut self, ui: &Ui, r: Rect) -> bool {
        let near = r.grown(Self::NEAR);
        self.0 = if ui.pointer.at.is_some_and(|p| p.x >= near.x && p.x < near.right() && p.y >= near.y && p.y < near.bottom()) { 0.0 } else { self.0 + ui.dt() };
        ui.go_on(self.0 > 0.0);
        let gone = self.0 > Self::TIME;
        if gone {
            self.0 = 0.0;
        }
        gone
    }
}

/// No menu gets wider than this for a name.
pub const MOST: f32 = 400.0;

/// What a name takes, with the air it needs not to be cut.
pub fn room(ui: &Ui, name: &str) -> f32 {
    ui.paint.width(name, SIZE, Weight::Medium).ceil() + 4.0
}

/// What stands on the right of a name.
fn right<T>(ui: &Ui, a: &Act<T>) -> f32 {
    if a.more { 32.0 } else if a.keys.is_empty() { 12.0 } else { ui.paint.width(a.keys, KEYS, Weight::Regular) + 26.0 }
}

/// Between two groups.
pub fn line(ui: &Ui, r: Rect, y: f32, seen: f32) {
    ui.paint.hairline(r.x + 10.0, r.right() - 10.0, y, faded(ui.ink.line, seen));
}

/// The corner of a menu at rest.
pub const ROUND: f32 = 28.0;

/// How a pane leaves its row and goes back into it, and how what stands below its head comes and goes.
const OPEN: (f32, f32) = (0.4, 0.85);
const CLOSE: (f32, f32) = (0.4, 1.0);
const LOOK: (f32, f32) = (0.2, 1.0);
/// The spring of that, beside those that whoever draws it keeps under the same key.
const KEPT: u8 = 20;

/// A pane on its way out of a row of the menu below it, or back into it.
#[derive(Clone, Copy)]
pub struct Grown {
    pub r: Rect,
    /// How far it is, 0 to 1.
    pub k: f32,
    pub seen: f32,
    /// How much there is of what stands below its head.
    pub kept: f32,
    /// And of its head, which is the row itself: that never goes, unless the whole menu does.
    pub head: f32,
}

impl Grown {
    /// On its way it is as round as a drop, and has its corners once it is there.
    pub fn round(&self) -> f32 {
        let (most, k) = (self.r.shorter() / 2.0, ((self.k - 0.55) / 0.45).clamp(0.0, 1.0));
        let drop = most.min(2.6 * ROUND);
        (drop + (ROUND.min(most) - drop) * k * k * (3.0 - 2.0 * k)).min(most)
    }

    /// Its glass: as it opens, so soft that no word it lies on can be read. `wall`: what is behind it, where the window
    /// has nothing of its own there.
    pub fn pane(&self, ui: &Ui, wall: Option<&Canvas>) {
        let look = Recipe::panel(ui.tone()).toward(Recipe::sheet(ui.tone()), self.k.clamp(0.0, 1.0));
        let pane = Pane { look, opacity: self.seen, ..Pane::new(self.r, self.round(), ui.tone()) };
        let _ = ui.board.pane(&if let Some(wall) = wall { pane.over(wall) } else { pane });
    }

    /// Draws what stands on it: nothing beside its glass, and nothing before that is seen.
    pub fn hold(&self, ui: &Ui, draw: impl FnOnce()) {
        ui.paint.rounded(self.r, self.round(), self.seen, || ui.paint.clipped(self.r, draw));
    }

    /// Draws what stands below its head.
    pub fn rows(&self, ui: &Ui, draw: impl FnOnce()) {
        if self.kept > 0.99 { draw() } else if self.kept > 0.01 { ui.paint.rounded(self.r, self.round(), self.kept, draw) }
    }

    /// The menu below steps back.
    pub fn veil(&self, ui: &Ui, below: Rect, round: f32) {
        let k = self.k.clamp(0.0, 1.0);
        ui.paint.plate(below, round, match ui.tone() {
            Tone::Dark | Tone::Over(_) => black(0.34 * k),
            Tone::Page => white(0.42 * k),
        });
    }
}

/// The row itself becomes the pane: sideways it swings, downwards it only opens, so that its head never leaves the row.
/// None once it is a row again: it sets out from where its row is the next time.
pub fn grow(ui: &Ui, key: Id, row: Rect, to: Rect, open: bool) -> Option<Grown> {
    let (there, pace) = if open { (1.0, OPEN) } else { (0.0, CLOSE) };
    let k = ui.spring_from(key, 0, 0.0, there, pace.0, pace.1);
    // Where it goes may change on its way.
    let end = |part: u8, to: f32| ui.spring_from(key, part, to, to, OPEN.0, OPEN.1);
    let to = Rect::new(end(1, to.x), end(2, to.y), end(3, to.w), end(4, to.h));
    // It is a row again once that is less than half a pixel away.
    let far = (to.x - row.x).abs().max((to.y - row.y).abs()).max(40.0);
    if !open && k * far < 0.5 {
        return None;
    }
    let mix = |from: f32, to: f32, k: f32| from + (to - from) * k;
    let down = k.clamp(0.0, 1.0);
    let r = Rect::new(mix(row.x, to.x, k), mix(row.y, to.y, down), mix(row.w, to.w, k).max(8.0), mix(row.h, to.h, down).max(8.0));
    let kept = ui.spring_from(key, KEPT, 0.0, there, LOOK.0, LOOK.1).clamp(0.0, 1.0);
    let seen = (k / if open { 0.22 } else { 0.4 }).clamp(0.0, 1.0);
    Some(Grown { r, k, seen: seen * seen * (3.0 - 2.0 * seen), kept, head: 1.0 })
}

/// The same for a pane whose menu goes too: it has no row to go back into, and is not to be seen for longer than the
/// menu is. None once it is gone.
pub fn go(ui: &Ui, key: Id, row: Rect, to: Rect) -> Option<Grown> {
    let left = ui.spring_from(key, 5, 1.0, 0.0, 0.11, 1.0);
    let g = grow(ui, key, row, to, false)?;
    (left > 0.02).then(|| Grown { seen: g.seen * left.min(1.0), head: left.clamp(0.0, 1.0), ..g })
}

/// The row it came out of, on top of what was behind it. A click on it goes back. With `k` at 0 it is that row, to the
/// pixel. `seen`: how much of it there is.
#[allow(clippy::too_many_arguments)]
pub fn head(ui: &Ui, key: Id, r: Rect, icon: Option<Icon>, picture: Option<&ID2D1Bitmap1>, name: &str, less: Option<&str>, k: f32, seen: f32, live: bool) -> Touch {
    let t = if live { ui.touch(key, r) } else { Touch::default() };
    let k = k.clamp(0.0, 1.0);
    // None at either end: there the row has its own, or none.
    ui.paint.plate(lies(r), PLATE, faded(ui.ink.plate, t.wash.max((4.0 * k * (1.0 - k)).min(1.0)) * seen));
    let at = point(r.x + ICON, r.center().y);
    let text = faded(ui.ink.text, seen);
    if let (Some(less), Some(icon)) = (less, icon) {
        // One goes before the other comes: two that are nearly alike are never read at once.
        let [row, open] = [(0.5 - k) / 0.3, (k - 0.5) / 0.3].map(|v| v.clamp(0.0, 1.0));
        let words = Rect::new(r.x + WORDS, r.y, r.w - WORDS - 14.0, r.h);
        for (icon, name, weight, seen) in [(icon, name, Weight::Medium, row), (Icon::Left, less, Weight::Bold, open)] {
            ui.paint.icon(at, icon, PX, faded(text, seen), t.t);
            ui.paint.text(words, name, SIZE, weight, Side::Left, faded(text, seen));
        }
        ui.paint.icon(point(r.right() - 18.0, r.center().y), Icon::Right, 12.0, faded(ui.ink.third, row * seen), 0.0);
        return t;
    }
    if let Some(p) = picture {
        ui.paint.image(Rect::around(at, 18.0, 18.0), p, seen);
    } else if let Some(icon) = icon {
        ui.paint.icon(at, icon, PX, text, t.t);
    }
    ui.paint.text(Rect::new(r.x + WORDS, r.y, r.w - WORDS - 32.0, r.h), name, SIZE, Weight::Medium, Side::Left, text);
    let mark = point(r.right() - 18.0, r.center().y);
    ui.paint.icon(mark, Icon::Right, 12.0, faded(ui.ink.third, (1.0 - k) * seen), 0.0);
    ui.paint.icon(mark, Icon::Down, 12.0, faded(text, k), 0.0);
    t
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::id;

    #[test]
    fn what_begins_with_the_words_comes_first() {
        let all = List::default().and([choice("Bahasa Indonesia", false, 1), choice("Deutsch", false, 2).also("German".into()), choice("Indo", false, 3)]);
        let of = |words: &str| all.sought(words).acts().map(|a| a.what).collect::<Vec<_>>();
        assert_eq!((of("indo"), of(" GERM"), of(""), of("x")), (vec![3, 1], vec![2], vec![1, 2, 3], vec![]));
    }

    /// With its menu gone a pane goes at once, not back into a row that is no more.
    #[test]
    fn a_pane_without_its_menu_goes_with_it() {
        let mut ui = Ui::new(&render::Device::new().unwrap(), (64, 64), 1.0, true).unwrap();
        let (row, to) = (Rect::new(0.0, 0.0, 60.0, 30.0), Rect::new(0.0, 0.0, 60.0, 200.0));
        let mut last = |key, gone: bool| {
            let mut n = 0;
            for i in 0..200 {
                ui.advance(1.0 / 100.0);
                ui.begin();
                let g = match (i < 100, gone) {
                    (true, _) => grow(&ui, key, row, to, true),
                    (_, true) => go(&ui, key, row, to),
                    _ => grow(&ui, key, row, to, false),
                };
                if i >= 100 && g.is_some_and(|g| g.seen > 0.05) {
                    n = i - 99;
                }
                let _ = ui.end();
            }
            n
        };
        let (back, gone) = (last(id("back"), false), last(id("gone"), true));
        assert!(gone <= 14 && gone * 2 < back, "{gone} {back}");
    }

    /// A pane that went back is forgotten: opened again, it comes out of its row where that is now. One that
    /// is still on its way turns around where it is.
    #[test]
    fn a_pane_sets_out_from_its_row_and_from_no_older_place() {
        let mut ui = Ui::new(&render::Device::new().unwrap(), (64, 64), 1.0, true).unwrap();
        let key = id("pane");
        let to = Rect::new(500.0, 500.0, 300.0, 200.0);
        let mut run = |row: Rect, open: bool, frames: usize| {
            (0..frames).fold(None, |_, _| {
                ui.advance(1.0 / 120.0);
                grow(&ui, key, row, to, open).map(|g| g.r)
            })
        };
        let near = |a: Rect, b: Rect, by: f32| (a.x - b.x).abs() < by && (a.y - b.y).abs() < by;
        let (old, new) = (Rect::new(20.0, 20.0, 24.0, 24.0), Rect::new(600.0, 520.0, 24.0, 24.0));
        assert!(near(run(old, true, 120).unwrap(), to, 1.0));
        assert_eq!(run(old, false, 200), None);
        // Its row went somewhere else meanwhile.
        assert_eq!(run(new, false, 2), None);
        assert!(near(run(new, true, 1).unwrap(), new, 3.0));
        let half = run(new, true, 14).unwrap();
        let back = run(new, false, 1).unwrap();
        assert!(near(back, half, 12.0), "{half:?} {back:?}");
        assert!(near(run(new, true, 1).unwrap(), back, 12.0));
    }
}

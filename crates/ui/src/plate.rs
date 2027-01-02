//! The plate behind the row the pointer is on, one for a whole list. On its way to another row the edge in front hurries
//! ahead and the other one trails after it, so that it stretches, and springs back into shape. After sklo, MIT, (c) 2026
//! Pavlo Nekrasov: https://github.com/pavlonekrasov/sklo.

use crate::ink::{Rgba, black, faded, white};
use crate::{Id, Rect, Ui, point};
use render::glass::geometry::Point;
use render::glass::spring::elasticity;
use std::cell::Cell;

/// Response and damping of the edge in front and of the one behind.
const FRONT: (f32, f32) = (0.13, 0.85);
const BACK: (f32, f32) = (0.27, 0.62);
/// On a longer way than this the back keeps up better, or the plate would cover many rows.
const FREE: f32 = 44.0;
/// One that is fainter than this comes up in its new place; any other goes on from where it shows.
const GONE: f32 = 0.3;
/// Past these shares of its length it hardly gives: its edges could pass each other when it turns around.
const LONG: [f32; 2] = [0.85, 1.5];
/// How much slimmer it gets, and the stretch that slims it by two thirds of that.
const PINCH: f32 = 5.0;
const PINCHED: f32 = 16.0;

/// Which way the rows lie beside each other.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Way {
    Down,
    Across,
}

/// The plate of one list for one frame: made before the rows are drawn, and told which of them the pointer is on.
pub struct Plate<'a> {
    ui: &'a Ui,
    key: Id,
    from: Point,
    way: Way,
    on: Cell<Option<Rect>>,
}

// Parts of its key. 0 and 1: its two ends. 2: how long it is at rest. 3: how much of it shows. 4 and 5: where it is across,
// and how thick. 6 to 9: the row it goes to. 10: whether there is one. 11: how loosely the end behind follows, below 0
// where that is the far one.
impl<'a> Plate<'a> {
    /// `from`: the corner its rows are told from, which moves with them.
    pub fn new(ui: &'a Ui, key: Id, from: Point, way: Way) -> Self {
        Self { ui, key, from, way, on: Cell::new(None) }
    }

    /// Where it is now and how much of it shows, if anything.
    pub fn shape(&self) -> Option<(Rect, f32)> {
        let (ui, key) = (self.ui, self.key);
        let on = ui.kept(key, 10) > 0.5;
        let goal = [6, 7, 8, 9].map(|part| ui.kept(key, part));
        let loose = ui.kept(key, 11);
        let seen = ui.spring_from(key, 3, 0.0, if on { 1.0 } else { 0.0 }, 0.14, 1.0).clamp(0.0, 1.0);
        let slow = loose.abs();
        let trails = (FRONT.0 + (BACK.0 - FRONT.0) * slow, FRONT.1 + (BACK.1 - FRONT.1) * slow);
        let [near, far] = if loose < 0.0 { [FRONT, trails] } else { [trails, FRONT] };
        let a = ui.length(key, 0, goal[0], near.0, near.1);
        let b = ui.length(key, 1, goal[0] + goal[1], far.0, far.1);
        let rest = ui.length(key, 2, goal[1], FRONT.0, FRONT.1);
        let (at, thick) = (ui.length(key, 4, goal[2], FRONT.0, 1.0), ui.length(key, 5, goal[3], FRONT.0, 1.0));
        if seen < 0.004 || rest < 1.0 {
            return None;
        }
        let long = soft(b - a, LONG[0] * rest, LONG[1] * rest);
        let slim = PINCH.min(0.12 * thick) * ((long - rest) / PINCHED).tanh();
        let (start, across, thick) = ((a + b - long) / 2.0, at + slim, thick - 2.0 * slim);
        let r = match self.way {
            Way::Down => Rect::new(across, start, thick, long),
            Way::Across => Rect::new(start, across, long, thick),
        };
        Some((r.shifted(self.from.x, self.from.y), seen))
    }

    /// Draws it. In the hand it is lighter below the pointer.
    pub fn draw(&self, radius: f32, fill: Rgba) {
        let Some((r, seen)) = self.shape() else { return };
        let (ui, radius) = (self.ui, radius.min(r.shorter() / 2.0));
        ui.paint.plate(r, radius, faded(fill, seen));
        let held = ui.spring(self.key, 12, if ui.pointer.down && self.ui.kept(self.key, 10) > 0.5 { 1.0 } else { 0.0 }, 0.16, 1.0);
        if let Some(at) = ui.pointer.at.filter(|_| held > 0.01) {
            let light = if ui.white() { white(0.1) } else { black(0.07) };
            ui.paint.glow_in(r, radius, at, 0.62 * r.w, faded(light, held * seen));
        }
    }

    /// The pointer is on this row, or it is lit for another reason. The last one told is the one it goes to.
    pub fn on(&self, r: Rect) {
        self.on.set(Some(r));
    }
}

/// `x`, slower past the ends, and never further beyond them than a third of what is between.
pub fn soft(x: f32, least: f32, most: f32) -> f32 {
    let (inside, room) = (x.clamp(least, most), ((most - least) / 3.0).max(0.001));
    inside + room * (0.55 * (x - inside) / room).tanh()
}

impl Drop for Plate<'_> {
    /// Sets out for the row that was told: it is known only once the rows were drawn.
    fn drop(&mut self) {
        let (ui, key) = (self.ui, self.key);
        if ui.asleep.get() {
            return;
        }
        let was = ui.kept(key, 10) > 0.5;
        let Some(r) = self.on.get() else {
            if was {
                ui.put(key, 10, 0.0);
                ui.go_on(true);
            }
            return;
        };
        let r = r.shifted(-self.from.x, -self.from.y);
        let (start, long, across, thick) = if self.way == Way::Down { (r.y, r.h, r.x, r.w) } else { (r.x, r.w, r.y, r.h) };
        let to = [start, long, across, thick];
        if was && (0..4).all(|n| (ui.kept(key, 6 + n as u8) - to[n]).abs() < 0.01) {
            return;
        }
        ui.put(key, 10, 1.0);
        (0..4).for_each(|n| ui.put(key, 6 + n as u8, to[n]));
        if ui.spring_now(key, 3) < GONE || ui.still {
            let at = [start, start + long, long];
            (0..3).for_each(|n| ui.put(key, n as u8, at[n]));
            ui.put(key, 4, across);
            ui.put(key, 5, thick);
            ui.put(key, 11, 0.0);
        } else {
            let far = start + long / 2.0 - (ui.spring_now(key, 0) + ui.spring_now(key, 1)) / 2.0;
            let loose = elasticity().min(1.0) * (FREE / far.abs().max(1.0)).min(1.0);
            ui.put(key, 11, if far < 0.0 { -loose } else { loose });
        }
        ui.go_on(true);
    }
}

/// A box told from nowhere else, for a list that does not move.
pub const STILL: Point = point(0.0, 0.0);

#[cfg(test)]
mod tests {
    use super::*;
    use crate::id;

    /// It comes up where the pointer is, stretches on its way to the next row, and is as long as that in the end.
    #[test]
    fn it_stretches_to_the_next_row_and_comes_to_rest() {
        let mut ui = Ui::new(&render::Device::new().unwrap(), (300, 300), 1.0, true).unwrap();
        let row = |n: usize| Rect::new(10.0, 10.0 + 40.0 * n as f32, 200.0, 38.0);
        let mut frame = |on: Option<usize>| {
            ui.advance(1.0 / 120.0);
            ui.begin();
            let shape = {
                let plate = Plate::new(&ui, id("rows"), STILL, Way::Down);
                if let Some(n) = on {
                    plate.on(row(n));
                }
                plate.shape()
            };
            (shape, ui.end().unwrap())
        };
        frame(Some(0));
        let first = frame(Some(0)).0.expect("it is on its way");
        assert!((first.0.y - 10.0).abs() < 0.01 && first.1 < 0.5, "it does not come from elsewhere: {first:?}");
        (0..100).for_each(|_| _ = frame(Some(0)));
        let longest = (0..20).filter_map(|_| frame(Some(1)).0).map(|s| s.0.h).fold(0.0, f32::max);
        assert!(longest > 46.0 && longest < 60.0, "{longest}");
        let last = (0..200).map(|_| frame(Some(1))).last().unwrap();
        assert!(!last.1, "it rests");
        assert_eq!(last.0.unwrap().0, row(1));
        let gone = (0..200).map(|_| frame(None)).last().unwrap();
        assert!(gone.0.is_none() && !gone.1);
    }
}

//! The pane at the side of a window, one for every window that has one: a sheet of glass that slides in from the side
//! and out again, and the page beside it takes the room. After sklo, MIT, (c) 2026 Pavlo Nekrasov:
//! https://github.com/pavlonekrasov/sklo.

use crate::ink::faded;
use crate::plate::{Plate, Way};
use crate::{Icon, Id, Rect, Side, Ui, Weight, id, point};
use render::glass::board::Pane;
use render::glass::recipe::Recipe;

/// Between it and the edge of the window, and its corner.
pub const GAP: f32 = 6.0;
/// Its corners and those of the window have the same middle.
const ROUND: f32 = render::WINDOW_ROUND - GAP;
/// A row, and its corner.
const ROW: f32 = 18.0;
/// The button it comes out of, where it stands alone, and how much room that takes at the head of the page.
const BUTTON: f32 = 40.0;
const HEAD: f32 = 52.0;
/// How it comes and how it goes.
const COME: (f32, f32) = (0.42, 0.86);
const GO: (f32, f32) = (0.36, 1.0);

// Parts of its key. 0: how much of it is gone. 2: 1 while it is put away.
fn key() -> Id {
    id("sidebar")
}

/// Whether it is put away, or on its way there.
pub fn folded(ui: &Ui) -> bool {
    ui.kept(key(), 2) > 0.5
}

/// Puts it away, or brings it back. `now`: as if it had always been so.
pub fn fold(ui: &Ui, away: bool, now: bool) {
    let goal = if away { 1.0 } else { 0.0 };
    ui.put(key(), 2, goal);
    if now || ui.still {
        ui.put(key(), 0, goal);
    }
    ui.go_on(true);
}

/// How much of it is gone: 0 while it stands there, 1 without it.
pub fn gone(ui: &Ui) -> f32 {
    ui.spring_now(key(), 0).clamp(0.0, 1.0)
}

/// Where the page begins beside one that is `wide`, and how far in its first line does, which has the button before it.
pub fn beside(ui: &Ui, wide: f32) -> f32 {
    wide * (1.0 - gone(ui))
}

pub fn head(ui: &Ui) -> f32 {
    HEAD * gone(ui)
}

/// Where its button is: nothing there drags the window.
pub fn button(ui: &Ui, wide: f32, y: f32) -> Rect {
    if folded(ui) { Rect::around(point(8.0 + BUTTON / 2.0, y), BUTTON, BUTTON) } else { Rect::around(point(wide - GAP - 25.0, 40.0), 36.0, 36.0) }
}

/// Moves it on by a frame. Before anything is placed beside it.
pub fn step(ui: &Ui) {
    let goal = ui.kept(key(), 2);
    let way = if goal > 0.5 { GO } else { COME };
    ui.spring(key(), 0, goal, way.0, way.1);
}

/// Draws it, `wide` with its gaps, with its name and what it holds. `y`: how far down the middle of its button is while
/// that stands alone. True when it was put away or brought back.
pub fn draw(ui: &Ui, wide: f32, y: f32, name: &str, contents: impl FnOnce()) -> bool {
    let high = ui.board.bounds().h;
    let out = point(8.0 + BUTTON / 2.0, y);
    let here = 1.0 - ui.spring_now(key(), 0);
    // The whole sheet goes out at the side and comes in from there, with all that is on it, as the page moves.
    let by = -wide * (1.0 - here);
    let whole = Rect::new(GAP, GAP, wide - 2.0 * GAP, high - 2.0 * GAP);
    let r = whole.shifted(by, 0.0);
    if here > 0.0 {
        if let Some(ground) = &*ui.ground.borrow() {
            ui.paint.pictured(r, ROUND, ground, 1.0);
        }
        let _ = ui.board.pane(&Pane { look: Recipe::sheet(ui.tone()), ..Pane::new(r, ROUND, ui.tone()) });
        let all = || {
            contents();
            let room = Rect::new(28.0, 22.0, whole.right() - 28.0 - 50.0, 36.0);
            let size = (20.0 * room.w / ui.paint.width(name, 20.0, Weight::Bold).max(1.0)).clamp(15.0, 20.0);
            ui.paint.text(room, name, size, Weight::Bold, Side::Left, ui.ink.text);
        };
        if by.abs() < 0.01 {
            all();
        } else {
            // On its way it takes no press.
            let asleep = ui.asleep.replace(true);
            ui.paint.aside(by, all);
            ui.asleep.set(asleep);
        }
    }
    // Its button goes with it as far as its own place, and stays there, on glass of its own.
    let at = point(later(r.right() - 25.0, out.x), 40.0 + (out.y - 40.0) * (1.0 - here.clamp(0.0, 1.0)));
    let alone = (1.0 - here / 0.45).clamp(0.0, 1.0);
    let knob = Rect::around(at, 36.0, 36.0);
    let touch = ui.touch(key().with("button"), if folded(ui) { Rect::around(at, BUTTON, BUTTON) } else { knob });
    if alone > 0.0 {
        let drop = Rect::around(at, BUTTON, BUTTON);
        let shape = if here <= 0.0 { ui.give(key().with("button"), &touch, drop) } else { drop };
        let light = ui.light(key().with("light"), shape);
        let _ = ui.board.pane(&Pane { light, opacity: alone * alone * (3.0 - 2.0 * alone), ..Pane::new(shape, shape.shorter() / 2.0, ui.tone()) });
    }
    ui.paint.disc(at, 18.0, faded(ui.ink.plate, touch.wash));
    ui.paint.icon(at, Icon::Rail, 19.0 + touch.flex() * 2.0, ui.ink.text, touch.t);
    ui.hint(&touch, if folded(ui) { "Show the sidebar" } else { "Hide the sidebar" }, knob);
    if touch.clicked {
        fold(ui, !folded(ui), false);
    }
    touch.clicked
}

/// The larger of two, rounded where they meet, so that what follows one and then the other does so without a jolt.
fn later(a: f32, b: f32) -> f32 {
    const SOFT: f32 = 24.0;
    let t = (0.5 + 0.5 * (a - b) / SOFT).clamp(0.0, 1.0);
    b + (a - b) * t + SOFT * t * (1.0 - t)
}

/// The title of a group of rows.
pub fn title(ui: &Ui, r: Rect, words: &str) {
    ui.paint.text(r, words, 13.0, Weight::Bold, Side::Left, faded(ui.ink.text, 0.62));
}

/// The plate behind the row the pointer is on, in what is scrolled `off` DIPs, and another for what stays at the foot.
pub fn plate(ui: &Ui, off: f32) -> Plate<'_> {
    laid(ui, "plate", off)
}

pub fn foot(ui: &Ui) -> Plate<'_> {
    laid(ui, "foot", 0.0)
}

fn laid<'a>(ui: &'a Ui, name: &str, off: f32) -> Plate<'a> {
    let plate = Plate::new(ui, key().with(name), point(0.0, -off), Way::Down);
    plate.draw(ROW, faded(ui.ink.plate, 0.6));
    plate
}

/// The ink of a row's icon: quiet, and in the accent where the row is the chosen one.
pub fn ink(ui: &Ui, row: Id, here: bool) -> crate::ink::Rgba {
    crate::ink::mixed(ui.ink.second, ui.ink.accent, ui.spring(row, 20, if here { 1.0 } else { 0.0 }, 0.2, 1.0).clamp(0.0, 1.0))
}

/// Behind the row that is chosen, as much of it as `seen`.
pub fn chosen(ui: &Ui, r: Rect, seen: f32) {
    ui.paint.plate(r, ROW.min(r.h / 2.0), faded(ui.ink.plate, 1.25 * seen));
}

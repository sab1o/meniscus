//! The controls every surface shares. All of them give under the pointer and spring back.

use crate::ink::{Rgba, WHITE, black, faded, mixed, white};
use crate::paint::{Side, Weight};
use crate::pen::{ALL, Icon};
use crate::plate::{Plate, Way, soft};
use crate::touch::{Id, Touch, Ui, id};
use render::glass::board::Pane;
use render::glass::geometry::{Point, Rect, point};
use render::glass::recipe::{Recipe, Thumb, Tone};
use render::glass::spring::elasticity;

/// A round glass button.
pub fn orb(ui: &Ui, name: &str, at: Point, size: f32, icon: Icon) -> Touch {
    let r = Rect::around(at, size, size);
    let touch = ui.touch(id(name), r);
    let look = Recipe::panel(ui.tone());
    if ui.turns(id(name), r, touch.clicked, Some(look), move |ui, r| ui.paint.icon(r.center(), icon, size * 0.42, ui.ink.text, 0.0)) {
        return touch;
    }
    let light = ui.light(id(name).with("light"), r);
    let r = ui.give(id(name), &touch, r);
    let _ = ui.board.pane(&Pane { look, light, ..Pane::new(r, r.shorter() / 2.0, ui.tone()) });
    ui.paint.plate(r, r.w, faded(if ui.white() { white(0.1) } else { black(0.05) }, touch.wash));
    ui.paint.icon(r.center(), icon, size * 0.42 + touch.flex() * 2.0, ui.ink.text, touch.t);
    touch
}

/// A small round glass button that lies on another one at `r`, `seen` so far: what is beneath shows through,
/// bent at its rim. It is drawn after all it lies on, so it was touched before: see [`Ui::touch`].
pub fn bead(ui: &Ui, touch: &Touch, r: Rect, icon: Icon, seen: f32) {
    let r = r.grown(touch.flex() * 1.5 + touch.wash);
    let look = Recipe::panel(ui.tone());
    let _ = ui.board.pane(&Pane { look, opacity: seen, ..Pane::new(r, r.shorter() / 2.0, ui.tone()) });
    ui.paint.disc(r.center(), r.shorter() / 2.0, faded(ui.ink.hover, 2.0 * touch.wash * seen));
    ui.paint.icon(r.center(), icon, r.shorter() * 0.55, faded(ui.ink.text, seen), touch.t);
}

/// A round button on glass that lies there already: `px` of an icon on a ground of its own, or on none until the pointer
/// comes to it. `seen`: how much of it is there.
pub fn round(ui: &Ui, id: Id, r: Rect, icon: (Icon, f32), fill: Rgba, seen: f32) -> Touch {
    let touch = if seen > 0.02 { ui.touch(id, r) } else { Default::default() };
    knob(ui, id, &touch, r, icon, fill, seen);
    touch
}

/// A round drop of glass that lies on a card, `px` of an icon on it: the card shows through it, bent at its rim. `rest`:
/// how much of it is there while nobody touches it; under the pointer it is all there. Held it swells by a little only and
/// its rim bends more, so that it never runs into what stands beside it.
pub fn drop(ui: &Ui, id: Id, r: Rect, (icon, px): (Icon, f32), rest: f32) -> Touch {
    const GROWS: f32 = 0.1;
    let touch = ui.touch(id, r);
    let given = ui.give(id, &touch, r);
    let most = GROWS * r.w;
    let size = |is: f32| r.w + soft(is - r.w, -most, most);
    let away = given.center() - r.center();
    let now = Rect::around(r.center() + point(soft(away.x, -most, most), soft(away.y, -most, most)), size(given.w), size(given.h));
    let there = rest + (1.0 - rest) * touch.wash.clamp(0.0, 1.0);
    // Part 29: how much of it is glass: a picture that is carried along has none, and it comes back softly.
    let solid = ui.flat.get() || ui.asleep.get();
    if solid {
        ui.put(id, 29, 0.0);
    }
    let glass = if solid { 0.0 } else { ui.spring(id, 29, 1.0, 0.25, 1.0).clamp(0.0, 1.0) };
    tile(ui, now, now.h / 2.0, ui.ink.fill, there * (1.0 - glass));
    if glass * there > 0.01 {
        let all = Recipe::panel(ui.tone());
        let held = touch.flex().clamp(0.0, 1.0);
        let look = Recipe { frost: 0.0, regular: 0.12 * all.regular, bezel: 1.5 * all.bezel, shine: 1.5, refraction: all.refraction * (1.5 + 0.5 * held), ..all };
        let light = ui.light(id.with("light"), now);
        let _ = ui.board.pane(&Pane { look, light, opacity: glass * there, ..Pane::new(now, now.shorter() / 2.0, ui.tone()) });
    }
    symbol(ui, id, now.center(), icon, px * now.w / r.w.max(1.0), ui.ink.text, touch.t, false);
    touch
}

/// The same for one that lies on something else, which is asked after it.
pub fn knob(ui: &Ui, id: Id, touch: &Touch, r: Rect, (icon, px): (Icon, f32), fill: Rgba, seen: f32) {
    let now = pressed(ui, id, touch, r, fill, seen);
    symbol(ui, id, now.center(), icon, px * now.w / r.w.max(1.0), faded(ui.ink.text, seen), touch.t, false);
}

/// The round cross on the picture of something that can be closed, `seen` so far: it turns red under the pointer (`over`).
/// The picture itself is what is touched.
pub fn cross(ui: &Ui, id: Id, at: Point, size: f32, over: bool, seen: f32) {
    let red = ui.spring(id, 28, if over { 1.0 } else { 0.0 }, 0.2, 1.0).clamp(0.0, 1.0);
    let size = size * (0.7 + 0.3 * seen + 0.08 * red);
    if seen > 0.01 {
        ui.paint.disc(at, size / 2.0, faded(mixed(black(0.55), ui.ink.red, red), seen));
        ui.paint.icon(at, Icon::Close, 0.42 * size, faded(WHITE, seen), 0.0);
    }
}

/// The icon of a button that may have another one the next time: the old one draws back, and the new one comes up.
/// `bold`: as [`crate::paint::Paint::bold`].
#[allow(clippy::too_many_arguments)]
pub fn symbol(ui: &Ui, id: Id, at: Point, icon: Icon, px: f32, ink: Rgba, t: f32, bold: bool) {
    // Part 25: which it is, counted from 1. 26: which it was. 27: how much of the new one is there.
    let (is, now) = (ui.kept(id, 25), icon as u8 as f32 + 1.0);
    if is != now {
        ui.put(id, 26, is);
        ui.put(id, 25, now);
        ui.put(id, 27, if is == 0.0 { 1.0 } else { 0.0 });
    }
    let new = ui.spring(id, 27, 1.0, 0.3, 1.0).clamp(0.0, 1.0);
    let size = |k: f32| px * (0.5 + 0.5 * k);
    let draw = |icon, size, ink, t| if bold { ui.paint.bold(at, icon, size, ink, t) } else { ui.paint.icon(at, icon, size, ink, t) };
    if new < 0.5
        && let Some(old) = ALL.get((ui.kept(id, 26) - 1.0).max(0.0) as usize)
    {
        draw(*old, size(1.0 - new), faded(ink, 1.0 - 2.0 * new), 0.0);
    }
    draw(icon, size(new), faded(ink, 2.2 * new - 0.6), t);
}

/// Where a search field has its words now, and what was done to it.
pub struct Finder {
    pub field: Rect,
    pub words: Rect,
    pub touch: Touch,
    /// The drop beside it was clicked: done with searching.
    pub stop: bool,
}

/// A field to search with, `r` in all. While it is in use (`live`) a drop with a cross grows out of its end, and it makes
/// room for that. `glass`: on a page it is made of glass; on glass it is a lighter place in it.
pub fn finder(ui: &Ui, id: Id, r: Rect, live: bool, glass: bool) -> Finder {
    const GAP: f32 = 8.0;
    /// How far apart the two still hang together on the way.
    const NECK: f32 = 22.0;
    let way = ui.spring(id, 30, if live { 1.0 } else { 0.0 }, 0.44, if live { 0.72 } else { 0.9 }).max(0.0);
    let (open, ramp) = (way.min(1.0), |from: f32, to: f32| ((way - from) / (to - from)).clamp(0.0, 1.0));
    let round = r.h / 2.0;
    // It lies in the end of the field: that draws back from it, and the two come apart or run together again.
    let apart = way * (r.h + GAP);
    let field = Rect { w: r.w - apart, ..r };
    // As high as the field from the start: that keeps its round end until the two hang by a neck.
    let size = r.h;
    let cross = Rect::around(point(r.right() - round, r.center().y), size, size);
    let neck = ramp(0.0, 0.3) * (1.0 - ramp(0.72, 0.98));
    let gap = cross.x - field.right();
    let joined = neck * NECK > gap;
    let stop = ui.touch(id.with("stop"), if live && open > 0.5 { cross } else { Rect::default() });
    let cross = if joined { cross } else { ui.give(id.with("stop"), &stop, cross) };
    let touch = ui.touch(id, field);
    let glass = glass && !ui.flat.get() && !ui.asleep.get();
    let light = ui.light(id.with("light"), field);
    // What the pointer does to the field shows on all that is one with it, and wears off where the drop has parted.
    let pane = |r: Rect, wash: f32| {
        let mut pane = Pane::new(r, r.shorter() / 2.0, ui.tone());
        let (over, [r, g, b, a]) = (faded(ui.ink.hover, wash), pane.look.tint);
        let all = over[3] + a * (1.0 - over[3]);
        let mixed = |over_: f32, c: f32| (over_ * over[3] + c * a * (1.0 - over[3])) / all.max(0.001);
        pane.look.tint = [mixed(over[0], r), mixed(over[1], g), mixed(over[2], b), all];
        pane
    };
    // From where they part on, the drop loses what it had from the field, in its own time.
    let parted = ui.spring(id, 32, if live && !joined && apart > round { 0.0 } else { 1.0 }, if live { 0.5 } else { 0.16 }, 1.0).clamp(0.0, 1.0);
    // One inside the other is the field alone.
    if apart + size / 2.0 <= round + 0.3 {
        if glass {
            let _ = ui.board.pane(&Pane { light, ..pane(field, touch.wash) });
        } else {
            tile(ui, field, round, ui.ink.fill, 1.0);
            ui.paint.plate(field, round, faded(ui.ink.hover, touch.wash));
        }
    } else if joined {
        if glass {
            let _ = ui.board.pane(&Pane { light, other: Some((cross, size / 2.0)), melt: NECK * neck, ..pane(field, touch.wash) });
        } else {
            // As thick as the two are where they meet, and some more: the last of it is a thread.
            let small = size / 2.0;
            let x = (apart * apart + round * round - small * small) / (2.0 * apart.max(0.01));
            let meet = if gap < 0.0 { (round * round - x * x).max(0.0).sqrt().min(small) } else { 0.0 };
            let hangs = ((NECK * neck - gap) / (NECK + 4.0)).clamp(0.0, 1.0);
            let waist = meet + (small - meet) * 0.8 * hangs;
            ui.paint.joined(field, cross, waist, ui.ink.fill, rim(ui, ui.ink.fill));
            ui.paint.joined(field, cross, waist, faded(ui.ink.hover, touch.wash), [0.0; 4]);
        }
    } else {
        let left = touch.wash * parted;
        for (r, light, wash) in [(field, light, touch.wash), (cross, ui.light(id.with("stop"), cross), left)] {
            if glass {
                let _ = ui.board.pane(&Pane { light, ..pane(r, wash) });
            } else {
                tile(ui, r, r.shorter() / 2.0, ui.ink.fill, 1.0);
                ui.paint.plate(r, r.shorter() / 2.0, faded(ui.ink.hover, wash));
            }
        }
    }
    let seen = ramp(0.45, 0.9);
    if seen > 0.0 {
        ui.paint.disc(cross.center(), cross.shorter() / 2.0, faded(ui.ink.hover, stop.wash * seen));
        ui.paint.icon(cross.center(), Icon::Close, cross.h * 0.32 * (0.6 + 0.4 * seen), faded(ui.ink.text, seen), stop.t);
    }
    // It steps back for the words, and is in the middle of a field that is as wide as high.
    let icon = r.h * 0.45 * (1.0 - 0.12 * open);
    ui.paint.icon(point(field.x + round, r.center().y), Icon::Search, icon, mixed(ui.ink.second, ui.ink.text, open), touch.t);
    let left = r.h + 1.0;
    Finder { field, words: Rect::new(field.x + left, r.y, (field.w - left - 14.0).max(0.0), r.h), touch, stop: stop.clicked }
}

/// The one mark a row of buttons has: a plate that lies under the one the pointer is on and glides to the next, and lifts
/// off as a droplet in the hand. There it goes wherever the pointer does along the row, and the button it is let go of over
/// is the one that is clicked; too far away it shrinks and is gone. Draw the icons after this, and then what it gives.
pub fn mark(ui: &Ui, me: Id, r: Rect, step: f32, touches: &mut [Touch]) -> Droplet {
    // Part 10: whether it was in the hand.
    let (held, was) = (touches.iter().any(|t| t.held), ui.kept(me, 10) > 0.5);
    ui.put(me, 10, if held { 1.0 } else { 0.0 });
    let inside = |r: Rect, p: Point| p.x >= r.x && p.x < r.right() && p.y >= r.y && p.y < r.bottom();
    let below = |far: f32| ui.pointer.at.filter(|p| inside(r.grown(far), *p)).map(|p| (((p.x - r.x - 4.0) / step).max(0.0) as usize).min(touches.len() - 1));
    let on = if held { below(16.0) } else { touches.iter().position(|t| t.hover) };
    if was && ui.pointer.released && let Some(i) = below(0.0) && !touches[i].clicked {
        touches[i].clicked = true;
        ui.clicked.set(Rect::new(r.x + 4.0 + step * i as f32, r.y, step, r.h));
    }
    let plate = Plate::new(ui, me.with("plate"), r.origin(), Way::Across);
    if let Some(i) = on {
        plate.on(Rect::new(r.x + 4.0 + step * i as f32, r.y + 4.0, step, r.h - 8.0));
    }
    let lift = lifted(ui, me, held && on.is_some(), CHOICE);
    let Some((now, seen)) = plate.shape() else { return Droplet(None) };
    let body = Body { kind: Thumb::Mark, rest: (now.w, now.h), most: (now.w + 16.0, now.h + 16.0), solid: ui.ink.plate, seen };
    let at = body.place(ui, me, now.center(), lift);
    body.under(ui, at, lift);
    Droplet(Some((body, at, lift)))
}

/// A droplet over a row of buttons, which bends what was drawn before it.
#[must_use]
pub struct Droplet(Option<(Body, Rect, f32)>);

impl Droplet {
    pub fn draw(self, ui: &Ui) {
        if let Some((body, at, lift)) = self.0 {
            body.over(ui, at, lift);
        }
    }
}

/// The buttons of a window in one glass capsule, or others with no names. Gives the one that was clicked.
pub fn bar(ui: &Ui, name: &str, r: Rect, icons: &[Icon]) -> Option<Icon> {
    let called = |i: &Icon| match i {
        Icon::Min => "Minimize",
        Icon::Max => "Maximize",
        Icon::Restore => "Restore",
        Icon::Close => "Close",
        _ => "",
    };
    let all: Vec<_> = icons.iter().map(|i| (*i, called(i))).collect();
    capsule(ui, name, r, &all, 13.0)
}

/// Tools in one glass capsule, each with its name.
pub fn bar_of(ui: &Ui, name: &str, r: Rect, tools: &[(Icon, &str)]) -> Option<Icon> {
    capsule(ui, name, r, tools, 19.0)
}

fn capsule(ui: &Ui, name: &str, r: Rect, icons: &[(Icon, &str)], size: f32) -> Option<Icon> {
    let _ = ui.board.pane(&Pane::new(r, r.h / 2.0, ui.tone()));
    cells(ui, name, r, icons, size).1
}

/// The same row on glass that lies there already, beside other things. Gives what the pointer does to each, too.
pub fn row(ui: &Ui, name: &str, r: Rect, tools: &[(Icon, &str)]) -> (Vec<Touch>, Option<Icon>) {
    cells(ui, name, r, tools, 19.0)
}

fn cells(ui: &Ui, name: &str, r: Rect, icons: &[(Icon, &str)], size: f32) -> (Vec<Touch>, Option<Icon>) {
    let step = (r.w - 8.0) / icons.len() as f32;
    let cell = |i: usize| Rect::new(r.x + 4.0 + step * i as f32, r.y, step, r.h);
    let mut touches: Vec<Touch> = (0..icons.len()).map(|i| ui.touch(id((name, i)), cell(i))).collect();
    let drop = mark(ui, id((name, "mark")), r, step, &mut touches);
    let mut clicked = None;
    for (i, (icon, says)) in icons.iter().enumerate() {
        let (cell, touch) = (cell(i), &touches[i]);
        if !says.is_empty() {
            ui.hint(touch, says, cell);
        }
        // A number needs some room to be read, and dots are small.
        let size = if matches!(icon, Icon::Back10 | Icon::On10) { size + 3.0 } else if *icon == Icon::Dots { size.max(18.0) } else { size };
        let own = *icon;
        if !ui.turns(id((name, i)), Rect::around(cell.center(), 36.0, 36.0), touch.clicked, None, move |ui, r| ui.paint.icon(r.center(), own, size, ui.ink.text, 0.0)) {
            symbol(ui, id((name, i)).with("icon"), cell.center(), own, size * (1.0 + 0.12 * touch.flex()), ui.ink.text, touch.t, false);
        }
        if touch.clicked {
            clicked = Some(*icon);
        }
    }
    drop.draw(ui);
    (touches, clicked)
}

/// How much of a glass thumb is there. Its rim and its shadow go with the last of its height: nothing
/// is left to vanish once it lies flat.
pub fn landing(lift: f32) -> f32 {
    let t = (lift / 0.6).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// How a thumb lifts off and how it lands: the drop of a switch or a slider, and the one of a choice.
type Lift = [(f32, f32); 2];
const DROP: Lift = [(0.27, 0.625), (0.5, 0.7)];
const CHOICE: Lift = [(0.25, 1.0), (0.25, 1.0)];
/// However short the tap, it is off the ground for this long.
const ALOFT: f32 = 0.22;

/// How far a thumb is lifted: 0 at rest, 1 in the hand, and a little past that as it is taken.
fn lifted(ui: &Ui, id: Id, held: bool, [up, down]: Lift) -> f32 {
    // Part 1: how far. 2: for how long it still stays there. 3: whether it was held.
    let left = if held && ui.kept(id, 3) < 0.5 { ALOFT } else { (ui.kept(id, 2) - ui.dt()).max(0.0) };
    ui.put(id, 2, left);
    ui.put(id, 3, if held { 1.0 } else { 0.0 });
    ui.go_on(left > 0.0);
    let (goal, (response, damping)) = if held || left > 0.0 { (1.0, up) } else { (0.0, down) };
    ui.spring_from(id, 1, 0.0, goal, response, damping).clamp(0.0, 1.15)
}

/// A solid shape that turns to glass as it is lifted, and grows from `rest` to `most`.
struct Body {
    kind: Thumb,
    rest: (f32, f32),
    most: (f32, f32),
    solid: Rgba,
    /// How much of it all is there.
    seen: f32,
}

impl Body {
    const WHITE: Self = Self { kind: Thumb::Slider, rest: (37.0, 24.0), most: (57.4, 37.2), solid: WHITE, seen: 1.0 };

    /// All of it, where nothing is printed on it.
    fn draw(&self, ui: &Ui, id: Id, at: Point, lift: f32) {
        let r = self.place(ui, id, at, lift);
        self.over(ui, r, lift);
        self.under(ui, r, lift);
    }

    fn glass(ui: &Ui, lift: f32) -> f32 {
        if ui.asleep.get() || ui.flat.get() { 0.0 } else { lift.min(1.0) }
    }

    /// Where it is with its middle `at`. A thumb is longer and flatter the faster it goes; a mark gets longer as it sets
    /// off and flatter as it brakes.
    fn place(&self, ui: &Ui, id: Id, at: Point, lift: f32) -> Rect {
        let (rest, most, glass) = (self.rest, self.most, Self::glass(ui, lift));
        let (w, h) = (rest.0 + (most.0 - rest.0) * lift, rest.1 + (most.1 - rest.1) * lift);
        // Part 4: where it is, followed. 5: its speed until now. 6: how that changes. 7 to 9: what comes of it.
        if glass < 0.1 {
            ui.put(id, 4, at.x);
        }
        ui.spring(id, 4, at.x, 0.1, 1.0);
        let speed = ui.speed(id, 4);
        if self.kind != Thumb::Mark {
            let v = (speed.abs() / 1100.0).tanh() * 0.2 * elasticity() * glass;
            return Rect::around(at, w / (1.0 - 0.75 * v), h * (1.0 - 0.25 * v));
        }
        let (was, dt) = (ui.kept(id, 5), ui.dt().max(0.001));
        ui.put(id, 5, if glass < 0.1 { 0.0 } else { speed });
        let push = if glass < 0.1 { 0.0 } else { (speed.abs() - was.abs()) / dt / 2500.0 };
        let flex = |side: f32, by: f32| {
            let (least, most) = ((1.0 - 100.0 / side).max(0.75), (1.0 + 100.0 / side).min(1.15));
            soft(1.0 + (if by > 0.0 { most - 1.0 } else { 1.0 - least }) * by, least, most) - 1.0
        };
        // A small one bends less.
        let amount = glass * elasticity() * (0.5 + 0.5 * ((rest.1 - 20.0) / 32.0).clamp(0.0, 1.0));
        let long = ui.spring(id, 7, amount * flex(w.max(1.0), push), 0.3, 0.7);
        let flat = ui.spring(id, 8, amount * flex(h.max(1.0), -push), 0.3, 0.7);
        Rect::around(at, w * (1.0 + long), h * (1.0 + flat))
    }

    /// The solid shape it is at rest: below what stands on it.
    fn under(&self, ui: &Ui, r: Rect, lift: f32) {
        let solid = 1.0 - Self::glass(ui, lift);
        ui.paint.plate(r, r.h / 2.0, faded(self.solid, solid * self.seen));
        // On a page it needs a line around it to be seen in the light.
        if ui.tone() == Tone::Page && !ui.dark() && self.kind != Thumb::Mark {
            ui.paint.ring(r, r.h / 2.0, 1.0, faded(black(0.16), solid));
        }
    }

    /// The glass it is in the hand: all that was drawn before shows through it, bent.
    fn over(&self, ui: &Ui, r: Rect, lift: f32) {
        let glass = Self::glass(ui, lift);
        if glass > 0.0 {
            let look = Recipe::lens(ui.tone(), self.kind, glass);
            let _ = ui.board.pane(&Pane { look, opacity: landing(glass) * self.seen, ..Pane::new(r, r.shorter() / 2.0, ui.tone()) });
        }
    }
}

/// How far something goes along that is drawn `over` its end: less and less, and never further than `most`.
fn drawn(over: f32, most: f32) -> f32 {
    over / (1.0 + over.abs() / most)
}

/// A switch: a drop that rolls to the other end of its well, or is carried there. True when it was flipped.
pub fn switch(ui: &Ui, id: Id, middle: Point, on: bool, row: Rect) -> bool {
    let touch = ui.touch(id, row);
    let well = Rect::around(middle, 63.0, 28.0);
    let goal = if on { 1.0 } else { 0.0 };
    // Part 0: where it was taken hold of. 1: where the drop was then. 2: whether it is carried, not tapped.
    let (grab, most) = (id.with("grab"), 22.0);
    let pointer = ui.pointer.at.map(|p| p.x);
    if touch.held && ui.pointer.pressed && let Some(p) = pointer {
        ui.put(grab, 0, p);
        ui.put(grab, 1, goal);
        ui.put(grab, 2, 0.0);
    }
    let (began, was) = (ui.kept(grab, 0), ui.kept(grab, 1));
    let mut carried = ui.kept(grab, 2) > 0.5;
    if touch.held && !carried && pointer.is_some_and(|p| (p - began).abs() > 3.0) {
        carried = true;
        ui.put(grab, 2, 1.0);
    }
    let place = pointer.filter(|_| carried && ui.holds(id)).map(|p| (was + (p - began) / most).clamp(0.0, 1.0));
    let to = place.unwrap_or(goal);
    let x = ui.spring(id, 3, to, if place.is_some() { 0.08 } else { 0.3 }, if place.is_some() { 1.0 } else { 0.75 });
    let tint = ui.spring(id, 4, if place.is_some() { to.round() } else { goal }, 0.3, 1.0);
    ui.paint.plate(well, 14.0, mixed(ui.ink.well, ui.ink.green, tint));
    let at = point(well.x + 20.5 + 22.0 * x, middle.y);
    let lift = lifted(ui, id.with("thumb"), touch.held, DROP);
    Body { kind: Thumb::Switch, most: (58.0, 38.3), ..Body::WHITE }.draw(ui, id.with("thumb"), at, lift);
    match place {
        // Let go of anywhere: it stays at the end it is nearer to.
        Some(at) if ui.pointer.released => (at > 0.5) != on,
        Some(_) => false,
        None => touch.clicked,
    }
}

/// A choice of a few. Gives the new one.
pub fn segmented(ui: &Ui, id: Id, r: Rect, items: &[&str], chosen: usize) -> Option<usize> {
    ui.paint.plate(r, r.h / 2.0, ui.ink.groove);
    choice(ui, id, r, items.len(), chosen, 3.0, ui.ink.thumb, |i, cell, zoom, ink| {
        ui.paint.text(cell, items[i], 14.0 * zoom, Weight::Medium, Side::Middle, faded(ui.ink.text, ink));
    })
}

/// The thumb of a choice of `n` in `r`, `gap` from its edge: it can be tapped to another place, or carried there, and
/// shows what it lies on larger and stronger. `face` draws one in its cell, so much larger, and how strong it is there.
#[allow(clippy::too_many_arguments)]
pub fn choice(ui: &Ui, id: Id, r: Rect, n: usize, chosen: usize, gap: f32, solid: Rgba, face: impl Fn(usize, Rect, f32, f32)) -> Option<usize> {
    let step = r.w / n as f32;
    let middle = |i: usize| r.x + step * (i as f32 + 0.5);
    let touch = ui.touch(id, r);
    let pointer = ui.pointer.at.map_or(middle(chosen), |p| p.x);
    let near = |x: f32| (((x - r.x) / step).max(0.0) as usize).min(n - 1);
    // Carried only when it was the thumb itself that was picked up.
    let grab = id.with("grab");
    if touch.held && ui.pointer.pressed {
        ui.put(grab, 0, if near(pointer) == chosen { pointer - middle(chosen) } else { 1e6 });
    }
    let off = ui.kept(grab, 0);
    let carried = ui.holds(id) && off.abs() < step;
    let held = carried && touch.held;
    let goal = if held {
        let end = (pointer - off).clamp(middle(0), middle(n - 1));
        end + drawn(0.55 * (pointer - off - end), 12.0)
    } else {
        middle(chosen)
    };
    // Kept from the control's own edge: its panel may be on the move.
    let x = r.x + ui.spring(id, 5, goal - r.x, if carried { 0.15 } else { 0.4 }, if carried { 0.86 } else { 0.85 });
    // It is lifted in the hand, and on its way to another place. Then it lies over the words, and they are larger and
    // bent in it.
    let (thumb, at) = (id.with("thumb"), point(x, r.center().y));
    let lift = lifted(ui, thumb, held || (goal - x).abs() > 8.0, CHOICE);
    let rest = (step - 2.0 * gap, r.h - 2.0 * gap);
    let body = Body { kind: Thumb::Mark, rest, most: (rest.0 + 16.0, rest.1 + 16.0), solid, seen: 1.0 };
    let drop = body.place(ui, thumb, at, lift);
    body.under(ui, drop, lift);
    let cell = |i: usize| Rect::new(r.x + step * i as f32, r.y, step, r.h);
    let over = |i: usize| ui.spring(id.with(("over", i)), 0, if touch.hover && !carried && i == near(pointer) { 1.0 } else { 0.0 }, 0.18, 1.0);
    let faint: Vec<f32> = (0..n).map(|i| 0.72 + 0.21 * over(i)).collect();
    if lift < 0.001 && (goal - x).abs() < 0.5 {
        (0..n).for_each(|i| face(i, cell(i), 1.0, if i == chosen { 1.0 } else { faint[i] }));
    } else {
        // Beside the thumb they are as ever, and in it they are all larger: its edge goes right through them.
        ui.paint.beneath(drop, drop.h / 2.0, r, || (0..n).for_each(|i| face(i, cell(i), 1.0, faint[i])));
        let zoom = 1.0 + 0.16 * Body::glass(ui, lift);
        ui.paint.rounded(drop, drop.h / 2.0, 1.0, || (0..n).for_each(|i| face(i, cell(i), zoom, 1.0)));
    }
    body.over(ui, drop, lift);
    let picked = near(if carried { x } else { pointer });
    (ui.holds(id) && ui.pointer.released && picked != chosen).then_some(picked)
}

/// A level that fills its capsule: it can be taken anywhere, and is drawn out by a hand that goes past its end.
/// Gives the new level while it is dragged.
/// `value`: `None` where there is nothing to set, and then it cannot be taken hold of. `ink`: the colour of its icon
/// where the level covers it.
pub fn level(ui: &Ui, id: Id, r: Rect, icon: Icon, ink: Rgba, value: Option<f32>) -> Option<f32> {
    let there = value.is_some();
    let touch = if there { ui.touch(id, r) } else { Default::default() };
    let hand = ui.pointer.at.filter(|_| touch.held).map(|at| at.x);
    let at = hand.map(|x| ((x - r.x) / r.w).clamp(0.0, 1.0));
    let past = hand.map_or(0.0, |x| x - x.clamp(r.x, r.right()));
    let far = ui.length(id, 7, drawn(0.55 * past, 50.0), 0.4, 1.0);
    let middle = point(r.center().x + 0.27 * far, r.center().y);
    let r = Rect::around(middle, r.w + far.abs(), r.h - (0.08 * r.h).min(4.0) * (far.abs() / 50.0).min(1.0));
    let round = r.h / 2.0;
    // In the hand it is where the pointer is, whatever the PC says of it.
    if let Some(at) = at {
        ui.put(id, 6, at);
    }
    let x = at.unwrap_or_else(|| ui.spring(id, 6, value.unwrap_or(0.0), 0.3, 1.0));
    // The sun grows with what it gives.
    let size = if icon == Icon::Sun { 19.0 + 5.0 * x.clamp(0.0, 1.0) } else { 23.0 };
    let full = Rect { w: r.w * x.clamp(0.0, 1.0), ..r };
    let draw = |ink: Rgba| symbol(ui, id.with("icon"), point(r.x + 27.0, r.center().y), icon, size, ink, touch.t, true);
    // The track is a shade deeper than the glass, so that the white stands out from it in the light as well.
    let body = if ui.white() { ui.ink.fill } else { black(0.17) };
    ui.paint.tile(r, round, if there { body } else { faded(body, 0.6) }, ui.ink.edge);
    draw(if there { ui.ink.text } else { ui.ink.third });
    // The icon has its colour as far as the level covers it.
    if full.w > 0.5 {
        ui.paint.rounded(r, round, 1.0, || {
            ui.paint.rounded(full, 0.0, 1.0, || {
                ui.paint.plate(full, 0.0, WHITE);
                draw(ink);
            });
        });
    }
    at
}

/// Six points of track with a glass thumb. Gives the new value, 0 to 1, while it is dragged.
/// `tick`: a value that is marked, and that the thumb is drawn to when it comes near.
pub fn slider(ui: &Ui, id: Id, r: Rect, value: f32, tick: Option<f32>) -> Option<f32> {
    let touch = ui.touch(id, r);
    let track = Rect::around(r.center(), r.w, 6.0);
    // Pulled past its end it gives, and thins.
    let past = ui.pointer.at.filter(|_| touch.held).map_or(0.0, |p| p.x - p.x.clamp(track.x, track.right()));
    let far = ui.length(id, 7, elasticity() * drawn(0.55 * past, 50.0) / 3.0, 0.4, 1.0);
    let held = ui.pointer.at.filter(|_| touch.held).map(|p| ((p.x - track.x - 18.5) / (track.w - 37.0)).clamp(0.0, 1.0));
    let near = |at: f32, by: f32| tick.filter(|t| (at - t).abs() < by);
    let held = held.map(|at| near(at, 0.04).unwrap_or(at));
    let x = match held {
        // On its way to the mark or off it, else right below the hand.
        Some(at) if near(at, 0.09).is_some() => ui.spring(id, 8, at, 0.06, 1.0),
        Some(at) => {
            ui.put(id, 8, at);
            at
        }
        None => ui.spring(id, 8, value, 0.2, 1.0),
    }
    .clamp(0.0, 1.0);
    if let Some(t) = tick {
        ui.paint.plate(Rect::around(point(track.x + 18.5 + (track.w - 37.0) * t, track.center().y), 3.0, 16.0), 1.5, ui.ink.third);
    }
    let at = point(track.x + 18.5 + (track.w - 37.0) * x + far, track.center().y);
    let thin = 6.0 - 4.0 * (far.abs() / 17.0).min(1.0);
    let track = Rect { x: track.x + far.min(0.0), y: track.center().y - thin / 2.0, w: track.w + far.abs(), h: thin };
    ui.paint.plate(track, thin / 2.0, ui.ink.track);
    ui.paint.plate(Rect { w: at.x - track.x, ..track }, thin / 2.0, ui.ink.lit);
    let lift = lifted(ui, id.with("thumb"), touch.held, DROP);
    Body::WHITE.draw(ui, id.with("thumb"), at, lift);
    held
}

/// What the pointer does to a [`track`]. Places are from 0 to 1.
#[derive(Clone, Copy, Debug, Default)]
pub struct Slid {
    /// It is dragged, and is here.
    pub held: Option<f32>,
    /// It was let go here.
    pub dropped: Option<f32>,
    /// The pointer is over this place.
    pub over: Option<f32>,
}

/// How far something is, on glass: a thin line that swells under the pointer, with a thumb that turns to glass in the
/// hand. It can be taken anywhere. `value` may move by itself and is followed as it is; a jump runs there.
/// `r`: where it answers; the line runs from its one end to the other.
pub fn track(ui: &Ui, id: Id, r: Rect, value: f32) -> Slid {
    let touch = ui.touch(id, r);
    let at = ui.pointer.at.map(|p| ((p.x - r.x) / r.w.max(1.0)).clamp(0.0, 1.0));
    let held = at.filter(|_| touch.held);
    let dropped = at.filter(|_| ui.holds(id) && ui.pointer.released);
    let goal = held.or(dropped).unwrap_or(value);
    // Part 20: where it was. 21: how far behind it is shown. 22: it was here before.
    if ui.kept(id, 22) == 0.0 {
        ui.put(id, 20, goal);
        ui.put(id, 22, 1.0);
    }
    let leap = ui.kept(id, 20) - goal;
    if (leap * r.w).abs() > 5.0 && (held.is_none() || ui.pointer.pressed) {
        ui.put(id, 21, ui.spring_now(id, 21) + leap);
    }
    ui.put(id, 20, goal);
    let x = (goal + ui.spring(id, 21, 0.0, 0.2, 1.0)).clamp(0.0, 1.0);
    let near = ui.spring(id, 23, if touch.hover || touch.held { 1.0 } else { 0.0 }, 0.24, 1.0).clamp(0.0, 1.0);
    let h = 4.0 + 2.0 * near;
    let line = Rect::around(r.center(), r.w, h);
    ui.paint.plate(line, h / 2.0, ui.ink.track);
    let to = point(line.x + line.w * x, line.center().y);
    if x > 0.0 {
        ui.paint.plate(Rect { w: (to.x - line.x).max(h), ..line }, h / 2.0, ui.ink.text);
    }
    let lift = lifted(ui, id.with("thumb"), touch.held, DROP);
    if near > 0.02 || lift > 0.0 {
        Body { rest: (14.0 * near, 14.0 * near), most: (38.0, 25.0), solid: ui.ink.text, ..Body::WHITE }.draw(ui, id.with("thumb"), to, lift);
    }
    Slid { held, dropped, over: at.filter(|_| touch.hover || touch.held) }
}

/// The capsule of a button with this fill, under the pointer as it is: it gives and is lit. The box it takes.
pub fn pressed(ui: &Ui, id: Id, touch: &Touch, r: Rect, fill: Rgba, seen: f32) -> Rect {
    let r = ui.give(id, touch, r);
    let filled = fill == ui.ink.lit;
    if filled {
        ui.paint.plate(r, r.h / 2.0, faded(fill, seen));
    } else {
        tile(ui, r, r.h / 2.0, fill, seen);
    }
    ui.paint.plate(r, r.h / 2.0, faded(if filled { white(0.1) } else { ui.ink.hover }, touch.wash * seen));
    ui.shine(id.with("shine"), r, r.h / 2.0);
    r
}

/// A capsule with a word on it: filled with the accent when it is the thing to do.
pub fn button(ui: &Ui, id: Id, r: Rect, name: &str, filled: bool) -> bool {
    let touch = ui.touch(id, r);
    let r = pressed(ui, id, &touch, r, if filled { ui.ink.lit } else { ui.ink.fill }, 1.0);
    ui.paint.text(r, name, 15.0, Weight::Medium, Side::Middle, if filled { ui.ink.on_lit } else { ui.ink.text });
    touch.clicked
}

/// A word on a glass capsule of its own, above a page. `seen`: how much of it is there.
pub fn glass(ui: &Ui, id: Id, r: Rect, name: &str, seen: f32) -> bool {
    let touch = ui.touch(id, r);
    let r = ui.give(id, &touch, r);
    let light = ui.light(id.with("light"), r);
    let _ = ui.board.pane(&Pane { light, opacity: seen, ..Pane::new(r, r.shorter() / 2.0, ui.tone()) });
    ui.paint.plate(r, r.h / 2.0, faded(ui.ink.hover, touch.wash * seen));
    ui.paint.text(r, name, 15.0, Weight::Medium, Side::Middle, faded(ui.ink.text, seen));
    touch.clicked
}

/// A small capsule with a word on it, beside the words it belongs to. `seen`: how much of it is there.
pub fn small(ui: &Ui, id: Id, r: Rect, name: &str, seen: f32) -> bool {
    let touch = if seen > 0.02 { ui.touch(id, r) } else { Default::default() };
    let r = pressed(ui, id, &touch, r, ui.ink.fill, seen);
    ui.paint.text(r, name, 12.5, Weight::Medium, Side::Middle, faded(ui.ink.text, seen));
    touch.clicked
}

/// A capsule that shows what is chosen and opens the list of all there is ([`crate::popup::Popup`]).
pub fn fold(ui: &Ui, id: Id, r: Rect, says: &str) -> bool {
    let touch = ui.touch(id, r);
    let words = says.to_string();
    let face = move |ui: &Ui, r: Rect| {
        tile(ui, r, r.h / 2.0, ui.ink.fill, 1.0);
        chosen(ui, id.with("says"), r, &words, 16.0, false);
    };
    if !ui.turns(id, r, touch.clicked, None, face) {
        let r = pressed(ui, id, &touch, r, ui.ink.fill, 1.0);
        chosen(ui, id.with("says"), r, says, 16.0, touch.hover);
    }
    touch.clicked
}

/// The same as a glass capsule of its own, on a page. `touch`: what the pointer does to it.
pub fn fold_glass(ui: &Ui, id: Id, touch: &Touch, r: Rect, says: &str) {
    let (look, words) = (Recipe::panel(ui.tone()), says.to_string());
    if !ui.turns(id, r, touch.clicked, Some(look), move |ui, r| chosen(ui, id.with("says"), r, &words, 18.0, false)) {
        let _ = ui.board.pane(&Pane::new(r, r.h / 2.0, ui.tone()));
        ui.paint.plate(r, r.h / 2.0, faded(ui.ink.hover, touch.wash));
        chosen(ui, id.with("says"), r, says, 18.0, touch.hover);
    }
}

/// What is chosen, and that there is more of it.
fn chosen(ui: &Ui, id: Id, r: Rect, says: &str, edge: f32, over: bool) {
    crate::list::label(ui, id, Rect::new(r.x + edge, r.y, r.w - edge - 30.0, r.h), says, if edge > 16.0 { 14.0 } else { 15.0 }, ui.ink.text, over);
    ui.paint.icon(point(r.right() - edge - 2.0, r.center().y), Icon::Down, if edge > 16.0 { 12.0 } else { 11.0 }, ui.ink.second, 0.0);
}

/// The same button while it cannot do anything yet: it stands there, faint.
pub fn button_if(ui: &Ui, id: Id, r: Rect, name: &str, can: bool) -> bool {
    if can {
        return button(ui, id, r, name, true);
    }
    tile(ui, r, r.h / 2.0, ui.ink.fill, 0.6);
    ui.paint.text(r, name, 15.0, Weight::Medium, Side::Middle, ui.ink.third);
    false
}

/// How much of something there is, or is done: `from` to `to` of the line, 0 to 1.
pub fn gauge(ui: &Ui, line: Rect, from: f32, to: f32, ink: Rgba, seen: f32) {
    let round = line.h / 2.0;
    ui.paint.plate(line, round, faded(ui.ink.track, seen));
    if to > from {
        ui.paint.plate(Rect::new(line.x + line.w * from, line.y, (line.w * (to - from)).max(line.h), line.h), round, faded(ink, seen));
    }
}

/// How wide the dots of so many pages are, `step` from one to the next.
pub fn dots(pages: usize, step: f32) -> f32 {
    if pages > 1 { step * pages as f32 + LONG } else { 0.0 }
}

/// The dot of the page on show is longer than the others by this, and its neighbours make room for it.
const LONG: f32 = 13.0;

/// A dot for each page around `middle`. `at`: which is on show, also between two. Gives the one that was clicked.
/// `first`: what the first of them is called.
pub fn pages(ui: &Ui, id: Id, middle: Point, pages: usize, step: f32, at: f32, first: &str) -> Option<usize> {
    let mut clicked = None;
    let x = middle.x - step * (pages as f32 - 1.0) / 2.0;
    let along = at.clamp(0.0, pages as f32 - 1.0);
    for p in 0..pages {
        let at = point(x + step * p as f32 + (p as f32 - along).clamp(-1.0, 1.0) * LONG / 2.0, middle.y);
        let area = Rect::around(at, step, 30.0);
        let touch = ui.touch(id.with(p), area);
        if touch.clicked {
            clicked = Some(p);
        }
        if p == 0 && !first.is_empty() {
            ui.hint(&touch, first, area);
        }
        ui.paint.disc(at, 4.0, faded(ui.ink.text, 0.25));
    }
    let stretch = 14.0 * (along - along.round()).abs();
    ui.paint.plate(Rect::around(point(x + step * along, middle.y), 8.0 + LONG + stretch, 8.0), 4.0, faded(ui.ink.text, 0.95));
    clicked
}

/// The small bar beside a list that does not fit: `at` of `most` scrolled.
pub fn scrolled(ui: &Ui, area: Rect, whole: f32, at: f32) {
    let most = whole - area.h;
    if most < 1.0 {
        return;
    }
    let h = (area.h * area.h / whole).max(28.0);
    ui.paint.plate(Rect::new(area.right() - 4.0, area.y + (area.h - h) * (at / most).clamp(0.0, 1.0), 4.0, h), 2.0, faded(ui.ink.text, 0.22));
}

/// What stands on glass, `seen` so far: in the light it is lighter than the glass and has a bright rim.
pub fn tile(ui: &Ui, r: Rect, radius: f32, fill: Rgba, seen: f32) {
    ui.paint.tile(r, radius, faded(fill, seen), faded(rim(ui, fill), seen));
}

/// As much of a rim as there is of a body.
fn rim(ui: &Ui, fill: Rgba) -> Rgba {
    faded(ui.ink.edge, (fill[3] / ui.ink.card[3].max(0.01)).min(1.0))
}

/// Opacity for quiet waiting placeholders: nothing for the first 300 ms, then fades in gently.
pub fn wait_seen(ui: &Ui, key: Id) -> f32 {
    let t = (ui.kept(key, 30) + ui.dt()).min(0.6);
    ui.put(key, 30, t);
    ui.go_on(t < 0.52);
    ((t - 0.3) / 0.22).clamp(0.0, 1.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::id;

    /// Taken in the hand, the mark goes to another button and clicks that one; let go of far away it clicks nothing, and
    /// it is not gone from one frame to the next.
    #[test]
    fn a_mark_in_the_hand_goes_where_the_pointer_does() {
        let mut ui = Ui::new(&render::Device::new().unwrap(), (300, 200), 1.0, true).unwrap();
        let r = Rect::new(20.0, 20.0, 126.0, 40.0);
        let mut frame = |at: (f32, f32), down: bool, was: bool| {
            ui.advance(1.0 / 60.0);
            ui.pointer.at = Some(point(at.0, at.1));
            (ui.pointer.down, ui.pointer.pressed, ui.pointer.released) = (down, down && !was, !down && was);
            ui.begin();
            let did = bar(&ui, "window", r, &[Icon::Min, Icon::Max, Icon::Close]);
            ui.end().unwrap();
            (did, ui.spring_now(id(("window", "mark")).with("plate"), 3))
        };
        let (min, close, far) = ((44.0, 40.0), (124.0, 40.0), (124.0, 150.0));
        assert_eq!(frame(min, true, false).0, None);
        for _ in 0..30 {
            frame(close, true, true);
        }
        assert_eq!(frame(close, false, true).0, Some(Icon::Close));
        assert_eq!(frame(close, false, false).0, None);
        frame(min, true, false);
        for _ in 0..30 {
            frame(min, true, true);
        }
        // It is told at the end of a frame, and goes from the next one on.
        frame(far, true, true);
        let (did, seen) = frame(far, true, true);
        assert!(did.is_none() && seen > 0.8 && seen < 1.0, "{seen}");
        assert_eq!(frame(far, false, true).0, None);
        assert_eq!(frame(min, true, false).0, None);
        assert_eq!(frame(min, false, true).0, Some(Icon::Min));
    }

    /// A switch is flipped by a tap, and by carrying its drop over the middle; brought back it stays as it was.
    #[test]
    fn a_switch_can_be_carried() {
        let mut ui = Ui::new(&render::Device::new().unwrap(), (300, 100), 1.0, true).unwrap();
        // The places the pointer goes to between press and release, and what comes of it.
        let mut hand = |on: bool, way: &[f32]| {
            let key = id(("switch", on, way.len(), way.last().map(|x| x.to_bits())));
            let mut flips = 0;
            for i in 0..way.len() + 4 {
                let at = way[i.saturating_sub(2).min(way.len() - 1)];
                (ui.pointer.at, ui.pointer.down) = (Some(point(at, 50.0)), (2..way.len() + 2).contains(&i));
                (ui.pointer.pressed, ui.pointer.released) = (i == 2, i == way.len() + 2);
                ui.advance(0.016);
                ui.begin();
                flips += usize::from(switch(&ui, key, point(200.0, 50.0), on, Rect::new(10.0, 20.0, 230.0, 60.0)));
                let _ = ui.end();
            }
            flips
        };
        assert_eq!(hand(false, &[190.0, 190.0]), 1, "a tap");
        assert_eq!(hand(true, &[60.0, 60.0]), 1, "a tap beside it");
        assert_eq!(hand(false, &[190.0, 196.0, 204.0, 212.0]), 1, "to the right");
        assert_eq!(hand(true, &[212.0, 200.0, 188.0]), 1, "to the left");
        assert_eq!(hand(true, &[212.0, 200.0, 188.0, 400.0]), 0, "there and back");
        assert_eq!(hand(false, &[190.0, 194.0]), 0, "not over the middle");
        assert_eq!(hand(true, &[212.0, 100.0, -50.0]), 1, "let go beside the row");
    }
}

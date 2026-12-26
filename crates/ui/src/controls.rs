//! The controls every surface shares. All of them give under the pointer and spring back.

use crate::ink::{Rgba, WHITE, black, faded, mixed, white};
use crate::paint::{Side, Weight};
use crate::pen::Icon;
use crate::touch::{Id, Touch, Ui, id};
use render::glass::board::Pane;
use render::glass::geometry::{Point, Rect, point};
use render::glass::recipe::Recipe;

/// A round glass button.
pub fn orb(ui: &Ui, name: &str, at: Point, size: f32, icon: Icon) -> Touch {
    let r = Rect::around(at, size, size);
    let touch = ui.touch(id(name), r);
    let r = r.grown(touch.flex() * 4.0);
    let _ = ui.board.pane(&Pane::new(r, r.shorter() / 2.0, ui.tone()));
    ui.paint.plate(r, r.w, faded(if ui.white() { white(0.1) } else { black(0.05) }, touch.wash));
    ui.paint.icon(at, icon, size * 0.42 + touch.flex() * 2.0, ui.ink.text, touch.t);
    touch
}

/// A small round glass button that lies on another one at `r`, `seen` so far: what is beneath shows through,
/// bent at its rim. It is drawn after all it lies on, so it was touched before: see [`Ui::touch`].
pub fn bead(ui: &Ui, touch: &Touch, r: Rect, icon: Icon, seen: f32) {
    let r = r.grown(touch.flex() * 1.5 + touch.wash);
    let look = Recipe::bead(r.shorter(), ui.tone());
    let _ = ui.board.pane(&Pane { look, opacity: seen, ..Pane::new(r, r.shorter() / 2.0, ui.tone()) });
    ui.paint.disc(r.center(), r.shorter() / 2.0, faded(ui.ink.hover, 2.0 * touch.wash * seen));
    ui.paint.icon(r.center(), icon, r.shorter() * 0.55, faded(ui.ink.text, seen), touch.t);
}

/// The one drop of clear glass a row of buttons has: it swells up under the pointer, runs along with it
/// and is drawn out on the way, and turns red as it comes to the button at `danger`. Gives how much of
/// it is there, and how red it is.
fn drop(ui: &Ui, me: Id, r: Rect, step: f32, touches: &[Touch], danger: Option<usize>) -> (f32, f32) {
    let on = touches.iter().position(|t| t.hover);
    let size = ui.spring(me, 0, if on.is_some() { 1.0 } else { 0.0 }, if on.is_some() { 0.26 } else { 0.3 }, if on.is_some() { 0.66 } else { 1.0 });
    let seen = ui.spring(me, 1, if on.is_some() { 1.0 } else { 0.0 }, if on.is_some() { 0.1 } else { 0.26 }, 1.0).clamp(0.0, 1.0);
    let goal = on.map_or(ui.kept(me, 2), |i| i as f32);
    ui.put(me, 2, goal);
    if seen < 0.02 {
        ui.put(me, 3, goal);
        ui.put(me, 4, goal);
    }
    // Its front runs ahead and its back follows.
    let (front, back) = (ui.spring(me, 3, goal, 0.2, 0.84), ui.spring(me, 4, goal, 0.34, 0.9));
    let red = danger.map_or(0.0, |d| (1.0 - (front - d as f32).abs()).clamp(0.0, 1.0));
    if seen < 0.004 {
        return (0.0, 0.0);
    }
    let flex = touches.iter().map(|t| t.flex()).fold(0.0, |a: f32, b| if b.abs() > a.abs() { b } else { a });
    let wide = (r.h - 7.0) * (0.55 + 0.45 * size) + flex * 3.0;
    let x = |at: f32| r.x + 4.0 + step * (at + 0.5);
    let (from, to) = (x(front).min(x(back)), x(front).max(x(back)));
    let pull = (to - from).min(step);
    let d = Rect::new(from - wide / 2.0, r.center().y - wide / 2.0 + pull * 0.07, to - from + wide, wide - pull * 0.14);
    let plain = if ui.white() { white(0.16) } else { black(0.07) };
    let tint = mixed(plain, ui.ink.red, red);
    if ui.flat.get() || ui.asleep.get() {
        ui.paint.plate(d, d.h / 2.0, faded(tint, seen));
    } else {
        let _ = ui.board.pane(&Pane { look: Recipe::drop(d.h, tint), opacity: seen, ..Pane::new(d, d.h / 2.0, ui.tone()) });
    }
    (seen, red)
}

/// The buttons of a window in one glass capsule. Gives the one that was clicked.
pub fn bar(ui: &Ui, name: &str, r: Rect, icons: &[Icon], danger: Option<Icon>) -> Option<Icon> {
    let called = |i: &Icon| match i {
        Icon::Min => "Minimize",
        Icon::Max => "Maximize",
        Icon::Restore => "Restore",
        Icon::Close => "Close",
        _ => "",
    };
    let all: Vec<_> = icons.iter().map(|i| (*i, called(i))).collect();
    capsule(ui, name, r, &all, danger, 13.0)
}

/// Tools in one glass capsule, each with its name.
pub fn bar_of(ui: &Ui, name: &str, r: Rect, tools: &[(Icon, &str)]) -> Option<Icon> {
    capsule(ui, name, r, tools, None, 19.0)
}

fn capsule(ui: &Ui, name: &str, r: Rect, icons: &[(Icon, &str)], danger: Option<Icon>, size: f32) -> Option<Icon> {
    let _ = ui.board.pane(&Pane::new(r, r.h / 2.0, ui.tone()));
    cells(ui, name, r, icons, danger, size).1
}

/// The same row on glass that lies there already, beside other things. Gives what the pointer does to each, too.
pub fn row(ui: &Ui, name: &str, r: Rect, tools: &[(Icon, &str)]) -> (Vec<Touch>, Option<Icon>) {
    cells(ui, name, r, tools, None, 19.0)
}

fn cells(ui: &Ui, name: &str, r: Rect, icons: &[(Icon, &str)], danger: Option<Icon>, size: f32) -> (Vec<Touch>, Option<Icon>) {
    let step = (r.w - 8.0) / icons.len() as f32;
    let cell = |i: usize| Rect::new(r.x + 4.0 + step * i as f32, r.y, step, r.h);
    let touches: Vec<Touch> = (0..icons.len()).map(|i| ui.touch(id((name, i)), cell(i))).collect();
    let (seen, red) = drop(ui, id((name, "drop")), r, step, &touches, danger.and_then(|d| icons.iter().position(|i| i.0 == d)));
    let mut clicked = None;
    for (i, (icon, name)) in icons.iter().enumerate() {
        let (cell, touch) = (cell(i), &touches[i]);
        if !name.is_empty() {
            ui.hint(touch, name, cell);
        }
        let ink = if danger == Some(*icon) { mixed(ui.ink.text, WHITE, red * seen) } else { ui.ink.text };
        // A number needs some room to be read.
        let size = if matches!(icon, Icon::Back10 | Icon::On10) { size + 3.0 } else { size };
        ui.paint.icon(cell.center(), *icon, size + touch.flex() * 2.0, ink, touch.t);
        if touch.clicked {
            clicked = Some(*icon);
        }
    }
    (touches, clicked)
}

/// How much of a glass thumb is there. Its rim and its shadow go with the last of its height: nothing
/// is left to vanish once it lies flat.
pub fn landing(lift: f32) -> f32 {
    let t = (lift / 0.6).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// A solid thumb that lifts off and turns to glass while it is held. What was drawn before it shows
/// through, bent. Gives the box it takes now.
fn thumb(ui: &Ui, id: Id, at: Point, rest: (f32, f32), lifted: (f32, f32), held: bool, solid: [f32; 4]) -> Rect {
    let goal = if held { 1.0 } else { 0.0 };
    let (response, damping) = if held { (0.27, 0.625) } else { (0.5, 0.7) };
    let size = ui.spring(id, 1, goal, response, damping);
    let lift = ui.spring(id, 2, goal, if held { 0.22 } else { 0.4 }, 1.0).clamp(0.0, 1.0);
    let r = Rect::around(at, rest.0 + (lifted.0 - rest.0) * size, rest.1 + (lifted.1 - rest.1) * size);
    if lift < 0.004 || ui.asleep.get() || ui.flat.get() {
        ui.paint.plate(r, r.h, solid);
    } else {
        let pane = Pane { look: Recipe::lens(r.shorter(), ui.tone(), lift), opacity: landing(lift), ..Pane::new(r, r.shorter() / 2.0, ui.tone()) };
        let _ = ui.board.pane(&pane);
        ui.paint.plate(r, r.h, faded(solid, 1.0 - lift));
    }
    // On a white page card, a white thumb needs a faint edge to be seen.
    if ui.tone() == render::glass::recipe::Tone::Page && !ui.dark() && lift < 0.99 {
        ui.paint.ring(r, r.h / 2.0, 1.0, faded(black(0.16), 1.0 - lift));
    }
    r
}

/// A switch: a drop that rolls to the other end of its well. True when it was flipped.
pub fn switch(ui: &Ui, id: Id, middle: Point, on: bool, row: Rect) -> bool {
    let touch = ui.touch(id, row);
    let well = Rect::around(middle, 63.0, 28.0);
    let goal = if on { 1.0 } else { 0.0 };
    let x = ui.spring(id, 3, goal, 0.3, 0.85);
    let tint = ui.spring(id, 4, goal, 0.3, 1.0);
    ui.paint.plate(well, 14.0, mixed(ui.ink.well, ui.ink.green, tint));
    let at = point(well.x + 20.5 + 22.0 * x, middle.y);
    thumb(ui, id.with("thumb"), at, (37.0, 24.0), (58.0, 38.3), touch.held, WHITE);
    touch.clicked
}

/// A choice of a few: the thumb can be tapped to another place, or carried there. Gives the new one.
pub fn segmented(ui: &Ui, id: Id, r: Rect, items: &[&str], chosen: usize) -> Option<usize> {
    let n = items.len();
    let step = r.w / n as f32;
    let middle = |i: usize| r.x + step * (i as f32 + 0.5);
    let touch = ui.touch(id, r);
    ui.paint.plate(r, r.h / 2.0, ui.ink.groove);
    let pointer = ui.pointer.at.map_or(middle(chosen), |p| p.x);
    let near = |x: f32| (((x - r.x) / step).max(0.0) as usize).min(n - 1);
    // Carried only when it was the thumb itself that was picked up.
    let grab = id.with("grab");
    if touch.held && ui.pointer.pressed {
        ui.put(grab, 0, if near(pointer) == chosen { pointer - middle(chosen) } else { 1e6 });
    }
    let off = ui.kept(grab, 0);
    let carried = ui.holds(id) && off.abs() < step;
    let goal = if carried && touch.held { (pointer - off).clamp(middle(0) - 6.0, middle(n - 1) + 6.0) } else { middle(chosen) };
    // Kept from the control's own edge: its panel may be on the move.
    let x = r.x + ui.spring(id, 5, goal - r.x, if carried { 0.14 } else { 0.4 }, 0.82);
    let rest = (step - 4.0, r.h - 4.0);
    // The solid thumb lies under the words, the glass one over them.
    let lift = ui.spring(id.with("thumb"), 2, if carried && touch.held { 1.0 } else { 0.0 }, 0.3, 1.0).clamp(0.0, 1.0);
    let lift = if ui.flat.get() { 0.0 } else { lift };
    let size = ui.spring_now(id.with("thumb"), 1);
    ui.paint.plate(Rect::around(point(x, r.center().y), rest.0 + 24.0 * size, rest.1 + 16.0 * size), rest.1, faded(ui.ink.thumb, 1.0 - lift));
    let strong = near(x);
    for (i, item) in items.iter().enumerate() {
        let cell = Rect::new(r.x + step * i as f32, r.y, step, r.h);
        let weight = if i == strong { Weight::Bold } else { Weight::Medium };
        ui.paint.text(cell, item, 14.0, weight, Side::Middle, ui.ink.text);
    }
    if ui.flat.get() {
        ui.put(id.with("thumb"), 1, 0.0);
    } else {
        thumb(ui, id.with("thumb"), point(x, r.center().y), rest, (rest.0 + 24.0, rest.1 + 16.0), carried && touch.held, [0.0; 4]);
    }
    let picked = near(if carried { x } else { pointer });
    (ui.holds(id) && ui.pointer.released && picked != chosen).then_some(picked)
}

/// A level that fills its well like a liquid: its edge climbs the walls, and tilts as it is moved.
/// Gives the new level while it is dragged.
/// `value`: `None` where there is nothing to set, and then it cannot be taken hold of.
pub fn level(ui: &Ui, id: Id, r: Rect, icon: Icon, value: Option<f32>) -> Option<f32> {
    let there = value.is_some();
    let touch = if there { ui.touch(id, r) } else { Default::default() };
    let r = r.grown(touch.flex() * 1.5);
    let round = r.h / 2.0;
    ui.paint.plate(r, round, ui.ink.groove);
    let at = ui.pointer.at.filter(|_| touch.held).map(|at| ((at.x - r.x) / r.w).clamp(0.0, 1.0));
    // In the hand it is where the pointer is, whatever the PC says of it.
    if let Some(at) = at {
        ui.put(id, 6, at);
    }
    let x = at.unwrap_or_else(|| ui.spring(id, 6, value.unwrap_or(0.0), 0.3, 1.0));
    // The sun grows with what it gives.
    let size = if icon == Icon::Sun { 16.0 + 8.0 * x.clamp(0.0, 1.0) } else { 21.0 };
    let edge = r.x + r.w * x.clamp(0.0, 1.0);
    ui.paint.rounded(r, round, 1.0, || ui.paint.plate(Rect { w: edge - r.x, ..r }, 0.0, if ui.white() { white(0.92) } else { WHITE }));
    let covered = ((edge - r.x - 14.0) / 24.0).clamp(0.0, 1.0);
    let ink = if there { mixed(ui.ink.text, [0.12, 0.12, 0.14, 1.0], covered) } else { ui.ink.third };
    ui.paint.icon(point(r.x + 25.0, r.center().y), icon, size, ink, touch.t);
    at
}

/// Six points of track with a glass thumb. Gives the new value, 0 to 1, while it is dragged.
/// `tick`: a value that is marked, and that the thumb is drawn to when it comes near.
pub fn slider(ui: &Ui, id: Id, r: Rect, value: f32, tick: Option<f32>) -> Option<f32> {
    let touch = ui.touch(id, r);
    let track = Rect::around(r.center(), r.w, 6.0);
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
        None => ui.spring(id, 8, value, 0.4, 0.9),
    }
    .clamp(0.0, 1.0);
    if let Some(t) = tick {
        ui.paint.plate(Rect::around(point(track.x + 18.5 + (track.w - 37.0) * t, track.center().y), 3.0, 16.0), 1.5, ui.ink.third);
    }
    let at = point(track.x + 18.5 + (track.w - 37.0) * x, track.center().y);
    ui.paint.plate(track, 3.0, ui.ink.track);
    ui.paint.plate(Rect { w: at.x - track.x, ..track }, 3.0, ui.ink.lit);
    thumb(ui, id.with("thumb"), at, (37.0, 24.0), (57.0, 37.0), touch.held, WHITE);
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
    if near > 0.02 || touch.held {
        thumb(ui, id.with("thumb"), to, (14.0 * near, 14.0 * near), (38.0, 25.0), touch.held, ui.ink.text);
    }
    Slid { held, dropped, over: at.filter(|_| touch.hover || touch.held) }
}

/// A capsule with a word on it: filled with the accent when it is the thing to do.
pub fn button(ui: &Ui, id: Id, r: Rect, name: &str, filled: bool) -> bool {
    let touch = ui.touch(id, r);
    let r = r.grown(touch.flex() * 2.5);
    if filled {
        ui.paint.plate(r, r.h / 2.0, ui.ink.lit);
    } else {
        tile(ui, r, r.h / 2.0, ui.ink.fill, 1.0);
    }
    ui.paint.plate(r, r.h / 2.0, faded(if filled { white(0.14) } else { ui.ink.hover }, touch.wash));
    ui.paint.text(r, name, 15.0, Weight::Bold, Side::Middle, if filled { ui.ink.on_lit } else { ui.ink.text });
    touch.clicked
}

/// A capsule that shows what is chosen and opens the list of all there is ([`crate::popup::Popup`]).
pub fn fold(ui: &Ui, id: Id, r: Rect, says: &str) -> bool {
    let touch = ui.touch(id, r);
    tile(ui, r, r.h / 2.0, ui.ink.fill, 1.0);
    ui.paint.plate(r, r.h / 2.0, faded(ui.ink.hover, touch.wash));
    crate::list::label(ui, id.with("says"), Rect::new(r.x + 16.0, r.y, r.w - 46.0, r.h), says, 15.0, ui.ink.text, touch.hover);
    ui.paint.icon(point(r.right() - 18.0, r.center().y), Icon::Down, 11.0, ui.ink.second, 0.0);
    touch.clicked
}

/// The same button while it cannot do anything yet: it stands there, faint.
pub fn button_if(ui: &Ui, id: Id, r: Rect, name: &str, can: bool) -> bool {
    if can {
        return button(ui, id, r, name, true);
    }
    tile(ui, r, r.h / 2.0, ui.ink.fill, 0.6);
    ui.paint.text(r, name, 15.0, Weight::Bold, Side::Middle, ui.ink.third);
    false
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
    ui.paint.tile(r, radius, faded(fill, seen), faded(ui.ink.edge, seen));
}

/// Opacity for quiet waiting placeholders: nothing for the first 300 ms, then fades in gently.
pub fn wait_seen(ui: &Ui, key: Id) -> f32 {
    let t = (ui.kept(key, 30) + ui.dt()).min(0.6);
    ui.put(key, 30, t);
    ui.go_on(t < 0.52);
    ((t - 0.3) / 0.22).clamp(0.0, 1.0)
}

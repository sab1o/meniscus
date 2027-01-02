//! The dock: three drops of glass side by side. The middle one carries the apps, and its surface is
//! pulled up around the one under the pointer. An open app lights the glass from below.

use crate::config::Config;
use crate::now::State;
use crate::scene::{Entry, Open, tidy};
use render::glass::Canvas;
use render::glass::board::{Pane, Print};
use render::glass::recipe::Recipe;
use ui::ink::{WHITE, black, faded, white};
use ui::{Icon, Point, Rect, Side, Touch, Ui, Weight, id, point};

const HEIGHT: f32 = 64.0;
/// The dock's sizes: small, medium, large.
const SIZES: [f32; 3] = [0.84, 1.0, 1.18];
/// Between the dock and the screen's edge, and between its drops.
const LIFT: f32 = 6.0;
const GAP: f32 = 10.0;
const CELL: f32 = 54.0;
const ICON: f32 = 42.0;
const END: f32 = 9.0;
/// What the corner holds, from left to right. The moon is there while Do Not Disturb is on.
const TRAY: usize = 0;
const CLIPS: usize = 1;
const OSK: usize = 2;
const NET: usize = 3;
const SOUND: usize = 4;
const LANG: usize = 5;
const BATTERY: usize = 6;
const MOON: usize = 7;
const TIME: usize = 8;
/// Of each: the room before its picture, how wide that is, and the room after it.
const PARTS: [(f32, f32, f32); 9] = [
    (11.0, 14.0, 11.0), (8.0, 22.0, 8.0), (7.0, 25.0, 7.0), (6.0, 23.0, 5.0), (6.0, 23.0, 5.0), (6.0, 24.0, 4.0), (6.0, 18.5, 3.5), (3.5, 14.0, 3.5), (25.0, WORDS, AFTER),
];
/// The room for the words of the clock, and from them to the end of the drop.
const WORDS: f32 = 76.0;
/// How large the time is, what stands beside its numbers, and the date.
const SIZE: [f32; 3] = [18.5, 13.5, 13.5];
/// The line between the pictures and the clock: how far into the clock's room, and how long.
const LINE: (f32, f32) = (9.0, 32.0);
/// So much more with seconds.
const SECONDS: f32 = 27.0;
/// At the side of the screen: how high each thing is, the time without and with its date, and the room at either end
/// of them.
const STEP: f32 = 36.0;
const HOUR: [f32; 2] = [26.0, 42.0];
/// Above the time there, where the line is that parts it from the pictures.
const APART: f32 = 9.0;
const ENDS: [f32; 2] = [5.0, 15.0];
const AFTER: f32 = 20.0;
/// From the end of the drop to the first picture, and to the last one where the clock is hidden.
const FIRST: f32 = 19.0;
/// How far the glass rises around an app.
const RISE: f32 = 13.0;
/// How much larger the app gets there.
const GROW: f32 = 0.14;

/// Where each thing of the corner starts, and how wide it is.
pub type Parts = [(f32, f32); PARTS.len()];

/// Where everything is, in DIPs.
pub const MORE: &str = "meniscus:overflow";

/// Edges of the screen: 0 the foot, 1 the left, 2 the right, 3 the top.
pub const TOP: usize = 3;

/// Whether a dock at this edge lies along the width of the screen.
pub fn lies(edge: usize) -> bool { matches!(edge, 0 | TOP) }

pub fn scale(c: &Config) -> f32 { if c.compact { 0.74 } else { SIZES[c.size.min(2)] } }

pub fn capacity(screen: Rect, c: &Config, state: &State) -> usize {
    let k = scale(c);
    let mut parts = shown(c, state);
    // Leave space for status indicators that come and go.
    for i in [MOON, LANG, BATTERY] { parts[i] = true; }
    let long = if lies(c.edge) { screen.w } else { screen.h };
    let free = (long - 2.0 * LIFT) / k - corner_parts(parts, c).1 - 2.0 * GAP - HEIGHT;
    (((free - END * 2.0 - 3.0) / CELL).floor() as usize).max(3)
}

pub struct Dock {
    pub edge: usize,
    pub launcher: Rect,
    pub apps: Rect,
    pub now: Rect,
    /// Where each thing of the corner starts and how long it is, from where that drop begins, at the
    /// medium size. What is off has no width.
    pub parts: Parts,
    /// Its size against the medium one.
    pub k: f32,
    /// How far the launcher's button stands on the glass of the apps, before them: 0 on its own, 1 there.
    pub joined: f32,
    /// How many places the glass of the apps has free before them: the one of that button, unless it is a panel now.
    pub head: f32,
}

impl Dock {
    pub fn place(screen: Rect, apps: usize, c: &Config, s: &State) -> Self {
        let (k, h) = (scale(c), (HEIGHT * scale(c)).round());
        if !lies(c.edge) {
            // As the one below, all of it in the middle, on a screen that is turned: what is left and right there is above
            // and below.
            let below = Config { edge: 0, left: false, apart: false, ..c.clone() };
            let (parts, end) = corner_parts(shown(c, s), c);
            let lying = Self::lying(Rect::new(screen.y, 0.0, screen.h, screen.w), apps, &below, parts, end * k, shown(c, s).contains(&true));
            let x = if c.edge == 1 { screen.x + LIFT } else { screen.right() - LIFT - h };
            let turned = |r: Rect| Rect::new(x + (h - r.h) / 2.0, r.x, r.h, r.w);
            return Self { edge: c.edge, launcher: turned(lying.launcher), apps: turned(lying.apps), now: turned(lying.now), ..lying };
        }
        let shown = shown(c, s);
        let (parts, end) = corner_parts(shown, c);
        Self::lying(screen, apps, c, parts, end * k, shown.contains(&true))
    }

    /// Along the foot of the screen, or its top, with a corner as long as `long`. With all of that off (`some`) there is none.
    fn lying(screen: Rect, apps: usize, c: &Config, parts: Parts, long: f32, some: bool) -> Self {
        let k = scale(c);
        let (h, gap) = ((HEIGHT * k).round(), (GAP * k).round());
        let y = if c.edge == TOP { screen.y + LIFT } else { screen.bottom() - LIFT - h };
        let head = if c.joined { CELL * k } else { 0.0 };
        let (wide, now_w) = ((CELL * apps as f32 + 2.0 * END) * k + head, if some { long } else { 0.0 });
        let beside = if c.apart || !some { 0.0 } else { gap + now_w };
        // The launcher's own drop, and the room after it.
        let own = if c.joined { 0.0 } else { h + gap };
        let mut x = if c.left { screen.x + LIFT } else { (screen.center().x - (own + wide + beside) / 2.0).round() };
        // The time in the corner keeps its place: the apps give way.
        let corner = screen.right() - LIFT - now_w;
        if c.apart {
            x = x.min(corner - gap - wide - own).max(screen.x + LIFT);
        }
        let apps = Rect::new(x + own, y, wide, h);
        let launcher = Rect::new(if c.joined { x + ((END + CELL / 2.0) * k - h / 2.0).round() } else { x }, y, h, h);
        let now = match (some, c.apart) {
            (true, apart) => Rect::new(if apart { corner } else { apps.right() + gap }, y, now_w, h),
            // The point it draws together to, and comes out of again.
            (false, true) => Rect::around(point(corner - h / 2.0, apps.center().y), 0.0, 0.0),
            (false, false) => Rect::around(point(apps.right() - h / 2.0, apps.center().y), 0.0, 0.0),
        };
        Self { edge: c.edge, launcher, apps, now, parts, k, joined: f32::from(c.joined), head: f32::from(c.joined) }
    }

    /// This dock on its way to `goal`: the drops glide when their place is changed.
    /// `down`: the response of the spring that moves them down and up, as a dock that hides slides.
    pub fn gliding(ui: &Ui, goal: &Self, down: f32, from: f32) -> Self {
        let key = id("dock");
        // At another edge of the screen it does not wind itself over there: it comes out of that one, by `from`.
        let last = 13 + 2 * PARTS.len() as u8;
        let edge = goal.edge as f32 + 1.0;
        let was = ui.kept(key, last + 2);
        if was != edge {
            if was > 0.0 {
                let c = goal.on(0.0, 0.0) - goal.on(0.0, from);
                ui.put(key, 0, goal.k);
                for (i, r) in [(1, goal.launcher), (5, goal.apps), (9, goal.now)] {
                    [r.x + c.x, r.y + c.y, r.w, r.h].into_iter().enumerate().for_each(|(n, v)| ui.put(key, i + n as u8, v));
                }
                for (i, (x, w)) in goal.parts.into_iter().enumerate() {
                    ui.put(key, 13 + 2 * i as u8, x);
                    ui.put(key, 14 + 2 * i as u8, w);
                }
            }
            ui.put(key, last + 2, edge);
        }
        let s = |i: u8, v: f32| ui.spring(key, i, v, 0.30, 0.84);
        let k = s(0, goal.k);
        let drop = |i: u8, r: Rect| Rect::new(s(i, r.x), ui.spring(key, i + 1, r.y, down, 0.84), s(i + 2, r.w), s(i + 3, r.h));
        // What is in the corner glides with its drop.
        let parts = std::array::from_fn(|i| {
            let (x, w, part) = (goal.parts[i].0, goal.parts[i].1, 13 + 2 * i as u8);
            (s(part, x), s(part + 1, w).max(0.0))
        });
        let (joined, head) = (s(last, goal.joined).clamp(0.0, 1.0), s(last + 1, goal.head));
        Self { edge: goal.edge, launcher: drop(1, goal.launcher), apps: drop(5, goal.apps), now: drop(9, goal.now), parts, k, joined, head }
    }

    /// How long all of it is from end to end, and the room at the edge of the screen on either side.
    pub fn long(apps: usize, c: &Config, s: &State) -> f32 {
        let d = Self::place(Rect::new(0.0, 0.0, 4000.0, 4000.0), apps, &Config { left: false, apart: false, ..c.clone() }, s);
        let end = if d.cornered() { d.now } else { d.apps };
        d.axis(point(end.right(), end.bottom())) - d.axis(d.launcher.origin()).min(d.axis(d.apps.origin())) + 2.0 * LIFT
    }

    /// Its goal is this one now and was `old`, for a screen of another size: it moves by as much at once.
    pub fn carry(&self, ui: &Ui, old: &Self) {
        let sides = |d: &Self| [d.launcher, d.apps, d.now].map(|r| [r.x, r.y, r.w, r.h]);
        for (i, (now, was)) in sides(self).iter().flatten().zip(sides(old).iter().flatten()).enumerate() {
            ui.shift(id("dock"), 1 + i as u8, now - was);
        }
    }

    /// Where the light of an open app is, `along` the dock.
    pub fn foot(&self, along: f32) -> Point {
        self.on(along, 5.0 * self.k - self.deep() / 2.0)
    }

    /// The same in small, on a picture of the screen that begins at the corner of `to`.
    pub fn small(self, to: Rect, by: f32) -> Self {
        let r = |r: Rect| Rect::new(to.x + r.x * by, to.y + r.y * by, r.w * by, r.h * by);
        Self { launcher: r(self.launcher), apps: r(self.apps), now: r(self.now), k: self.k * by, ..self }
    }

    /// Whether anything stands in the corner.
    pub fn cornered(&self) -> bool {
        self.now.w > 1.0 && self.now.h > 1.0
    }

    /// Where what floats above the apps ends; below a dock at the top, where it begins.
    pub fn floor(&self, c: &Config) -> f32 {
        let off = 12.0 + if c.lift { RISE * self.k } else { 0.0 };
        if self.edge == TOP { self.apps.bottom() + off } else { self.apps.y - off }
    }

    /// While the launcher's button is a panel, what stays closes up: to the middle of the screen
    /// again, or against the left edge. The button keeps its place, to come back to.
    pub fn close_up(&mut self, c: &Config) {
        // Its place on the glass of the apps goes from their glass.
        let head = CELL * self.k * std::mem::take(&mut self.head);
        let room = if c.joined { head } else { self.axis(self.apps.origin()) - self.axis(self.launcher.origin()) };
        let below = lies(self.edge);
        let by = if c.left && below { room } else { (room / 2.0).round() };
        let (apps, now) = (&mut self.apps, &mut self.now);
        let (at, long, last) = if below { (&mut apps.x, &mut apps.w, &mut now.x) } else { (&mut apps.y, &mut apps.h, &mut now.y) };
        *long -= head;
        *at += head - by;
        if !(c.apart && below) {
            *last -= by;
        }
    }

    /// Whether a button of the dock stands at `p`, of those that are not panels now (`away`).
    pub fn button(&self, apps: usize, away: &[Open], p: Point) -> bool {
        let launcher = !away.contains(&Open::Launcher) && !away.contains(&Open::Tools) && !away.contains(&Open::Run) && within(self.launcher, p);
        let now = !away.contains(&Open::Now) && within(self.now, p);
        launcher || now || (0..apps).any(|i| !away.contains(&Open::Menu(i)) && within(self.cell(i), p))
    }

    pub fn covers(&self, p: Point) -> bool {
        [self.launcher, self.apps, self.now].into_iter().any(|r| within(r, p))
    }

    /// The apps move together even as the Start slot shrinks inside the glass.
    fn row(&self) -> f32 {
        self.axis(self.apps.origin()) + (END + CELL * self.head) * self.k
    }

    /// How thick the dock is.
    pub fn deep(&self) -> f32 {
        if lies(self.edge) { self.apps.h } else { self.apps.w }
    }

    /// Where something is that stands `along` the dock and `up` from its middle, away from the edge of the screen.
    fn on(&self, along: f32, up: f32) -> Point {
        let c = self.apps.center();
        match self.edge {
            0 => point(along, c.y - up),
            TOP => point(along, c.y + up),
            1 => point(c.x + up, along),
            _ => point(c.x - up, along),
        }
    }

    /// A box there, so long and so thick.
    fn mark(&self, at: Point, long: f32, thick: f32) -> Rect {
        if lies(self.edge) { Rect::around(at, long, thick) } else { Rect::around(at, thick, long) }
    }

    pub fn axis(&self, p: Point) -> f32 { if lies(self.edge) { p.x } else { p.y } }

    pub fn cell(&self, i: usize) -> Rect {
        let (at, size) = (self.row() + CELL * i as f32 * self.k, CELL * self.k);
        if lies(self.edge) { Rect::new(at, self.apps.y, size, self.apps.h) } else { Rect::new(self.apps.x, at, self.apps.w, size) }
    }

    fn part(&self, i: usize) -> Rect {
        let (x, w) = self.parts[i];
        if !lies(self.edge) {
            return Rect::new(self.now.x, self.now.y + x * self.k, self.now.w, w * self.k);
        }
        Rect::new(self.now.x + x * self.k, self.now.y, w * self.k, self.now.h)
    }

    pub fn tray(&self) -> Rect {
        self.part(TRAY)
    }

    /// The button of the clipboard, in the drop of the time.
    pub fn clips(&self) -> Rect {
        self.part(CLIPS)
    }

    pub fn keyboard(&self) -> Rect {
        let key = self.part(OSK);
        if key.shorter() > 1.0 && self.parts.iter().enumerate().all(|(i, p)| i == OSK || p.1 <= 1.0) { self.now } else { key }
    }

    /// The network and the loudspeaker, beside it.
    pub fn net(&self) -> Rect {
        self.part(NET)
    }

    pub fn sound(&self) -> Rect {
        self.part(SOUND)
    }

    /// The time and the date.
    pub fn time(&self) -> Rect {
        self.part(TIME)
    }

    /// Where an app's icon rests, and where it is while the glass is `up` around it.
    pub fn icon(&self, i: usize, up: f32) -> Rect {
        let size = ICON * self.k * (1.0 + GROW * up);
        Rect::around(self.on(self.axis(self.cell(i).center()), (2.0 + (RISE - 2.0) * up) * self.k), size, size)
    }
}

fn within(r: Rect, p: Point) -> bool {
    p.x >= r.x && p.x < r.right() && p.y >= r.y && p.y < r.bottom()
}

/// What is in the corner now, in the order of [`PARTS`].
fn shown(c: &Config, s: &State) -> [bool; PARTS.len()] {
    let [tray, clips, net, sound, time, ..] = c.corner;
    let s = s.shown(c);
    let (lang, battery) = (s.lang.is_some(), s.battery.is_some());
    // The moon comes and goes with Do Not Disturb: alone it is no corner.
    let keyboard = c.corner[crate::config::OSK];
    let held = tray || clips || keyboard || net || sound || lang || battery || time;
    [tray, clips, keyboard, net, sound, lang, battery, s.dnd && held, time]
}

/// How wide thing `i` of the corner is with its room; how high at the side of the screen (`tall`).
fn whole(i: usize, tall: bool) -> f32 {
    let (before, picture, after) = PARTS[i];
    match (tall, i) {
        (false, _) => before + picture + after,
        (_, TIME) => HOUR[0],
        _ => STEP,
    }
}

/// Where each thing of the corner goes when these are shown, and how wide its drop is then.
fn corner_parts(shown: [bool; PARTS.len()], c: &Config) -> (Parts, f32) {
    let tall = !lies(c.edge);
    let more = |i: usize| match (i == TIME, tall) {
        (true, true) => (if c.date { HOUR[1] - HOUR[0] } else { 0.0 }) + if shown[..TIME].contains(&true) { APART } else { 0.0 },
        (true, false) if c.seconds => SECONDS,
        _ => 0.0,
    };
    let wide = |i: usize| if shown[i] { whole(i, tall) + more(i) } else { 0.0 };
    let first = shown.iter().position(|s| *s).unwrap_or(TIME);
    let last = shown.iter().rposition(|s| *s).unwrap_or(TIME);
    // The words alone have the same room on both sides. On whole pixels, where the pictures are sharp.
    let ends = |i: usize| ENDS[usize::from(i == TIME)];
    let mut x = if tall { ends(first) } else { (if first == TIME { AFTER } else { FIRST } - PARTS[first].0).round() };
    let sum: f32 = (0..shown.len()).map(wide).sum();
    let mut end = (x + sum + if tall { ends(last) } else if last == TIME { 0.0 } else { FIRST - PARTS[last].2 }).round();
    // Never narrower than it is high.
    x += ((HEIGHT - end).max(0.0) / 2.0).round();
    end = end.max(HEIGHT);
    let parts = std::array::from_fn(|i| {
        let part = (x, wide(i));
        x += part.1;
        part
    });
    (parts, end)
}

/// The key of an app's coming into the dock.
fn coming(path: &str, name: &str) -> ui::Id {
    id(("app-in", path, name))
}

/// An app that was not in the dock so far: it grows into its place from the next frame on.
pub fn comes(ui: &Ui, path: &str, name: &str) {
    ui.put(coming(path, name), 0, 0.0);
}

/// How far an app has grown into its place. One nobody announced is there: the dock is not drawn while
/// its kept picture will do, and is no news after that.
fn came(ui: &Ui, path: &str, name: &str) -> f32 {
    ui.spring(coming(path, name), 0, 1.0, 0.34, 0.7)
}

/// The key of an app's place: it glides there when the order changes.
fn slot(app: &Entry) -> ui::Id {
    id(("dock-slot", &app.path, &app.name))
}

/// Puts app `i` with its middle at `x`, from where it glides home once it is let go.
pub fn hold(ui: &Ui, dock: &Dock, app: &Entry, x: f32) {
    ui.put(slot(app), 0, (x - dock.axis(dock.cell(0).center())) / (CELL * dock.k));
    let hill = id("hill");
    ui.put(hill, 0, x - dock.row());
}

/// How far app `i` is from its place, in DIPs.
pub fn astray(ui: &Ui, dock: &Dock, app: &Entry, i: usize) -> f32 {
    (ui.spring(slot(app), 0, i as f32, 0.3, 0.8) - i as f32) * CELL * dock.k
}

/// How high the glass stands around app `i` now.
pub fn up(ui: &Ui, dock: &Dock, app: &Entry, i: usize) -> f32 {
    let hill = id("hill");
    (1.0 - (dock.axis(dock.cell(i).center()) + astray(ui, dock, app, i) - dock.row() - ui.spring_now(hill, 0)).abs() / (CELL * dock.k)).clamp(0.0, 1.0) * ui.spring_now(hill, 1)
}

/// The launcher's button without its glass. Its sign is white in the light too, except over what is nearly white itself.
pub fn launcher_face(ui: &Ui, r: Rect, touch: Touch) {
    let bright = !ui.white() && ui.behind(r).is_some_and(|l| l > 0.74);
    let t = ui.spring(id("launcher-sign"), 0, f32::from(bright), 0.28, 1.0).clamp(0.0, 1.0);
    let ink = std::array::from_fn(|i| WHITE[i] + (ui.ink.text[i] - WHITE[i]) * t);
    ui.paint.icon(r.center(), Icon::Windows, r.h * 0.42 + touch.flex() * 2.0, ink, touch.t);
}

/// The arrow of the tray: 1 points up, -1 down, and between them its middle goes through, as thick as ever.
fn chevron(up: f32) -> [(f32, f32); 6] {
    let (above, below) = (6.25 + 0.75 * up, 6.25 - 0.75 * up);
    let (tip, end) = (-3.5 * up, 2.75 * up);
    [(-above, end - 0.75), (0.0, tip - 1.5), (above, end - 0.75), (below, end + 0.75), (0.0, tip + 1.5), (-below, end + 0.75)]
}

/// The time and the state of things, without their glass. `acts`: how far the icons of the tray, the
/// clipboard, the keyboard, the network and the sound are in their animations.
pub fn now_face(ui: &Ui, r: Rect, parts: &Parts, clock: &Clock, acts: [f32; 5]) {
    let (c, tall) = (r.center(), clock.tall);
    let k = if tall { r.w } else { r.h } / HEIGHT;
    let s = clock.state;
    // What is on its way out or in fades as its room does.
    let seen: [f32; PARTS.len()] = std::array::from_fn(|i| (parts[i].1 / whole(i, tall)).min(1.0));
    let there = |i: usize| seen[i] > 0.02;
    let middle = |i: usize| {
        if tall { point(c.x, r.y + (parts[i].0 + parts[i].1 / 2.0) * k) } else { point(r.x + (parts[i].0 + (PARTS[i].0 + PARTS[i].1 / 2.0) * seen[i]) * k, c.y) }
    };
    if there(TRAY) {
        let at = middle(TRAY);
        // It points to where the panel comes from, and back at it once that is open: 1 is up, -1 is down.
        let up = ui.spring(id("tray"), 5, if clock.tray { -1.0 } else { 1.0 }, 0.34, 0.72);
        let hop = -3.0 * (std::f32::consts::PI * (1.0 - (1.0 - acts[0]).powi(2))).sin() * up;
        ui.paint.shape(&chevron(up).map(|(dx, dy)| point(at.x + dx * k, at.y + (dy + hop) * k)), faded(ui.ink.text, seen[TRAY]));
    }
    if there(CLIPS) {
        ui.paint.stout(middle(CLIPS), Icon::Clipboard, 22.0 * k, faded(ui.ink.text, seen[CLIPS]), acts[CLIPS]);
    }
    if there(OSK) {
        ui.paint.stout(middle(OSK), Icon::Keyboard, 25.0 * k, faded(ui.ink.text, seen[OSK]), acts[OSK]);
    }
    if there(NET) {
        let net = if !s.online { ui.ink.third } else { ui.ink.text };
        ui.paint.stout(middle(NET), if s.wired { Icon::Cable } else { Icon::Wifi }, 23.0 * k, faded(net, seen[NET]), acts[NET]);
    }
    if there(SOUND) {
        let level = s.sound.map_or(0.0, |v| if v.1 { 0.0 } else { v.0 });
        ui.paint.stout(middle(SOUND), Icon::loud(level), 23.0 * k, faded(ui.ink.text, seen[SOUND]), acts[SOUND]);
    }
    if there(LANG) && let Some(code) = s.lang {
        let txt: String = code.into_iter().collect();
        let chip = Rect::around(middle(LANG), 24.0 * k, 18.0 * k);
        ui.paint.plate(chip, 6.0 * k, faded(ui.ink.fill, seen[LANG]));
        ui.paint.text(chip, &txt, 10.5 * k, Weight::Bold, Side::Middle, faded(ui.ink.text, seen[LANG]));
    }
    if there(BATTERY) && let Some((pct, charging)) = s.battery {
        let at = middle(BATTERY);
        let (bat, seen) = (Rect::new(at.x - 9.25 * k, at.y - 5.0 * k, 16.0 * k, 10.0 * k), seen[BATTERY]);
        let col = if charging { ui.ink.green } else if pct <= 15 { ui.ink.red } else { ui.ink.text };
        ui.paint.ring(bat, 2.5 * k, 1.0, faded(ui.ink.text, 0.72 * seen));
        ui.paint.plate(Rect::new(bat.right() + 0.5, bat.center().y - 2.0 * k, 2.0 * k, 4.0 * k), 1.0, faded(ui.ink.text, 0.72 * seen));
        ui.paint.plate(Rect::new(bat.x + 1.5 * k, bat.y + 1.5 * k, ((bat.w - 3.0 * k) * pct as f32 / 100.0).max(1.5), bat.h - 3.0 * k), 1.0, faded(col, seen));
    }
    if there(MOON) {
        ui.paint.stout(middle(MOON), Icon::Moon, 14.0 * k, faded(ui.ink.text, seen[MOON] * 0.85), 0.0);
    }
    // Between the pictures and the clock, as far as both are there.
    let others = parts[..TIME].iter().map(|p| p.1).sum::<f32>();
    let beside = (others / PARTS[MOON].1).min(1.0);
    if there(TIME) && beside > 0.02 {
        let at = parts[TIME].0 * k;
        let line = if tall { Rect::around(point(c.x, r.y + at + 3.0 * k), 22.0 * k, 1.25 * k) } else { Rect::around(point(r.x + at + LINE.0 * seen[TIME] * k, c.y), 1.25 * k, LINE.1 * k) };
        ui.paint.plate(line, 0.625 * k, faded(ui.ink.text, 0.32 * seen[TIME] * beside));
    }
    if there(TIME) && tall {
        // Of the time what there is room for: the hour and the minute, and its day small below them.
        let room = Rect::new(r.x, r.y + parts[TIME].0 * k, r.w, parts[TIME].1 * k);
        let time = clock.time.split_whitespace().find(|t| t.contains(|c: char| c.is_ascii_digit())).unwrap_or(clock.time);
        let fits = |s: &str, size: f32, weight| size * ((r.w - 9.0 * k) / ui.paint.width(s, size, weight).max(1.0)).min(1.0);
        ui.paint.clipped(room, || {
            let line = |down: f32| Rect::new(r.x, room.bottom() + (down - HOUR[usize::from(!clock.date.is_empty())]) * k, r.w, 20.0 * k);
            ui.paint.text(line(3.0), time, fits(time, 17.0 * k, Weight::Bold), Weight::Bold, Side::Middle, faded(ui.ink.text, seen[TIME]));
            if !clock.date.is_empty() {
                ui.paint.text(line(21.0), clock.date, fits(clock.date, 11.0 * k, Weight::Medium), Weight::Medium, Side::Middle, faded(ui.ink.second, seen[TIME]));
            }
        });
    } else if there(TIME) {
        let room = Rect::new(r.x + parts[TIME].0 * k, r.y, parts[TIME].1 * k, r.h);
        let long = WORDS + (parts[TIME].1 - whole(TIME, false)).max(0.0);
        let words = Rect::new(room.right() - (AFTER + long) * k, c.y - if clock.date.is_empty() { 12.0 } else { 21.5 } * k, long * k, 24.0 * k);
        let draw = || {
            time(ui, words, clock, k, faded(ui.ink.text, seen[TIME]));
            // In a language that writes more than there is room for, it is smaller.
            let size = SIZE[2] * k;
            let size = size * (words.w / ui.paint.width(clock.date, size, Weight::Regular).max(1.0)).min(1.0);
            ui.paint.text(words.grown(4.0).shifted(0.0, 20.5 * k), clock.date, size, Weight::Regular, Side::Middle, faded(ui.ink.text, 0.72 * seen[TIME]));
        };
        // On their way they stay out of what stands beside them.
        if seen[TIME] < 1.0 { ui.paint.clipped(room, draw) } else { draw() }
    }
}

/// The time in the middle of `r`, with what is no number in it smaller, on the same line. While it counts each number has
/// the same room, so that the others stand still.
fn time(ui: &Ui, r: Rect, clock: &Clock, k: f32, ink: ui::ink::Rgba) {
    let text = clock.time;
    let numbers = |c: char| c.is_ascii_digit() || matches!(c, ':' | '.');
    let (from, to) = (text.find(numbers).unwrap_or(0), text.rfind(numbers).map_or(text.len(), |i| i + 1));
    let [large, small] = [SIZE[0] * k, SIZE[1] * k];
    let wide = |s: &str, size: f32| ui.paint.width(s, size, Weight::Bold);
    let digit = if clock.counts { ('0'..='9').map(|c| wide(c.encode_utf8(&mut [0; 4]), large)).fold(0.0, f32::max) } else { 0.0 };
    let number = |c: char| wide(c.encode_utf8(&mut [0; 4]), large).max(if c.is_ascii_digit() { digit } else { 0.0 });
    let [before, after] = [&text[..from], &text[to..]].map(str::trim);
    let side = |s: &str| if s.is_empty() { 0.0 } else { wide(s, small) + 0.24 * large };
    let middle = if clock.counts { text[from..to].chars().map(number).sum() } else { wide(&text[from..to], large) };
    let all = side(before) + middle + side(after);
    // In a region that writes more than there is room for, it is smaller.
    let fit = (r.w / all.max(1.0)).min(1.0);
    let mut x = r.center().x - all * fit / 2.0;
    let mut put = |s: &str, size: f32, w: f32, side: Side| {
        // Both sizes stand on one line.
        let down = 0.36 * (large - size) * fit;
        // With some room on the sides that do not hold it, so that nothing is cut.
        let (left, right) = (if side == Side::Left { 0.0 } else { 4.0 }, if side == Side::Right { 0.0 } else { 4.0 });
        ui.paint.text(Rect::new(x - left, r.y + down, w * fit + left + right, r.h), s, size * fit, Weight::Bold, side, ink);
        x += w * fit;
    };
    if !before.is_empty() {
        put(before, small, side(before), Side::Left);
    }
    if clock.counts {
        for c in text[from..to].chars() {
            put(c.encode_utf8(&mut [0; 4]), large, number(c), Side::Middle);
        }
    } else {
        put(&text[from..to], large, middle, Side::Middle);
    }
    if !after.is_empty() {
        put(after, small, side(after), Side::Right);
    }
}

/// What the user did to it.
pub enum Did {
    Open(Open),
    Menu(usize),
    App(usize),
    Clips,
    Keyboard,
    Tray,
    /// The other button beside the apps.
    Settings,
}

pub struct Clock<'a> {
    /// The whole date, for the hint.
    pub long: &'a str,
    pub time: &'a str,
    /// It has its seconds.
    pub counts: bool,
    /// The dock stands at the side of the screen.
    pub tall: bool,
    /// The tray is open.
    pub tray: bool,
    pub date: &'a str,
    pub state: &'a State,
}

/// What the loudspeaker's hint says.
fn loud(s: &State, speaker: &str) -> String {
    let name = if speaker.is_empty() { "Sound" } else { speaker };
    match s.sound {
        None => "No speakers".into(),
        Some((_, true)) => format!("{name}  \u{b7}  Muted"),
        Some((v, _)) => format!("{name}  \u{b7}  {:.0}%", v * 100.0),
    }
}

/// What the battery's hint says.
fn charge(s: &State) -> String {
    s.battery.map_or_else(String::new, |(pct, charging)| format!("{}  \u{b7}  {pct}%", if charging { "Charging" } else { "Battery" }))
}

/// The app under the pointer.
pub fn under(ui: &Ui, dock: &Dock, apps: usize) -> Option<usize> {
    (0..apps).find(|i| ui.over(dock.cell(*i)))
}

/// Where the dock leaves anything on the screen at rest, shadows and all.
pub fn reach(ui: &Ui, dock: &Dock) -> Rect {
    let b = ui.board.bounds();
    if !lies(dock.edge) { return dock.apps.union(&dock.launcher).union(&dock.now).grown(38.0); }
    if dock.edge == TOP { return Rect::new(0.0, 0.0, b.w, dock.apps.bottom() + 90.0); }
    let y = dock.apps.y - 90.0;
    Rect::new(0.0, y, b.w, b.h - y)
}

/// All that the look of the dock depends on, in a number. None while the pointer has to do with it
/// or an app calls: then it is drawn anew. `shot`: which picture of the screen its glass bends.
pub fn looks(ui: &Ui, dock: &Dock, apps: &[Entry], away: &[Open], clock: &Clock, c: &Config, shot: u64) -> Option<u64> {
    use std::hash::{Hash, Hasher};
    if ui.pointer.down || ui.pointer.released || [dock.launcher, dock.apps, dock.now].into_iter().any(|r| ui.over(r)) || apps.iter().any(|a| a.calls) {
        return None;
    }
    let mut h = std::hash::DefaultHasher::new();
    render::glass::recipe::chosen().hash(&mut h);
    for r in [dock.launcher, dock.apps, dock.now] {
        [r.x, r.y, r.w, r.h].map(f32::to_bits).hash(&mut h);
    }
    for a in apps {
        (&a.path, &a.name, std::rc::Rc::as_ptr(&a.icon) as usize, a.running, a.active).hash(&mut h);
    }
    dock.parts.map(|(x, w)| (x.to_bits(), w.to_bits())).hash(&mut h);
    let away: Vec<_> = away.iter().filter(|o| matches!(o, Open::Launcher | Open::Tools | Open::Run | Open::Now | Open::Tray | Open::Menu(_))).collect();
    format!("{away:?} {:?}", clock.state).hash(&mut h);
    (clock.time, clock.date, clock.tray, c.lift, ui.dark(), ui.tone(), ui.still, shot).hash(&mut h);
    Some(h.finish())
}

/// As [`looks`], for what stands beside the apps: that does not change while the pointer is on them.
pub fn sides(ui: &Ui, dock: &Dock, away: &[Open], clock: &Clock, shot: u64) -> Option<u64> {
    use std::hash::{Hash, Hasher};
    if ui.pointer.down || ui.pointer.released || [dock.launcher, dock.now].into_iter().any(|r| ui.over(r)) {
        return None;
    }
    let mut h = std::hash::DefaultHasher::new();
    render::glass::recipe::chosen().hash(&mut h);
    for r in [dock.launcher, dock.apps, dock.now] {
        [r.x, r.y, r.w, r.h].map(f32::to_bits).hash(&mut h);
    }
    dock.parts.map(|(x, w)| (x.to_bits(), w.to_bits())).hash(&mut h);
    let away = [Open::Launcher, Open::Tools, Open::Run, Open::Now, Open::Tray].map(|o| away.contains(&o));
    format!("{:?}", clock.state).hash(&mut h);
    (away, clock.time, clock.date, clock.tray, ui.dark(), ui.tone(), ui.still, shot).hash(&mut h);
    Some(h.finish())
}

/// `away`: the buttons that are panels now. Their places stay empty until they are back.
/// `tug`: the one in the hand. `kept`: the sides as an earlier frame drew them, while they look like `sides`.
#[allow(clippy::too_many_arguments)]
pub fn draw(
    ui: &Ui, wall: &Canvas, dock: &Dock, apps: &[Entry], away: &[Open], open: bool, clock: &Clock, c: &Config, peeking: bool,
    sides: Option<u64>, kept: &mut Option<(u64, Print, ui::Moves)>, tug: Option<usize>,
) -> Option<Did> {
    let mut did = if let (Some(now), Some((was, print, moves))) = (sides, &*kept) && now == *was {
        ui.board.again(print);
        ui.keep_up(moves);
        None
    } else {
        let ((did, rests), moves) = ui.noted(|| ui.rests(|| beside(ui, wall, dock, away, open, clock)));
        *kept = sides.filter(|_| rests && did.is_none()).and_then(|s| Some((s, ui.board.keep(reach(ui, dock)).ok()?, moves)));
        did
    };
    let round = |r: Rect| r.shorter() / 2.0;

    // The apps. The glass follows the pointer from one to the next.
    let shifted = |r: Rect, by: f32| if lies(dock.edge) { r.shifted(by, 0.0) } else { r.shifted(0.0, by) };
    let middle = |r: Rect| dock.axis(r.center());
    let cells: Vec<_> = (0..apps.len()).map(|i| (shifted(dock.cell(i), astray(ui, dock, &apps[i], i)), ui.touch(id(("app", &apps[i].path, &apps[i].name)), dock.cell(i)))).collect();
    let on = tug.or_else(|| cells.iter().position(|(_, t)| t.hover)).filter(|i| !away.contains(&Open::Menu(*i)));
    let hill = id("hill");
    let k = dock.k;
    let up = ui.spring(hill, 1, if on.is_some() && c.lift { 1.0 } else { 0.0 }, 0.34, 0.62);
    // Only spring between apps. The hover and active marks ride along with the row.
    let row = dock.row();
    let goal = on.map_or_else(|| ui.kept(hill, 3), |i| middle(cells[i].0) - row);
    ui.put(hill, 3, goal);
    if tug.is_none() && on.is_some() && up < 0.04 && ui.spring_now(hill, 2) < 0.04 {
        ui.put(hill, 0, goal);
    }
    let x = row + if tug.is_some() { goal } else { ui.spring(hill, 0, goal, 0.3, 0.74) };
    let bump = dock.mark(dock.on(x, RISE * k * up), 60.0 * k, dock.deep() - 6.0);
    let mut pane = Pane { ..Pane::new(dock.apps, round(dock.apps), ui.tone()).over(wall) };
    if up > 0.01 {
        (pane.other, pane.melt) = (Some((bump, 24.0 * k)), 7.0 * up.clamp(0.0, 1.0));
    }
    pane.light = ui.light(id("dock-light"), dock.apps);
    let _ = ui.board.pane(&pane);
    if dock.joined > 0.0 {
        did = start(ui, wall, dock, away, open).or(did);
    }

    // A short line of light stands under the one in front, and glides to the next one.
    let lens = id("dock-lens");
    let front = apps.iter().position(|a| a.active);
    let there = ui.spring(lens, 1, if front.is_some() { 1.0 } else { 0.0 }, 0.26, 1.0).clamp(0.0, 1.0);
    let goal = front.map_or_else(|| ui.spring_now(lens, 0), |i| middle(cells[i].0) - row);
    if front.is_some() && (there < 0.05 || front == tug) {
        ui.put(lens, 0, goal);
    }
    let lx = ui.spring(lens, 0, goal, 0.34, 0.76);
    if there > 0.01 {
        let far = ((lx - goal).abs() / (CELL * k)).min(1.0);
        let r = dock.mark(dock.foot(row + lx), (15.0 + 12.0 * far) * k * there, 3.4 * k);
        ui.paint.plate(r, r.shorter() / 2.0, faded(ui.ink.text, 0.92 * there));
    }

    // The one in the hand goes over the others.
    let mut turns: Vec<usize> = (0..apps.len()).collect();
    turns.sort_by_key(|i| Some(*i) == tug);
    for i in turns {
        let (app, (cell, touch)) = (&apps[i], &cells[i]);
        let came = came(ui, &app.path, &app.name);
        // An open app has a point of light at its foot.
        let run_t = ui.spring(id(("run-dot", &app.path, &app.name)), 0, if app.running && !app.active { 1.0 } else { 0.0 }, 0.22, 1.0).clamp(0.0, 1.0);
        if run_t > 0.01 {
            ui.paint.disc(dock.foot(middle(*cell)), if app.calls { 2.6 } else { 2.0 * run_t.sqrt() } * k, if app.calls { ui.ink.lit } else { faded(ui.ink.text, 0.55 * run_t) });
        }
        if app.path == crate::art::BIN {
            // It stands apart from the apps, and lights up under files that are held over it.
            ui.paint.plate(dock.mark(dock.on(dock.axis(cell.origin()), 0.0), 1.5, 26.0 * k), 0.75, faded(ui.ink.text, 0.22));
            let aimed = ui.spring(id("bin aimed"), 1, ui.kept(id("bin aimed"), 0), 0.18, 1.0).clamp(0.0, 1.0);
            ui.paint.disc(cell.center(), 25.0 * k, faded(ui.ink.hover, 2.0 * aimed));
        }
        if away.contains(&Open::Menu(i)) {
            continue;
        }
        // A hop, a smaller one, and still.
        let hop = ui.spring(id(("hop", &app.path)), 0, if app.calls { 1.0 } else { 0.0 }, if app.calls { 0.62 } else { 0.01 }, 0.46);
        let up = self::up(ui, dock, app, i);
        let hop = if app.calls { 10.0 * k * (4.0 * hop * (1.0 - hop)).abs().min(1.0) } else { 0.0 };
        let r = dock.icon(i, up);
        let r = Rect::around(dock.on(middle(r) + astray(ui, dock, app, i), (2.0 + (RISE - 2.0) * up) * k + hop), r.w, r.h);
        let face = r.grown(-0.04 * r.w * touch.flex() - 0.3 * r.w * (1.0 - came).max(0.0));
        // On its way between its two sizes a kept picture will do; where it comes to rest it is drawn in full.
        if came < 0.98 {
            let size = tidy(app, face.w);
            let faded = came.clamp(0.0, 1.0);
            ui.paint.rounded(face.grown(face.w), 0.0, faded, || growing(ui, Rect::around(face.center(), size, size), app, dock.icon(i, 1.0).w));
        } else if up > 0.001 && up < 0.999 {
            let size = tidy(app, face.w);
            growing(ui, Rect::around(face.center(), size, size), app, dock.icon(i, 1.0).w);
        } else {
            app_face(ui, face, app);
        }
        if ui.pointer.menu && touch.hover {
            did = Some(Did::Menu(i));
        }
        if touch.clicked {
            did = Some(Did::App(i));
        }
    }

    // Its name floats beyond it, a drop of its own.
    let named = on.filter(|_| !open && c.names && !peeking && tug.is_none());
    let seen = ui.spring(hill, 2, if named.is_some() { 1.0 } else { 0.0 }, 0.26, 1.0);
    if let Some(app) = apps.get(((x - row) / (CELL * k)).max(0.0) as usize).filter(|_| seen > 0.02) {
        let off = dock.deep() / 2.0 + if c.lift { RISE * k } else { 0.0 } + 12.0 - 8.0 * (1.0 - seen);
        name(ui, wall, dock, x, off, &app.name, seen);
    }

    if ui.pointer.menu && did.is_none() && ui.over(dock.launcher) {
        did = Some(Did::Open(Open::Tools));
    }
    if ui.pointer.menu && did.is_none() && !open && [dock.launcher, dock.apps, dock.now].into_iter().any(|r| ui.over(r)) {
        did = Some(Did::Settings);
    }
    did
}

fn group_face(ui: &Ui, r: Rect, app: &Entry) -> bool {
    let symbol = if app.path == MORE { Icon::Dots } else if crate::config::folder_id(&app.path).is_some() { Icon::Folder } else { return false };
    ui.paint.plate(r, r.w * 0.28, ui.ink.hover);
    ui.paint.icon(r.center(), symbol, r.w * 0.65, ui.ink.text, 0.0);
    true
}

/// Apps that just left draw in where they stood while the row closes up.
pub fn leaving(ui: &Ui, dock: &Dock, gone: &mut Vec<(Entry, f32)>) {
    gone.retain(|(app, x)| {
        let k = ui.spring_from(id(("app-out", &app.path, &app.name)), 0, 1.0, 0.0, 0.26, 1.0).clamp(0.0, 1.0);
        if k < 0.02 {
            return false;
        }
        let size = dock.icon(0, 0.0).w * (0.4 + 0.6 * k);
        let face = Rect::around(dock.on(*x, 2.0 * dock.k), size, size);
        ui.paint.rounded(face.grown(size), 0.0, k, || growing(ui, face, app, dock.icon(0, 1.0).w));
        true
    });
}

/// The launcher's button: a drop of its own, or a sign on the glass of the apps.
fn start(ui: &Ui, wall: &Canvas, dock: &Dock, away: &[Open], open: bool) -> Option<Did> {
    if away.iter().any(|o| matches!(o, Open::Launcher | Open::Tools | Open::Run)) {
        ui.away(id("launcher"));
        return None;
    }
    let wash = if ui.white() { white(0.09) } else { black(0.05) };
    let touch = ui.touch(id("launcher"), dock.launcher);
    let r = ui.give(id("launcher"), &touch, dock.launcher);
    if dock.joined < 1.0 {
        let light = ui.light(id("launcher-light"), dock.launcher);
        let _ = ui.board.pane(&Pane { light, opacity: 1.0 - dock.joined, ..Pane::new(r, r.shorter() / 2.0, ui.tone()).over(wall) });
    }
    // On the glass of the apps a smaller disc lights up, inside of its edge.
    ui.paint.disc(r.center(), r.w / 2.0 - 7.0 * dock.k * dock.joined, faded(wash, touch.wash));
    launcher_face(ui, r, touch);
    if !open {
        ui.hint(&touch, "Apps", dock.launcher);
    }
    touch.clicked.then_some(Did::Open(Open::Launcher))
}

/// The launcher's drop at one side of the apps, the time and the state of things at the other.
fn beside(ui: &Ui, wall: &Canvas, dock: &Dock, away: &[Open], open: bool, clock: &Clock) -> Option<Did> {
    let mut did = None;
    let wash = if ui.white() { white(0.09) } else { black(0.05) };
    let round = |r: Rect| r.shorter() / 2.0;
    let k = dock.k;

    // Standing with the apps it comes after their glass.
    if dock.joined <= 0.0 {
        did = start(ui, wall, dock, away, open);
    }

    // The time and the state of things.
    if !away.contains(&Open::Now) && dock.cornered() {
        let tray = ui.touch(id("tray"), dock.tray());
        let clips = ui.touch(id("clips"), dock.clips());
        let key = dock.keyboard();
        let keyboard = ui.touch(id("osk"), key);
        let rest = if lies(dock.edge) {
            Rect::new(key.right(), dock.now.y, (dock.now.right() - key.right()).max(0.0), dock.now.h)
        } else {
            Rect::new(dock.now.x, key.bottom(), dock.now.w, (dock.now.bottom() - key.bottom()).max(0.0))
        };
        let touch = ui.touch(id("now"), rest);
        let r = ui.give(id("now"), &touch, dock.now);
        let light = ui.light(id("corner-light"), dock.now);
        let _ = ui.board.pane(&Pane { light, ..Pane::new(r, round(r), ui.tone()).over(wall) });
        ui.paint.plate(r, round(r), faded(wash, touch.wash));
        if dock.tray().shorter() > 1.0 {
            ui::controls::pressed(ui, id("tray"), &tray, Rect::around(dock.tray().center(), 36.0 * k, 36.0 * k), white(0.0), 1.0);
        }
        if !open { ui.hint(&tray, "System tray", dock.tray()); }
        if tray.clicked { did = Some(Did::Tray); }
        if dock.clips().shorter() > 1.0 {
            ui::controls::pressed(ui, id("clips"), &clips, Rect::around(dock.clips().center(), 36.0 * k, 36.0 * k), white(0.0), 1.0);
        }
        if key.shorter() > 1.0 {
            ui::controls::pressed(ui, id("osk"), &keyboard, Rect::around(key.center(), 36.0 * k, 36.0 * k), white(0.0), 1.0);
            if !open { ui.hint(&keyboard, "On-Screen Keyboard", key); }
            if keyboard.clicked { did = Some(Did::Keyboard); }
        }
        let acts = [tray.t, clips.t, keyboard.t, ui.act_in(id("net"), &touch, dock.net()), ui.act_in(id("sound"), &touch, dock.sound())];
        // Drawing together to nothing, or coming out of it, it holds its words in.
        if r.shorter() < HEIGHT * k - 4.0 {
            ui.paint.rounded(r, round(r), (r.shorter() / (HEIGHT * k)).clamp(0.0, 1.0), || now_face(ui, r, &dock.parts, clock, acts));
        } else {
            now_face(ui, r, &dock.parts, clock, acts);
        }
        if !open {
            ui.hint(&clips, "Clipboard", dock.clips());
            if ui.over(dock.net()) {
                let told = crate::told::now().map(|t| t.net).filter(|n| !n.is_empty());
                ui.hint(&touch, &told.unwrap_or_else(|| if clock.state.online { "Connected".into() } else { "Not connected".into() }), dock.net());
            } else if ui.over(dock.sound()) {
                ui.hint(&touch, &loud(clock.state, &crate::told::now().unwrap_or_default().speaker), dock.sound());
            } else if ui.over(dock.part(LANG)) {
                ui.hint(&touch, "Keyboard language", dock.part(LANG));
            } else if ui.over(dock.part(BATTERY)) {
                ui.hint(&touch, &charge(clock.state), dock.part(BATTERY));
            } else if ui.over(dock.part(MOON)) {
                ui.hint(&touch, "Do Not Disturb", dock.part(MOON));
            } else if ui.over(dock.time()) {
                ui.hint(&touch, clock.long, dock.time());
            }
        }
        if clips.clicked {
            did = Some(Did::Clips);
        }
        if touch.clicked {
            did = Some(Did::Open(Open::Now));
        }
    } else {
        ["now", "tray", "clips", "osk", "net", "sound"].iter().for_each(|n| ui.away(id(n)));
    }
    did
}

fn growing(ui: &Ui, r: Rect, app: &Entry, most: f32) {
    if group_face(ui, r, app) { return; }
    if let Some(icon) = app.icon.on(ui) {
        ui.paint.growing_image(r, &icon, most);
    }
}

/// An app's icon in `r`.
pub fn app_face(ui: &Ui, r: Rect, app: &Entry) {
    if group_face(ui, r, app) { return; }
    let size = tidy(app, r.w);
    if let Some(icon) = app.icon.on(ui) {
        ui.paint.small_image(Rect::around(r.center(), size, size), &icon);
    }
}

/// The name of what stands `along` the dock, `off` its middle.
fn name(ui: &Ui, wall: &Canvas, dock: &Dock, along: f32, off: f32, s: &str, seen: f32) {
    let w = (ui.paint.width(s, 13.0, Weight::Medium) + 28.0).min(260.0);
    let r = Rect::around(dock.on(along, off + if lies(dock.edge) { 15.0 } else { w / 2.0 }), w, 30.0);
    let pane = Pane { look: Recipe::hint(ui.tone()), opacity: seen.clamp(0.0, 1.0), ..Pane::new(r, 15.0, ui.tone()).over(wall) };
    let _ = ui.board.pane(&pane);
    let words = Rect::new(r.x + 13.0, r.y, r.w - 26.0, r.h);
    ui.paint.text(words, s, 13.0, Weight::Medium, Side::Middle, faded(ui.ink.text, seen));
}

#[cfg(test)]
mod tests {
    use super::*;

    const SCREEN: Rect = Rect { x: 0.0, y: 0.0, w: 1920.0, h: 1080.0 };

    fn config(left: bool, apart: bool) -> Config {
        Config { left, apart, ..Config::default() }
    }

    /// All icons once grew in anew whenever the dock had been shown from its kept picture.
    #[test]
    fn the_arrow_turns_over_and_is_never_flat() {
        assert_eq!(chevron(1.0), [(-7.0, 2.0), (0.0, -5.0), (7.0, 2.0), (5.5, 3.5), (0.0, -2.0), (-5.5, 3.5)]);
        let down = chevron(-1.0);
        assert_eq!((down[1], down[4], down[2], down[3]), ((0.0, 2.0), (0.0, 5.0), (5.5, -3.5), (7.0, -2.0)));
        assert!((0..=20).map(|i| chevron(i as f32 / 10.0 - 1.0)).all(|c| c[4].1 - c[1].1 == 3.0 || (c[4].1 - c[1].1 - 3.0).abs() < 1e-5));
    }

    #[test]
    fn only_an_app_that_comes_grows_in() {
        let mut ui = Ui::new(&render::Device::new().unwrap(), (64, 64), 1.0, true).unwrap();
        let mut look = |rest: u32| {
            (0..=rest).for_each(|_| ui.advance(0.01));
            (came(&ui, "a", "A"), came(&ui, "b", "B"))
        };
        assert_eq!(look(0), (1.0, 1.0));
        assert_eq!(look(1), (1.0, 1.0));
        assert_eq!(look(500), (1.0, 1.0));
        comes(&ui, "b", "B");
        ui.advance(0.01);
        assert!(came(&ui, "a", "A") == 1.0 && came(&ui, "b", "B") < 0.5);
        (0..200).for_each(|_| {
            ui.advance(0.01);
            came(&ui, "b", "B");
        });
        assert!((came(&ui, "b", "B") - 1.0).abs() < 0.01);
    }

    /// The launcher opens, stands and goes, with moments in which nothing is drawn: every icon stays whole.
    #[test]
    fn the_icons_stand_still_around_the_launcher() {
        let app = |n: usize| crate::art::App {
            name: format!("App {n}"),
            start: crate::open::Start::Id(String::new()),
            path: format!(r"C:\Apps\{n}.exe"),
            icon: shelldata::Image { width: 1, height: 1, bgra: vec![255; 4] },
            light: WHITE,
            running: n == 3,
            active: n == 3,
            kept: true,
            far: None,
        };
        let mut s = crate::scene::Scene::new(&render::Device::new().unwrap(), (1280, 720), 1.0, true).unwrap();
        s.dock_only = true;
        let stock = s.stock(crate::art::Art { wallpaper: None, docked: (0..4).map(app).collect(), all: Vec::new() }).unwrap();
        s.furnish(stock);
        s.ui.still = false;
        let run = |s: &mut crate::scene::Scene, what: &str| {
            for i in 0..300 {
                s.frame(0.01).unwrap();
                let dock = Dock::gliding(&s.ui, &s.dock(), 0.3, 90.0);
                let mark = dock.row() + s.ui.spring_now(id("dock-lens"), 0);
                let drift = mark - dock.icon(3, 0.0).center().x;
                assert!(drift.abs() < 0.01, "active marker off by {drift} on frame {i} {what}");
                for n in 0..4 {
                    let grown = s.ui.spring_now(coming(&format!(r"C:\Apps\{n}.exe"), &format!("App {n}")), 0);
                    // 0 where none is kept, while the dock is shown from its picture.
                    assert!(grown == 1.0 || grown == 0.0, "app {n} is at {grown}, frame {i} {what}");
                }
            }
        };
        run(&mut s, "at the start");
        for joined in [false, true] {
            s.config.joined = joined;
            run(&mut s, "placing Start");
            s.toggle(Some(Open::Launcher));
            run(&mut s, "opening");
            s.toggle(None);
            run(&mut s, "closing");
        }
    }

    /// The light in the glass of an open panel comes up under the pointer and goes out behind it.
    #[test]
    fn an_open_panel_is_lit_where_the_pointer_is() {
        let mut s = crate::scene::Scene::new(&render::Device::new().unwrap(), (1280, 1000), 1.0, true).unwrap();
        (s.dock_only, s.ui.still) = (true, false);
        let stock = s.stock(crate::art::Art { wallpaper: None, docked: Vec::new(), all: Vec::new() }).unwrap();
        s.furnish(stock);
        s.toggle(Some(Open::Now));
        let light = |s: &mut crate::scene::Scene, at: Option<ui::Point>| {
            s.ui.pointer.at = at;
            for _ in 0..200 {
                s.frame(0.01).unwrap();
            }
            s.ui.spring_now(id("panel-light"), 245)
        };
        assert!(light(&mut s, None) < 0.02);
        let middle = s.cover().unwrap().center();
        assert!(light(&mut s, Some(middle)) > 0.9);
        assert!(light(&mut s, None) < 0.02);
    }

    /// The icon rides home on a round drop: its corners are back before the drop is gone, and it lands as large as it stays.
    #[test]
    fn an_icon_comes_back_from_its_menu_whole() {
        let app = |n: usize| crate::art::App {
            name: format!("App {n}"), start: crate::open::Start::Id(String::new()), path: format!(r"C:\Apps\{n}.exe"),
            icon: shelldata::Image { width: 1, height: 1, bgra: vec![255; 4] }, light: WHITE,
            running: false, active: false, kept: true, far: None,
        };
        let size = (1280usize, 720usize);
        let dev = render::Device::new().unwrap();
        // The processor draws the edge of a picture that is made smaller a little harder than a graphics card does: 20 there.
        let slight = if dev.soft() { 24 } else { 16 };
        let mut s = crate::scene::Scene::new(&dev, (size.0 as u32, size.1 as u32), 1.0, true).unwrap();
        s.dock_only = true;
        let stock = s.stock(crate::art::Art { wallpaper: None, docked: (0..4).map(app).collect(), all: Vec::new() }).unwrap();
        s.furnish(stock);
        s.ui.still = false;
        let r = s.dock().icon(1, 0.0).grown(4.0);
        // Closed at rest, with the pointer on it, and before it was open: then the icon still shrinks from under the pointer.
        for (open, on) in [(300, false), (300, true), (20, true)] {
            s.ui.pointer.at = on.then(|| r.center());
            (0..200).for_each(|_| { s.frame(1.0 / 165.0).unwrap(); });
            s.toggle(Some(Open::Menu(1)));
            (0..open).for_each(|_| { s.frame(1.0 / 165.0).unwrap(); });
            s.toggle(None);
            let look = |s: &crate::scene::Scene| -> Vec<u8> {
                let all = s.ui.board.read().unwrap();
                let row = |y: usize| (r.x as usize..r.right() as usize).map(move |x| (y * size.0 + x) * 4 + 1);
                (r.y as usize..r.bottom() as usize).flat_map(row).map(|i| all[i]).collect()
            };
            let mut was = look(&s);
            let mut moving = true;
            for _ in 0..200 {
                s.frame(1.0 / 165.0).unwrap();
                let now = look(&s);
                let most = was.iter().zip(&now).map(|(a, b)| a.abs_diff(*b)).max().unwrap();
                if moving && !s.landing() {
                    assert!(most < slight, "it jumps by {most} after {open} frames, pointer on it: {on}");
                    moving = false;
                }
                was = now;
            }
            assert!(!moving);
        }
    }

    /// Every mix of the switches of the corner, with and without the moon, a battery and a second language.
    fn corners() -> impl Iterator<Item = (Config, State)> {
        (0..1u32 << 11).map(|n| {
            let on = |i: u32| n >> i & 1 == 1;
            let s = State { dnd: on(8), battery: on(9).then_some((82, false)), lang: on(10).then_some(['E', 'N']), ..State::default() };
            (Config { corner: std::array::from_fn(|i| on(i as u32)), seconds: n % 3 == 0, ..Config::default() }, s)
        })
    }

    #[test]
    fn the_corner_holds_what_is_shown_and_nothing_lies_on_another() {
        for (c, s) in corners() {
            let shown = shown(&c, &s);
            let (parts, end) = corner_parts(shown, &c);
            if !shown.contains(&true) {
                assert!(!Dock::place(SCREEN, 6, &c, &s).cornered());
                continue;
            }
            let (what, mut last) = (format!("{:?} {s:?}", c.corner), None);
            let mut first = 0.0;
            for i in (0..shown.len()).filter(|i| shown[*i]) {
                let more = if i == TIME && c.seconds { SECONDS } else { 0.0 };
                let (l, r) = (parts[i].0 + PARTS[i].0, parts[i].0 + PARTS[i].0 + PARTS[i].1 + more);
                match last {
                    None => first = l,
                    Some(last) => assert!(l - last >= 3.0, "{i} lies on the one before it: {what}"),
                }
                // Its corners are within the round ends of the glass.
                let (high, round) = (if i == TIME { 21.0 } else { 10.5 }, HEIGHT / 2.0);
                for x in [l, r] {
                    let out = (round - x).max(x - (end - round)).max(0.0);
                    assert!(f32::hypot(out, high) < round - 1.0, "{i} is not within the glass: {what}");
                }
                last = Some(r);
            }
            assert!(((end - last.unwrap()) - first).abs() <= AFTER - FIRST, "not in the middle: {what}");
            assert!((0..shown.len()).all(|i| shown[i] == (parts[i].1 > 0.0)), "{what}");
            // Hidden is hidden, and with nothing left there is no moon either.
            let some = (0..shown.len()).any(|i| i != MOON && shown[i]);
            assert_eq!((shown[TRAY], shown[CLIPS], shown[NET], shown[SOUND], shown[MOON]), (c.corner[0], c.corner[1], c.corner[2], c.corner[3], s.dnd && some));
            assert_eq!((shown[BATTERY], shown[LANG]), (c.corner[5] && s.battery.is_some(), c.corner[6] && s.lang.is_some()), "{what}");
            assert_eq!(shown[OSK], c.corner[crate::config::OSK], "{what}");
            assert_eq!(shown[TIME], c.corner[4], "{what}");
        }
    }

    #[test]
    fn the_dock_keeps_its_place_whatever_the_corner_holds() {
        for (c, s) in corners() {
            for (left, apart, size) in [(false, false, 0), (false, true, 1), (true, false, 2)] {
                let d = Dock::place(SCREEN, 6, &Config { left, apart, size, ..c.clone() }, &s);
                assert!(d.launcher.x >= LIFT && d.launcher.right() < d.apps.x);
                if !d.cornered() {
                    assert!(left || apart || ((d.launcher.x + d.apps.right()) / 2.0 - SCREEN.w / 2.0).abs() <= 1.0, "what is left stands in the middle");
                    continue;
                }
                assert!(d.apps.right() < d.now.x && d.now.right() <= SCREEN.w - LIFT);
                match (left, apart) {
                    (true, _) => assert_eq!(d.launcher.x, LIFT),
                    (_, true) => assert!((d.now.right() - (SCREEN.w - LIFT)).abs() < 0.01),
                    _ => assert!(((d.launcher.x + d.now.right()) / 2.0 - SCREEN.w / 2.0).abs() <= 1.0),
                }
            }
        }
    }

    /// The window of the dock draws only while a frame asks for the next one: the last of them is the
    /// finished picture, the same as that of a dock which stood like this from the start.
    #[test]
    fn the_last_frame_of_a_switch_in_the_corner_is_the_finished_one() {
        let scene = |c: &Config| {
            let mut s = crate::scene::Scene::new(&render::Device::new().unwrap(), (900, 200), 1.0, true).unwrap();
            s.dock_only = true;
            let stock = s.stock(crate::art::Art { wallpaper: None, docked: Vec::new(), all: Vec::new() }).unwrap();
            s.furnish(stock);
            s.config = c.clone();
            s.state = State { battery: Some((82, false)), lang: Some(['E', 'N']), dnd: true, online: true, ..State::default() };
            s.ui.still = false;
            s
        };
        let rest = |s: &mut crate::scene::Scene| {
            let drawn = (0..600).take_while(|_| s.frame(1.0 / 120.0).unwrap()).count();
            assert!(drawn < 600, "it never comes to rest");
            (drawn, s.ui.board.read().unwrap())
        };
        for apart in [false, true] {
            let all = Config { apart, corner: [true; crate::config::CORNER.len()], ..Config::default() };
            let mut s = scene(&all);
            rest(&mut s);
            for i in 0..=all.corner.len() {
                for on in [false, true] {
                    // The last time all of them at once.
                    if i < all.corner.len() { s.config.corner[i] = on } else { s.config.corner.fill(on) }
                    let minute = || std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs() / 60;
                    let began = minute();
                    // The window does it with every minute: else the clock is that of when the scene was made.
                    s.tick();
                    let (drawn, seen) = rest(&mut s);
                    assert!(drawn > 5, "{i} changed at once");
                    let goal = s.dock();
                    for (n, (x, w)) in goal.parts.into_iter().enumerate() {
                        let part = 13 + 2 * n as u8;
                        assert_eq!((s.ui.spring_now(id("dock"), part), s.ui.spring_now(id("dock"), part + 1)), (x, w), "{i} {on}: {n} is not there yet");
                    }
                    let (_, whole) = rest(&mut scene(&s.config));
                    // The clock may have gone on between the two pictures.
                    if minute() != began {
                        continue;
                    }
                    let far = seen.iter().zip(&whole).map(|(a, b)| a.abs_diff(*b)).max();
                    let off: Vec<_> = seen.chunks(4).zip(whole.chunks(4)).enumerate().filter(|(_, (a, b))| a.iter().zip(*b).any(|(a, b)| a.abs_diff(*b) > 2)).map(|(n, _)| (n % 900, n / 900)).collect();
                    let (across, down) = (off.iter().map(|p| p.0), off.iter().map(|p| p.1));
                    assert!(far <= Some(2), "{i} {on}: the last frame is {far:?} off, {} dots from {:?} to {:?}, {:?} to {:?}; parts {:?}", off.len(), across.clone().min(), across.max(), down.clone().min(), down.max(), goal.parts);
                }
            }
        }
    }

    #[test]
    fn without_the_button_the_row_stands_in_the_middle() {
        let c = config(false, false);
        let mut d = Dock::place(SCREEN, 6, &c, &State::default());
        let button = d.launcher;
        d.close_up(&c);
        assert!(((d.apps.x + d.now.right()) / 2.0 - SCREEN.w / 2.0).abs() <= 1.0);
        assert_eq!(d.launcher.x, button.x);
    }

    #[test]
    fn the_glass_closes_up_where_the_button_stood_on_it() {
        for (left, apart) in [(false, false), (false, true), (true, false), (true, true)] {
            let c = Config { joined: true, ..config(left, apart) };
            let whole = Dock::place(SCREEN, 6, &c, &State::default());
            let mut d = Dock::place(SCREEN, 6, &c, &State::default());
            d.close_up(&c);
            let ends = |d: &Dock| (d.cell(0).x - d.apps.x, d.apps.right() - d.cell(5).right());
            assert!((ends(&d).0 - ends(&d).1).abs() < 0.01, "{left} {apart}: {:?}", ends(&d));
            assert!((whole.apps.w - d.apps.w - CELL * d.k).abs() < 0.01 && d.launcher == whole.launcher);
            if left {
                assert_eq!(d.apps.x, whole.apps.x);
            } else if apart {
                assert!((d.apps.center().x - SCREEN.w / 2.0).abs() <= 1.0);
            } else {
                assert!(((d.apps.x + d.now.right()) / 2.0 - SCREEN.w / 2.0).abs() <= 1.0);
            }
            if apart {
                assert_eq!(d.now.x, whole.now.x);
            } else {
                assert!((d.now.x - d.apps.right() - (whole.now.x - whole.apps.right())).abs() < 0.01);
            }
        }
    }

    #[test]
    fn with_the_time_apart_the_apps_alone_stand_in_the_middle() {
        let c = config(false, true);
        let mut d = Dock::place(SCREEN, 6, &c, &State::default());
        let corner = d.now.x;
        d.close_up(&c);
        assert!((d.apps.center().x - SCREEN.w / 2.0).abs() <= 1.0);
        assert_eq!(d.now.x, corner);
    }

    #[test]
    fn against_the_left_the_row_closes_the_gap() {
        let c = config(true, false);
        let mut d = Dock::place(SCREEN, 6, &c, &State::default());
        d.close_up(&c);
        assert_eq!(d.apps.x, d.launcher.x);
    }

    #[test]
    fn a_press_on_a_button_is_not_one_beside_the_panel() {
        let mut d = Dock::place(SCREEN, 3, &config(false, false), &State::default());
        d.close_up(&config(false, false));
        let open = [Open::Launcher];
        assert!(d.button(3, &open, d.cell(0).center()));
        assert!(d.button(3, &open, d.now.center()));
        assert!(!d.button(3, &open, point(5.0, 5.0)));
        // Its own place is bare while it is the panel, and so is that of an app with its menu open.
        assert!(!d.button(0, &open, d.launcher.center()));
        assert!(!d.button(3, &[Open::Menu(1)], d.cell(1).center()));
    }
}

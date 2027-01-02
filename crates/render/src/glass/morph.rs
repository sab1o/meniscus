//! A control turns into the sheet it opens and back, as a drop of glass does. One spring carries the glass from the
//! button to the sheet: it leaves as a small drop, is thrown away from the button, lets go of that after a tenth of a
//! second and floats into its place. The button draws together meanwhile and is swallowed by it: a drop as well, it
//! is drawn out towards the glass that hangs on it, and springs back when that lets go or has sunk into it. On its way
//! the glass is a strong lens, which its contents swim up through. Closing, all of it runs back into the button.
//! A large sheet comes out of the middle of its button as a menu does out of a place: the button stays as it is.
//! Pure: the caller gives the time since its last frame.

use super::geometry::{Point, Rect, point};
use super::spring::{FINE, LENGTH, Spring};

/// Response and damping ratio.
type Pace = (f32, f32);
/// How the button turns into the sheet, and the sheet into the button.
const EJECT: Pace = (0.35, 0.75);
const ABSORB: Pace = (0.49, 0.8);
/// The same for a menu that comes out of a place.
const POUR: Pace = (0.32, 0.75);
const DRAIN: Pace = (0.51, 0.78);
/// What is on it comes up more slowly than it opens, soft at first, and all of it fades before it is back.
const ROWS: [Pace; 2] = [(0.15, 1.0), (0.3, 1.0)];
const ROWS_BLUR: f32 = 9.0;
const FADES: Pace = (0.15, 1.0);
/// Those are right for a sheet of this size (the root of its area). A larger one is damped so much less for each time
/// it is e times as large, so that its swing looks the same, and is quicker by as much: it settles in the same time.
const LIGHT: f32 = 300.0;
const HEAVY: f32 = 0.055;
/// How a wide button draws together.
const DRAW: Pace = (0.21, 1.0);
/// What throws the glass, rounds it and makes it a lens lets go after so many seconds.
const LET_GO: f32 = 0.1;
const POURS: f32 = 0.07;
/// How far the glass is thrown from its button, how far the button gives as the glass comes back, and how soon.
const THROW: f32 = 120.0;
const TOSS: f32 = 80.0;
const GIVE: f32 = 40.0;
const KICK: Pace = (0.24, 1.0);
/// The lens a drop is: how high it is where the glass is `WIDE`, how soon it is there, and how it wears off opening
/// and closing.
const LENS: f32 = 75.0;
const WIDE: f32 = 250.0;
const SWELL: Pace = (0.14, 1.0);
const FLATTEN: [Pace; 2] = [(0.28, 1.0), (0.42, 1.0)];
/// How soft the contents are in it, and how much larger, in a low sheet and in a high one. How that comes and goes.
const SOFT: f32 = 4.0;
const ZOOM: [f32; 2] = [1.65, 1.2];
const HIGH: [f32; 2] = [215.0, 520.0];
const BLUR: Pace = (0.21, 1.0);
const CLEAR: Pace = (0.315, 0.8);
/// How readily the glass and the button run into one, how far apart they are then at most, and how that comes and goes.
const MELT: f32 = 20.0;
const NECK: f32 = 6.0;
const JOIN: Pace = (0.07, 1.0);
const PART: Pace = (0.42, 1.0);
/// How far the button is drawn out by the glass on it (natural logarithm of how much longer), how soon, and how it
/// springs back. How much of that its face goes along with.
const PULL: f32 = 0.24;
const TUG: Pace = (0.09, 1.0);
const RECOIL: Pace = (0.26, 0.3);
const FACE: f32 = 0.35;
/// The furthest a sheet of the size `LIGHT` or less grows past its own; a larger one in proportion.
const PAST: f32 = 28.0;
/// A box no larger than this is a place that was clicked, and the glass comes out of it as if it were a button so large.
const PLACE: f32 = 14.0;
const BUTTON: f32 = 44.0;
/// How it takes on another size while it is there.
const RESHAPE: Pace = (0.32, 0.72);

/// One end of the morph as it is shown: its top left corner, scale, opacity and gaussian blur.
#[derive(Clone, Copy, Debug)]
pub struct Layer {
    pub origin: Point,
    pub scale: Point,
    pub opacity: f32,
    pub blur: f32,
}

impl Default for Layer {
    fn default() -> Self {
        Self { origin: Point::default(), scale: Point::default(), opacity: 0.0, blur: 0.0 }
    }
}

/// A box that takes on new places without a jump: centre and size.
#[derive(Clone, Copy)]
struct Place([Spring; 4]);

impl Place {
    fn parts(r: Rect) -> [f32; 4] {
        [r.center().x, r.center().y, r.w, r.h]
    }

    fn at(r: Rect) -> Self {
        Self(Self::parts(r).map(Spring::at))
    }

    fn step(&mut self, to: Rect, dt: f32) -> bool {
        self.0.iter_mut().zip(Self::parts(to)).fold(false, |live, (s, to)| s.step_within(LENGTH, to, RESHAPE.0, RESHAPE.1, dt) | live)
    }

    fn rect(&self) -> Rect {
        let [x, y, w, h] = self.0.map(|s| s.x);
        Rect::around(point(x, y), w.max(0.0), h.max(0.0))
    }
}

#[derive(Clone)]
pub struct Morph {
    from: Rect,
    goal: Rect,
    corner: f32,
    /// Where both are on their way to `from` and `goal`.
    home: Place,
    sheet: Place,
    opening: bool,
    /// Whether it comes out of a place and not out of a button.
    pops: bool,
    /// Whether it leaves its button alone, or is to once it is there.
    apart: bool,
    grows_up: bool,
    /// For how long it has gone this way.
    since: f32,
    /// How far along it is: 0 the button, 1 the sheet.
    grown: Spring,
    /// How much of it all there is, where it has no button to turn into, and of what is on it.
    shown: Spring,
    rows: Spring,
    /// The corner of the glass as if it had the width of its sheet.
    round: Spring,
    /// How wide the button is: 0 round, 1 all of it.
    wide: Spring,
    /// How much is there of what throws the glass, and the button.
    thrown: Spring,
    gives: Spring,
    lens: Spring,
    soft: Spring,
    melt: Spring,
    /// How far the button is drawn out: higher and narrower above 0, wider and flatter below.
    flex: Spring,
}

fn mix(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

/// `at` between two ends, or in the middle where they leave it no room.
fn between(at: f32, from: f32, to: f32) -> f32 {
    if from > to { (from + to) / 2.0 } else { at.max(from).min(to) }
}

impl Morph {
    /// A morph at rest at one of its ends, about to leave for the other.
    pub fn new(from: Rect, goal: Rect, corner: f32, opening: bool) -> Self {
        let end = if opening { 0.0 } else { 1.0 };
        let pops = from.w.max(from.h) <= PLACE;
        let [none, all] = [0.0, 1.0].map(Spring::at);
        Self {
            from,
            goal,
            corner,
            home: Place::at(from),
            sheet: Place::at(goal),
            opening,
            pops,
            apart: false,
            grows_up: false,
            since: 0.0,
            grown: Spring::at(end),
            shown: Spring::at(if pops { end } else { 1.0 }),
            rows: Spring::at(end),
            round: Spring::at(if opening { goal.w / 2.0 } else { corner }),
            wide: Spring::at(1.0 - end),
            thrown: none,
            gives: none,
            lens: if opening { all } else { none },
            soft: none,
            melt: none,
            flex: none,
        }
    }

    /// A large sheet, which comes out of the middle of its button and leaves that alone.
    pub fn apart(from: Rect, goal: Rect, corner: f32) -> Self {
        Self { pops: true, apart: true, shown: Spring::at(0.0), ..Self::new(from, goal, corner, true) }
    }

    /// A menu that turned into a large sheet: once it is there it gives its button back.
    pub fn grow_up(&mut self) {
        self.grows_up = !self.apart;
    }

    /// Whether it leaves its button where that is.
    pub fn leaves_it(&self) -> bool {
        self.apart
    }

    /// Turns around mid-flight: all of it keeps its place and speed.
    pub fn turn(&mut self, opening: bool) {
        if self.opening != opening {
            (self.opening, self.since) = (opening, 0.0);
        }
    }

    /// Takes new geometry and corner radius without restarting.
    pub fn retarget(&mut self, from: Rect, goal: Rect, corner: f32) {
        (self.from, self.goal, self.corner) = (from, goal, corner);
        // An end that does not show is there at once.
        if self.grown == Spring::at(1.0) {
            self.home = Place::at(from);
        }
        if self.grown == Spring::at(0.0) {
            self.sheet = Place::at(goal);
        }
    }

    /// The button moved to `from`: what is on its way there goes along at once, by as much.
    pub fn carry(&mut self, from: Rect) {
        let (was, now) = (Place::parts(self.from), Place::parts(from));
        for (s, by) in self.home.0.iter_mut().zip(now.iter().zip(was).map(|(now, was)| now - was)) {
            s.x += by;
        }
        self.from = from;
    }

    /// Its button is gone: it fades out where it is without turning back into one.
    pub fn detach(&mut self) {
        self.pops = true;
    }

    /// Whether it came out of a button that it still belongs to.
    pub fn from_button(&self) -> bool {
        !self.pops
    }

    /// Advances everything. False once all of it rests.
    pub fn step(&mut self, dt: f32) -> bool {
        if self.grows_up && self.opening && (self.grown.x - 1.0).abs() < 0.01 && self.grown.v.abs() < 0.1 && self.thrown.x < 0.01 {
            (self.pops, self.apart, self.grows_up) = (true, true, false);
        }
        // What lets go does so on time, whatever the frame rate.
        let held = (if self.pops { POURS } else { LET_GO } - self.since).clamp(0.0, dt);
        let first = held > 0.0 && self.run(held, true);
        if held < dt { self.run(dt - held, false) } else { first }
    }

    fn run(&mut self, dt: f32, held: bool) -> bool {
        self.since += dt;
        let opening = self.opening;
        let there = |on: bool| if on { 1.0 } else { 0.0 };
        let go = |s: &mut Spring, to: f32, pace: Pace| s.step_within(FINE, to, pace.0, pace.1, dt);
        let [out, back] = if self.pops { [POUR, DRAIN] } else { [EJECT, ABSORB] };
        let damped = out.1 - HEAVY * self.bulk().ln();
        let run = if opening { (out.0 * damped / out.1, damped) } else { back };
        let wide = self.sheet.rect().w;
        // Round as a drop, and rounder yet as it leaves; then the corners of the sheet. Changed at rest, as its shape.
        let round = match (opening, held) {
            (true, true) => wide,
            (true, false) => self.corner,
            _ => wide / 2.0,
        };
        let mut live = held;
        live |= go(&mut self.grown, there(opening), run);
        let shown = opening || !self.pops;
        live |= go(&mut self.shown, there(shown), if opening { run } else { FADES });
        live |= go(&mut self.rows, there(opening), ROWS[opening as usize]);
        live |= self.round.step_within(LENGTH, round, run.0, run.1, dt);
        live |= go(&mut self.wide, there(!opening), if opening { DRAW } else { ABSORB });
        live |= go(&mut self.thrown, there(held), KICK);
        live |= go(&mut self.gives, there(held && !opening), KICK);
        live |= go(&mut self.lens, there(held), if held { SWELL } else { FLATTEN[opening as usize] });
        live |= go(&mut self.soft, there(held), if held { BLUR } else { CLEAR });
        live |= go(&mut self.melt, there(held), if held { JOIN } else { PART });
        let tug = self.tug();
        live |= go(&mut self.flex, PULL * tug, if tug.abs() > 0.5 { TUG } else { RECOIL });
        live | self.home.step(self.from, dt) | self.sheet.step(self.goal, dt)
    }

    /// How large the sheet is, from 1 for one of the size `LIGHT` or less.
    fn bulk(&self) -> f32 {
        ((self.goal.w * self.goal.h).max(0.0).sqrt() / LIGHT).clamp(1.0, 4.0)
    }

    /// How much of the glass has become the sheet.
    fn share(&self) -> f32 {
        self.grown.x.clamp(0.0, 1.0)
    }

    /// How far from its place what is thrown by `far` is, and which way: away from the button, above the sheet or
    /// below it, and not at all beside its middle. A low sheet is not thrown as far.
    fn kick(&self, far: f32) -> f32 {
        let (home, sheet) = (self.home.rect(), self.sheet.rect());
        let at = ((home.center().y - sheet.y) / sheet.h.max(1.0)).clamp(0.0, 1.0);
        far * (1.0 - 2.0 * at) * ((sheet.h - 60.0) / 140.0).clamp(0.5, 1.0)
    }

    /// Whether its button stands in a row above or below the sheet, which no glass wider than itself may cover:
    /// 1 where the sheet is below, -1 above, 0 for neither.
    fn past(&self) -> f32 {
        let (home, sheet) = (self.home.rect(), self.sheet.rect());
        if self.pops {
            0.0
        } else if sheet.bottom() <= home.y {
            -1.0
        } else if sheet.y >= home.bottom() {
            1.0
        } else {
            0.0
        }
    }

    /// How much the glass draws the button out: 1 up or down, -1 to a side. Nothing once they are one.
    fn tug(&self) -> f32 {
        let (on, round) = self.glass();
        let c = self.home.rect().center();
        let away = on.grown(-round).nearest(c) - c;
        let far = away.length();
        if self.pops || far < 0.01 {
            return 0.0;
        }
        let up = (away.y * away.y - away.x * away.x) / (far * far);
        up * (far / (round + self.home.rect().shorter() / 2.0)).min(1.0)
    }

    /// The button on its way into the glass, or out of it, drawn out: the side away from the glass about stays.
    fn drawn(&self) -> Rect {
        let (r, flex, c) = (self.button(), self.flex.x, self.home.rect().center());
        let (w, h) = (r.shorter() * ((-flex).exp() - 1.0), r.shorter() * (flex.exp() - 1.0));
        let way = self.sheet.rect().nearest(c) - c;
        let shift = way * (1.0 / way.length().max(1.0));
        Rect::around(r.center() + point(shift.x * w, shift.y * h) * 0.4, (r.w + w).max(1.0), (r.h + h).max(1.0))
    }

    /// The same before it is drawn out.
    fn button(&self) -> Rect {
        let (home, sheet, v) = (self.home.rect(), self.sheet.rect(), self.grown.x);
        let (short, k) = (home.shorter(), mix(1.0, 0.25, v).max(0.01));
        // Drawn a quarter of the way to the middle of the sheet, and into it.
        let to = home.center().lerp(sheet.center(), 0.25);
        let inset = short / 8.0;
        let to = point(between(to.x, sheet.x + inset, sheet.right() - inset), between(to.y, sheet.y + inset, sheet.bottom() - inset));
        let c = home.center().lerp(to, v) + point(0.0, -self.kick(GIVE) * self.gives.x * k);
        let (w, h) = (mix(short, home.w, self.wide.x), mix(short, home.h, self.wide.x));
        // Freshly parted from the glass it hangs on it.
        let (on, round) = self.glass();
        let away = on.grown(-round).nearest(c) - c;
        let far = (away.length() - round - short * k / 2.0 - NECK).max(0.0) * self.melt.x.clamp(0.0, 1.0);
        Rect::around(c + away * (far / away.length().max(1.0)), (w * k).max(1.0), (h * k).max(1.0))
    }

    /// Whether it is its button again to the eye, whatever its springs still do.
    pub fn landed(&self) -> bool {
        let (home, b, on) = (self.home.rect(), self.drawn(), self.glass().0);
        let off = (b.origin() - home.origin()).length().max((b.right() - home.right()).hypot(b.bottom() - home.bottom()));
        let out = (home.x - on.x).max(home.y - on.y).max(on.right() - home.right()).max(on.bottom() - home.bottom());
        !self.opening && if self.pops { self.shown.x < 0.01 } else { self.share() < 0.01 && off.max(out) < 0.3 }
    }

    /// The bead at the button with its corner, and how far it and the drop run into one. None where there is none.
    pub fn bead(&self) -> Option<(Rect, f32, f32)> {
        if self.pops {
            return None;
        }
        let ((on, round), mut r) = (self.glass(), self.drawn());
        // A short menu can reach full size with the bead still on its lower edge.
        // Draw it inside before the spring settles, on the same path in reverse.
        let t = ((self.share() - 0.72) / 0.28).clamp(0.0, 1.0);
        let into = t * t * (3.0 - 2.0 * t);
        let melt = MELT * self.melt.x.max(self.flex.x / PULL).max(0.0) * (1.0 - into);
        if into > 0.0 {
            let inset = (r.w.max(r.h) * 0.5 + round * 0.35 + 2.0).min(on.shorter() * 0.5);
            let inside = on.grown(-inset).nearest(r.center());
            r = Rect::around(r.center().lerp(inside, into), r.w, r.h);
        }
        // So deep in the glass nothing of it shows.
        let (c, deep) = (r.center(), r.shorter() / 2.0 + 1.5 * melt + 0.3 * round);
        let hidden = on.shorter() > 2.0 * deep && on.grown(-deep).nearest(c) == c;
        (!hidden && into < 1.0).then(|| (r, r.shorter() / 2.0, melt))
    }

    /// How much of the sheet's content shows.
    pub fn progress(&self) -> f32 {
        self.layers()[1].opacity
    }

    /// How much of the glass shows.
    pub fn there(&self) -> f32 {
        if self.pops { self.shown.x.clamp(0.0, 1.0) } else { 1.0 }
    }

    /// The glass, from the sheet's, 0, to the button's, 1.
    pub fn tone(&self) -> f32 {
        if self.pops { 0.0 } else { 1.0 - self.share() }
    }

    /// How high the lens is that the glass is on its way, and how far it bends at its rim.
    pub fn lens(&self) -> f32 {
        let of = if !self.opening { self.sheet.rect().shorter() } else if self.pops { BUTTON } else { self.home.rect().shorter() };
        // At its button it is the glass of that.
        let left = if self.pops { 1.0 } else { (self.share() / 0.1).min(1.0) };
        LENS * (of / WIDE).min(1.0) * self.lens.x.clamp(0.0, 1.0) * left
    }

    /// The outline of the glass, and its corner.
    pub fn glass(&self) -> (Rect, f32) {
        let (home, sheet, v) = (self.home.rect(), self.sheet.rect(), self.grown.x);
        let seed = 0.5 * if self.pops { PLACE } else { home.h } / sheet.w.max(sheet.h).max(1.0);
        // A wide sheet shrinks into its button sooner so it never hangs over it as a large round bulb at the end.
        let bulk = ((sheet.w * sheet.h).max(0.0).sqrt() / LIGHT).clamp(1.0, 4.0);
        let power = if self.pops { 1.0 } else { 1.0 + 0.55 * (bulk - 1.0) };
        let scale = if v < 1.0 { v.max(0.0).powf(power) } else { v };
        let k = mix(seed, 1.0, scale).max(0.001);
        let past = PAST * self.bulk();
        // As wide as high at first.
        let size = |long: f32| {
            let r = mix(sheet.w, long, v) * k;
            if v > 1.0 { long + past * ((r - long) / past).tanh() } else { r }.max(1.0)
        };
        let (w, h) = (size(sheet.w), size(sheet.h));
        // The swing is not for the corners: a large sheet's would be all but square for a moment.
        let corner = (self.round.x.max(self.corner) * k).clamp(0.0, w.min(h) / 2.0);
        let mut c = home.center().lerp(sheet.center(), v) + point(0.0, self.kick(if self.pops { TOSS } else { THROW }) * self.thrown.x * k);
        // In the row of its button it is no wider than that: a larger one stands on the row, and only its belly is in it.
        let past = self.past();
        if past != 0.0 {
            let half = (c.x - home.x).min(home.right() - c.x);
            let round = (half - (w / 2.0 - corner)).clamp(0.0, corner);
            let belly = corner - (corner * corner - round * round).max(0.0).sqrt() + 3.0 * (half - w / 2.0).max(0.0);
            let row = if past < 0.0 { home.y } else { home.bottom() };
            c.y = row + past * (past * (c.y - row)).max(h / 2.0 - belly);
        }
        (Rect::around(c, w, h), corner)
    }

    /// The button's face, on the bead, then the sheet's contents, on the glass: each as large as what it is on, and in
    /// the lens larger than that, and soft.
    pub fn layers(&self) -> [Layer; 2] {
        let (v, home, sheet) = (self.share(), self.home.rect(), self.sheet.rect());
        let p = self.soft.x.max(0.0);
        let high = ((sheet.h - HIGH[0]) / (HIGH[1] - HIGH[0])).clamp(0.0, 1.0);
        let zoom = 1.0 + (mix(ZOOM[0], ZOOM[1], high) - 1.0) * p;
        let placed = |of: Rect, on: Rect, opacity: f32| {
            let k = point(on.w / of.w.max(1.0), on.h / of.h.max(1.0)) * zoom;
            let blur = (SOFT * (1.0 - opacity)).hypot(SOFT * p);
            Layer { origin: on.center() - point(of.w * k.x, of.h * k.y) * 0.5, scale: k, opacity, blur: if blur < 0.05 { 0.0 } else { blur } }
        };
        // It stays in the belly of the drop, and goes along with it a little.
        let (b, k) = (self.button(), (self.flex.x * FACE).exp());
        let face = if self.pops { Layer::default() } else { placed(home, Rect::around(b.center(), b.w / k, b.h * k), 1.0 - v) };
        let mut rows = placed(sheet, self.glass().0, v);
        if self.pops {
            let there = self.rows.x.clamp(0.0, 1.0);
            (rows.opacity, rows.blur) = (there, (ROWS_BLUR * (1.0 - there)).hypot(SOFT * p));
        }
        [face, rows]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const FROM: Rect = Rect::new(260., 18., 44., 44.);
    const GOAL: Rect = Rect::new(260., 18., 250., 356.);
    /// Where a right-click grows from.
    const SPOT: Rect = Rect::new(280., 30., 2., 2.);
    /// A button in a row below its sheet.
    const LOW: Rect = Rect::new(300., 400., 54., 54.);
    const ROUND: f32 = 18.;

    fn run(m: &mut Morph, hz: f32) -> f32 {
        let mut t = 0.;
        while m.step(1. / hz) {
            t += 1. / hz;
            let (r, radius) = m.glass();
            assert!([r.x, r.y, r.w, r.h, radius].iter().all(|v| v.is_finite()) && t < 4.);
        }
        t
    }
    fn near(a: Rect, b: Rect) -> bool {
        (a.origin() - b.origin()).length() < 0.1 && (a.right() - b.right()).hypot(a.bottom() - b.bottom()) < 0.1
    }
    /// It is back in the button, or nothing is left of it.
    fn home(m: &Morph, from: Rect) -> bool {
        if from == SPOT { m.there() == 0. } else { m.landed() && near(m.bead().unwrap().0, from) }
    }

    #[test]
    fn it_opens_and_comes_back_exactly() {
        for from in [FROM, SPOT, LOW] {
            for hz in [30., 60., 165.] {
                let mut m = Morph::new(from, GOAL, ROUND, true);
                assert!(run(&mut m, hz) < 1.5);
                assert!(near(m.glass().0, GOAL) && m.bead().is_none());
                assert_eq!((m.glass().1, m.there(), m.tone()), (ROUND, 1., 0.));
                let [face, rows] = m.layers();
                assert_eq!((face.opacity, rows.opacity, rows.blur), (0., 1., 0.));
                assert!((rows.origin - GOAL.origin()).length() < 0.1);
                let mut m = Morph::new(from, GOAL, ROUND, false);
                assert!(run(&mut m, hz) < 1.5);
                assert!(home(&m, from), "{from:?} {:?} {:?}", m.bead(), m.glass());
                if from != SPOT {
                    let [face, rows] = m.layers();
                    assert_eq!((face.opacity, rows.opacity, m.tone()), (1., 0., 1.));
                }
            }
        }
    }

    /// The button is a drop too: drawn out while the glass hangs on it, flat for a moment once that has sunk into it,
    /// and exactly itself in the end, whatever the frame rate.
    #[test]
    fn its_button_is_drawn_out_and_springs_back() {
        for hz in [30., 60., 165.] {
            let mut m = Morph::new(LOW, GOAL, ROUND, false);
            let (mut long, mut flat) = (0f32, 0f32);
            while m.step(1. / hz) {
                let Some((b, _, _)) = m.bead() else {
                    assert!(m.share() > 0.72);
                    continue;
                };
                long = long.max(b.h / b.w);
                flat = flat.max(b.w / b.h);
                assert!(b.right() < LOW.right() + 8., "{b:?} reaches what stands beside it");
            }
            assert!(long > 1.25 && flat > 1.03 && flat < 1.25, "{hz}: {long} {flat}");
            assert!(near(m.bead().unwrap().0, LOW));
        }
    }

    #[test]
    fn a_short_dock_menu_retracts_the_notch_before_the_bead_goes() {
        let icon = Rect::new(102., 172., 36., 36.);
        let menu = Rect::new(0., 0., 240., 152.);
        for hz in [60., 120., 240.] {
            let mut m = Morph::new(icon, menu, 34., true);
            for opening in [true, false] {
                m.turn(opening);
                let mut last = 0.0f32;
                while m.step(1. / hz) {
                    let protrusion = m.bead().map_or(0., |(r, _, melt)| (r.bottom() - m.glass().0.bottom() + 0.5 * melt).max(0.));
                    if m.share() > 0.98 {
                        assert!(protrusion < 1., "visible notch {protrusion} at {hz} Hz");
                    }
                    if opening && m.bead().is_none() {
                        assert!(last < 1., "notch disappeared from {last} at {hz} Hz");
                    }
                    last = protrusion;
                }
                assert_eq!(m.bead().is_none(), opening);
            }
        }
    }

    /// A large sheet comes out of its button and goes back, but leaves it alone; what is on it is there with the glass.
    #[test]
    fn a_large_sheet_leaves_its_button_alone() {
        let goal = Rect::new(-150., -230., 960., 605.);
        for hz in [60., 165.] {
            let mut m = Morph::apart(LOW, goal, 28.);
            for opening in [true, false] {
                m.turn(opening);
                let (mut t, mut most, mut there, mut was) = (0f32, 0f32, 0f32, m.glass().0);
                while m.step(1. / hz) && !m.landed() {
                    t += 1. / hz;
                    let r = m.glass().0;
                    assert!(m.bead().is_none() && m.layers()[0].opacity == 0.);
                    assert!((r.w - was.w).abs() < 10000. / hz, "{was:?} {r:?}");
                    most = most.max(r.w / goal.w - 1.);
                    if (r.w / goal.w - 1.).abs() > 0.02 {
                        there = t;
                    }
                    was = r;
                }
                assert!(if opening { most > 0.002 && most < 0.08 && there < 0.5 } else { t < 0.6 }, "{most} {there} {t}");
            }
        }
        // A menu that became one gives its button back once it is there, without a jump.
        let mut m = Morph::new(LOW, goal, 28., true);
        m.grow_up();
        let mut was = m.glass().0;
        while m.step(1. / 165.) {
            let now = m.glass().0;
            assert!(!m.leaves_it() || (now.w - was.w).abs() < 8., "{was:?} {now:?}");
            was = now;
        }
        assert!(m.leaves_it() && near(was, goal));
    }

    #[test]
    fn it_turns_around_without_a_jump() {
        for from in [FROM, SPOT, LOW] {
            let mut m = Morph::new(from, GOAL, ROUND, true);
            for _ in 0..8 {
                m.step(1. / 60.);
            }
            for opening in [false, true, false] {
                let before = m.glass().0;
                m.turn(opening);
                assert!(near(before, m.glass().0));
                for _ in 0..5 {
                    m.step(1. / 60.);
                }
            }
            run(&mut m, 60.);
            assert!(home(&m, from));
        }
    }

    #[test]
    fn it_follows_a_sheet_that_moves_and_grows() {
        let small = Rect::new(260., 18., 304., 56.);
        let full = Rect::new(220., 43., 304., 320.);
        for before in [10, 600] {
            let mut m = Morph::new(FROM, small, 16.5, true);
            for _ in 0..before {
                m.step(1. / 60.);
            }
            let was = m.glass().0;
            m.retarget(FROM, full, 40.);
            assert!(near(was, m.glass().0));
            run(&mut m, 60.);
            assert!(near(m.glass().0, full));
            assert!((m.glass().1 - 40.).abs() < 0.1, "got {}", m.glass().1);
        }
    }

    /// Never a jump. Opening, it runs past its end by a little and settles; closing, it only shrinks.
    #[test]
    fn it_swells_a_little_past_its_end_and_never_jumps() {
        for from in [FROM, SPOT, LOW] {
            let mut m = Morph::new(from, GOAL, ROUND, true);
            for opening in [true, false] {
                m.turn(opening);
                let (mut was, mut most) = (m.glass().0, 0f32);
                while m.step(1. / 165.) {
                    let now = m.glass().0;
                    for (a, b) in [(was.w, now.w), (was.h, now.h)] {
                        assert!((b - a).abs() < 40., "{from:?} {opening}: {was:?} {now:?}");
                    }
                    most = most.max(now.w - GOAL.w).max(now.h - GOAL.h);
                    was = now;
                }
                assert!(if opening { (2. ..PAST).contains(&most) } else { most < 1. }, "{from:?} {opening}: past by {most}");
            }
        }
    }

    #[test]
    fn it_stays_near_the_sheet_it_opens() {
        // The window is this much larger than the menu.
        for from in [FROM, SPOT, LOW] {
            for opening in [true, false] {
                let mut m = Morph::new(from, GOAL, ROUND, opening);
                let room = from.union(&GOAL).grown(super::super::OVERSHOOT);
                while m.step(1. / 165.) {
                    let r = m.glass().0;
                    assert!(near(room.union(&r), room), "{r:?} leaves {room:?}");
                }
            }
        }
    }

    /// The menu of a phone, measured frame by frame: its width, height and middle, how far down each is after so many
    /// frames, 60 a second. Its button stands in its upper right corner.
    #[test]
    fn it_moves_like_the_menu_it_was_measured_on() {
        let (button, menu) = (Rect::new(174., 42., 105., 44.), Rect::new(22., 42., 250., 389.));
        let runs = |opening: bool, all: &[(usize, f32, f32, f32)]| {
            let mut m = Morph::new(button, menu, 34., opening);
            let mut n = 0;
            for &(at, w, h, y) in all {
                // A finger lifts between two frames.
                while n < if opening { 2 * at + 1 } else { 2 * at - 1 } {
                    m.step(1. / 120.);
                    n += 1;
                }
                let r = m.glass().0;
                let off = (r.w - w).abs().max((r.h - h).abs()).max((r.center().y - y).abs());
                assert!(off < 12., "{opening} {n}: {r:?} for {w}x{h} at {y}");
            }
        };
        runs(true, &[(5, 148., 194., 203.), (6, 176., 240., 228.), (7, 197., 278., 247.), (8, 214., 312., 259.), (10, 240., 364., 263.), (12, 253., 392., 257.), (14, 256., 401., 250.), (17, 257., 405., 243.), (20, 254., 399., 238.), (26, 251., 390., 235.)]);
        runs(false, &[(4, 209., 301., 251.), (5, 187., 265., 236.), (6, 164., 229., 219.), (7, 143., 181., 200.), (8, 124., 156., 175.), (9, 105., 134., 155.), (10, 84., 98., 139.), (11, 71., 84., 122.), (12, 57., 64., 109.), (13, 47., 52., 96.), (15, 29., 30., 81.)]);
    }
}

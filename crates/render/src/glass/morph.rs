//! A control pours into the sheet it opens and is drawn back out of it. This is Fluent Player's
//! morph, which follows UiUi's LiquidMorphAnimation, MagicMorphLayer and MorphAnimationSettings step
//! for step (MIT, https://github.com/ktiays/IPR). Pure: the caller gives the time since its last frame.

use super::geometry::{Point, Rect, point};
use super::spring::{FINE, LENGTH, Spring};

/// Multiplies every response and step delay.
const SPEED: f32 = 0.7;
/// Damping ratio and response.
type Pace = (f32, f32);
const EJECT: Pace = (0.75, 0.5);
const ABSORB: Pace = (0.8, 0.7);
const COLLAPSE: Pace = (1., 0.3);
const RESOURCE: Pace = (0.8, 0.3);
const KICK: Pace = (1., 0.2);
/// How far along, and how large, the collapsed droplet waits inside the sheet.
const QUARTER: f32 = 0.25;

#[derive(Clone, Copy)]
enum How {
    Now,
    Spring(Pace),
    /// Moves the goal and keeps the running spring.
    Follow,
}
fn paced((damping, response): Pace) -> How {
    How::Spring((damping, response * SPEED))
}
#[derive(Clone, Copy, Default)]
struct Channel {
    at: Spring,
    to: f32,
    pace: Pace,
    live: bool,
    /// Measured in DIPs, not a share of something.
    length: bool,
}
impl Channel {
    fn new(x: f32) -> Self {
        Self {
            at: Spring::at(x),
            to: x,
            ..Default::default()
        }
    }
    fn length(x: f32) -> Self {
        Self { length: true, ..Self::new(x) }
    }
    fn set(&mut self, to: f32, how: How, slack: f32) {
        if (self.to - to).abs() <= slack {
            return;
        }
        match how {
            How::Spring(pace) => {
                self.to = to;
                self.pace = pace;
                self.live = true;
            }
            How::Follow if self.live => self.to = to,
            _ => *self = Self { length: self.length, ..Self::new(to) },
        }
    }
    fn step(&mut self, dt: f32) -> bool {
        self.live = self.live && self.at.step_within(if self.length { LENGTH } else { FINE }, self.to, self.pace.1, self.pace.0, dt);
        self.live
    }
    fn x(&self) -> f32 {
        self.at.x
    }
}
#[derive(Clone, Copy, PartialEq, Debug)]
enum Item {
    Pivot,
    Button,
    Sheet,
}
#[derive(Clone, Copy, PartialEq, Debug)]
enum Pose {
    Pivot,
    Source,
    Collapsed,
    Quarter,
    Overround,
    Sheet,
}
#[derive(Clone, Copy)]
struct Aim {
    pose: Pose,
    item: Item,
    center: Point,
    size: Point,
    scale: f32,
    radius: f32,
    item_size: Point,
    /// Where geometry tracking pulls the droplet, once it is on its way.
    tracked: Option<Point>,
}
#[derive(Clone, Copy)]
struct Shown {
    item: Item,
    size: Point,
    radius: f32,
    progress: Channel,
}
#[derive(Clone, Copy, PartialEq, Default)]
enum Axis {
    #[default]
    Free,
    Width,
    Height,
}
#[derive(Clone)]
struct Blob {
    x: Channel,
    y: Channel,
    scale: Channel,
    w: Channel,
    h: Channel,
    radius: Channel,
    kick: Channel,
    view: Point,
    /// Bottom first. The last is the one the droplet is turning into.
    shown: Vec<Shown>,
    axis: Axis,
    resized: bool,
    dirty: bool,
    last: Aim,
    how: How,
}
impl Blob {
    fn new(aim: Aim) -> Self {
        Self {
            x: Channel::length(aim.center.x),
            y: Channel::length(aim.center.y),
            scale: Channel::new(aim.scale),
            w: Channel::length(aim.size.x),
            h: Channel::length(aim.size.y),
            radius: Channel::length(aim.radius),
            kick: Channel::length(0.),
            view: aim.size,
            shown: vec![Shown {
                item: aim.item,
                size: aim.item_size,
                radius: aim.radius,
                progress: Channel::new(1.),
            }],
            axis: Axis::Free,
            resized: false,
            dirty: false,
            last: aim,
            how: How::Now,
        }
    }
    /// Which side a content is scaled to follow: the one that differs least.
    fn axis(&self, item: Point) -> Axis {
        let off = |a: f32, b: f32| if b != 0. { (a - b).abs() / b } else { 0. };
        if off(item.y, self.h.x()) >= off(item.x, self.w.x()) {
            Axis::Width
        } else {
            Axis::Height
        }
    }
    fn layout(&mut self, how: How) {
        self.dirty = false;
        let top = self.shown[self.shown.len() - 1];
        if std::mem::take(&mut self.resized) && self.axis != Axis::Free {
            self.axis = self.axis(top.size);
        }
        self.radius.set(top.radius, how, 0.);
        self.w.set(self.view.x, how, 0.);
        self.h.set(self.view.y, how, 0.);
        for s in &mut self.shown {
            let goal = if s.item == top.item { 1. } else { 0. };
            s.progress.set(goal, how, 0.);
        }
    }
    fn animate(&mut self, aim: Aim, how: How, host: Option<How>) {
        let known = self.shown.iter().position(|s| s.item == aim.item);
        if let Some(j) = known {
            self.shown[j].size = aim.item_size;
            self.shown[j].radius = aim.radius;
            self.resized = true;
            self.dirty = true;
            if let Some(host) = host {
                self.layout(host);
            }
        }
        self.last = aim;
        self.how = how;
        // The width, then the height, each in a block of its own.
        for view in [point(aim.size.x, self.view.y), aim.size] {
            if self.view != view || self.dirty {
                self.view = view;
                self.layout(how);
            }
        }
        if self.axis == Axis::Free {
            self.axis = self.axis(aim.item_size);
        }
        if let Some(j) = known {
            let s = self.shown.remove(j);
            self.shown.push(s);
            self.resized = true;
        } else {
            self.shown.push(Shown {
                item: aim.item,
                size: aim.item_size,
                radius: aim.radius,
                progress: Channel::new(0.),
            });
        }
        self.layout(how);
        self.x.set(aim.center.x, how, 0.001);
        self.y.set(aim.center.y, how, 0.001);
        self.scale.set(aim.scale, how, 0.001);
    }
    fn track(&mut self) {
        if let Some(p) = self.last.tracked {
            self.x.set(p.x, How::Follow, 0.001);
            self.y.set(p.y, How::Follow, 0.001);
        }
    }
    fn step(&mut self, dt: f32) -> bool {
        let mut live = false;
        for c in [
            &mut self.x,
            &mut self.y,
            &mut self.scale,
            &mut self.w,
            &mut self.h,
            &mut self.radius,
            &mut self.kick,
        ] {
            live |= c.step(dt);
        }
        for s in &mut self.shown {
            live |= s.progress.step(dt);
        }
        live
    }
    fn center(&self) -> Point {
        point(self.x.x(), self.y.x() + self.scale.x() * self.kick.x())
    }
    fn shape(&self) -> (Rect, f32) {
        let (w, h, s) = (self.w.x(), self.h.x(), self.scale.x().max(0.));
        let radius = self.radius.x().clamp(0., (w.min(h) / 2.).max(0.));
        (
            Rect::around(self.center(), w.max(0.) * s, h.max(0.) * s),
            radius * s,
        )
    }
    fn progress(&self, item: Item) -> f32 {
        self.shown
            .iter()
            .find(|s| s.item == item)
            .map_or(0., |s| s.progress.x())
    }
}
#[derive(Clone, Copy)]
enum Step {
    Settle,
    Kick,
    Recoil,
    Clear,
    Part,
}
/// One end of the morph as it is shown: its top left corner, scale, opacity and gaussian blur.
#[derive(Clone, Copy, Default, Debug)]
pub struct Layer {
    pub origin: Point,
    pub scale: Point,
    pub opacity: f32,
    pub blur: f32,
}
/// The outline of the glass during a morph.
#[derive(Clone, Copy, Debug)]
pub struct Drops {
    pub sheet: (Rect, f32),
    pub button: (Rect, f32),
    pub melt: f32,
}
#[derive(Clone)]
pub struct Morph {
    from: Rect,
    goal: Rect,
    corner: f32,
    hang: bool,
    opening: bool,
    clock: f32,
    steps: Vec<(f32, Step)>,
    sheet: Blob,
    button: Blob,
    amount: Channel,
    height: Channel,
    blur: Channel,
    swell: Channel,
    most: f32,
    /// The button's drop is hardly pushed as the sheet comes back: it stands at the edge of the screen.
    calm: bool,
    union: Channel,
    /// Glass recipe, from the sheet's to the button's.
    tone: Channel,
}
impl Morph {
    /// A morph at rest at one of its ends, about to leave for the other.
    pub fn new(from: Rect, goal: Rect, corner: f32, hang: bool, opening: bool) -> Self {
        let at = |pose| aim(from, goal, corner, pose);
        let (sheet, button) = if opening {
            (Pose::Pivot, Pose::Source)
        } else {
            (Pose::Sheet, Pose::Quarter)
        };
        let mut m = Self {
            from,
            goal,
            corner,
            hang,
            opening,
            clock: 0.,
            steps: Vec::new(),
            sheet: Blob::new(at(sheet)),
            button: Blob::new(at(button)),
            amount: Channel::length(-0.001),
            height: Channel::length(20.),
            blur: Channel::length(0.),
            swell: Channel::new(1.),
            most: f32::MAX,
            calm: false,
            union: Channel::length(0.),
            tone: Channel::new(0.),
        };
        m.start();
        m
    }
    /// The contents grow no larger than this on the way.
    pub fn calm(&mut self, most: f32) {
        self.most = most;
        self.calm = true;
        if self.swell.to > most {
            self.swell.to = most;
        }
    }
    /// Turns around mid-flight. The droplets keep their place and speed.
    pub fn turn(&mut self, opening: bool) {
        if self.opening != opening {
            self.opening = opening;
            if opening {
                self.pose(Pose::Pivot, Pose::Source, paced(RESOURCE), true);
            }
            self.start();
        }
    }
    /// Takes new geometry, such as a resized window, without restarting.
    pub fn place(&mut self, from: Rect, goal: Rect, hang: bool) {
        self.retarget(from, goal, self.corner, hang);
    }
    /// Takes new geometry and corner radius without restarting.
    pub fn retarget(&mut self, from: Rect, goal: Rect, corner: f32, hang: bool) {
        if (self.from, self.goal, self.corner, self.hang) != (from, goal, corner, hang) {
            (self.from, self.goal, self.corner, self.hang) = (from, goal, corner, hang);
            for blob in [&mut self.sheet, &mut self.button] {
                blob.animate(aim(from, goal, corner, blob.last.pose), blob.how, None);
                blob.track();
            }
        }
    }
    /// The button moved to `from`: what is on its way there goes along at once, by as much.
    pub fn carry(&mut self, from: Rect) {
        let (was, now) = (self.from.center(), from.center());
        self.retarget(from, self.goal, self.corner, self.hang);
        for blob in [&mut self.sheet, &mut self.button] {
            if !matches!(blob.last.pose, Pose::Sheet | Pose::Overround) {
                for (c, by) in [(&mut blob.x, now.x - was.x), (&mut blob.y, now.y - was.y)] {
                    if c.live {
                        c.at.x += by;
                    }
                }
            }
        }
    }
    fn pose(&mut self, sheet: Pose, button: Pose, how: How, hosted: bool) {
        let host = hosted.then_some(How::Spring(if self.opening {
            (0.8, 0.32)
        } else {
            (0.85, 0.35)
        }));
        self.sheet
            .animate(aim(self.from, self.goal, self.corner, sheet), how, host);
        self.button
            .animate(aim(self.from, self.goal, self.corner, button), how, host);
    }
    /// The vertical shove that sends a droplet away from its source.
    fn shove(&self, base: f32) -> f32 {
        let t = ((self.goal.h - 60.) / 140.).clamp(0.5, 1.);
        base * t * if self.hang { -1. } else { 1. }
    }
    fn start(&mut self) {
        self.clock = 0.;
        self.steps.clear();
        if self.opening {
            self.pose(Pose::Pivot, Pose::Collapsed, paced(COLLAPSE), true);
            self.pose(Pose::Overround, Pose::Quarter, paced(EJECT), true);
            self.steps.push((0.1 * SPEED, Step::Settle));
            self.tone.set(0., How::Spring((0.8, 0.32)), 0.);
        } else {
            self.pose(Pose::Sheet, Pose::Quarter, paced(ABSORB), true);
            self.pose(Pose::Pivot, Pose::Source, paced(ABSORB), true);
            let shove = self.shove(if self.calm { 12. } else { 40. });
            self.button.kick.set(shove, paced(ABSORB), 0.);
            self.steps.push((0.15 * SPEED, Step::Recoil));
            self.tone.set(1., How::Spring((0.85, 0.35)), 0.);
        }
        let shove = self.shove(-80.);
        self.sheet.kick.set(shove, paced(KICK), 0.);
        self.steps.push((0.1 * SPEED, Step::Kick));
        self.lens(true);
        self.union.set(20., paced((1., 0.1)), 0.);
        let (clear, part) = if self.opening {
            (0.12, 0.3)
        } else {
            (0.1, 0.1)
        };
        self.steps.push((clear * SPEED, Step::Clear));
        self.steps.push((part * SPEED, Step::Part));
        self.steps.sort_by(|a, b| a.0.total_cmp(&b.0));
        self.sheet.track();
        self.button.track();
    }
    fn lens(&mut self, on: bool) {
        let end = if self.opening { self.goal } else { self.from };
        let strength = if on {
            (end.shorter() / 250.).min(1.)
        } else {
            0.
        };
        let pace = paced(match (on, self.opening) {
            (true, true) => EJECT,
            (true, false) => ABSORB,
            (false, true) => (1., 0.6),
            (false, false) => (1., 0.4),
        });
        self.height.set(75. * strength, pace, 0.);
        self.amount.set((-75. * strength).min(-0.001), pace, 0.);
        let pace = paced(if on { (1., 0.3) } else { (0.8, 0.45) });
        let tall = ((self.goal.h - 215.) / 305.).clamp(0., 1.);
        self.blur.set(if on { 4. } else { 0. }, pace, 0.);
        self.swell
            .set(if on { (1.65 + (1.2 - 1.65) * tall).min(self.most) } else { 1. }, pace, 0.);
    }
    /// Advances the springs, then takes the steps that came due. False once everything rests.
    pub fn step(&mut self, dt: f32) -> bool {
        let mut live = self.sheet.step(dt) | self.button.step(dt);
        for c in [
            &mut self.amount,
            &mut self.height,
            &mut self.blur,
            &mut self.swell,
            &mut self.union,
            &mut self.tone,
        ] {
            live |= c.step(dt);
        }
        self.clock += dt;
        while self.steps.first().is_some_and(|s| s.0 <= self.clock + 1e-6) {
            live = true;
            match self.steps.remove(0).1 {
                Step::Settle => self.pose(Pose::Sheet, Pose::Quarter, paced(EJECT), false),
                Step::Kick => {
                    let pace = if self.opening { EJECT } else { ABSORB };
                    self.sheet.kick.set(0., paced(pace), 0.)
                }
                Step::Recoil => self.button.kick.set(0., paced(ABSORB), 0.),
                Step::Clear => self.lens(false),
                Step::Part => self.union.set(0., paced((1., 0.6)), 0.),
            }
        }
        self.sheet.track();
        self.button.track();
        live || !self.steps.is_empty()
    }
    /// How much of the sheet's content shows.
    pub fn progress(&self) -> f32 {
        self.sheet.progress(Item::Sheet).clamp(0., 1.)
    }
    pub fn tone(&self) -> f32 {
        self.tone.x().clamp(0., 1.)
    }
    /// Both droplets with their radii, and the gaussian that joins them.
    pub fn glass(&self) -> Drops {
        Drops { sheet: self.sheet.shape(), button: self.button.shape(), melt: self.union.x().max(0.) }
    }
    /// Displacement and bevel height of the lens over the contents.
    pub fn bend(&self) -> (f32, f32) {
        (self.amount.x(), self.height.x())
    }
    /// The button's face, then the sheet's.
    pub fn layers(&self) -> [Layer; 2] {
        let hub = self.sheet.shape().0.center();
        let swell = self.swell.x();
        [(&self.button, Item::Button), (&self.sheet, Item::Sheet)].map(|(blob, item)| {
            let Some(s) = blob.shown.iter().find(|s| s.item == item) else {
                return Layer::default();
            };
            let (w, h, zoom) = (blob.w.x(), blob.h.x(), blob.scale.x());
            let (mut sx, mut sy) = (w / s.size.x, h / s.size.y);
            let mut wide = s.size.x;
            match blob.axis {
                Axis::Width => sy = sx,
                Axis::Height => {
                    sx = sy;
                    wide = w / sy.max(0.001);
                }
                Axis::Free => {}
            }
            let corner = blob.center() + point(-wide / 2. * sx, -h / 2.) * zoom;
            let p = s.progress.x();
            let haze = (1. - p).max(0.) * 4. * zoom * swell;
            Layer {
                origin: hub + (corner - hub) * swell,
                scale: point(sx, sy) * zoom * swell,
                opacity: p.clamp(0., 1.),
                blur: haze.hypot(self.blur.x().max(0.)),
            }
        })
    }
}
fn size(r: Rect) -> Point {
    point(r.w, r.h)
}
fn aim(from: Rect, goal: Rect, corner: f32, pose: Pose) -> Aim {
    let snap = |p: Point, side: f32| {
        let one = |v: f32| (v - side / 2.).round() + side / 2.;
        point(one(p.x), one(p.y))
    };
    let (w, m) = (goal.w, from.shorter());
    let hub = from.center();
    let base = Aim {
        pose,
        item: Item::Sheet,
        center: goal.center(),
        size: size(goal),
        scale: 1.,
        radius: corner,
        item_size: size(goal),
        tracked: None,
    };
    match pose {
        Pose::Sheet => base,
        Pose::Overround => Aim { radius: w, ..base },
        Pose::Pivot => Aim {
            item: Item::Pivot,
            center: snap(hub, w),
            size: point(w, w),
            scale: from.h * 0.5 / goal.w.max(goal.h),
            radius: w / 2.,
            item_size: size(from),
            tracked: Some(hub),
            ..base
        },
        Pose::Source => Aim {
            item: Item::Button,
            center: hub,
            size: size(from),
            radius: m / 2.,
            item_size: size(from),
            ..base
        },
        Pose::Collapsed => Aim {
            item: Item::Button,
            center: snap(hub, m),
            size: point(m, m),
            radius: m / 2.,
            item_size: size(from),
            ..base
        },
        Pose::Quarter => Aim {
            item: Item::Pivot,
            center: snap(
                goal.grown(-m * QUARTER * 0.5).nearest(hub.lerp(goal.center(), QUARTER)),
                m,
            ),
            size: point(m, m),
            scale: QUARTER,
            radius: m / 2.,
            item_size: size(from),
            ..base
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const FROM: Rect = Rect::new(260., 18., 44., 44.);
    const GOAL: Rect = Rect::new(260., 18., 250., 356.);
    /// Where a right-click grows from.
    const POINT: Rect = Rect::new(280., 30., 2., 2.);
    const CORNER: f32 = 18.;

    fn run(m: &mut Morph, hz: f32) -> f32 {
        let mut t = 0.;
        while m.step(1. / hz) {
            t += 1. / hz;
            let (r, radius) = m.glass().sheet;
            assert!([r.x, r.y, r.w, r.h, radius].iter().all(|v| v.is_finite()) && t < 4.);
        }
        t
    }
    fn near(a: Rect, b: Rect) -> bool {
        (a.origin() - b.origin()).length() < 0.1 && (a.right() - b.right()).hypot(a.bottom() - b.bottom()) < 0.1
    }

    #[test]
    fn pours_out_and_comes_back_exactly() {
        for from in [FROM, POINT] {
            for hz in [30., 60., 165.] {
                let mut m = Morph::new(from, GOAL, CORNER, true, true);
                assert!(run(&mut m, hz) < 2.5);
                let g = m.glass();
                assert!(near(g.sheet.0, GOAL));
                assert_eq!((g.sheet.1, g.melt), (CORNER, 0.));
                let [dots, rows] = m.layers();
                assert_eq!((dots.opacity, rows.opacity, rows.blur), (0., 1., 0.));
                assert!((rows.origin - GOAL.origin()).length() < 0.1);
                let mut m = Morph::new(from, GOAL, CORNER, true, false);
                run(&mut m, hz);
                assert!(near(m.glass().button.0, from));
                let [dots, rows] = m.layers();
                assert_eq!((dots.opacity, rows.opacity), (1., 0.));
            }
        }
    }

    #[test]
    fn turns_around_without_a_jump() {
        let mut m = Morph::new(FROM, GOAL, CORNER, true, true);
        for _ in 0..8 {
            m.step(1. / 60.);
        }
        for opening in [false, true, false] {
            let before = m.glass().sheet.0;
            m.turn(opening);
            assert!(near(before, m.glass().sheet.0));
            for _ in 0..5 {
                m.step(1. / 60.);
            }
        }
        run(&mut m, 60.);
        assert!(near(m.glass().button.0, FROM));
    }

    #[test]
    fn a_resting_sheet_goes_back_into_its_control() {
        for from in [FROM, POINT] {
            let mut m = Morph::new(from, GOAL, CORNER, true, true);
            run(&mut m, 165.);
            m.turn(false);
            for _ in 0..8 {
                m.step(1. / 165.);
            }
            assert!(m.glass().sheet.0.w > 100.0, "{:?}", m.glass());
            run(&mut m, 165.);
            assert!(near(m.glass().button.0, from));
        }
    }

    #[test]
    fn follows_a_sheet_that_moves() {
        let mut m = Morph::new(FROM, GOAL, CORNER, false, true);
        m.step(1. / 60.);
        let moved = GOAL.shifted(-40., 25.);
        m.place(FROM, moved, false);
        run(&mut m, 60.);
        assert!(near(m.glass().sheet.0, moved));
    }

    #[test]
    fn retarget_updates_corner_radius() {
        let placeholder = Rect::new(260., 18., 304., 56.);
        let full = Rect::new(260., 18., 304., 320.);
        let mut m = Morph::new(POINT, placeholder, 16.5, false, true);
        for _ in 0..10 {
            m.step(1. / 60.);
        }
        m.retarget(POINT, full, 40., false);
        run(&mut m, 60.);
        assert!(near(m.glass().sheet.0, full));
        assert!((m.glass().sheet.1 - 40.).abs() < 0.1, "got {}", m.glass().sheet.1);
    }

    #[test]
    fn it_stays_near_the_sheet_it_opens() {
        // The window is this much larger than the menu.
        for from in [FROM, POINT] {
            for opening in [true, false] {
                let mut m = Morph::new(from, GOAL, CORNER, true, opening);
                let room = from.union(&GOAL).grown(super::super::OVERSHOOT);
                while m.step(1. / 165.) {
                    for (r, _) in [m.glass().sheet, m.glass().button] {
                        assert!(near(room.union(&r), room), "{r:?} leaves {room:?}");
                    }
                }
            }
        }
    }
}

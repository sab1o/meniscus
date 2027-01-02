//! Our own icons, from Fluent Player: one 24-unit grid, one round pen. On hover each acts out what
//! it does, once, and always lands exactly where it started.

use std::f32::consts::{FRAC_PI_2, FRAC_PI_4, PI, TAU};
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows_core::{Interface, Result};
use windows_numerics::Vector2;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Icon {
    Play,
    Pause,
    Next,
    Prev,
    Full,
    Exit,
    Sound,
    Mute,
    Close,
    Min,
    Max,
    Restore,
    Gear,
    Open,
    Folder,
    Recent,
    Music,
    Video,
    Heart,
    Search,
    Grid,
    List,
    Refresh,
    Add,
    Check,
    Pin,
    Crop,
    Pen,
    Keyboard,
    Dots,
    Rail,
    Left,
    Right,
    Up,
    Down,
    Sun,
    Moon,
    Reveal,
    /// Our own mark.
    Drop,
    /// The four panes of Windows.
    Windows,
    Clipboard,
    Trash,
    Globe,
    /// The socket of a network cable.
    Cable,
    Windowed,
    Dock,
    Power,
    Wifi,
    Bluetooth,
    Bell,
    Plane,
    Person,
    Cloud,
    /// A window with a part of its own on the right.
    Beside,
    /// A quarter turn to the right.
    Turn,
    /// A box drawn by hand: its corners, and a piece of each side.
    Marquee,
    /// An outline drawn freely.
    Lasso,
    /// Words within the corners of a finder.
    Letters,
    Marker,
    Eraser,
    Undo,
    Redo,
    Headphones,
    /// A closed padlock.
    Lock,
    /// Of Windows Security.
    Shield,
    /// Out it comes: an arrow head over a bar.
    Eject,
    Scissors,
    Share,
    Zip,
    Link,
    /// A processor or driver chip.
    Chip,
    /// A monitor or display.
    Screen,
    /// Efficiency mode leaf.
    Leaf,
    /// Ten seconds back in a film, and on.
    Back10,
    On10,
    /// Sound, but not much of it.
    Soft,
    Table,
    Activity,
    People,
    Layers,
    Cog,
}

impl Icon {
    /// The speaker for so much sound, 0 to 1.
    pub fn loud(level: f32) -> Self {
        if level < 0.005 {
            Self::Mute
        } else if level < 0.34 {
            Self::Soft
        } else {
            Self::Sound
        }
    }
}

/// Every icon, for a sheet of them.
pub const ALL: [Icon; 81] = {
    use Icon::*;
    [
        Play, Pause, Next, Prev, Full, Exit, Sound, Mute, Close, Min, Max, Restore, Gear, Open, Folder, Recent, Music,
        Video, Heart, Search, Grid, List, Refresh, Add, Check, Pin, Crop, Pen, Keyboard, Dots, Rail, Left, Right, Up, Down, Sun,
        Moon, Reveal, Drop, Windows, Clipboard, Trash, Globe, Cable, Windowed, Dock, Power, Wifi, Bluetooth, Bell, Plane, Person,
        Cloud, Beside, Turn, Marquee, Lasso, Letters, Marker, Eraser, Undo, Redo, Headphones, Lock, Eject, Scissors, Share, Zip, Link, Shield,
        Chip, Screen, Leaf, Back10, On10, Soft, Table, Activity, People, Layers, Cog,
    ]
};

/// Seconds a hover animation takes.
pub const CYCLE: f32 = 0.62;

type P = (f32, f32);

#[derive(Clone, Copy)]
struct Vec2 {
    x: f32,
    y: f32,
}

impl Vec2 {
    fn splat(v: f32) -> Self {
        Self { x: v, y: v }
    }
}

fn vec2(x: f32, y: f32) -> Vec2 {
    Vec2 { x, y }
}

/// Shoots past and rings out: 0 at both ends, about 1 at its first peak.
fn wobble(t: f32) -> f32 {
    1.95 * (3. * PI * t).sin() * (-4.5 * t).exp()
}
/// Out quickly, back gently: 0, 1, 0.
fn bump(t: f32) -> f32 {
    (PI * (1. - (1. - t).powi(2))).sin()
}
/// 0 to 1, a touch beyond, and home.
fn arrive(t: f32) -> f32 {
    let v = t - 1.;
    1. + 2.3 * v * v * v + 1.3 * v * v
}
fn ease(t: f32) -> f32 {
    t * t * (3. - 2. * t)
}
/// The share of the cycle that belongs to part `i` when each starts `gap` after the last of `n`.
fn turn(t: f32, i: usize, n: usize, gap: f32) -> f32 {
    ((t - i as f32 * gap) / (1. - (n - 1) as f32 * gap)).clamp(0., 1.)
}
/// A line that rubs itself out from its start and is then written again.
fn rewrite(t: f32) -> P {
    if t <= 0. || t >= 1. {
        (0., 1.)
    } else if t < 0.36 {
        (ease(t / 0.36), 1.)
    } else {
        (0., ease((t - 0.36) / 0.64))
    }
}
/// Leaves on one side and comes back in from the other: distance in steps, and visibility.
fn pass(t: f32) -> P {
    if t <= 0. || t >= 1. {
        (0., 1.)
    } else if t < 0.42 {
        let v = (t / 0.42).powi(2);
        (v, 1. - v)
    } else {
        let v = (1. - (t - 0.42) / 0.58).powi(3);
        (-v, 1. - v)
    }
}

/// How much of the time from `from` to `to` is over.
fn part(t: f32, from: f32, to: f32) -> f32 {
    ((t - from) / (to - from)).clamp(0., 1.)
}
/// The same time, setting off within three or four frames instead of all at once.
fn start(t: f32) -> f32 {
    1.05 * t * t / (t + 0.05)
}
/// Away quickly, and softly to its end.
fn land(t: f32) -> f32 {
    1. - (1. - t).powi(2)
}
/// Four waves that go out two places each, the one in front first. At rest two are seen, in the places
/// 0 and 1; they leave, and the two behind them take their places. For each: where it is, and how much
/// of it shows. `out`: how far beyond the last place it is gone.
fn waves(t: f32, out: f32) -> [P; 4] {
    std::array::from_fn(|i| {
        let k = i as f32 - 2. + 2. * land(start(turn(t, 3 - i, 4, 0.1)));
        (k, ((k + 0.75) / 0.6).min(1. - (k - 1.) / out).clamp(0., 1.))
    })
}

/// The ball of the globe, and how far apart its meridians are: at rest two are seen, each 4.2 beside the middle.
const BALL: f32 = 9.2;
const STEP: f32 = 0.948_164;
/// How far it has turned: by three meridians in the end.
fn spun(t: f32) -> f32 {
    3. * STEP * (1. - (1. - start(t)).powi(3))
}
/// The lines on the ball as it turns, seen a little from above on the way, and how much
/// of each shows. One meridian leaves over the edge as the next comes round it: the last picture is the first.
fn globe(t: f32) -> Vec<(Vec<P>, f32)> {
    let (tip, turned) = ((0.38 * bump(t)).sin_cos(), spun(t));
    let at = |long: f32, lat: f32| {
        let (y, z) = (lat.sin(), lat.cos() * long.cos());
        (12. + BALL * lat.cos() * long.sin(), 12. + BALL * (y * tip.1 + z * tip.0))
    };
    // Straight at rest: one line then, not many small ones.
    let n = if tip.0.abs() < 1e-4 { 1 } else { 24 };
    let equator = (0..=n).map(|i| at((i as f32 / n as f32 - 0.5) * PI, 0.)).collect();
    let mut lines = vec![(equator, 1.)];
    for i in -5..=1 {
        let long = (i as f32 + 0.5) * STEP + turned;
        // The nearer to the edge, the more it is seen from the side.
        let seen = ((long.cos() - 0.15) / 0.6).clamp(0., 1.);
        if long.abs() < FRAC_PI_2 && seen > 0. {
            // From the upper pole down to where it goes behind the ball.
            let end = (long.cos() * tip.1).atan2(tip.0);
            lines.push(((0..=20).map(|j| at(long, -FRAC_PI_2 + (end + FRAC_PI_2) * j as f32 / 20.)).collect(), seen));
        }
    }
    lines
}
/// A loudspeaker whose cone is pushed out this far.
fn speaker(pen: Nib, push: f32) {
    let (x, d) = (11.4 + push, 0.35 * push);
    pen.closed(&[(2.8, 9.2), (6.4, 9.2), (x, 5. - d), (x, 19. + d), (6.4, 14.8), (2.8, 14.8)], 1.5);
}

/// What draws the icons: the round ends of its strokes are made once.
pub struct Nibs {
    factory: ID2D1Factory1,
    round: ID2D1StrokeStyle,
    dashed: ID2D1StrokeStyle,
}

impl Nibs {
    pub fn new(ctx: &ID2D1DeviceContext) -> Result<Self> {
        // SAFETY: the context's own factory, and a style made from it.
        unsafe {
            let factory: ID2D1Factory1 = ctx.GetFactory()?.cast()?;
            let style = D2D1_STROKE_STYLE_PROPERTIES {
                startCap: D2D1_CAP_STYLE_ROUND,
                endCap: D2D1_CAP_STYLE_ROUND,
                dashCap: D2D1_CAP_STYLE_ROUND,
                lineJoin: D2D1_LINE_JOIN_ROUND,
                ..Default::default()
            };
            let round = <&ID2D1Factory>::from(&factory).CreateStrokeStyle(&style, None)?;
            let style = D2D1_STROKE_STYLE_PROPERTIES { dashStyle: D2D1_DASH_STYLE_DASH, lineJoin: D2D1_LINE_JOIN_ROUND, ..Default::default() };
            let dashed = <&ID2D1Factory>::from(&factory).CreateStrokeStyle(&style, None)?;
            Ok(Self { factory, round, dashed })
        }
    }

    pub fn round(&self) -> &ID2D1StrokeStyle {
        &self.round
    }

    pub fn dashed(&self) -> &ID2D1StrokeStyle {
        &self.dashed
    }
}

/// A round pen on the 24-unit grid, under an affine transform. Positions are in DIPs.
#[derive(Clone, Copy)]
struct Nib<'a> {
    nibs: &'a Nibs,
    ctx: &'a ID2D1DeviceContext,
    ink: &'a ID2D1SolidColorBrush,
    alpha: f32,
    width: f32,
    /// What is closed is filled.
    full: bool,
    x: P,
    y: P,
    o: P,
}

impl Nib<'_> {
    fn at(&self, (x, y): P) -> Vector2 {
        Vector2 { X: self.o.0 + self.x.0 * x + self.y.0 * y, Y: self.o.1 + self.x.1 * x + self.y.1 * y }
    }

    /// Turns and scales about a pivot, then shifts.
    fn pose(self, (px, py): P, angle: f32, zoom: Vec2, shift: P) -> Self {
        let (sin, cos) = angle.sin_cos();
        let x = ((self.x.0 * cos + self.y.0 * sin) * zoom.x, (self.x.1 * cos + self.y.1 * sin) * zoom.x);
        let y = ((self.y.0 * cos - self.x.0 * sin) * zoom.y, (self.y.1 * cos - self.x.1 * sin) * zoom.y);
        let to = self.at((px + shift.0, py + shift.1));
        let o = (to.X - x.0 * px - y.0 * py, to.Y - x.1 * px - y.1 * py);
        Self { x, y, o, ..self }
    }

    fn shift(self, x: f32, y: f32) -> Self {
        self.pose((0., 0.), 0., Vec2::splat(1.), (x, y))
    }

    fn spin(self, pivot: P, angle: f32) -> Self {
        self.pose(pivot, angle, Vec2::splat(1.), (0., 0.))
    }

    fn zoom(self, pivot: P, k: f32) -> Self {
        self.pose(pivot, 0., Vec2::splat(k), (0., 0.))
    }

    fn fade(self, alpha: f32) -> Self {
        Self { alpha: self.alpha * alpha.clamp(0., 1.), ..self }
    }

    fn shape(&self, pts: &[P], closed: bool) -> Option<ID2D1PathGeometry1> {
        // SAFETY: a geometry of our own, closed before it is used.
        unsafe {
            let path = self.nibs.factory.CreatePathGeometry().ok()?;
            let sink = path.Open().ok()?;
            let begin = if closed { D2D1_FIGURE_BEGIN_FILLED } else { D2D1_FIGURE_BEGIN_HOLLOW };
            sink.BeginFigure(self.at(*pts.first()?), begin);
            let rest: Vec<Vector2> = pts[1..].iter().map(|p| self.at(*p)).collect();
            sink.AddLines(&rest);
            sink.EndFigure(if closed { D2D1_FIGURE_END_CLOSED } else { D2D1_FIGURE_END_OPEN });
            sink.Close().ok()?;
            Some(path)
        }
    }

    fn stroke(&self, pts: &[P], closed: bool) {
        if pts.len() < 2 || self.alpha <= 0. {
            return;
        }
        let Some(path) = self.shape(pts, closed) else { return };
        // SAFETY: objects of the same device, inside the caller's drawing.
        unsafe {
            self.ink.SetOpacity(self.alpha);
            self.ctx.DrawGeometry(&path, self.ink, self.width, &self.nibs.round);
        }
    }

    fn line(&self, a: P, b: P) {
        if self.alpha <= 0. {
            return;
        }
        // SAFETY: as above.
        unsafe {
            self.ink.SetOpacity(self.alpha);
            self.ctx.DrawLine(self.at(a), self.at(b), self.ink, self.width, &self.nibs.round);
        }
    }

    /// Corners rounded by up to `r`.
    fn path(&self, pts: &[P], r: f32) {
        self.stroke(&soften(pts, r, false), false);
    }

    /// The part of a line between two fractions of its length.
    fn trace(&self, pts: &[P], (from, to): P) {
        if to - from < 0.004 {
            return;
        }
        if (from, to) == (0., 1.) {
            return self.stroke(pts, false);
        }
        let len = |a: P, b: P| (b.0 - a.0).hypot(b.1 - a.1);
        let total: f32 = pts.windows(2).map(|w| len(w[0], w[1])).sum();
        let (from, to) = (from * total, to * total);
        let (mut out, mut s) = (Vec::with_capacity(pts.len()), 0.);
        for w in pts.windows(2) {
            let l = len(w[0], w[1]);
            let (a, b) = ((from - s) / l, (to - s) / l);
            let on = |u: f32| (w[0].0 + (w[1].0 - w[0].0) * u, w[0].1 + (w[1].1 - w[0].1) * u);
            if l > 0. && a < 1. && b > 0. {
                if out.is_empty() {
                    out.push(on(a.max(0.)));
                }
                out.push(on(b.min(1.)));
            }
            s += l;
        }
        self.stroke(&out, false);
    }

    fn closed(&self, pts: &[P], r: f32) {
        if self.full {
            self.solid(pts, r);
        }
        self.stroke(&soften(pts, r, true), true);
    }

    fn solid(&self, pts: &[P], r: f32) {
        if self.alpha <= 0. {
            return;
        }
        let Some(path) = self.shape(&soften(pts, r, true), true) else { return };
        // SAFETY: as above.
        unsafe {
            self.ink.SetOpacity(self.alpha);
            self.ctx.FillGeometry(&path, self.ink, None);
        }
    }

    fn frame(&self, x: f32, y: f32, w: f32, h: f32, r: f32) {
        self.closed(&[(x, y), (x + w, y), (x + w, y + h), (x, y + h)], r);
    }

    fn arc(&self, c: P, r: f32, from: f32, to: f32) {
        self.trace(&around(c, r, from, to), (0., 1.));
    }

    fn ring(&self, c: P, r: f32) {
        self.stroke(&around(c, r, 0., TAU)[1..], true);
    }

    fn dot(&self, c: P, r: f32) {
        let r = r * self.x.0.hypot(self.x.1);
        // SAFETY: as above.
        unsafe {
            self.ink.SetOpacity(self.alpha);
            self.ctx.FillEllipse(&D2D1_ELLIPSE { point: self.at(c), radiusX: r, radiusY: r }, self.ink);
        }
    }

    /// A right-pointing triangle about its visual centre.
    fn play(&self, (x, y): P, k: f32) {
        self.solid(&[(x - 5. * k, y - 7.4 * k), (x + 8. * k, y), (x - 5. * k, y + 7.4 * k)], 2.1 * k);
    }
}

fn around((x, y): P, r: f32, from: f32, to: f32) -> Vec<P> {
    let n = ((to - from).abs() * 7.).ceil().max(4.) as usize;
    (0..=n)
        .map(|i| {
            let (sin, cos) = (from + (to - from) * i as f32 / n as f32).sin_cos();
            (x + r * cos, y + r * sin)
        })
        .collect()
}
/// Replaces corners with curves that start `r` before them.
fn soften(pts: &[P], r: f32, closed: bool) -> Vec<P> {
    let n = pts.len();
    let mut out = Vec::with_capacity(n * 7);
    for i in 0..n {
        let b = pts[i];
        if !closed && (i == 0 || i == n - 1) || r <= 0. {
            out.push(b);
            continue;
        }
        let toward = |q: P| {
            let (x, y) = (q.0 - b.0, q.1 - b.1);
            let l = x.hypot(y).max(0.001);
            let k = r.min(l / 2.) / l;
            (b.0 + x * k, b.1 + y * k)
        };
        let (a, c) = (toward(pts[(i + n - 1) % n]), toward(pts[(i + 1) % n]));
        for j in 0..=6 {
            let t = j as f32 / 6.;
            let u = 1. - t;
            let mix = |a: f32, b: f32, c: f32| u * u * a + 2. * u * t * b + t * t * c;
            out.push((mix(a.0, b.0, c.0), mix(a.1, b.1, c.1)));
        }
    }
    out
}
const C: P = (12., 12.);

/// How heavy the line of an icon is, and whether that is filled where it is closed.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Line {
    Fine,
    Stout,
    Full,
}

/// Draws an icon of `size` DIPs about `c`. `t` runs from 0 to 1 through its hover animation; both
/// ends are the icon at rest. The brush gives the colour and gets its own opacity back.
pub fn draw(nibs: &Nibs, ctx: &ID2D1DeviceContext, ink: &ID2D1SolidColorBrush, c: P, icon: Icon, size: f32, t: f32, line: Line) {
    use Icon::*;
    let s = size / 24.;
    // SAFETY: the brush of the caller, read here and put back below.
    let alpha = unsafe { ink.GetOpacity() };
    let pen = Nib {
        nibs,
        ctx,
        ink,
        alpha,
        width: [1.8, 2.15, 2.4][line as usize] * s,
        full: line == Line::Full,
        x: (s, 0.),
        y: (0., s),
        o: (c.0 - 12. * s, c.1 - 12. * s),
    };
    let (w, b) = (wobble(t), bump(t));
    match icon {
        // Leans back, then launches.
        Play => pen
            .pose(C, 0., vec2(1. + 0.09 * w, 1. - 0.09 * w), (1.6 * w, 0.))
            .play((11.4, 12.), 1.),
        // The two bars breathe one after the other.
        Pause => {
            for i in 0..2 {
                let h = 7.6 - 3.4 * bump(turn(t, i, 2, 0.24));
                let x = 7.6 + 8.8 * i as f32;
                pen.solid(
                    &[
                        (x - 2.3, 12. - h),
                        (x + 2.3, 12. - h),
                        (x + 2.3, 12. + h),
                        (x - 2.3, 12. + h),
                    ],
                    1.6,
                );
            }
        }
        // The triangle runs into the bar and knocks it on.
        Next | Prev => {
            let pen = if icon == Prev {
                pen.pose(C, 0., vec2(-1., 1.), (0., 0.))
            } else {
                pen
            };
            pen.shift(2.6 * bump((t * 1.7).min(1.)), 0.)
                .play((9.4, 12.), 0.92);
            pen.shift(2.4 * wobble(turn(t, 1, 2, 0.2)), 0.)
                .solid(&[(18.2, 4.8), (20.8, 4.8), (20.8, 19.2), (18.2, 19.2)], 1.3);
        }
        // Corners fly apart, or pull together.
        Full | Exit => {
            let (r, k) = if icon == Full {
                (8.4 + 2.2 * w, -4.8)
            } else {
                (3.8 - 2.2 * w, 4.9)
            };
            for (x, y) in [(-1., -1.), (1., -1.), (1., 1.), (-1., 1.)] {
                pen.path(
                    &[
                        (12. + x * (r + k), 12. + y * r),
                        (12. + x * r, 12. + y * r),
                        (12. + x * r, 12. + y * (r + k)),
                    ],
                    2.4,
                );
            }
        }
        // The cone gives a push, and the waves leave it one after another.
        Sound => {
            let push = 1.9 * w;
            speaker(pen, push);
            for (k, seen) in waves(t, 0.8) {
                pen.fade(seen).arc((11.4 + 0.6 * push.max(0.), 12.), 5. + 4.2 * k, -0.82, 0.82);
            }
        }
        Soft => {
            speaker(pen, 1.2 * w);
            pen.arc((11.4 + 0.7 * w.max(0.), 12.), 5. + 0.9 * w, -0.82, 0.82);
        }
        // It lets go of the cross and swells to say something: the cross is struck again and cuts it off.
        Mute => {
            const STRUCK: f32 = 0.46;
            let swell = (FRAC_PI_2 * part(t, 0.02, 0.26)).sin() * (1. - ease(part(t, STRUCK - 0.06, STRUCK + 0.04)));
            let push = 2.1 * swell - 1.3 * wobble(part(t, STRUCK, 1.));
            speaker(pen, push);
            for (i, far) in [5.6, 3.].into_iter().enumerate() {
                let out = part(t, 0.12 + 0.1 * i as f32, STRUCK);
                let seen = (4. * out).min(1.) * (1. - part(t, STRUCK - 0.02, STRUCK + 0.07));
                pen.fade(seen).arc((11.4 + 0.6 * push.max(0.), 12.), 1.4 + (far - 1.4) * land(out), -0.82, 0.82);
            }
            let cross = [((15.6, 9.2), (21.2, 14.8)), ((21.2, 9.2), (15.6, 14.8))];
            let gone = ease(part(t, 0., 0.15));
            if gone < 1. {
                let pen = pen.zoom((18.4, 12.), 1. - gone).fade(1. - gone);
                cross.iter().for_each(|(a, b)| pen.line(*a, *b));
            }
            let pen = pen.zoom((18.4, 12.), 1. + 0.22 * wobble(part(t, STRUCK + 0.12, 1.)));
            for (i, (a, b)) in cross.into_iter().enumerate() {
                let from = STRUCK + 0.11 * i as f32;
                let drawn = land(part(t, from, from + 0.13));
                if drawn > 0. {
                    pen.line(a, (a.0 + (b.0 - a.0) * drawn, a.1 + (b.1 - a.1) * drawn));
                }
            }
        }
        Headphones => {
            let pen = pen.zoom((12., 13.), 1. + 0.05 * w);
            pen.arc((12., 13.), 8.4, PI, TAU);
            pen.frame(3.6, 13., 3.8, 7.2, 1.7);
            pen.frame(16.6, 13., 3.8, 7.2, 1.7);
        }
        // Its shackle lifts.
        Lock => {
            let up = pen.shift(0., -1.2 * b);
            up.arc((12., 8.4), 3.8, PI, TAU);
            up.line((8.2, 8.4), (8.2, 10.6));
            up.line((15.8, 8.4), (15.8, 10.6));
            pen.frame(5.6, 10.6, 12.8, 9.8, 2.6);
        }
        Shield => {
            let pen = pen.zoom((12., 12.), 1. + 0.05 * w);
            pen.line((12., 2.8), (19.6, 5.6));
            pen.line((19.6, 5.6), (19.6, 11.4));
            pen.line((19.6, 11.4), (17.4, 17.));
            pen.line((17.4, 17.), (12., 21.2));
            pen.line((12., 21.2), (6.6, 17.));
            pen.line((6.6, 17.), (4.4, 11.4));
            pen.line((4.4, 11.4), (4.4, 5.6));
            pen.line((4.4, 5.6), (12., 2.8));
        }
        // Its head rises off the bar.
        Eject => {
            let up = pen.shift(0., -1.4 * b);
            up.line((5.6, 13.6), (12., 6.2));
            up.line((12., 6.2), (18.4, 13.6));
            up.line((5.6, 13.6), (18.4, 13.6));
            pen.line((5.6, 18.4), (18.4, 18.4));
        }
        // Folds shut and turns over.
        Close => {
            let k = 1. - 0.34 * b;
            let pen = pen
                .zoom(C, k)
                .spin(C, if t > 0. { arrive(t) * FRAC_PI_2 } else { 0. });
            pen.line((5.2, 5.2), (18.8, 18.8));
            pen.line((18.8, 5.2), (5.2, 18.8));
        }
        // Ducks, short, and springs back.
        Min => {
            let (r, y) = (8.4 - 4.4 * b, 12. + 3. * w);
            pen.line((12. - r, y), (12. + r, y))
        }
        // Takes a breath.
        Max => pen.zoom(C, 1. + 0.16 * w).frame(3.8, 3.8, 16.4, 16.4, 3.4),
        // The front pane slides over the back one.
        Restore => {
            pen.shift(-1.8 * w, 1.8 * w).frame(3.2, 7.4, 13.4, 13.4, 3.);
            pen.shift(1.3 * w, -1.3 * w)
                .path(&[(8.2, 3.4), (20.6, 3.4), (20.6, 15.8)], 3.4);
        }
        // Someone mixes the levels.
        Gear => {
            for (i, (y, x, go)) in [(5.2, 8.2, 7.), (12., 15.8, -7.4), (18.8, 9.6, 5.6)]
                .into_iter()
                .enumerate()
            {
                let x = x + go * bump(turn(t, i, 3, 0.12));
                pen.line((2.8, y), (x - 2.6, y));
                pen.line((x + 2.6, y), (21.2, y));
                pen.ring((x, y), 2.6);
            }
        }
        // A sheet looks out as the flap opens.
        Folder => {
            let up = 3.6 * b;
            if up > 0.1 {
                pen.fade(b * 1.4).path(
                    &[(7., 9.6), (7., 8.4 - up), (17., 8.4 - up), (17., 9.6)],
                    1.4,
                );
            }
            pen.path(
                &[
                    (20.4, 10.),
                    (20.4, 7.2),
                    (11.6, 7.2),
                    (9.4, 4.8),
                    (3., 4.8),
                    (3., 19.2),
                    (4.6, 19.2),
                ],
                1.9,
            );
            let lean = 1.8 * w;
            pen.closed(
                &[
                    (4.2, 19.2),
                    (6.4 + lean, 10. + 0.6 * lean),
                    (22. + lean, 10. + 0.6 * lean),
                    (19.4, 19.2),
                ],
                1.8,
            );
        }
        // The arrow goes in through the open side.
        Open => {
            pen.path(&[(12.6, 3.8), (20.2, 3.8), (20.2, 20.2), (12.6, 20.2)], 3.4);
            let pen = pen.shift(2.4 * w, 0.);
            pen.line((3.4, 12.), (14., 12.));
            pen.path(&[(10., 7.6), (14.4, 12.), (10., 16.4)], 0.8);
        }
        // They snip once.
        Scissors => {
            for side in [-1., 1.] {
                let pen = pen.spin((12., 11.6), 0.2 * side * b);
                pen.ring((12. - 5.6 * side, 17.6), 2.8);
                pen.line((12. - 4. * side, 15.3), (12. + 5.2 * side, 3.6));
            }
        }
        // The teeth close and the pull runs down.
        Zip => {
            pen.frame(4.6, 3., 14.8, 18., 3.2);
            for i in 0..4 {
                let (x, y) = (if i % 2 == 0 { 10.8 } else { 13.2 }, 5.6 + 2.2 * i as f32);
                pen.fade(1. - 0.7 * bump(turn(t, i, 4, 0.1))).dot((x, y), 0.95);
            }
            pen.shift(0., 1.4 * b).frame(10.4, 14.2, 3.2, 4.2, 1.4);
        }
        // Two links of a chain that pull a little apart.
        Link => {
            let pen = pen.spin(C, -FRAC_PI_4);
            let apart = 1.3 * w;
            pen.shift(-apart, 0.).path(&[(10.6, 8.4), (3.6, 8.4), (3.6, 15.6), (10.6, 15.6)], 3.6);
            pen.shift(apart, 0.).path(&[(13.4, 8.4), (20.4, 8.4), (20.4, 15.6), (13.4, 15.6)], 3.6);
            pen.line((8.4, 12.), (15.6, 12.));
        }
        // The arrow leaves through the top and comes back from below.
        Share => {
            pen.path(&[(3.4, 14.6), (3.4, 20.2), (20.6, 20.2), (20.6, 14.6)], 3.4);
            let (go, seen) = pass(t);
            let pen = pen.shift(0., -7. * go).fade(seen);
            pen.line((12., 4.), (12., 15.));
            pen.path(&[(7.4, 8.4), (12., 3.8), (16.6, 8.4)], 0.8);
        }
        // An hour goes by.
        Recent => {
            pen.ring(C, 9.2);
            let a = if t > 0. { arrive(t) * TAU } else { 0. } - FRAC_PI_2;
            pen.line(C, (12. + 5.7 * a.cos(), 12. + 5.7 * a.sin()));
            let a = 0.55 + 0.42 * w;
            pen.line(C, (12. + 4.1 * a.cos(), 12. + 4.1 * a.sin()));
        }
        // Swings from its beam.
        Music => {
            let pen = pen.spin((14., 3.), 0.2 * w);
            pen.path(&[(8.4, 17.6), (8.4, 6.), (20., 3.4), (20., 15.)], 1.4);
            pen.ring((5.7, 17.6), 2.7);
            pen.ring((17.3, 15.), 2.7);
        }
        // The picture pops inside its frame.
        Video => {
            pen.pose(C, 0., vec2(1. + 0.05 * w, 1. - 0.05 * w), (0., 0.))
                .frame(2.4, 4.4, 19.2, 15.2, 4.);
            pen.zoom(C, 1. + 0.32 * w).play((11.8, 12.), 0.5);
        }
        // Two beats, the second softer.
        Heart => {
            let beat = |a: f32, d: f32| bump(((t - a) / d).clamp(0., 1.));
            let k = 1. + 0.17 * beat(0., 0.42) + 0.1 * beat(0.4, 0.6);
            let curve = [
                [(12., 20.4), (7.6, 17.2), (2.8, 13.6), (2.8, 9.)],
                [(2.8, 9.), (2.8, 5.9), (5., 4.), (7.4, 4.)],
                [(7.4, 4.), (9.4, 4.), (11., 5.2), (12., 7.)],
            ];
            let half: Vec<P> = curve
                .iter()
                .flat_map(|v| {
                    (0..12).map(move |j| {
                        let t = j as f32 / 12.;
                        let u = 1. - t;
                        let f = [u * u * u, 3. * u * u * t, 3. * u * t * t, t * t * t];
                        let sum = |g: fn(&P) -> f32| v.iter().zip(f).map(|(p, f)| g(p) * f).sum();
                        (sum(|p| p.0), sum(|p| p.1))
                    })
                })
                .chain([(12., 7.)])
                .collect();
            let mut pts = half.clone();
            pts.extend(
                half[1..half.len() - 1]
                    .iter()
                    .rev()
                    .map(|v| (24. - v.0, v.1)),
            );
            pen.zoom((12., 12.6), k).closed(&pts, 0.);
        }
        // Looks around in a small circle.
        Search => {
            let a = if t > 0. { ease(t) * TAU } else { 0. };
            let pen = pen.shift(2.1 * a.sin(), 2.1 * (a.cos() - 1.));
            pen.ring((10.4, 10.4), 6.9);
            pen.line((15.5, 15.5), (20.8, 20.8));
        }
        // Tiles trade places clockwise.
        Grid => {
            const AT: [P; 5] = [
                (3.2, 3.2),
                (13.6, 3.2),
                (13.6, 13.6),
                (3.2, 13.6),
                (3.2, 3.2),
            ];
            let go = if t > 0. { arrive(t) } else { 0. };
            for w in AT.windows(2) {
                let (x, y) = (
                    w[0].0 + (w[1].0 - w[0].0) * go,
                    w[0].1 + (w[1].1 - w[0].1) * go,
                );
                pen.zoom((x + 3.6, y + 3.6), 1. - 0.16 * b)
                    .frame(x, y, 7.2, 7.2, 2.2);
            }
        }
        // Rows are written top to bottom.
        List => {
            for i in 0..3 {
                let (y, t) = (5.4 + 6.6 * i as f32, turn(t, i, 3, 0.15));
                pen.dot((4.2, y), 1.35 * (1. + 0.5 * wobble(t)));
                pen.trace(&[(8.8, y), (21., y)], rewrite(t));
            }
        }
        Table => {
            pen.frame(2.4, 4., 19.2, 16., 3.2);
            pen.line((2.4, 9.6), (21.6, 9.6));
            let x = 9. + 3. * b;
            pen.line((x, 9.6), (x, 20.));
        }
        // The sheets draw apart, and lie down on each other again.
        Layers => {
            let d = 1.5 * b;
            pen.closed(&[(12., 2.8 - d), (21.2, 7.6 - d), (12., 12.4 - d), (2.8, 7.6 - d)], 1.2);
            pen.path(&[(2.8, 12.), (12., 16.8), (21.2, 12.)], 1.2);
            pen.path(&[(2.8, 16.4 + d), (12., 21.2 + d), (21.2, 16.4 + d)], 1.2);
        }
        // Turns on by a tooth.
        Cog => {
            let pen = pen.spin(C, if t > 0. { arrive(t) * PI / 4. } else { 0. });
            let mut all = Vec::new();
            for i in 0..8 {
                let mid = i as f32 * PI / 4.;
                for (r, by) in [(7.1, -0.3), (9.5, -0.17), (9.5, 0.17), (7.1, 0.3)] {
                    all.push((12. + r * (mid + by).cos(), 12. + r * (mid + by).sin()));
                }
            }
            pen.closed(&all, 0.9);
            pen.ring(C, 2.9);
        }
        Activity => {
            let peak = 1.8 * w;
            pen.path(&[(1.6, 12.6), (6.6, 12.6), (10., 3.6 - peak), (14., 20.4 + peak), (17.4, 12.6), (22.4, 12.6)], 1.1);
        }
        // Half a turn, a little too far, and back.
        Refresh => {
            let pen = pen.spin(C, if t > 0. { arrive(t) * PI } else { 0. });
            for f in [0., PI] {
                let pen = pen.spin(C, f);
                pen.arc(C, 8.6, -0.93 * PI, -0.14 * PI);
                pen.path(&[(20.9, 3.6), (20.4, 8.5), (15.5, 8.)], 0.5);
            }
        }
        // Once around.
        Turn => {
            let pen = pen.spin(C, if t > 0. { arrive(t) * PI * 2. } else { 0. });
            // The line runs round into its own tip.
            let mut all = around(C, 8.6, 0., 1.76 * PI);
            all.push((20.6, 8.2));
            pen.path(&all, 0.);
            pen.path(&[(20.6, 3.4), (20.6, 8.2), (15.8, 8.2)], 0.5);
        }
        Marquee => {
            let d = 1.3 * b;
            for (x, y) in [(-1., -1.), (1., -1.), (1., 1.), (-1., 1.)] {
                let at = |a: f32, c: f32| (12. + x * (a + d), 12. + y * (c + d));
                pen.path(&[at(8.6, 4.8), at(8.6, 7.4), at(4.8, 7.4)], 2.2);
            }
            for x in [3.4 - d, 20.6 + d] {
                pen.line((x, 11.2), (x, 12.8));
            }
            for y in [4.6 - d, 19.4 + d] {
                pen.line((11.2, y), (12.8, y));
            }
        }
        // Drawn once more.
        Lasso => {
            let all: Vec<P> = (0..=40)
                .map(|i| {
                    let a = i as f32 / 40. * 2. * PI + 1.9;
                    let r = 1. + 0.1 * (3. * a + 0.6).sin();
                    (12. + 9. * r * a.cos(), 10.6 + 6.6 * r * a.sin())
                })
                .collect();
            pen.trace(&all, rewrite(t));
            pen.path(&[(8.6, 16.6), (9.4, 19.2), (7.2, 21.6)], 1.6);
        }
        // A broad tip over the line it leaves.
        Marker => {
            pen.line((4., 21.), (4. + 16. * rewrite(t).1, 21.));
            let pen = pen.shift(1.6 * w, 0.);
            pen.path(&[(8.4, 16.6), (6.4, 14.2), (14.8, 3.6), (19.6, 7.4), (11.2, 17.2), (8.4, 16.6)], 1.4);
            pen.line((11., 8.6), (15.4, 12.2));
        }
        Eraser => {
            pen.line((9.6, 20.4), (20.4, 20.4));
            let pen = pen.shift(2. * w, 0.);
            pen.path(&[(9.4, 20.2), (3.6, 14.4), (14., 4.), (20.8, 10.8), (11.4, 20.2), (9.4, 20.2)], 1.8);
            pen.line((8.4, 9.6), (15.2, 16.4));
        }
        Undo | Redo => {
            let pen = if icon == Redo { pen.pose(C, 0., vec2(-1., 1.), (0., 0.)) } else { pen };
            let pen = pen.shift(-1.8 * w, 0.);
            pen.path(&[(8.6, 4.2), (4., 8.8), (8.6, 13.4)], 1.);
            pen.path(&[(4.4, 8.8), (19.8, 8.8), (19.8, 19.2), (11., 19.2)], 5.);
        }
        Letters => {
            let d = 1.2 * b;
            for (x, y) in [(-1., -1.), (1., -1.), (1., 1.), (-1., 1.)] {
                let at = |a: f32, c: f32| (12. + x * (a + d), 12. + y * (c + d));
                pen.path(&[at(8.8, 5.2), at(8.8, 8.8), at(5.2, 8.8)], 2.6);
            }
            pen.line((8.2, 8.4), (15.8, 8.4));
            pen.line((12., 8.4), (12., 16.2));
        }
        // A quarter turn.
        Add => {
            let pen = pen
                .zoom(C, 1. + 0.12 * b)
                .spin(C, if t > 0. { arrive(t) * FRAC_PI_2 } else { 0. });
            pen.line((12., 4.), (12., 20.));
            pen.line((4., 12.), (20., 12.));
        }
        // Ticked again.
        Check => pen.trace(
            &soften(&[(4., 12.8), (9.6, 18.2), (20.4, 6.2)], 1., false),
            rewrite(t),
        ),
        // Pulled out, and pushed back in.
        Pin => {
            let lift = if t < 0.4 {
                -3.4 * bump(t / 0.8)
            } else {
                -3.4 * bump(0.5) * (1. - ease((t - 0.4) / 0.25).min(1.))
            };
            let lift = if t > 0.65 { 0. } else { lift };
            let pen = pen.pose(
                (12., 21.),
                0.16 * bump((t * 1.5).min(1.)),
                Vec2::splat(1.),
                (0., lift),
            );
            pen.closed(
                &[
                    (8., 3.2),
                    (16., 3.2),
                    (15.4, 9.6),
                    (18.8, 14.4),
                    (5.2, 14.4),
                    (8.6, 9.6),
                ],
                1.5,
            );
            pen.line((12., 14.6), (12., 21.2));
        }
        // The two rulers close in on the picture.
        Crop => {
            let d = 2.4 * w;
            pen.shift(d, -d)
                .path(&[(6.6, 2.4), (6.6, 17.4), (21.6, 17.4)], 2.6);
            pen.shift(-d, d)
                .path(&[(2.4, 6.6), (17.4, 6.6), (17.4, 21.6)], 2.6);
        }
        // Writes its own line.
        Pen => {
            let (from, to) = rewrite(t);
            pen.trace(&[(4., 21.), (20., 21.)], (from, to));
            let x = if t > 0. {
                7. * (if t < 0.36 {
                    ease(t / 0.36)
                } else {
                    1. - ease((t - 0.36) / 0.64)
                })
            } else {
                0.
            };
            let pen = pen.pose(
                (5., 17.),
                0.1 * (t * 34.).sin() * b,
                Vec2::splat(1.),
                (x, 0.),
            );
            pen.closed(
                &[
                    (4., 17.2),
                    (4.9, 12.9),
                    (14.9, 2.9),
                    (18.6, 6.6),
                    (8.6, 16.6),
                ],
                1.1,
            );
            pen.line((12.6, 5.2), (16.3, 8.9));
        }
        // A quick run over the keys.
        Keyboard => {
            pen.frame(1.8, 5., 20.4, 14., 3.6);
            for i in 0..4 {
                let press = bump(turn(t, i, 4, 0.15));
                pen.dot((6. + 4. * i as f32, 9.8 + 1.1 * press), 1.15 + 0.35 * press);
            }
            pen.trace(&[(8., 14.6), (16., 14.6)], rewrite(turn(t, 1, 2, 0.3)));
        }
        // A wave.
        Dots => {
            for i in 0..3 {
                let t = turn(t, i, 3, 0.13);
                pen.dot((4.6 + 7.4 * i as f32, 12. - 3.2 * wobble(t)), 1.95);
            }
        }
        // The sidebar slides out and settles.
        Rail => {
            pen.frame(2.4, 4.4, 19.2, 15.2, 4.);
            let x = 9.2 + 3. * w;
            pen.line((x, 4.6), (x, 19.4));
            for (i, y) in [8.4, 11.6].into_iter().enumerate() {
                pen.trace(&[(5.4, y), (x - 2.8, y)], rewrite(turn(t, i + 1, 3, 0.15)));
            }
        }
        Beside => {
            pen.frame(2.4, 4.4, 19.2, 15.2, 4.);
            let x = 14.8 - 3. * w;
            pen.line((x, 4.6), (x, 19.4));
        }
        // The tip goes first and the arms catch up.
        Left | Right | Up | Down => {
            let pen = match icon {
                Left => pen.pose(C, 0., vec2(-1., 1.), (0., 0.)),
                Up => pen.pose(C, -FRAC_PI_2, Vec2::splat(1.), (0., 0.)),
                Down => pen.pose(C, FRAC_PI_2, Vec2::splat(1.), (0., 0.)),
                _ => pen,
            };
            let (tip, arms) = (2.8 * w, 2.8 * wobble(turn(t, 1, 2, 0.12)));
            pen.path(
                &[(8.6 + arms, 4.8), (15.8 + tip, 12.), (8.6 + arms, 19.2)],
                1.2,
            );
        }
        // Rays turn by one and flare.
        Sun => {
            pen.dot(C, 4.4 - 0.7 * b);
            let pen = pen.spin(C, if t > 0. { arrive(t) * FRAC_PI_4 } else { 0. });
            for i in 0..8 {
                let (sin, cos) = (i as f32 * FRAC_PI_4).sin_cos();
                let (a, z) = (7.9, 10. + 1.5 * b);
                pen.line(
                    (12. + a * cos, 12. + a * sin),
                    (12. + z * cos, 12. + z * sin),
                );
            }
        }
        // Rocks like a cradle.
        Moon => {
            let mut pts = around(C, 9., 0.07 * PI, 1.43 * PI);
            pts.extend(
                around((16., 8.), 7.55, 1.217 * PI, 0.283 * PI)
                    .into_iter()
                    .skip(1),
            );
            pts.pop();
            pen.spin((12., 13.), 0.34 * w).closed(&pts, 0.);
        }
        // The arrow shoots out of the box and returns to it.
        Reveal => {
            pen.path(
                &[
                    (10.2, 4.2),
                    (4.2, 4.2),
                    (4.2, 19.8),
                    (19.8, 19.8),
                    (19.8, 13.8),
                ],
                3.6,
            );
            let (go, seen) = pass(t);
            let pen = pen.shift(4.6 * go, -4.6 * go).fade(seen);
            pen.line((11.4, 12.6), (19.8, 4.2));
            pen.path(&[(14.2, 4.), (20., 4.), (20., 9.8)], 0.8);
        }
        // Four panes: they part a little and come together again, one after the other.
        Windows => {
            for (i, (x, y)) in [(0., 0.), (1., 0.), (1., 1.), (0., 1.)].into_iter().enumerate() {
                let k = bump(turn(t, i, 4, 0.14));
                let out = 0.9 * k;
                let (x, y) = (2.6 + 9.8 * x + out * (2. * x - 1.), 2.6 + 9.8 * y + out * (2. * y - 1.));
                pen.solid(&[(x, y), (x + 9., y), (x + 9., y + 9.), (x, y + 9.)], 0.8);
            }
        }
        // Falls, flattens as it lands, and stands up again.
        Drop => {
            let pen = pen.pose((12., 21.4), 0., vec2(1. + 0.16 * w, 1. - 0.16 * w), (0., 0.));
            let outline: Vec<P> = (0..40)
                .map(|i| {
                    let u = i as f32 / 40. * TAU;
                    (12. + 8.9 * u.sin() * (u / 2.).sin().powf(1.5), 12. - 9.4 * u.cos())
                })
                .collect();
            pen.closed(&outline, 0.);
            pen.fade(1. - 0.6 * b).arc((12., 14.4), 3.6, 0.52 * PI, 0.98 * PI);
        }
        // A line is written on it.
        Clipboard => {
            pen.path(&[(8.6, 4.4), (4.8, 4.4), (4.8, 21.2), (19.2, 21.2), (19.2, 4.4), (15.4, 4.4)], 2.6);
            pen.shift(0., -0.8 * b).closed(&[(8.6, 2.8), (15.4, 2.8), (15.4, 6.4), (8.6, 6.4)], 1.4);
            pen.fade(1. - 0.7 * b).line((8.6, 11.8), (15.4, 11.8));
            pen.fade(1. - 0.7 * b).line((8.6, 16.), (13., 16.));
        }
        // The lid lifts.
        Trash => {
            pen.path(&[(5.6, 7.4), (6.6, 21.), (17.4, 21.), (18.4, 7.4)], 2.4);
            let lid = pen.shift(0., -1.8 * b);
            lid.line((3.6, 6.8), (20.4, 6.8));
            lid.path(&[(8.8, 6.4), (8.8, 3.4), (15.2, 3.4), (15.2, 6.4)], 1.4);
            pen.line((10., 11.2), (10.2, 17.));
            pen.line((14., 11.2), (13.8, 17.));
        }
        // It drifts.
        Cloud => {
            let pen = pen.shift(1.6 * b, 0.);
            let arc = |x: f32, y: f32, r: f32, from: f32, to: f32| (0..=12).map(move |i| { let a = (from + (to - from) * i as f32 / 12.).to_radians(); (x + r * a.cos(), y + r * a.sin()) });
            let mut round: Vec<P> = arc(7., 14.2, 4.3, 90., 250.).collect();
            round.extend(arc(12.2, 10.6, 5.2, 195., 340.));
            round.extend(arc(17.6, 14.7, 3.8, -75., 90.));
            round.push(round[0]);
            pen.path(&round, 0.);
        }
        // Given a spin: it leans into it, and slows down softly.
        Globe => {
            let pen = pen.pose(C, -0.2 * b, Vec2::splat(1. - 0.05 * b), (0., 0.));
            pen.ring(C, BALL);
            for (line, seen) in globe(t) {
                Nib { width: pen.width * (0.5 + 0.5 * seen), ..pen.fade(seen) }.stroke(&line, false);
            }
        }
        // A screen on a wire: the plug comes out and goes in again.
        Cable => {
            pen.path(&[(12.4, 16.6), (3., 16.6), (3., 4.), (21., 4.), (21., 9.)], 2.4);
            pen.line((10., 16.6), (10., 20.4));
            pen.line((8., 20.4), (12., 20.4));
            let plug = pen.shift(0., 2. * b);
            plug.line((15.4, 12.6), (20.8, 12.6));
            plug.path(&[(15.4, 12.6), (15.4, 17.2), (20.8, 17.2), (20.8, 12.6)], 1.6);
            for x in [16.8, 19.4] {
                plug.line((x, 12.6), (x, 11.2));
            }
            plug.line((18.1, 17.2), (18.1, 21.));
        }
        // The one behind comes forward.
        Windowed => {
            pen.shift(1.4 * b, 1.4 * b).path(&[(7.4, 6.2), (7.4, 3.2), (21.2, 3.2), (21.2, 14.2), (18., 14.2)], 2.4);
            pen.frame(2.8, 8., 13.4, 12.4, 2.6);
        }
        // The apps hop, one after the other.
        Dock => {
            pen.frame(2.4, 12.4, 19.2, 8.8, 4.2);
            for i in 0..3 {
                let up = 2.4 * bump(turn(t, i, 3, 0.2));
                pen.dot((7.2 + 4.8 * i as f32, 16.8 - up), 1.5);
            }
        }
        // Pressed, and the ring closes in and opens again.
        Power => {
            let gap = 0.21 - 0.13 * b;
            pen.arc((12., 12.8), 8.6, (gap - 0.5) * PI, (1.5 - gap) * PI);
            pen.shift(0., 1.6 * b).line((12., 3.2), (12., 11.4));
        }
        // The dot beats, and the signal goes out ring by ring.
        Wifi => {
            pen.dot((12., 18.4), 1.9 * (1. + 0.3 * w));
            for (k, seen) in waves(t, 0.6) {
                pen.fade(seen).arc((12., 18.6), 6.6 + 5.2 * k, -0.75 * PI, -0.25 * PI);
            }
        }
        // Written in one stroke.
        Bluetooth => pen.trace(
            &soften(&[(6.4, 7.2), (17., 16.6), (12., 21.4), (12., 2.6), (17., 7.4), (6.4, 16.8)], 0.7, false),
            rewrite(t),
        ),
        // Rung: the clapper follows.
        Bell => {
            let pen2 = pen.spin((12., 3.), 0.24 * w);
            pen2.closed(
                &[(4., 17.4), (6.2, 13.6), (6.2, 9.4), (8.2, 4.6), (12., 3.4), (15.8, 4.6), (17.8, 9.4), (17.8, 13.6), (20., 17.4)],
                2.2,
            );
            pen.spin((12., 3.), 0.34 * wobble(turn(t, 1, 2, 0.14))).arc((12., 18.2), 2.9, 0.16 * PI, 0.84 * PI);
        }
        // Takes off and comes in again.
        Plane => {
            let (go, seen) = pass(t);
            let pen = pen.shift(8. * go, -8. * go).fade(seen).spin(C, FRAC_PI_4);
            pen.closed(
                &[
                    (12., 1.8), (14., 4.4), (14., 9.2), (21.6, 14.), (21.6, 16.4), (14., 14.2), (13.6, 18.8), (16.2, 20.6),
                    (16.2, 22.4), (12., 21.4), (7.8, 22.4), (7.8, 20.6), (10.4, 18.8), (10., 14.2), (2.4, 16.4), (2.4, 14.),
                    (10., 9.2), (10., 4.4),
                ],
                0.9,
            );
        }
        // Looks up.
        Person => {
            pen.shift(0., -1.4 * b).ring((12., 8.), 4.3);
            pen.path(&[(3.8, 20.8), (4.8, 15.4), (19.2, 15.4), (20.2, 20.8)], 4.4);
        }
        People => {
            pen.shift(0., -1.2 * b).ring((9., 8.), 3.8);
            pen.path(&[(1.8, 20.2), (2.6, 14.6), (15.4, 14.6), (16.2, 20.2)], 4.6);
            let other = pen.shift(0.8 * b, 0.);
            other.arc((15.6, 8.), 3.6, -FRAC_PI_2, FRAC_PI_2);
            other.path(&[(18., 14.6), (21.4, 15.4), (22., 20.2)], 3.2);
        }
        // A chip with short pins on every side.
        Chip => {
            pen.frame(6.8, 6.8, 10.4, 10.4, 2.2);
            pen.frame(9.8, 9.8, 4.4, 4.4, 0.9);
            for p in [9.2, 12., 14.8] {
                pen.line((p, 3.2), (p, 6.6));
                pen.line((p, 17.4), (p, 20.8));
                pen.line((3.2, p), (6.6, p));
                pen.line((17.4, p), (20.8, p));
            }
        }
        // A monitor on a short stand.
        Screen => {
            pen.frame(2.8, 4.2, 18.4, 12.6, 2.4);
            pen.line((12., 16.8), (12., 20.2));
            pen.line((8.2, 20.2), (15.8, 20.2));
        }
        // A leaf with its middle vein.
        Leaf => {
            pen.closed(&[(5.4, 18.6), (5.8, 10.8), (11.2, 5.4), (19.6, 4.4), (18.6, 12.8), (13.2, 18.2)], 2.8);
            pen.line((4.6, 19.4), (14.2, 9.8));
        }
        // The arrow goes once around its number, which stays.
        Back10 | On10 => {
            let way = if icon == On10 { 1. } else { -1. };
            let round = pen.spin((12., 12.6), if t > 0. { way * arrive(t) * TAU } else { 0. });
            let x = |x: f32| 12. + way * x;
            let line: Vec<P> = around((0., 12.6), 9., -FRAC_PI_2 + 0.95, 1.5 * PI + 0.2).into_iter().map(|(a, y)| (x(a), y)).collect();
            round.stroke(&line, false);
            round.path(&[(x(-1.), 0.6), (x(2.4), 3.7), (x(-1.), 6.8)], 0.4);
            let fine = Nib { width: pen.width * 0.86, ..pen };
            fine.path(&[(7.1, 10.8), (8.9, 9.5), (8.9, 16.)], 0.2);
            fine.frame(11.7, 9.5, 4.6, 6.5, 2.3);
        }
    }
    // SAFETY: as above.
    unsafe { ink.SetOpacity(alpha) };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_curve_starts_and_lands_at_rest() {
        for f in [wobble, bump] {
            assert!(f(0.).abs() < 1e-4 && f(1.).abs() < 1e-4);
            assert!((0..=100).all(|i| f(i as f32 / 100.).abs() < 1.05));
        }
        assert!((arrive(0.)).abs() < 1e-4 && (arrive(1.) - 1.).abs() < 1e-4);
        assert_eq!((rewrite(0.), rewrite(1.)), ((0., 1.), (0., 1.)));
        assert_eq!((pass(0.), pass(1.)), ((0., 1.), (0., 1.)));
        for i in 0..4 {
            assert_eq!((turn(0., i, 4, 0.2), turn(1., i, 4, 0.2)), (0., 1.));
        }
        assert_eq!((land(0.), land(1.)), (0., 1.));
        assert_eq!((start(0.), start(1.)), (0., 1.));
        for out in [0.6, 0.8] {
            assert_eq!(waves(0., out), [(-2., 0.), (-1., 0.), (0., 1.), (1., 1.)]);
            assert_eq!(waves(1., out), [(0., 1.), (1., 1.), (2., 0.), (3., 0.)]);
        }
    }

    /// Two meridians 4.2 beside the middle and a straight equator, before the spin and after it.
    #[test]
    fn the_globe_lands_on_the_drawing_it_left() {
        for t in [0., 1.] {
            let lines = globe(t);
            assert_eq!(lines.len(), 3);
            assert!(lines.iter().all(|l| l.1 == 1.));
            assert!(lines[0].0.iter().all(|p| (p.1 - 12.).abs() < 1e-3));
            for (line, side) in lines[1..].iter().zip([-1., 1.]) {
                for (x, y) in &line.0 {
                    let v = (y - 12.) / BALL;
                    assert!((x - 12. - side * 4.2 * (1. - v * v).max(0.).sqrt()).abs() < 0.01, "{t}: {x} {y}");
                }
            }
        }
    }

    /// Even at 60 Hz a meridian goes less than half way to the next one from frame to frame, or the ball
    /// would seem to turn the other way; and nothing it draws leaves the ball.
    #[test]
    fn the_globe_turns_one_way() {
        let frame = 1. / 60. / CYCLE;
        let last = (1. / frame) as usize;
        assert!((0..last).map(|i| spun((i + 1) as f32 * frame) - spun(i as f32 * frame)).all(|by| by > 0. && by < STEP / 2.));
        for i in 0..=100 {
            for (line, _) in globe(i as f32 / 100.) {
                assert!(line.iter().all(|p| (p.0 - 12.).hypot(p.1 - 12.) < BALL + 0.01));
            }
        }
    }
}

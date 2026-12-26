//! A panel is the button it came from: the button leaves its place and turns into the panel, and the
//! panel turns back into that button. Nothing of either stays behind. Every menu and every pane that
//! opens is one of these.

use render::glass::Canvas;
use render::glass::board::Pane;
use render::glass::geometry::Rect;
use render::glass::morph::{Drops, Layer, Morph};
use render::glass::recipe::Recipe;
use crate::{Point, Ui, point};
use windows_core::Result;

/// The corner of a panel.
const CORNER: f32 = 40.0;
/// How much larger the contents are at most while it moves.
const SWELL: f32 = 1.0;

pub struct Panel<W> {
    pub what: W,
    from: Rect,
    to: Rect,
    open: bool,
    morph: Morph,
    moving: bool,
    /// For how long it has looked like its button, closing.
    home: f32,
    /// The button's face and the panel's contents, pictures for as long as it moves.
    pub faces: Option<[Canvas; 2]>,
    /// What they depend on, while nothing in them moves: then they are not drawn again.
    pub calm: Option<u64>,
    /// What it held until it turned into another, and for how long it has been that.
    was: Option<(Was<W>, Rect, f32)>,
    /// Its contents keep their size while it takes another shape.
    whole: bool,
    /// What stands beside its button: it grows no further than there while it is on its way past.
    pub beside: [Option<Rect>; 2],
}

/// How much room its glass leaves to what stands beside its button.
const CLEAR: f32 = 5.0;

/// How large a box with round corners may be around its middle, against its own size, to stay clear of all of these.
fn fits((r, corner): (Rect, f32), beside: &[Option<Rect>; 2], gap: f32) -> f32 {
    let (at, round) = (r.center(), corner.min(r.shorter() / 2.0).max(0.0));
    let (a, b) = (r.w / 2.0 - round, r.h / 2.0 - round);
    let clear = |k: f32| {
        beside.iter().flatten().all(|o| {
            let x = (o.x - at.x - a * k).max(at.x - a * k - o.right()).max(0.0);
            let y = (o.y - at.y - b * k).max(at.y - b * k - o.bottom()).max(0.0);
            x.hypot(y) >= round * k + gap
        })
    };
    if clear(1.0) {
        return 1.0;
    }
    let (mut low, mut high) = (0.0, 1.0);
    for _ in 0..12 {
        let k = (low + high) / 2.0;
        if clear(k) { low = k } else { high = k }
    }
    low
}

fn smaller((r, corner): (Rect, f32), k: f32) -> (Rect, f32) {
    if k == 1.0 { (r, corner) } else { (Rect::around(r.center(), r.w * k, r.h * k), corner * k) }
}

/// The contents a panel had before: still to be drawn, or their picture.
enum Was<W> {
    Of(W),
    Seen(Canvas),
}

/// For how long the old contents go, and until when the new ones are there.
const GOES: f32 = 0.09;
const COMES: (f32, f32) = (0.05, 0.17);

pub fn corner(to: Rect) -> f32 {
    CORNER.min(to.shorter() / 3.4)
}

impl<W: Copy> Panel<W> {
    pub fn new(what: W, from: Rect, to: Rect) -> Self {
        let mut morph = Morph::new(from, to, corner(to), false, true);
        // Lines of words stay inside their glass while it grows.
        morph.calm(SWELL);
        Self { what, from, to, open: true, morph, moving: true, home: 0.0, faces: None, calm: None, was: None, whole: false, beside: [None; 2] }
    }

    /// Where its glass passes what stands beside its button, a drop goes straight up and down over the button: how far
    /// aside that is, and how much smaller the drop is where it has less room. The panel's own is small enough there
    /// to run into the button's.
    fn way(&self, (r, corner): (Rect, f32), panel: bool) -> (f32, f32) {
        if self.beside.iter().all(Option::is_none) {
            return (0.0, 1.0);
        }
        let small = self.from.shorter();
        // In its own place long before it is as large as it gets, however narrow that is.
        let full = (5.0 * small).min(0.7 * (self.to.w - small)).max(1.0);
        let large = if panel { ((r.w - small) / full).clamp(0.0, 1.0) } else { 0.0 };
        let by = (self.from.center().x - r.center().x) * (1.0 - large * large);
        let gap = if panel { CLEAR + 0.17 * small * (1.0 - large) } else { CLEAR };
        (by, fits((r.shifted(by, 0.0), corner), &self.beside, gap))
    }

    /// The two drops of its glass, out of the way of what stands beside its button.
    fn drops(&self) -> Drops {
        let d = self.morph.glass();
        let clear = |drop: (Rect, f32), panel| {
            let (by, k) = self.way(drop, panel);
            smaller((drop.0.shifted(by, 0.0), drop.1), k)
        };
        Drops { sheet: clear(d.sheet, true), button: clear(d.button, false), ..d }
    }

    /// The button's face and the contents, as large as the drops they are on.
    fn layers(&self) -> [Layer; 2] {
        let (d, [face, rows]) = (self.morph.glass(), self.morph.layers());
        let on = |l: Layer, drop: (Rect, f32), panel| {
            let ((by, k), hub) = (self.way(drop, panel), drop.0.center());
            Layer { origin: hub + point(by, 0.0) + (l.origin - hub) * k, scale: l.scale * k, ..l }
        };
        [on(face, d.button, false), on(rows, d.sheet, true)]
    }

    /// Whether its glass has yet to rise from between what stands beside its button.
    pub fn leaves(&self) -> bool {
        self.moving && self.open && self.beside.iter().flatten().any(|o| self.morph.glass().sheet.0.bottom() > o.y)
    }

    /// Turns into another panel of the same button, from wherever it is: the glass takes the new shape at
    /// once, and the contents change on it.
    pub fn become_one(&mut self, what: W, to: Rect) {
        let old = match self.faces.take() {
            Some([_, rows]) => Was::Seen(rows),
            None => Was::Of(self.what),
        };
        (self.was, self.what, self.calm, self.whole) = (Some((old, self.to, 0.0)), what, None, true);
        self.retarget(to);
        self.moving = true;
    }

    /// What it was before, where a picture of that is still wanted, and its box.
    pub fn before(&self) -> Option<(W, Rect)> {
        match self.was {
            Some((Was::Of(what), r, _)) => Some((what, r)),
            _ => None,
        }
    }

    pub fn remember(&mut self, rows: Option<Canvas>) {
        self.was = self.was.take().and_then(|(_, r, t)| Some((Was::Seen(rows?), r, t)));
    }

    /// Contents of the size of `r` at their own size, from the lower left corner of the glass.
    fn unscaled(&self, r: Rect, seen: f32) -> Layer {
        let on = self.drops().sheet.0;
        Layer { origin: point(on.x, on.bottom() - r.h), scale: point(1.0, 1.0), opacity: seen, blur: (1.0 - seen) * 4.0 }
    }

    /// Where the contents are while it moves.
    fn rows(&self) -> Layer {
        if !self.whole {
            return self.layers()[1];
        }
        let seen = self.was.as_ref().map_or(1.0, |w| ((w.2 - COMES.0) / (COMES.1 - COMES.0)).clamp(0.0, 1.0));
        self.unscaled(self.to, seen)
    }

    /// Its button moved on, as when the dock grew: a panel on its way there follows.
    pub fn follow(&mut self, home: Rect) {
        if self.moving && self.from != home {
            self.from = home;
            self.morph.carry(home);
        }
    }

    /// The button it belongs to.
    pub fn home(&self) -> Rect {
        self.from
    }

    /// What it covers right now.
    pub fn cover(&self) -> Rect {
        if self.moving { self.drops().sheet.0 } else { self.to }
    }

    /// A point of the screen as the contents see it while they move. None beside the glass.
    pub fn inward(&self, p: Point) -> Option<Point> {
        let r = self.cover();
        let l = self.rows();
        let inside = p.x >= r.x && p.x < r.right() && p.y >= r.y && p.y < r.bottom();
        (inside && l.scale.x > 0.01 && l.scale.y > 0.01).then(|| point((p.x - l.origin.x) / l.scale.x, (p.y - l.origin.y) / l.scale.y))
    }

    /// A box of the contents as it is on the screen right now: the way back from [`Self::inward`].
    pub fn outward(&self, r: Rect) -> Rect {
        if !self.moving {
            return r.shifted(self.to.x, self.to.y);
        }
        let l = self.rows();
        Rect::new(l.origin.x + r.x * l.scale.x, l.origin.y + r.y * l.scale.y, r.w * l.scale.x, r.h * l.scale.y)
    }

    /// What it covers right now, and the corner of that.
    pub fn outline(&self) -> (Rect, f32) {
        if self.moving { self.drops().sheet } else { (self.to, corner(self.to)) }
    }

    /// How much of its contents shows.
    pub fn seen(&self) -> f32 {
        if self.moving { self.rows().opacity } else { 1.0 }
    }

    /// How much of its contents shows, and sharply: what lies on them as a layer of its own comes and goes so.
    pub fn sharp(&self) -> f32 {
        if !self.moving {
            return 1.0;
        }
        let l = self.rows();
        l.opacity * (1.0 - l.blur / 4.0).clamp(0.0, 1.0)
    }

    pub fn place(&self) -> Rect {
        self.to
    }

    pub fn corner(&self) -> f32 {
        corner(self.to)
    }

    /// Another size, at rest: its contents turned a page.
    pub fn reshape(&mut self, to: Rect) {
        if !self.moving {
            self.to = to;
        }
    }

    pub fn retarget(&mut self, to: Rect) {
        if self.to == to {
            return;
        }
        self.to = to;
        self.morph.retarget(self.from, to, corner(to), false);
        self.moving = true;
    }

    pub fn is_open(&self) -> bool {
        self.open
    }

    /// Opacity of the original icon as it turns into a menu and back.
    pub fn face_opacity(&self) -> f32 {
        if self.moving { self.layers()[0].opacity } else { 0.0 }
    }

    pub fn moving(&self) -> bool {
        self.moving
    }

    /// The two drops of its glass in words, for a look at how it moves.
    pub fn told(&self) -> String {
        let d = self.drops();
        let r = |r: Rect| format!("{:.1},{:.1} {:.1}x{:.1}", r.center().x - self.from.center().x, r.center().y - self.from.center().y, r.w, r.h);
        let l = self.layers();
        format!("sheet {} r{:.1} button {} r{:.1} melt {:.1} tone {:.2} face {:.2} at {:.2} rows {:.2}", r(d.sheet.0), d.sheet.1, r(d.button.0), d.button.1, d.melt, self.morph.tone(), l[0].opacity, l[0].scale.x, l[1].opacity)
    }

    /// Whether its button is still away.
    pub fn shown(&self) -> bool {
        self.open || self.moving
    }

    /// Turns around, from wherever it is. `home`: where the button belongs now.
    pub fn turn(&mut self, open: bool, home: Rect) {
        if self.open != open {
            (self.open, self.moving, self.faces, self.from) = (open, true, None, home);
            (self.was, self.whole) = (None, false);
            self.morph.retarget(home, self.to, corner(self.to), false);
            self.morph.turn(open);
        }
    }

    pub fn step(&mut self, dt: f32, still: bool) {
        self.moving = self.moving && !still && self.morph.step(dt);
        // Back in its button to the eye, whatever its springs still do for most of a second.
        let near = |r: Rect| (r.x - self.from.x).abs().max((r.y - self.from.y).abs()).max((r.w - self.from.w).abs()).max((r.h - self.from.h).abs()) < 0.6;
        let d = self.morph.glass();
        // What is left of the panel is a drop inside the button's.
        let within = |r: Rect| r.x > self.from.x - 0.6 && r.y > self.from.y - 0.6 && r.right() < self.from.right() + 0.6 && r.bottom() < self.from.bottom() + 0.6;
        let home = self.moving && !self.open && self.morph.tone() > 0.985 && near(d.button.0) && (near(d.sheet.0) || within(d.sheet.0) && d.melt < 1.0);
        self.home = if home { self.home + dt } else { 0.0 };
        self.moving &= self.home < 0.04;
        if let Some(w) = &mut self.was {
            w.2 += dt;
        }
        self.was.take_if(|w| w.2 >= COMES.1);
        if !self.moving {
            (self.faces, self.was, self.whole) = (None, None, false);
        }
    }

    /// `button`: the glass its button is made of; None for a bare icon or a place that was clicked.
    /// `wall`: what its glass bends where the window has nothing of its own behind it.
    pub fn draw(&self, ui: &Ui, button: Option<Recipe>, wall: Option<&Canvas>) -> Result<()> {
        let bare = button.is_none();
        let button = button.unwrap_or(Recipe::NONE);
        let look = Recipe::panel(ui.tone());
        let mut pane = Pane::new(self.to, corner(self.to), ui.tone());
        pane.look = look;
        if self.moving {
            let drops = self.drops();
            let round = |(r, v): (Rect, f32)| v.min(r.shorter() / 2.0).max(0.0);
            (pane.rect, pane.radius) = (drops.sheet.0, round(drops.sheet));
            // An icon keeps its corners: only what the glass is round for is round.
            let corner = round(drops.button);
            let corner = if bare { corner + (3.0 - corner) * self.morph.tone() } else { corner };
            pane.other = Some((drops.button.0, corner));
            pane.melt = drops.melt;
            pane.look = look.toward(button, self.morph.tone());
            pane.bend = self.morph.bend();
            if bare {
                // Its button is no glass: the lens dissolves where it becomes one.
                let t = ((self.morph.tone() - 0.7) / 0.28).clamp(0.0, 1.0);
                pane.gone = t * t * (3.0 - 2.0 * t);
            }
            if let Some([face, rows]) = &self.faces {
                pane.faces = [Some((face, self.layers()[0])), Some((rows, self.rows()))];
                if let Some((Was::Seen(old), r, t)) = &self.was {
                    pane.faces[0] = Some((old, self.unscaled(*r, (1.0 - t / GOES).max(0.0))));
                }
            }
        }
        ui.board.pane(&if let Some(wall) = wall { pane.over(wall) } else { pane })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HOME: Rect = Rect::new(1700.0, 1020.0, 180.0, 48.0);
    const PLACE: Rect = Rect::new(1500.0, 300.0, 392.0, 700.0);

    /// A drop between the apps and the clock: on its way out and back it touches neither, and never jumps.
    #[test]
    fn it_passes_what_stands_beside_its_button() {
        let (button, apps) = (Rect::new(700.0, 1020.0, 54.0, 54.0), Rect::new(762.0, 1020.0, 300.0, 54.0));
        let mut p = Panel::new((), button, Rect::new(480.0, 400.0, 960.0, 600.0));
        p.beside = [Some(apps), None];
        let (mut was, mut grown) = (p.cover(), 0.0);
        for n in 0..500 {
            if n == 250 {
                p.turn(false, button);
            }
            p.step(1.0 / 165.0, false);
            for (r, corner) in [p.drops().sheet, p.drops().button] {
                assert!(fits((r, corner), &p.beside, CLEAR) > 0.995, "{n}: {r:?}");
            }
            let (now, d) = (p.cover(), p.drops());
            assert!(!p.moving() || (now.w - was.w).abs() < 130.0, "{n}: {was:?} {now:?}");
            // Going back it only gets smaller until it is in the button, and the button's drop only larger; and that
            // one lands in its place and does not sink below it.
            if n > 256 && p.moving() {
                assert!(now.w < 40.0 || now.w <= was.w + 0.5, "{n}: {was:?} {now:?}");
                assert!(d.button.0.w >= grown - 0.8, "{n}: {grown} {:?}", d.button.0);
                assert!(d.button.0.center().y < button.center().y + 2.0, "{n}: {:?}", d.button.0);
            }
            (was, grown) = (now, d.button.0.w);
        }
        assert!(!p.moving());
    }

    /// Of whatever width, it is in its place when it comes to rest, and is not put there afterwards.
    #[test]
    fn it_arrives_where_it_stays() {
        let (button, apps) = (Rect::new(700.0, 1020.0, 54.0, 54.0), Rect::new(762.0, 1020.0, 300.0, 54.0));
        for w in [90.0, 180.0, 256.0, 330.0, 420.0, 960.0] {
            for x in [button.x, button.center().x - w / 2.0, 640.0] {
                let mut p = Panel::new((), button, Rect::new(x, 500.0, w, 505.0));
                p.beside = [Some(apps), None];
                let mut was = p.cover();
                for n in 0..900 {
                    p.step(1.0 / 165.0, false);
                    let now = p.cover();
                    let off = (now.x - was.x).abs().max((now.y - was.y).abs()).max((now.w - was.w).abs());
                    assert!(p.moving() || off < 0.5, "{w} at {x}, {n}: {was:?} {now:?}");
                    assert!(n < 60 || (now.x - x).abs() < 6.0, "{w} at {x}, {n}: {now:?}");
                    was = now;
                }
                assert!(!p.moving());
            }
        }
    }

    /// What lies on a panel follows its contents: it stays on their picture on the way, and arrives where
    /// they are drawn at rest.
    #[test]
    fn a_box_of_the_contents_is_found_on_the_screen() {
        let mut p = Panel::new((), HOME, PLACE);
        let b = Rect::new(320.0, 240.0, 30.0, 30.0);
        let steps = |p: &mut Panel<()>, n: usize| (0..n).for_each(|_| p.step(1.0 / 120.0, false));
        steps(&mut p, 30);
        let on = p.outward(b);
        assert!(p.moving() && p.outline().0 == p.cover());
        let back = p.inward(on.center()).expect("on the glass");
        assert!((back.x - b.center().x).abs() < 0.01 && (back.y - b.center().y).abs() < 0.01, "{back:?}");
        steps(&mut p, 600);
        assert!(!p.moving());
        assert_eq!(p.outward(b), b.shifted(PLACE.x, PLACE.y));
        // Another height: at once it is on its way, and what lies on it does not jump.
        let was = p.outward(b);
        p.retarget(Rect::new(PLACE.x, 200.0, PLACE.w, 800.0));
        let now = p.outward(b);
        assert!(p.moving() && (now.x - was.x).abs() < 0.5 && (now.y - was.y).abs() < 0.5, "{was:?} {now:?}");
    }
}

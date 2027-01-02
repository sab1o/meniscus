//! A panel is the button it came from: the button leaves its place and turns into the panel, and the
//! panel turns back into that button. Every menu and every pane that
//! opens is one of these.

use render::glass::Canvas;
use render::glass::board::Pane;
use render::glass::geometry::Rect;
use render::glass::morph::{Layer, Morph};
use render::glass::recipe::Recipe;
use crate::{Point, Ui, id, point};
use windows_core::Result;

/// How long it takes from looking like its button to being it.
const LANDS: f32 = 0.04;
/// The corner of a menu, and of a large panel.
const CORNER: [f32; 2] = [28.0, 40.0];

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
    faces: Option<[Canvas; 2]>,
    /// The button as it was when its face was drawn: it may have changed since.
    drawn: Rect,
    /// What they depend on, while nothing in them moves: then they are not drawn again.
    pub calm: Option<u64>,
    /// What it held until it turned into another, and for how long it has been that.
    was: Option<(Was<W>, Rect, f32)>,
    /// Its contents keep their size while it takes another shape.
    whole: bool,
    /// There is a lot to read on it: what lies behind is only light and colour, and little of that.
    pub dense: bool,
}

/// The contents a panel had before: still to be drawn, or their picture.
enum Was<W> {
    Of(W),
    Seen(Canvas),
}

/// For how long the old contents go, and until when the new ones are there.
const GOES: f32 = 0.09;
const COMES: (f32, f32) = (0.05, 0.17);

fn in_picture(r: Rect, scale: f32) -> Rect {
    let part = |v: f32| v - (v * scale).floor() / scale;
    Rect::new(part(r.x), part(r.y), r.w, r.h)
}

/// How even a dense one is.
const DENSE: f32 = 0.55;

pub fn corner(to: Rect) -> f32 {
    (0.118 * to.shorter()).clamp(CORNER[0], CORNER[1]).min(to.shorter() / 2.0)
}

impl<W: Copy> Panel<W> {
    pub fn new(what: W, from: Rect, to: Rect) -> Self {
        let morph = Morph::new(from, to, corner(to), true);
        Self { what, from, to, open: true, morph, moving: true, home: 0.0, faces: None, drawn: from, calm: None, was: None, whole: false, dense: false }
    }

    /// A large one, which comes out of the middle of its button and leaves that where it is.
    pub fn apart(what: W, from: Rect, to: Rect) -> Self {
        Self { morph: Morph::apart(from, to, corner(to)), ..Self::new(what, from, to) }
    }

    /// Whether its button stays where it is.
    pub fn leaves_it(&self) -> bool {
        self.morph.leaves_it()
    }

    /// From a menu it turned into a large one: its button comes back once it is there.
    pub fn grow_up(&mut self) {
        self.morph.grow_up();
    }

    /// Whether it has yet to rise out of the row its button stands in.
    pub fn leaves(&self) -> bool {
        let low = self.morph.bead().map_or_else(|| self.cover().bottom(), |b| b.0.bottom());
        self.moving && self.open && self.to.bottom() <= self.from.y && low > self.from.y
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
        let on = self.cover();
        Layer { origin: point(on.x, on.bottom() - r.h), scale: point(1.0, 1.0), opacity: seen, blur: (1.0 - seen) * 4.0 }
    }

    /// Where the contents are while it moves.
    fn rows(&self) -> Layer {
        if !self.whole {
            return self.morph.layers()[1];
        }
        let seen = self.was.as_ref().map_or(1.0, |w| ((w.2 - COMES.0) / (COMES.1 - COMES.0)).clamp(0.0, 1.0));
        self.unscaled(self.to, seen)
    }

    /// Its button moved on, as when the dock grew or a page scrolled: it follows.
    pub fn follow(&mut self, home: Rect) {
        if self.from != home {
            self.from = home;
            self.morph.carry(home);
        }
    }

    /// Its button is gone: it fades out where it is without turning back into one.
    pub fn detach(&mut self) {
        self.morph.detach();
        self.home = 0.0;
    }

    /// Whether it still belongs to a button.
    pub fn from_button(&self) -> bool {
        self.morph.from_button()
    }

    /// What it carries from now on: the face of the button as that is now, and the contents.
    pub fn carries(&mut self, faces: Option<[Canvas; 2]>) {
        (self.faces, self.drawn) = (faces, self.from);
    }

    /// Where its button's face goes in a picture of it: on the same part of a pixel as on the screen, at `scale`.
    pub fn face(&self, scale: f32) -> Rect {
        in_picture(self.from, scale)
    }

    /// Whether it has yet to be given what it carries, or lands in a button that is not as it was drawn.
    pub fn bare(&self) -> bool {
        self.faces.is_none() || self.from_button() && self.home > 0.0 && self.drawn != self.from
    }

    /// The button it belongs to.
    pub fn home(&self) -> Rect {
        self.from
    }

    /// What it covers right now.
    pub fn cover(&self) -> Rect {
        self.outline().0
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
        if self.moving { self.morph.glass() } else { (self.to, corner(self.to)) }
    }

    /// How much of its contents shows.
    pub fn seen(&self) -> f32 {
        if self.moving { self.rows().opacity * self.morph.there() } else { 1.0 }
    }

    /// How much of its contents shows, and sharply: what lies on them as a layer of its own comes and goes so.
    pub fn sharp(&self) -> f32 {
        if !self.moving {
            return 1.0;
        }
        let l = self.rows();
        l.opacity * self.morph.there() * (1.0 - l.blur / 4.0).clamp(0.0, 1.0)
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
        self.morph.retarget(self.from, to, corner(to));
        self.moving = true;
    }

    pub fn is_open(&self) -> bool {
        self.open
    }

    /// Opacity of the original icon as it turns into a menu and back.
    pub fn face_opacity(&self) -> f32 {
        if self.moving { self.morph.layers()[0].opacity } else { 0.0 }
    }

    pub fn moving(&self) -> bool {
        self.moving
    }

    /// Its glass in words, for a look at how it moves.
    pub fn told(&self) -> String {
        let ((r, round), at, l) = (self.outline(), self.from.center(), self.morph.layers());
        format!("glass {:.1},{:.1} {:.1}x{:.1} r{round:.1} tone {:.2} there {:.2} face {:.2} rows {:.2}", r.center().x - at.x, r.center().y - at.y, r.w, r.h, self.morph.tone(), self.morph.there(), l[0].opacity, l[1].opacity)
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
            self.morph.retarget(home, self.to, corner(self.to));
            self.morph.turn(open);
        }
    }

    pub fn step(&mut self, dt: f32, still: bool) {
        self.moving = self.moving && !still && self.morph.step(dt);
        // Back in its button to the eye, whatever its springs still do.
        let home = self.moving && !self.open && self.morph.landed();
        self.home = if home { self.home + dt } else { 0.0 };
        self.moving &= !home || self.from_button() && self.home < LANDS;
        if let Some(w) = &mut self.was {
            w.2 += dt;
        }
        self.was.take_if(|w| w.2 >= COMES.1);
        if !self.moving {
            (self.faces, self.was, self.whole) = (None, None, false);
        }
    }

    /// How its button's face is shown. The last bit of the way home it goes onto the very pixels it stays on.
    fn button(&self, scale: f32) -> Layer {
        let (on, near) = (self.morph.layers()[0], (self.home / LANDS).min(1.0));
        let sized = on.scale.lerp(point(1.0, 1.0), near) * (self.from.w / self.drawn.w.max(1.0));
        let (at, inside) = (on.origin.lerp(self.from.origin(), near), in_picture(self.drawn, scale));
        Layer {
            origin: at - point(inside.x * sized.x, inside.y * sized.y),
            scale: sized,
            opacity: on.opacity + (1.0 - on.opacity) * near,
            blur: on.blur * (1.0 - near),
        }
    }

    /// `button`: the glass its button is made of; None for a bare icon or a place that was clicked.
    /// `wall`: what its glass bends where the window has nothing of its own behind it.
    pub fn draw(&self, ui: &Ui, button: Option<Recipe>, wall: Option<&Canvas>) -> Result<()> {
        let bare = button.is_none();
        let button = button.unwrap_or(Recipe::NONE);
        // Two rows are as much to read as ten: a short menu is as soft as a long one. A single row, as a search field, stays
        // as clear as a bar.
        let short = self.to.shorter();
        let look = Recipe::sized(ui.tone(), if short > 64.0 { short.max(190.0) } else { short });
        let look = if self.dense { Recipe { solid: look.solid.max(DENSE), ..look } } else { look };
        let mut pane = Pane::new(self.to, corner(self.to), ui.tone());
        pane.look = look;
        if self.moving {
            (pane.rect, pane.radius) = self.morph.glass();
            (pane.opacity, pane.lens) = (self.morph.there(), self.morph.lens());
            if let Some((bead, round, melt)) = self.morph.bead() {
                // A drop of next to nothing has no outline to bend light with.
                if pane.rect.shorter() < 3.0 {
                    (pane.rect, pane.radius) = (bead, round);
                } else {
                    (pane.other, pane.melt) = (Some((bead, round)), melt);
                }
            }
            pane.look = look.toward(button, self.morph.tone());
            if bare {
                // Its button is no glass: the lens is gone before the button is home, or it would stand out behind it.
                let t = ((self.morph.tone() - 0.58) / 0.32).clamp(0.0, 1.0);
                pane.gone = t * t * (3.0 - 2.0 * t);
            }
            if let Some([face, rows]) = &self.faces {
                pane.faces = [self.from_button().then(|| (face, self.button(ui.board.scale))), Some((rows, self.rows()))];
                if let Some((Was::Seen(old), r, t)) = &self.was {
                    pane.faces[0] = Some((old, self.unscaled(*r, (1.0 - t / GOES).max(0.0))));
                }
            }
        }
        if !self.moving {
            pane.light = ui.light(id("panel-light"), self.to);
        }
        ui.board.pane(&if let Some(wall) = wall { pane.over(wall) } else { pane })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HOME: Rect = Rect::new(1700.0, 1020.0, 180.0, 48.0);
    const PLACE: Rect = Rect::new(1500.0, 300.0, 392.0, 700.0);

    /// Out of a row of buttons it goes up first: what stands beside its button is never covered, and it never jumps.
    #[test]
    fn it_passes_what_stands_beside_its_button() {
        let (button, apps) = (Rect::new(700.0, 1020.0, 54.0, 54.0), Rect::new(762.0, 1020.0, 300.0, 54.0));
        let mut p = Panel::new((), button, Rect::new(480.0, 400.0, 960.0, 605.0));
        let mut was = p.cover();
        for n in 0..500 {
            if n == 250 {
                p.turn(false, button);
            }
            p.step(1.0 / 165.0, false);
            let (now, round) = p.outline();
            // As far down as it is over them: its corner ends higher than its middle.
            let short = (apps.x - (now.right() - round)).clamp(0.0, round);
            let down = now.bottom() - round + if short < round { (round * round - short * short).sqrt() } else { -round };
            let down = if apps.x <= now.right() - round { now.bottom() } else { down };
            assert!(now.right() < apps.x || down < apps.y + 1.0, "{n}: {now:?} {round} reaches {down}");
            assert!(!p.moving() || (now.w - was.w).abs() < 130.0, "{n}: {was:?} {now:?}");
            was = now;
        }
        assert!(!p.moving());
    }

    /// Of whatever width, it is in its place when it comes to rest, and is not put there afterwards.
    #[test]
    fn it_arrives_where_it_stays() {
        let button = Rect::new(700.0, 1020.0, 54.0, 54.0);
        for w in [90.0, 180.0, 256.0, 330.0, 420.0, 960.0] {
            for x in [button.x, button.center().x - w / 2.0, 640.0] {
                let mut p = Panel::new((), button, Rect::new(x, 500.0, w, 505.0));
                let mut was = p.cover();
                for n in 0..900 {
                    p.step(1.0 / 165.0, false);
                    let now = p.cover();
                    let off = (now.x - was.x).abs().max((now.y - was.y).abs()).max((now.w - was.w).abs());
                    assert!(p.moving() || off < 0.5, "{w} at {x}, {n}: {was:?} {now:?}");
                    assert!(n < 80 || (now.x - x).abs() < 6.0, "{w} at {x}, {n}: {now:?}");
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

//! A pane that asks for something in the middle of a window: it grows out of what called it, darkens
//! what is behind it, and goes back again. Every question and small form stands on this one.

use crate::{Id, Rect, Ui, point};
use render::glass::board::Pane;
use render::glass::recipe::Recipe;

/// How soft at least it is behind a question.
const QUIET: f32 = 22.0;

pub struct Sheet {
    /// Where the glass is now.
    pub r: Rect,
    pub round: f32,
    /// Where its words belong: they stand still in it while it grows.
    pub at: Rect,
    /// How much of the words is seen.
    pub words: f32,
}

impl Sheet {
    /// Runs `what` with its words on the glass, cut off at its edge.
    pub fn show(&self, ui: &Ui, what: impl FnOnce(Rect)) {
        ui.paint.rounded(self.r, self.round, self.words, || what(self.at));
    }
}

/// The next [`sheet`] with this key sets out anew, wherever the last one was.
pub fn anew(ui: &Ui, key: Id) {
    (0..2).for_each(|part| ui.put(key, part, 0.0));
}

/// Darkens what lies behind a sheet, `k` of the way.
pub fn dim(ui: &Ui, r: Rect, round: f32, k: f32) {
    ui.paint.plate(r, round, [0.0, 0.0, 0.0, 0.29 * k.clamp(0.0, 1.0)]);
}

/// The glass of a sheet on its way to `full`. `from`: what it grows out of; with nothing there it settles from above.
/// `behind`: what gets dark, with its corners. Nothing once it is gone.
pub fn sheet(ui: &Ui, key: Id, from: Rect, full: Rect, corner: f32, open: bool, behind: Option<(Rect, f32)>) -> Option<Sheet> {
    let grows = from.w > 0.0;
    let (response, damping) = if grows && open { (0.35, 0.8) } else { (0.275, 1.0) };
    let there = |stays: bool| if stays { 1.0 } else { 0.0 };
    // Part 0: how much of it is there. 1: how far it is on its way: with nowhere to go back to it stays and fades.
    let k = ui.spring_from(key, 0, 0.0, there(open), response, damping);
    let far = ui.spring_from(key, 1, 0.0, there(open || !grows), response, damping);
    if !open && k < 0.02 {
        return None;
    }
    let shown = k.clamp(0.0, 1.0);
    if let Some((r, round)) = behind {
        dim(ui, r, round, shown);
    }
    let from = if grows { from } else { Rect::around(full.center(), full.w * 1.16, full.h * 1.16) };
    let mix = |a: f32, b: f32| a + (b - a) * far;
    let (x, y) = (mix(from.x, full.x), mix(from.y, full.y));
    let r = Rect::new(x, y, mix(from.right(), full.right()) - x, mix(from.bottom(), full.bottom()) - y);
    let round = corner.min(r.shorter() / 2.0);
    // A question lies over a whole page: nothing of that can be read behind its words.
    let look = Recipe::sized(ui.tone(), r.shorter());
    let look = Recipe { frost: look.frost.max(QUIET), ..look };
    let _ = ui.board.pane(&Pane { opacity: (shown * 2.0).min(1.0), look, ..Pane::new(r, round, ui.tone()) });
    ui.go_on(!open);
    let (c, to) = (point(r.center().x, r.center().y), full.center());
    Some(Sheet { r, round, at: full.shifted(c.x - to.x, c.y - to.y), words: ((shown - 0.35) / 0.65).clamp(0.0, 1.0) })
}

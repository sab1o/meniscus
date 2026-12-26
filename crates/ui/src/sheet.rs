//! A pane that asks for something in the middle of a window: it grows out of what called it, darkens
//! what is behind it, and goes back again. Every question and small form stands on this one.

use crate::{Id, Rect, Ui, point};
use render::glass::recipe::Recipe;
use render::glass::board::Pane;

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

/// Darkens what lies behind a sheet, `k` of the way.
pub fn dim(ui: &Ui, r: Rect, round: f32, k: f32) {
    ui.paint.plate(r, round, [0.0, 0.0, 0.0, if ui.dark() { 0.48 } else { 0.22 } * k.clamp(0.0, 1.0)]);
}

/// The glass of a sheet on its way to `full`. `from`: what it grows out of, if that is known.
/// `behind`: what gets dark, with its corners. Nothing once it is gone.
pub fn sheet(ui: &Ui, key: Id, from: Rect, full: Rect, corner: f32, open: bool, behind: Option<(Rect, f32)>) -> Option<Sheet> {
    let k = ui.spring_from(key, 0, 0.0, if open { 1.0 } else { 0.0 }, if open { 0.36 } else { 0.2 }, if open { 0.82 } else { 1.0 });
    if !open && k < 0.02 {
        return None;
    }
    let shown = k.clamp(0.0, 1.0);
    if let Some((r, round)) = behind {
        dim(ui, r, round, shown);
    }
    let from = if from.w > 0.0 { from } else { full.grown(-14.0) };
    let mix = |a: f32, b: f32| a + (b - a) * k;
    let (x, y) = (mix(from.x, full.x), mix(from.y, full.y));
    let r = Rect::new(x, y, mix(from.right(), full.right()) - x, mix(from.bottom(), full.bottom()) - y);
    let round = corner.min(r.shorter() / 2.0);
    let _ = ui.board.pane(&Pane { look: Recipe::panel(ui.tone()), opacity: (shown * 1.6).min(1.0), ..Pane::new(r, round, ui.tone()) });
    ui.go_on(!open);
    let (c, to) = (point(r.center().x, r.center().y), full.center());
    Some(Sheet { r, round, at: full.shifted(c.x - to.x, c.y - to.y), words: ((shown - 0.35) / 0.65).clamp(0.0, 1.0) })
}

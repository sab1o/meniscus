//! Where a page is scrolled under something that stays: what goes there blurs and dissolves into the page's colour. After
//! sklo, MIT, (c) 2026 Pavlo Nekrasov: https://github.com/pavlonekrasov/sklo.

use crate::ink::faded;
use crate::{Rect, Ui};

/// From how far scrolled on the edge is all there.
const WHOLE: f32 = 72.0;

/// Under what stays at the top of a page that is scrolled `off` DIPs. Of `r` its first `solid` show nothing of the page.
pub fn above(ui: &Ui, r: Rect, solid: f32, off: f32) {
    draw(ui, r, true, solid, off);
}

/// At the foot of a page that goes on for `more` DIPs.
pub fn below(ui: &Ui, r: Rect, solid: f32, more: f32) {
    draw(ui, r, false, solid, more);
}

fn draw(ui: &Ui, r: Rect, above: bool, solid: f32, far: f32) {
    let t = (far / WHOLE).clamp(0.0, 1.0);
    // All at once at first: a line of words that is half hidden is never to be read sharply.
    let seen = t * (2.0 - t);
    if seen < 0.004 || r.w < 1.0 || r.h < 1.0 {
        return;
    }
    if !ui.flat.get() && ui.board.edge(r, above, solid, ui.ink.page, seen).is_ok() {
        return;
    }
    let (steps, soft) = (13, 26.0_f32.min(r.h));
    let full = r.h - soft;
    ui.paint.plate(Rect { y: if above { r.y } else { r.y + soft }, h: full, ..r }, 0.0, faded(ui.ink.page, seen));
    let high = soft / steps as f32;
    for i in 0..steps {
        let y = if above { r.y + full + high * i as f32 } else { r.y + soft - high * (i + 1) as f32 };
        ui.paint.plate(Rect { y, h: high, ..r }, 0.0, faded(ui.ink.page, seen * (1.0 - (i as f32 + 0.5) / steps as f32)));
    }
}

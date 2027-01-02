//! How loud it is, on a drop of glass over the dock while the keys of the volume are used.

use render::glass::Canvas;
use render::glass::board::Pane;
use ui::ink::{Rgba, WHITE, black, faded};
use ui::{Icon, Rect, Side, Ui, Weight, id, point};

const SIZE: (f32, f32) = (268.0, 54.0);

/// `foot`: the top of the dock. `on`: whether it is wanted now.
pub fn draw(ui: &Ui, wall: &Canvas, foot: f32, on: bool, sound: Option<(f32, bool)>) {
    let me = id("loud");
    let seen = ui.spring_from(me, 0, 0.0, if on { 1.0 } else { 0.0 }, if on { 0.2 } else { 0.32 }, 1.0).clamp(0.0, 1.0);
    if seen < 0.004 {
        return;
    }
    let size = ui.spring_from(me, 1, 0.0, if on { 1.0 } else { 0.0 }, 0.34, if on { 0.68 } else { 1.0 });
    let (loud, muted) = sound.unwrap_or((0.0, true));
    let level = ui.spring(me, 2, if muted { 0.0 } else { loud }, 0.18, 1.0).clamp(0.0, 1.0);
    let k = 0.86 + 0.14 * size;
    let r = Rect::around(point(ui.board.bounds().w / 2.0, foot - 22.0 - SIZE.1 / 2.0 + 10.0 * (1.0 - size)), SIZE.0 * k, SIZE.1 * k);
    let _ = ui.board.pane(&Pane { opacity: seen, ..Pane::new(r, r.h / 2.0, ui.tone()) }.over(wall));
    let icon = Icon::loud(if muted { 0.0 } else { loud });
    let words = Rect::new(r.right() - 60.0 * k, r.y, 44.0 * k, r.h);
    // All of the drop is the level, as in the panel: what it covers is drawn in the colours that stand out from it.
    let draw = |sign: Rgba, ink: Rgba| {
        ui::controls::symbol(ui, me, point(r.x + 30.0 * k, r.center().y), icon, 23.0 * k, sign, 0.0, true);
        ui.paint.text(words, &format!("{:.0}", level * 100.0), 14.0 * k, Weight::Medium, Side::Middle, ink);
    };
    draw(faded(ui.ink.text, seen), faded(ui.ink.text, seen));
    let full = Rect { w: r.w * level, ..r };
    if full.w > 0.5 {
        ui.paint.rounded(r, r.h / 2.0, seen, || {
            ui.paint.clipped(full, || {
                ui.paint.plate(full, 0.0, WHITE);
                draw(ui.ink.accent, black(0.8));
            });
        });
    }
}

/// Small glass pill shown for a second when switching virtual desktops with Win+Ctrl+arrows.
pub fn draw_desk(ui: &Ui, wall: &Canvas, foot: f32, on: bool, name: &str) {
    let me = id("desk-pill");
    let seen = ui.spring_from(me, 0, 0.0, if on { 1.0 } else { 0.0 }, if on { 0.18 } else { 0.28 }, 1.0).clamp(0.0, 1.0);
    if seen < 0.004 || name.is_empty() {
        return;
    }
    let size = ui.spring_from(me, 1, 0.0, if on { 1.0 } else { 0.0 }, 0.3, if on { 0.72 } else { 1.0 });
    let k = 0.88 + 0.12 * size;
    let wide = (ui.paint.width(name, 14.5, Weight::Medium) + 64.0).clamp(132.0, 320.0);
    let h = 44.0;
    let r = Rect::around(point(ui.board.bounds().w / 2.0, foot - 22.0 - h / 2.0 + 10.0 * (1.0 - size)), wide * k, h * k);
    let _ = ui.board.pane(&Pane { opacity: seen, ..Pane::new(r, r.h / 2.0, ui.tone()) }.over(wall));
    let ink = faded(ui.ink.text, seen);
    ui.paint.icon(point(r.x + 24.0 * k, r.center().y), Icon::Windowed, 17.0 * k, ink, 0.0);
    let words = Rect::new(r.x + 42.0 * k, r.y, (r.w - 58.0 * k).max(16.0), r.h);
    ui.paint.text(words, name, 14.5 * k, Weight::Medium, Side::Left, ink);
}

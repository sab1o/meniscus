//! What a hand does to the controls: a frame every few hundredths of a second, side by side.

use super::{FRAME, write};
use render::glass::board::Pane;
use render::glass::geometry::{Rect, point};
use std::path::Path;
use ui::{Icon, Ui, controls, id};
use windows_core::Result;

const CELL: (usize, usize) = (430, 230);
const SHEET: (usize, usize) = (6, 8);
/// Frames from one picture to the next.
const EACH: usize = 8;

/// Where the pointer is after so many seconds, and whether it is down.
const HAND: [(f32, f32, f32, bool); 16] = [
    (0.0, 60.0, 60.0, false),
    (0.15, 60.0, 60.0, true),
    (0.5, 60.0, 60.0, false),
    (0.95, 170.0, 60.0, true),
    (1.15, 170.0, 60.0, false),
    (1.5, 340.0, 60.0, true),
    (1.56, 340.0, 60.0, false),
    (2.0, 330.0, 120.0, true),
    (2.05, 330.0, 120.0, false),
    (2.55, 110.0, 180.0, true),
    (2.75, 150.0, 180.0, true),
    (2.85, 260.0, 180.0, true),
    (2.95, 330.0, 180.0, true),
    (3.15, 330.0, 180.0, false),
    (3.3, 200.0, 215.0, false),
    (9.0, 200.0, 215.0, false),
];

pub fn film(dark: bool, folder: &Path) -> Result<()> {
    let mut ui = Ui::new(&render::Device::new()?, (CELL.0 as u32, CELL.1 as u32), 1.0, dark)?;
    let wide = CELL.0 * SHEET.0;
    let mut sheet = vec![0u8; wide * CELL.1 * SHEET.1 * 4];
    let (mut on, mut chosen, mut value, mut down) = (false, 0, 0.2, false);
    for n in 0..SHEET.0 * SHEET.1 * EACH {
        let t = n as f32 * FRAME;
        let &(_, x, y, held) = HAND.iter().rev().find(|h| h.0 <= t).unwrap_or(&HAND[0]);
        (ui.pointer.pressed, ui.pointer.released) = (held && !down, down && !held);
        (ui.pointer.at, ui.pointer.down, down) = (Some(point(x, y)), held, held);
        ui.advance(FRAME);
        ui.begin();
        let all = ui.board.bounds();
        ui.paint.plate(all, 0.0, if dark { [0.05, 0.16, 0.2, 1.0] } else { [0.5, 0.74, 0.78, 1.0] });
        for i in 0..24 {
            let c = [0.9 - 0.03 * i as f32, 0.35 + 0.02 * i as f32, 0.25 + 0.03 * i as f32, 0.8];
            ui.paint.disc(point(20.0 + 18.0 * i as f32, 40.0 + 53.0 * (i * 7 % 4) as f32), 9.0, c);
        }
        ui.board.pane(&Pane::new(all.grown(-10.0), 30.0, ui.tone()))?;
        controls::orb(&ui, "orb", point(60.0, 60.0), 54.0, Icon::Search);
        controls::button(&ui, id("button"), Rect::new(110.0, 42.0, 140.0, 36.0), "Compress", false);
        on ^= controls::switch(&ui, id("switch"), point(340.0, 60.0), on, Rect::new(300.0, 40.0, 80.0, 40.0));
        chosen = controls::segmented(&ui, id("choice"), Rect::new(40.0, 102.0, 350.0, 36.0), &["Light", "Dark", "System"], chosen).unwrap_or(chosen);
        value = controls::slider(&ui, id("slider"), Rect::new(40.0, 162.0, 350.0, 36.0), value, None).unwrap_or(value);
        ui.end()?;
        if n % EACH == 0 {
            let (n, px) = (n / EACH, ui.board.read()?);
            for (row, line) in px.chunks_exact(CELL.0 * 4).enumerate() {
                let to = ((n / SHEET.0 * CELL.1 + row) * wide + n % SHEET.0 * CELL.0) * 4;
                sheet[to..to + line.len()].copy_from_slice(line);
            }
        }
    }
    write(&folder.join("press.png"), (wide as u32, (CELL.1 * SHEET.1) as u32), &sheet)
}

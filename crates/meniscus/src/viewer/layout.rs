//! Where the glass of the window of pictures stands, at any size it may have.

use ui::{Rect, point};

pub use crate::show::glass::buttons;

/// The tools of looking, at the bottom.
pub fn view_bar((w, h): (f32, f32), tools: usize) -> Rect {
    let wide = (tools as f32 * 48.0 + 8.0).min(w - 28.0);
    Rect::new((w - wide) / 2.0, h - 18.0 - 50.0, wide, 50.0)
}

/// The button that shows the text: beside the tools, or above them where there is no room.
pub fn text_button((w, _): (f32, f32), bar: Rect) -> Rect {
    let x = w - 14.0 - 40.0;
    let y = if x >= bar.right() + 8.0 { bar.center().y - 20.0 } else { bar.y - 8.0 - 40.0 };
    Rect::new(x, y, 40.0, 40.0)
}

/// What is written with: five tools, the colours, a step back and ahead, Copy and Save.
pub const PENS: usize = 5;
pub const INKS: usize = 6;

/// A button with a word on it swells when it is pressed: so far from the next one it does not touch it.
const APART: f32 = 12.0;

pub struct Edit {
    /// The colours are behind one dot.
    pub folded: bool,
    pub back: Rect,
    pub bar: Rect,
    pub tools: [Rect; PENS],
    /// Where the colours are: each of them, or the one dot.
    pub inks: Vec<Rect>,
    pub lines: [f32; 2],
    pub steps: [Rect; 2],
    pub copy: Rect,
    pub save: Rect,
}

/// `shown`: how much of the colours is there, 0 to 1.
pub fn edit((w, h): (f32, f32), shown: f32) -> Edit {
    let wide = |cell: f32, inks: f32, button: f32| 8.0 + cell * (PENS as f32 + 2.0) + inks + 7.0 + APART + button * 2.0 + APART + 14.0;
    let all = 30.0 * INKS as f32 + 12.0;
    // The fullest that fits, judged with the colours out, so that it does not change with the tool.
    let room = w - 16.0;
    let (folded, cell, slot, button) = if wide(44.0, all, 68.0) <= room {
        (false, 44.0, all, 68.0)
    } else if wide(44.0, 44.0, 68.0) <= room {
        (true, 44.0, 44.0, 68.0)
    } else {
        (true, 38.0, 36.0, 60.0)
    };
    let inks_wide = slot * shown;
    let total = wide(cell, inks_wide, button);
    let bar = Rect::new((w - total) / 2.0, h - 18.0 - 54.0, total, 54.0);
    let at = |x: f32, wide: f32| Rect::new(x, bar.y + 5.0, wide, 44.0);
    let tools = std::array::from_fn(|i| at(bar.x + 8.0 + cell * i as f32, cell));
    let start = bar.x + 8.0 + cell * PENS as f32;
    let inks = if folded { vec![at(start, inks_wide)] } else { (0..INKS).map(|i| at(start + 6.0 * shown + 30.0 * shown * i as f32, 30.0 * shown)).collect() };
    let first = start + inks_wide;
    let steps = [at(first + 5.0, cell), at(first + 5.0 + cell, cell)];
    let second = first + 5.0 + cell * 2.0 + 2.0;
    let copy = Rect::new(second + APART, bar.y + 9.0, button, 36.0);
    let save = Rect::new(copy.right() + APART, copy.y, button, 36.0);
    let beside = Rect::new(bar.x - 54.0, bar.y + 5.0, 44.0, 44.0);
    let back = if beside.x >= 8.0 { beside } else { Rect::new(14.0, 66.0, 44.0, 44.0) };
    Edit { folded, back, bar, tools, inks, lines: [first, second], steps, copy, save }
}

/// The colours out of their dot, above it.
pub fn palette(dot: Rect, bar: Rect, room: f32) -> Rect {
    let wide = 34.0 * INKS as f32 + 12.0;
    let x = (dot.center().x - wide / 2.0).clamp(8.0, (room - wide - 8.0).max(8.0));
    Rect::new(x, bar.y - 8.0 - 50.0, wide, 50.0)
}

fn meets(a: Rect, b: Rect) -> bool {
    a.x < b.right() && a.right() > b.x && a.y < b.bottom() && a.bottom() > b.y
}

/// Where the bubble of a selection stands: above it, else below, else beside it, never on it while
/// there is room anywhere.
pub fn bubble(taken: Rect, (w, h): (f32, f32), room: (f32, f32)) -> Rect {
    let mid = taken.center();
    let x = |at: f32| at.clamp(8.0, (room.0 - w - 8.0).max(8.0));
    let y = |at: f32| at.clamp(8.0, (room.1 - h - 8.0).max(8.0));
    let spots = [
        // Clear of the title and the tools.
        Rect::new(x(mid.x - w / 2.0), taken.y - h - 10.0, w, h),
        Rect::new(x(mid.x - w / 2.0), taken.bottom() + 10.0, w, h),
        Rect::new(taken.right() + 10.0, y(mid.y - h / 2.0), w, h),
        Rect::new(taken.x - w - 10.0, y(mid.y - h / 2.0), w, h),
    ];
    let inside = |r: &Rect| r.x >= 8.0 && r.right() <= room.0 - 8.0 && r.y >= 64.0 && r.bottom() <= room.1 - 76.0;
    let fair = |r: &Rect| r.x >= 8.0 && r.right() <= room.0 - 8.0 && r.y >= 8.0 && r.bottom() <= room.1 - 8.0 && !meets(*r, taken);
    let last = || Rect::around(point(x(mid.x - w / 2.0) + w / 2.0, room.1 - 96.0), w, h);
    spots.iter().find(|r| inside(r)).or_else(|| spots.iter().find(|r| fair(r))).copied().unwrap_or_else(last)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn apart(all: &[Rect], room: f32, what: &str) {
        for (i, a) in all.iter().enumerate() {
            assert!(a.x >= 0.0 && a.right() <= room + 0.01, "{what} {room}: {a:?} leaves the window");
            for b in &all[i + 1..] {
                // Neighbours may touch.
                assert!(!meets(a.grown(-0.01), b.grown(-0.01)), "{what} {room}: {a:?} on {b:?}");
            }
        }
    }

    #[test]
    fn nothing_collides_at_any_size() {
        for w in crate::show::LEAST.0 as u32..=2000 {
            let (room, w) = ((w as f32, crate::show::LEAST.1), w as f32);
            let bar = view_bar(room, 9);
            assert!(bar.w / 9.0 >= 40.0 && crate::show::glass::title_most(w) >= 200.0, "{w}");
            let title = Rect::new(14.0, 9.0, crate::show::glass::title_most(w), 48.0);
            apart(&[title, buttons(w), bar, text_button(room, bar)], w, "looking");
            for shown in [0.0, 0.5, 1.0] {
                let e = edit(room, shown);
                let mut cells: Vec<Rect> = e.tools.iter().chain(&e.steps).copied().chain([e.copy, e.save]).collect();
                cells.extend(e.inks.iter().filter(|r| r.w > 0.0));
                apart(&cells, w, "writing");
                assert!(cells.iter().all(|c| c.x >= e.bar.x && c.right() <= e.bar.right() + 0.01), "{w}: out of the bar");
                assert!(e.tools[0].w >= 38.0);
                apart(&[title, buttons(w), e.bar, e.back], w, "writing");
                if e.folded {
                    apart(&[palette(e.inks[0], e.bar, w), e.bar, title], w, "colours");
                }
            }
        }
        assert!(edit((500.0, 360.0), 1.0).folded && !edit((900.0, 600.0), 1.0).folded);
    }

    #[test]
    fn the_bubble_is_beside_what_is_taken() {
        let room = (800.0, 600.0);
        for taken in [Rect::new(300.0, 300.0, 200.0, 20.0), Rect::new(300.0, 10.0, 200.0, 20.0), Rect::new(0.0, 570.0, 800.0, 20.0), Rect::new(10.0, 40.0, 500.0, 540.0)] {
            let r = bubble(taken, (180.0, 40.0), room);
            assert!(!meets(r, taken), "{r:?} on {taken:?}");
            assert!(r.x >= 0.0 && r.y >= 0.0 && r.right() <= room.0 && r.bottom() <= room.1);
        }
        assert!(bubble(Rect::new(300.0, 300.0, 200.0, 20.0), (180.0, 40.0), room).bottom() < 300.0);
    }
}

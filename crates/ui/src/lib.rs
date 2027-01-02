//! Our own controls and shapes, for every surface: glass that floats, round corners, one pen for all
//! icons, and springs instead of timed curves. Nothing here is taken from Windows' look.
//!
//! A surface describes itself anew at every frame it draws, and draws only while something moves.

#[cfg(windows)]
pub mod alert;
#[cfg(windows)]
pub mod controls;
#[cfg(windows)]
pub mod edge;
pub mod ink;

#[cfg(windows)]
mod line;
#[cfg(windows)]
pub mod list;
#[cfg(windows)]
mod mood;
#[cfg(windows)]
pub mod paint;
#[cfg(windows)]
pub mod panel;
#[cfg(windows)]
pub mod pen;
#[cfg(windows)]
pub mod plate;
#[cfg(windows)]
pub mod popup;
#[cfg(windows)]
pub mod say;
#[cfg(windows)]
pub mod sheet;
#[cfg(windows)]
pub mod side;
#[cfg(windows)]
pub mod sketch;
#[cfg(windows)]
mod stamps;
#[cfg(windows)]
pub mod touch;

#[cfg(windows)]
pub use paint::{Paint, Side, Weight};
#[cfg(windows)]
pub use pen::Icon;
#[cfg(windows)]
pub use touch::{Id, Moves, Touch, Ui, id};
pub use render::glass::geometry::{Point, Rect, point};

/// The mark behind a row of a list, a little apart from the next one: two of them never touch.
pub fn apart(row: Rect) -> Rect {
    Rect { y: row.y + 2.0, h: row.h - 4.0, ..row }
}

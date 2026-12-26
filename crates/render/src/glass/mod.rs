//! Liquid glass, one material for every surface: a pane that bends, blurs and tints what is behind
//! it, with a lit rim and a soft shadow, and that pours out of the control that opened it.
//!
//! Windows lets no window bend the live picture under it: DWM offers a blur (Acrylic) and nothing
//! else. The glass therefore bends a [`Picture`] of that place, taken just before the pane
//! appears. For what is open over the dock a [`Watch`] brings a new one whenever something behind it changes.
//!
//! [`geometry`], [`spring`], [`recipe`] and [`morph`] are pure. On Windows a [`Sheet`] is a pane in a
//! window of its own, drawn by one thread for the whole process: the motion goes on while the
//! thread that opened the menu waits for a slow shell extension, and nothing runs once it rests.

pub mod geometry;
pub mod morph;
pub mod recipe;
pub mod spring;

#[cfg(windows)]
pub mod board;
#[cfg(windows)]
mod gpu;
#[cfg(windows)]
mod sheet;
#[cfg(windows)]
mod watch;
#[cfg(windows)]
pub(crate) use gpu::Kit;
#[cfg(windows)]
pub use gpu::{Canvas, Low, Picture, Shot, Still, grab, shoot};
#[cfg(windows)]
pub use watch::{Changed, Eyes, Piece, Watch};
#[cfg(windows)]
pub use sheet::{Glow, Opening, Sheet, available};

/// How far a droplet swings outside its two ends while it moves, in DIPs.
pub const OVERSHOOT: f32 = 44.0;

/// Between a pane's edge and its contents' own box, in DIPs: a rounder corner needs more room.
pub const RIM: f32 = 4.0;
/// The corner of a sheet that carries rows of text.
pub const CORNER: f32 = 22.0;

//! Liquid glass, one material for every surface: a pane that bends, blurs and tints what is behind
//! it, with a lit rim and a soft shadow, and that pours out of the control that opened it.
//!
//! Windows lets no window bend the live picture under it: DWM offers a blur (Acrylic) and nothing
//! else. The glass therefore bends a [`Canvas`] of that place, taken just before the pane
//! appears. For what is open over the dock a [`Watch`] brings a new one whenever something behind it changes.
//!
//! [`geometry`], [`spring`], [`recipe`] and [`morph`] are pure. A [`board::Board`] draws panes on a surface.

pub mod geometry;
pub mod morph;
pub mod recipe;
pub mod spring;

#[cfg(windows)]
pub mod board;
#[cfg(windows)]
mod gauge;
#[cfg(windows)]
mod gpu;
#[cfg(windows)]
mod watch;
#[cfg(windows)]
pub(crate) use gpu::Kit;
#[cfg(windows)]
pub use gauge::Gauge;
#[cfg(windows)]
pub use gpu::{Canvas, Low, Shot, grab, shoot};
#[cfg(windows)]
pub use watch::{Changed, Eyes, Piece, Watch};

/// How far a droplet swings outside its two ends while it moves, in DIPs.
pub const OVERSHOOT: f32 = 44.0;


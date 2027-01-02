//! What every window of Meniscus draws with: the graphics device, a window's surface, the glass, text, and
//! the look the user chose.

mod device;
mod direct;
pub mod film;
pub mod frames;
pub mod glass;
pub mod meter;
mod spoken;
pub mod style;
mod surface;
pub mod text;

pub use device::{Device, settle};
pub use surface::{ROUND as WINDOW_ROUND, Surface};
pub use windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F as Color;

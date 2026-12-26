//! What stands in the corner of the dock, from Windows' side: the calls programs make for their tray
//! icons, how loud the sound is, whether there is a network, and the ending of an app.

pub mod appcommand;
pub mod audio;
mod end;
mod icon;
pub mod status;
pub mod tray;

pub use end::end_task;
pub use icon::{forward as forward_tray, icon_image};

//! What the clipboard history and the emoji table are made of: Windows' history, read and followed by a
//! worker; the emojis, symbols and kaomoji with their names; and the way back into the window in use.

pub mod clip;
pub mod model;
pub mod table;
pub mod win;

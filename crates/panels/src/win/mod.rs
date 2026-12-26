//! Windows' side: the worker, the foreground and the keys.

pub mod input;
pub mod worker;

use windows::Win32::UI::WindowsAndMessaging::WM_APP;

/// The history was read: a boxed pair of how it stands and its entries comes in lParam, for the one who gets it.
pub const MSG_HISTORY: u32 = WM_APP + 2;

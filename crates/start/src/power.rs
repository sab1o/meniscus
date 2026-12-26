//! Sleep, off, on again, locked.

use shelldata::log;
use windows::Win32::Foundation::HANDLE;
use windows::Win32::Security::*;
use windows::Win32::System::Power::SetSuspendState;
use windows::Win32::System::Shutdown::*;
use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
use windows_core::{Error, Owned, Result};

#[derive(Clone, Copy, Debug)]
pub enum Power {
    Sleep,
    Shutdown,
    Restart,
    Lock,
}

/// At once. Apps may still ask to save something first.
pub fn run(p: Power) {
    // SAFETY: plain calls; the right that some of them need is switched on before.
    let done = unsafe {
        match p {
            // Comes back when the PC wakes up.
            Power::Sleep => if SetSuspendState(false, false, false) { Ok(()) } else { Err(Error::from_thread()) },
            Power::Shutdown => leave(EWX_SHUTDOWN | EWX_POWEROFF),
            Power::Restart => leave(EWX_REBOOT),
            Power::Lock => LockWorkStation(),
        }
    };
    if let Err(e) = done {
        log::line(&format!("{p:?}: {e}"));
    }
}

fn leave(how: EXIT_WINDOWS_FLAGS) -> Result<()> {
    may_shut_down()?;
    // SAFETY: a plain call.
    unsafe { ExitWindowsEx(how, SHTDN_REASON_MAJOR_OTHER | SHTDN_REASON_MINOR_OTHER | SHTDN_REASON_FLAG_PLANNED) }
}

/// Every user has the right to shut down, but switched off. That it was not granted is no error here: Windows then
/// refuses what comes next.
fn may_shut_down() -> Result<()> {
    let mut token = HANDLE::default();
    let mut right = TOKEN_PRIVILEGES { PrivilegeCount: 1, ..Default::default() };
    right.Privileges[0].Attributes = SE_PRIVILEGE_ENABLED;
    // SAFETY: the token is ours to close; everything else is a local.
    unsafe {
        OpenProcessToken(GetCurrentProcess(), TOKEN_ADJUST_PRIVILEGES | TOKEN_QUERY, &mut token)?;
        let token = Owned::new(token);
        LookupPrivilegeValueW(None, SE_SHUTDOWN_NAME, &mut right.Privileges[0].Luid)?;
        AdjustTokenPrivileges(*token, false, Some(&right), 0, None, None)
    }
}

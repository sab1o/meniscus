//! Windows' own Start, search and quick settings run on beside ours, unseen, and are started again when they are ended.
//! They keep what they hold in memory for nobody: it is handed back while they rest. They stay as they are otherwise,
//! and open as ever should Windows need them.

use crate::ending::{holds, open, path_of};
use std::collections::HashMap;
use windows::Win32::Foundation::{CloseHandle, FILETIME};
use windows::Win32::System::Diagnostics::ToolHelp::{CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS};
use windows::Win32::System::Threading::*;

/// Theirs, and where Windows has them.
const THEIRS: [(&str, &str); 3] = [("startmenuexperiencehost.exe", r"\systemapps\"), ("searchhost.exe", r"\systemapps\"), ("shellhost.exe", r"\system32\")];
/// Below this there is nothing to win.
const LITTLE: u64 = 12 << 20;
/// Work of up to 600 ms between two looks is what one does that nobody uses.
const NOTHING: u64 = 6_000_000;

/// What each has worked by the last look. One that did something since is in use, and left alone.
#[derive(Default)]
pub struct Shrinks(HashMap<u32, u64>);

impl Shrinks {
    /// One look at them. Gives how much was handed back.
    pub fn look(&mut self) -> u64 {
        let windows = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into()).to_lowercase();
        let (was, mut won) = (std::mem::take(&mut self.0), 0);
        // SAFETY: a snapshot of our own, read with a sized entry, and handles of our own; all are closed here.
        unsafe {
            let Ok(all) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else { return 0 };
            let mut entry = PROCESSENTRY32W { dwSize: size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
            let mut more = Process32FirstW(all, &mut entry).is_ok();
            while more {
                let pid = entry.th32ProcessID;
                let len = entry.szExeFile.iter().position(|c| *c == 0).unwrap_or(entry.szExeFile.len());
                let name = String::from_utf16_lossy(&entry.szExeFile[..len]).to_lowercase();
                more = Process32NextW(all, &mut entry).is_ok();
                let Some((_, dir)) = THEIRS.iter().find(|t| t.0 == name) else { continue };
                let Some(h) = open(pid, PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SET_QUOTA) else { continue };
                let own = path_of(h).is_some_and(|p| p.to_lowercase().starts_with(&format!("{windows}{dir}")));
                if own && let Some(worked) = worked(h) {
                    let has = holds(h);
                    if was.get(&pid).is_some_and(|w| worked.saturating_sub(*w) < NOTHING) && has > LITTLE && SetProcessWorkingSetSize(h, usize::MAX, usize::MAX).is_ok() {
                        won += has;
                    }
                    self.0.insert(pid, worked);
                }
                let _ = CloseHandle(h);
            }
            let _ = CloseHandle(all);
        }
        won
    }
}

/// How long it has worked in all, in steps of 100 ns.
fn worked(h: windows::Win32::Foundation::HANDLE) -> Option<u64> {
    let [mut made, mut ended, mut kernel, mut user] = [FILETIME::default(); 4];
    // SAFETY: a query into locals.
    unsafe { GetProcessTimes(h, &mut made, &mut ended, &mut kernel, &mut user).ok()? };
    let ticks = |t: FILETIME| u64::from(t.dwHighDateTime) << 32 | u64::from(t.dwLowDateTime);
    Some(ticks(kernel) + ticks(user))
}

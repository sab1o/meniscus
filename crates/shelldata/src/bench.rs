//! For measurements only.

use windows::Win32::Foundation::FILETIME;
use windows::Win32::System::ProcessStatus::{K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS_EX2};
use windows::Win32::System::SystemInformation::GetSystemTimePreciseAsFileTime;
use windows::Win32::System::Threading::{GetCurrentProcess, GetProcessTimes};

/// How long this process has been there.
pub fn ms_since_process_start() -> f64 {
    let (mut made, mut other) = (FILETIME::default(), [FILETIME::default(); 3]);
    let [ended, kernel, user] = &mut other;
    // SAFETY: a question about the own process, answered into locals.
    let now = unsafe {
        if GetProcessTimes(GetCurrentProcess(), &mut made, ended, kernel, user).is_err() {
            return 0.0;
        }
        GetSystemTimePreciseAsFileTime()
    };
    let ticks = |t: FILETIME| u64::from(t.dwHighDateTime) << 32 | u64::from(t.dwLowDateTime);
    ticks(now).saturating_sub(ticks(made)) as f64 / 10_000.0
}

/// KiB that are in memory now and shared with nobody.
pub fn private_ws_kib() -> u64 {
    let size = size_of::<PROCESS_MEMORY_COUNTERS_EX2>() as u32;
    let mut m = PROCESS_MEMORY_COUNTERS_EX2 { cb: size, ..Default::default() };
    // SAFETY: a question about the own process; the structure says how large it is.
    let _ = unsafe { K32GetProcessMemoryInfo(GetCurrentProcess(), (&raw mut m).cast(), size) };
    m.PrivateWorkingSetSize as u64 / 1024
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn time_goes_on() {
        let first = ms_since_process_start();
        std::thread::sleep(std::time::Duration::from_millis(10));
        assert!(first > 0.0 && ms_since_process_start() >= first + 9.0);
    }

    #[test]
    fn memory_that_is_used_counts() {
        let before = private_ws_kib();
        let mut much = vec![0u8; 8 << 20];
        much.iter_mut().step_by(4096).for_each(|b| *b = 1);
        let after = private_ws_kib();
        std::hint::black_box(&much);
        assert!(before > 0 && (6 << 10..12 << 10).contains(&after.saturating_sub(before)), "{before} {after}");
    }
}

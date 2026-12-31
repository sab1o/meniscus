//! The time, as the user's region writes it.

use windows::Win32::Globalization::{DATE_SHORTDATE, GetDateFormatEx, GetTimeFormatEx, TIME_NOSECONDS};
use windows::Win32::System::SystemInformation::GetLocalTime;
use windows_core::PCWSTR;

/// The time and the date, short.
pub fn now() -> (String, String) {
    let (mut time, mut date) = ([0u16; 80], [0u16; 80]);
    // SAFETY: no name stands for the user's own region, no time for now; Windows is told how much room there is.
    let (t, d) = unsafe {
        (
            GetTimeFormatEx(PCWSTR::null(), TIME_NOSECONDS, None, PCWSTR::null(), Some(&mut time)),
            GetDateFormatEx(PCWSTR::null(), DATE_SHORTDATE, None, PCWSTR::null(), Some(&mut date), PCWSTR::null()),
        )
    };
    // The number counts the zero at the end, and is 0 where it failed.
    let text = |from: &[u16], n: i32| String::from_utf16_lossy(&from[..(n as usize).saturating_sub(1).min(from.len())]);
    (text(&time, t.max(0)), text(&date, d.max(0)))
}

/// The time with its seconds.
pub fn exact() -> String {
    let mut time = [0u16; 80];
    // SAFETY: as in [`now`].
    let n = unsafe { GetTimeFormatEx(PCWSTR::null(), Default::default(), None, PCWSTR::null(), Some(&mut time)) };
    String::from_utf16_lossy(&time[..(n.max(1) - 1) as usize])
}

/// Never 0: a timer is set with it.
pub fn ms_to_next_second() -> u64 {
    // SAFETY: a plain question.
    1000 - u64::from(unsafe { GetLocalTime() }.wMilliseconds).min(999)
}

/// Never 0: a timer is set with it.
pub fn ms_to_next_minute() -> u64 {
    // SAFETY: a plain question.
    let t = unsafe { GetLocalTime() };
    60_000u64.saturating_sub(u64::from(t.wSecond) * 1000 + u64::from(t.wMilliseconds)).clamp(1, 60_000)
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_time_is_written() {
        let (time, date) = super::now();
        assert!(!time.is_empty() && !date.is_empty() && !time.contains('\0') && !date.contains('\0'));
        assert!(super::exact().len() > time.len() && (1..=1000).contains(&super::ms_to_next_second()));
        assert!((1..=60_000).contains(&super::ms_to_next_minute()));
    }
}

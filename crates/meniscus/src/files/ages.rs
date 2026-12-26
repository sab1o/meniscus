//! How long ago something was changed, as one would say it, and the parts a list falls into by that.

use windows::Win32::Foundation::{FILETIME, SYSTEMTIME};
use windows::Win32::System::SystemInformation::{GetLocalTime, GetSystemTimeAsFileTime};
use windows::Win32::System::Time::{FileTimeToSystemTime, SystemTimeToFileTime, TzSpecificLocalTimeToSystemTime};

pub const NAMES: [&str; 8] = ["Today", "Yesterday", "Earlier this week", "Last week", "This month", "Last month", "This year", "Older"];

const SECOND: u64 = 10_000_000;
const DAY: u64 = 86_400 * SECOND;

fn whole(t: FILETIME) -> u64 {
    u64::from(t.dwHighDateTime) << 32 | u64::from(t.dwLowDateTime)
}

pub fn now() -> u64 {
    // SAFETY: a plain query.
    whole(unsafe { GetSystemTimeAsFileTime() })
}

/// "45 min ago" for up to a week. None for what is older, or yet to come.
pub fn ago(t: u64, now: u64) -> Option<String> {
    let s = now.checked_sub(t)? / SECOND;
    Some(match s {
        0..60 => "Just now".into(),
        60..3600 => format!("{} min ago", s / 60),
        3600..86_400 => format!("{} h ago", s / 3600),
        86_400..604_800 => format!("{} d ago", s / 86_400),
        _ => return None,
    })
}

/// When each part begins, the last one first.
pub struct Ages([u64; 7]);

impl Ages {
    pub fn now() -> Self {
        // SAFETY: a plain query.
        Self::at(unsafe { GetLocalTime() })
    }

    /// `at`: a moment on the user's clock.
    fn at(at: SYSTEMTIME) -> Self {
        // Days are counted on the user's clock, and only then told as the time of files.
        let count = |y: u16, m: u16, d: u16| {
            let mut t = FILETIME::default();
            // SAFETY: a date that exists, into a local.
            let _ = unsafe { SystemTimeToFileTime(&SYSTEMTIME { wYear: y, wMonth: m, wDay: d, ..Default::default() }, &mut t) };
            whole(t)
        };
        let real = |t: u64| {
            let (mut here, mut utc, mut out) = (SYSTEMTIME::default(), SYSTEMTIME::default(), FILETIME::default());
            // SAFETY: conversions into locals.
            unsafe {
                let _ = FileTimeToSystemTime(&FILETIME { dwLowDateTime: t as u32, dwHighDateTime: (t >> 32) as u32 }, &mut here);
                let _ = TzSpecificLocalTimeToSystemTime(None, &here, &mut utc);
                let _ = SystemTimeToFileTime(&utc, &mut out);
            }
            whole(out)
        };
        let (y, m) = (at.wYear, at.wMonth);
        let today = count(y, m, at.wDay);
        // Sunday is 0 to Windows; a week begins on Monday here, as in the calendar.
        let week = today - u64::from((at.wDayOfWeek + 6) % 7) * DAY;
        let before = if m == 1 { count(y - 1, 12, 1) } else { count(y, m - 1, 1) };
        let mut all = [today, today - DAY, week, week - 7 * DAY, count(y, m, 1), before, count(y, 1, 1)].map(real);
        for i in 1..all.len() {
            all[i] = all[i].min(all[i - 1]);
        }
        Self(all)
    }

    /// Which of `NAMES` it is.
    pub fn of(&self, t: u64) -> usize {
        self.0.iter().position(|from| t >= *from).unwrap_or(7)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_is_said_as_one_would() {
        let now = 1000 * DAY;
        let say = |s: u64| ago(now - s * SECOND, now);
        assert_eq!([say(5), say(45 * 60), say(10 * 3600 + 5), say(5 * 86_400 + 9)].map(Option::unwrap), ["Just now", "45 min ago", "10 h ago", "5 d ago"]);
        assert_eq!((say(8 * 86_400), ago(now + DAY, now)), (None, None));
    }

    #[test]
    fn days_fall_into_their_parts() {
        // Wednesday, 23 December 2026.
        let a = Ages::at(SYSTEMTIME { wYear: 2026, wMonth: 12, wDay: 23, wDayOfWeek: 3, wHour: 14, ..Default::default() });
        let noon = a.0[0] + DAY / 2;
        assert_eq!([0, 1, 2, 3, 9, 10, 30, 100, 400].map(|d| NAMES[a.of(noon - d * DAY)]), ["Today", "Yesterday", "Earlier this week", "Last week", "Last week", "This month", "Last month", "This year", "Older"]);
        assert_eq!(a.of(noon + 3 * DAY), 0);
        // The first of a month: last week is older than the month.
        let b = Ages::at(SYSTEMTIME { wYear: 2026, wMonth: 12, wDay: 1, wDayOfWeek: 2, ..Default::default() });
        assert!(b.0.is_sorted_by(|x, y| x >= y));
    }
}

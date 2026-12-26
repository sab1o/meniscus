//! May a card pop up, and is that window Windows' own pop-up? Nothing here asks Windows.

/// What Windows says the user is doing, by the numbers of `QUERY_USER_NOTIFICATION_STATE`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UserState {
    Away,
    Busy,
    FullScreenGame,
    Presenting,
    Free,
    QuietTime,
    StoreApp,
    Unknown,
}

impl From<i32> for UserState {
    fn from(n: i32) -> Self {
        match n {
            1 => Self::Away,
            2 => Self::Busy,
            3 => Self::FullScreenGame,
            4 => Self::Presenting,
            5 => Self::Free,
            6 => Self::QuietTime,
            7 => Self::StoreApp,
            _ => Self::Unknown,
        }
    }
}

/// The switches in Windows' settings for one app.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Settings {
    /// Notifications of all apps.
    pub all: bool,
    pub do_not_disturb: bool,
    pub app: bool,
    pub app_banners: bool,
    /// The app may be heard while others are not.
    pub breaks_through: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self { all: true, do_not_disturb: false, app: true, app_banners: true, breaks_through: false }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Banner {
    Show,
    /// It goes to the list only.
    ListOnly,
}

pub fn banner(state: UserState, s: Settings) -> Banner {
    use UserState::*;
    let allowed = s.all && s.app && s.app_banners;
    let looks = !matches!(state, Away | Busy | FullScreenGame | Presenting);
    let quiet = s.do_not_disturb || state == QuietTime;
    if allowed && looks && (!quiet || s.breaks_through) { Banner::Show } else { Banner::ListOnly }
}

/// Whether a window of Windows' shell is its pop-up for a notification: about 364 wide, at most 450 high, in
/// the lower right corner. The other panels there are taller. Rectangles are left, top, right, bottom in
/// pixels; `work` is the screen without the taskbar, `scale` the pixels per DIP.
pub fn is_toast_popup(rect: (i32, i32, i32, i32), work: (i32, i32, i32, i32), scale: f32) -> bool {
    let dips = |from: i32, to: i32| (to as f32 - from as f32) / scale;
    let (left, top, right, bottom) = rect;
    (250.0..=480.0).contains(&dips(left, right)) && (40.0..=450.0).contains(&dips(top, bottom)) && dips(right, work.2) <= 64.0 && dips(bottom, work.3) <= 64.0
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shows(state: i32, change: impl Fn(&mut Settings)) -> bool {
        let mut s = Settings::default();
        change(&mut s);
        banner(state.into(), s) == Banner::Show
    }

    #[test]
    fn the_user_is_left_alone_when_busy() {
        for n in [5, 7, 0, 99] {
            assert!(shows(n, |_| ()), "{n}");
        }
        for n in [1, 2, 3, 4, 6] {
            assert!(!shows(n, |_| ()), "{n}");
        }
        assert_eq!([0, 99].map(UserState::from), [UserState::Unknown; 2]);
    }

    #[test]
    fn some_apps_break_through_quiet_but_nothing_else() {
        assert!(!shows(5, |s| s.do_not_disturb = true));
        assert!(shows(5, |s| (s.do_not_disturb, s.breaks_through) = (true, true)));
        assert!(shows(6, |s| s.breaks_through = true));
        assert!(!shows(2, |s| s.breaks_through = true));
        assert!(!shows(5, |s| (s.app, s.breaks_through) = (false, true)));
    }

    #[test]
    fn every_switch_counts() {
        assert!(!shows(5, |s| s.all = false));
        assert!(!shows(5, |s| s.app = false));
        assert!(!shows(5, |s| s.app_banners = false));
    }

    #[test]
    fn the_pop_up_is_known_by_size_and_place() {
        let work = (0, 0, 1920, 1032);
        assert!(is_toast_popup((1540, 870, 1904, 1016), work, 1.0));
        assert!(!is_toast_popup((1556, 12, 1908, 1020), work, 1.0));
        assert!(!is_toast_popup((16, 870, 380, 1016), work, 1.0));
        let (large, work) = ((3080, 1740, 3808, 2032), (0, 0, 3840, 2064));
        assert!(is_toast_popup(large, work, 2.0));
        assert!(!is_toast_popup(large, work, 1.0));
    }
}

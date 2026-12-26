//! What Windows' settings say about notifications, read anew each time.

use crate::model::{Settings, UserState};
use windows::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW};
use windows::Win32::UI::Shell::SHQueryUserNotificationState;
use windows_core::HSTRING;

const ROOT: &str = r"Software\Microsoft\Windows\CurrentVersion";

/// A number in the user's registry; None if it is missing or something else.
fn number(key: &str, value: &str) -> Option<u32> {
    let (key, value) = (HSTRING::from(format!(r"{ROOT}\{key}")), HSTRING::from(value));
    let (mut n, mut size) = (0u32, size_of::<u32>() as u32);
    // SAFETY: the buffer is as large as is said, and only a DWORD is taken.
    let done = unsafe { RegGetValueW(HKEY_CURRENT_USER, &key, &value, RRF_RT_REG_DWORD, None, Some((&raw mut n).cast()), Some(&mut size)) };
    done.is_ok().then_some(n)
}

pub fn settings(aumid: &str) -> Settings {
    let app = format!(r"Notifications\Settings\{aumid}");
    let zero = |key: &str, value: &str| number(key, value) == Some(0);
    Settings {
        all: !zero("PushNotifications", "ToastEnabled"),
        do_not_disturb: zero(r"Notifications\Settings", "NOC_GLOBAL_SETTING_TOASTS_ENABLED"),
        app: !zero(&app, "Enabled"),
        app_banners: !zero(&app, "ShowBanner"),
        breaks_through: number(&app, "AllowUrgentNotifications") == Some(1),
    }
}

pub fn user_state() -> UserState {
    // SAFETY: a query without arguments.
    unsafe { SHQueryUserNotificationState() }.map_or(UserState::Unknown, |s| s.0.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_app_nobody_knows_has_the_defaults() {
        let s = settings("Meniscus.Test!No such {app} 1.0");
        assert_eq!((s.app, s.app_banners, s.breaks_through), (true, true, false));
        assert_eq!(number(r"Notifications\No such key", "x"), None);
        user_state();
    }
}

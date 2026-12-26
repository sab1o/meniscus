//! Tells an app that its notification was clicked, as Windows does: with the words it wrote into it.

use super::store::{To, Way};
use windows::Win32::Storage::EnhancedStorage::PKEY_AppUserModel_ToastActivatorCLSID;
use windows::Win32::System::Com::*;
use windows::Win32::System::Registry::HKEY_CURRENT_USER;
use windows::Win32::UI::Notifications::INotificationActivationCallback;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows_core::{GUID, HSTRING, PCWSTR, w};

/// The part of the app that waits for clicks, where it has one.
fn waits(app: &str) -> Option<GUID> {
    let named = crate::files::beyond::text(HKEY_CURRENT_USER, &format!(r"Software\Classes\AppUserModelId\{app}"), "CustomActivator");
    if let Some(id) = named.and_then(|s| GUID::try_from(s.trim_matches(['{', '}'])).ok()) {
        return Some(id);
    }
    // SAFETY: shell calls with owned strings; COM is set up by the caller.
    unsafe {
        let item: IShellItem2 = SHCreateItemFromParsingName(&HSTRING::from(format!(r"shell:AppsFolder\{app}")), None).ok()?;
        item.GetCLSID(&PKEY_AppUserModel_ToastActivatorCLSID).ok().filter(|g| *g != GUID::zeroed())
    }
}

/// An address like `https:` or `ms-settings:`, never a file or a program.
fn address(s: &str) -> bool {
    let Some((kind, _)) = s.split_once(':') else { return false };
    kind.len() > 1 && !kind.eq_ignore_ascii_case("file") && kind.starts_with(|c: char| c.is_ascii_alphabetic()) && kind.chars().all(|c| c.is_ascii_alphanumeric() || "+-.".contains(c))
}

/// Needs COM on this thread. The app may come to the front: the click was on a window of ours.
pub fn go(app: &str, way: &Way) {
    // SAFETY: shell and COM calls with owned strings.
    unsafe {
        let _ = AllowSetForegroundWindow(ASFW_ANY);
        match way.to {
            To::Nobody => return,
            To::Address if address(&way.says) => {
                ShellExecuteW(None, w!("open"), &HSTRING::from(&way.says), PCWSTR::null(), PCWSTR::null(), SW_SHOWNORMAL);
                return;
            }
            To::Address => {}
            To::App => {
                let told = waits(app).is_some_and(|id| {
                    CoCreateInstance::<_, INotificationActivationCallback>(&id, None, CLSCTX_LOCAL_SERVER)
                        .and_then(|cb| {
                            let _ = CoAllowSetForegroundWindow(&cb, None);
                            cb.Activate(&HSTRING::from(app), &HSTRING::from(&way.says), &[])
                        })
                        .is_ok()
                });
                if told {
                    return;
                }
                if app.contains('!') {
                    let started = CoCreateInstance::<_, IApplicationActivationManager>(&ApplicationActivationManager, None, CLSCTX_LOCAL_SERVER)
                        .and_then(|m| m.ActivateApplication(&HSTRING::from(app), &HSTRING::from(&way.says), AO_NOERRORUI));
                    if started.is_ok() {
                        return;
                    }
                }
            }
        }
        crate::open::start(&crate::open::Start::Id(app.to_string()));
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn only_addresses() {
        assert!(super::address("https://example.com") && super::address("ms-settings:display") && super::address("spotify:track:1"));
        assert!(!super::address(r"C:\Windows\notepad.exe") && !super::address("file:///C:/a.exe") && !super::address(r"\\pc\a.exe") && !super::address("calc"));
    }
}

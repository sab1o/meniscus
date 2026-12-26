//! The picture of an app that told something, found by the name Windows knows it by.

use shelldata::Image;
use shelldata::icons::icon_for_path;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use windows::Win32::Storage::EnhancedStorage::PKEY_AppUserModel_ID;
use windows::Win32::System::Registry::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE};
use windows::Win32::UI::Shell::PropertiesSystem::{GPS_DEFAULT, IPropertyStore, SHGetPropertyStoreFromParsingName};
use windows_core::HSTRING;

const SIZE: i32 = 64;
const SETTINGS: &str = r"shell:AppsFolder\windows.immersivecontrolpanel_cw5n1h2txyewy!microsoft.windows.immersivecontrolpanel";
const SECURITY: &str = r"shell:AppsFolder\Microsoft.SecHealthUI_8wekyb3d8bbwe!SecHealthUI";

/// Of each app once, whoever asks.
static FOUND: Mutex<Option<HashMap<String, Option<Image>>>> = Mutex::new(None);

/// Needs COM on this thread.
pub fn of(app: &str) -> Option<Image> {
    if app.is_empty() {
        return None;
    }
    if let Some(known) = FOUND.lock().ok()?.get_or_insert_default().get(app) {
        return known.clone();
    }
    let found = listed(app).or_else(|| registered(app)).or_else(|| shortcut(app)).or_else(|| program(app)).or_else(|| windows_own(app));
    if let Ok(mut guard) = FOUND.lock() {
        let map = guard.get_or_insert_default();
        if map.len() >= 256 && !map.contains_key(app) {
            map.clear();
        }
        map.insert(app.into(), found.clone());
    }
    found
}

/// An app of the list of all apps: packaged ones, and those with a shortcut Windows has noted.
fn listed(app: &str) -> Option<Image> {
    icon_for_path(&format!(r"shell:AppsFolder\{app}"), SIZE)
}

/// What an app wrote down about itself to be allowed to tell anything.
fn registered(app: &str) -> Option<Image> {
    let key = format!(r"Software\Classes\AppUserModelId\{app}");
    let file = [HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE].into_iter().find_map(|root| crate::files::beyond::text(root, &key, "IconUri"))?;
    let file = file.trim_start_matches("file:///").replace('/', r"\");
    let picture = Path::new(&file).extension().is_some_and(|e| ["png", "jpg", "jpeg", "bmp", "gif"].iter().any(|k| e.eq_ignore_ascii_case(k)));
    if picture { crate::viewer::small(&file, SIZE as u32) } else { Path::new(&file).is_file().then(|| icon_for_path(&file, SIZE)).flatten() }
}

/// The start menu's shortcut that carries the name.
fn shortcut(app: &str) -> Option<Image> {
    fn find(dir: PathBuf, app: &str, deep: u8) -> Option<String> {
        for entry in std::fs::read_dir(dir).ok()?.flatten() {
            let path = entry.path();
            if path.is_dir() {
                if let Some(found) = (deep > 0).then(|| find(path, app, deep - 1)).flatten() {
                    return Some(found);
                }
            } else if path.extension().is_some_and(|e| e.eq_ignore_ascii_case("lnk")) && carries(&path, app) {
                return Some(path.to_string_lossy().into_owned());
            }
        }
        None
    }
    let found = ["APPDATA", "ProgramData"].into_iter().find_map(|v| find(PathBuf::from(std::env::var_os(v)?).join(r"Microsoft\Windows\Start Menu\Programs"), app, 3))?;
    icon_for_path(&found, SIZE)
}

fn carries(link: &Path, app: &str) -> bool {
    // SAFETY: shell calls with owned strings; the caller has set up COM.
    unsafe {
        SHGetPropertyStoreFromParsingName::<_, _, IPropertyStore>(&HSTRING::from(link), None, GPS_DEFAULT)
            .and_then(|s| s.GetValue(&PKEY_AppUserModel_ID))
            .is_ok_and(|v| v.to_string().eq_ignore_ascii_case(app))
    }
}

/// Some go by the path of their program.
fn program(app: &str) -> Option<Image> {
    Path::new(app).is_file().then(|| icon_for_path(app, SIZE)).flatten()
}

/// Parts of Windows that have no face of their own.
fn windows_own(app: &str) -> Option<Image> {
    let app = app.to_ascii_lowercase();
    if ["securityandmaintenance", "defender", "sechealth", "windows security"].iter().any(|k| app.contains(k)) {
        return icon_for_path(SECURITY, SIZE);
    }
    app.starts_with("windows.").then(|| icon_for_path(SETTINGS, SIZE)).flatten()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Which apps have something to tell now, and where each one's picture is found. Names of apps only:
    /// nothing of what they said.
    #[test]
    #[ignore = "reads which apps told something on this PC"]
    fn who_told_has_a_face() {
        use windows::UI::Notifications::Management::UserNotificationListener as Listener;
        use windows::UI::Notifications::NotificationKinds;
        // SAFETY: COM of this thread.
        let _ = unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED) };
        let all = Listener::Current().unwrap().GetNotificationsAsync(NotificationKinds::Toast).unwrap().join().unwrap();
        let mut apps: Vec<String> = all.into_iter().filter_map(|n| Some(n.AppInfo().ok()?.AppUserModelId().ok()?.to_string())).collect();
        apps.sort();
        apps.dedup();
        // And those of the three that were seen without one, told now or not.
        apps.extend(["Windows.Defender", "Windows.SystemToast.SecurityAndMaintenance"].map(String::from));
        for a in apps {
            let by = [listed(&a).is_some(), registered(&a).is_some(), shortcut(&a).is_some(), program(&a).is_some(), windows_own(&a).is_some()];
            println!("{a}: listed, registered, shortcut, program, Windows' own = {by:?}");
        }
    }
}

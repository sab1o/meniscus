//! What lies beyond this PC's own drives: folders kept in a cloud, other computers, and Linux.

use super::folder::Row;
use super::sizes;
use windows::Win32::System::Com::*;
use windows::Win32::System::Registry::*;
use windows::Win32::System::SystemServices::SFGAO_FOLDER;
use windows::Win32::UI::Shell::*;
use windows_core::{HSTRING, PWSTR};

/// The page of the other computers.
pub const NET: &str = "net:";

/// The names of the keys in one, and a text in one.
fn keys(root: HKEY, path: &str) -> Vec<String> {
    let mut out = Vec::new();
    // SAFETY: a key of ours, closed at the end, and buffers with their sizes.
    unsafe {
        let mut key = HKEY::default();
        if RegOpenKeyExW(root, &HSTRING::from(path), None, KEY_READ, &mut key).is_err() {
            return out;
        }
        for i in 0.. {
            let (mut name, mut len) = ([0u16; 256], 256u32);
            if RegEnumKeyExW(key, i, Some(PWSTR(name.as_mut_ptr())), &mut len, None, None, None, None).is_err() {
                break;
            }
            out.push(String::from_utf16_lossy(&name[..len as usize]));
        }
        let _ = RegCloseKey(key);
    }
    out
}

pub fn text(root: HKEY, path: &str, name: &str) -> Option<String> {
    let (mut b, mut len) = ([0u16; 520], 1040u32);
    // SAFETY: a buffer with its size.
    let r = unsafe { RegGetValueW(root, &HSTRING::from(path), &HSTRING::from(name), RRF_RT_REG_SZ, None, Some(b.as_mut_ptr().cast()), Some(&mut len)) };
    r.is_ok().then(|| String::from_utf16_lossy(&b[..(len as usize / 2).saturating_sub(1)])).filter(|s| !s.is_empty())
}

fn name(path: &str) -> String {
    super::page::title(path)
}

/// The folders OneDrive, Dropbox, iCloud and others keep in step, as they told Windows.
pub fn clouds() -> Vec<(String, String)> {
    const ROOT: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion\Explorer\SyncRootManager";
    let mut out: Vec<String> = ["OneDriveConsumer", "OneDriveCommercial", "OneDrive"].iter().filter_map(|v| std::env::var(v).ok()).collect();
    if let Some(me) = crate::person::me() {
        for k in keys(HKEY_LOCAL_MACHINE, ROOT).iter().filter(|k| k.contains(&me)) {
            out.extend(text(HKEY_LOCAL_MACHINE, &format!(r"{ROOT}\{k}\UserSyncRoots"), &me));
        }
    }
    let mut seen = std::collections::HashSet::new();
    out.retain(|p| seen.insert(p.to_lowercase()) && std::path::Path::new(p).is_dir());
    out.into_iter().map(|p| (name(&p), p)).collect()
}

/// The Linux systems installed here. Asking for one does not start it, opening it does.
pub fn linux() -> Vec<(String, String)> {
    const ROOT: &str = r"Software\Microsoft\Windows\CurrentVersion\Lxss";
    let all = keys(HKEY_CURRENT_USER, ROOT).into_iter().filter_map(|k| text(HKEY_CURRENT_USER, &format!(r"{ROOT}\{k}"), "DistributionName"));
    // Windows 10 knows them under the older name only.
    let build = text(HKEY_LOCAL_MACHINE, r"SOFTWARE\Microsoft\Windows NT\CurrentVersion", "CurrentBuildNumber");
    let at = if build.and_then(|b| b.parse::<u32>().ok()).is_some_and(|b| b < 22000) { "wsl$" } else { "wsl.localhost" };
    all.filter(|n| !n.starts_with("docker-desktop")).map(|n| (n.clone(), format!(r"\\{at}\{n}"))).collect()
}

/// Whether this is a place that only the shell can list: all computers, or one of them.
pub fn is(path: &str) -> bool {
    path == NET || path.strip_prefix(r"\\").is_some_and(|p| !p.starts_with(['?', '.']) && !p.trim_end_matches('\\').contains('\\'))
}

/// What is in such a place.
pub fn list(path: &str) -> Result<Vec<Row>, String> {
    // SAFETY: shell objects of this thread's apartment, let go before it ends.
    unsafe {
        let com = CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE).is_ok();
        let all = (|| -> windows_core::Result<Vec<Row>> {
            let place: IShellItem = if path == NET { SHGetKnownFolderItem(&FOLDERID_NetworkFolder, KF_FLAG_DEFAULT, None)? } else { SHCreateItemFromParsingName(&HSTRING::from(path), None)? };
            let each: IEnumShellItems = place.BindToHandler(None, &BHID_EnumItems)?;
            let said = |i: &IShellItem, how| -> windows_core::Result<String> {
                let s = i.GetDisplayName(how)?;
                let t = s.to_string().unwrap_or_default();
                CoTaskMemFree(Some(s.0.cast()));
                Ok(t)
            };
            let mut out = Vec::new();
            loop {
                let mut one = [None];
                if each.Next(&mut one, None).is_err() {
                    break;
                }
                let [Some(i)] = one else { break };
                let (Ok(name), Ok(path)) = (said(&i, SIGDN_NORMALDISPLAY), said(&i, SIGDN_DESKTOPABSOLUTEPARSING)) else { continue };
                // Printers and routers are no places for files.
                if path.starts_with(r"\\") && i.GetAttributes(SFGAO_FOLDER).is_ok_and(|a| a.contains(SFGAO_FOLDER)) {
                    out.push(Row { name, path, dir: true, size: sizes::NONE, date: 0, ext: String::new() });
                }
            }
            Ok(out)
        })();
        if com {
            CoUninitialize();
        }
        all.map_err(|_| "Could not reach this computer. Check your network and try again.".into())
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn only_computers_are_asked_of_the_shell() {
        assert!(super::is(r"\\server") && super::is(r"\\server\") && super::is("net:"));
        assert!(!super::is(r"\\server\share") && !super::is(r"C:\a") && !super::is(r"\\?\C:"));
    }
}

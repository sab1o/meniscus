//! The apps of this PC, as Windows lists them, and what starts them. COM must be up on the calling thread.

use crate::{model, sources};
use shelldata::{Image, icons, items, log};
use std::path::Path;
use windows::Win32::Storage::EnhancedStorage::PKEY_AppUserModel_ID;
use windows::Win32::System::Com::{CLSCTX_LOCAL_SERVER, CoCreateInstance};
use windows::Win32::UI::Shell::*;
use windows_core::{HSTRING, Interface, PCWSTR, Result, w};

pub struct App {
    pub name: String,
    /// What Windows starts it by. Kept in users' files, so it stays letter for letter.
    pub aumid: String,
    pub icon: Option<Image>,
}

/// Every app, by name. None where Windows' list cannot be read to its end. Takes up to seconds, and much memory
/// that stays: meant for a process of its own.
pub fn load(icon_px: i32) -> Option<Vec<App>> {
    // SAFETY: the name is a constant.
    let folder: IShellItem = match unsafe { SHCreateItemFromParsingName(w!("shell:AppsFolder"), None) } {
        Ok(folder) => folder,
        Err(e) => {
            log::line(&format!("no list of apps: {e}"));
            return None;
        }
    };
    // SAFETY: an object of our own.
    let list: IEnumShellItems = unsafe { folder.BindToHandler(None, &BHID_EnumItems) }.ok()?;
    let mut all = Vec::new();
    loop {
        let (mut next, mut n) = ([None], 0);
        // SAFETY: the results are locals.
        unsafe { list.Next(&mut next, Some(&mut n)) }.ok()?;
        let [Some(item)] = next else { break };
        all.extend(app(&item, icon_px));
    }
    all.sort_by_cached_key(|a| model::sort_key(&a.name));
    Some(all)
}

fn app(item: &IShellItem, icon_px: i32) -> Option<App> {
    // SAFETY: the texts are ours.
    let called = |form| unsafe { items::taken(item.GetDisplayName(form).ok()?) };
    let more = item.cast::<IShellItem2>().ok();
    // Windows lists what was uninstalled for a while yet.
    if more.as_ref().and_then(items::link_target).is_some_and(|t| uninstalled(&t)) {
        return None;
    }
    // SAFETY: as above.
    let id = more.and_then(|m| unsafe { items::taken(m.GetString(&PKEY_AppUserModel_ID).ok()?) });
    Some(App { name: called(SIGDN_NORMALDISPLAY)?, aumid: id.or_else(|| called(SIGDN_PARENTRELATIVEPARSING))?, icon: icons::plain(item, icon_px) })
}

fn uninstalled(target: &str) -> bool {
    // Windows Installer only keeps icons there: the app may be fine without.
    !target.to_lowercase().contains(r"\windows\installer\") && gone(target)
}

/// Whether a path names something that was deleted. What may come back, as on a stick or in the network, is not
/// gone, nor is what is no path.
pub fn gone(path: &str) -> bool {
    let drive = path.get(..3).filter(|d| d.as_bytes()[0].is_ascii_alphabetic() && d.ends_with(r":\"));
    drive.is_some_and(|d| matches!(Path::new(path).try_exists(), Ok(false)) && Path::new(d).exists())
}

/// Starts an app of the list. Gives its process, or 0.
pub fn launch(aumid: &str) -> std::result::Result<u32, String> {
    let id = HSTRING::from(aumid);
    if aumid.contains('!') {
        // Out of a package. This way works without Explorer too.
        // SAFETY: the id outlives the calls.
        let started = unsafe {
            CoCreateInstance(&ApplicationActivationManager, None, CLSCTX_LOCAL_SERVER)
                .and_then(|m: IApplicationActivationManager| m.ActivateApplication(&id, PCWSTR::null(), AO_NONE))
        };
        return started.map_err(|e| format!("starting the app {aumid}: {e}"));
    }
    let list = Ids::of(&HSTRING::from(format!(r"shell:AppsFolder\{aumid}"))).map_err(|e| format!("looking for the app {aumid}: {e}"))?;
    let what = SHELLEXECUTEINFOW { fMask: SEE_MASK_INVOKEIDLIST, lpIDList: list.0.cast(), ..Default::default() };
    // SAFETY: the list outlives the call.
    unsafe { sources::execute(what) }.map_err(|e| format!("starting {aumid}: {e}"))
}

/// An item as the shell names it among its own.
struct Ids(*mut Common::ITEMIDLIST);

impl Ids {
    fn of(name: &HSTRING) -> Result<Self> {
        let mut list = std::ptr::null_mut();
        // SAFETY: the name outlives the call; the list is ours to free.
        unsafe { SHParseDisplayName(name, None, &mut list, 0, None) }?;
        Ok(Self(list))
    }
}

impl Drop for Ids {
    fn drop(&mut self) {
        // SAFETY: made in `of`.
        unsafe { ILFree(Some(self.0)) };
    }
}

/// Opens a file, a folder, a shortcut or anything else the shell has a name for. Gives its process, or 0.
pub fn open_path(path: &str) -> std::result::Result<u32, String> {
    let file = HSTRING::from(path);
    let what = SHELLEXECUTEINFOW { lpFile: PCWSTR(file.as_ptr()), ..Default::default() };
    // SAFETY: the name outlives the call.
    unsafe { sources::execute(what) }.map_err(|e| format!("opening {path}: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx};

    fn com() {
        // SAFETY: COM for the thread of this test, which ends with it.
        let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
    }

    #[test]
    fn only_what_was_deleted_is_gone() {
        assert!(gone(r"C:\no such\thing.exe"));
        for there in [r"C:\Windows", r"Q:\x.exe", r"\\server\x.exe", r"shell:appsfolder\x", "meniscus:files", "", "é:\\", "C:"] {
            assert!(!gone(there), "{there}");
        }
        assert!(uninstalled(r"c:\no such\thing.exe") && !uninstalled(r"C:\Windows\Installer\{1}\icon.exe"));
    }

    #[test]
    fn what_is_not_there_does_not_start() {
        com();
        assert!(open_path(r"C:\no such\thing.exe").is_err());
        assert!(launch("no such app").is_err());
        assert!(launch("no.such_app!App").is_err());
    }

    #[test]
    #[ignore = "reads all apps of this PC"]
    fn there_are_apps() {
        com();
        let all = load(16).unwrap();
        println!("{} apps, {} with an icon", all.len(), all.iter().filter(|a| a.icon.is_some()).count());
        assert!(!all.is_empty() && all.is_sorted_by_key(|a| model::sort_key(&a.name)));
    }
}

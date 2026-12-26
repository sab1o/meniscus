//! Where Windows shows it: an entry in the Start menu, and one in its list of installed apps, with how to remove it.

use std::path::{Path, PathBuf};
use windows::Win32::Foundation::ERROR_SUCCESS;
use windows::Win32::System::Com::*;
use windows::Win32::System::Registry::*;
use windows::Win32::UI::Shell::*;
use windows_core::{GUID, HSTRING, Interface, Result, w};

const LIST: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall\Meniscus";

/// A folder Windows knows, wherever the user put it.
pub fn known(id: &GUID) -> Option<PathBuf> {
    // SAFETY: a plain query; its string is given back.
    unsafe {
        let p = SHGetKnownFolderPath(id, KF_FLAG_DEFAULT, None).ok()?;
        let s = p.to_string().ok();
        CoTaskMemFree(Some(p.0.cast()));
        s.map(PathBuf::from)
    }
}

pub fn in_start_menu() -> Option<PathBuf> {
    known(&FOLDERID_Programs).map(|p| p.join("Meniscus.lnk"))
}

/// Where Meniscus puts itself when Windows refuses it a task at sign-in.
pub fn at_startup() -> Option<PathBuf> {
    known(&FOLDERID_Startup).map(|p| p.join("Meniscus.lnk"))
}

/// To start it again after it was ended.
pub fn shortcut(at: &Path, exe: &Path) -> Result<()> {
    // SAFETY: COM objects of this thread, which enters an apartment for them.
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
        link.SetPath(&HSTRING::from(exe))?;
        link.SetArguments(w!("--stay"))?;
        link.SetDescription(w!("Meniscus desktop"))?;
        if let Some(dir) = exe.parent() {
            link.SetWorkingDirectory(&HSTRING::from(dir))?;
        }
        link.cast::<IPersistFile>()?.Save(&HSTRING::from(at), true)
    }
}

/// What Windows is told, as words and as numbers.
pub fn entry(to: &Path, setup: &Path, bytes: u64) -> (Vec<(&'static str, String)>, Vec<(&'static str, u32)>) {
    let setup = setup.display();
    let words = vec![
        ("DisplayName", "Meniscus".to_string()),
        ("DisplayVersion", env!("CARGO_PKG_VERSION").into()),
        ("DisplayIcon", to.join("Meniscus.exe").display().to_string()),
        ("Publisher", "Meniscus".into()),
        ("InstallLocation", to.display().to_string()),
        ("UninstallString", format!("\"{setup}\" --remove")),
        ("QuietUninstallString", format!("\"{setup}\" --remove --quiet")),
    ];
    (words, vec![("EstimatedSize", (bytes / 1024) as u32), ("NoModify", 1), ("NoRepair", 1)])
}

/// Into the list. What Windows does not take is left out: nothing else depends on it.
pub fn list((words, numbers): &(Vec<(&str, String)>, Vec<(&str, u32)>)) {
    let key = HSTRING::from(LIST);
    // SAFETY: strings and numbers that live through the calls, with their lengths in bytes.
    unsafe {
        for (name, value) in words {
            let value: Vec<u16> = value.encode_utf16().chain([0]).collect();
            let _ = RegSetKeyValueW(HKEY_CURRENT_USER, &key, &HSTRING::from(*name), REG_SZ.0, Some(value.as_ptr().cast()), (value.len() * 2) as u32);
        }
        for (name, value) in numbers {
            let _ = RegSetKeyValueW(HKEY_CURRENT_USER, &key, &HSTRING::from(*name), REG_DWORD.0, Some((value as *const u32).cast()), 4);
        }
    }
}

pub fn unlist() -> bool {
    // SAFETY: deletes the key of our own.
    unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, &HSTRING::from(LIST)) == ERROR_SUCCESS }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_is_told_how_to_remove_it() {
        let to = Path::new(r"C:\Users\A b\Meniscus");
        let (words, numbers) = entry(to, &to.join("Meniscus-Setup.exe"), 5 << 20);
        let is = |name: &str| words.iter().find(|w| w.0 == name).unwrap().1.clone();
        assert_eq!(is("UninstallString"), r#""C:\Users\A b\Meniscus\Meniscus-Setup.exe" --remove"#);
        assert_eq!(is("QuietUninstallString"), r#""C:\Users\A b\Meniscus\Meniscus-Setup.exe" --remove --quiet"#);
        assert_eq!((is("DisplayVersion").as_str(), numbers[0]), (env!("CARGO_PKG_VERSION"), ("EstimatedSize", 5120)));
    }
}

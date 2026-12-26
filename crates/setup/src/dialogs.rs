//! Removal must work when the main program is missing. Leave any other provider alone.

use std::path::Path;
use windows::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_PATH_NOT_FOUND, ERROR_SUCCESS};
use windows::Win32::System::Registry::*;
use windows_core::{HSTRING, w};

const DIALOGS: [&str; 2] = ["{DC1C5A9C-E88A-4dde-A5A1-60F82A20AEF7}", "{C0B4E2F3-BA21-4773-8DBA-335EC946EB8B}"];

pub fn detach(library: &Path) -> Result<(), String> {
    detach_at(r"Software\Classes\CLSID", &library.to_string_lossy())
}

fn detach_at(root: &str, library: &str) -> Result<(), String> {
    for id in DIALOGS {
        let path = HSTRING::from(format!(r"{root}\{id}\InProcServer32"));
        let mut buf = vec![0u16; 32768];
        let mut len = size_of_val(buf.as_slice()) as u32;
        // SAFETY: Only a string value is requested. The size is in bytes.
        let result = unsafe { RegGetValueW(HKEY_CURRENT_USER, &path, w!(""), RRF_RT_REG_SZ, None, Some(buf.as_mut_ptr().cast()), Some(&mut len)) };
        if matches!(result, ERROR_FILE_NOT_FOUND | ERROR_PATH_NOT_FOUND) {
            continue;
        }
        if result != ERROR_SUCCESS {
            return Err(format!("Could not check the Open and Save registration ({result:?}). The library was left in place."));
        }
        let value = String::from_utf16_lossy(&buf[..(len as usize / 2).saturating_sub(1)]);
        if !value.eq_ignore_ascii_case(library) {
            continue;
        }
        // SAFETY: Remove only our two values. Keep unrelated data and child keys.
        unsafe {
            let result = RegDeleteKeyValueW(HKEY_CURRENT_USER, &path, w!(""));
            if !matches!(result, ERROR_SUCCESS | ERROR_FILE_NOT_FOUND) {
                return Err(format!("Could not disconnect the Open and Save library ({result:?})."));
            }
            let _ = RegDeleteKeyValueW(HKEY_CURRENT_USER, &path, w!("ThreadingModel"));
            let mut key = HKEY::default();
            if RegOpenKeyExW(HKEY_CURRENT_USER, &path, None, KEY_READ, &mut key) == ERROR_SUCCESS {
                let mut values = 0;
                let empty = RegQueryInfoKeyW(key, None, None, None, None, None, None, Some(&mut values), None, None, None, None) == ERROR_SUCCESS && values == 0;
                let _ = RegCloseKey(key);
                if empty {
                    let _ = RegDeleteKeyW(HKEY_CURRENT_USER, &path);
                }
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Scratch(String);
    impl Drop for Scratch {
        fn drop(&mut self) {
            // SAFETY: Test-only random key, never a live file dialog registration.
            unsafe { let _ = RegDeleteTreeW(HKEY_CURRENT_USER, &HSTRING::from(&self.0)); }
        }
    }

    #[test]
    fn missing_application_can_release_its_dialogs_without_touching_another_provider() {
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
        let root = Scratch(format!(r"Software\MeniscusDialogTest-{}-{now}", std::process::id()));
        let [open, save] = DIALOGS.map(|id| HSTRING::from(format!(r"{}\{id}\InProcServer32", root.0)));
        let ours = r"C:\Here\meniscus_dialog.dll";
        let other = r"C:\Other\meniscus_dialog.dll";
        let set = |key: &HSTRING, name: &str, val: &str| {
            let bytes: Vec<u16> = val.encode_utf16().chain([0]).collect();
            // SAFETY: Write within the test key, with the length in bytes.
            unsafe { assert_eq!(RegSetKeyValueW(HKEY_CURRENT_USER, key, &HSTRING::from(name), REG_SZ.0, Some(bytes.as_ptr().cast()), (bytes.len() * 2) as u32), ERROR_SUCCESS) };
        };
        let has = |key: &HSTRING, name: &str| {
            let mut size = 0;
            // SAFETY: Only requests the size.
            unsafe { RegGetValueW(HKEY_CURRENT_USER, key, &HSTRING::from(name), RRF_RT_REG_SZ, None, None, Some(&mut size)) == ERROR_SUCCESS }
        };
        detach_at(&root.0, ours).unwrap();
        set(&open, "", ours);
        set(&open, "ThreadingModel", "Apartment");
        set(&open, "Unrelated", "keep");
        set(&save, "", other);
        set(&save, "ThreadingModel", "Apartment");
        for _ in 0..2 {
            detach_at(&root.0, &ours.to_uppercase()).unwrap();
            assert!(!has(&open, "") && !has(&open, "ThreadingModel") && has(&open, "Unrelated"));
            assert!(has(&save, "") && has(&save, "ThreadingModel"));
        }
        set(&save, "", ours);
        detach_at(&root.0, ours).unwrap();
        assert!(!has(&save, ""));
    }
}

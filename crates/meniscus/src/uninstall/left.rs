//! What an uninstalled app leaves in this account's classes: words that open files or folders with a
//! program that is gone. One of them makes Windows say "Application not found" for every folder.

use super::{Listed, low, own_folder, split, within};
use crate::defaults::{drop_key, get, unset};
use std::path::Path;
use windows::Win32::Foundation::ERROR_SUCCESS;
use windows::Win32::System::Registry::{HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_READ, RegCloseKey, RegEnumKeyExW, RegOpenKeyExW};
use windows_core::{HSTRING, PWSTR};

/// The folders that were this app's alone.
pub fn folders(l: &Listed) -> Vec<String> {
    let parent = |p: &str| Path::new(p).parent().map(|p| low(&p.to_string_lossy()));
    let icon = l.icon.rsplit_once(',').map_or(&*l.icon, |(p, _)| p).trim_matches('"');
    let mut all: Vec<String> = [Some(low(&l.place)), split(&l.command).and_then(|(p, _)| parent(&p)), parent(icon)].into_iter().flatten().filter(|d| own_folder(d)).collect();
    all.sort();
    all.dedup();
    all
}

/// The names of the keys right below one.
fn keys(root: HKEY, path: &str) -> Vec<String> {
    let mut key = HKEY::default();
    let mut all = Vec::new();
    // SAFETY: a key opened and closed here, names read into a buffer of the length told.
    unsafe {
        if RegOpenKeyExW(root, &HSTRING::from(path), None, KEY_READ, &mut key) != ERROR_SUCCESS {
            return all;
        }
        loop {
            let mut b = [0u16; 256];
            let mut n = b.len() as u32;
            if RegEnumKeyExW(key, all.len() as u32, Some(PWSTR(b.as_mut_ptr())), &mut n, None, None, None, None) != ERROR_SUCCESS {
                break;
            }
            all.push(String::from_utf16_lossy(&b[..n as usize]));
        }
        let _ = RegCloseKey(key);
    }
    all
}

/// Takes away what names a program in one of these folders that is not there any more. Gives how many.
pub fn sweep(classes: &str, folders: &[String]) -> usize {
    let dead = |command: &str| split(command).is_some_and(|(p, _)| folders.iter().any(|d| within(&low(&p), d)) && !Path::new(&p).exists());
    let mut n = 0;
    for below in ["", r"\CLSID", r"\Applications", r"\SystemFileAssociations", r"\Directory"] {
        let base = format!("{classes}{below}");
        for class in keys(HKEY_CURRENT_USER, &base) {
            let key = format!(r"{base}\{class}");
            let shell = format!(r"{key}\shell");
            let mut took = false;
            for verb in keys(HKEY_CURRENT_USER, &shell) {
                if get(&format!(r"{shell}\{verb}\command"), "").is_some_and(|c| dead(&c)) && drop_key(&format!(r"{shell}\{verb}")) {
                    if get(&shell, "").is_some_and(|w| w.eq_ignore_ascii_case(&verb)) {
                        unset(&shell, "");
                    }
                    (took, n) = (true, n + 1);
                }
            }
            // A kind of its own that opens with nothing now. Those of Windows and of all accounts stay.
            if took && !class.starts_with('.') && keys(HKEY_CURRENT_USER, &shell).is_empty() {
                drop_key(&shell);
                let everyones = keys(HKEY_LOCAL_MACHINE, &format!(r"Software\Classes{below}")).iter().any(|c| c.eq_ignore_ascii_case(&class));
                if !everyones && below != r"\Directory" {
                    drop_key(&key);
                }
            }
        }
    }
    n
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::defaults::set;

    #[test]
    fn only_what_is_dead_goes() {
        let at = format!(r"Software\Meniscus test\{}", std::process::id());
        let dir = low(&(std::env::var("LOCALAPPDATA").unwrap() + r"\Meniscus test app that is gone"));
        let gone = format!(r#""{dir}\current\a.exe" "%1""#);
        let there = format!(r#""{}" "%1""#, std::env::current_exe().unwrap().display());
        let put = |k: &str, v: &str| assert!(set(&format!(r"{at}\{k}"), "", v));
        let folder = r"CLSID\{52205fd8-5dfb-447d-801a-d0b52f2e83e1}\shell\opennewwindow";
        put(&format!(r"{folder}\command"), &gone);
        put(r"Test.Gone\shell\open\command", &gone);
        put(r"Test.Gone\Application", "a");
        put(r"Test.Two\shell\open\command", &gone);
        put(r"Test.Two\shell\edit\command", &there);
        put(r"Test.Two\shell", "open");
        // Missing as well, but of another app.
        put(r"Test.Other\shell\open\command", r#""C:\Nowhere at all\b.exe" "%1""#);
        put(r"Directory\Background\shell\here\command", &gone);
        put(r"Directory\shell\mine\command", &there);
        let had = |k: &str| get(&format!(r"{at}\{k}"), "").is_some();
        let n = sweep(&at, &[dir.clone()]);
        let left = [format!(r"{folder}\command"), r"Test.Gone\Application".into(), r"Test.Two\shell\open\command".into(), r"Test.Two\shell".into(), r"Directory\Background\shell\here\command".into()].map(|k| had(&k));
        let kept = [r"Test.Two\shell\edit\command", r"Test.Other\shell\open\command", r"Directory\shell\mine\command"].map(had);
        let again = sweep(&at, &[dir]);
        drop_key(&at);
        crate::defaults::drop_empty(r"Software\Meniscus test");
        assert_eq!((n, again, left, kept), (4, 0, [false; 5], [true; 3]));
    }
}

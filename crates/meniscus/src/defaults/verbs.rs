//! The commands behind the words `open` and `explore` of a folder or drive. Windows takes a kind's own word
//! for a double click, but many programs name one of these, and what an app shows in its folder may be
//! opened by one too. Such a word is a key with values of any kind and keys below it: what stood there is
//! kept whole, and comes back whole.

use super::{drop_key, get};
#[cfg(test)]
use super::set;
use windows::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_SUCCESS};
use windows::Win32::System::Registry::*;
use windows_core::HSTRING;

pub const VERBS: [&str; 2] = ["open", "explore"];

/// One word of one kind of folder.
pub struct Verb<'a> {
    /// Where this account's classes are, and where what stood there is kept.
    pub classes: &'a str,
    pub kept: &'a str,
    pub class: &'a str,
    pub verb: &'a str,
}

impl Verb<'_> {
    fn key(&self) -> String {
        format!(r"{}\{}\shell\{}", self.classes, self.class, self.verb)
    }

    /// Its value is the command written, and `Before` below it what stood there.
    fn kept(&self) -> String {
        format!(r"{}\{}\{}", self.kept, self.class, self.verb)
    }

    fn command(&self) -> Option<String> {
        get(&format!(r"{}\command", self.key()), "")
    }

    /// It was taken over once, whoever has it now.
    pub fn known(&self) -> bool {
        get(&self.kept(), "").is_some()
    }

    /// Another program took it since.
    pub fn lost(&self) -> bool {
        self.known() && self.command() != get(&self.kept(), "")
    }

    #[cfg(test)]
    pub fn take(&self, command: &str) {
        let (key, kept, now) = (self.key(), self.kept(), self.command());
        let ours = now.as_deref() == Some(command) || self.known() && !self.lost();
        if !ours {
            drop_key(&kept);
            // What cannot be kept is not touched.
            if !copy(&key, &format!(r"{kept}\Before")) {
                return;
            }
            drop_key(&key);
        }
        set(&kept, "", command);
        set(&format!(r"{key}\command"), "", command);
        // Without it one that is there for all accounts would go before the command.
        set(&format!(r"{key}\command"), "DelegateExecute", "");
        if self.verb == "explore" {
            // For programs only, as Windows' own: menus show no second Open.
            set(&key, "ProgrammaticAccessOnly", "");
        }
    }

    /// As it was before, unless another program took it since: it keeps it.
    pub fn give_back(&self) {
        if !self.known() {
            return;
        }
        if !self.lost() {
            drop_key(&self.key());
            copy(&format!(r"{}\Before", self.kept()), &self.key());
        }
        drop_key(&self.kept());
    }
}

/// Copies a key of this account with all in it. Also true when there is none.
fn copy(from: &str, to: &str) -> bool {
    let (mut a, mut b) = (HKEY::default(), HKEY::default());
    // SAFETY: keys opened and closed here.
    unsafe {
        match RegOpenKeyExW(HKEY_CURRENT_USER, &HSTRING::from(from), None, KEY_READ, &mut a) {
            ERROR_SUCCESS => {}
            why => return why == ERROR_FILE_NOT_FOUND,
        }
        let mut done = RegCreateKeyW(HKEY_CURRENT_USER, &HSTRING::from(to), &mut b) == ERROR_SUCCESS;
        if done {
            done = RegCopyTreeW(a, None, b) == ERROR_SUCCESS;
            let _ = RegCloseKey(b);
        }
        let _ = RegCloseKey(a);
        done
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows_core::PWSTR;

    const OURS: &str = "\"C:\\Meniscus\\Meniscus.exe\" --files \"%1\"";

    /// A place of its own in the registry for each test, gone after it.
    struct Room(String);

    impl Room {
        fn new(name: &str) -> Self {
            let at = format!(r"Software\Meniscus.test\{name}{}", std::process::id());
            drop_key(&at);
            Self(at)
        }
        fn paths(&self) -> (String, String) {
            (format!(r"{}\Classes", self.0), format!(r"{}\Kept", self.0))
        }
    }

    impl Drop for Room {
        fn drop(&mut self) {
            drop_key(&self.0);
            super::super::drop_empty(r"Software\Meniscus.test");
        }
    }

    /// All below a key: names, kinds and bytes. Nothing when it is not there.
    fn whole(path: &str) -> Vec<(String, u32, Vec<u8>)> {
        let (mut key, mut all) = (HKEY::default(), Vec::new());
        // SAFETY: a key opened and closed here, read into buffers of the lengths told.
        unsafe {
            if RegOpenKeyExW(HKEY_CURRENT_USER, &HSTRING::from(path), None, KEY_READ, &mut key) != ERROR_SUCCESS {
                return all;
            }
            all.push(("\\".into(), 0, Vec::new()));
            for i in 0.. {
                let (mut name, mut n, mut kind) = ([0u16; 256], 256, 0);
                let (mut data, mut len) = ([0u8; 1024], 1024);
                if RegEnumValueW(key, i, Some(PWSTR(name.as_mut_ptr())), &mut n, None, Some(&mut kind), Some(data.as_mut_ptr()), Some(&mut len)) != ERROR_SUCCESS {
                    break;
                }
                all.push((String::from_utf16_lossy(&name[..n as usize]), kind, data[..len as usize].to_vec()));
            }
            for i in 0.. {
                let (mut name, mut n) = ([0u16; 256], 256);
                if RegEnumKeyExW(key, i, Some(PWSTR(name.as_mut_ptr())), &mut n, None, None, None, None) != ERROR_SUCCESS {
                    break;
                }
                let sub = String::from_utf16_lossy(&name[..n as usize]);
                all.extend(whole(&format!(r"{path}\{sub}")).into_iter().map(|(v, k, d)| (format!(r"{sub}\{v}"), k, d)));
            }
            let _ = RegCloseKey(key);
        }
        all.sort();
        all
    }

    fn put(path: &str, name: &str, kind: REG_VALUE_TYPE, data: &[u8]) {
        // SAFETY: writes a value from a buffer of its length.
        let _ = unsafe { RegSetKeyValueW(HKEY_CURRENT_USER, &HSTRING::from(path), &HSTRING::from(name), kind.0, Some(data.as_ptr().cast()), data.len() as u32) };
    }

    #[test]
    fn where_nothing_stood_nothing_is_left() {
        let room = Room::new("none");
        let (classes, kept) = room.paths();
        for verb in VERBS {
            let v = Verb { classes: &classes, kept: &kept, class: "Directory", verb };
            v.give_back();
            assert!(!v.known() && !v.lost());
            v.take(OURS);
            v.take(OURS);
            assert_eq!(v.command().as_deref(), Some(OURS));
            assert_eq!(get(&format!(r"{}\command", v.key()), "DelegateExecute").as_deref(), Some(""));
            assert_eq!(get(&v.key(), "ProgrammaticAccessOnly").is_some(), verb == "explore");
            assert!(v.known() && !v.lost());
            v.give_back();
            assert!(whole(&v.key()).is_empty() && !v.known());
        }
    }

    #[test]
    fn what_stood_there_comes_back_whole() {
        let room = Room::new("whole");
        let (classes, kept) = room.paths();
        let v = Verb { classes: &classes, kept: &kept, class: "Directory", verb: "open" };
        let theirs: Vec<u8> = "\"%LOCALAPPDATA%\\Other\\files.exe\" \"%1\"\0".encode_utf16().flat_map(u16::to_le_bytes).collect();
        set(&v.key(), "", "Open there");
        put(&v.key(), "Flags", REG_DWORD, &[7, 0, 0, 0]);
        put(&format!(r"{}\command", v.key()), "", REG_EXPAND_SZ, &theirs);
        set(&format!(r"{}\command", v.key()), "DelegateExecute", "{11111111-2222-3333-4444-555555555555}");
        set(&format!(r"{}\ddeexec\Topic", v.key()), "", "Folders");
        let was = whole(&v.key());
        assert_eq!(was.len(), 9);
        v.take(OURS);
        // Nothing of the other is left to come between.
        assert_eq!(whole(&v.key()).len(), 4);
        // Again, and from another place on the disk: what stood there first is still what is kept.
        v.take(OURS);
        v.take(&OURS.replace("Meniscus", "Elsewhere"));
        assert_eq!(v.command(), Some(OURS.replace("Meniscus", "Elsewhere")));
        v.give_back();
        assert_eq!(whole(&v.key()), was);
        assert!(whole(&v.kept()).is_empty());
    }

    #[test]
    fn a_program_that_took_it_since_keeps_it() {
        let room = Room::new("since");
        let (classes, kept) = room.paths();
        let v = Verb { classes: &classes, kept: &kept, class: "Drive", verb: "open" };
        v.take(OURS);
        set(&format!(r"{}\command", v.key()), "", "other.exe %1");
        assert!(v.lost());
        v.give_back();
        assert_eq!(v.command().as_deref(), Some("other.exe %1"));
        assert!(!v.known());
        // Turned on again, it is what comes back.
        v.take(OURS);
        assert!(!v.lost());
        v.give_back();
        assert_eq!(v.command().as_deref(), Some("other.exe %1"));
        // One that took all of it away wanted it so.
        v.take(OURS);
        drop_key(&v.key());
        assert!(v.lost());
        v.give_back();
        assert!(whole(&v.key()).is_empty());
    }
}

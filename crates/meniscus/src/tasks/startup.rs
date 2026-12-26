//! What starts at sign-in, and Windows' own note of which of it is switched off: the values under
//! StartupApproved, which Windows' list reads and writes too.

use super::procs::describe;
use shelldata::Image;
use std::sync::Arc;
use windows::Win32::Foundation::ERROR_SUCCESS;
use windows::Win32::System::Registry::*;
use windows::Win32::System::SystemInformation::GetSystemTimeAsFileTime;
use windows_core::{HSTRING, PWSTR, w};

const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const RUN32: &str = r"Software\WOW6432Node\Microsoft\Windows\CurrentVersion\Run";
const APPROVED: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved";

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum From {
    User,
    All,
    All32,
    Folder,
    AllFolder,
}

impl From {
    /// Whom it starts for, in plain words.
    pub fn words(self) -> &'static str {
        match self {
            From::User | From::Folder => "Just for you",
            From::All | From::All32 | From::AllFolder => "For everyone on this PC",
        }
    }

    pub fn word(self) -> &'static str {
        match self {
            From::User => "user",
            From::All => "all",
            From::All32 => "all32",
            From::Folder => "folder",
            From::AllFolder => "allfolder",
        }
    }

    pub fn of(s: &str) -> Option<Self> {
        [From::User, From::All, From::All32, From::Folder, From::AllFolder].into_iter().find(|f| f.word() == s)
    }

    /// Where its switch is kept.
    fn approved(self) -> (HKEY, String) {
        let (root, key) = match self {
            From::User => (HKEY_CURRENT_USER, "Run"),
            From::All => (HKEY_LOCAL_MACHINE, "Run"),
            From::All32 => (HKEY_LOCAL_MACHINE, "Run32"),
            From::Folder => (HKEY_CURRENT_USER, "StartupFolder"),
            From::AllFolder => (HKEY_LOCAL_MACHINE, "StartupFolder"),
        };
        (root, format!(r"{APPROVED}\{key}"))
    }
}

#[derive(Clone)]
pub struct Entry {
    /// The name of its value, or of its file in the folder.
    pub value: String,
    pub name: String,
    pub from: From,
    pub on: bool,
    /// Its switch can be changed with the rights of this program.
    pub free: bool,
    pub icon: Option<Arc<Image>>,
}

/// An odd first byte says it is off. Nothing said: it is on.
pub fn is_on(bytes: Option<&[u8]>) -> bool {
    bytes.and_then(|b| b.first()).is_none_or(|b| b & 1 == 0)
}

/// What Windows' list writes: on is 2 and no time, off is 3 and when.
pub fn switched(on: bool, now: u64) -> [u8; 12] {
    let mut b = [0; 12];
    b[0] = if on { 2 } else { 3 };
    if !on {
        b[4..].copy_from_slice(&now.to_le_bytes());
    }
    b
}

/// Where a program named without its folder is, so its icon can be shown.
fn found_at(program: &str) -> String {
    if program.contains(['\\', '/']) {
        return program.to_string();
    }
    let root = std::env::var_os("SystemRoot").map(std::path::PathBuf::from).unwrap_or_default();
    let name = std::path::Path::new(program).with_extension("exe");
    [root.join("System32"), root].iter().map(|f| f.join(&name)).find(|p| p.is_file()).map_or_else(|| program.to_string(), |p| p.to_string_lossy().into_owned())
}

/// The program a command line starts, its variables filled in.
pub fn program(command: &str) -> String {
    let c = expand(command.trim());
    if let Some(rest) = c.strip_prefix('"') {
        return rest.split('"').next().unwrap_or_default().to_string();
    }
    // Unquoted paths may hold spaces: up to the first ".exe".
    let low = c.to_ascii_lowercase();
    low.find(".exe").and_then(|i| c.get(..i + 4)).map_or_else(|| c.split_whitespace().next().unwrap_or_default().to_string(), str::to_string)
}

fn expand(s: &str) -> String {
    let mut out = String::new();
    let mut parts = s.split('%');
    out.push_str(parts.next().unwrap_or_default());
    let rest: Vec<&str> = parts.collect();
    let mut i = 0;
    while i < rest.len() {
        match std::env::var(rest[i]).ok().filter(|_| i + 1 < rest.len()) {
            Some(v) => {
                out.push_str(&v);
                out.push_str(rest[i + 1]);
                i += 2;
            }
            None => {
                out.push('%');
                out.push_str(rest[i]);
                i += 1;
            }
        }
    }
    out
}

struct Key(HKEY);

impl Drop for Key {
    fn drop(&mut self) {
        // SAFETY: a key of our own.
        let _ = unsafe { RegCloseKey(self.0) };
    }
}

fn key(root: HKEY, path: &str, rights: REG_SAM_FLAGS) -> Option<Key> {
    let mut k = HKEY::default();
    // SAFETY: the key is owned by what is returned.
    let ok = unsafe { RegOpenKeyExW(root, &HSTRING::from(path), None, rights, &mut k) } == ERROR_SUCCESS;
    ok.then(|| Key(k))
}

/// Every value of a key, by name.
fn values(root: HKEY, path: &str) -> Vec<(String, Vec<u8>)> {
    let Some(k) = key(root, path, KEY_READ | KEY_WOW64_64KEY) else { return Vec::new() };
    let mut out = Vec::new();
    let (mut name, mut data) = (vec![0u16; 16384], vec![0u8; 32768]);
    for i in 0.. {
        let (mut n, mut d) = (name.len() as u32, data.len() as u32);
        // SAFETY: buffers as long as told.
        let r = unsafe { RegEnumValueW(k.0, i, Some(PWSTR(name.as_mut_ptr())), &mut n, None, None, Some(data.as_mut_ptr()), Some(&mut d)) };
        if r != ERROR_SUCCESS {
            break;
        }
        out.push((String::from_utf16_lossy(&name[..(n as usize).min(name.len())]), data[..(d as usize).min(data.len())].to_vec()));
    }
    out
}

fn text(bytes: &[u8]) -> String {
    let words: Vec<u16> = bytes.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).take_while(|c| *c != 0).collect();
    String::from_utf16_lossy(&words)
}

fn folder(from: From) -> Option<std::path::PathBuf> {
    let base = std::env::var_os(if from == From::Folder { "APPDATA" } else { "ProgramData" })?;
    Some(std::path::PathBuf::from(base).join(r"Microsoft\Windows\Start Menu\Programs\Startup"))
}

/// All of them, as they are switched now. COM must be up: their icons are read.
pub fn list() -> Vec<Entry> {
    let mut found: Vec<(From, String, String)> = Vec::new();
    for (from, root, path) in [(From::User, HKEY_CURRENT_USER, RUN), (From::All, HKEY_LOCAL_MACHINE, RUN), (From::All32, HKEY_LOCAL_MACHINE, RUN32)] {
        found.extend(values(root, path).into_iter().filter(|v| !v.0.is_empty()).map(|(name, data)| (from, name, program(&text(&data)))));
    }
    for from in [From::Folder, From::AllFolder] {
        let files = folder(from).and_then(|f| std::fs::read_dir(f).ok()).into_iter().flatten().flatten();
        for f in files {
            let name = f.file_name().to_string_lossy().into_owned();
            if !name.eq_ignore_ascii_case("desktop.ini") {
                found.push((from, name, f.path().to_string_lossy().into_owned()));
            }
        }
    }
    let mut out: Vec<Entry> = found
        .into_iter()
        .map(|(from, value, path)| {
            let (root, approved) = from.approved();
            let bytes = values(root, &approved).into_iter().find(|v| v.0.eq_ignore_ascii_case(&value)).map(|v| v.1);
            // A machine-wide one can be switched only with more rights.
            let free = root == HKEY_CURRENT_USER || key(root, &approved, KEY_SET_VALUE | KEY_WOW64_64KEY).is_some();
            let file = std::path::Path::new(&value).file_stem().map_or_else(|| value.clone(), |s| s.to_string_lossy().into_owned());
            let in_folder = matches!(from, From::Folder | From::AllFolder);
            let (described, icon) = describe(&found_at(&path), if in_folder { &file } else { &value });
            let name = if in_folder { file } else { described };
            Entry { on: is_on(bytes.as_deref()), value, name, from, free, icon }
        })
        .collect();
    out.sort_by_cached_key(|e| e.name.to_lowercase());
    out
}

/// Switches one, as Windows' list does.
pub fn switch(e: &Entry, on: bool) -> Result<(), &'static str> {
    let (root, path) = e.from.approved();
    // SAFETY: the time into a local; the key is closed by its owner; the value and its length.
    unsafe {
        let now = GetSystemTimeAsFileTime();
        let mut k = HKEY::default();
        if RegCreateKeyExW(root, &HSTRING::from(path), None, w!(""), REG_OPTION_NON_VOLATILE, KEY_SET_VALUE | KEY_WOW64_64KEY, None, &mut k, None) != ERROR_SUCCESS {
            return Err(super::procs::NEEDS_ADMIN);
        }
        let k = Key(k);
        let bytes = switched(on, u64::from(now.dwHighDateTime) << 32 | u64::from(now.dwLowDateTime));
        if RegSetValueExW(k.0, &HSTRING::from(&e.value), None, REG_BINARY, Some(&bytes)) != ERROR_SUCCESS {
            return Err(super::procs::NEEDS_ADMIN);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_bytes_are_those_of_windows_own_list() {
        assert_eq!(switched(true, 77), [2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
        assert_eq!(switched(false, 0x0102_0304_0506_0708), [3, 0, 0, 0, 8, 7, 6, 5, 4, 3, 2, 1]);
        for on in [true, false] {
            assert_eq!(is_on(Some(&switched(on, 9))), on);
        }
        assert!(is_on(None) && is_on(Some(&[])) && is_on(Some(&[6, 0])) && !is_on(Some(&[7])));
    }

    #[test]
    fn the_program_of_a_command_line() {
        assert_eq!(program(r#""C:\A B\x.exe" --tray"#), r"C:\A B\x.exe");
        assert_eq!(program(r"C:\A B\x.EXE /s"), r"C:\A B\x.EXE");
        assert_eq!(program("rundll32 foo,bar"), "rundll32");
        let windows = std::env::var("SystemRoot").unwrap();
        assert_eq!(program(r"%SystemRoot%\y.exe -a 100%"), format!(r"{windows}\y.exe"));
        assert_eq!(expand("100% sure"), "100% sure");
    }
}

//! The lines of Run: what one starts, the lines typed before, and what is offered while one is typed.

use std::path::{Path, PathBuf};
use windows::Win32::Foundation::HWND;
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree};
use windows::Win32::System::Registry::*;
use windows::Win32::UI::Shell::{FOS_FORCEFILESYSTEM, FileOpenDialog, IFileOpenDialog, SIGDN_FILESYSPATH};
use windows_core::{HSTRING, PCWSTR, PWSTR, w};

const KEPT: usize = 50;
/// How many are offered at once.
pub const OFFERED: usize = 5;

/// The lines typed before, the newest first.
#[derive(Default)]
pub struct History {
    pub lines: Vec<String>,
}

impl History {
    /// Beside the settings.
    fn file(name: &str) -> Option<PathBuf> {
        crate::config::path().map(|p| p.with_file_name(name))
    }

    /// Ours; before there is one, what was typed in the Task Manager and into Windows' own Run.
    pub fn load() -> Self {
        let read = |name| Self::file(name).and_then(|f| std::fs::read_to_string(f).ok());
        if let Some(own) = read("run.txt") {
            return Self { lines: own.lines().take(KEPT).map(str::to_string).collect() };
        }
        let mut all = Self { lines: read("tasks-run.txt").unwrap_or_default().lines().map(str::to_string).collect() };
        for line in windows_lines() {
            if !all.lines.contains(&line) {
                all.lines.push(line);
            }
        }
        all.lines.truncate(KEPT);
        all
    }

    /// The newest stands first, and no line twice.
    pub fn add(&mut self, line: &str) {
        self.lines.retain(|l| l != line);
        self.lines.insert(0, line.into());
        self.lines.truncate(KEPT);
    }

    /// An empty list is written too: what was cleared does not come back from Windows.
    pub fn save(&self) {
        if let Some(f) = Self::file("run.txt") {
            let _ = crate::config::write_atomic(&f, self.lines.join("\n").as_bytes());
        }
    }

    /// The line `steps` back from what is being typed: 0 is that, 1 the newest.
    pub fn back(&self, from: usize, up: bool) -> usize {
        if up { (from + 1).min(self.lines.len()) } else { from.saturating_sub(1) }
    }
}

/// Windows' list: letters in the order of use, each naming a line that ends in `\1`.
fn mru(order: &str, value: impl Fn(&str) -> Option<String>) -> Vec<String> {
    order.chars().filter_map(|c| value(&c.to_string())).map(|l| l.strip_suffix("\\1").unwrap_or(&l).to_string()).filter(|l| !l.is_empty()).collect()
}

fn text(root: HKEY, key: PCWSTR, name: &str) -> Option<String> {
    let mut buf = [0u16; 1024];
    let mut size = size_of_val(&buf) as u32;
    // SAFETY: reads into a buffer of the size told.
    unsafe { RegGetValueW(root, key, &HSTRING::from(name), RRF_RT_REG_SZ, None, Some(buf.as_mut_ptr().cast()), Some(&mut size)) }.ok().ok()?;
    Some(String::from_utf16_lossy(&buf[..(size as usize / 2).saturating_sub(1)]))
}

/// What Windows' own Run remembers. Read only; the lines are the user's own and are not logged.
fn windows_lines() -> Vec<String> {
    let key = w!(r"Software\Microsoft\Windows\CurrentVersion\Explorer\RunMRU");
    let order = text(HKEY_CURRENT_USER, key, "MRUList").unwrap_or_default();
    mru(&order, |name| text(HKEY_CURRENT_USER, key, name))
}

fn home() -> String {
    std::env::var("USERPROFILE").unwrap_or_else(|_| r"C:\".into())
}

/// `%names%` and a `~` at the front.
pub fn expand(line: &str) -> String {
    let line = start::sources::expand_env(line.trim());
    match line.strip_prefix('~') {
        Some(rest) if rest.is_empty() || rest.starts_with(['\\', '/']) => format!("{}{rest}", home()),
        _ => line,
    }
}

/// A path typed as a line must keep together.
pub fn quoted(path: &str) -> String {
    if path.contains(' ') { format!("\"{path}\"") } else { path.into() }
}

/// Why it did not start, in one line. None: the user said no to Windows' own question.
fn why(error: &str, file: &str) -> Option<String> {
    if error.contains("800704C7") {
        return None;
    }
    let missing = ["80070002", "80070003", "80070035", "80070043"].iter().any(|c| error.contains(c));
    Some(if missing { format!("Could not find \u{201c}{file}\u{201d}") } else { format!("Windows could not start \u{201c}{file}\u{201d}") })
}

/// Starts it, in the user's folder. Slow, and may ask: not for the window's thread.
pub fn start(line: &str, admin: bool) -> Result<(), String> {
    let line = expand(line);
    let whole = line.trim_matches('"');
    // A folder opens where our launcher would open it.
    if !admin && whole.contains(['\\', ':']) && Path::new(whole).is_dir() {
        crate::open::start(&crate::open::Start::Path(whole.into()));
        return Ok(());
    }
    let (file, with) = crate::find::command(&line).unwrap_or_else(|| crate::find::parts(&line));
    // SAFETY: COM of this thread, for what the shell may need of it.
    let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
    match start::sources::shell_execute_in(&file, admin.then_some("runas"), with.as_deref(), Some(&home())) {
        Err(e) => why(&e, &file).map_or(Ok(()), Err),
        Ok(()) => Ok(()),
    }
}

/// Windows' own picker. None when it was closed.
pub fn pick(owner: HWND) -> Option<String> {
    // SAFETY: a dialog of this thread, which enters COM for it; the string is ours to free.
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let d: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER).ok()?;
        d.SetOptions(d.GetOptions().ok()? | FOS_FORCEFILESYSTEM).ok()?;
        d.Show(Some(owner)).ok()?;
        let name = d.GetResult().ok()?.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
        let path = name.to_string().ok();
        CoTaskMemFree(Some(name.0.cast()));
        path
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Kind {
    Before,
    Program,
    Folder,
    File,
    Link,
}

/// One line that is offered.
#[derive(Clone, PartialEq, Debug)]
pub struct Hint {
    pub line: String,
    pub kind: Kind,
    /// Whose icon stands before it, if a file's.
    pub file: Option<String>,
}

/// What can be started by a name: that name, lowercase, and its file.
pub type Programs = Vec<(String, String)>;

fn begins(line: &str, typed: &str) -> bool {
    line.to_lowercase().starts_with(&typed.to_lowercase())
}

fn path_like(typed: &str) -> bool {
    let t = typed.trim_start_matches('"');
    t.starts_with(['~', '%', '\\']) || t.get(1..3) == Some(":\\")
}

/// What the folder typed so far holds that begins with the rest. `list` gives names and whether
/// each is a folder.
fn paths(typed: &str, list: &mut dyn FnMut(&str) -> Vec<(String, bool)>) -> Vec<Hint> {
    let bare = typed.trim_start_matches('"');
    // `~` and `%name%` alone are folders not yet entered.
    if bare == "~" || bare.len() > 2 && bare.starts_with('%') && bare.ends_with('%') {
        let full = expand(bare);
        return if full == bare { Vec::new() } else { vec![Hint { line: format!("{typed}\\"), kind: Kind::Folder, file: Some(full) }] };
    }
    let Some(cut) = typed.rfind('\\') else { return Vec::new() };
    let (head, rest) = typed.split_at(cut + 1);
    let folder = expand(head.trim_start_matches('"'));
    let rest = rest.to_lowercase();
    let mut all: Vec<(String, bool)> = list(&folder).into_iter().filter(|(n, _)| n.to_lowercase().starts_with(&rest) && (rest.starts_with('.') || !n.starts_with('.'))).collect();
    all.sort_by_key(|(n, dir)| (!dir, n.to_lowercase()));
    all.truncate(OFFERED);
    all.into_iter()
        .map(|(name, dir)| Hint {
            line: format!("{head}{name}{}", if dir { "\\" } else { "" }),
            kind: if dir { Kind::Folder } else { Kind::File },
            file: Some(format!("{}\\{name}", folder.trim_end_matches('\\'))),
        })
        .collect()
}

/// What is offered for what is typed: lines run before, then programs by name, then what Windows
/// knows by a word of its own; for a path, what lies there.
pub fn suggest(typed: &str, before: &[String], programs: &Programs, links: &[String], list: &mut dyn FnMut(&str) -> Vec<(String, bool)>) -> Vec<Hint> {
    if typed.trim().is_empty() {
        return Vec::new();
    }
    let low = typed.to_lowercase();
    let file_of = |line: &str| {
        let first = crate::find::parts(line).0.to_lowercase();
        let named = programs.iter().find(|p| p.0 == first || p.0.strip_suffix(".exe") == Some(&first));
        named.map(|p| p.1.clone()).or_else(|| (path_like(line) && !line.starts_with(r"\\")).then(|| expand(line).trim_matches('"').to_string()))
    };
    let mut out: Vec<Hint> = before.iter().filter(|l| begins(l, typed) && !l.eq_ignore_ascii_case(typed)).map(|l| Hint { line: l.clone(), kind: Kind::Before, file: file_of(l) }).collect();
    out.truncate(if path_like(typed) { 2 } else { 3 });
    let more: Vec<Hint> = if path_like(typed) {
        paths(typed, list)
    } else {
        let mut found: Vec<&(String, String)> = programs.iter().filter(|p| p.0.starts_with(&low)).collect();
        found.sort_by_key(|p| (p.0.len(), p.0.clone()));
        let programs = found.into_iter().map(|p| Hint { line: p.0.strip_suffix(".exe").unwrap_or(&p.0).to_string(), kind: Kind::Program, file: Some(p.1.clone()) });
        let links = links.iter().filter(|l| l.contains(':') && low.len() > 2 && begins(l, typed)).map(|l| Hint { line: l.clone(), kind: Kind::Link, file: None });
        programs.chain(links).collect()
    };
    for h in more {
        if out.len() < OFFERED && !out.iter().any(|o| o.line.eq_ignore_ascii_case(&h.line)) {
            out.push(h);
        }
    }
    out
}

/// The names in a folder, hidden ones left out. Of a very full one, its first few thousand.
pub fn list(folder: &str) -> Vec<(String, bool)> {
    use std::os::windows::fs::MetadataExt;
    let all = std::fs::read_dir(folder).into_iter().flatten().flatten().take(4000);
    all.filter_map(|e| {
        let m = e.metadata().ok()?;
        (m.file_attributes() & 2 == 0).then(|| (e.file_name().to_string_lossy().into_owned(), m.is_dir()))
    })
    .collect()
}

/// The programs Windows knows by name: those told under App Paths, and those where it looks.
pub fn programs() -> Programs {
    let mut out = std::collections::BTreeMap::new();
    let key = w!(r"Software\Microsoft\Windows\CurrentVersion\App Paths");
    for root in [HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE] {
        let mut apps = HKEY::default();
        // SAFETY: read only, closed here.
        unsafe {
            if RegOpenKeyExW(root, key, Some(0), KEY_READ, &mut apps).is_err() {
                continue;
            }
            for i in 0..2000 {
                let mut name = [0u16; 200];
                let mut len = name.len() as u32;
                if RegEnumKeyExW(apps, i, Some(PWSTR(name.as_mut_ptr())), &mut len, None, None, None, None).is_err() {
                    break;
                }
                let name = String::from_utf16_lossy(&name[..len as usize]);
                let mut sub: Vec<u16> = name.encode_utf16().chain([0]).collect();
                if let Some(file) = text(apps, PCWSTR(sub.as_mut_ptr()), "") {
                    out.entry(name.to_lowercase()).or_insert_with(|| expand(&file).trim_matches('"').to_string());
                }
            }
            let _ = RegCloseKey(apps);
        }
    }
    let windows = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into());
    let path = std::env::var_os("PATH").unwrap_or_default();
    let folders = [PathBuf::from(&windows).join("System32"), PathBuf::from(&windows)].into_iter().chain(std::env::split_paths(&path));
    for e in folders.flat_map(|d| std::fs::read_dir(d).into_iter().flatten().flatten()) {
        let name = e.file_name().to_string_lossy().to_lowercase();
        if [".exe", ".msc", ".cpl", ".bat", ".cmd"].iter().any(|s| name.ends_with(s)) {
            out.entry(name).or_insert_with(|| e.path().to_string_lossy().into_owned());
        }
    }
    out.into_iter().collect()
}

/// The `shell:` names of Windows' folders and the addresses of its settings pages.
pub fn links() -> Vec<String> {
    let mut out: Vec<String> = start::sources::load_settings().into_iter().map(|s| s.link).filter(|l| l.starts_with("ms-settings:")).collect();
    let key = w!(r"Software\Microsoft\Windows\CurrentVersion\Explorer\FolderDescriptions");
    let mut all = HKEY::default();
    // SAFETY: read only, closed here.
    unsafe {
        if RegOpenKeyExW(HKEY_LOCAL_MACHINE, key, Some(0), KEY_READ, &mut all).is_ok() {
            for i in 0..1000 {
                let mut id = [0u16; 64];
                let mut len = id.len() as u32;
                if RegEnumKeyExW(all, i, Some(PWSTR(id.as_mut_ptr())), &mut len, None, None, None, None).is_err() {
                    break;
                }
                if let Some(name) = text(all, PCWSTR(id.as_ptr()), "Name") {
                    out.push(format!("shell:{name}"));
                }
            }
            let _ = RegCloseKey(all);
        }
    }
    out.sort_by_key(|l| (l.len(), l.clone()));
    out.dedup();
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines_are_kept_newest_first_and_once() {
        let mut h = History::default();
        for l in ["a", "b", "a"] {
            h.add(l);
        }
        assert_eq!(h.lines, ["a", "b"]);
        for i in 0..60 {
            h.add(&i.to_string());
        }
        assert_eq!(h.lines.len(), KEPT);
        assert_eq!((h.back(0, true), h.back(KEPT, true), h.back(0, false), h.back(2, false)), (1, KEPT, 0, 1));
        assert_eq!((quoted(r"C:\a b\c.exe"), quoted(r"C:\c.exe")), ("\"C:\\a b\\c.exe\"".to_string(), r"C:\c.exe".to_string()));
    }

    #[test]
    fn windows_list_is_read_in_its_order() {
        let got = mru("cab", |n| Some(format!("line {n}\\1")));
        assert_eq!(got, ["line c", "line a", "line b"]);
        assert!(mru("", |_| None).is_empty());
    }

    #[test]
    fn what_is_typed_is_understood() {
        assert_eq!(crate::find::parts(r#""C:\a b\c.exe" -x "y z""#), (r"C:\a b\c.exe".into(), Some(r#"-x "y z""#.into())));
        assert_eq!(expand(r"~\x"), format!(r"{}\x", home()));
        assert_eq!(expand("~x"), "~x");
        assert!([r"C:\U", "%temp%", "~", r"\\server\share\", "\"C:\\Program"].into_iter().all(path_like));
        assert!(!["cmd", "shell:startup", "example.com"].into_iter().any(path_like));
        assert_eq!(why("ShellExecuteEx: 0x80070002", "nope").unwrap(), "Could not find \u{201c}nope\u{201d}");
        assert_eq!(why("ShellExecuteEx: 0x800704C7", "x"), None);
    }

    #[test]
    fn a_path_is_completed_folders_first() {
        let mut asked = String::new();
        let mut list = |f: &str| {
            asked = f.to_string();
            vec![("users.txt".to_string(), false), ("Users".to_string(), true), ("Windows".to_string(), true), (".hidden".to_string(), true)]
        };
        let got: Vec<_> = suggest(r"C:\Us", &[], &Vec::new(), &[], &mut list).into_iter().map(|h| (h.line, h.kind)).collect();
        assert_eq!(got, [(r"C:\Users\".to_string(), Kind::Folder), (r"C:\users.txt".to_string(), Kind::File)]);
        assert_eq!(asked, r"C:\");
    }

    #[test]
    fn what_was_run_before_comes_first_then_programs_then_links() {
        let programs: Programs = [("regedit.exe", "a"), ("reg.exe", "b"), ("services.msc", "c")].map(|p| (p.0.into(), p.1.into())).to_vec();
        let before = vec!["regsvr32 x.dll".to_string(), "cmd".to_string()];
        let links = vec!["shell:Recent".to_string(), "ms-settings:regionlanguage".to_string()];
        let lines = |t: &str| suggest(t, &before, &programs, &links, &mut |_| Vec::new()).into_iter().map(|h| h.line).collect::<Vec<_>>();
        assert_eq!(lines("reg"), ["regsvr32 x.dll", "reg", "regedit"]);
        assert_eq!(lines("serv"), ["services.msc"]);
        assert_eq!(lines("shell:r"), ["shell:Recent"]);
        assert!(lines("").is_empty() && lines("zzz").is_empty());
    }
}

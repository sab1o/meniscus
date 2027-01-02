//! What is typed over the path: a folder, a file, or something to run in the folder on show, as
//! `cmd`, `code .` or `git status`. And what it could become while it is typed.

use super::folder::{self, Got, Post, Row};
use start::sources::expand_env;
use std::path::Path;
use ui::Icon;
use windows::Win32::Storage::FileSystem::{FILE_FLAGS_AND_ATTRIBUTES, SearchPathW};
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoTaskMemFree};
use windows::Win32::System::Registry::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ, RegGetValueW};
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::{ASFW_ANY, AllowSetForegroundWindow, SW_HIDE, SW_SHOWNORMAL};
use windows_core::{HSTRING, PCWSTR};

/// The most rows below the path.
const MOST: usize = 8;

/// Where a typed line leads.
#[derive(Clone, Debug, PartialEq)]
pub enum Goes {
    Folder(String),
    File(String),
    /// A program and what it is told.
    Run(String, String),
    /// An address of the web or of Windows.
    Address(String),
    Nowhere,
}

/// One thing a line could become.
#[derive(Clone, Debug, PartialEq)]
pub struct Hint {
    pub icon: Icon,
    pub name: String,
    pub note: &'static str,
    /// What Tab makes of the line.
    pub words: String,
    /// What Enter takes.
    pub line: String,
}

/// The names below the folder that is typed, and what fits.
#[derive(Default)]
pub struct Line {
    pub open: bool,
    pub rows: Vec<Hint>,
    pub pick: Option<usize>,
    was: Option<String>,
    dir: String,
    names: Vec<Row>,
}

fn home() -> String {
    std::env::var("USERPROFILE").unwrap_or_else(|_| r"C:\".into())
}

/// The folder things are run in and names count from.
pub fn base(here: &str) -> String {
    if folder::gathered(here) || here == super::bin::BIN || super::beyond::is(here) { home() } else { here.to_string() }
}

/// `~`, `%APPDATA%`, `/` and `C:` as Windows wants them.
fn plain(q: &str) -> String {
    let q = q.trim().trim_matches('"');
    let q = match q.strip_prefix('~') {
        Some(rest) if rest.is_empty() || rest.starts_with(['\\', '/']) => format!("{}{rest}", home()),
        _ => expand_env(q),
    };
    let q = q.replace('/', "\\");
    if q.len() == 2 && q.ends_with(':') { format!("{q}\\") } else { q }
}

/// The program and what it is told.
fn parts(q: &str) -> (&str, &str) {
    let q = q.trim();
    let (file, rest) = q.strip_prefix('"').and_then(|r| r.split_once('"')).or_else(|| q.split_once(' ')).unwrap_or((q, ""));
    (file, rest.trim())
}

/// Where a program lies: on the PATH, or where it told Windows.
fn program(name: &str) -> Option<String> {
    if name.len() < 2 || name.contains(['*', '?', '<', '>', '|', ':', '\\']) {
        return None;
    }
    let mut found = [0u16; 520];
    for ext in ["exe", "com", "cmd", "bat", "msc", "cpl"] {
        // SAFETY: names as terminated strings, a buffer of its length.
        let n = unsafe { SearchPathW(PCWSTR::null(), &HSTRING::from(name), &HSTRING::from(format!(".{ext}")), Some(&mut found), None) } as usize;
        let path = String::from_utf16_lossy(&found[..n.min(found.len())]);
        if n > 0 && folder::ending(&path) == ext {
            return Some(path);
        }
    }
    let file = if name.to_lowercase().ends_with(".exe") { name.to_string() } else { format!("{name}.exe") };
    let key = HSTRING::from(format!(r"Software\Microsoft\Windows\CurrentVersion\App Paths\{file}"));
    [HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE].into_iter().find_map(|root| {
        let mut size = size_of_val(&found) as u32;
        // SAFETY: reads a string into a buffer of the size given.
        unsafe { RegGetValueW(root, &key, None, RRF_RT_REG_SZ, None, Some(found.as_mut_ptr().cast()), Some(&mut size)) }.ok().ok()?;
        let n = (size as usize / 2).saturating_sub(1).min(found.len());
        Some(String::from_utf16_lossy(&found[..n]).trim_matches('"').to_string()).filter(|p| Path::new(p).is_file())
    })
}

/// The folder behind `shell:startup` and the like.
fn special(q: &str) -> Option<String> {
    // SAFETY: COM is there on every thread that asks; the string is copied, then given back.
    unsafe {
        let item: IShellItem = SHCreateItemFromParsingName(&HSTRING::from(q), None).ok()?;
        let p = item.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
        let s = p.to_string().ok();
        CoTaskMemFree(Some(p.0.cast()));
        s
    }
}

/// A path as it is, from `base` on.
fn path(q: &str, base: &str) -> Option<Goes> {
    if q.is_empty() || q.contains(['*', '?', '<', '>', '|']) {
        return None;
    }
    let full = std::path::absolute(Path::new(base).join(q)).ok()?;
    let mut s = full.to_string_lossy().into_owned();
    if s.len() > 3 {
        s.truncate(s.trim_end_matches('\\').len());
    }
    if full.is_dir() {
        Some(Goes::Folder(s))
    } else {
        full.is_file().then_some(Goes::File(s))
    }
}

/// Asks the disk: not for the thread of a window.
pub fn read(q: &str, here: &str) -> Goes {
    let (q, base) = (q.trim(), base(here));
    let low = q.to_lowercase();
    if ["recycle bin", "bin", "shell:recyclebinfolder"].contains(&low.as_str()) {
        return Goes::Folder(super::bin::BIN.into());
    }
    if ["recent", "shell:recent"].contains(&low.as_str()) {
        return Goes::Folder(folder::RECENT.into());
    }
    if low.starts_with("shell:") {
        return special(q).filter(|p| Path::new(p).is_dir()).map_or_else(|| Goes::Address(q.into()), Goes::Folder);
    }
    if ["http://", "https://", "ms-settings:"].iter().any(|s| low.starts_with(s)) {
        return Goes::Address(q.into());
    }
    let whole = plain(q);
    if low == "network" || super::beyond::is(&whole) {
        return Goes::Folder(if low == "network" { super::beyond::NET.into() } else { whole.trim_end_matches('\\').into() });
    }
    let (file, with) = parts(q);
    let file = plain(file);
    let steps = whole.contains('\\') || whole.starts_with('.');
    if steps && let Some(to) = path(&whole, &base) {
        return to;
    }
    // A program that lies there, told something.
    if file.contains('\\') || file.starts_with('.') {
        return match path(&file, &base) {
            Some(Goes::File(f)) => Goes::Run(f, expand_env(with)),
            _ => Goes::Nowhere,
        };
    }
    if let Some(p) = program(&file) {
        return Goes::Run(p, expand_env(with));
    }
    path(&whole, &base).unwrap_or(Goes::Nowhere)
}

fn stem(file: &str) -> String {
    Path::new(file).file_stem().unwrap_or_default().to_string_lossy().to_lowercase()
}

/// Whether it writes into a console, and ends with it.
fn console(file: &str) -> bool {
    if matches!(stem(file).as_str(), "cmd" | "powershell" | "pwsh" | "wt" | "wsl" | "bash" | "python" | "node") {
        return false;
    }
    if matches!(folder::ending(file).as_str(), "cmd" | "bat") {
        return !quiet(file);
    }
    let mut info = SHFILEINFOW::default();
    // SAFETY: a query about a file; this one only fills the number it returns.
    let kind = unsafe { SHGetFileInfoW(&HSTRING::from(file), FILE_FLAGS_AND_ATTRIBUTES(0), Some(&mut info), size_of::<SHFILEINFOW>() as u32, SHGFI_EXETYPE) };
    // "PE" and no version of Windows it wants: a console program.
    kind & 0xffff == 0x4550 && kind >> 16 == 0
}

/// Editors that are started by a small script.
fn quiet(file: &str) -> bool {
    matches!(stem(file).as_str(), "code" | "code-insiders" | "codium" | "cursor" | "windsurf" | "zed" | "subl")
}

/// The file, what it is told, and whether its window shows.
fn told(file: &str, with: &str, dir: &str, admin: bool) -> (String, String, bool) {
    let bare = with.is_empty();
    match stem(file).as_str() {
        // It starts where its own settings say.
        "wt" if bare => (file.into(), format!("-d \"{}\"", dir.trim_end_matches('\\').to_string() + if dir.len() <= 3 { "\\\\" } else { "" }), true),
        // As an administrator Windows starts them in a folder of its own.
        "cmd" if admin && bare => (file.into(), format!("/k cd /d \"{dir}\""), true),
        "powershell" | "pwsh" if admin && bare => (file.into(), format!("-NoExit -Command \"Set-Location -LiteralPath '{}'\"", dir.replace('\'', "''")), true),
        // Its answer stays to be read.
        _ if console(file) => ("cmd.exe".into(), if admin { format!("/k cd /d \"{dir}\" & \"{file}\" {with}") } else { format!("/k \"\"{file}\" {with}\"") }, true),
        _ => (file.into(), with.into(), !quiet(file)),
    }
}

fn run(file: &str, with: &str, dir: &str, admin: bool, shows: bool) -> bool {
    let (file, with, dir) = (HSTRING::from(file), HSTRING::from(with), HSTRING::from(dir));
    let verb = HSTRING::from("runas");
    let mut sei = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_FLAG_NO_UI | SEE_MASK_NOASYNC,
        lpVerb: if admin { PCWSTR(verb.as_ptr()) } else { PCWSTR::null() },
        lpFile: PCWSTR(file.as_ptr()),
        lpParameters: PCWSTR(with.as_ptr()),
        lpDirectory: PCWSTR(dir.as_ptr()),
        nShow: if shows { SW_SHOWNORMAL.0 } else { SW_HIDE.0 },
        ..Default::default()
    };
    // SAFETY: the struct and its strings live through the call.
    unsafe { ShellExecuteExW(&mut sei) }.is_ok()
}

/// Finds out where a line leads and goes there, on a thread: a folder comes back to the window.
pub fn go(line: String, here: String, admin: bool, post: Post) {
    // SAFETY: what starts may come to the front.
    let _ = unsafe { AllowSetForegroundWindow(ASFW_ANY) };
    std::thread::spawn(move || {
        // SAFETY: COM for this short thread, which ends with it.
        let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
        let to = read(&line, &here);
        let dir = base(&here);
        let did = match &to {
            Goes::File(f) => {
                let by = Path::new(f).parent().map_or_else(|| dir.clone(), |p| p.to_string_lossy().into_owned());
                run(f, "", &by, admin, true)
            }
            Goes::Run(f, with) => {
                let (f, with, shows) = told(f, with, &dir, admin);
                run(&f, &with, &dir, admin, shows)
            }
            Goes::Address(a) => run(a, "", &dir, false, true),
            _ => true,
        };
        post.give(Got::Goes(if did { to } else { Goes::Nowhere }));
    });
}

/// The line up to its last step, that folder, and the name begun after it.
fn cut(q: &str, here: &str) -> (String, String, String) {
    let q = q.trim_start().trim_start_matches('"');
    let at = q.rfind(['\\', '/']).map_or(0, |i| i + 1);
    let (head, name) = q.split_at(at);
    let dir = if head.is_empty() { base(here) } else { Path::new(&base(here)).join(plain(head)).to_string_lossy().into_owned() };
    (head.into(), dir, name.into())
}

impl Line {
    /// The line changed. The folder it is in is read once, on a thread.
    pub fn typed(&mut self, q: &str, here: &str, post: &Post) {
        if self.was.as_deref() == Some(q) {
            return;
        }
        // The path as it was before anything was typed offers nothing.
        let first = self.was.is_none();
        self.was = Some(q.into());
        let (_, dir, _) = cut(q, here);
        if dir != self.dir {
            self.names.clear();
            self.dir = dir.clone();
            let post = post.clone();
            std::thread::spawn(move || {
                let names = folder::list(&dir, true).unwrap_or_default();
                post.give(Got::Below(dir, names));
            });
        }
        self.pick = None;
        self.open = !first;
        self.fit(here);
    }

    pub fn below(&mut self, dir: String, names: Vec<Row>, here: &str) {
        if dir == self.dir {
            self.names = names;
            self.fit(here);
        }
    }

    fn fit(&mut self, here: &str) {
        let q = self.was.clone().unwrap_or_default();
        let (head, dir, name) = cut(&q, here);
        let low = name.to_lowercase();
        let mut rows = Vec::new();
        if head.is_empty() {
            let known = [
                ("cmd", "Command Prompt in this folder", Icon::Keyboard),
                ("powershell", "PowerShell in this folder", Icon::Keyboard),
                ("wt", "Terminal in this folder", Icon::Keyboard),
                ("code .", "This folder in VS Code", Icon::Open),
            ];
            let fits = |w: &str| w.starts_with(&low) && (w != "code ." || program("code").is_some());
            rows.extend(known.into_iter().filter(|k| fits(k.0)).map(|(w, note, icon)| Hint { icon, name: w.into(), note, words: w.into(), line: w.into() }));
        }
        if !(low.is_empty() && head.is_empty()) {
            let mut fit: Vec<(bool, bool, &Row)> = self.names.iter().filter(|r| if low.chars().count() < 2 { r.name().to_lowercase().starts_with(&low) } else { r.name().to_lowercase().contains(&low) }).map(|r| (!r.name().to_lowercase().starts_with(&low), !r.dir, r)).collect();
            fit.sort_by_key(|f| (f.0, f.1));
            rows.extend(fit.into_iter().take(MOST - rows.len().min(MOST)).map(|(_, _, r)| Hint {
                icon: if r.dir { Icon::Folder } else { Icon::Clipboard },
                name: r.name().to_string(),
                note: "",
                words: format!("{head}{}{}", r.name(), if r.dir { "\\" } else { "" }),
                line: Path::new(&dir).join(r.name()).to_string_lossy().into_owned(),
            }));
        }
        // What is there already, word for word, is no news.
        if let [one] = rows.as_slice()
            && one.words == q
        {
            rows.clear();
        }
        if !rows.is_empty() {
            self.rows = rows;
        } else {
            self.open = false;
        }
        self.pick = self.pick.filter(|p| *p < self.rows.len());
    }

    pub fn step(&mut self, on: bool) {
        let n = self.rows.len();
        if self.open && n > 0 {
            self.pick = match (self.pick, on) {
                (None, true) => Some(0),
                (None, false) => Some(n - 1),
                (Some(p), true) => Some(p + 1).filter(|p| *p < n),
                (Some(p), false) => p.checked_sub(1),
            };
        }
    }

    /// What Tab makes of it.
    pub fn rest(&self) -> Option<String> {
        self.rows.get(self.pick.unwrap_or(0)).filter(|_| self.open).map(|h| h.words.clone())
    }

    /// What Enter takes of the rows.
    pub fn picked(&self) -> Option<String> {
        self.rows.get(self.pick?).filter(|_| self.open).map(|h| h.line.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::super::folder::HOME;
    use super::*;

    #[test]
    fn a_line_leads_where_it_says() {
        let here = r"C:\Windows";
        let dir = |s: &str| Goes::Folder(s.into());
        assert_eq!(read("system32", here), dir(r"C:\Windows\system32"));
        assert_eq!(read("..", here), dir(r"C:\"));
        assert_eq!(read("c:", here), dir(r"c:\"));
        assert_eq!(read("%SystemRoot%/Fonts/", here), dir(&expand_env(r"%SystemRoot%\Fonts")));
        assert_eq!(read(r".\explorer.exe /x", here), Goes::Run(r"C:\Windows\explorer.exe".into(), "/x".into()));
        assert_eq!(read("no such thing", here), Goes::Nowhere);
        assert_eq!(read("https://a.b", here), Goes::Address("https://a.b".into()));
        assert!(matches!(read("cmd", here), Goes::Run(f, w) if f.to_lowercase().ends_with("cmd.exe") && w.is_empty()));
        assert!(matches!(read("ipconfig /all", HOME), Goes::Run(f, w) if console(&f) && w == "/all"));
        assert!(!console(r"C:\Windows\explorer.exe"));
    }

    #[test]
    fn a_terminal_starts_in_the_folder() {
        assert_eq!(told(r"C:\x\wt.exe", "", r"C:\a b", false).1, r#"-d "C:\a b""#);
        assert_eq!(told(r"C:\x\wt.exe", "", r"C:\", false).1, r#"-d "C:\\""#);
        assert_eq!(told("cmd.exe", "", r"C:\a", true).1, r#"/k cd /d "C:\a""#);
    }

    #[test]
    fn a_line_is_cut_at_its_last_step() {
        assert_eq!(cut(r"C:\Us", r"D:\x"), (r"C:\".into(), r"C:\".into(), "Us".into()));
        assert_eq!(cut("Us", r"D:\x"), ("".into(), r"D:\x".into(), "Us".into()));
    }
}

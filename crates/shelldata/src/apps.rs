//! What stands in the taskbar: its pins and the open windows, told apart by a key in small letters. That is
//! the path of a program, `shell:appsfolder\` and an app id, or `meniscus:` and one of our own windows.

use crate::{Image, items};
use std::collections::HashSet;
use std::path::Path;
use std::sync::Mutex;
use windows::Win32::Foundation::{ERROR_MORE_DATA, ERROR_SUCCESS, HWND, LPARAM};
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance, IPersistFile, STGM_READ};
use windows::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_BINARY, RegGetValueW};
use windows::Win32::UI::Shell::{IShellItem, IShellLinkW, SHCreateItemFromParsingName, SIGDN_NORMALDISPLAY, ShellLink};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows_core::{BOOL, HSTRING, Interface, w};

pub struct TaskbarApp {
    pub name: String,
    /// The key its windows are found by.
    pub path: String,
    /// What is opened to start it.
    pub open: String,
    pub icon: Option<Image>,
    pub running: bool,
    /// Its window is in front.
    pub active: bool,
    pub pinned: bool,
}

const STORE: &str = r"shell:appsfolder\";
/// Our windows that have a place in the dock. Their classes are called the same, with a point.
const OURS: [&str; 6] = ["meniscus:settings", "meniscus:files", "meniscus:note", "meniscus:view", "meniscus:play", "meniscus:tasks"];

/// Of a class of ours: its key, if its windows count. None for all other classes. Windows may tell a class's name
/// in other letters than it was given.
fn ours(class: &str) -> Option<Option<&'static str>> {
    const START: usize = "meniscus.".len();
    let what = class.split_at_checked(START).filter(|c| c.0.eq_ignore_ascii_case("meniscus."))?.1;
    Some(OURS.into_iter().find(|k| k[START..].eq_ignore_ascii_case(what)))
}

fn class(h: HWND) -> String {
    let mut name = [0u16; 256];
    // SAFETY: Windows is told how much room there is.
    let n = unsafe { GetClassNameW(h, &mut name) };
    String::from_utf16_lossy(&name[..n.max(0) as usize])
}

fn program(h: HWND) -> Option<String> {
    let mut pid = 0;
    // SAFETY: the answer is a local.
    unsafe { GetWindowThreadProcessId(h, Some(&mut pid)) };
    items::process_path(pid).map(|p| p.to_lowercase())
}

/// The app in a frame of Windows'. A window keeps its app, and asking is slow: the answer is remembered.
fn framed(h: HWND) -> Option<String> {
    const MOST: usize = 200;
    static KNOWN: Mutex<Vec<(isize, String)>> = Mutex::new(Vec::new());
    let known = || KNOWN.lock().unwrap_or_else(|e| e.into_inner());
    let me = h.0 as isize;
    if let Some(k) = known().iter().find(|k| k.0 == me) {
        return Some(k.1.clone());
    }
    let key = format!("{STORE}{}", items::window_app_id(h)?.to_lowercase());
    let mut known = known();
    if known.len() >= MOST {
        known.clear();
    }
    known.push((me, key.clone()));
    Some(key)
}

fn key(h: HWND) -> Option<String> {
    let class = class(h);
    if class == "ApplicationFrameWindow" {
        return framed(h);
    }
    match ours(&class) {
        Some(key) => key.map(str::to_string),
        None => program(h),
    }
}

/// Every window with a button in the taskbar and the key of its app, the one in front first.
pub fn open_windows() -> Vec<(isize, String)> {
    unsafe extern "system" fn each(h: HWND, to: LPARAM) -> BOOL {
        // SAFETY: `to` is the list below, which nobody else uses meanwhile.
        unsafe {
            if IsWindowVisible(h).as_bool() {
                (*(to.0 as *mut Vec<HWND>)).push(h);
            }
        }
        true.into()
    }
    let mut seen: Vec<HWND> = Vec::with_capacity(64);
    // SAFETY: the list outlives the call.
    let _ = unsafe { EnumWindows(Some(each), LPARAM(&raw mut seen as isize)) };
    seen.into_iter().filter(|&h| has_button(h)).filter_map(|h| Some((h.0 as isize, key(h)?))).collect()
}

/// Windows' question for an administrator, which waits in the taskbar until it is clicked when the app that wants it
/// was not in front.
fn asks_for_admin(h: HWND) -> bool {
    class(h).starts_with("$$$Secure UAP")
}

/// Of a visible window.
fn has_button(h: HWND) -> bool {
    // SAFETY: plain questions; a window that is gone has no title.
    unsafe {
        let style = WINDOW_EX_STYLE(GetWindowLongPtrW(h, GWL_EXSTYLE) as u32);
        if items::is_cloaked(h) {
            return false;
        }
        if asks_for_admin(h) {
            return true;
        }
        let stands = style.contains(WS_EX_APPWINDOW) || !style.contains(WS_EX_TOOLWINDOW) && GetWindow(h, GW_OWNER).is_err();
        stands && GetWindowTextLengthW(h) > 0
    }
}

/// The folder whose programs all belong to the app: a launcher starts what lies below it. None where strangers
/// share the folder.
fn own_folder(path: &str) -> Option<&str> {
    if path.starts_with("shell:") || path.starts_with("meniscus:") {
        return None;
    }
    let folder = path.rsplit_once('\\')?.0;
    (folder.len() > 2 && ![r"c:\windows", r"c:\program files"].iter().any(|s| folder.starts_with(s))).then_some(folder)
}

/// The windows of the app `path`, in the order given.
pub fn windows_of<'a>(windows: &'a [(isize, String)], path: &'a str) -> impl Iterator<Item = isize> + 'a {
    let folder = own_folder(path);
    let below = move |key: &str| folder.is_some_and(|f| key.strip_prefix(f).is_some_and(|rest| rest.starts_with('\\')));
    windows.iter().filter(move |w| !path.is_empty() && (w.1 == path || below(&w.1))).map(|w| w.0)
}

/// The pins in their order, then what else is open. `icon` is told where to take it from and the program behind it.
pub fn taskbar_apps_with(icon: impl Fn(&str, &str) -> Option<Image>) -> Vec<TaskbarApp> {
    let windows = open_windows();
    // SAFETY: a plain question.
    let front = unsafe { GetForegroundWindow() }.0 as isize;
    let front = windows.iter().find(|w| w.0 == front);
    let mut out = Vec::new();
    let mut taken: HashSet<isize> = HashSet::new();
    for open in pins() {
        let Some(path) = target(&open) else { continue };
        if !path.is_empty() && !Path::new(&path).exists() {
            continue;
        }
        let mut own = windows_of(&windows, &path).peekable();
        let running = own.peek().is_some();
        let mut active = false;
        for w in own {
            active |= front.is_some_and(|f| f.0 == w);
            taken.insert(w);
        }
        out.push(TaskbarApp { name: name_of(&open), icon: icon(&open, &path), path, open, running, active, pinned: true });
    }
    let mut seen: HashSet<&str> = HashSet::new();
    for (window, key) in &windows {
        if taken.contains(window) || key.ends_with(r"\explorer.exe") || !seen.insert(key) {
            continue;
        }
        out.push(TaskbarApp {
            name: name_of(key),
            path: key.clone(),
            open: key.clone(),
            icon: if OURS.contains(&key.as_str()) { None } else { icon(key, key) },
            running: true,
            active: front.is_some_and(|f| f.1 == *key),
            pinned: false,
        });
    }
    out
}

/// The shortcuts pinned to the taskbar, as it shows them.
fn pins() -> Vec<String> {
    let Some(roaming) = std::env::var_os("APPDATA") else { return Vec::new() };
    let folder = Path::new(&roaming).join(r"Microsoft\Internet Explorer\Quick Launch\User Pinned\TaskBar");
    let names = std::fs::read_dir(&folder).into_iter().flatten().flatten().filter_map(|f| f.file_name().into_string().ok());
    let links = names.filter(|n| n.len() > 4 && n.as_bytes()[n.len() - 4..].eq_ignore_ascii_case(b".lnk")).collect();
    in_order(links, &buttons()).into_iter().map(|n| folder.join(n).to_string_lossy().into_owned()).collect()
}

/// Sorted by where in Windows' list each name stands first, those that do not last.
fn in_order(mut names: Vec<String>, list: &[u8]) -> Vec<String> {
    let place = |name: &String| {
        let text: Vec<u8> = name.encode_utf16().flat_map(u16::to_le_bytes).collect();
        // Large and small letters differ in one byte, whatever the other one is.
        list.windows(text.len()).position(|w| w.eq_ignore_ascii_case(&text)).unwrap_or(usize::MAX)
    };
    names.sort_by_cached_key(|n| (place(n), n.to_lowercase()));
    names
}

/// Where Windows keeps the order of the taskbar's buttons. What it is made of is not told; the names of the
/// shortcuts stand in it, as UTF-16.
fn buttons() -> Vec<u8> {
    let read = |to: Option<&mut Vec<u8>>, size: &mut u32| {
        // SAFETY: Windows is told how much room there is.
        unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                w!(r"Software\Microsoft\Windows\CurrentVersion\Explorer\Taskband"),
                w!("Favorites"),
                RRF_RT_REG_BINARY,
                None,
                to.map(|v| v.as_mut_ptr().cast()),
                Some(size),
            )
        }
    };
    let mut size = 0;
    let _ = read(None, &mut size);
    // It may grow between two questions.
    for _ in 0..3 {
        let mut all = vec![0; size as usize];
        match read(Some(&mut all), &mut size) {
            ERROR_SUCCESS => {
                all.truncate(size as usize);
                return all;
            }
            ERROR_MORE_DATA => {}
            _ => break,
        }
    }
    Vec::new()
}

/// What a shortcut opens, in small letters: empty where that is no file. None where it cannot be read.
pub fn target(link: &str) -> Option<String> {
    let mut path = [0u16; 1024];
    // SAFETY: a COM object of our own; Windows is told how much room there is.
    unsafe {
        let shortcut: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).ok()?;
        shortcut.cast::<IPersistFile>().ok()?.Load(&HSTRING::from(link), STGM_READ).ok()?;
        shortcut.GetPath(&mut path, std::ptr::null_mut(), 0).ok()?;
    }
    let n = path.iter().position(|&c| c == 0).unwrap_or(path.len());
    Some(String::from_utf16_lossy(&path[..n]).to_lowercase())
}

/// What to call something that can be opened.
pub fn name_of(open: &str) -> String {
    let store = open.get(..STORE.len()).is_some_and(|s| s.eq_ignore_ascii_case(STORE));
    // SAFETY: the name outlives the call; the text that comes back is ours.
    let given = store.then(|| unsafe {
        let item: IShellItem = SHCreateItemFromParsingName(&HSTRING::from(open), None).ok()?;
        items::taken(item.GetDisplayName(SIGDN_NORMALDISPLAY).ok()?)
    });
    given.flatten().unwrap_or_else(|| {
        let file = open.rsplit(['\\', '/']).next().unwrap_or(open);
        file.rsplit_once('.').map_or(file, |f| f.0).to_string()
    })
}

/// Windows' own Start or its search.
pub fn is_start(h: HWND) -> bool {
    const HOSTS: [&str; 3] = [r"\startmenuexperiencehost.exe", r"\searchhost.exe", r"\searchapp.exe"];
    !h.is_invalid() && class(h) == "Windows.UI.Core.CoreWindow" && program(h).is_some_and(|p| HOSTS.iter().any(|e| p.ends_with(e)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn our_windows_are_known_in_any_letters() {
        assert_eq!(ours("meniscus.Tasks"), Some(Some("meniscus:tasks")));
        assert_eq!(ours("meniscus.settings"), Some(Some("meniscus:settings")));
        assert_eq!(ours("Meniscus.Settings"), Some(Some("meniscus:settings")));
        assert_eq!(ours("meniscus.Dock"), Some(None));
        assert_eq!(ours("Notepad"), None);
        assert_eq!(ours("menis\u{e9}\u{e9}\u{e9}"), None);
    }

    #[test]
    fn a_window_belongs_to_its_app() {
        let is = |path: &str, key: &str| windows_of(&[(7, key.to_string())], path).next() == Some(7);
        for same in [r"c:\windows\notepad.exe", r"shell:appsfolder\x!app", "meniscus:files", r"d:\a.exe"] {
            assert!(is(same, same));
        }
        assert!(is(r"c:\users\a\appdata\local\discord\update.exe", r"c:\users\a\appdata\local\discord\app-1.0.9\discord.exe"));
        for (path, key) in [
            (r"c:\windows\system32\notepad.exe", r"c:\windows\system32\calc.exe"),
            (r"c:\program files (x86)\x\a.exe", r"c:\program files (x86)\x\b.exe"),
            (r"c:\a.exe", r"c:\b\b.exe"),
            (r"c:\a\b\x.exe", r"c:\a\bc.exe"),
            (r"shell:appsfolder\x!app", r"shell:appsfolder\x!other"),
            ("meniscus:files", "meniscus:note"),
            ("", ""),
            ("", r"c:\a.exe"),
        ] {
            assert!(!is(path, key), "{path} {key}");
        }
        assert!(windows_of(&[(0, "a".to_string())], &String::from("a")).next().is_some());
    }

    #[test]
    fn pins_stand_as_windows_has_them() {
        let text = |s: &str| s.encode_utf16().flat_map(u16::to_le_bytes).collect::<Vec<u8>>();
        let list = [vec![1, 2, 3], text("b.LNK"), vec![9], text("A.lnk")].concat();
        assert_eq!(in_order(["C.lnk", "A.lnk", "B.lnk"].map(String::from).to_vec(), &list), ["B.lnk", "A.lnk", "C.lnk"]);
        assert_eq!(in_order(vec!["A.lnk".into()], &[]), ["A.lnk"]);
    }

    #[test]
    fn names() {
        assert_eq!(name_of(r"c:\tools\My Tool.exe"), "My Tool");
        assert_eq!(name_of("notes"), "notes");
        assert!(!is_start(HWND::default()));
    }

    #[test]
    fn open_windows_have_keys_in_small_letters() {
        for (h, key) in open_windows() {
            assert!(h != 0 && !key.is_empty() && key == key.to_lowercase());
        }
    }
}

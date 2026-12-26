//! What an app itself puts on its menu in the dock: its tasks, as "New incognito window", and what
//! was opened with it last. Windows keeps both for the taskbar's jump lists.

use crate::open::Start;
use std::path::Path;
use std::sync::Mutex;
use std::sync::mpsc::{Sender, channel};
use std::sync::OnceLock;
use windows::Win32::Foundation::{HWND, LPARAM, PROPERTYKEY, WPARAM};
use windows::Win32::Storage::EnhancedStorage::{PKEY_AppUserModel_ID, PKEY_AppUserModel_IsDestListSeparator, PKEY_Title};
use windows::Win32::System::Com::*;
use windows::Win32::UI::Shell::Common::IObjectArray;
use windows::Win32::UI::Shell::PropertiesSystem::{GPS_DEFAULT, IPropertyStore, SHGetPropertyStoreFromParsingName};
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::{ASFW_ANY, AllowSetForegroundWindow, PostMessageW, SW_SHOWNORMAL, WM_APP};
use windows_core::{GUID, HSTRING, Interface, PCWSTR, PWSTR};

/// What was asked about an app is there.
pub const WM_JUMP: u32 = WM_APP + 31;
const TASKS: usize = 4;
const LAST: usize = 4;

/// One thing an app offers: a shortcut as Windows stores it, or a file.
#[derive(Clone, Debug, PartialEq)]
pub enum To {
    Link(Vec<u8>),
    File(String),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Way {
    pub name: String,
    pub to: To,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Jump {
    pub tasks: Vec<Way>,
    pub last: Vec<Way>,
}

/// The app a question is about, and the window that waits for the answer.
struct Ask {
    path: String,
    start: Start,
    window: isize,
    to: isize,
}

static FOUND: Mutex<Vec<(String, Jump)>> = Mutex::new(Vec::new());

/// Asks on a thread of its own. `window`: one of the app's, if it has any.
pub fn ask(path: &str, start: &Start, window: isize, to: HWND) {
    static ASKS: OnceLock<Sender<Ask>> = OnceLock::new();
    let asks = ASKS.get_or_init(|| {
        let (send, get) = channel::<Ask>();
        let _ = std::thread::Builder::new().name("jump".into()).spawn(move || {
            // SAFETY: COM for as long as this thread lives.
            let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
            for a in get {
                let jump = read(&a.path, &a.start, a.window);
                if let Ok(mut f) = FOUND.lock() {
                    if f.len() >= 64 {
                        f.remove(0);
                    }
                    f.push((a.path, jump));
                }
                // SAFETY: a post without pointers to a window that may be gone.
                let _ = unsafe { PostMessageW(Some(HWND(a.to as _)), WM_JUMP, WPARAM(0), LPARAM(0)) };
            }
        });
        send
    });
    let _ = asks.send(Ask { path: path.into(), start: start.clone(), window, to: to.0 as isize });
}

pub fn take() -> Vec<(String, Jump)> {
    FOUND.lock().map(|mut f| std::mem::take(&mut *f)).unwrap_or_default()
}

/// Does it, on a short thread.
pub fn go(way: &Way, start: &Start) {
    // SAFETY: what starts may come to the front.
    let _ = unsafe { AllowSetForegroundWindow(ASFW_ANY) };
    let link = match &way.to {
        To::File(f) => return crate::open::start(&Start::Path(f.clone())),
        To::Link(l) => l.clone(),
    };
    let app = if let Start::Id(id) = start { Some(id.clone()) } else { None };
    std::thread::spawn(move || {
        // SAFETY: COM for this short thread, which ends with it.
        let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
        let _ = follow(&link, app.as_deref());
    });
}

fn text(read: impl FnOnce(&mut [u16]) -> windows_core::Result<()>) -> String {
    let mut buf = vec![0u16; 4096];
    if read(&mut buf).is_err() {
        return String::new();
    }
    String::from_utf16_lossy(&buf[..buf.iter().position(|c| *c == 0).unwrap_or(0)])
}

fn loaded(link: &[u8]) -> windows_core::Result<IShellLinkW> {
    // SAFETY: a stream over a copy of the bytes, read by the shell's own loader.
    unsafe {
        let shell: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
        let stream = SHCreateMemStream(Some(link)).ok_or_else(windows_core::Error::from_thread)?;
        shell.cast::<IPersistStream>()?.Load(&stream)?;
        Ok(shell)
    }
}

/// The file a shortcut leads to.
pub fn target(link: &[u8]) -> Option<String> {
    let link = loaded(link).ok()?;
    // SAFETY: a read of a live shortcut into a buffer.
    Some(text(|b| unsafe { link.GetPath(b, std::ptr::null_mut(), 0) })).filter(|p| !p.is_empty())
}

/// Starts what a shortcut leads to. `app`: the packaged app it belongs to.
fn follow(link: &[u8], app: Option<&str>) -> windows_core::Result<()> {
    let link = loaded(link)?;
    // SAFETY: reads of a live shortcut into buffers; its list is given back.
    unsafe {
        let told = text(|b| link.GetArguments(b));
        let dir = text(|b| link.GetWorkingDirectory(b));
        let path = text(|b| link.GetPath(b, std::ptr::null_mut(), 0));
        if path.is_empty()
            && let Some(id) = property(&link.cast()?, &PKEY_AppUserModel_ID).or_else(|| app.map(str::to_string))
        {
            let run: IApplicationActivationManager = CoCreateInstance(&ApplicationActivationManager, None, CLSCTX_LOCAL_SERVER)?;
            run.ActivateApplication(&HSTRING::from(id), &HSTRING::from(told), AO_NONE)?;
            return Ok(());
        }
        let ids = link.GetIDList()?;
        let (told, dir) = (HSTRING::from(told), HSTRING::from(dir));
        let mut sei = SHELLEXECUTEINFOW {
            cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
            fMask: SEE_MASK_IDLIST | SEE_MASK_FLAG_NO_UI | SEE_MASK_NOASYNC,
            lpIDList: ids.cast(),
            lpParameters: PCWSTR(told.as_ptr()),
            lpDirectory: PCWSTR(dir.as_ptr()),
            nShow: SW_SHOWNORMAL.0,
            ..Default::default()
        };
        let ran = ShellExecuteExW(&mut sei);
        CoTaskMemFree(Some(ids.cast()));
        ran
    }
}

fn property(store: &IPropertyStore, key: &PROPERTYKEY) -> Option<String> {
    // SAFETY: a value read from a live store, copied and given back.
    let s = unsafe {
        let v = store.GetValue(key).ok()?;
        let p: PWSTR = windows::Win32::System::Com::StructuredStorage::PropVariantToStringAlloc(&v).ok()?;
        let s = p.to_string().ok();
        CoTaskMemFree(Some(p.0.cast()));
        s?
    };
    (!s.is_empty()).then_some(s)
}

fn way(link: &[u8]) -> Option<Way> {
    let shell = loaded(link).ok()?;
    let store: IPropertyStore = shell.cast().ok()?;
    // SAFETY: as above.
    let line = unsafe { store.GetValue(&PKEY_AppUserModel_IsDestListSeparator) }.ok().and_then(|v| bool::try_from(&v).ok()).unwrap_or(false);
    if line {
        return None;
    }
    let mut name = property(&store, &PKEY_Title).unwrap_or_default();
    if name.starts_with('@') {
        // SAFETY: a string of a program's own, into a buffer.
        name = text(|b| unsafe { SHLoadIndirectString(&HSTRING::from(name.as_str()), b, None) });
    }
    if name.is_empty() {
        // SAFETY: as above.
        let path = text(|b| unsafe { shell.GetPath(b, std::ptr::null_mut(), 0) });
        name = Path::new(&path).file_stem()?.to_string_lossy().into_owned();
    }
    Some(Way { name: name.trim().to_string(), to: To::Link(link.to_vec()) })
}

/// The ids Windows may know an app by, the surest first.
fn ids(path: &str, start: &Start, window: isize) -> Vec<String> {
    let mut out = Vec::new();
    if window != 0 {
        out.extend(shelldata::items::window_app_id(HWND(window as _)));
    }
    match start {
        Start::Id(id) => out.push(id.clone()),
        Start::Path(p) => {
            // SAFETY: opens a shortcut's properties for reading.
            out.extend(unsafe { SHGetPropertyStoreFromParsingName::<_, _, IPropertyStore>(&HSTRING::from(p.as_str()), None, GPS_DEFAULT) }.ok().and_then(|s| property(&s, &PKEY_AppUserModel_ID)));
        }
    }
    out.extend(by_path(path));
    out.dedup();
    out
}

/// An app that says nothing is known by its path, from a known folder on where it is in one.
pub fn by_path(path: &str) -> Vec<String> {
    if !path.to_lowercase().ends_with(".exe") {
        return Vec::new();
    }
    let known = [&FOLDERID_ProgramFilesX64, &FOLDERID_ProgramFilesX86, &FOLDERID_System, &FOLDERID_Windows];
    let short = known.into_iter().find_map(|id: &GUID| {
        let dir = crate::files::known(id)?;
        let rest = path.get(dir.len()..).filter(|r| r.starts_with('\\') && path[..dir.len()].eq_ignore_ascii_case(&dir))?;
        Some(format!("{{{id:?}}}{rest}"))
    });
    short.into_iter().chain([path.to_string()]).collect()
}

/// The name of the file Windows keeps for an app: a checksum of its id.
fn sum(id: &str) -> u64 {
    let mut c = u64::MAX;
    for b in id.to_uppercase().encode_utf16().flat_map(u16::to_le_bytes) {
        c ^= u64::from(b);
        for _ in 0..8 {
            c = if c & 1 == 1 { c >> 1 ^ 0x92C6_4265_D321_39A4 } else { c >> 1 };
        }
    }
    c
}

fn read(path: &str, start: &Start, window: isize) -> Jump {
    let mut jump = Jump::default();
    let ids = ids(path, start, window);
    let dir = std::env::var("APPDATA").unwrap_or_default() + r"\Microsoft\Windows\Recent\CustomDestinations";
    for id in &ids {
        let Ok(data) = std::fs::read(format!(r"{dir}\{:x}.customDestinations-ms", sum(id))) else { continue };
        let (tasks, own) = parse(&data).unwrap_or_default();
        jump.tasks = tasks.iter().filter_map(|l| way(l)).take(TASKS).collect();
        jump.last = own.iter().filter_map(|l| way(l)).take(LAST).collect();
        break;
    }
    // Windows lets its user turn off what was opened last.
    if jump.last.is_empty() && crate::settings::number(crate::settings::ADVANCED, "Start_TrackDocs") != Some(0) {
        jump.last = ids.iter().map(|id| recent(id)).find(|l| !l.is_empty()).unwrap_or_default();
    }
    jump
}

/// The files opened with it, the newest first.
fn recent(id: &str) -> Vec<Way> {
    let name = |i: &IShellItem, how| {
        // SAFETY: a name copied, then given back.
        unsafe {
            let p: PWSTR = i.GetDisplayName(how).ok()?;
            let s = p.to_string().ok();
            CoTaskMemFree(Some(p.0.cast()));
            s
        }
    };
    // SAFETY: COM calls on this thread; what they give is let go of.
    let items = unsafe {
        let Ok(lists) = CoCreateInstance::<_, IApplicationDocumentLists>(&ApplicationDocumentLists, None, CLSCTX_INPROC_SERVER) else { return Vec::new() };
        if lists.SetAppID(&HSTRING::from(id)).is_err() {
            return Vec::new();
        }
        let Ok(all) = lists.GetList::<IObjectArray>(ADLT_RECENT, 12) else { return Vec::new() };
        (0..all.GetCount().unwrap_or(0)).filter_map(|i| all.GetAt::<IShellItem>(i).ok()).collect::<Vec<_>>()
    };
    let file = |i: &IShellItem| Some(Way { name: name(i, SIGDN_NORMALDISPLAY)?, to: To::File(name(i, SIGDN_FILESYSPATH)?) });
    items.iter().filter_map(file).filter(|w| matches!(&w.to, To::File(f) if Path::new(f).exists())).take(LAST).collect()
}

/// The shortcuts of the tasks, and of the first list the app made itself. The file is a head
/// (version 2, how many lists, 0) and its lists: 0, a name and shortcuts; 1 and a number for one of
/// Windows' own; 2 and shortcuts for the tasks. Each ends with a mark.
fn parse(data: &[u8]) -> Option<(Vec<Vec<u8>>, Vec<Vec<u8>>)> {
    let mut at = 0;
    let number = |at: &mut usize| {
        let b = data.get(*at..*at + 4)?;
        *at += 4;
        Some(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    };
    let (_, lists, _) = (number(&mut at)?, number(&mut at)?, number(&mut at)?);
    let (mut tasks, mut own) = (Vec::new(), Vec::new());
    for _ in 0..lists.min(16) {
        let kind = number(&mut at)?;
        if kind == 1 {
            number(&mut at)?;
        } else {
            if kind == 0 {
                let n = data.get(at..at + 2)?;
                at += 2 + 2 * usize::from(u16::from_le_bytes([n[0], n[1]]));
            }
            let mut links = Vec::new();
            for _ in 0..number(&mut at)?.min(200) {
                // Its class, then the shortcut.
                at += 16;
                let n = long(data.get(at..)?)?;
                links.push(data[at..at + n].to_vec());
                at += n;
            }
            if kind == 2 {
                tasks = links;
            } else if own.is_empty() {
                own = links;
            }
        }
        if number(&mut at)? != 0xBABF_FBAB {
            return None;
        }
    }
    Some((tasks, own))
}

/// How long the shortcut at the start of `d` is: a head, an optional list of ids, an optional
/// place, strings and blocks up to an empty one, as Microsoft's MS-SHLLINK tells.
fn long(d: &[u8]) -> Option<usize> {
    let two = |at: usize| Some(usize::from(u16::from_le_bytes([*d.get(at)?, *d.get(at + 1)?])));
    let four = |at: usize| Some(two(at)? | two(at + 2)? << 16);
    let flags = four(20)?;
    let mut at = four(0)?;
    if flags & 1 != 0 {
        at += 2 + two(at)?;
    }
    if flags & 2 != 0 {
        at += four(at)?;
    }
    for bit in 2..7 {
        if flags >> bit & 1 != 0 {
            at += 2 + two(at)? * if flags & 0x80 != 0 { 2 } else { 1 };
        }
    }
    loop {
        let n = four(at)?;
        if n < 4 {
            at += 4;
            return (at <= d.len()).then_some(at);
        }
        at += n;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_list_that_breaks_off_is_no_harm() {
        assert_eq!(parse(&[]), None);
        assert_eq!(parse(&[2, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 2, 0, 0, 0, 9, 0, 0, 0, 1]), None);
        assert_eq!(long(&[0x4c, 0, 0, 0]), None);
    }

    #[test]
    fn the_checksum_is_the_one_windows_uses() {
        // Known from forensics tables of jump list names.
        assert_eq!(format!("{:x}", sum("Microsoft.Windows.Explorer")), "f01b4d95cf55d32a");
    }

    /// Prints what the lists on this PC hold.
    #[test]
    #[ignore = "reads this user's jump lists"]
    fn lists_here() {
        let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
        let dir = std::env::var("APPDATA").unwrap() + r"\Microsoft\Windows\Recent\CustomDestinations";
        let (mut good, mut bad) = (0, 0);
        for f in std::fs::read_dir(dir).unwrap().flatten() {
            match parse(&std::fs::read(f.path()).unwrap()) {
                Some((t, o)) => {
                    good += 1;
                    let named = t.iter().filter_map(|l| way(l)).count();
                    println!("{:?}: {} tasks, {named} named, {} of its own", f.file_name(), t.len(), o.len());
                }
                None => {
                    bad += 1;
                    println!("{:?}: not read, {} bytes", f.file_name(), f.metadata().unwrap().len());
                }
            }
        }
        println!("{good} read, {bad} not");
    }
}

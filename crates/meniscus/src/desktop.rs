//! Explorer-backed commands for the standalone preview. Meniscus owns the icon grid,
//! its visibility, sorting and Recycle Bin lock.

use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::System::Com::{CLSCTX_ALL, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx, CoUninitialize, IServiceProvider};
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows_core::{GUID, HSTRING, Interface, PCSTR, Result, w};

/// What a row of the menu does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Do {
    Refresh,
    Paste,
    PasteLink,
    Terminal,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct State {
    pub paste: bool,
    /// The same as links to what was copied.
    pub link: bool,
}

pub fn now() -> State {
    // Plain queries, always up to date.
    State { paste: crate::fileops::ready(), link: crate::fileops::files() }
}

/// The user's desktop folder.
pub fn folder() -> Option<String> {
    // SAFETY: the path is copied, then freed.
    unsafe {
        let p = SHGetKnownFolderPath(&FOLDERID_Desktop, KF_FLAG_DEFAULT, None).ok()?;
        let s = p.to_string().ok();
        windows::Win32::System::Com::CoTaskMemFree(Some(p.0.cast()));
        s
    }
}

/// A number for what can be seen of a folder: its names, and when its pictures were written. A file that only grows,
/// as one that is being downloaded, changes nothing.
fn looks(folder: &str) -> u64 {
    use std::hash::{DefaultHasher, Hash, Hasher};
    let mut all: Vec<_> = std::fs::read_dir(folder)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| {
            let name = e.file_name();
            let shows = name.to_string_lossy().rsplit_once('.').is_some_and(|(_, end)| crate::viewer::known(&end.to_lowercase()));
            let written = e.metadata().ok().filter(|_| shows).and_then(|m| m.modified().ok());
            (name, written)
        })
        .collect();
    all.sort();
    let mut h = DefaultHasher::new();
    all.hash(&mut h);
    h.finish()
}

/// Posts `msg` whenever something comes to or leaves the user's desktop folder.
pub fn watch(target: &'static std::sync::atomic::AtomicIsize, msg: u32) {
    use std::sync::atomic::Ordering::Relaxed;
    use windows::Win32::Storage::FileSystem::*;
    use windows::Win32::System::Threading::{INFINITE, WaitForSingleObject};
    static STARTED: std::sync::Once = std::sync::Once::new();
    let Some(folder) = folder() else { return };
    STARTED.call_once(|| {
        let _ = std::thread::Builder::new().name("desktop".into()).spawn(move || {
            // SAFETY: a wait on a handle of this thread, for as long as the program runs.
            unsafe {
                let Ok(h) = FindFirstChangeNotificationW(&HSTRING::from(&folder), false, FILE_NOTIFY_CHANGE_FILE_NAME | FILE_NOTIFY_CHANGE_DIR_NAME | FILE_NOTIFY_CHANGE_LAST_WRITE) else { return };
                let mut was = looks(&folder);
                loop {
                    WaitForSingleObject(h, INFINITE);
                    // Several changes at once are one.
                    std::thread::sleep(std::time::Duration::from_millis(250));
                    if FindNextChangeNotification(h).is_err() {
                        break;
                    }
                    let new = looks(&folder);
                    let same = std::mem::replace(&mut was, new) == new;
                    let to = target.load(Relaxed);
                    if to != 0 && !same {
                        let _ = PostMessageW(Some(HWND(to as _)), msg, WPARAM(0), LPARAM(0));
                    }
                }
            }
        });
    });
}

/// The view of the desktop in Explorer.
fn view() -> Result<IShellView> {
    const SID_BROWSER: GUID = GUID::from_u128(0x4c96be40_915c_11cf_99d3_00aa004ae837);
    // SAFETY: COM calls of this thread, which entered an apartment.
    unsafe {
        let all: IShellWindows = CoCreateInstance(&ShellWindows, None, CLSCTX_ALL)?;
        let mut hwnd = 0;
        let desk = all.FindWindowSW(&VARIANT::from(0), &VARIANT::default(), SWC_DESKTOP, &mut hwnd, SWFO_NEEDDISPATCH)?;
        let browser: IShellBrowser = desk.cast::<IServiceProvider>()?.QueryService(&SID_BROWSER)?;
        browser.QueryActiveShellView()
    }
}

fn apply(what: Do) -> Result<()> {
    // SAFETY: as above.
    unsafe {
        match what {
            Do::Refresh => view()?.Refresh(),
            Do::Paste => {
                if let Some(to) = crate::files::known(&FOLDERID_Desktop) {
                    crate::fileops::run(crate::fileops::File::Paste(to), Vec::new());
                }
                Ok(())
            }
            Do::PasteLink => {
                let folder: IShellItem = SHGetKnownFolderItem(&FOLDERID_Desktop, KF_FLAG_DEFAULT, None)?;
                let menu: IContextMenu = folder.BindToHandler(None, &BHID_SFUIObject)?;
                let popup = CreatePopupMenu()?;
                let _ = menu.QueryContextMenu(popup, 0, 1, 0x7fff, CMF_NORMAL);
                let verb = PCSTR(c"pastelink".as_ptr().cast());
                let info = CMINVOKECOMMANDINFO { cbSize: size_of::<CMINVOKECOMMANDINFO>() as u32, fMask: SEE_MASK_NOASYNC, lpVerb: verb, nShow: SW_SHOWNORMAL.0, ..Default::default() };
                let done = menu.InvokeCommand(&info);
                let _ = DestroyMenu(popup);
                done
            }
            Do::Terminal => {
                let folder = SHGetKnownFolderPath(&FOLDERID_Desktop, KF_FLAG_DEFAULT, None)?;
                let place = folder.to_string().unwrap_or_default();
                windows::Win32::System::Com::CoTaskMemFree(Some(folder.0.cast()));
                for (exe, how) in [(w!("wt.exe"), HSTRING::from(format!("-d \"{place}\""))), (w!("powershell.exe"), HSTRING::new())] {
                    if ShellExecuteW(None, w!("open"), exe, &how, &HSTRING::from(&place), SW_SHOWNORMAL).0 as isize > 32 {
                        break;
                    }
                }
                Ok(())
            }
        }
    }
}

/// Does it, then posts `msg`.
pub fn run(what: Do, hwnd: HWND, msg: u32) {
    let to = hwnd.0 as isize;
    std::thread::spawn(move || {
        // SAFETY: COM for this thread only, balanced below; then a post without pointers.
        unsafe {
            let com = CoInitializeEx(None, COINIT_APARTMENTTHREADED).is_ok();
            let _ = apply(what);
            if com {
                CoUninitialize();
            }
            let _ = PostMessageW(Some(HWND(to as _)), msg, WPARAM(0), LPARAM(0));
        }
    });
}

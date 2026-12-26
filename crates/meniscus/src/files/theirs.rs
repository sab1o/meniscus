//! Folders that other programs have Windows open: "show in folder", `explorer.exe`, links. Windows opens
//! its own window for them and tells the program that it worked; that window is kept from sight, and ours
//! opens in its place, with the same files chosen. Whatever goes wrong on the way, theirs is seen again.
//!
//! Taking the folder before Windows has a window of its own does not do: it waits 20 seconds for one then,
//! and tells the program that the folder could not be shown.

use std::time::{Duration, Instant};
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, WPARAM};
use windows::Win32::System::Com::{CLSCTX_LOCAL_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, IServiceProvider};
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::UI::Shell::{IFolderView2, IShellBrowser, IShellItem, IShellItemArray, IShellWindows, IWebBrowser2, SID_STopLevelBrowser, SIGDN_FILESYSPATH, ShellWindows};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows_core::{Interface, w};

/// The class of Windows' folder windows.
const CLASS: &str = "CabinetWClass";
/// So long it may take until it says which folder it shows.
const READS: Duration = Duration::from_millis(2500);
/// The files come after the folder. One that chooses none is waited for this long.
const CHOOSES: Duration = Duration::from_millis(150);
/// So long ours may take to come up before theirs is seen after all.
const COMES: Duration = Duration::from_millis(4000);

/// Keeps a window of another program from sight while this is there.
struct Unseen(HWND, isize);

impl Unseen {
    fn new(h: HWND) -> Self {
        // SAFETY: styles of a window that may be gone: then nothing happens.
        unsafe {
            let had = GetWindowLongPtrW(h, GWL_EXSTYLE);
            SetWindowLongPtrW(h, GWL_EXSTYLE, had | WS_EX_LAYERED.0 as isize);
            let _ = SetLayeredWindowAttributes(h, COLORREF(0), 0, LWA_ALPHA);
            Self(h, had)
        }
    }
}

impl Drop for Unseen {
    fn drop(&mut self) {
        // SAFETY: as above.
        unsafe {
            let _ = SetLayeredWindowAttributes(self.0, COLORREF(0), 255, LWA_ALPHA);
            SetWindowLongPtrW(self.0, GWL_EXSTYLE, self.1);
        }
    }
}

/// A window came up. Called as Windows tells of it, before there is anything in it. Each folder may have an
/// Explorer of its own, so it goes by the class.
pub fn came(h: HWND) {
    let mut class = [0u16; 32];
    // SAFETY: a query into a local buffer.
    let n = unsafe { GetClassNameW(h, &mut class) }.max(0) as usize;
    if String::from_utf16_lossy(&class[..n]) != CLASS || !crate::config::Config::load().ours {
        return;
    }
    let unseen = Unseen::new(h);
    let (h, had) = (h.0 as isize, unseen.1);
    std::mem::forget(unseen);
    std::thread::spawn(move || {
        let unseen = Unseen(HWND(h as _), had);
        // SAFETY: an apartment of this thread; everything of it is dropped before it closes.
        let com = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }.is_ok();
        let took = instead(unseen.0);
        if com {
            // SAFETY: opened above.
            unsafe { CoUninitialize() };
        }
        if took {
            // SAFETY: a post without pointers. It goes unseen.
            let _ = unsafe { PostMessageW(Some(unseen.0), WM_CLOSE, WPARAM(0), LPARAM(0)) };
            std::mem::forget(unseen);
        }
    });
}

/// Opens in ours what this window shows. False if it is nothing for ours, or ours did not come.
fn instead(h: HWND) -> bool {
    let since = Instant::now();
    let Some(view) = until(READS, || view(h)) else { return false };
    let Some(folder) = until(READS.saturating_sub(since.elapsed()), || path(&view)) else { return false };
    if !std::path::Path::new(&folder).is_dir() {
        return false;
    }
    let chosen = until(CHOOSES, || Some(chosen(&view)).filter(|c| !c.is_empty())).unwrap_or_default();
    let before = ours();
    // The window that opens is to be in front.
    crate::window::may_front();
    match chosen.first() {
        Some(one) => super::open(&["--select", one]),
        None => super::open(&[&folder]),
    }
    let came = until(COMES, || ours().into_iter().find(|w| !before.contains(w))).is_some();
    crate::stay::note(&format!("folders: one of Windows' taken over: {came}, chosen {}, after {} ms", chosen.len(), since.elapsed().as_millis()));
    came
}

/// What `get` gives, asked again until it does or the time is over.
fn until<T>(most: Duration, mut get: impl FnMut() -> Option<T>) -> Option<T> {
    let began = Instant::now();
    loop {
        if let Some(t) = get() {
            return Some(t);
        }
        if began.elapsed() >= most {
            return None;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// Our windows of files that are seen.
fn ours() -> Vec<isize> {
    let (mut all, mut after) = (Vec::new(), None);
    // SAFETY: lookups by class.
    unsafe {
        while let Ok(h) = FindWindowExW(None, after, w!("meniscus.Files"), None) {
            if IsWindowVisible(h).as_bool() {
                all.push(h.0 as isize);
            }
            after = Some(h);
        }
    }
    all
}

/// What a folder window of Windows shows, once it is listed.
fn view(h: HWND) -> Option<IFolderView2> {
    // SAFETY: calls to objects of Explorer, which tell when there is nothing.
    unsafe {
        let all: IShellWindows = CoCreateInstance(&ShellWindows, None, CLSCTX_LOCAL_SERVER).ok()?;
        let one = (0..all.Count().ok()?).filter_map(|i| all.Item(&VARIANT::from(i)).ok()?.cast::<IWebBrowser2>().ok()).find(|b| b.HWND().is_ok_and(|w| w.0 == h.0 as isize))?;
        let browser: IShellBrowser = one.cast::<IServiceProvider>().ok()?.QueryService(&SID_STopLevelBrowser).ok()?;
        browser.QueryActiveShellView().ok()?.cast().ok()
    }
}

fn name(item: &IShellItem) -> Option<String> {
    // SAFETY: the string is copied, then given back.
    unsafe {
        let p = item.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
        let s = p.to_string().ok();
        CoTaskMemFree(Some(p.0.cast()));
        s
    }
}

/// The folder on a disk. What is none, like "This PC", stays with Windows.
fn path(view: &IFolderView2) -> Option<String> {
    // SAFETY: as in `view`.
    name(&unsafe { view.GetFolder::<IShellItem>() }.ok()?)
}

fn chosen(view: &IFolderView2) -> Vec<String> {
    // SAFETY: as in `view`.
    unsafe {
        let Ok(all) = view.GetSelection(false) else { return Vec::new() };
        let all: IShellItemArray = all;
        (0..all.GetCount().unwrap_or(0)).filter_map(|i| name(&all.GetItemAt(i).ok()?)).collect()
    }
}

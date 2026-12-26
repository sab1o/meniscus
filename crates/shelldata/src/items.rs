//! What is behind a window, a process or an app id.

use windows::Win32::Foundation::{ERROR_INSUFFICIENT_BUFFER, ERROR_SUCCESS, HANDLE, HWND};
use windows::Win32::Graphics::Dwm::{DWMWA_CLOAKED, DwmGetWindowAttribute};
use windows::Win32::Storage::EnhancedStorage::{PKEY_AppUserModel_ID, PKEY_Link_TargetParsingPath};
use windows::Win32::Storage::FileSystem::QueryDosDeviceW;
use windows::Win32::Storage::Packaging::Appx::GetApplicationUserModelId;
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::System::Com::StructuredStorage::PropVariantToStringAlloc;
use windows::Win32::System::Threading::*;
use windows::Win32::UI::Shell::PropertiesSystem::{IPropertyStore, SHGetPropertyStoreForWindow};
use windows::Win32::UI::Shell::{FOLDERID_AppsFolder, IShellItem, IShellItem2, KF_FLAG_DEFAULT, SHCreateItemInKnownFolder};
use windows_core::{HSTRING, Owned, PWSTR};

/// Makes a text Windows handed out our own. None where it is empty or cannot be read.
///
/// # Safety
/// `from` is null or a text that ends with a zero and is the caller's to free with `CoTaskMemFree`.
pub unsafe fn taken(from: PWSTR) -> Option<String> {
    if from.is_null() {
        return None;
    }
    // SAFETY: as above; it is not used after it was freed.
    unsafe {
        let text = from.to_string();
        CoTaskMemFree(Some(from.0.cast()));
        text.ok().filter(|t| !t.is_empty())
    }
}

/// The program behind an item of Windows' list of apps, in small letters, where it is a file.
pub fn link_target(item: &IShellItem2) -> Option<String> {
    // SAFETY: the text is ours.
    let path = unsafe { taken(item.GetString(&PKEY_Link_TargetParsingPath).ok()?) }?;
    std::path::Path::new(&path).is_absolute().then(|| path.to_lowercase())
}

/// The app id a window carries itself. Asks its process.
pub fn window_app_id(hwnd: HWND) -> Option<String> {
    // SAFETY: a window that is gone gives an error; the text is ours.
    unsafe {
        let store: IPropertyStore = SHGetPropertyStoreForWindow(hwnd).ok()?;
        taken(PropVariantToStringAlloc(&store.GetValue(&PKEY_AppUserModel_ID).ok()?).ok()?)
    }
}

/// With the least right there is: enough for programs that run as administrator too.
fn process(pid: u32) -> Option<Owned<HANDLE>> {
    // SAFETY: the handle is ours to close.
    unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok().map(|h| Owned::new(h)) }
}

/// The app id of a process that came out of a package.
pub fn process_app_id(pid: u32) -> Option<String> {
    let process = process(pid)?;
    // Ids are 130 letters at most.
    let mut id = [0u16; 256];
    let mut n = id.len() as u32;
    // SAFETY: Windows is told how much room there is.
    let asked = unsafe { GetApplicationUserModelId(*process, &mut n, Some(PWSTR(id.as_mut_ptr()))) };
    // The number counts the zero at the end.
    (asked == ERROR_SUCCESS && n > 1).then(|| String::from_utf16_lossy(&id[..n as usize - 1]))
}

pub fn process_path(pid: u32) -> Option<String> {
    let Some(process) = process(pid) else { return guarded_path(pid) };
    let ask = |room: &mut [u16]| {
        let mut n = room.len() as u32;
        // SAFETY: Windows is told how much room there is, and says how much it used.
        unsafe { QueryFullProcessImageNameW(*process, PROCESS_NAME_WIN32, PWSTR(room.as_mut_ptr()), &mut n) }?;
        Ok::<_, windows_core::Error>(String::from_utf16_lossy(&room[..n as usize]))
    };
    match ask(&mut [0; 1024]) {
        Err(e) if e.code() == ERROR_INSUFFICIENT_BUFFER.to_hresult() => ask(&mut vec![0; 1 << 15]).ok(),
        path => path.ok(),
    }
}

#[link(name = "ntdll")]
unsafe extern "system" {
    fn NtQuerySystemInformation(class: i32, info: *mut core::ffi::c_void, len: u32, ret: *mut u32) -> i32;
}

/// The same for a program that lets nobody ask itself, as the one that asks for an administrator: Windows tells it.
fn guarded_path(pid: u32) -> Option<String> {
    const PROCESS_ID: i32 = 88;
    #[repr(C)]
    struct Asked {
        pid: usize,
        len: u16,
        most: u16,
        text: *mut u16,
    }
    let mut room = vec![0u16; 1024];
    let mut asked = Asked { pid: pid as usize, len: 0, most: (room.len() * 2) as u16, text: room.as_mut_ptr() };
    // SAFETY: Windows is told how much room there is; both outlive the call.
    let done = unsafe { NtQuerySystemInformation(PROCESS_ID, (&raw mut asked).cast(), size_of::<Asked>() as u32, std::ptr::null_mut()) };
    let path = String::from_utf16_lossy(room.get(..usize::from(asked.len) / 2)?);
    if pid == 0 || done != 0 || path.is_empty() {
        return None;
    }
    // It names the disk, not its letter.
    (b'A'..=b'Z').find_map(|letter| {
        let drive = format!("{}:", char::from(letter));
        let mut disk = [0u16; 256];
        // SAFETY: the name outlives the call, and Windows is told how much room there is.
        let n = unsafe { QueryDosDeviceW(&HSTRING::from(&drive), Some(&mut disk)) } as usize;
        let disk = String::from_utf16_lossy(disk[..n].split(|c| *c == 0).next()?);
        let rest = path.strip_prefix(&disk).filter(|r| !disk.is_empty() && r.starts_with('\\'))?;
        Some(drive + rest)
    })
}

/// An app of Windows' list by its id.
pub fn apps_folder_item(aumid: &str) -> Option<IShellItem> {
    // SAFETY: the name outlives the call.
    unsafe { SHCreateItemInKnownFolder(&FOLDERID_AppsFolder, KF_FLAG_DEFAULT, &HSTRING::from(aumid)).ok() }
}

/// There, but not to be seen: on another desktop, or an app that sleeps.
pub fn is_cloaked(hwnd: HWND) -> bool {
    let mut cloaked = 0u32;
    // SAFETY: the answer goes into a local of the size given.
    let _ = unsafe { DwmGetWindowAttribute(hwnd, DWMWA_CLOAKED, (&raw mut cloaked).cast(), size_of::<u32>() as u32) };
    cloaked != 0
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Programs of Windows itself, by MENISCUS_PID, separated by commas.
    #[test]
    #[ignore = "a look: takes the numbers of processes"]
    fn guarded_ones() {
        for pid in std::env::var("MENISCUS_PID").unwrap().split(',').map(|p| p.parse().unwrap()) {
            println!("{pid}: opened {}, {:?}", process(pid).is_some(), process_path(pid));
        }
    }

    #[test]
    fn a_process_is_known_by_its_file() {
        let own = std::env::current_exe().unwrap();
        assert!(process_path(std::process::id()).unwrap().eq_ignore_ascii_case(&own.to_string_lossy()));
        assert!(guarded_path(std::process::id()).unwrap().eq_ignore_ascii_case(&own.to_string_lossy()));
        assert_eq!((process_path(0), guarded_path(0), guarded_path(3)), (None, None, None));
        assert_eq!(process_app_id(std::process::id()), None);
    }

    #[test]
    fn no_window_has_nothing() {
        assert!(!is_cloaked(HWND::default()));
        assert_eq!(window_app_id(HWND::default()), None);
    }
}

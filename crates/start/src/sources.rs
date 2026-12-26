//! What Meniscus takes from Windows for its search and its lines: settings pages, variables, the clipboard, and
//! starting something.

use crate::settings;
use std::collections::HashSet;
use std::path::Path;
use windows::Win32::Foundation::{GlobalFree, HANDLE, HGLOBAL, HWND};
use windows::Win32::System::DataExchange::*;
use windows::Win32::System::Memory::*;
use windows::Win32::System::Ole::CF_UNICODETEXT;
use windows::Win32::System::Threading::GetProcessId;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
use windows_core::{HSTRING, Owned, PCWSTR};

/// A page of Windows' Settings.
pub struct Setting {
    pub name: String,
    pub link: String,
    pub keywords: Vec<String>,
}

/// All of them, in the language of Windows. Slow.
pub fn load_settings() -> Vec<Setting> {
    let windows = std::env::var("WINDIR").unwrap_or_else(|_| r"C:\Windows".into());
    let folder = Path::new(&windows).join(r"ImmersiveControlPanel\Settings");
    let mut files: Vec<_> = std::fs::read_dir(folder).into_iter().flatten().flatten().map(|f| f.path()).filter(|f| lists_settings(f)).collect();
    files.sort();
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for file in files {
        let Ok(bytes) = std::fs::read(file) else { continue };
        for page in settings::pages(&text(bytes)) {
            let Some(name) = said(&page.name) else { continue };
            if seen.insert((name.to_ascii_lowercase(), page.link.clone())) {
                let keywords = page.keywords.iter().filter_map(|k| said(k)).flat_map(|k| parts(&k)).collect();
                out.push(Setting { name, link: page.link, keywords });
            }
        }
    }
    out
}

fn lists_settings(file: &Path) -> bool {
    let name = file.file_name().unwrap_or_default().to_string_lossy().to_lowercase();
    name.starts_with("allsystemsettings") && name.ends_with(".xml")
}

fn text(bytes: Vec<u8>) -> String {
    match bytes.strip_prefix(&[0xff, 0xfe]) {
        Some(wide) => String::from_utf16_lossy(&wide.as_chunks().0.iter().map(|&c| u16::from_le_bytes(c)).collect::<Vec<_>>()),
        None => String::from_utf8_lossy(bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&bytes)).into_owned(),
    }
}

/// What such a list says. Most of its texts only tell where the text in the user's language is.
fn said(text: &str) -> Option<String> {
    if !text.starts_with('@') {
        return Some(text.to_string()).filter(|t| !t.is_empty());
    }
    let mut out = [0u16; 2048];
    // SAFETY: the name outlives the call; Windows is told how much room there is.
    unsafe { SHLoadIndirectString(&HSTRING::from(expand_env(text)), &mut out, None) }.ok()?;
    let n = out.iter().position(|&c| c == 0).unwrap_or(out.len());
    let out = String::from_utf16_lossy(&out[..n]).trim().to_string();
    (!out.is_empty()).then_some(out)
}

fn parts(list: &str) -> Vec<String> {
    list.split(';').map(str::trim).filter(|k| !k.is_empty()).map(str::to_string).collect()
}

/// Puts the values of variables in the place of their `%names%`. One that is not known stays as it is written.
pub fn expand_env(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some((before, after)) = rest.split_once('%') {
        out.push_str(before);
        let known = after.split_once('%').and_then(|(name, after)| Some((std::env::var(name).ok()?, after)));
        if let Some((value, after)) = known {
            out.push_str(&value);
            rest = after;
        } else {
            // The next sign may be the first one of a name.
            out.push('%');
            rest = after;
        }
    }
    out + rest
}

/// Starts what it is told to, without a word from Windows where that fails. Gives the process, or 0.
///
/// # Safety
/// All that `what` points to is there until this returns.
pub(crate) unsafe fn execute(mut what: SHELLEXECUTEINFOW) -> windows_core::Result<u32> {
    what.cbSize = size_of::<SHELLEXECUTEINFOW>() as u32;
    // The threads that come here often end right after, and have no loop for messages: hence not later.
    what.fMask |= SEE_MASK_FLAG_NO_UI | SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC;
    what.nShow = SW_SHOWNORMAL.0;
    // SAFETY: as above; the process's handle is ours to close.
    unsafe {
        ShellExecuteExW(&mut what)?;
        Ok(if what.hProcess.is_invalid() { 0 } else { GetProcessId(*Owned::new(what.hProcess)) })
    }
}

/// Starts a program or opens a document or an address. The error has Windows' number in it: callers look for it.
pub fn shell_execute(file: &str, verb: Option<&str>, params: Option<&str>) -> Result<(), String> {
    shell_execute_in(file, verb, params, None)
}

/// The same, working in that folder.
pub fn shell_execute_in(file: &str, verb: Option<&str>, params: Option<&str>, folder: Option<&str>) -> Result<(), String> {
    let texts = [Some(file), verb, params, folder].map(|t| t.map(HSTRING::from));
    let [file_at, verb, params, folder] = texts.each_ref().map(|t| t.as_ref().map_or(PCWSTR::null(), |t| PCWSTR(t.as_ptr())));
    let what = SHELLEXECUTEINFOW { lpFile: file_at, lpVerb: verb, lpParameters: params, lpDirectory: folder, ..Default::default() };
    // SAFETY: the texts outlive the call.
    unsafe { execute(what) }.map(drop).map_err(|e| format!("{file}: {e}"))
}

/// The clipboard is open, for one program at a time, as long as this is there.
struct Clipboard;

impl Clipboard {
    fn open(owner: HWND) -> Option<Self> {
        // SAFETY: closed when this is dropped.
        unsafe { OpenClipboard((!owner.is_invalid()).then_some(owner)) }.ok().map(|()| Self)
    }
}

impl Drop for Clipboard {
    fn drop(&mut self) {
        // SAFETY: opened in `open`.
        let _ = unsafe { CloseClipboard() };
    }
}

/// `owner` is a window of the calling thread. Without one Windows takes nothing.
pub fn copy_text(owner: HWND, text: &str) -> bool {
    // Before the clipboard is emptied: that must not be for nothing.
    let Some(memory) = shared(text) else { return false };
    let put = Clipboard::open(owner).is_some_and(|_open| {
        // SAFETY: the clipboard is open; it owns the memory once it took it.
        unsafe { EmptyClipboard().and_then(|()| SetClipboardData(CF_UNICODETEXT.0.into(), Some(HANDLE(memory.0)))) }.is_ok()
    });
    if !put {
        // SAFETY: it is still ours.
        let _ = unsafe { GlobalFree(Some(memory)) };
    }
    put
}

/// The text with a zero at its end, in memory of the kind the clipboard takes.
fn shared(text: &str) -> Option<HGLOBAL> {
    let wide: Vec<u16> = text.encode_utf16().chain([0]).collect();
    // SAFETY: the memory is as large as what is written there, and nobody else has it.
    unsafe {
        let memory = GlobalAlloc(GMEM_MOVEABLE, size_of_val(&wide[..])).ok()?;
        let to = GlobalLock(memory);
        if to.is_null() {
            let _ = GlobalFree(Some(memory));
            return None;
        }
        std::ptr::copy_nonoverlapping(wide.as_ptr(), to.cast(), wide.len());
        // Says that it failed when it was the last lock, as it is.
        let _ = GlobalUnlock(memory);
        Some(memory)
    }
}

/// The text on the clipboard. None where there is none, or while another program has it open.
pub fn clipboard_text(owner: HWND) -> Option<String> {
    let _open = Clipboard::open(owner)?;
    // SAFETY: the memory stays the clipboard's. It is read only as long as that is open, and no further than it goes:
    // not every program ends its text with a zero.
    unsafe {
        let memory = HGLOBAL(GetClipboardData(CF_UNICODETEXT.0.into()).ok()?.0);
        let from = GlobalLock(memory);
        if from.is_null() {
            return None;
        }
        let all = std::slice::from_raw_parts(from.cast::<u16>(), GlobalSize(memory) / 2);
        let text = String::from_utf16_lossy(all.split(|&c| c == 0).next().unwrap_or_default());
        let _ = GlobalUnlock(memory);
        Some(text)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx};

    #[test]
    fn variables() {
        let windows = std::env::var("SystemRoot").unwrap();
        assert_eq!(expand_env(r"%SystemRoot%\Fonts"), format!(r"{windows}\Fonts"));
        assert_eq!(expand_env("50% of %SystemRoot%"), format!("50% of {windows}"));
        for same in ["100%", "%no such%x", "%%", "", "é%é"] {
            assert_eq!(expand_env(same), same);
        }
    }

    #[test]
    fn files_in_any_encoding() {
        let wide: Vec<u8> = "\u{feff}é<".encode_utf16().flat_map(u16::to_le_bytes).collect();
        for bytes in [wide, "\u{feff}é<".into(), "é<".into()] {
            assert_eq!(text(bytes), "é<");
        }
    }

    #[test]
    fn keywords_are_a_list() {
        assert_eq!(parts("a; b;;c "), ["a", "b", "c"]);
        assert_eq!(said("Display").as_deref(), Some("Display"));
        assert_eq!(said(r"@%windir%\no such.dll,-1"), None);
    }

    #[test]
    fn an_error_has_its_number() {
        // SAFETY: COM for the thread of this test, which ends with it.
        let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
        let error = shell_execute(r"C:\no such thing.exe", None, None).unwrap_err();
        assert!(error.contains("80070002"), "{error}");
    }

    #[test]
    #[ignore = "reads Windows' list of settings"]
    fn there_are_settings() {
        let t = std::time::Instant::now();
        let all = load_settings();
        println!("{} pages in {:?}", all.len(), t.elapsed());
        for s in all.iter().step_by(100) {
            println!("{} {} {:?}", s.link, s.name, s.keywords);
        }
        assert!(all.iter().any(|s| s.link == "ms-settings:powersleep"));
    }

    #[test]
    #[ignore = "changes the clipboard"]
    fn the_clipboard_gives_back_what_it_got() {
        use windows::Win32::UI::WindowsAndMessaging::{CreateWindowExW, DestroyWindow, WINDOW_EX_STYLE, WS_POPUP};
        // SAFETY: a hidden window of this thread, of a class Windows has.
        let window = unsafe { CreateWindowExW(WINDOW_EX_STYLE(0), windows_core::w!("STATIC"), None, WS_POPUP, 0, 0, 1, 1, None, None, None, None) }.unwrap();
        assert!(copy_text(window, "aé\u{1F600}"));
        assert_eq!(clipboard_text(HWND::default()).as_deref(), Some("aé\u{1F600}"));
        // SAFETY: as above.
        let _ = unsafe { DestroyWindow(window) };
    }
}

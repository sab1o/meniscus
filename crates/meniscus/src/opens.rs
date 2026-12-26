//! "Open with": the programs that can open a file, in our own menu. Ours come first where they can.

use crate::files::{ending, zip};
use menu::model::{Entry, Kind};
use menu::worker::{Reply, reply_msg};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoTaskMemFree, CoUninitialize, IDataObject};
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::{ASFW_ANY, AllowSetForegroundWindow, PostMessageW};
use windows_core::{HSTRING, PWSTR, Result};

/// The rows that are no other program: ours, and Windows' own list of all of them.
const OURS: u32 = 1;
const ALL: u32 = 2;
const FIRST: u32 = 10;
/// Menus of this kind have numbers of their own, which no other menu has.
const KIND: u64 = 1 << 63 | 1 << 62;

struct Last {
    gn: u64,
    path: String,
    /// What Windows knows the programs by.
    names: Vec<String>,
}

static LAST: Mutex<Option<Last>> = Mutex::new(None);

/// What of ours opens this kind of file.
fn ours(kind: &str) -> Option<(&'static str, &'static str)> {
    if zip::known(kind) {
        Some(("Files", "meniscus:files"))
    } else if crate::viewer::known(kind) {
        Some(("Viewer", "meniscus:view"))
    } else if crate::player::known(kind) && kind != "ts" {
        Some(("Player", "meniscus:play"))
    } else {
        crate::notepad::KINDS.contains(&kind).then_some(("Notepad", "meniscus:note"))
    }
}

/// The text Windows gave, which is let go.
fn told(s: Result<PWSTR>) -> String {
    let Ok(s) = s else { return String::new() };
    // SAFETY: a string from the shell's allocator, freed once.
    unsafe {
        let out = s.to_string().unwrap_or_default();
        CoTaskMemFree(Some(s.0.cast()));
        out
    }
}

fn programs(kind: &str) -> Result<Vec<IAssocHandler>> {
    // SAFETY: shell calls of this thread's apartment.
    unsafe {
        let all = SHAssocEnumHandlers(&HSTRING::from(format!(".{kind}")), ASSOC_FILTER_RECOMMENDED)?;
        let mut out = Vec::new();
        loop {
            let (mut one, mut n) = ([None], 0);
            if all.Next(&mut one, Some(&mut n)).is_err() || n == 0 || out.len() > 30 {
                break;
            }
            out.extend(one[0].take());
        }
        Ok(out)
    }
}

fn face(p: &IAssocHandler, name: &str) -> Option<(u32, u32, Vec<u8>)> {
    let bgra = |i: shelldata::Image| (i.width, i.height, i.to_premultiplied_bgra());
    if std::path::Path::new(name).is_file() {
        return shelldata::icons::of_program(name, 32).or_else(|| shelldata::icons::icon_for_path(name, 32)).map(bgra);
    }
    // An app of the store names a picture in its package.
    let (mut at, mut n) = (PWSTR::null(), 0);
    // SAFETY: outputs into locals; the string is freed by `told`.
    unsafe { p.GetIconLocation(&mut at, &mut n) }.ok()?;
    let at = told(Ok(at));
    let mut to = [0u16; 520];
    // SAFETY: a buffer of ours.
    unsafe { SHLoadIndirectString(&HSTRING::from(&at), &mut to, None) }.ok()?;
    let file = String::from_utf16_lossy(&to[..to.iter().position(|c| *c == 0)?]);
    shelldata::icons::thumb_for_path(&file, 32).map(bgra)
}

fn aside(what: impl FnOnce() + Send + 'static) {
    let _ = std::thread::Builder::new().name("opens".into()).spawn(move || {
        // SAFETY: COM of this thread, let go once everything of it is dropped.
        let com = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }.is_ok();
        what();
        if com {
            // SAFETY: as above.
            unsafe { CoUninitialize() };
        }
    });
}

/// Finds them for this file; `to` gets them as the rows of a menu, whose number this is.
pub fn ask(path: &str, to: HWND) -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    let gn = KIND | NEXT.fetch_add(1, Ordering::Relaxed);
    let (path, to) = (path.to_string(), to.0 as isize);
    aside(move || {
        let kind = ending(&path);
        let row = |id: u32, label: &str| Entry { id, label: label.into(), enabled: true, ..Default::default() };
        let mut rows = Vec::new();
        if let Some((name, art)) = ours(&kind) {
            rows.push(Entry { verb: art.into(), ..row(OURS, name) });
        }
        let (mut names, mut had) = (Vec::new(), Vec::new());
        for p in programs(&kind).unwrap_or_default() {
            // SAFETY: plain calls on an object of this thread.
            let (name, label) = unsafe { (told(p.GetName()), told(p.GetUIName())) };
            let us = name.to_ascii_lowercase().ends_with(r"\meniscus.exe");
            if label.is_empty() || us || had.contains(&label) {
                continue;
            }
            rows.push(Entry { bitmap: face(&p, &name), ..row(FIRST + names.len() as u32, &label) });
            had.push(label);
            names.push(name);
        }
        rows.push(Entry { kind: Kind::Separator, ..Default::default() });
        rows.push(row(ALL, "Choose another app\u{2026}"));
        if let Ok(mut l) = LAST.lock() {
            *l = Some(Last { gn, path, names });
        }
        let reply = Box::into_raw(Box::new(Reply::Filled { gn, entries: rows, fill_ms: 0.0, ok: true }));
        // SAFETY: the message owns the box; a window that is gone gives it back here.
        unsafe {
            if PostMessageW(Some(HWND(to as _)), reply_msg(), WPARAM(0), LPARAM(reply as isize)).is_err() {
                drop(Box::from_raw(reply));
            }
        }
    });
    gn
}

/// A row of such a menu was picked. False when it is of another kind.
pub fn run(gn: u64, id: u32) -> bool {
    if gn & KIND != KIND {
        return false;
    }
    let Some(last) = LAST.lock().ok().and_then(|mut l| l.take_if(|l| l.gn == gn)) else { return true };
    let kind = ending(&last.path);
    match id {
        OURS => match ours(&kind).map(|o| o.1) {
            Some("meniscus:files") => crate::files::open(&[&last.path]),
            Some("meniscus:view") => crate::viewer::open(&last.path),
            Some("meniscus:play") => crate::player::open(&last.path),
            _ => crate::notepad::open(&last.path),
        },
        ALL => crate::fileops::run(crate::fileops::File::OpenWith, vec![last.path]),
        _ => {
            let Some(name) = last.names.get((id.saturating_sub(FIRST)) as usize).cloned() else { return true };
            // SAFETY: what starts may come to the front.
            let _ = unsafe { AllowSetForegroundWindow(ASFW_ANY) };
            aside(move || {
                let open = || -> Result<()> {
                    // SAFETY: shell calls of this thread's apartment.
                    unsafe {
                        let item: IShellItem = SHCreateItemFromParsingName(&HSTRING::from(&last.path), None)?;
                        let data: IDataObject = item.BindToHandler(None, &BHID_DataObject)?;
                        match programs(&kind)?.into_iter().find(|p| told(p.GetName()) == name) {
                            Some(p) => p.Invoke(&data),
                            None => Ok(()),
                        }
                    }
                };
                let _ = open();
            });
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ours_come_first() {
        assert_eq!([ours("zip"), ours("png"), ours("txt"), ours("exe")].map(|o| o.map(|o| o.0)), [Some("Files"), Some("Viewer"), Some("Notepad"), None]);
        assert!(!run(5, 1) && !run(1 << 63 | 7, 1) && run(KIND | 9, 1));
    }

    #[test]
    #[ignore = "lists the programs of this PC"]
    fn programs_here() {
        // SAFETY: COM of this thread.
        let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
        for kind in ["zip", "png", "txt", "xyz"] {
            for p in programs(kind).unwrap() {
                // SAFETY: plain calls.
                let (name, label) = unsafe { (told(p.GetName()), told(p.GetUIName())) };
                println!("{kind}: {label} = {name}, picture {:?}", face(&p, &name).map(|f| (f.0, f.1)));
            }
        }
    }
}

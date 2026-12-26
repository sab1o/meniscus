//! What an app wrote into its notification: where a click leads, its buttons and its picture. The
//! listener keeps that to itself, so it is read from the store Windows holds the notifications in,
//! with the database engine that is part of Windows. It is only read, and only where the user lets
//! apps read their notifications.

use std::ffi::{c_char, c_void};
use std::path::PathBuf;
use windows::Data::Xml::Dom::{IXmlNode, XmlDocument, XmlElement};
use windows::Win32::System::LibraryLoader::{GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW};
use windows_core::{HSTRING, Interface, h, s, w};

/// Who gets what a click says.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum To {
    #[default]
    App,
    /// Whatever opens this kind of address.
    Address,
    /// Only the notification goes.
    Nobody,
}

#[derive(Clone, PartialEq, Debug, Default)]
pub struct Way {
    pub to: To,
    pub says: String,
}

#[derive(Clone, PartialEq, Debug, Default)]
pub struct Rich {
    pub click: Way,
    pub buttons: Vec<(String, Way)>,
    /// A picture of the sender in place of the app's own, and whether it is round.
    pub face: Option<(String, bool)>,
    pub silent: bool,
    /// The name of its sound among those of Windows.
    pub sound: Option<String>,
    /// It waits for an answer: calls, alarms, reminders.
    pub waits: bool,
}

pub fn folder() -> Option<PathBuf> {
    Some(PathBuf::from(std::env::var_os("LOCALAPPDATA")?).join(r"Microsoft\Windows\Notifications"))
}

type Open = unsafe extern "system" fn(*const c_char, *mut *mut c_void, i32, *const c_char) -> i32;
type Prepare = unsafe extern "system" fn(*mut c_void, *const c_char, i32, *mut *mut c_void, *mut *const c_char) -> i32;
type Step = unsafe extern "system" fn(*mut c_void) -> i32;
type Blob = unsafe extern "system" fn(*mut c_void, i32) -> *const u8;
type Bytes = unsafe extern "system" fn(*mut c_void, i32) -> i32;
type Wait = unsafe extern "system" fn(*mut c_void, i32) -> i32;

/// The words of the notification `id` as the app wrote them.
fn payload(id: u32) -> Option<String> {
    let found = first(&format!("select Payload from Notification where Id={id} and Type='toast'"))??;
    Some(String::from_utf8_lossy(&found).into_owned())
}

/// Which notifications there are, as one line to compare. Asking the listener instead makes Windows
/// write into the store, which looks like news again.
pub fn all() -> Option<Vec<u8>> {
    first("select group_concat(Id) from (select Id from Notification where Type='toast' order by Id)").map(Option::unwrap_or_default)
}

/// The first field of what `ask` finds, if it finds something. None when the store cannot be read.
fn first(ask: &str) -> Option<Option<Vec<u8>>> {
    const READ_ONLY: i32 = 1;
    const ROW: i32 = 100;
    const DONE: i32 = 101;
    let file = std::ffi::CString::new(folder()?.join("wpndatabase.db").to_str()?).ok()?;
    let ask = std::ffi::CString::new(ask).ok()?;
    // SAFETY: SQLite as Windows ships it, by its documented signatures; the module stays loaded once
    // and every db/statement handle opened is closed below.
    struct Sqlite {
        open: Open,
        prepare: Prepare,
        step: Step,
        blob: Blob,
        bytes: Bytes,
        wait: Wait,
        finalize: Step,
        close: Step,
    }
    static SQLITE: std::sync::OnceLock<Option<Sqlite>> = std::sync::OnceLock::new();
    let api = SQLITE.get_or_init(|| unsafe {
        let lib = LoadLibraryExW(w!("winsqlite3.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32).ok()?;
        let at = |name| GetProcAddress(lib, name);
        let (Some(open), Some(prepare), Some(step), Some(blob), Some(bytes), Some(wait), Some(finalize), Some(close)) = (
            at(s!("sqlite3_open_v2")),
            at(s!("sqlite3_prepare_v2")),
            at(s!("sqlite3_step")),
            at(s!("sqlite3_column_blob")),
            at(s!("sqlite3_column_bytes")),
            at(s!("sqlite3_busy_timeout")),
            at(s!("sqlite3_finalize")),
            at(s!("sqlite3_close")),
        ) else {
            let _ = windows::Win32::Foundation::FreeLibrary(lib);
            return None;
        };
        Some(Sqlite {
            open: std::mem::transmute(open),
            prepare: std::mem::transmute(prepare),
            step: std::mem::transmute(step),
            blob: std::mem::transmute(blob),
            bytes: std::mem::transmute(bytes),
            wait: std::mem::transmute(wait),
            finalize: std::mem::transmute(finalize),
            close: std::mem::transmute(close),
        })
    }).as_ref()?;
    unsafe {
        let mut db = std::ptr::null_mut();
        let mut out = None;
        if (api.open)(file.as_ptr(), &mut db, READ_ONLY, std::ptr::null()) == 0 {
            (api.wait)(db, 80);
            let mut found = std::ptr::null_mut();
            if (api.prepare)(db, ask.as_ptr(), -1, &mut found, std::ptr::null_mut()) == 0 {
                match (api.step)(found) {
                    ROW => {
                        let (p, n) = ((api.blob)(found, 0), (api.bytes)(found, 0));
                        out = Some((!p.is_null() && n > 0).then(|| std::slice::from_raw_parts(p, n as usize).to_vec()));
                    }
                    DONE => out = Some(None),
                    _ => {}
                }
                (api.finalize)(found);
            }
        }
        if !db.is_null() {
            (api.close)(db);
        }
        out
    }
}

pub fn read(id: u32) -> Option<Rich> {
    parse(payload(id)?.trim_start_matches('\u{feff}').trim_end_matches('\0'))
}

fn way(e: &XmlElement, says: &HSTRING, kind: &HSTRING) -> Way {
    let of = |n: &HSTRING| e.GetAttribute(n).map(|v| v.to_string()).unwrap_or_default();
    let says = of(says);
    match of(kind).to_lowercase().as_str() {
        "protocol" => Way { to: To::Address, says },
        "system" => Way { to: To::Nobody, says },
        _ => Way { to: To::App, says },
    }
}

/// A picture that lies on this PC; those of packages and of the web are left out.
fn local(src: &str) -> Option<String> {
    let path = match src.strip_prefix("file:///") {
        Some(p) => plain(p).replace('/', "\\"),
        None => src.to_string(),
    };
    (path.as_bytes().get(1..3) == Some(br":\") && std::path::Path::new(&path).is_file()).then_some(path)
}

/// `%20` and the like as what they stand for.
fn plain(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        let hex = (b[i] == b'%').then(|| s.get(i + 1..i + 3).and_then(|h| u8::from_str_radix(h, 16).ok())).flatten();
        out.push(hex.unwrap_or(b[i]));
        i += if hex.is_some() { 3 } else { 1 };
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn parse(xml: &str) -> Option<Rich> {
    let doc = XmlDocument::new().ok()?;
    doc.LoadXml(&HSTRING::from(xml)).ok()?;
    let toast = doc.DocumentElement().ok()?;
    let all = |tag: &HSTRING| -> Vec<XmlElement> {
        let Ok(list) = doc.GetElementsByTagName(tag) else { return Vec::new() };
        (0..list.Length().unwrap_or(0)).filter_map(|i| list.Item(i).and_then(|n: IXmlNode| n.cast()).ok()).collect()
    };
    let of = |e: &XmlElement, n: &HSTRING| e.GetAttribute(n).map(|v| v.to_string()).unwrap_or_default();
    let mut out = Rich { click: way(&toast, h!("launch"), h!("activationType")), waits: !matches!(of(&toast, h!("scenario")).as_str(), "" | "default"), ..Default::default() };
    for a in all(h!("action")) {
        let (name, way) = (of(&a, h!("content")), way(&a, h!("arguments"), h!("activationType")));
        // One that sends typed words, and those that only stand in the menu, are for the app itself.
        let typed = !of(&a, h!("hint-inputId")).is_empty();
        let snooze = way.to == To::Nobody && way.says.eq_ignore_ascii_case("snooze");
        if !name.trim().is_empty() && !typed && !snooze && of(&a, h!("placement")).is_empty() && out.buttons.len() < 3 {
            out.buttons.push((name, way));
        }
    }
    out.face = all(h!("image")).iter().find(|i| of(i, h!("placement")).eq_ignore_ascii_case("appLogoOverride")).and_then(|i| Some((local(&of(i, h!("src")))?, of(i, h!("hint-crop")).eq_ignore_ascii_case("circle"))));
    if let Some(a) = all(h!("audio")).first() {
        out.silent = of(a, h!("silent")).eq_ignore_ascii_case("true");
        out.sound = of(a, h!("src")).strip_prefix("ms-winsoundevent:").map(str::to_string);
    }
    Some(out)
}


#[cfg(test)]
mod tests {
    #[test]
    #[ignore = "reads this computer"]
    fn how_many() {
        for _ in 0..12 {
            let t = std::time::Instant::now();
            let all = super::all();
            println!("{:?} in {:?}", all.map(|a| (a.len(), a.iter().filter(|b| **b == b',').count() + 1)), t.elapsed());
            std::thread::sleep(std::time::Duration::from_millis(500));
        }
    }

    use super::*;

    #[test]
    fn what_an_app_wrote() {
        // SAFETY: COM of this thread.
        let _ = unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED) };
        let r = parse(
            "<toast launch='chat=7&amp;at=3' scenario='reminder'><visual><binding template='ToastGeneric'><text>Hi</text><image placement='appLogoOverride' hint-crop='circle' src='file:///C:/Windows/Web/Wallpaper/Windows/img0.jpg'/></binding></visual>
             <actions><input id='t' type='text'/><action content='Send' arguments='send' hint-inputId='t'/><action content='Like' arguments='like' activationType='background'/><action content='Site' activationType='protocol' arguments='https://example.com'/><action content='Snooze' activationType='system' arguments='snooze'/><action content='Later' activationType='system' arguments='dismiss'/></actions>
             <audio src='ms-winsoundevent:Notification.IM'/></toast>",
        )
        .unwrap();
        assert_eq!(r.click, Way { to: To::App, says: "chat=7&at=3".into() });
        assert!(r.waits && !r.silent && r.sound.as_deref() == Some("Notification.IM"));
        let says: Vec<_> = r.buttons.iter().map(|b| (b.0.as_str(), b.1.to, b.1.says.as_str())).collect();
        assert_eq!(says, [("Like", To::App, "like"), ("Site", To::Address, "https://example.com"), ("Later", To::Nobody, "dismiss")]);
        assert_eq!(r.face, Some((r"C:\Windows\Web\Wallpaper\Windows\img0.jpg".into(), true)));
        assert_eq!(parse("<toast><visual/></toast>"), Some(Rich::default()));
        assert_eq!(plain("a%20b%C3%A9%"), "a bé%");
        assert_eq!(local("https://example.com/a.png"), None);
    }
}

//! Makes Files what Windows opens folders and archives with, and Notepad what it opens text with,
//! each by itself, and puts back what was there before. Only this account's part of the registry is
//! written. Where the user once chose
//! another program, that choice is cleared when the switch is turned on, and what it was is kept: turned
//! off, the kind goes back to that program. A choice made later is the user's, and stays.

use windows::Win32::Foundation::ERROR_SUCCESS;
use windows::Win32::System::Registry::*;
use windows::Win32::UI::Shell::{SHCNE_ASSOCCHANGED, SHCNF_IDLIST, SHChangeNotify};
use windows_core::{HSTRING, PWSTR};

mod verbs;

const CLASSES: &str = r"Software\Classes";
const HOME: &str = r"Software\Meniscus";
const BEFORE: &str = r"Software\Meniscus\Before";
const WORDS: &str = r"Software\Meniscus\Verbs";
const ABILITIES: &str = r"Software\Meniscus\Capabilities";
const REGISTERED: &str = r"Software\RegisteredApplications";
const MARKED: &str = r"Software\Meniscus\Marked";
const TOLD: &str = r"Software\Microsoft\Windows\CurrentVersion\ApplicationAssociationToasts";
const CHOICES: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\FileExts";
const ARCHIVE: &str = "Meniscus.Archive";
const TEXT: &str = "Meniscus.Text";
const VERB: &str = "meniscus";

const ARCHIVES: [&str; 10] = ["zip", "7z", "rar", "tar", "gz", "tgz", "bz2", "xz", "zst", "cab"];
/// Only what is made to be read: code files stay with their editors.
const TEXTS: [&str; 6] = ["txt", "log", "md", "ini", "cfg", "nfo"];

/// One switch of Settings: it takes, and gives back, only its own kinds.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Side {
    /// Folders, drives and archives.
    Files,
    /// Text.
    Notepad,
}

impl Side {
    pub const ALL: [Self; 2] = [Self::Files, Self::Notepad];

    fn id(self) -> &'static str {
        match self {
            Self::Files => ARCHIVE,
            Self::Notepad => TEXT,
        }
    }

    fn kinds(self) -> impl Iterator<Item = (&'static str, &'static str)> {
        let endings: &[&str] = match self {
            Self::Files => &ARCHIVES,
            Self::Notepad => &TEXTS,
        };
        endings.iter().map(move |e| (*e, self.id()))
    }

    /// The kinds it is about that are no kind of file: these get a command of ours.
    fn folders(self) -> &'static [&'static str] {
        match self {
            Self::Files => &["Directory", "Drive"],
            Self::Notepad => &[],
        }
    }
}

fn kinds() -> impl Iterator<Item = (&'static str, &'static str)> {
    Side::ALL.into_iter().flat_map(Side::kinds)
}

pub(crate) fn get(path: &str, name: &str) -> Option<String> {
    read(HKEY_CURRENT_USER, path, name)
}

pub(crate) fn set(path: &str, name: &str, value: &str) -> bool {
    let v: Vec<u16> = value.encode_utf16().chain(Some(0)).collect();
    // SAFETY: writes a string from a buffer of its length.
    unsafe { RegSetKeyValueW(HKEY_CURRENT_USER, &HSTRING::from(path), &HSTRING::from(name), REG_SZ.0, Some(v.as_ptr().cast()), (v.len() * 2) as u32) == ERROR_SUCCESS }
}

pub(crate) fn unset(path: &str, name: &str) {
    // SAFETY: takes away one value.
    let _ = unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, &HSTRING::from(path), &HSTRING::from(name)) };
}

/// Takes away a key of this account with all in it.
pub(crate) fn drop_key(path: &str) -> bool {
    // SAFETY: a key only this program makes, or a choice the user has it clear.
    unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, &HSTRING::from(path)) == ERROR_SUCCESS }
}

/// Where Windows keeps which program was chosen by hand, by version of Windows; the first counts first.
const CHOSEN: [&str; 5] = [r"UserChoiceLatest\ProgId", r"UserChoiceConsumer\ProgId", "UserChoiceLatest", "UserChoiceConsumer", "UserChoice"];

/// Which program was chosen by hand for this kind of file.
fn choice(ending: &str) -> Option<String> {
    CHOSEN.iter().find_map(|k| get(&format!(r"{CHOICES}\.{ending}\{k}"), "ProgId"))
}

/// The names of the values at a key.
fn names(root: HKEY, path: &str) -> Vec<String> {
    let mut key = HKEY::default();
    let mut all = Vec::new();
    // SAFETY: a key opened and closed here, names read into a buffer of the length told.
    unsafe {
        if RegOpenKeyExW(root, &HSTRING::from(path), None, KEY_READ, &mut key) != ERROR_SUCCESS {
            return all;
        }
        loop {
            let mut b = [0u16; 512];
            let mut n = b.len() as u32;
            if RegEnumValueW(key, all.len() as u32, Some(PWSTR(b.as_mut_ptr())), &mut n, None, None, None, None) != ERROR_SUCCESS {
                break;
            }
            all.push(String::from_utf16_lossy(&b[..n as usize]));
        }
        let _ = RegCloseKey(key);
    }
    all
}

pub(crate) fn read(root: HKEY, path: &str, name: &str) -> Option<String> {
    let mut b = [0u16; 1024];
    let mut len = size_of_val(&b) as u32;
    // SAFETY: reads a string into a buffer of its length.
    let r = unsafe { RegGetValueW(root, &HSTRING::from(path), &HSTRING::from(name), RRF_RT_REG_SZ, None, Some(b.as_mut_ptr().cast()), Some(&mut len)) };
    (r == ERROR_SUCCESS).then(|| String::from_utf16_lossy(&b[..(len as usize / 2).saturating_sub(1)]))
}

/// Has Windows go along with a new default without asking: every other program that says it opens such
/// files is marked as one that may be followed. The mark is Windows' own (`AllowSilentDefaultTakeOver`);
/// it changes nothing else, and goes again when the switch is turned off.
fn follow(side: Side) {
    let mut all: Vec<String> = Vec::new();
    for (e, _) in side.kinds() {
        all.extend(read(HKEY_CLASSES_ROOT, &format!(".{e}"), ""));
        all.extend(names(HKEY_CLASSES_ROOT, &format!(r".{e}\OpenWithProgids")));
        all.extend(names(HKEY_CURRENT_USER, &format!(r"{CHOICES}\.{e}\OpenWithProgids")));
        all.extend(choice(e));
    }
    for root in [HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE] {
        for app in names(root, REGISTERED) {
            // Those of Windows' store cannot be a class of files' only default.
            let Some(at) = read(root, REGISTERED, &app).filter(|_| !app.starts_with("AppX")) else { continue };
            all.extend(side.kinds().filter_map(|(e, _)| read(root, &format!(r"{at}\FileAssociations"), &format!(".{e}"))));
        }
    }
    all.sort();
    all.dedup();
    for p in all.iter().filter(|p| !p.is_empty() && !p.starts_with("Meniscus.") && known(p)) {
        let key = format!(r"{CLASSES}\{p}");
        if get(&key, MARK).is_none() {
            set(MARKED, p, "");
            set(&key, MARK, "");
        }
    }
}

const MARK: &str = "AllowSilentDefaultTakeOver";

/// Takes those marks away again, and what was only made for them.
fn unfollow() {
    for p in names(HKEY_CURRENT_USER, MARKED) {
        let key = format!(r"{CLASSES}\{p}");
        unset(&key, MARK);
        drop_empty(&key);
    }
}

/// Takes away a key that has nothing in it.
pub(crate) fn drop_empty(path: &str) {
    if names(HKEY_CURRENT_USER, path).is_empty() {
        // SAFETY: no values, and Windows refuses one with keys below.
        let _ = unsafe { RegDeleteKeyW(HKEY_CURRENT_USER, &HSTRING::from(path)) };
    }
}

/// Whether Windows still knows a program by this name.
fn known(id: &str) -> bool {
    let mut key = HKEY::default();
    // SAFETY: opened to see that it is there, and closed.
    unsafe {
        let there = RegOpenKeyExW(HKEY_CLASSES_ROOT, &HSTRING::from(id), None, KEY_READ, &mut key) == ERROR_SUCCESS;
        if there {
            let _ = RegCloseKey(key);
        }
        there
    }
}

/// Sets what stands at a key, and remembers what stood there, or `chosen` in its place.
fn take(key: &str, ours: &str, chosen: Option<String>) {
    let was = chosen.or_else(|| get(key, ""));
    if was.as_deref() == Some(ours) || get(key, "").as_deref() == Some(ours) && get(BEFORE, key).is_some() {
        return;
    }
    // `-`: there was nothing.
    set(BEFORE, key, &was.map_or("-".into(), |w| format!("+{w}")));
    set(key, "", ours);
}

fn give_back(key: &str, ours: &str) {
    // Another program took it since: it keeps it.
    if get(key, "").as_deref() == Some(ours) {
        match get(BEFORE, key).as_deref().and_then(|w| w.strip_prefix('+')) {
            // What stood there may be uninstalled by now.
            Some(was) if was.is_empty() || was == "none" || key.ends_with(r"\shell") && known(&format!(r"{}\{was}", &key[CLASSES.len() + 1..])) || !key.ends_with(r"\shell") && known(was) => drop(set(key, "", was)),
            _ => unset(key, ""),
        }
    }
}

/// Everything it writes in place of something else: the key, and what stands there then.
fn places(side: Side) -> Vec<(String, &'static str)> {
    let folders = side.folders().iter().map(|k| (format!(r"{CLASSES}\{k}\shell"), VERB));
    folders.chain(side.kinds().map(|(e, id)| (format!(r"{CLASSES}\.{e}"), id))).collect()
}

/// Folders were ours to open by their kind once. Windows opens them, and `files::theirs` takes over: else
/// a program that shows a file in its folder is told that it failed.
fn leave_folders() {
    places(Side::Files).into_iter().filter(|p| p.1 == VERB).for_each(|(key, ours)| give_back(&key, ours));
}

/// One version took the words "open" and "explore" of folders over as well. What stood there comes back.
pub fn leave_words() {
    if places(Side::Files).iter().any(|p| p.1 == VERB && get(&p.0, "").as_deref() == Some(VERB)) {
        leave_folders();
        told();
    }
    let all = ["Directory", "Drive"].into_iter().flat_map(|class| verbs::VERBS.map(|verb| verbs::Verb { classes: CLASSES, kept: WORDS, class, verb }));
    let had: Vec<_> = all.filter(|w| w.known()).collect();
    if !had.is_empty() {
        had.iter().for_each(|w| w.give_back());
        drop_key(WORDS);
        told();
    }
}

/// Has Windows count a program as one it knows for this kind: it would ask about a new one.
fn seen(ending: &str, id: &str) {
    set(&format!(r"{CHOICES}\.{ending}\OpenWithProgids"), id, "");
    let (name, no) = (HSTRING::from(format!("{id}_.{ending}")), 0u32);
    // SAFETY: writes a number from a local.
    let _ = unsafe { RegSetKeyValueW(HKEY_CURRENT_USER, &HSTRING::from(TOLD), &name, REG_DWORD.0, Some((&raw const no).cast()), 4) };
}

pub(crate) fn told() {
    // SAFETY: a notice without pointers.
    unsafe { SHChangeNotify(SHCNE_ASSOCCHANGED, SHCNF_IDLIST, None, None) };
}

pub fn on(side: Side) {
    let Ok(exe) = std::env::current_exe() else { return };
    let exe = exe.to_string_lossy().into_owned();
    let program = |id: &str, name: &str, icon: &str, arg: &str| {
        let key = format!(r"{CLASSES}\{id}");
        set(&key, "", name);
        set(&format!(r"{key}\DefaultIcon"), "", icon);
        set(&format!(r"{key}\shell\open\command"), "", &format!("\"{exe}\" {arg} \"%1\""));
    };
    let system = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into());
    match side {
        Side::Files => program(ARCHIVE, "Archive", &format!(r"{system}\System32\zipfldr.dll,0"), "--files"),
        Side::Notepad => program(TEXT, "Text", &format!(r"{system}\System32\imageres.dll,-102"), "--note"),
    }
    set(ABILITIES, "ApplicationName", "Meniscus");
    set(ABILITIES, "ApplicationDescription", "Files and Notepad of Meniscus");
    set(REGISTERED, "Meniscus", ABILITIES);
    for (e, id) in side.kinds() {
        set(&format!(r"{ABILITIES}\FileAssociations"), &format!(".{e}"), id);
        set(&format!(r"{CLASSES}\.{e}\OpenWithProgids"), id, "");
    }
    for k in side.folders() {
        let key = format!(r"{CLASSES}\{k}\shell\{VERB}");
        set(&key, "", "Open in Meniscus");
        // A drive comes as `C:\`, whose last sign would swallow the quote after it.
        set(&format!(r"{key}\command"), "", &format!("\"{exe}\" --files \"%1\""));
    }
    follow(side);
    for (e, id) in side.kinds() {
        let chosen = choice(e).filter(|p| p != id);
        take(&format!(r"{CLASSES}\.{e}"), id, chosen.clone().filter(|p| known(p)));
        if chosen.is_some() {
            for k in CHOSEN {
                drop_key(&format!(r"{CHOICES}\.{e}\{k}"));
            }
        }
        seen(e, id);
    }
    leave_folders();
    told();
}

pub fn off(side: Side) {
    for (key, ours) in places(side) {
        give_back(&key, ours);
    }
    for (e, id) in side.kinds() {
        unset(&format!(r"{ABILITIES}\FileAssociations"), &format!(".{e}"));
        unset(&format!(r"{CLASSES}\.{e}\OpenWithProgids"), id);
        unset(&format!(r"{CHOICES}\.{e}\OpenWithProgids"), id);
        unset(TOLD, &format!("{id}_.{e}"));
        if let Some(p) = get(&format!(r"{CLASSES}\.{e}"), "").filter(|p| known(p)) {
            seen(e, &p);
        }
    }
    for k in side.folders() {
        drop_key(&format!(r"{CLASSES}\{k}\shell\{VERB}"));
    }
    drop_key(&format!(r"{CLASSES}\{}", side.id()));
    // With the other switch off too nothing of ours is left. Its marks stay until then: they are on
    // programs, which may open kinds of both.
    if names(HKEY_CURRENT_USER, &format!(r"{ABILITIES}\FileAssociations")).is_empty() {
        unset(REGISTERED, "Meniscus");
        unfollow();
        drop_key(HOME);
    }
    told();
}

/// Whether files of this kind go to us: it was taken over, and nobody chose another program for it.
pub fn is_ours(ending: &str) -> bool {
    kinds().any(|(e, id)| e == ending && choice(e).is_none_or(|p| p == id))
}

/// Whether archives of this kind open as folders in Windows' own explorer, or nobody chose what opens them.
pub fn is_folder(ending: &str) -> bool {
    choice(ending).is_none_or(|p| ["CompressedFolder", "ArchiveFolder", "CABFolder", ARCHIVE].contains(&p.as_str()))
}

/// The kinds of this switch Windows still opens with a program chosen earlier.
pub fn guarded(side: Side) -> Vec<&'static str> {
    side.kinds().filter(|(e, id)| choice(e).is_some_and(|p| p != *id)).map(|(e, _)| e).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_switch_has_its_own_kinds() {
        let of = |s: Side| places(s).into_iter().map(|p| p.0).collect::<Vec<_>>();
        let (files, notes) = (of(Side::Files), of(Side::Notepad));
        assert!(files.iter().all(|k| !notes.contains(k)));
        assert_eq!(files.len() + notes.len(), kinds().count() + 2);
        assert!(notes.iter().any(|k| k.ends_with(r"\.txt")) && files.iter().any(|k| k.ends_with(r"\Drive\shell")));
    }

    /// Writes this account's registry and puts it back: only by hand.
    #[test]
    #[ignore]
    fn all_of_it_goes_back() {
        let now = || Side::ALL.into_iter().flat_map(places).map(|p| get(&p.0, "")).collect::<Vec<_>>();
        let before = now();
        println!("{before:?}\nguarded: {:?}", Side::ALL.map(guarded));
        for side in Side::ALL {
            on(side);
            on(side);
            assert!(places(side).iter().filter(|p| p.1 != VERB).all(|(k, ours)| get(k, "").as_deref() == Some(*ours)));
        }
        println!("{:?}", get(&format!(r"{CLASSES}\Drive\shell\{VERB}\command"), ""));
        Side::ALL.into_iter().for_each(off);
        assert_eq!(now(), before);
        assert_eq!(get(REGISTERED, "Meniscus"), None);
        assert_eq!(get(ABILITIES, "ApplicationName"), None);
    }
}

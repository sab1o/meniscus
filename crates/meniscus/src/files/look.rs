//! A look into a file without opening it: Space. It grows out of the file's own tile, with the small
//! picture that is there already, and gets sharp as soon as the big one is read.

use super::folder::{self, Got, Post, Row};
use shelldata::Image;
use std::borrow::Cow;
use std::io::Read;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::time::{Duration, Instant};
use windows::Win32::System::Com::*;

/// The longer side of a big picture, in pixels.
const PX: i32 = 1600;
/// And of one in the pane beside the files.
const SMALL: i32 = 640;
/// Of a text no more than this is read, and wrapped at so many letters.
const BYTES: u64 = 256 * 1024;
const WRAP: usize = 108;

pub enum Seen {
    Picture(Image),
    Words(Vec<String>),
    /// What a folder holds: files, folders, bytes, and whether that is all of it.
    Holds(u64, u64, u64, bool),
    /// Nothing to see inside: its icon, large.
    Face(Option<Image>),
}

/// Reads it on a thread of its own. `now`: goes on from `turn` when the user looks elsewhere.
pub fn read(row: Row, turn: u64, now: Arc<AtomicU64>, post: Post) {
    std::thread::spawn(move || {
        // SAFETY: COM of this thread, balanced below.
        let com = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }.is_ok();
        let mut row = row;
        // Out of an archive it is looked at as a file of its own.
        if row.size < 200 << 20 && !std::path::Path::new(row.path()).exists() && let Ok(real) = super::zip::inside::out(&[row.path().to_string()]) {
            row = row.moved(row.name(), &real.into_iter().next().unwrap_or_default());
        }
        let still = || now.load(Relaxed) == turn;
        if row.dir {
            post.give(Got::Look(turn, Seen::Face(shelldata::icons::icon_for_path(row.path(), 256))));
            let (files, folders, bytes, all) = holds(row.path(), &still);
            if still() {
                post.give(Got::Look(turn, Seen::Holds(files, folders, bytes, all)));
            }
        } else {
            let seen = (!plain(row.ext()))
                .then(|| words(row.path()).map(Seen::Words).or_else(|| shelldata::icons::thumb_for_path(row.path(), PX).map(Seen::Picture)))
                .flatten()
                .unwrap_or_else(|| Seen::Face(shelldata::icons::icon_for_path(row.path(), 256)));
            if still() {
                post.give(Got::Look(turn, seen));
            }
        }
        if com {
            // SAFETY: as above.
            unsafe { CoUninitialize() };
        }
    });
}

/// Kinds with nothing to see inside but an icon.
pub fn plain(ext: &str) -> bool {
    matches!(ext, "exe" | "lnk" | "url" | "ico" | "msi")
}

/// For the pane beside the files: the picture or the first lines, and what else is known. `real`: it
/// lies on a disk, not in an archive.
pub fn beside(mut row: Row, mut real: bool, turn: u64, now: Arc<AtomicU64>, post: Post) {
    std::thread::spawn(move || {
        // Whoever runs through a folder with the keys is not kept up with.
        std::thread::sleep(Duration::from_millis(70));
        let still = || now.load(Relaxed) == turn;
        if !still() {
            return;
        }
        // SAFETY: COM of this thread, balanced below.
        let com = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }.is_ok();
        // Out of an archive it is lent for as long as the look takes.
        let lent = (!real && !row.dir && !plain(row.ext())).then(|| super::zip::inside::lend(row.path())).flatten();
        if let Some(l) = &lent {
            (row, real) = (row.moved(row.name(), &l.path), true);
        }
        // What is only in a cloud stays there: a look must not download it.
        let here = real && !std::fs::metadata(row.path()).is_ok_and(|m| std::os::windows::fs::MetadataExt::file_attributes(&m) & 0x0044_1000 != 0);
        let icon = || Seen::Face(shelldata::icons::icon_for_path(row.path(), 256));
        if real {
            let seen = if row.dir || !here || plain(row.ext()) {
                icon()
            } else {
                words(row.path())
                    .map(|mut w| {
                        w.truncate(24);
                        Seen::Words(w)
                    })
                    .or_else(|| shelldata::icons::thumb_for_path(row.path(), SMALL).map(Seen::Picture))
                    .unwrap_or_else(icon)
            };
            if still() {
                post.give(Got::Beside(turn, seen));
                let mut facts = known(&row, here);
                if lent.is_some() {
                    // Those are of the copy.
                    facts.retain(|f| !matches!(f.0, "Location" | "Created"));
                }
                post.give(Got::Facts(turn, facts));
            }
        }
        if real && row.dir && still() {
            let (files, folders, bytes, all) = holds(row.path(), &still);
            if still() {
                post.give(Got::Beside(turn, Seen::Holds(files, folders, bytes, all)));
            }
        }
        if com {
            // SAFETY: as above.
            unsafe { CoUninitialize() };
        }
    });
}

/// What Windows knows of it besides its size and date.
fn known(row: &Row, here: bool) -> Vec<(&'static str, String)> {
    use std::os::windows::fs::MetadataExt;
    use windows::Win32::Storage::EnhancedStorage::*;
    use windows::Win32::UI::Shell::{IShellItem2, SHCreateItemFromParsingName};
    let mut out = Vec::new();
    // SAFETY: shell queries of this thread's apartment; strings are freed after they are copied.
    unsafe {
        let item = SHCreateItemFromParsingName::<_, _, IShellItem2>(&windows_core::HSTRING::from(row.path()), None).ok();
        let text = |key| {
            let s = item.as_ref()?.GetString(key).ok()?;
            let t = s.to_string().ok();
            CoTaskMemFree(Some(s.0.cast()));
            t.map(|t| t.chars().filter(|c| !('\u{200e}'..='\u{200f}').contains(c) && *c != '\u{202a}' && *c != '\u{202c}').collect::<String>()).filter(|t| !t.trim().is_empty())
        };
        out.extend(text(&PKEY_ItemTypeText).map(|t| ("Type", t)));
        if here && !row.dir {
            out.extend(text(&PKEY_Image_Dimensions).map(|t| ("Dimensions", t)));
            if let Some(n) = item.as_ref().and_then(|i| i.GetUInt64(&PKEY_Media_Duration).ok()).filter(|n| *n > 0) {
                let s = n / 10_000_000;
                out.push(("Length", if s >= 3600 { format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60) } else { format!("{}:{:02}", s / 60, s % 60) }));
            }
            out.extend(text(&PKEY_Music_Artist).map(|t| ("Artist", t)));
            out.extend(text(&PKEY_FileVersion).map(|t| ("Version", t)));
        }
    }
    if let Ok(m) = std::fs::metadata(row.path()) {
        out.push(("Created", folder::stamp(m.creation_time())));
    }
    if let Some(at) = std::path::Path::new(row.path()).parent() {
        out.push(("Location", at.to_string_lossy().into_owned()));
    }
    out
}

/// The SHA-256 of a file, as long as it is asked for.
pub fn sum(path: String, turn: u64, now: Arc<AtomicU64>, post: Post) {
    std::thread::spawn(move || {
        let sum = sha256(&path, &|| now.load(Relaxed) == turn);
        post.give(Got::Sum(turn, sum.unwrap_or_else(|| "Could not read it".into())));
    });
}

fn sha256(path: &str, still: &dyn Fn() -> bool) -> Option<String> {
    use windows::Win32::Security::Cryptography::*;
    let mut file = std::fs::File::open(path).ok()?;
    let mut part = vec![0u8; 1 << 20];
    let mut out = [0u8; 32];
    // SAFETY: a hash of our own over buffers of ours, destroyed on every way out.
    unsafe {
        let mut hash = BCRYPT_HASH_HANDLE::default();
        BCryptCreateHash(BCRYPT_SHA256_ALG_HANDLE, &mut hash, None, None, 0).ok().ok()?;
        let read = loop {
            match file.read(&mut part) {
                Ok(0) => break true,
                Ok(n) if still() && BCryptHashData(hash, &part[..n], 0).is_ok() => {}
                _ => break false,
            }
        };
        let done = read && BCryptFinishHash(hash, &mut out, 0).is_ok();
        let _ = BCryptDestroyHash(hash);
        done.then(|| out.iter().map(|b| format!("{b:02x}")).collect())
    }
}

/// Counts for two seconds at most: a drive never ends.
fn holds(path: &str, still: &dyn Fn() -> bool) -> (u64, u64, u64, bool) {
    let (mut files, mut folders, mut bytes, mut todo) = (0, 0, 0, vec![std::path::PathBuf::from(path)]);
    let since = Instant::now();
    while let Some(dir) = todo.pop() {
        for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            // A link leads elsewhere, or around in a circle: it counts as a file of no size.
            let Ok(m) = e.metadata() else { continue };
            if m.is_dir() {
                folders += 1;
                todo.push(e.path());
            } else {
                files += 1;
                bytes += m.len();
            }
        }
        if since.elapsed() > Duration::from_secs(2) || !still() {
            return (files, folders, bytes, todo.is_empty());
        }
    }
    (files, folders, bytes, true)
}

/// Its lines, when it is a text.
fn words(path: &str) -> Option<Vec<String>> {
    let mut bytes = Vec::new();
    std::fs::File::open(path).ok()?.take(BYTES).read_to_end(&mut bytes).ok()?;
    text(&bytes).map(|t| wrapped(&t))
}

pub(super) fn text(bytes: &[u8]) -> Option<Cow<'_, str>> {
    let wide = |le: bool| {
        let units: Vec<u16> = bytes[2..].chunks_exact(2).map(|b| if le { u16::from_le_bytes([b[0], b[1]]) } else { u16::from_be_bytes([b[0], b[1]]) }).collect();
        String::from_utf16_lossy(&units)
    };
    match bytes {
        [] => return Some("".into()),
        [0xff, 0xfe, ..] => return Some(wide(true).into()),
        [0xfe, 0xff, ..] => return Some(wide(false).into()),
        _ => {}
    }
    if bytes.starts_with(b"%PDF") || bytes.iter().any(|b| *b == 0) {
        return None;
    }
    let bytes = bytes.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(bytes);
    match std::str::from_utf8(bytes) {
        Ok(s) => Some(s.into()),
        // Only the last letter was cut in two.
        Err(e) if bytes.len() - e.valid_up_to() < 4 => Some(String::from_utf8_lossy(&bytes[..e.valid_up_to()])),
        // The old way of writing letters, one byte each: still no control characters in it.
        Err(_) if !bytes.iter().any(|b| *b < 9) => Some(bytes.iter().map(|b| *b as char).collect::<String>().into()),
        Err(_) => None,
    }
}

/// In lines short enough to show, broken between words where that is possible.
fn wrapped(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    for line in text.lines() {
        let line = line.replace('\t', "    ");
        let mut rest: Vec<char> = line.trim_end().chars().filter(|c| !c.is_control()).collect();
        while rest.len() > WRAP {
            let cut = rest[..WRAP].iter().rposition(|c| *c == ' ').filter(|c| *c > WRAP / 2).map_or(WRAP, |c| c + 1);
            out.push(rest.drain(..cut).collect::<String>().trim_end().to_string());
        }
        out.push(rest.into_iter().collect());
    }
    out
}

/// The words under its name.
pub fn facts(row: &Row, holds: Option<(u64, u64, u64, bool)>) -> String {
    let when = folder::stamp(row.date);
    if row.dir {
        let Some((files, folders, bytes, all)) = holds else { return format!("Folder  ·  {when}") };
        let more = if all { "" } else { "more than " };
        let s = |n: u64| if n == 1 { "" } else { "s" };
        return format!("{more}{}  ·  {files} file{}, {folders} folder{}", folder::bytes(bytes), s(files), s(folders));
    }
    let kind = if row.ext().is_empty() { "File".into() } else { row.ext().to_uppercase() };
    format!("{kind}  ·  {}  ·  {when}", folder::bytes(row.size))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_has_its_fingerprint() {
        let at = std::env::temp_dir().join("meniscus-sum.txt");
        std::fs::write(&at, b"abc").unwrap();
        assert_eq!(sha256(&at.to_string_lossy(), &|| true).as_deref(), Some("ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"));
        assert_eq!(sha256(&at.to_string_lossy(), &|| false), None);
        let _ = std::fs::remove_file(at);
    }

    #[test]
    fn texts_are_told_from_other_files() {
        assert_eq!(text(b"hello").as_deref(), Some("hello"));
        assert_eq!(text(&[0xff, 0xfe, b'h', 0, b'i', 0]).as_deref(), Some("hi"));
        assert_eq!(text(&[0x89, b'P', b'N', b'G', 0, 0]), None);
        assert_eq!(text(b"%PDF-1.7 words"), None);
        // Cut in the middle of a letter, and an old text.
        assert_eq!(text("caf\u{e9}".as_bytes().split_last().unwrap().1).as_deref(), Some("caf"));
        assert_eq!(text(b"caf\xe9 au lait").as_deref(), Some("caf\u{e9} au lait"));
    }

    #[test]
    fn long_lines_break_between_words() {
        let long = "word ".repeat(60);
        let lines = wrapped(&long);
        assert!(lines.len() > 2 && lines.iter().all(|l| l.chars().count() <= WRAP && l.ends_with("word")), "{lines:?}");
        assert_eq!(wrapped(&"x".repeat(2 * WRAP + 1)).len(), 3);
        assert_eq!(wrapped("a\r\n\r\nb"), ["a", "", "b"]);
    }
}

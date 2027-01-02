//! The files that were opened last from here, kept by ourselves: Windows' own list may be off.

use std::os::windows::fs::MetadataExt;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

const MOST: usize = 80;

fn place() -> Option<PathBuf> {
    Some(crate::boot::home()?.join("opened.txt"))
}

/// When and which, the newest first. Times as files have them.
pub fn all() -> Vec<(u64, String)> {
    let text = place().and_then(|p| std::fs::read_to_string(p).ok()).unwrap_or_default();
    text.lines().filter_map(|l| l.split_once(' ')).filter_map(|(t, p)| Some((t.parse().ok()?, p.to_string()))).collect()
}

/// Remembers one, if that is wanted and it is a file with words, pictures or the like in it.
pub fn note(path: &str) {
    let path = path.to_string();
    std::thread::spawn(move || {
        let kind = crate::files::ending(&path);
        let temp = std::env::temp_dir().to_string_lossy().to_lowercase();
        if matches!(kind.as_str(), "" | "exe" | "lnk" | "url" | "msi" | "bat" | "cmd") || path.to_lowercase().starts_with(&temp) || !crate::config::Config::load().recents {
            return;
        }
        let Some(to) = place().filter(|_| std::fs::metadata(&path).is_ok_and(|m| m.file_attributes() & 16 == 0)) else { return };
        // From 1601 on, in steps of 100 ns.
        let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_nanos() as u64 / 100 + 116_444_736_000_000_000);
        let rest = all().into_iter().filter(|(_, p)| !p.eq_ignore_ascii_case(&path)).take(MOST - 1);
        let text: String = std::iter::once((now, path.clone())).chain(rest).map(|(t, p)| format!("{t} {p}\n")).collect();
        let _ = crate::config::write_atomic(&to, text.as_bytes());
    });
}

pub fn forget() {
    if let Some(p) = place() {
        let _ = std::fs::remove_file(p);
    }
}

//! What is not saved yet is kept: closing the window, a crash or a restart loses no words.

use super::text::{Code, Text};
use serde_json::{Value, json};
use std::path::PathBuf;

const CODES: [Code; 5] = [Code::Utf8, Code::Utf8Mark, Code::Utf16, Code::Utf16Big, Code::Ansi];
pub const ENDS: [&str; 3] = ["\r\n", "\n", "\r"];

fn place() -> Option<PathBuf> {
    Some(crate::boot::home()?.join("notepad.json"))
}

pub fn codes() -> [Code; 5] {
    CODES
}

/// Takes what is to be kept, as it is now.
pub fn picture<'a>(tabs: impl Iterator<Item = (Option<&'a str>, &'a Text)>) -> Vec<Value> {
    tabs.map(|(path, t)| json!({ "path": path, "code": CODES.iter().position(|c| *c == t.code), "end": ENDS.iter().position(|e| *e == t.end), "text": t.lines.join("\n") })).collect()
}

/// Written beside the last one first, which stays whole until the new one is.
pub fn write(all: &[Value]) {
    let Some(to) = place() else { return };
    if all.is_empty() {
        let _ = std::fs::remove_file(to);
        return;
    }
    if let Some(dir) = to.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let new = to.with_extension("new");
    if std::fs::write(&new, Value::from(all.to_vec()).to_string()).is_ok() {
        let _ = std::fs::rename(new, to);
    }
}

const MOST_RECENT: usize = 8;

fn recent_place() -> Option<PathBuf> {
    Some(place()?.with_file_name("notepad-recent.txt"))
}

/// Inserts `path` at the front of the recent list (case-insensitive dedup, capped at 8).
pub fn push_recent(list: &mut Vec<String>, path: &str) {
    if path.trim().is_empty() {
        return;
    }
    list.retain(|p| !p.eq_ignore_ascii_case(path));
    list.insert(0, path.to_string());
    list.truncate(MOST_RECENT);
}

pub fn recent() -> Vec<String> {
    let Some(p) = recent_place() else { return Vec::new() };
    std::fs::read_to_string(p)
        .ok()
        .map(|s| s.lines().filter(|l| !l.trim().is_empty()).take(MOST_RECENT).map(str::to_string).collect())
        .unwrap_or_default()
}

pub fn note_recent(path: &str) {
    let Some(to) = recent_place() else { return };
    let mut list = recent();
    push_recent(&mut list, path);
    if let Some(dir) = to.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let new = to.with_extension("new");
    if std::fs::write(&new, list.join("\n")).is_ok() {
        let _ = std::fs::rename(new, to);
    }
}

pub fn clear_recent() {
    if let Some(to) = recent_place() {
        let _ = std::fs::remove_file(to);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recent_list_dedups_and_caps_at_eight() {
        let mut list = Vec::new();
        for i in 1..=10 {
            push_recent(&mut list, &format!(r"C:\notes\file{i}.txt"));
        }
        assert_eq!(list.len(), 8);
        assert_eq!(list[0], r"C:\notes\file10.txt");
        assert_eq!(list[7], r"C:\notes\file3.txt");
        // Re-opening an older entry (different case) moves it to front without duplicating.
        push_recent(&mut list, r"c:\notes\FILE5.txt");
        assert_eq!(list.len(), 8);
        assert_eq!(list[0], r"c:\notes\FILE5.txt");
        assert!(!list[1..].iter().any(|p| p.eq_ignore_ascii_case(r"C:\notes\file5.txt")));
    }
}

pub fn read() -> Vec<(Option<String>, Text)> {
    let Some(all) = place().and_then(|p| std::fs::read(p).ok()).and_then(|b| serde_json::from_slice::<Value>(&b).ok()) else { return Vec::new() };
    let number = |v: &Value| v.as_u64().unwrap_or(0) as usize;
    let one = |v: &Value| {
        let text = Text::kept(v["text"].as_str()?, *CODES.get(number(&v["code"]))?, ENDS.get(number(&v["end"]))?);
        Some((v["path"].as_str().map(str::to_string), text))
    };
    all.as_array().into_iter().flatten().filter_map(one).collect()
}

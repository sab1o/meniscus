//! How each folder is shown, once the user chose it there: a list or tiles, and its order.

use std::path::{Path, PathBuf};

/// The ones chosen last are kept.
const MOST: usize = 600;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct View {
    pub list: bool,
    /// By name, date, kind or size.
    pub by: usize,
    pub down: bool,
}

fn place() -> Option<PathBuf> {
    Some(crate::boot::home()?.join("views.txt"))
}

/// `list 0 up C:\Folder`
fn parse(line: &str) -> Option<(View, &str)> {
    let mut parts = line.splitn(4, ' ');
    let list = parts.next()? == "list";
    let by = parts.next()?.parse().ok().filter(|b| *b < 4)?;
    let down = parts.next()? == "down";
    Some((View { list, by, down }, parts.next()?))
}

fn find(text: &str, folder: &str) -> Option<View> {
    text.lines().filter_map(parse).find(|(_, p)| p.eq_ignore_ascii_case(folder)).map(|(v, _)| v)
}

fn with(text: &str, folder: &str, v: View) -> String {
    let first = format!("{} {} {} {folder}", if v.list { "list" } else { "tiles" }, v.by, if v.down { "down" } else { "up" });
    let rest = text.lines().filter(|l| parse(l).is_some_and(|(_, p)| !p.eq_ignore_ascii_case(folder))).take(MOST - 1);
    std::iter::once(first.as_str()).chain(rest).fold(String::new(), |all, l| all + l + "\n")
}

pub fn of(folder: &str) -> Option<View> {
    find(&std::fs::read_to_string(place()?).ok()?, folder)
}

pub fn keep(folder: &str, v: View) {
    if let Some(to) = place() {
        let _ = put(&to, &with(&std::fs::read_to_string(&to).unwrap_or_default(), folder, v));
    }
}

/// The tabs of the window that closed last: which one was in front, then a folder a line.
pub fn left(tabs: &[String], now: usize) {
    if let Some(to) = place() {
        let _ = put(&to.with_file_name("tabs.txt"), &format!("{now}\n{}", tabs.join("\n")));
    }
}

/// The same, without folders that are gone. `there`: whether one can be opened.
pub fn last(there: impl Fn(&str) -> bool) -> Option<(Vec<String>, usize)> {
    let text = std::fs::read_to_string(place()?.with_file_name("tabs.txt")).ok()?;
    let (now, tabs) = text.split_once('\n')?;
    let now = now.parse::<usize>().ok()?;
    let all: Vec<&str> = tabs.lines().collect();
    let at = all.iter().take(now).filter(|p| there(p)).count();
    let tabs: Vec<String> = all.into_iter().filter(|p| there(p)).map(String::from).collect();
    (!tabs.is_empty()).then(|| (at.min(tabs.len() - 1), tabs)).map(|(at, tabs)| (tabs, at))
}

fn put(to: &Path, text: &str) -> std::io::Result<()> {
    let new = to.with_extension("new");
    std::fs::write(&new, text)?;
    std::fs::rename(new, to)
}

pub fn any() -> bool {
    place().is_some_and(|p| p.exists())
}

/// Every folder is shown as Settings say again.
pub fn forget() {
    if let Some(p) = place() {
        let _ = std::fs::remove_file(p);
    }
}

/// Keeps whether split view is open and its divider ratio for the next window.
pub fn keep_split(on: bool, ratio: f32) {
    if let Some(to) = place() {
        let text = if on { format!("{:.4}\n", ratio.clamp(0.25, 0.75)) } else { String::new() };
        let _ = put(&to.with_file_name("split.txt"), &text);
    }
}

/// The saved split ratio, if split view was left open.
pub fn split() -> Option<f32> {
    let text = std::fs::read_to_string(place()?.with_file_name("split.txt")).ok()?;
    let ratio = text.trim().parse::<f32>().ok()?;
    (ratio.is_finite() && (0.25..=0.75).contains(&ratio)).then_some(ratio)
}

#[test]
fn each_folder_has_its_own() {
    let (tiles, sizes) = (View { list: false, by: 0, down: false }, View { list: true, by: 3, down: true });
    let text = with(&with("", r"C:\My pictures", tiles), r"C:\Big", sizes);
    assert_eq!(find(&text, r"c:\my Pictures"), Some(tiles));
    assert_eq!(find(&text, r"C:\Big"), Some(sizes));
    assert_eq!(find(&text, r"C:\"), None);
    let text = with(&text, r"C:\Big", tiles);
    assert_eq!((find(&text, r"C:\Big"), text.lines().count()), (Some(tiles), 2));
}

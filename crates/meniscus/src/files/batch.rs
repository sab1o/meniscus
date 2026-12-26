//! Batch renaming: pattern with `#` numbering or find-and-replace, keeping endings,
//! handling swaps via temporary names, and reporting any individual failures.

use std::collections::{HashMap, HashSet};
use std::path::Path;
use windows::Win32::Foundation::ERROR_ALREADY_EXISTS;
use windows::Win32::Storage::FileSystem::MoveFileW;
use windows::Win32::UI::Shell::{SHCNE_RENAMEFOLDER, SHCNE_RENAMEITEM, SHCNF_PATHW, SHChangeNotify};
use windows_core::HSTRING;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Pattern,
    Replace,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Plan {
    pub old_path: String,
    pub old_name: String,
    pub new_name: String,
    pub error: Option<&'static str>,
}

/// Splits a filename into `(stem, dot_and_ext)`. Directories and dotfiles without
/// a second dot keep the whole name as the stem.
pub fn split_stem_ext(name: &str, dir: bool) -> (&str, &str) {
    if dir {
        return (name, "");
    }
    match name.rfind('.') {
        Some(i) if i > 0 => (&name[..i], &name[i..]),
        _ => (name, ""),
    }
}

/// Formats `pattern` replacing the last consecutive run of `#` with `index`
/// zero-padded to the run's length, then keeps `ext`.
pub fn pattern_name(pattern: &str, index: u64, ext: &str) -> String {
    let bytes = pattern.as_bytes();
    let mut end = bytes.len();
    while end > 0 && bytes[end - 1] != b'#' {
        end -= 1;
    }
    if end == 0 {
        return format!("{pattern}{ext}");
    }
    let mut start = end;
    while start > 0 && bytes[start - 1] == b'#' {
        start -= 1;
    }
    let width = end - start;
    format!("{}{index:0width$}{}{ext}", &pattern[..start], &pattern[end..])
}

/// Replaces occurrences of `find` with `with` in the stem only, keeping `ext`.
pub fn replace_name(old: &str, dir: bool, find: &str, with: &str) -> String {
    if find.is_empty() {
        return old.to_string();
    }
    let (stem, ext) = split_stem_ext(old, dir);
    format!("{}{ext}", stem.replace(find, with))
}

/// Validates a single Windows file or folder name.
pub fn forbidden(name: &str) -> Option<&'static str> {
    if name.is_empty() || name.trim().is_empty() {
        return Some("Empty name");
    }
    if name.encode_utf16().count() > 255 {
        return Some("Name too long");
    }
    if name.chars().any(|c| c.is_control() || matches!(c, '\\' | '/' | ':' | '*' | '?' | '"' | '<' | '>' | '|')) {
        return Some("Forbidden character");
    }
    if name.ends_with(['.', ' ']) {
        return Some("Cannot end with dot or space");
    }
    let stem = name.split('.').next().unwrap_or(name).trim_end();
    let reserved = matches!(
        stem.to_ascii_uppercase().as_str(),
        "CON" | "PRN" | "AUX" | "NUL"
            | "COM1" | "COM2" | "COM3" | "COM4" | "COM5" | "COM6" | "COM7" | "COM8" | "COM9"
            | "LPT1" | "LPT2" | "LPT3" | "LPT4" | "LPT5" | "LPT6" | "LPT7" | "LPT8" | "LPT9"
    );
    if reserved {
        return Some("Reserved name");
    }
    None
}

/// Computes the live preview for a batch rename, marking forbidden names and clashes.
/// `items`: `(path, name, is_dir)` in display order.
/// `existing`: all item names currently in the same folder.
pub fn preview(
    items: &[(String, String, bool)],
    existing: &[String],
    mode: Mode,
    pattern: &str,
    start: u64,
    find: &str,
    with: &str,
) -> Vec<Plan> {
    let renamed: HashSet<String> = items.iter().map(|(_, n, _)| n.to_lowercase()).collect();
    let untouched: HashSet<String> = existing
        .iter()
        .map(|n| n.to_lowercase())
        .filter(|n| !renamed.contains(n))
        .collect();

    let mut plans: Vec<Plan> = items
        .iter()
        .enumerate()
        .map(|(i, (path, name, dir))| {
            let new_name = match mode {
                Mode::Pattern => {
                    let (_, ext) = split_stem_ext(name, *dir);
                    pattern_name(pattern, start.saturating_add(i as u64), ext)
                }
                Mode::Replace => replace_name(name, *dir, find, with),
            };
            let error = forbidden(&new_name);
            Plan { old_path: path.clone(), old_name: name.clone(), new_name, error }
        })
        .collect();

    let mut counts: HashMap<String, usize> = HashMap::new();
    for p in &plans {
        if p.error.is_none() {
            *counts.entry(p.new_name.to_lowercase()).or_default() += 1;
        }
    }
    for p in &mut plans {
        if p.error.is_some() {
            continue;
        }
        let low = p.new_name.to_lowercase();
        if counts.get(&low).copied().unwrap_or(0) > 1 {
            p.error = Some("Duplicate name");
        } else if untouched.contains(&low) {
            p.error = Some("Already exists");
        }
    }
    plans
}

pub fn has_errors(plans: &[Plan]) -> bool {
    plans.iter().any(|p| p.error.is_some())
}

pub fn has_changes(plans: &[Plan]) -> bool {
    plans.iter().any(|p| p.old_name != p.new_name)
}

/// True when every `(was, now)` pair stays inside the same parent folder.
pub fn same_folder(pairs: &[(String, String)]) -> bool {
    pairs.iter().all(|(a, b)| Path::new(a).parent() == Path::new(b).parent())
}

fn move_no_replace(from: &Path, to: &Path) -> windows_core::Result<()> {
    let (old, new) = (HSTRING::from(from), HSTRING::from(to));
    // SAFETY: both HSTRINGs outlive the Win32 calls; MoveFileW never replaces an existing file.
    unsafe {
        MoveFileW(&old, &new)?;
        let what = if to.is_dir() { SHCNE_RENAMEFOLDER } else { SHCNE_RENAMEITEM };
        SHChangeNotify(what, SHCNF_PATHW, Some(old.as_ptr().cast()), Some(new.as_ptr().cast()));
    }
    Ok(())
}

fn unique_temp(dir: &Path, seq: &mut u64) -> std::path::PathBuf {
    let pid = std::process::id();
    let candidate = dir.join(format!(".meniscus-ren-{pid}-{}", *seq));
    *seq += 1;
    candidate
}

fn rollback_name(cur: &Path, orig: &Path) -> Option<String> {
    if move_no_replace(cur, orig).is_ok() {
        return None;
    }
    let dir = orig.parent()?;
    let name = orig.file_name()?.to_string_lossy();
    let (stem, ext) = split_stem_ext(&name, cur.is_dir());
    for n in 2..1000u32 {
        let candidate_name = format!("{stem} ({n}){ext}");
        let candidate = dir.join(&candidate_name);
        // MoveFileW fails with ERROR_ALREADY_EXISTS without overwriting, avoiding TOCTOU races.
        if move_no_replace(cur, &candidate).is_ok() {
            return Some(candidate_name);
        }
    }
    None
}

/// Executes `(old_path, new_name)` renames in the same directory without overwriting.
/// Chains (`a->b, b->c`), cycles, and swaps (`a->b, b->a`) stage any item whose old name
/// is targeted by another item first, so every destination is free in phase 2.
/// Returns `(moved: Vec<(old_path, new_path)>, failed: Vec<(old_name, reason)>)`.
pub fn execute(pairs: &[(String, String)]) -> (Vec<(String, String)>, Vec<(String, String)>) {
    let mut moved = Vec::new();
    let mut failed = Vec::new();
    let active: Vec<(&str, &str)> = pairs
        .iter()
        .filter_map(|(old, new_name)| {
            let old_name = Path::new(old).file_name()?.to_string_lossy();
            (old_name != new_name.as_str()).then_some((old.as_str(), new_name.as_str()))
        })
        .collect();
    if active.is_empty() {
        return (moved, failed);
    }

    // Collect every lowercased target path that differs from its own source path.
    // Any item whose OLD name appears here must vacate its spot in phase 1.
    let targets: HashSet<String> = active
        .iter()
        .filter_map(|(old, new_name)| {
            if forbidden(new_name).is_some() {
                return None;
            }
            let dir = Path::new(old).parent()?;
            let target_low = dir.join(new_name).to_string_lossy().to_lowercase();
            let old_low = old.to_lowercase();
            (target_low != old_low).then_some(target_low)
        })
        .collect();

    let mut staged: Vec<(std::path::PathBuf, std::path::PathBuf, std::path::PathBuf, String)> = Vec::new();
    let mut seq = 0u64;

    // Phase 1: vacate every source whose old name is targeted by another item.
    for (old_s, new_name) in active {
        let old_path = Path::new(old_s).to_path_buf();
        let old_name = old_path.file_name().unwrap_or_default().to_string_lossy().into_owned();
        let Some(dir) = old_path.parent() else {
            failed.push((old_name, "Could not find this file\u{2019}s folder".into()));
            continue;
        };
        if let Some(err) = forbidden(new_name) {
            failed.push((old_name, err.into()));
            continue;
        }
        let target = dir.join(new_name);
        let old_low = old_s.to_lowercase();
        if targets.contains(&old_low) {
            let mut moved_tmp = None;
            let mut last_err = None;
            for _ in 0..16 {
                let tmp = unique_temp(dir, &mut seq);
                match move_no_replace(&old_path, &tmp) {
                    Ok(()) => {
                        moved_tmp = Some(tmp);
                        break;
                    }
                    Err(e) if e.code() == ERROR_ALREADY_EXISTS.to_hresult() => last_err = Some(e),
                    Err(e) => {
                        last_err = Some(e);
                        break;
                    }
                }
            }
            match moved_tmp {
                Some(tmp) => staged.push((tmp, old_path, target, old_name)),
                None => {
                    let msg = last_err.map_or_else(|| "Could not stage rename".into(), |e| crate::fileops::why(e.code(), &old_name));
                    failed.push((old_name, msg));
                }
            }
        } else {
            staged.push((old_path.clone(), old_path, target, old_name));
        }
    }

    // Phase 2: move each staged item to its final name; roll back temp name cleanly on failure.
    for (cur, orig, target, old_name) in staged {
        if let Err(e) = move_no_replace(&cur, &target) {
            let mut reason = if e.code() == ERROR_ALREADY_EXISTS.to_hresult() {
                "Name already exists".into()
            } else {
                crate::fileops::why(e.code(), &old_name)
            };
            if cur != orig {
                if let Some(saved_as) = rollback_name(&cur, &orig) {
                    reason = format!("{reason} (kept as \u{201c}{saved_as}\u{201d})");
                }
            }
            failed.push((old_name, reason));
        } else {
            moved.push((orig.to_string_lossy().into_owned(), target.to_string_lossy().into_owned()));
        }
    }
    (moved, failed)
}

/// Formats a concise message describing failed items in a batch rename.
pub fn failure_message(failed: &[(String, String)]) -> String {
    match failed {
        [] => String::new(),
        [(name, why)] => format!("Could not rename \u{201c}{name}\u{201d}: {why}"),
        all => {
            let shown: Vec<String> = all.iter().take(5).map(|(n, _)| n.clone()).collect();
            let more = if all.len() > 5 { format!(" and {} more", all.len() - 5) } else { String::new() };
            format!("Could not rename: {}{more}.", shown.join(", "))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pattern_keeps_endings_and_pads() {
        let items = vec![
            (r"C:\d\a.jpg".into(), "a.jpg".into(), false),
            (r"C:\d\b.png".into(), "b.png".into(), false),
            (r"C:\d\sub".into(), "sub".into(), true),
        ];
        let existing = vec!["a.jpg".into(), "b.png".into(), "sub".into(), "other.txt".into()];
        let plans = preview(&items, &existing, Mode::Pattern, "Trip ##", 1, "", "");
        assert_eq!(plans.iter().map(|p| p.new_name.as_str()).collect::<Vec<_>>(), ["Trip 01.jpg", "Trip 02.png", "Trip 03"]);
        assert!(!has_errors(&plans));

        let plans = preview(&items, &existing, Mode::Pattern, "Shot ###", 9, "", "");
        assert_eq!(plans.iter().map(|p| p.new_name.as_str()).collect::<Vec<_>>(), ["Shot 009.jpg", "Shot 010.png", "Shot 011"]);
    }

    #[test]
    fn replace_keeps_endings_and_flags_clashes_and_forbidden() {
        let items = vec![
            (r"C:\d\foo_1.txt".into(), "foo_1.txt".into(), false),
            (r"C:\d\foo_2.txt".into(), "foo_2.txt".into(), false),
        ];
        let existing = vec!["foo_1.txt".into(), "foo_2.txt".into(), "bar_1.txt".into()];
        let plans = preview(&items, &existing, Mode::Replace, "", 1, "foo", "bar");
        assert_eq!(plans[0].new_name, "bar_1.txt");
        assert_eq!(plans[0].error, Some("Already exists"));
        assert_eq!(plans[1].new_name, "bar_2.txt");
        assert_eq!(plans[1].error, None);
        assert!(has_errors(&plans));

        // Duplicate target within batch
        let plans = preview(&items, &existing, Mode::Pattern, "same", 1, "", "");
        assert_eq!(plans[0].error, Some("Duplicate name"));
        assert_eq!(plans[1].error, Some("Duplicate name"));

        // Forbidden characters and reserved names
        assert_eq!(forbidden("a:b"), Some("Forbidden character"));
        assert_eq!(forbidden("CON.txt"), Some("Reserved name"));
        assert_eq!(forbidden("trail."), Some("Cannot end with dot or space"));
        assert_eq!(forbidden(""), Some("Empty name"));
        assert_eq!(forbidden(&"a".repeat(256)), Some("Name too long"));
        assert_eq!(forbidden("ok.txt"), None);
        assert_eq!(forbidden("holiday-🦀.png"), None);
    }

    #[test]
    fn execute_swaps_and_cycles_and_undoes() {
        let dir = std::env::temp_dir().join(format!("meniscus-batch-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let a = dir.join("a.txt");
        let b = dir.join("b.txt");
        let c = dir.join("c.txt");
        std::fs::write(&a, "A").unwrap();
        std::fs::write(&b, "B").unwrap();
        std::fs::write(&c, "C").unwrap();

        // 2-cycle swap a <-> b
        let pairs = vec![
            (a.to_string_lossy().into_owned(), "b.txt".into()),
            (b.to_string_lossy().into_owned(), "a.txt".into()),
        ];
        let (moved, failed) = execute(&pairs);
        assert!(failed.is_empty(), "{failed:?}");
        assert_eq!(moved.len(), 2);
        assert_eq!(std::fs::read_to_string(&a).unwrap(), "B");
        assert_eq!(std::fs::read_to_string(&b).unwrap(), "A");

        // Undo the swap cleanly
        let undo_pairs: Vec<(String, String)> = moved
            .iter()
            .filter_map(|(was, now)| Some((now.clone(), Path::new(was).file_name()?.to_string_lossy().into_owned())))
            .collect();
        let (undone, ufailed) = execute(&undo_pairs);
        assert!(ufailed.is_empty(), "{ufailed:?}");
        assert_eq!(undone.len(), 2);
        assert_eq!(std::fs::read_to_string(&a).unwrap(), "A");
        assert_eq!(std::fs::read_to_string(&b).unwrap(), "B");

        // 3-cycle a->b->c->a
        let pairs = vec![
            (a.to_string_lossy().into_owned(), "b.txt".into()),
            (b.to_string_lossy().into_owned(), "c.txt".into()),
            (c.to_string_lossy().into_owned(), "a.txt".into()),
        ];
        let (moved, failed) = execute(&pairs);
        assert!(failed.is_empty(), "{failed:?}");
        assert_eq!(moved.len(), 3);
        assert_eq!(std::fs::read_to_string(&a).unwrap(), "C");
        assert_eq!(std::fs::read_to_string(&b).unwrap(), "A");
        assert_eq!(std::fs::read_to_string(&c).unwrap(), "B");

        // Partial failure leaves others done
        let bad = dir.join("missing.txt");
        let pairs = vec![
            (a.to_string_lossy().into_owned(), "x.txt".into()),
            (bad.to_string_lossy().into_owned(), "y.txt".into()),
        ];
        let (moved, failed) = execute(&pairs);
        assert_eq!(moved.len(), 1);
        assert_eq!(failed.len(), 1);
        assert!(dir.join("x.txt").exists());
        assert_eq!(failed[0].0, "missing.txt");

        std::fs::remove_dir_all(&dir).unwrap();
    }

    fn no_temp_left(dir: &Path) {
        for entry in std::fs::read_dir(dir).unwrap().flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            assert!(!name.starts_with(".meniscus-ren-"), "leftover temp file: {name}");
        }
    }

    fn undo_all(moved: &[(String, String)]) {
        let pairs: Vec<(String, String)> = moved
            .iter()
            .filter_map(|(was, now)| Some((now.clone(), Path::new(was).file_name()?.to_string_lossy().into_owned())))
            .collect();
        let (_, failed) = execute(&pairs);
        assert!(failed.is_empty(), "undo failed: {failed:?}");
    }

    #[test]
    fn chains_up_and_down_in_every_order_and_undo() {
        let base = std::env::temp_dir().join(format!("meniscus-chains-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        // Up chain a->b, b->c in both orders
        for (idx, order) in [[("a.txt", "b.txt"), ("b.txt", "c.txt")], [("b.txt", "c.txt"), ("a.txt", "b.txt")]].into_iter().enumerate() {
            let dir = base.join(format!("up-{idx}"));
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(dir.join("a.txt"), "A").unwrap();
            std::fs::write(dir.join("b.txt"), "B").unwrap();
            let pairs: Vec<_> = order.iter().map(|(f, t)| (dir.join(f).to_string_lossy().into_owned(), (*t).into())).collect();
            let (moved, failed) = execute(&pairs);
            assert!(failed.is_empty(), "up-{idx}: {failed:?}");
            no_temp_left(&dir);
            assert_eq!(std::fs::read_to_string(dir.join("b.txt")).unwrap(), "A");
            assert_eq!(std::fs::read_to_string(dir.join("c.txt")).unwrap(), "B");
            assert!(!dir.join("a.txt").exists());
            undo_all(&moved);
            assert_eq!(std::fs::read_to_string(dir.join("a.txt")).unwrap(), "A");
            assert_eq!(std::fs::read_to_string(dir.join("b.txt")).unwrap(), "B");
            assert!(!dir.join("c.txt").exists());
            no_temp_left(&dir);
        }
        // Down chain c->b, b->a in both orders
        for (idx, order) in [[("c.txt", "b.txt"), ("b.txt", "a.txt")], [("b.txt", "a.txt"), ("c.txt", "b.txt")]].into_iter().enumerate() {
            let dir = base.join(format!("dn-{idx}"));
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(dir.join("b.txt"), "B").unwrap();
            std::fs::write(dir.join("c.txt"), "C").unwrap();
            let pairs: Vec<_> = order.iter().map(|(f, t)| (dir.join(f).to_string_lossy().into_owned(), (*t).into())).collect();
            let (moved, failed) = execute(&pairs);
            assert!(failed.is_empty(), "dn-{idx}: {failed:?}");
            no_temp_left(&dir);
            assert_eq!(std::fs::read_to_string(dir.join("a.txt")).unwrap(), "B");
            assert_eq!(std::fs::read_to_string(dir.join("b.txt")).unwrap(), "C");
            assert!(!dir.join("c.txt").exists());
            undo_all(&moved);
            assert_eq!(std::fs::read_to_string(dir.join("b.txt")).unwrap(), "B");
            assert_eq!(std::fs::read_to_string(dir.join("c.txt")).unwrap(), "C");
            assert!(!dir.join("a.txt").exists());
            no_temp_left(&dir);
        }
        std::fs::remove_dir_all(&base).unwrap();
    }

    #[test]
    fn hundred_numbered_files_shift_up_and_down_and_undo() {
        let dir = std::env::temp_dir().join(format!("meniscus-100-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        for i in 1..=100 {
            std::fs::write(dir.join(format!("Item {i:03}.txt")), format!("{i}")).unwrap();
        }
        // Shift up by 1 (Item 001..100 -> Item 002..101)
        let up: Vec<_> = (1..=100).map(|i| (dir.join(format!("Item {i:03}.txt")).to_string_lossy().into_owned(), format!("Item {:03}.txt", i + 1))).collect();
        let (moved, failed) = execute(&up);
        assert!(failed.is_empty(), "{failed:?}");
        no_temp_left(&dir);
        assert!(!dir.join("Item 001.txt").exists());
        assert_eq!(std::fs::read_to_string(dir.join("Item 002.txt")).unwrap(), "1");
        assert_eq!(std::fs::read_to_string(dir.join("Item 101.txt")).unwrap(), "100");
        undo_all(&moved);
        assert_eq!(std::fs::read_to_string(dir.join("Item 001.txt")).unwrap(), "1");
        assert_eq!(std::fs::read_to_string(dir.join("Item 100.txt")).unwrap(), "100");
        no_temp_left(&dir);

        // Shift down by 1 in reverse order (Item 001..100 -> Item 000..099)
        let down: Vec<_> = (1..=100).rev().map(|i| (dir.join(format!("Item {i:03}.txt")).to_string_lossy().into_owned(), format!("Item {:03}.txt", i - 1))).collect();
        let (moved, failed) = execute(&down);
        assert!(failed.is_empty(), "{failed:?}");
        no_temp_left(&dir);
        assert_eq!(std::fs::read_to_string(dir.join("Item 000.txt")).unwrap(), "1");
        assert_eq!(std::fs::read_to_string(dir.join("Item 099.txt")).unwrap(), "100");
        assert!(!dir.join("Item 100.txt").exists());
        undo_all(&moved);
        assert_eq!(std::fs::read_to_string(dir.join("Item 001.txt")).unwrap(), "1");
        assert_eq!(std::fs::read_to_string(dir.join("Item 100.txt")).unwrap(), "100");
        no_temp_left(&dir);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn case_only_and_case_swap_and_rollback_without_leftover_temps() {
        use std::os::windows::fs::OpenOptionsExt;
        let dir = std::env::temp_dir().join(format!("meniscus-case-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        // Case-only rename A.txt -> a.txt and undo
        let upper = dir.join("A.txt");
        std::fs::write(&upper, "hello").unwrap();
        let (moved, failed) = execute(&[(upper.to_string_lossy().into_owned(), "a.txt".into())]);
        assert!(failed.is_empty(), "{failed:?}");
        assert!(std::fs::read_dir(&dir).unwrap().flatten().any(|e| e.file_name() == "a.txt"));
        undo_all(&moved);
        assert!(std::fs::read_dir(&dir).unwrap().flatten().any(|e| e.file_name() == "A.txt"));

        // Case swap A.txt -> b.txt, B.txt -> a.txt
        let b_up = dir.join("B.txt");
        std::fs::write(&b_up, "world").unwrap();
        let (moved, failed) = execute(&[
            (upper.to_string_lossy().into_owned(), "b.txt".into()),
            (b_up.to_string_lossy().into_owned(), "a.txt".into()),
        ]);
        assert!(failed.is_empty(), "{failed:?}");
        no_temp_left(&dir);
        let names: HashSet<String> = std::fs::read_dir(&dir).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
        assert!(names.contains("a.txt") && names.contains("b.txt"), "{names:?}");
        assert_eq!(std::fs::read_to_string(dir.join("b.txt")).unwrap(), "hello");
        assert_eq!(std::fs::read_to_string(dir.join("a.txt")).unwrap(), "world");
        undo_all(&moved);
        no_temp_left(&dir);

        // Held-open target: rollback never leaves any .meniscus-ren-* temp file behind
        let c = dir.join("c.txt");
        std::fs::write(&c, "locked").unwrap();
        let held = std::fs::OpenOptions::new().read(true).share_mode(1).open(&c).unwrap();
        let (_, failed) = execute(&[
            (upper.to_string_lossy().into_owned(), "B.txt".into()),
            (b_up.to_string_lossy().into_owned(), "c.txt".into()),
        ]);
        drop(held);
        assert!(!failed.is_empty());
        no_temp_left(&dir);
        // If B.txt was occupied by A.txt, B.txt was rescued to "B (2).txt" and mentioned in the error
        assert!(
            failed.iter().any(|(_, why)| why.contains("kept as")),
            "expected fallback name in failure message, got {failed:?}"
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }
}

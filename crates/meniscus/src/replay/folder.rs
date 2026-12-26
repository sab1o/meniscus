//! The app in front on the recorded screen when Save was pressed. Never use a document or tab title.
use shelldata::{apps, items};
use std::os::windows::fs::MetadataExt;
use std::path::{Path, PathBuf};
use windows::Win32::Foundation::{HWND, POINT};
use windows::Win32::Graphics::Gdi::{MONITOR_DEFAULTTONULL, MONITOR_DEFAULTTOPRIMARY, MonitorFromPoint, MonitorFromWindow};
use windows::Win32::Storage::FileSystem::FILE_ATTRIBUTE_REPARSE_POINT;
use windows::Win32::UI::WindowsAndMessaging::*;

pub(super) fn app(front: HWND) -> Option<String> {
    let mut pid = 0;
    let mut class = [0; 256];
    // SAFETY: query a window that may already be gone.
    let class = unsafe {
        if front.is_invalid() || !IsWindowVisible(front).as_bool() || IsIconic(front).as_bool()
            || MonitorFromWindow(front, MONITOR_DEFAULTTONULL) != MonitorFromPoint(POINT::default(), MONITOR_DEFAULTTOPRIMARY) {
            return None;
        }
        GetWindowThreadProcessId(front, Some(&mut pid));
        let n = GetClassNameW(front, &mut class);
        String::from_utf16_lossy(&class[..n.max(0) as usize]).to_ascii_lowercase()
    };
    match class.as_str() {
        "" | "progman" | "workerw" | "shell_traywnd" | "shell_secondarytraywnd" | "#32768" => return None,
        "meniscus.files" | "cabinetwclass" | "explorewclass" => return Some("Files".into()),
        "meniscus.note" => return Some("Notepad".into()),
        "meniscus.play" => return Some("Player".into()),
        "meniscus.view" => return Some("Pictures".into()),
        "meniscus.tasks" => return Some("Task Manager".into()),
        "meniscus.settings" => return Some("Settings".into()),
        c if c.starts_with("meniscus.") => return None,
        _ => {}
    }
    let path = items::process_path(pid)?;
    let stem = apps::name_of(&path);
    if matches!(stem.to_ascii_lowercase().as_str(), "explorer" | "shellexperiencehost" | "startmenuexperiencehost" | "searchhost" | "searchapp" | "textinputhost" | "lockapp") {
        return None;
    }
    let framed = class == "applicationframewindow";
    let id = if framed { items::window_app_id(front) } else { items::process_app_id(pid) };
    if let Some(id) = id {
        let name = apps::name_of(&format!(r"shell:appsfolder\{id}"));
        if !name.is_empty() && !name.contains('!') {
            return Some(name);
        }
    }
    (!framed).then(|| crate::art::called(stem, &path))
}

fn component(name: &str) -> Option<String> {
    let name: String = name.trim().chars().take(72).map(|c| {
        if c.is_control() || r#"<>:"/\|?*"#.contains(c) { '_' } else { c }
    }).collect();
    let name = name.trim_end_matches(['.', ' ']);
    let first = name.split('.').next()?.trim().to_ascii_uppercase();
    let numbered = first.strip_prefix("COM").or_else(|| first.strip_prefix("LPT"));
    if first.is_empty() || matches!(first.as_str(), "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$")
        || numbered.is_some_and(|s| s.chars().count() == 1 && "0123456789\u{b9}\u{b2}\u{b3}".contains(s)) {
        return None;
    }
    Some(name.into())
}

pub(super) fn choose(root: &Path, app: Option<&str>) -> PathBuf {
    if let Some(name) = app.and_then(component) {
        let dir = root.join(name);
        if std::fs::create_dir(&dir).is_ok() || dir.symlink_metadata().is_ok_and(|m| m.is_dir() && m.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT.0 == 0) {
            return dir;
        }
    }
    root.to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_safe_app_folders_below_replays() {
        let root = std::env::temp_dir().join(format!("meniscus-folders-{}", std::process::id()));
        std::fs::create_dir(&root).unwrap();
        for bad in [None, Some(".."), Some("NUL.txt"), Some("COM1"), Some("..\\outside"), Some(" ")] {
            assert_eq!(choose(&root, bad), root);
        }
        for _ in 0..2 {
            assert_eq!(choose(&root, Some("Game: A/B. ")), root.join("Game_ A_B"));
        }
        std::fs::write(root.join("Taken"), []).unwrap();
        assert_eq!(choose(&root, Some("Taken")), root);
        std::fs::remove_dir_all(root).unwrap();
    }
}

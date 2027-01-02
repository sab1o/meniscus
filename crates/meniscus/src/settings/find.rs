//! Finds settings by what the user calls them: by their names, by other words for the same thing,
//! by what can be chosen there, and with a slip of the fingers in it.

use super::Tab;

/// A row of a page, as it can be found.
#[derive(Clone, Debug)]
pub struct Spot {
    pub tab: Tab,
    pub page: &'static str,
    pub card: String,
    pub name: String,
    /// What can be chosen in it.
    pub choices: String,
    /// What the page says about its card.
    pub note: String,
}

/// Words that mean the same here.
const SAME: &[&[&str]] = &[
    &["dock", "taskbar", "bar"],
    &["launcher", "start", "startmenu", "menu"],
    &["appearance", "theme", "dark", "light", "night", "day", "mode", "black", "white"],
    &["glass", "transparency", "transparent", "opacity", "clear", "blur", "frosted", "see", "liquid"],
    &["color", "colour", "accent", "tint", "blue", "pink", "green"],
    &["moves", "motion", "animation", "animations", "animate", "effects", "rises", "smooth", "lag"],
    &["clock", "time", "date", "day", "calendar", "hour"],
    &["size", "small", "large", "big", "bigger", "smaller", "scale", "zoom", "huge", "tiny"],
    &["folder", "folders", "directory", "directories"],
    &["files", "file", "explorer"],
    &["notepad", "text", "editor", "txt"],
    &["endings", "ending", "extension", "extensions", "type"],
    &["bin", "trash", "recycle", "garbage", "deleted"],
    &["sign", "startup", "boot", "autostart", "login", "logon"],
    &["alt", "tab", "alttab", "switcher", "switch"],
    &["previews", "preview", "thumbnail", "thumbnails", "peek"],
    &["linux", "wsl", "ubuntu"],
    &["cloud", "onedrive", "dropbox", "icloud", "drive"],
    &["network", "nas", "server", "shared"],
    &["default", "standard"],
    &["letters", "font", "fonts", "fontsize"],
    &["wrap", "break"],
    &["place", "position", "left", "middle", "center", "centre", "align", "side", "corner"],
    &["hide", "hides", "autohide", "disappear", "hidden", "invisible"],
    &["delay", "after", "wait", "timeout", "comes"],
    &["speed", "slow", "fast"],
    &["task", "tasks", "taskmgr", "process", "processes", "manager", "escape", "esc"],
    &["run", "runbox", "command", "winr", "shortcut"],
    &["emoji", "emojis", "symbol", "symbols", "kaomoji", "smileys"],
    &["control", "quick", "panel"],
    &["center", "centre", "panel"],
    &["media", "music", "song", "playing", "player"],
    &["format", "dates"],
    &["iso", "universal"],
    &["binary", "1024"],
    &["decimal", "1000"],
    &["units", "bytes", "kb", "kilobyte"],
    &["screen", "monitor", "monitors", "display", "screens"],
    &["remember", "history", "recent", "last", "resume", "restore", "tabs"],
    &["paste", "copy", "clipboard"],
    &["pictures", "images", "photos", "picture", "image"],
    &["web", "internet", "google", "bing", "online", "search"],
    &["name", "account", "user", "profile", "avatar"],
    &["archives", "archive", "zip", "rar", "7z"],
    &["sidebar", "side", "panel"],
    &["home", "favorites", "favourites"],
    &["rows", "spacing", "compact", "density", "grid"],
    &["single", "one", "double"],
    &["click", "clicking", "mouse", "button"],
    &["reset", "restore", "defaults", "factory"],
    &["version", "about", "info"],
    &["updates", "upgrade", "newest"],
    &["learn", "learns", "learned", "habits", "suggestions", "ranking"],
    &["calculator", "calculate", "sums", "math", "convert", "conversion", "answers"],
    &["power", "sleep", "restart", "shutdown"],
    &["names", "labels", "titles"],
    &["replay", "clip", "clips", "record", "recording", "video", "game", "capture"],
    &["videos", "films", "movies", "player"],
    &["keyboard", "input"],
    &["language", "translation", "translate", "locale"],
    &["sharing", "shares", "share", "discord", "stream", "zoom", "teams", "obs", "record", "recording"],
];

/// Cards and rows with a new name, and what they were called before: they are still found by that.
const BEFORE: &[(&str, &str)] = &[
    ("Control Center", "Clock panel, panel behind the clock, quick settings"),
    ("Beside the clock", "Corner"),
    ("Mode", "Appearance"),
    ("Text size", "Font and lines, font, font size"),
    ("Accent color", "Color"),
    ("Smaller controls everywhere", "Compact"),
    ("Variant", "Glass transparency, frosted"),
    ("Hide after", "Hides after"),
    ("Show again", "Comes back"),
    ("Sliding speed", "Speed"),
    ("Web search", "The web"),
    ("Search results", "Search finds"),
    ("Search history", "Search habits"),
    ("Only windows on this screen", "Only from the screen you are on"),
    ("Include minimized windows", "Minimized windows too"),
    ("Align to a grid", "Keep icons in rows"),
    ("Keep the Recycle Bin at the top left", "Lock Recycle Bin"),
    ("Keep in Pictures > Screenshots", "Save to Pictures"),
    ("Record in the background", "Keep the last moments of my screen"),
    ("Show file extensions", "Show file endings"),
    ("New tabs open", "New ones start at"),
    ("Reopen the last folders", "Open where I left off"),
    ("Check for updates automatically", "Tell me when there is an update, update"),
    ("Use Meniscus for Win+R", "Run box on Windows + R, run, command, win r"),
    ("Use Meniscus for Win+.", "Emoji picker on Windows + period, emoji"),
    ("System tray", "Hidden icons"),
    ("On-Screen Keyboard", "OSK, onscreen keyboard, touch keyboard, virtual keyboard"),
    ("Keyboard language", "Keyboard layout, input language"),
    ("Only on the main screen", "On every screen, primary monitor"),
    ("Middle mouse button", "Middle button"),
    ("Animations in Meniscus", "Glass moves"),
    ("Window animations in all apps", "Windows of all apps animate"),
    ("Use Meniscus Task Manager", "Use ours for Task Manager"),
    ("Use Meniscus for Win+Shift+S", "Use ours for Win+Shift+S"),
    ("Order of all apps", "All apps in order"),
];

/// Words of a question that say nothing about what is looked for.
const EMPTY: &[&str] = &[
    "a", "an", "the", "to", "of", "in", "on", "off", "my", "me", "i", "is", "it", "do", "does", "how", "what", "where", "can", "want", "change", "set", "make", "turn", "enable", "disable", "show", "with", "for", "and", "or", "when", "setting", "settings", "option", "please",
];

fn words(s: &str) -> Vec<String> {
    s.to_lowercase().split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).map(Into::into).collect()
}

/// How many slips make one word the other: a wrong letter, one too many, one too few,
/// or two the wrong way round.
fn slips(a: &[char], b: &[char]) -> usize {
    let mut old: Vec<usize> = Vec::new();
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for i in 1..=a.len() {
        let mut new = vec![i; b.len() + 1];
        for j in 1..=b.len() {
            new[j] = (row[j] + 1).min(new[j - 1] + 1).min(row[j - 1] + usize::from(a[i - 1] != b[j - 1]));
            if i > 1 && j > 1 && a[i - 1] == b[j - 2] && a[i - 2] == b[j - 1] {
                new[j] = new[j].min(old[j - 2] + 1);
            }
        }
        (old, row) = (row, new);
    }
    row[b.len()]
}

/// How well `q` fits one word of a row: whole, its beginning, somewhere in it, or nearly.
fn fits(q: &str, word: &str) -> f32 {
    if q == word {
        return 1.0;
    }
    if word.starts_with(q) {
        return if q.len() > 1 { 0.85 } else { 0.4 };
    }
    if q.len() > 2 && word.contains(q) {
        return 0.6;
    }
    let (a, b): (Vec<char>, Vec<char>) = (q.chars().collect(), word.chars().collect());
    let most = match a.len() {
        0..=3 => return 0.0,
        4..=7 => 1,
        _ => 2,
    };
    // Also while the word is not finished yet.
    let begun = &b[..a.len().min(b.len())];
    let n = slips(&a, &b).min(slips(&a, begun));
    if a[0] == b[0] && n <= most { 0.65 - 0.1 * n as f32 } else { 0.0 }
}

fn best(q: &str, all: &[String]) -> f32 {
    all.iter().map(|w| fits(q, w)).fold(0.0, f32::max)
}

/// How well a row fits all that was typed. 0: not at all.
fn score(asked: &[String], s: &Spot) -> f32 {
    let mut other = words(&s.choices);
    BEFORE.iter().filter(|b| b.0 == s.name || b.0 == s.card).for_each(|b| other.extend(words(b.1)));
    let parts = [(words(&s.name), 1.0), (words(&s.card), 0.6), (words(s.page), 0.55), (other, 0.6), (words(&s.note), 0.25)];
    let fit = |q: &str| parts.iter().map(|(all, k)| best(q, all) * k).fold(0.0, f32::max);
    // It was called just that.
    let joined = asked.join(" ");
    if BEFORE.iter().filter(|b| b.0 == s.name || b.0 == s.card).any(|b| b.1.split(", ").any(|old| words(old).iter().filter(|w| !EMPTY.contains(&w.as_str())).cloned().collect::<Vec<_>>().join(" ") == joined)) {
        return 1.05;
    }
    let mut sum = 0.0;
    for q in asked {
        let mut found = fit(q);
        for group in SAME.iter().filter(|g| g.iter().any(|w| fits(q, w) > if q.len() > 5 { 0.5 } else { 0.8 })) {
            // The name of the thing itself is worth more than another word for it. The notes are too
            // long for that: every word is in one of them.
            let other = group.iter().filter(|w| **w != q.as_str()).map(|w| parts[..4].iter().map(|(all, k)| if all.iter().any(|a| a == w) { *k } else { 0.0 }).fold(0.0, f32::max)).fold(0.0, f32::max);
            found = found.max(other * 0.7);
        }
        if found == 0.0 {
            return 0.0;
        }
        sum += found;
    }
    // Of two that have it all, the one that is called just that, and then the one whose card is.
    let says = |w: &&String| !EMPTY.contains(&w.as_str());
    let called = |all: &[String]| all.iter().any(|w| says(&w)) && all.iter().filter(says).all(|w| asked.iter().any(|q| fits(q, w) > 0.5));
    sum / asked.len().max(1) as f32 + if called(&parts[0].0) { 0.04 } else if called(&parts[1].0) { 0.02 } else { 0.0 }
}

/// The rows that fit, the best first.
pub fn find(q: &str, all: &[Spot]) -> Vec<Spot> {
    let whole = words(q);
    let mut asked: Vec<String> = whole.iter().filter(|w| !EMPTY.contains(&w.as_str())).cloned().collect();
    if asked.is_empty() {
        asked = whole;
    }
    if asked.is_empty() {
        return Vec::new();
    }
    let rate = |asked: &[String]| {
        let mut found: Vec<(f32, &Spot)> = all.iter().map(|s| (score(asked, s), s)).filter(|f| f.0 > 0.0).collect();
        found.sort_by(|a, b| b.0.total_cmp(&a.0));
        found
    };
    let mut found = rate(&asked);
    // Nothing has all of it: what has the most of it.
    if found.is_empty() && asked.len() > 1 {
        found = asked.iter().flat_map(|w| rate(std::slice::from_ref(w))).collect();
        found.sort_by(|a, b| b.0.total_cmp(&a.0));
    }
    let top = found.first().map_or(0.0, |f| f.0);
    let mut seen = std::collections::HashSet::new();
    found.into_iter().filter(|f| f.0 >= top * 0.55 && seen.insert((f.1.tab as u8, &f.1.card, &f.1.name))).take(12).map(|f| f.1.clone()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all() -> Vec<Spot> {
        let ui = ui::Ui::new(&render::Device::new().unwrap(), (64, 64), 1.0, true).unwrap();
        super::super::spots(&ui, true, true)
    }

    fn first(q: &str, all: &[Spot]) -> String {
        find(q, all).first().map(|s| format!("{}: {}", s.page, s.name)).unwrap_or_default()
    }

    #[test]
    fn things_are_found_by_what_people_call_them() {
        let all = all();
        for (q, want) in [
            ("dark mode", "Appearance: Mode"),
            ("theme", "Appearance: Mode"),
            ("accent", "Appearance: Accent color"),
            ("autohide taskbar", "Dock: Hide when not in use"),
            ("how do i hide the taskbar", "Dock: Hide when not in use"),
            ("animations", "Appearance: Animations in Meniscus"),
            ("open and save", "Files: Use Files in Open and Save windows"),
            ("save dialog", "Files: Use Files in Open and Save windows"),
            ("file extensions", "Files: Show file extensions"),
            ("hidden files", "Files: Show hidden files"),
            ("startup", "General: Start when you sign in"),
            ("wsl", "Files: Linux"),
            ("onedrive", "Files: Cloud folders"),
            ("folder size", "Files: Folder sizes"),
            ("clipboard history", "Clipboard: Remember what you copy"),
            ("google", "Start menu: Web search"),
            ("icon size", "Desktop icons: Size"),
            ("font", "Notepad: Text size"),
            ("wrap lines", "Notepad: Wrap long lines"),
            ("notepad default", "Notepad: Open text files in Notepad"),
            ("version", "About: Version"),
            ("update", "About: Check for updates automatically"),
            ("install updates", "About: Install updates while I'm away"),
            ("upgrade", "About: Check for updates automatically"),
            ("update speed", "Task Manager: Update speed"),
            ("check for updates", "About: Check for updates"),
            ("autohide delay", "Dock: Hide after"),
            ("dock speed", "Dock: Sliding speed"),
            ("date format", "Files: Dates"),
            ("iso", "Files: Dates"),
            ("binary", "Files: Sizes"),
            ("decimal units", "Files: Sizes"),
            ("control center", "Control Center: Wi-Fi"),
            ("quick settings", "Control Center: Wi-Fi"),
            ("music", "Control Center: Now playing"),
            ("media", "Control Center: Now playing"),
            ("calendar", "Control Center: Calendar"),
            ("brightness", "Control Center: Brightness slider"),
            ("battery", "Control Center: Battery"),
            ("language", "General: Language"),
            ("translation", "General: Language"),
            ("input language", "Control Center: Keyboard language"),
            ("keyboard layout", "Control Center: Keyboard language"),
            ("touch keyboard", "Control Center: On-Screen Keyboard"),
            ("osk", "Control Center: On-Screen Keyboard"),
            ("trash in the dock", "Dock: Recycle Bin in the dock"),
            ("calculator", "Start menu: Answers to sums, units and currencies"),
            ("habits", "Start menu: Learn from what I pick"),
            ("forget", "Start menu: Forget what it learned"),
            ("most used", "Start menu: Order of all apps"),
            ("launcher size", "Start menu: Size"),
            ("pinned rows", "Start menu: Rows of pinned apps"),
            ("app names", "Start menu: App names"),
            ("shut down button", "Start menu: Shut down button"),
            ("run", "Start menu: Use Meniscus for Win+R"),
            ("win r", "Start menu: Use Meniscus for Win+R"),
            ("command", "Start menu: Use Meniscus for Win+R"),
            ("emoji", "Clipboard: Use Meniscus for Win+."),
            ("usb", "Notifications: USB stick notifications"),
        ] {
            assert_eq!(first(q, &all), want, "{q}");
        }
    }

    #[test]
    fn what_has_a_new_name_is_found_by_the_new_and_the_old_one() {
        let all = all();
        for (new, old) in BEFORE {
            assert!(all.iter().any(|s| s.name == *new || s.card == *new), "nothing is called {new}");
            for q in [new, old] {
                assert!(find(q, &all).iter().any(|s| s.name == *new || s.card == *new), "{new} is not found by {q}");
            }
        }
        for q in ["clock panel", "panel behind the clock"] {
            assert_eq!(find(q, &all)[0].card, "Control Center", "{q}");
        }
        for (q, want) in [("hidden icons", "Control Center: System tray"), ("tray", "Control Center: System tray"), ("tray arrow", "Control Center: System tray")] {
            assert_eq!(first(q, &all), want, "{q}");
        }
    }

    #[test]
    fn a_slip_of_the_fingers_is_forgiven() {
        let all = all();
        assert_eq!(first("apearance", &all), "Appearance: Mode");
        assert_eq!(first("recylce bin", &all), "Files: Recycle Bin");
        assert_eq!(first("minimzed", &all), "Multitasking: Include minimized windows");
        assert_eq!(first("xqzzt", &all), "");
        assert_eq!(first(" ", &all), "");
    }

    #[test]
    fn every_setting_row_is_found_by_its_name() {
        let all = all();
        assert!(!all.is_empty());
        for s in &all {
            let hits = find(&s.name, &all);
            assert!(
                hits.iter().any(|h| h.tab == s.tab && h.card == s.card && h.name == s.name),
                "not found by own name: {} / {} / {}",
                s.page,
                s.card,
                s.name
            );
        }
    }
}

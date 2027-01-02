//! What the user chose for our own surfaces, kept beside the shared settings of the look.

use render::glass::recipe::Glass;
use serde_json::{Value, json};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::Relaxed};
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{HWND_BROADCAST, PostMessageW, RegisterWindowMessageW};
use windows_core::w;

/// Something with a place of its own on the desktop.
#[derive(Clone, Debug, PartialEq)]
pub struct Placed {
    /// An app's id, or a file's path.
    pub key: String,
    pub app: bool,
    pub col: i32,
    pub row: i32,
}

/// A folder of pinned apps in the launcher's home grid.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PinFolder {
    pub id: String,
    pub name: String,
    pub apps: Vec<String>,
}

pub const FOLDER_PREFIX: &str = "folder:";

pub fn folder_key(id: &str) -> String {
    format!("{FOLDER_PREFIX}{id}")
}

pub fn folder_id(pin: &str) -> Option<&str> {
    pin.strip_prefix(FOLDER_PREFIX)
}

/// What the sidebar of Files can show besides what is pinned.
/// Saved in this order, so what is new comes last; [`SIDE_ROW`] is how they stand.
pub const SIDE: [&str; 7] = ["Home", "Cloud folders", "Linux", "Network", "Drives", "Recycle Bin", "Recent"];
pub const SIDE_ROW: [usize; 7] = [0, 6, 1, 2, 3, 4, 5];

/// What the corner of the dock can show. Its date has a switch of its own. Saved in this order, so what
/// is new comes last; [`CORNER_ROW`] is how they stand, from left to right.
pub const CORNER: [&str; 8] = ["System tray", "Clipboard", "Network", "Sound", "Clock", "Battery", "Keyboard language", "On-Screen Keyboard"];
pub const CORNER_ROW: [usize; CORNER.len()] = [0, 1, OSK, 2, 3, KEYBOARD, BATTERY, 4];
/// The two that the clock's panel shows as well.
pub const CLOCK: usize = 4;
pub const BATTERY: usize = 5;
pub const KEYBOARD: usize = 6;
pub const OSK: usize = 7;

/// What the panel behind the clock can show, from top to bottom. Its date always stays.
pub const PANEL: [&str; 10] = ["Wi-Fi", "Bluetooth", "Mute", "Settings", "Volume slider", "Appearance buttons", "Now playing", "Notifications", "Calendar", "Brightness slider"];

/// How long after its last use a hiding dock goes, how long the pointer rests at the edge before it
/// comes back, both in milliseconds, and the response of the spring it slides with.
const HIDES: [u32; 4] = [0, 1000, 2000, 5000];
const REVEALS: [u32; 3] = [0, 200, 500];
const SLIDES: [f32; 3] = [0.5, 0.3, 0.18];

/// How dates are written, as [`Config::dates`], and whether 1000 bytes make a KB: kept here for
/// every row of a list, and set each time the settings are read.
pub static DATES: AtomicUsize = AtomicUsize::new(0);
pub static THOUSAND: AtomicBool = AtomicBool::new(false);
/// Ctrl+Shift+Esc opens our task manager: kept here for the hook of the keys.
pub static TASKS: AtomicBool = AtomicBool::new(true);
/// Windows + R opens our Run box.
pub static RUN_BOX: AtomicBool = AtomicBool::new(true);
/// Windows + . / ; opens our Emoji panel.
pub static EMOJI: AtomicBool = AtomicBool::new(true);

#[derive(Clone, Debug, PartialEq)]
pub struct Config {
    pub edge: usize,
    pub compact: bool,
    pub split: u32,
    pub gutter: usize,
    pub stacks: Vec<PinFolder>,
    pub pack: String,
    pub replacements: std::collections::BTreeMap<String, String>,
    /// The dock starts at the left edge instead of the middle.
    pub left: bool,
    /// The time and the state of things sit alone in the right corner.
    pub apart: bool,
    /// The launcher's button stands on the glass of the apps, and not on its own.
    pub joined: bool,
    /// Small, medium, large.
    pub size: usize,
    pub lift: bool,
    pub names: bool,
    /// Resting on an open app shows its windows.
    pub peek: bool,
    /// Apps in a row of the launcher.
    pub columns: usize,
    pub person: bool,
    /// How large the windows of Alt+Tab are: small, medium, large.
    pub previews: usize,
    pub titles: bool,
    /// Win+Shift+S is ours; Print Screen too; pictures of the screen are kept as files.
    pub snip: bool,
    /// New notifications on cards of ours, and how long they stay, of `toast::TIMES`.
    pub toasts: bool,
    pub toast_stay: usize,
    /// Show a quiet card when a USB drive connects.
    pub usb_cards: bool,
    pub print: bool,
    pub shots: bool,
    /// The last moments of the screen are kept: how many seconds, the keys that save them ([`crate::chord`]), the lines of
    /// the picture, the pictures a second, millions of bits a second, HEVC; with what the PC plays, and the microphone.
    pub replay: bool,
    pub replay_seconds: u32,
    pub replay_keys: u32,
    pub replay_lines: usize,
    pub replay_rate: usize,
    pub replay_bits: u32,
    pub replay_small: bool,
    /// A chime once a clip is saved.
    pub replay_chime: bool,
    pub replay_sound: bool,
    pub replay_mic: bool,
    /// The microphone, as Windows names it to programs. Empty: the one Windows uses.
    pub replay_ear: String,
    /// It looks for new versions of Meniscus by itself.
    pub updates: bool,
    /// And installs them while nobody is at the PC.
    pub updates_alone: bool,
    /// Picking a clip pastes it at once.
    pub paste: bool,
    pub pictures: bool,
    /// The launcher's home. None: nobody chose yet.
    pub pins: Option<Vec<String>>,
    /// Folders held inside `pins` (referenced as `folder:<id>`).
    pub pin_folders: Vec<PinFolder>,
    /// The apps opened last, the newest first.
    pub recent: Vec<String>,
    /// Programs in the dock beyond Windows' pins, and pins taken out of it.
    pub kept: Vec<String>,
    pub dropped: Vec<String>,
    /// The programs in the dock as they were last put in order by hand.
    pub order: Vec<String>,
    pub show_icons: bool,
    pub lock_bin: bool,
    pub sort: usize,
    /// Icons of the desktop: small, medium, large; in rows without gaps.
    pub icons: usize,
    pub arrange: bool,
    pub descending: bool,
    pub placed: Vec<Placed>,
    /// Files: rows with details instead of tiles, by which column and which way round.
    pub list: bool,
    pub by: usize,
    pub down: bool,
    /// Size and date below the names of tiles; what folders hold is counted.
    pub facts: bool,
    pub weigh: bool,
    /// The chosen file is shown beside the others.
    pub pane: bool,
    /// Pictures open in our own window.
    pub viewer: bool,
    /// And films.
    pub player: bool,
    /// Which of [`SIDE`] the sidebar shows.
    pub side: [bool; 7],
    /// The sidebar of Files is put away.
    pub side_away: bool,
    /// Which of [`CORNER`] the dock shows, and which of [`PANEL`] the panel behind its clock.
    pub corner: [bool; CORNER.len()],
    pub panel: [bool; 10],
    /// The networks nearby are read: only once that was asked for, as Windows takes them for the location.
    pub nearby: bool,
    /// Archives open like folders.
    pub enter: bool,
    /// Where a new window or tab starts: Home, Desktop, Downloads, Documents.
    pub first: usize,
    /// What is pinned to the sidebar. None: the usual folders.
    pub places: Option<Vec<String>>,
    /// The files opened last are remembered and shown on Home.
    pub recents: bool,
    /// Folders and archives open with Files, and text with Notepad, everywhere in Windows.
    pub ours: bool,
    pub ours_text: bool,
    /// Open and Save windows of other programs are Files.
    pub dialogs: bool,
    /// The small windows in which programs ask something are shown in glass.
    pub boxes: bool,
    /// Windows + R opens our Run box.
    pub run_box: bool,
    /// Windows + . and Windows + ; open our Emoji panel.
    pub emoji: bool,
    /// Ctrl+Shift+Esc and "Task Manager" in our menus open ours.
    pub tasks: bool,
    /// The columns of the task manager's table, by bit.
    pub tasks_columns: u32,
    /// The widths its columns were dragged to, the name first; 0 where by itself.
    pub tasks_widths: [u16; crate::tasks::COLS],
    /// Where the task manager's small window stood.
    pub tasks_mini: Option<[i32; 2]>,
    /// What its own menu chose.
    pub tasks_options: crate::tasks::Options,
    /// Processes page column visibility, order, widths; Services page columns.
    pub tasks_proc_cols: u32,
    pub tasks_proc_order: Vec<u8>,
    pub tasks_proc_widths: Vec<u16>,
    pub tasks_service_cols: u32,
    /// Lines of Notepad break at its edge; the size of its letters.
    pub wrap: bool,
    pub letters: usize,
    /// Which of [`ui::ink::ACCENTS`].
    pub accent: usize,
    /// The dock goes below the edge of the screen when it is not needed.
    /// The Recycle Bin stands at the right end of the dock.
    pub dock_bin: bool,
    pub hides: bool,
    /// Of a dock that hides: after what time, after what rest at the edge, how fast.
    pub hide_after: usize,
    pub reveal: usize,
    pub speed: usize,
    /// Dates: short, as Windows writes them, or 2026-11-05 13:45. A KB is 1000 bytes, not 1024.
    pub dates: usize,
    pub thousand: bool,
    /// It stands on every screen, not on the main one alone.
    pub everywhere: bool,
    /// The keys open the launcher on the main screen, and Alt+Tab stands there, wherever the pointer is.
    pub launcher_main: bool,
    pub switcher_main: bool,
    /// A click on the app in front minimises it.
    pub shrink: bool,
    /// The middle button closes an app instead of opening another window of it.
    pub closes: bool,
    pub date: bool,
    /// The clock of the dock counts them.
    pub seconds: bool,
    /// The dock stays in a screen that is shared: its glass shows the wallpaper, not what is behind it now.
    pub shared: bool,
    /// Icons of apps all have the same shape.
    pub shape: bool,
    /// What the launcher's search finds beside apps.
    pub find_files: bool,
    pub find_pages: bool,
    /// Off, or one of [`crate::find::WEB`].
    pub web: usize,
    /// The apps opened last stand on the launcher's home.
    pub last: bool,
    /// The launcher's measures: its size and that of its icons (small, regular, large), whether
    /// apps have names, and the rows of pinned apps.
    pub extent: usize,
    pub app_icons: usize,
    pub app_names: bool,
    pub pin_rows: usize,
    /// It opens on all apps instead of the home; those stand by how often they are opened.
    pub start_all: bool,
    pub most_used: bool,
    /// Its buttons: settings, sleep, restart, shut down.
    pub foot: [bool; 4],
    /// The search learns from what is picked, answers sums and units, and offers actions.
    pub learn: bool,
    pub answers: bool,
    pub actions: bool,
    /// Enter searches the web when nothing else was found.
    pub web_enter: bool,
    /// Alt+Tab shows the windows of the screen the pointer is on, and minimised ones.
    pub here: bool,
    pub minimized: bool,
    /// Custom virtual desktop names keyed by GUID string.
    pub desktop_names: Vec<(String, String)>,
    /// Clips are pasted without their formatting; how much of each is shown: one line, three, five.
    pub plain: bool,
    pub lines: usize,
    /// Files: folders before files, one click opens, how high a row is, and the tabs of last time.
    pub folders_first: bool,
    pub single: bool,
    pub rows: usize,
    pub resume: bool,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            edge: 0, compact: false, split: 50, gutter: 1,
            stacks: Vec::new(), pack: String::new(), replacements: Default::default(),
            left: false,
            joined: false,
            apart: false,
            size: 0,
            lift: true,
            names: true,
            peek: true,
            columns: 6,
            person: true,
            previews: 1,
            titles: true,
            snip: true,
            toasts: true,
            toast_stay: 0,
            usb_cards: true,
            print: true,
            shots: true,
            replay: false,
            replay_seconds: 30,
            // Win+Alt+G, as in Windows' own game bar.
            replay_keys: crate::chord::WIN | crate::chord::ALT | 0x47,
            replay_lines: 1,
            replay_rate: 1,
            replay_bits: 8,
            replay_small: true,
            replay_chime: true,
            replay_sound: true,
            replay_mic: false,
            replay_ear: String::new(),
            updates: true,
            updates_alone: true,
            paste: true,
            pictures: true,
            pins: None,
            pin_folders: Vec::new(),
            recent: Vec::new(),
            kept: Vec::new(),
            dropped: Vec::new(),
            order: Vec::new(),
            show_icons: true,
            lock_bin: true,
            sort: 0,
            icons: 1,
            arrange: false,
            descending: false,
            placed: Vec::new(),
            list: true,
            by: 0,
            down: false,
            facts: true,
            weigh: true,
            pane: false,
            viewer: true,
            player: true,
            side: [true, true, false, false, true, true, true],
            side_away: false,
            corner: [true, true, true, true, true, true, false, false],
            panel: [true; 10],
            nearby: false,
            enter: true,
            first: 0,
            places: None,
            recents: true,
            ours: false,
            ours_text: false,
            dialogs: false,
            boxes: false,
            run_box: true,
            emoji: true,
            tasks: true,
            tasks_columns: crate::tasks::COLUMNS_SHOWN,
            tasks_widths: [0; crate::tasks::COLS],
            tasks_mini: None,
            tasks_options: Default::default(),
            tasks_proc_cols: crate::tasks::PROC_COLUMNS_DEFAULT,
            tasks_proc_order: crate::tasks::default_proc_order(),
            tasks_proc_widths: vec![0; crate::tasks::PROC_COLUMNS_COUNT],
            tasks_service_cols: 0b111,
            wrap: true,
            letters: 15,
            accent: 0,
            dock_bin: false,
            hides: false,
            hide_after: 1,
            reveal: 0,
            speed: 1,
            dates: 0,
            thousand: false,
            everywhere: true,
            launcher_main: false,
            switcher_main: false,
            shrink: true,
            closes: false,
            date: true,
            seconds: false,
            shared: false,
            shape: true,
            find_files: true,
            find_pages: true,
            web: 1,
            last: true,
            extent: 1,
            app_icons: 1,
            app_names: true,
            pin_rows: 3,
            start_all: false,
            most_used: false,
            foot: [true; 4],
            learn: true,
            answers: true,
            actions: true,
            web_enter: true,
            here: false,
            minimized: true,
            desktop_names: Vec::new(),
            plain: false,
            lines: 1,
            folders_first: true,
            single: false,
            rows: 1,
            resume: false,
        }
    }
}

fn words(v: &Value) -> Vec<String> {
    v.as_array().into_iter().flatten().filter_map(|s| Some(s.as_str()?.to_string())).collect()
}

fn placed(v: &Value) -> Option<Placed> {
    Some(Placed {
        key: v[0].as_str()?.into(),
        app: v[1].as_bool()?,
        col: i32::try_from(v[2].as_i64()?).ok()?,
        row: i32::try_from(v[3].as_i64()?).ok()?,
    })
}

fn pin_folder(v: &Value) -> Option<PinFolder> {
    let id = v["id"].as_str()?.to_string();
    let name = v["name"].as_str().unwrap_or("Folder").to_string();
    let apps = words(&v["apps"]);
    (!id.is_empty()).then_some(PinFolder { id, name, apps })
}

pub(crate) fn path() -> Option<PathBuf> {
    Some(crate::boot::home()?.join("meniscus.json"))
}

/// How long cards stayed by the choices there were before: 5 s, 8 s, 15 s, until closed. Five was how
/// it came, and is now 3.
fn stayed(old: &Value) -> usize {
    match old.as_u64() {
        Some(1 | 2) => 2,
        Some(3) => 3,
        _ => 0,
    }
}

impl Config {
    /// The same item may be offered by Start, the dock and a taskbar shortcut.
    pub fn set_docked(&mut self, path: String, keep: bool) {
        self.kept.retain(|p| !p.eq_ignore_ascii_case(&path));
        self.dropped.retain(|p| !p.eq_ignore_ascii_case(&path));
        if keep { self.kept.push(path) } else {
            for group in &mut self.stacks { group.apps.retain(|s| !s.eq_ignore_ascii_case(&path)); }
            self.stacks.retain(|g| g.apps.len() > 1);
            self.dropped.push(path);
        }
    }

    pub fn group(&mut self, from: String, to: String) {
        if from == to || folder_id(&from).is_some() { return; }
        self.set_docked(from.clone(), true);
        if let Some(id) = folder_id(&to) {
            if let Some(g) = self.stacks.iter_mut().find(|g| g.id == id) && !g.apps.contains(&from) { g.apps.push(from); }
        } else {
            self.set_docked(to.clone(), true);
            let id = crate::launcher::next_folder_id(&self.stacks);
            self.stacks.push(PinFolder { name: "Folder".into(), id, apps: vec![to, from] });
        }
    }

    fn of(v: &Value) -> Self {
        let d = Self::default();
        let flag = |name: &str, d: bool| v[name].as_bool().unwrap_or(d);
        let number = |name: &str, d: usize, lo: u64, hi: u64| v[name].as_u64().map_or(d, |n| n.clamp(lo, hi) as usize);
        Self {
            edge: number("dock_edge", 0, 0, 3), compact: flag("compact", false),
            split: number("snap_split", 50, 0, 100) as u32, gutter: number("snap_gap", 1, 0, 3),
            stacks: v["dock_folders"].as_array().into_iter().flatten().filter_map(pin_folder).collect(),
            pack: v["icon_pack"].as_str().unwrap_or_default().into(),
            replacements: serde_json::from_value(v["dock_icons"].clone()).unwrap_or_default(),
            left: flag("dock_left", d.left),
            apart: flag("dock_time_apart", d.apart),
            joined: flag("dock_start_joined", d.joined),
            size: number("dock_size", d.size, 0, 2),
            lift: flag("dock_lift", d.lift),
            names: flag("dock_names", d.names),
            peek: flag("dock_previews", d.peek),
            columns: number("launcher_columns", d.columns, 5, 7),
            person: flag("launcher_person", d.person),
            previews: number("switcher_size", d.previews, 0, 2),
            titles: flag("switcher_titles", d.titles),
            snip: flag("snip", d.snip),
            toasts: flag("toasts", d.toasts),
            toast_stay: v["toasts_stay_for"].as_u64().map_or_else(|| stayed(&v["toasts_stay"]), |n| n.min(3) as usize),
            usb_cards: flag("usb_cards", d.usb_cards),
            print: flag("snip_print_key", d.print),
            shots: flag("snip_keeps", d.shots),
            replay: flag("replay", d.replay),
            replay_seconds: number("replay_seconds", d.replay_seconds as usize, 5, 300) as u32,
            replay_keys: Some(number("replay_keys", d.replay_keys as usize, 0, u32::MAX.into()) as u32).filter(|k| crate::chord::refuses(*k).is_none()).unwrap_or(d.replay_keys),
            replay_lines: number("replay_lines", d.replay_lines, 0, 3),
            replay_rate: number("replay_rate", d.replay_rate, 0, 2),
            replay_bits: number("replay_mbit", d.replay_bits as usize, 4, 40) as u32,
            replay_small: flag("replay_hevc", d.replay_small),
            replay_chime: flag("replay_chime", d.replay_chime),
            replay_sound: flag("replay_sound", d.replay_sound),
            replay_mic: flag("replay_microphone", d.replay_mic),
            replay_ear: v["replay_microphone_id"].as_str().unwrap_or_default().into(),
            updates: flag("updates", d.updates),
            updates_alone: flag("updates_alone", d.updates_alone),
            paste: flag("clipboard_paste", d.paste),
            pictures: flag("clipboard_pictures", d.pictures),
            pins: v["launcher_pins"].is_array().then(|| words(&v["launcher_pins"])),
            pin_folders: v["launcher_folders"].as_array().into_iter().flatten().filter_map(pin_folder).collect(),
            recent: words(&v["launcher_recent"]),
            kept: words(&v["dock_kept"]),
            dropped: words(&v["dock_dropped"]),
            order: words(&v["dock_order"]),
            show_icons: flag("desktop_icons", d.show_icons),
            lock_bin: flag("lock_bin", d.lock_bin),
            sort: number("desktop_sort", d.sort, 0, 3),
            icons: number("desktop_size", d.icons, 0, 2),
            arrange: flag("desktop_arrange", d.arrange),
            descending: flag("desktop_descending", d.descending),
            placed: v["desktop"].as_array().into_iter().flatten().filter_map(placed).collect(),
            list: flag("files_list", d.list),
            by: number("files_sort", d.by, 0, 3),
            down: flag("files_descending", d.down),
            facts: flag("files_facts", d.facts),
            pane: flag("files_pane", d.pane),
            viewer: flag("viewer", d.viewer),
            player: flag("player", d.player),
            weigh: flag("files_sizes_of_folders", d.weigh),
            side: std::array::from_fn(|i| v["files_side"][i].as_bool().unwrap_or(d.side[i])),
            side_away: v["files_side_away"].as_bool().unwrap_or(d.side_away),
            corner: std::array::from_fn(|i| v["dock_corner"][i].as_bool().unwrap_or(d.corner[i])),
            panel: std::array::from_fn(|i| v["clock_panel"][i].as_bool().unwrap_or(d.panel[i])),
            nearby: flag("wifi_nearby", d.nearby),
            enter: flag("files_enter_archives", d.enter),
            first: number("files_start", d.first, 0, 3),
            places: v["files_pins"].is_array().then(|| words(&v["files_pins"])),
            recents: flag("files_recent", d.recents),
            ours: flag("default_apps", d.ours),
            // There was one switch for both.
            ours_text: flag("default_text", flag("default_apps", d.ours)),
            dialogs: flag("dialogs", d.dialogs),
            boxes: flag("message_boxes", d.boxes),
            run_box: flag("run_box", d.run_box),
            emoji: flag("emoji_panel", d.emoji),
            tasks: flag("tasks_ours", d.tasks),
            tasks_columns: number("tasks_columns", d.tasks_columns as usize, 0, 255) as u32,
            tasks_widths: std::array::from_fn(|i| v["tasks_widths"][i].as_u64().and_then(|w| u16::try_from(w).ok()).unwrap_or(0).min(600)),
            tasks_mini: v["tasks_mini"][0].as_i64().zip(v["tasks_mini"][1].as_i64()).and_then(|(x, y)| Some([i32::try_from(x).ok()?, i32::try_from(y).ok()?])),
            tasks_options: crate::tasks::Options { top: flag("tasks_top", false), start: number("tasks_start", 0, 0, 5), speed: number("tasks_speed", 1, 0, 3), tray: flag("tasks_tray", false) },
            tasks_proc_cols: v["tasks_proc_cols"].as_u64().and_then(|n| u32::try_from(n).ok()).unwrap_or(d.tasks_proc_cols),
            tasks_proc_order: v["tasks_proc_order"].as_array().map_or_else(|| d.tasks_proc_order.clone(), |a| a.iter().filter_map(|x| x.as_u64().and_then(|n| u8::try_from(n).ok())).collect()),
            tasks_proc_widths: v["tasks_proc_widths"].as_array().map_or_else(|| d.tasks_proc_widths.clone(), |a| a.iter().map(|x| x.as_u64().and_then(|n| u16::try_from(n).ok()).unwrap_or(0).min(600)).collect()),
            tasks_service_cols: v["tasks_service_cols"].as_u64().map_or(d.tasks_service_cols, |n| (n as u32) & 0b111),
            wrap: flag("notepad_wrap", d.wrap),
            letters: number("notepad_size", d.letters, 10, 40),
            accent: number("accent", d.accent, 0, ui::ink::ACCENTS.len() as u64 - 1),
            hides: flag("dock_hides", d.hides),
            dock_bin: flag("dock_recycle_bin", d.dock_bin),
            hide_after: number("dock_hide_after", d.hide_after, 0, HIDES.len() as u64 - 1),
            reveal: number("dock_reveal", d.reveal, 0, REVEALS.len() as u64 - 1),
            speed: number("dock_speed", d.speed, 0, SLIDES.len() as u64 - 1),
            dates: number("dates", d.dates, 0, 2),
            thousand: flag("sizes_of_1000", d.thousand),
            everywhere: flag("dock_everywhere", d.everywhere),
            launcher_main: flag("launcher_main_screen", d.launcher_main),
            switcher_main: flag("switcher_main_screen", d.switcher_main),
            shrink: flag("dock_click_minimizes", d.shrink),
            closes: flag("dock_middle_closes", d.closes),
            date: flag("dock_date", d.date),
            seconds: flag("dock_seconds", d.seconds),
            shared: flag("in_screen_shares", d.shared),
            shape: flag("icons_one_shape", d.shape),
            find_files: flag("search_files", d.find_files),
            find_pages: flag("search_settings", d.find_pages),
            web: number("search_web", d.web, 0, crate::find::WEB.len() as u64),
            last: flag("launcher_recent_row", d.last),
            extent: number("launcher_size", d.extent, 0, 2),
            app_icons: number("launcher_icons", d.app_icons, 0, 2),
            app_names: flag("launcher_app_names", d.app_names),
            pin_rows: number("launcher_rows", d.pin_rows, 2, 4),
            start_all: flag("launcher_all_apps", d.start_all),
            most_used: flag("launcher_most_used", d.most_used),
            foot: std::array::from_fn(|i| v["launcher_buttons"][i].as_bool().unwrap_or(d.foot[i])),
            learn: flag("search_learns", d.learn),
            answers: flag("search_answers", d.answers),
            actions: flag("search_actions", d.actions),
            web_enter: flag("search_web_enter", d.web_enter),
            here: flag("switcher_this_screen", d.here),
            minimized: flag("switcher_minimized", d.minimized),
            desktop_names: v["desktop_names"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|p| Some((p[0].as_str()?.to_string(), p[1].as_str()?.to_string())))
                .collect(),
            plain: flag("clipboard_plain", d.plain),
            lines: number("clipboard_lines", d.lines, 0, 2),
            folders_first: flag("files_folders_first", d.folders_first),
            single: flag("files_one_click", d.single),
            rows: number("files_rows", d.rows, 0, 2),
            resume: flag("files_resume", d.resume),
        }
    }

    pub(crate) fn json(&self) -> Value {
        json!({
            "dock_edge": self.edge, "compact": self.compact,
            "snap_gap": self.gutter, "snap_split": self.split, "icon_pack": self.pack, "dock_icons": self.replacements,
            "dock_folders": self.stacks.iter().map(|f| json!({ "id": f.id, "name": f.name, "apps": f.apps })).collect::<Vec<_>>(),
            "dock_left": self.left, "dock_time_apart": self.apart, "dock_start_joined": self.joined, "dock_size": self.size, "dock_lift": self.lift,
            "dock_names": self.names, "dock_previews": self.peek, "launcher_columns": self.columns,
            "launcher_person": self.person, "switcher_size": self.previews, "switcher_titles": self.titles,
            "clipboard_paste": self.paste, "clipboard_pictures": self.pictures,
            "launcher_pins": self.pins, "launcher_folders": self.pin_folders.iter().map(|f| json!({ "id": f.id, "name": f.name, "apps": f.apps })).collect::<Vec<_>>(), "launcher_recent": self.recent, "dock_kept": self.kept, "dock_dropped": self.dropped, "dock_order": self.order,
            "desktop_icons": self.show_icons, "lock_bin": self.lock_bin,
            "desktop_size": self.icons, "desktop_arrange": self.arrange, "files_side": self.side, "dock_corner": self.corner,
            "desktop_sort": self.sort, "desktop_descending": self.descending,
            "files_list": self.list, "files_sort": self.by, "files_descending": self.down, "files_facts": self.facts,
            "files_sizes_of_folders": self.weigh, "files_side_away": self.side_away, "files_pane": self.pane, "viewer": self.viewer, "player": self.player, "files_enter_archives": self.enter, "files_start": self.first, "files_pins": self.places, "files_recent": self.recents, "default_apps": self.ours, "default_text": self.ours_text, "dialogs": self.dialogs, "message_boxes": self.boxes, "run_box": self.run_box, "emoji_panel": self.emoji, "tasks_ours": self.tasks, "tasks_columns": self.tasks_columns, "tasks_widths": self.tasks_widths, "tasks_mini": self.tasks_mini, "tasks_top": self.tasks_options.top, "tasks_start": self.tasks_options.start, "tasks_speed": self.tasks_options.speed, "tasks_tray": self.tasks_options.tray, "tasks_proc_cols": self.tasks_proc_cols, "tasks_proc_order": self.tasks_proc_order, "tasks_proc_widths": self.tasks_proc_widths, "tasks_service_cols": self.tasks_service_cols,
            "notepad_wrap": self.wrap, "notepad_size": self.letters, "accent": self.accent,
            "dock_recycle_bin": self.dock_bin, "dock_hides": self.hides, "dock_everywhere": self.everywhere, "launcher_main_screen": self.launcher_main, "switcher_main_screen": self.switcher_main, "dock_click_minimizes": self.shrink, "dock_middle_closes": self.closes, "dock_date": self.date, "dock_seconds": self.seconds, "in_screen_shares": self.shared, "icons_one_shape": self.shape,
            "search_files": self.find_files, "search_settings": self.find_pages, "search_web": self.web, "launcher_recent_row": self.last,
            "launcher_size": self.extent, "launcher_icons": self.app_icons, "launcher_app_names": self.app_names, "launcher_rows": self.pin_rows,
            "launcher_all_apps": self.start_all, "launcher_most_used": self.most_used, "launcher_buttons": self.foot,
            "search_learns": self.learn, "search_answers": self.answers, "search_actions": self.actions, "search_web_enter": self.web_enter,
            "switcher_this_screen": self.here,
 "switcher_minimized": self.minimized, "desktop_names": self.desktop_names.iter().map(|(k, n)| json!([k, n])).collect::<Vec<_>>(), "clipboard_plain": self.plain, "clipboard_lines": self.lines,
            "files_folders_first": self.folders_first, "files_one_click": self.single, "files_rows": self.rows, "files_resume": self.resume,
            "dock_hide_after": self.hide_after, "dock_reveal": self.reveal, "dock_speed": self.speed, "dates": self.dates, "sizes_of_1000": self.thousand,
            "clock_panel": self.panel, "wifi_nearby": self.nearby, "snip": self.snip, "toasts": self.toasts, "toasts_stay_for": self.toast_stay, "usb_cards": self.usb_cards, "snip_print_key": self.print, "snip_keeps": self.shots,
            "replay": self.replay, "replay_chime": self.replay_chime, "replay_seconds": self.replay_seconds, "replay_keys": self.replay_keys, "replay_lines": self.replay_lines, "replay_rate": self.replay_rate, "replay_mbit": self.replay_bits, "replay_hevc": self.replay_small, "replay_sound": self.replay_sound, "replay_microphone": self.replay_mic, "replay_microphone_id": self.replay_ear,
            "updates": self.updates, "updates_alone": self.updates_alone,
            "desktop": self.placed.iter().map(|p| json!([p.key, p.app, p.col, p.row])).collect::<Vec<_>>(),
        })
    }

    /// Parses settings bytes, tolerating a UTF-8 BOM, empty/corrupt files, non-object JSON, and
    /// newer-version keys without losing valid sibling settings.
    pub fn parse(bytes: &[u8]) -> Self {
        let bytes = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes);
        match serde_json::from_slice::<Value>(bytes) {
            Ok(v) if v.is_object() => Self::of(&v),
            _ => Self::default(),
        }
    }

    /// The colours made from now on go by it too.
    pub fn load() -> Self {
        let all = path().and_then(|p| std::fs::read(p).ok()).map_or_else(Self::default, |b| Self::parse(&b));
        all.sync_statics();
        all
    }

    fn sync_statics(&self) {
        ui::ink::tint(self.accent);
        DATES.store(self.dates, Relaxed);
        THOUSAND.store(self.thousand, Relaxed);
        TASKS.store(self.tasks, Relaxed);
        RUN_BOX.store(self.run_box, Relaxed);
        EMOJI.store(self.emoji, Relaxed);
    }

    pub fn hide_after_ms(&self) -> u32 {
        HIDES[self.hide_after.min(HIDES.len() - 1)]
    }

    pub fn reveal_ms(&self) -> u32 {
        REVEALS[self.reveal.min(REVEALS.len() - 1)]
    }

    pub fn slide(&self) -> f32 {
        SLIDES[self.speed.min(SLIDES.len() - 1)]
    }

    /// Changes a setting for every window of ours.
    pub fn change(f: impl FnOnce(&mut Self)) -> Self {
        let was = Self::load();
        let mut now = was.clone();
        f(&mut now);
        if now != was {
            let _ = now.save();
            tell();
        }
        now
    }

    /// Writes it whole beside the old one, then swaps the two.
    pub fn save(&self) -> std::io::Result<()> {
        self.sync_statics();
        let Some(path) = path() else { return Ok(()) };
        crate::preferences::before_change(&path);
        write_atomic(&path, &serde_json::to_vec_pretty(&self.json())?)
    }
}

/// Writes `bytes` to a unique sibling temp file and renames it over `path`, removing the temp file if any
/// step fails, so that a full disk or a crash never truncates the target. Windows write settings while a
/// slider is drawn, so none of them waits for the disk: a thread sees to it that what stands there last
/// is on it.
pub(crate) fn write_atomic(path: &std::path::Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    if let Some(folder) = path.parent() {
        std::fs::create_dir_all(folder)?;
    }
    let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("file");
    let seq = NEXT.fetch_add(1, Relaxed);
    let temp = path.with_file_name(format!("{name}.{}.{seq}.new", std::process::id()));
    let wrote = (|| {
        let mut f = std::fs::File::create(&temp)?;
        f.write_all(bytes)
    })();
    if let Err(e) = wrote {
        let _ = std::fs::remove_file(&temp);
        return Err(e);
    }
    if let Err(e) = std::fs::rename(&temp, path) {
        let _ = std::fs::remove_file(&temp);
        return Err(e);
    }
    flush_soon(path);
    Ok(())
}

/// Has a file on the disk itself a moment after its last change.
fn flush_soon(path: &std::path::Path) {
    static DUE: std::sync::Mutex<Vec<std::path::PathBuf>> = std::sync::Mutex::new(Vec::new());
    let mut due = DUE.lock().unwrap_or_else(|e| e.into_inner());
    if due.iter().any(|p| p == path) {
        return;
    }
    due.push(path.into());
    if due.len() > 1 {
        return;
    }
    drop(due);
    let _ = std::thread::Builder::new().name("to disk".into()).spawn(|| {
        std::thread::sleep(std::time::Duration::from_millis(150));
        // Taken out first: what changes while it is written is seen to by another.
        for p in std::mem::take(&mut *DUE.lock().unwrap_or_else(|e| e.into_inner())) {
            if let Ok(f) = std::fs::File::options().write(true).open(&p) {
                let _ = f.sync_all();
            }
        }
    });
}

/// The message that says a setting changed, here or in another window of ours.
pub fn changed() -> u32 {
    // SAFETY: a static name; the same number for every window of the session.
    unsafe { RegisterWindowMessageW(w!("meniscus.changed")) }
}

pub fn tell() {
    post(0);
}

/// Lets every window follow the glass while its slider is dragged, before anything is saved.
pub fn tell_glass(glass: Glass) {
    post(glass.packed() as usize + 1);
}

/// Whether the message only says how the glass is now; then that is so from here on.
pub fn only_glass(wparam: WPARAM) -> bool {
    if wparam.0 > 0 {
        render::glass::recipe::choose(Glass::unpacked(wparam.0 as u64 - 1));
    }
    wparam.0 > 0
}

/// Whether the message says that all may look otherwise now, dark or light; that is read anew then. For the
/// small surfaces, which keep nothing else of the settings.
pub fn looks_anew(msg: u32, wparam: WPARAM) -> bool {
    let told = msg == windows::Win32::UI::WindowsAndMessaging::WM_SETTINGCHANGE || msg == changed() && msg != 0 && !only_glass(wparam);
    if told {
        render::style::refresh();
    }
    told
}

fn post(what: usize) {
    use windows::Win32::UI::WindowsAndMessaging::FindWindowExW;
    let msg = changed();
    // SAFETY: posts a registered message without pointers to our own top-level windows
    // (explicitly including WS_EX_TOOLWINDOW docks/desktops that HWND_BROADCAST can skip).
    unsafe {
        for class in [w!("meniscus.Dock"), w!("meniscus.Desktop"), w!("meniscus.Preview"), w!("meniscus.Settings")] {
            let mut after = None;
            while let Ok(h) = FindWindowExW(None, after, class, None)
                && h != HWND::default()
            {
                let _ = PostMessageW(Some(h), msg, WPARAM(what), LPARAM(0));
                after = Some(h);
            }
        }
        let _ = PostMessageW(Some(HWND_BROADCAST), msg, WPARAM(what), LPARAM(0));
    }
}

/// Opens the window of settings, or brings the one that is open forward.
pub fn open_settings() {
    open_settings_at("");
}

/// Asks the window of settings for the page of this number.
pub const SHOW: u32 = windows::Win32::UI::WindowsAndMessaging::WM_APP + 9;

/// `page`: the name of the page it shows, as `Files`.
pub fn open_settings_at(page: &str) {
    if !show_settings(page) {
        crate::files::standby::opens(&["--settings", page]);
    }
}

/// Brings the window of settings that is open forward, on `page` if one is named. False when none is.
pub fn show_settings(page: &str) -> bool {
    use windows::Win32::UI::WindowsAndMessaging::{FindWindowW, IsIconic, SW_RESTORE, ShowWindowAsync};
    // SAFETY: a lookup by class, then plain calls on that window.
    unsafe {
        let Ok(open) = FindWindowW(w!("meniscus.Settings"), None) else { return false };
        if let Some(n) = crate::settings::page_of(page) {
            let _ = PostMessageW(Some(open), SHOW, WPARAM(n), LPARAM(0));
        }
        if IsIconic(open).as_bool() {
            let _ = ShowWindowAsync(open, SW_RESTORE);
        }
        // Windows lets only who had the last input bring a window forward: so we make one.
        crate::window::front_us(open);
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn old_choices_are_carried_over() {
        for (old, new) in [(0, 0), (1, 2), (2, 2), (3, 3)] {
            assert_eq!(Config::of(&json!({ "toasts_stay": old })).toast_stay, new, "{old}");
        }
        assert_eq!(Config::of(&json!({ "toasts_stay": 3, "toasts_stay_for": 1 })).toast_stay, 1);
        let one = Config::of(&json!({ "default_apps": true }));
        assert!(one.ours && one.ours_text);
        let files = Config::of(&json!({ "default_apps": true, "default_text": false }));
        assert!(files.ours && !files.ours_text);
        // Nobody was asked about the networks nearby then.
        assert!(!Config::of(&json!({ "clock_panel": [true, true] })).nearby);
    }


    #[test]
    fn keeping_and_removing_from_either_menu_does_not_duplicate_pins() {
        let mut c = Config::default();
        c.set_docked("Test.exe".into(), true);
        c.set_docked("test.exe".into(), true);
        assert_eq!(c.kept, ["test.exe"]);
        c.set_docked("TEST.exe".into(), false);
        assert!(c.kept.is_empty());
        assert_eq!(c.dropped, ["TEST.exe"]);
        c.set_docked("test.exe".into(), true);
        assert!(c.dropped.is_empty());
        assert_eq!(Config::of(&c.json()).kept, c.kept);
    }

    /// One that was written but not read back would be lost.
    #[test]
    fn dock_folders_survive_settings_and_dissolve_on_unpin() {
        let mut c = Config::default();
        c.group("one".into(), "two".into());
        c.group("three".into(), folder_key(&c.stacks[0].id));
        let mut got = Config::of(&c.json());
        assert_eq!(got.stacks, c.stacks);
        got.set_docked("three".into(), false);
        assert_eq!(got.stacks[0].apps, ["two", "one"]);
        got.set_docked("two".into(), false);
        assert!(got.stacks.is_empty());
        assert_eq!(got.kept, ["one"]);
    }

    #[test]
    fn every_setting_is_kept() {
        let Value::Object(all) = Config::default().json() else { panic!() };
        for (name, v) in &all {
            let other = match v {
                Value::Bool(b) => json!(!b),
                Value::Number(n) if name == "launcher_columns" => json!(if n.as_u64() == Some(5) { 6 } else { 5 }),
                Value::Number(n) => json!(if n.as_u64() == Some(0) { 1 } else { n.as_u64().unwrap() - 1 }),
                _ => continue,
            };
            let mut one = all.clone();
            one.insert(name.clone(), other.clone());
            assert_eq!(Config::of(&Value::Object(one)).json()[name], other, "{name}");
        }
    }

    #[test]
    fn write_atomic_replaces_whole_and_cleans_up_temp() {
        let dir = std::env::temp_dir().join(format!("meniscus-atomic-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let file = dir.join("meniscus.json");
        write_atomic(&file, br#"{"a":1}"#).unwrap();
        assert_eq!(std::fs::read(&file).unwrap(), br#"{"a":1}"#);
        write_atomic(&file, br#"{"a":2}"#).unwrap();
        assert_eq!(std::fs::read(&file).unwrap(), br#"{"a":2}"#);
        let leftovers: Vec<_> = std::fs::read_dir(&dir).unwrap().flatten().map(|e| e.file_name()).collect();
        assert_eq!(leftovers.len(), 1, "no .new temp files left behind: {leftovers:?}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn empty_broken_bom_and_newer_settings_keep_valid_siblings() {
        let d = Config::default();
        // Empty, whitespace, truncated, invalid UTF-8, and non-object top-level JSON.
        for bad in [b"".as_slice(), b"   \r\n", br#"{"dock_left": true"#, b"\xFF\xFE\x00bad", b"[1,2,3]", b"42", b"null", br#""text""#] {
            assert_eq!(Config::parse(bad), d);
        }
        // UTF-8 BOM written by editors/PowerShell must not wipe all settings.
        let bom = Config::parse(b"\xEF\xBB\xBF{\"dock_left\": true, \"accent\": 2, \"future_key\": {\"nested\": [1, true]}}");
        assert!(bom.left);
        assert_eq!(bom.accent, 2);
        assert_eq!(bom.size, d.size);
        // Mixed odd/corrupt/out-of-range/future fields preserve every valid sibling field.
        let mixed = Config::parse(br#"{
            "future_flag": true,
            "dock_size": 99,
            "dock_left": "yes",
            "dock_names": false,
            "accent": 999,
            "launcher_columns": 1,
            "tasks_columns": 99999,
            "tasks_widths": ["bad", 999999, 120],
            "tasks_proc_cols": 999999999999,
            "tasks_proc_order": [0, "x", 999, 2],
            "tasks_proc_widths": [80, "bad", 99999],
            "tasks_service_cols": 255,
            "desktop": [["ok", true, 2, 3], ["huge", true, 999999999999, 0], "bad"],
            "files_side": [false, "bad"],
            "dock_corner": [false],
            "clock_panel": [false, null, false],
            "launcher_buttons": [false, 1],
            "notepad_wrap": false
        }"#);
        assert_eq!(mixed.size, 2);
        assert_eq!(mixed.left, d.left);
        assert!(!mixed.names);
        assert_eq!(mixed.accent, ui::ink::ACCENTS.len() - 1);
        assert_eq!(mixed.columns, 5);
        assert_eq!(mixed.tasks_columns, 255);
        assert_eq!(mixed.tasks_widths[0], 0);
        assert_eq!(mixed.tasks_widths[1], 0);
        assert_eq!(mixed.tasks_widths[2], 120);
        assert_eq!(mixed.tasks_proc_cols, d.tasks_proc_cols);
        assert_eq!(mixed.tasks_proc_order, vec![0, 2]);
        assert_eq!(mixed.tasks_proc_widths, vec![80, 0, 0]);
        assert_eq!(mixed.tasks_service_cols, 0b111);
        assert_eq!(mixed.placed, vec![Placed { key: "ok".into(), app: true, col: 2, row: 3 }]);
        assert_eq!(mixed.side, [false, d.side[1], d.side[2], d.side[3], d.side[4], d.side[5], d.side[6]]);
        assert_eq!(mixed.corner, [false, d.corner[1], d.corner[2], d.corner[3], d.corner[4], d.corner[5], d.corner[6], d.corner[7]]);
        assert_eq!(mixed.panel[0], false);
        assert_eq!(mixed.panel[1], d.panel[1]);
        assert_eq!(mixed.panel[2], false);
        assert_eq!(mixed.foot, [false, d.foot[1], d.foot[2], d.foot[3]]);
        assert!(!mixed.wrap);
        // Wrong type on tasks_proc_cols / tasks_service_cols falls back to defaults.
        let wrong_type = Config::parse(br#"{"tasks_proc_cols": "bad", "tasks_service_cols": "bad"}"#);
        assert_eq!(wrong_type.tasks_proc_cols, d.tasks_proc_cols);
        assert_eq!(wrong_type.tasks_service_cols, d.tasks_service_cols);
    }

    /// The corner had five switches at first, and showed the battery and the language without asking.
    #[test]
    fn a_corner_of_five_switches_keeps_their_meaning() {
        let old = Config::parse(br#"{ "dock_corner": [true, false, true, false, false] }"#);
        assert_eq!(old.corner, [true, false, true, false, false, true, false, false]);
        assert_eq!(Config::parse(b"{}").corner, [true, true, true, true, true, true, false, false]);
        assert_eq!((CORNER[BATTERY], CORNER[KEYBOARD]), ("Battery", "Keyboard language"));
        let mut row = CORNER_ROW;
        row.sort();
        assert_eq!(row, [0, 1, 2, 3, 4, 5, 6, 7]);
        let previous = Config::parse(br#"{"dock_corner":[false,false,false,true,true,false,true]}"#);
        assert!(previous.corner[KEYBOARD] && !previous.corner[OSK]);
    }

    #[test]
    fn what_is_saved_is_read_back_and_nonsense_is_not() {
        let c = Config { show_icons: false, lock_bin: false, sort: 3, icons: 2, arrange: true, side: [false, true, true, false, false, true, false], corner: [false, true, false, true, false, false, true, true], panel: [false, true, false, true, false, true, false, true, false, true], hide_after: 3, reveal: 2, speed: 0, dates: 2, thousand: true, descending: true, left: true, joined: true, columns: 7, extent: 2, app_icons: 0, app_names: false, pin_rows: 4, start_all: true, most_used: true, foot: [true, false, true, false], learn: false, answers: false, actions: false, web_enter: false, size: 0, paste: false, pins: Some(vec!["a".into()]), placed: vec![Placed { key: "b".into(), app: true, col: 3, row: 1 }], ..Config::default() };
        assert_eq!(Config::of(&c.json()), c);
        // It looks for updates unless somebody said no, also for settings from before there were any.
        assert!(Config::of(&json!({})).updates && Config::of(&json!({})).updates_alone);
        let off = Config { updates: false, updates_alone: false, ..Config::default() };
        assert_eq!((Config::of(&off.json()), off.json()["updates"].clone()), (off, json!(false)));
        assert_eq!(Config::of(&json!({ "dock_size": 90, "dock_left": "yes" })), Config { size: 2, ..Config::default() });
        assert_eq!(Config::of(&json!(null)), Config::default());
    }

    #[test]
    fn old_settings_without_folders_stay_readable_and_folders_round_trip() {
        let old = json!({ "launcher_pins": ["app.a", "app.b"] });
        let parsed = Config::of(&old);
        assert_eq!(parsed.pins, Some(vec!["app.a".into(), "app.b".into()]));
        assert!(parsed.pin_folders.is_empty());

        let with_folder = Config {
            pins: Some(vec![folder_key("f1"), "app.c".into()]),
            pin_folders: vec![PinFolder { id: "f1".into(), name: "Tools".into(), apps: vec!["app.a".into(), "app.b".into()] }],
            ..Config::default()
        };
        let back = Config::of(&with_folder.json());
        assert_eq!(back.pins, with_folder.pins);
        assert_eq!(back.pin_folders, with_folder.pin_folders);
        assert_eq!(folder_id(&folder_key("f1")), Some("f1"));
        assert_eq!(folder_id("app.c"), None);
    }
}

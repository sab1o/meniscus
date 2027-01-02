//! What can be done with an app of the dock: a small panel that pours out of its hill.

use crate::dock::app_face;
use crate::jump::{Jump, Way};
use crate::scene::Entry;
use ui::list::{List, Look, act};
use ui::{Icon, Rect, Side, Ui, Weight, id, point};

pub use ui::list::{named, slide};

pub const W: f32 = 248.0;
pub const ITEM_W: f32 = 252.0;
const PAD: f32 = 8.0;

/// What was picked.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Pick {
    Open,
    Show,
    Minimize,
    /// As administrator.
    Admin,
    More,
    Keep,
    Snap,
    Zone(usize, usize),
    ChangeIcon,
    Member(usize),
    Page(usize),
    Ungroup,
    RestoreIcon,
    Drop,
    Folder,
    End,
    /// Of the bin.
    Empty,
    Close,
    /// One of the app's own tasks, and of what it opened last.
    Task(usize),
    Last(usize),
}

/// What stands on the menu of an app, in groups.
#[derive(Default)]
pub struct Sheet {
    pub split: Option<u32>,
    groups: Vec<Vec<(Icon, String, Pick)>>,
}

/// Between two groups.
const GAP: f32 = 11.0;
const LOW: f32 = 36.0;

impl Sheet {
    /// `windows`: how many it has open. `stands`: whether one of them is not minimised.
    pub fn of(app: &Entry, windows: usize, stands: bool, jump: Option<&Jump>) -> Self {
        let row = |icon, name: &str, pick| (icon, name.to_string(), pick);
        let none = Jump::default();
        let jump = jump.unwrap_or(&none);
        let ways = |icon, of: &[Way], pick: fn(usize) -> Pick| of.iter().enumerate().map(|(i, w)| (icon, w.name.clone(), pick(i))).collect::<Vec<_>>();
        if app.path == crate::art::BIN {
            let groups = vec![vec![row(Icon::Open, "Open", Pick::Open)], vec![row(Icon::Trash, "Empty Recycle Bin", Pick::Empty)]];
            return Self { split: None, groups };
        }
        let ours = app.path.starts_with("meniscus:");
        let exe = app.path.to_lowercase().ends_with(".exe");
        let mut now = Vec::new();
        if app.running {
            now.push(row(Icon::Windowed, "Snap window", Pick::Snap));
            now.push(if stands { row(Icon::Min, "Minimize", Pick::Minimize) } else { row(Icon::Reveal, "Show", Pick::Show) });
        }
        // Many apps offer this themselves.
        let offers = jump.tasks.iter().any(|t| t.name.to_lowercase().starts_with("new window"));
        if !offers {
            now.push(if app.running { row(Icon::Add, "New window", Pick::Open) } else { row(Icon::Open, "Open", Pick::Open) });
        }
        if exe && !ours {
            now.push(row(Icon::Person, "Run as administrator", Pick::Admin));
        }
        let mut about = Vec::new();
        if !ours {
            about.push(row(Icon::Folder, "Show in folder", Pick::Folder));
        }
        about.push(if app.kept { row(Icon::Pin, "Remove from dock", Pick::Drop) } else { row(Icon::Pin, "Keep in dock", Pick::Keep) });
        about.push(row(Icon::Grid, "Change icon", Pick::ChangeIcon));
        if !ours {
            about.push(row(Icon::Dots, "More actions", Pick::More));
        }
        let mut end = Vec::new();
        if app.running {
            // Explorer is the ground Windows stands on.
            if !ours && !app.path.to_lowercase().ends_with(r"\explorer.exe") {
                end.push(row(Icon::Power, "End task", Pick::End));
            }
            let all = if windows > 1 { format!("Close all {windows} windows") } else { "Close window".into() };
            end.push((Icon::Close, all, Pick::Close));
        }
        let groups = vec![ways(Icon::Recent, &jump.last, Pick::Last), ways(Icon::Play, &jump.tasks, Pick::Task), now, about, end];
        Self { split: None, groups: groups.into_iter().filter(|g| !g.is_empty()).collect() }
    }

    pub fn collection(items: &[Entry], page: usize, folder: bool, height: f32) -> Self {
        let limit = (((height - 224.0) / LOW) as usize).clamp(2, 10);
        let start = page * limit;
        let mut rows = Vec::new();
        if page > 0 { rows.push((Icon::Dots, "Previous".into(), Pick::Page(page - 1))); }
        for (i, a) in items.iter().enumerate().skip(start).take(limit) {
            rows.push((Icon::Open, a.name.clone(), Pick::Member(i)));
        }
        if start + limit < items.len() { rows.push((Icon::Dots, "Next".into(), Pick::Page(page + 1))); }
        if folder { rows.push((Icon::Grid, "Ungroup".into(), Pick::Ungroup)); }
        Self { split: None, groups: vec![rows] }
    }

    pub fn restore_icon(&mut self) {
        if let Some(group) = self.groups.iter_mut().find(|g| g.iter().any(|r| r.2 == Pick::ChangeIcon)) {
            group.push((Icon::Grid, "Reset icon".into(), Pick::RestoreIcon));
        }
    }

    /// What its rows say, in small letters.
    pub fn names(&self) -> Vec<String> {
        self.groups.iter().flatten().map(|r| r.1.to_lowercase()).collect()
    }

    /// What it says, in a number.
    pub fn looks(&self) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut h = std::hash::DefaultHasher::new();
        for g in &self.groups {
            g.len().hash(&mut h);
            g.iter().for_each(|r| r.1.hash(&mut h));
        }
        h.finish()
    }

    pub fn height(&self) -> f32 {
        if self.split.is_some() { return 258.0; }
        2.0 * PAD + HEAD + LOW * self.groups.iter().map(Vec::len).sum::<usize>() as f32 + GAP * self.groups.len().saturating_sub(1) as f32
    }

    /// As wide as its longest name needs, within reason: the names of windows and files have no end.
    pub fn wide(&self, ui: &Ui) -> f32 {
        if self.split.is_some() { return 300.0; }
        self.groups.iter().flatten().map(|r| 2.0 * PAD + 62.0 + ui::list::room(ui, &r.1)).fold(W, f32::max).min(340.0)
    }

    pub fn draw(&self, ui: &Ui, r: Rect, app: &Entry) -> Option<Pick> {
        let head = Rect::new(r.x + PAD, r.y + PAD, r.w - 2.0 * PAD, HEAD);
        app_face(ui, Rect::around(point(head.x + 25.0, head.y + 25.0), 36.0, 36.0), app);
        title(ui, head, Rect::new(head.x + 53.0, head.y, head.w - 62.0, 50.0), app);
        if let Some(split) = self.split { return crate::snap::preview(ui, r, split); }
        let mut picked = None;
        let plate = ui::list::plate(ui, id(("dock-menu", crate::icons::key(&app.start))), r);
        let mut y = r.y + PAD + HEAD;
        for (g, group) in self.groups.iter().enumerate() {
            if g > 0 {
                ui.paint.plate(Rect::new(r.x + PAD + 14.0, y + GAP / 2.0 - 0.5, r.w - 2.0 * PAD - 28.0, 1.0), 0.5, ui.ink.hover);
                y += GAP;
            }
            for (n, (icon, name, pick)) in group.iter().enumerate() {
                let row = Rect::new(r.x + PAD, y, r.w - 2.0 * PAD, LOW);
                y += LOW;
                let key = id(("dock-menu", crate::icons::key(&app.start), name, g, n));
                let touch = ui.touch(key, row);
                let ink = if matches!(pick, Pick::End | Pick::Close | Pick::Empty) { ui.ink.warn } else { ui.ink.text };
                if touch.hover {
                    plate.on(ui::list::lies(row));
                }
                ui.paint.icon(point(row.x + 25.0, row.center().y), *icon, if *pick == Pick::Close { 14.0 } else { 18.0 }, ink, touch.t);
                named(ui, key, Rect::new(row.x + 53.0, row.y, row.w - 62.0, row.h), name, ink, touch.hover);
                if touch.clicked {
                    picked = Some(*pick);
                }
            }
        }
        picked
    }
}

/// The app itself, on top: its icon came along from the dock.
const HEAD: f32 = 54.0;

fn title(ui: &Ui, head: Rect, words: Rect, app: &Entry) {
    let key = id(("menu-title", crate::icons::key(&app.start)));
    if !slide(ui, key, words, &app.name, 16.0, Weight::Bold, ui.ink.text, ui.over(head)) {
        ui.paint.text(words, &app.name, 16.0, Weight::Bold, Side::Left, ui.ink.text);
    }
}

/// The menu of something on the desktop.
pub fn item(ui: &Ui, r: Rect, app: &Entry, images: &std::collections::HashMap<u32, windows::Win32::Graphics::Direct2D::ID2D1Bitmap1>, rows: &List<crate::icons::Pick>) -> Option<crate::icons::Pick> {
    let head = Rect::new(r.x + PAD, r.y + PAD, r.w - 2.0 * PAD, HEAD);
    app_face(ui, Rect::around(point(head.x + 25.0, head.y + 25.0), 36.0, 36.0), app);
    title(ui, head, Rect::new(head.x + 53.0, head.y, head.w - 62.0, 50.0), app);
    let image = |p: &crate::icons::Pick| if let crate::icons::Pick::Shell(id) = p { images.get(id).cloned() } else { None };
    let all = Rect { y: head.bottom(), h: rows.height(), ..head };
    rows.draw(ui, id(("item-menu", crate::icons::key(&app.start))), all, &Look { image: &image, ..Default::default() }).clicked
}

pub fn item_wide(ui: &Ui, rows: &List<crate::icons::Pick>) -> f32 {
    rows.wide(ui, ITEM_W - 2.0 * PAD) + 2.0 * PAD
}

pub fn item_height(rows: &List<crate::icons::Pick>) -> f32 {
    2.0 * PAD + HEAD + rows.height()
}

/// What the Windows button's own menu does.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Tool {
    Files,
    Run,
    Terminal,
    Tasks,
    Pages,
    /// Who may know where the PC is.
    Location,
    Apps,
    Devices,
    Bare,
    Settings,
    Lock,
    Sleep,
    Restart,
    Off,
}

fn list(asks: Option<Tool>) -> List<'static, Tool> {
    let sure = |icon, name, really, tool| act(icon, if asks == Some(tool) { really } else { name }, tool).red(true);
    List::new([act(Icon::Folder, "Files", Tool::Files), act(Icon::Keyboard, "Terminal", Tool::Terminal), act(Icon::Play, "Run", Tool::Run)])
        .and([
            act(Icon::List, "Task Manager", Tool::Tasks),
            act(Icon::Grid, "Installed apps", Tool::Apps),
            act(Icon::Dock, "Device Manager", Tool::Devices),
            act(Icon::Windows, "Windows settings", Tool::Pages),
        ])
        .and([act(Icon::Reveal, "Show desktop", Tool::Bare), act(Icon::Gear, "Meniscus settings", Tool::Settings)])
        .and([act(Icon::Person, "Lock", Tool::Lock), act(Icon::Moon, "Sleep", Tool::Sleep)])
        .and([sure(Icon::Refresh, "Restart", "Restart now?", Tool::Restart), sure(Icon::Power, "Shut down", "Shut down now?", Tool::Off)])
}

pub fn tools_height() -> f32 {
    2.0 * PAD + list(None).height()
}

/// `asks`: the one that waits for a second click, as it ends the session.
pub fn tools(ui: &Ui, r: Rect, asks: &mut Option<Tool>) -> Option<Tool> {
    let tool = list(*asks).draw(ui, id("tools"), r.grown(-PAD), &Look { lit: *asks, ..Default::default() }).clicked?;
    if matches!(tool, Tool::Restart | Tool::Off) && *asks != Some(tool) {
        *asks = Some(tool);
        return None;
    }
    Some(tool)
}

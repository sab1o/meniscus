//! What the task manager shows: the processes as a list, the last minute of the PC as lines, and
//! what starts at sign-in as switches.

mod details;
mod menu;
mod pcols;
mod performance;
mod run;
mod services;
mod users;

use super::admin::Admin;
use super::perf::Perf;
use super::procs::{self, By, Group, Key, Proc};
use super::startup;
use crate::field::Field;
use render::Device;
use render::glass::board::{Pane, Print};
use render::glass::recipe::Recipe;
use shelldata::Image;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::Instant;
use ui::alert::Alert;
use ui::controls::{bar, button, switch};
use ui::ink::{Ink, faded};
use ui::list::{List, act, choice};
use ui::{Icon, Point, Rect, Side, Ui, Weight, apart, edge, id, point, side};
use windows::Win32::Graphics::Direct2D::ID2D1Bitmap1;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows_core::Result;

pub use performance::Item;
pub use details::{COLS, SHOWN as COLUMNS_SHOWN};
pub use pcols::{COUNT as PROC_COLUMNS_COUNT, DEFAULT_MASK as PROC_COLUMNS_DEFAULT, ProcCol, ProcLayout, default_order as default_proc_order, want_cmdline, want_gpu_engine, want_gpu_mem, want_publisher};
use details::Col;
use menu::{Affinity, Asked, Menu, Of, Said};
use ui::popup::Popup;

pub const SIDE: f32 = 208.0;
const ITEM: f32 = 43.0;
const NAV: f32 = 44.0;
/// Where the lists begin, under the title and the headings.
const TOP: f32 = 112.0;
/// From this width on there is room for words at the top.
const ROOMY: f32 = 1080.0;
/// How large the name of a page is.
const NAME: f32 = 20.0;
const ROW: f32 = 34.0;
const HEAD: f32 = 36.0;
const ENTRY: f32 = 56.0;
/// Each resource keeps one colour everywhere in the task manager (header, heat, graph, small view).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Metric {
    Cpu,
    Memory,
    Disk,
    Network,
    Gpu,
}

/// Colour table tuned for >= 4.5:1 contrast on both dark and light grouped pages.
pub(super) fn metric_color(m: Metric, dark: bool) -> ui::ink::Rgba {
    use ui::ink::rgb;
    if dark {
        match m {
            Metric::Cpu => rgb(46, 158, 255),
            Metric::Memory => rgb(191, 114, 248),
            Metric::Disk => rgb(56, 214, 100),
            Metric::Network => rgb(255, 162, 64),
            Metric::Gpu => rgb(255, 92, 134),
        }
    } else {
        match m {
            Metric::Cpu => rgb(0, 102, 204),
            Metric::Memory => rgb(126, 42, 188),
            Metric::Disk => rgb(18, 128, 52),
            Metric::Network => rgb(176, 86, 0),
            Metric::Gpu => rgb(190, 24, 68),
        }
    }
}

pub(super) fn metric_of_by(by: By) -> Option<Metric> {
    match by {
        By::Cpu => Some(Metric::Cpu),
        By::Memory => Some(Metric::Memory),
        By::Disk => Some(Metric::Disk),
        By::Gpu => Some(Metric::Gpu),
        By::Name => None,
    }
}

/// Seconds a sentence stays.
pub const SAID: f32 = 3.0;

#[derive(Clone, Copy, PartialEq)]
enum To {
    Up,
    Down,
    First,
    Last,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Tab {
    Processes,
    Details,
    Performance,
    Services,
    Startup,
    Users,
}

pub const TABS: [(Icon, &str, Tab); 6] = [
    (Icon::Layers, "Processes", Tab::Processes),
    (Icon::Table, "Details", Tab::Details),
    (Icon::Activity, "Performance", Tab::Performance),
    (Icon::Cog, "Services", Tab::Services),
    (Icon::Power, "Startup", Tab::Startup),
    (Icon::People, "Users", Tab::Users),
];

/// How often it reads, by name; None between the readings where it is paused.
pub const SPEEDS: [(&str, Option<u64>); 4] = [("High", Some(500)), ("Normal", Some(1000)), ("Low", Some(4000)), ("Paused", None)];
const PAUSED: usize = SPEEDS.len() - 1;

/// What the user chose in the menu at the window's buttons.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Options {
    pub top: bool,
    /// The page it opens on, by its place in the list.
    pub start: usize,
    pub speed: usize,
    /// A small processor meter in the tray.
    pub tray: bool,
}

impl Default for Options {
    fn default() -> Self {
        Self { top: false, start: 0, speed: 1, tray: false }
    }
}

/// What the window has to do.
pub enum Do {
    Min,
    Max,
    Close,
    /// Do it, as we are; and once more as administrator.
    Act(Admin),
    Elevated(Admin),
    Reveal(String),
    Copy(String),
    Open(&'static str),
    /// Bring a program's window to the front, or minimise it.
    Raise(isize),
    Shrink(isize),
    /// Look a program's name up in the browser.
    Search(String),
    /// Windows' Properties of this file.
    About(String),
    /// The columns of the table to keep, and the widths dragged.
    Columns(u32),
    Widths([u16; COLS]),
    ProcLayout(ProcLayout),
    ServiceCols(u32),
    /// Another page is shown: only what it shows is read.
    Page(Tab),
    Options(Options),
    /// Read now.
    Refresh,
    /// What a window of this program waits for.
    Chain(isize, String, Vec<Proc>),
    /// Its memory into a file.
    Dump(Proc),
    /// Into the small window, or back.
    Mini(bool),
    /// Our settings, where the task manager's are.
    Settings,
    /// Ask for "Run new task": the lines typed before are read first.
    NewTask(Rect),
    Browse,
    /// Start this line, perhaps as administrator, and keep these.
    Ran(String, bool, Vec<String>),
    /// End these, and start this program again.
    Restart(Vec<Proc>, String),
}

/// One line of the process list.
#[derive(Clone, Copy)]
enum Row {
    /// Apps or the rest, and how many there are.
    Head(bool, usize),
    /// A group by its number, or one of what stands under it.
    Group(usize),
    Child(usize),
}

pub struct Page {
    pub ui: Ui,
    pub maximized: bool,
    pub tab: Tab,
    all: Vec<Proc>,
    groups: Vec<Group>,
    rows: Vec<Row>,
    by: By,
    down: bool,
    open: HashSet<Key>,
    /// Folded up, their lines still going back under them.
    closing: HashSet<Key>,
    /// Where each line stood when last drawn, to tell how far it moves.
    stood: HashMap<ui::Id, f32>,
    /// The chosen row: its process, and whether it stands for its whole group.
    chosen: Option<(Key, bool)>,
    scroll: [f32; 6],
    /// The chosen row is to be brought into sight.
    reveal: bool,
    /// Configurable Processes columns, their order, widths, and drag/resize state.
    pub proc_layout: ProcLayout,
    psizing: Option<(ProcCol, f32, f32)>,
    pdragging: Option<(ProcCol, f32)>,
    /// Services page optional columns (bit 0: Status, 1: PID, 2: Starts).
    pub service_cols: u32,
    /// The table: its columns, its order and its lines.
    pub columns: u32,
    dsort: (Col, bool),
    pub widths: [u16; COLS],
    /// How wide the columns must be for what is listed, and words already measured.
    fitted: Option<[f32; COLS]>,
    measured: HashMap<String, f32>,
    /// The column whose edge is dragged, from where and how wide it was; the last click on an edge.
    sizing: Option<(Col, f32, f32)>,
    edged: Option<(Col, Instant)>,
    /// The pointer is on an edge that can be dragged.
    pub edge: bool,
    lines: Vec<usize>,
    pub services: Option<Vec<super::services::Service>>,
    service_chosen: Option<String>,
    pub sessions: Option<Vec<super::users::Session>>,
    users_open: HashSet<u32>,
    affinity: Option<Affinity>,
    panel: Option<run::Panel>,
    /// What Performance shows large, its graph as it stands there and where, and as it was before this one.
    pub item: Item,
    curve: performance::Curve,
    before: performance::Curve,
    card: Rect,
    /// What was on screen a frame ago, by tab and measured thing, and the pictures of what is going.
    drawn: Option<(Tab, Item)>,
    going: Vec<Print>,
    /// It is the small window now.
    pub mini: bool,
    pub options: Options,
    /// More than one line of the table chosen.
    picked: HashSet<Key>,
    /// Ctrl and Shift as the pointer was last seen.
    pub mods: (bool, bool),
    /// What Tab goes through, as last drawn, and where it is.
    stops: Vec<Rect>,
    ring: Option<usize>,
    /// A press to be made for the keyboard.
    tap: Option<Point>,
    /// Since when rows may glide: something the user did moved them.
    glide: Option<Instant>,
    /// How quickly it reads again once it goes on.
    speed: usize,
    /// Where the buttons at the top begin: left of them the window is dragged.
    buttons: f32,
    /// How high the page is, and the room it has.
    tall: f32,
    room: Rect,
    pub search: Field,
    pub asks: bool,
    pub perf: Perf,
    entries: Option<Vec<startup::Entry>>,
    images: HashMap<usize, ID2D1Bitmap1>,
    /// Fade-in progress (0..1) per loaded icon bitmap so new icons arrive smoothly once.
    icon_fade: HashMap<usize, f32>,
    /// The menu, and what it is about.
    popup: Popup<menu::Pick>,
    /// Where the search stands.
    field: Rect,
    menu: Option<Menu>,
    alert: Option<Alert<bool>>,
    /// What waits for the answer.
    asked: Option<Asked>,
    pub said: Option<Said>,
    /// The last click on a group, for a second one.
    clicked: Option<(Key, Instant)>,
    act: Vec<Do>,
}

fn size(bytes: f64) -> String {
    let (kb, mb, gb) = (1024.0, 1024.0 * 1024.0, 1024.0 * 1024.0 * 1024.0);
    if bytes >= gb * 0.995 {
        format!("{:.1} GB", bytes / gb)
    } else if bytes >= mb * 100.0 {
        format!("{:.0} MB", bytes / mb)
    } else if bytes >= mb * 0.95 {
        format!("{:.1} MB", bytes / mb)
    } else {
        format!("{:.0} KB", bytes / kb)
    }
}

fn percent(v: f32) -> String {
    if v < 0.05 { "0%".into() } else if v < 9.95 { format!("{v:.1}%") } else { format!("{v:.0}%") }
}

fn rate(v: f32) -> String {
    if v < 512.0 { "0 KB/s".into() } else { format!("{}/s", size(f64::from(v))) }
}

impl Page {
    pub fn new(dev: &Device, size: (u32, u32), scale: f32, dark: bool) -> Result<Self> {
        let mut ui = Ui::new(dev, size, scale, dark)?;
        ui.ink = Ink::page(dark);
        crate::ground::lay(&ui);
        Ok(Self {
            ui,
            maximized: false,
            tab: Tab::Processes,
            all: Vec::new(),
            groups: Vec::new(),
            rows: Vec::new(),
            by: By::Cpu,
            down: true,
            open: HashSet::new(),
            closing: HashSet::new(),
            stood: HashMap::new(),
            chosen: None,
            scroll: [0.0; 6],
            reveal: false,
            proc_layout: ProcLayout::default(),
            psizing: None,
            pdragging: None,
            service_cols: 0b111,
            columns: details::SHOWN,
            dsort: (Col::Cpu, true),
            widths: [0; COLS],
            fitted: None,
            measured: HashMap::new(),
            sizing: None,
            edged: None,
            edge: false,
            lines: Vec::new(),
            services: None,
            service_chosen: None,
            sessions: None,
            users_open: HashSet::new(),
            affinity: None,
            speed: 1,
            buttons: 0.0,
            glide: None,
            panel: None,
            item: Item::Cpu,
            curve: Default::default(),
            before: Default::default(),
            card: Rect::default(),
            drawn: None,
            going: Vec::new(),
            mini: false,
            options: Options::default(),
            picked: HashSet::new(),
            mods: (false, false),
            stops: Vec::new(),
            ring: None,
            tap: None,
            tall: 0.0,
            room: Rect::default(),
            search: Field::default(),
            asks: false,
            perf: Perf::default(),
            entries: None,
            images: HashMap::new(),
            icon_fade: HashMap::new(),
            popup: Popup::default(),
            field: Rect::default(),
            menu: None,
            alert: None,
            asked: None,
            said: None,
            clicked: None,
            act: Vec::new(),
        })
    }

    /// The pointer is on the list, or something is open about a row: nothing may move under it.
    fn held(&self) -> bool {
        let over = self.ui.pointer.at.is_some_and(|p| p.x >= self.room.x && p.y >= self.room.y && p.x < self.room.right() && p.y < self.room.bottom());
        matches!(self.tab, Tab::Processes | Tab::Details) && over || self.popup.shown() || self.alert.is_some()
    }

    /// A new reading of the processes.
    pub fn read(&mut self, all: Vec<Proc>, perf: Perf) {
        let order: Vec<Key> = self.groups.iter().map(|g| g.root(&self.all).key()).collect();
        let held = self.held();
        let lines: Vec<Key> = self.lines.iter().filter_map(|&i| self.all.get(i)).map(Proc::key).collect();
        self.all = all;
        self.perf = perf;
        self.groups = procs::groups(&self.all);
        procs::sort(&mut self.groups, &self.all, self.by, self.down);
        if held {
            procs::hold(&mut self.groups, &self.all, &order);
        }
        self.lines.clear();
        self.lay_lines(held.then_some(&lines[..]));
        self.lay();
    }

    /// Whether the page that is open tells anything of a reading of the processes: these two show lists of
    /// their own.
    pub fn tells_figures(&self) -> bool {
        self.mini || !matches!(self.tab, Tab::Services | Tab::Startup)
    }

    /// Nothing was read yet.
    pub fn is_empty(&self) -> bool {
        self.all.is_empty()
    }

    pub fn listed(&mut self, entries: Vec<startup::Entry>) {
        self.entries = Some(entries);
    }

    fn lay_lines(&mut self, held: Option<&[Key]>) {
        self.fitted = None;
        let words = self.search.words();
        self.lines = details::order(&self.all, self.dsort.0, self.dsort.1, held);
        self.lines.retain(|&i| procs::matches(&self.all[i], &words));
    }

    /// Which lines there are, in their order.
    fn lay(&mut self) {
        // A reading held the table's places already.
        if self.lines.is_empty() {
            self.lay_lines(None);
        }
        let words = self.search.words();
        self.rows.clear();
        for app in [true, false] {
            let found: Vec<usize> = (0..self.groups.len()).filter(|&n| self.groups[n].app == app && self.groups[n].members.iter().any(|&i| procs::matches(&self.all[i], &words))).collect();
            if found.is_empty() {
                continue;
            }
            self.rows.push(Row::Head(app, found.len()));
            for n in found {
                let g = &self.groups[n];
                self.rows.push(Row::Group(n));
                if g.members.len() > 1 && { let k = g.root(&self.all).key(); self.open.contains(&k) || self.closing.contains(&k) } {
                    self.rows.extend(g.members.iter().map(|&i| Row::Child(i)));
                }
            }
        }
        // Nothing that is not on the list stays chosen: Delete would end it unseen.
        let listed: HashSet<Key> = self.lines.iter().map(|&i| self.all[i].key()).collect();
        self.picked.retain(|k| listed.contains(k));
        self.chosen = self.chosen.and_then(|c| match self.tab {
            Tab::Details => self.lines.iter().any(|&i| self.all[i].key() == c.0).then_some((c.0, false)),
            _ => self.rows.iter().filter_map(|r| self.stands_for(*r)).find(|s| s.0 == c.0),
        });
    }

    pub(super) fn sort_by(&mut self, by: By) {
        self.glide = Some(Instant::now());
        // First click: largest first (A-Z for Name). Second: turned round. Third: usual order (CPU, largest first).
        let (next_by, next_down) = if self.by != by {
            (by, true)
        } else if self.down {
            (by, false)
        } else {
            (By::Cpu, true)
        };
        (self.by, self.down) = (next_by, next_down);
        procs::sort(&mut self.groups, &self.all, self.by, self.down);
        self.lay();
    }

    /// The processes a row stands for.
    fn of(&self, (key, whole): (Key, bool)) -> Vec<usize> {
        let Some(i) = self.all.iter().position(|p| p.key() == key) else { return Vec::new() };
        let group = self.groups.iter().find(|g| g.members[0] == i);
        match group.filter(|_| whole) {
            Some(g) => g.members.clone(),
            None => vec![i],
        }
    }

    /// The page the user wants it to open on.
    pub fn start_on(&mut self) {
        if let Some(t) = TABS.get(self.options.start) {
            self.show(t.2);
        }
    }

    pub fn show(&mut self, tab: Tab) {
        (self.tab, self.asks, self.affinity) = (tab, false, None);
        self.popup.close();
        (self.sizing, self.edge) = (None, false);
        self.lines.clear();
        self.picked.clear();
        self.ring = None;
        self.lay();
        self.act.push(Do::Page(tab));
    }

    /// Another window is used, or a menu opened there.
    pub fn left(&mut self) {
        self.popup.close();
    }

    pub fn wheel(&mut self, notches: f32) {
        if self.alert.is_some() {
            return;
        }
        if self.popup.wheel(notches) {
            return;
        }
        self.scroll[self.tab as usize] -= notches * 90.0;
    }

    fn look_for(&mut self) {
        self.scroll[self.tab as usize] = 0.0;
        self.lines.clear();
        self.lay();
    }

    pub fn typed(&mut self, c: char) {
        if self.running() {
            return self.panel_typed(c);
        }
        if self.alert.is_some() || self.popup.is_open() || c.is_control() && !self.asks || c == ' ' && !self.asks {
            return;
        }
        if !matches!(self.tab, Tab::Processes | Tab::Details | Tab::Services | Tab::Users) {
            self.show(Tab::Processes);
        }
        (self.asks, self.ring) = (true, None);
        self.search.typed(c);
        self.look_for();
    }

    /// True when the key was used.
    pub fn key(&mut self, k: VIRTUAL_KEY, ctrl: bool, shift: bool) -> bool {
        if let Some(alert) = &mut self.alert {
            let picked = match k {
                VK_ESCAPE => alert.escape(),
                VK_RETURN => alert.enter(),
                _ => None,
            };
            if let Some(yes) = picked {
                self.answered(yes);
            }
            return true;
        }
        if self.menu_key(k) {
            return true;
        }
        if self.mini {
            let back = k == VK_ESCAPE || ctrl && k == VK_M;
            if back {
                self.act.push(Do::Mini(false));
            }
            return true;
        }
        if ctrl && k == VK_M && self.tab == Tab::Performance {
            self.act.push(Do::Mini(true));
            return true;
        }
        if self.running() {
            self.panel_key(k, ctrl, shift);
            return true;
        }
        match k {
            VK_ESCAPE if self.ring.is_some() => self.ring = None,
            VK_TAB if !ctrl && !self.stops.is_empty() => {
                let n = self.stops.len();
                self.ring = Some(self.ring.map_or(if shift { n - 1 } else { 0 }, |i| (i + if shift { n - 1 } else { 1 }) % n));
            }
            VK_RETURN | VK_SPACE if self.ring.is_some() => self.tap = self.ring.and_then(|i| self.stops.get(i)).map(|r| r.center()),
            VK_F5 => self.act.push(Do::Refresh),
            VK_RETURN if !self.asks || matches!(self.tab, Tab::Processes) && self.chosen.is_some() => self.enter(),
            VK_LEFT | VK_RIGHT if !self.asks && self.tab == Tab::Processes => self.folding(self.ui.arrow(k) == VK_RIGHT),
            VK_HOME | VK_END if !self.asks => self.step(if k == VK_HOME { To::First } else { To::Last }, shift),
            VK_N if ctrl => self.act.push(Do::NewTask(Rect::default())),
            VK_ESCAPE if self.close_affinity() => {}
            VK_ESCAPE if self.asks || !self.search.words().is_empty() => {
                self.search.say("");
                self.asks = false;
                self.look_for();
            }
            VK_F if ctrl => self.asks = true,
            VK_TAB if ctrl => {
                let n = (self.tab as usize + if shift { TABS.len() - 1 } else { 1 }) % TABS.len();
                self.show(TABS[n].2);
            }
            VK_UP | VK_DOWN => self.step(if k == VK_DOWN { To::Down } else { To::Up }, shift),
            VK_DELETE if !self.asks && matches!(self.tab, Tab::Processes | Tab::Details) => {
                if let Some(c) = self.chosen {
                    self.end(c, false, Rect::default());
                }
            }
            _ if self.asks => {
                let took = self.search.key(k, ctrl, shift);
                self.look_for();
                return took;
            }
            _ => return false,
        }
        true
    }

    /// To another line of the list, and it is kept in sight. `shift`: the table's lines between are
    /// chosen too.
    fn step(&mut self, to: To, shift: bool) {
        let at_of = |found: Option<usize>, n: usize| match to {
            To::First => 0,
            To::Last => n.saturating_sub(1),
            To::Down => found.map_or(0, |a| (a + 1).min(n.saturating_sub(1))),
            To::Up => found.map_or(0, |a| a.saturating_sub(1)),
        };
        match self.tab {
            Tab::Services => {
                let found = self.found_services();
                let all = self.services.as_deref().unwrap_or_default();
                let at = found.iter().position(|&i| Some(&all[i].name) == self.service_chosen.as_ref());
                if let Some(&i) = found.get(at_of(at, found.len())) {
                    self.service_chosen = Some(all[i].name.clone());
                    (self.reveal, self.asks) = (true, false);
                }
            }
            Tab::Processes | Tab::Details => {
                let lines: Vec<(usize, (Key, bool))> = match self.tab {
                    Tab::Details => self.lines.iter().enumerate().map(|(n, &i)| (n, (self.all[i].key(), false))).collect(),
                    _ => self.rows.iter().enumerate().filter_map(|(n, r)| Some((n, self.stands_for(*r)?))).collect(),
                };
                let at = self.chosen.and_then(|c| lines.iter().position(|l| l.1 == c));
                let Some(&(n, what)) = lines.get(at_of(at, lines.len())) else { return };
                if self.tab == Tab::Details {
                    match self.chosen.filter(|_| shift) {
                        Some(was) => self.picked.extend([was.0, what.0]),
                        None => self.picked.clear(),
                    }
                }
                (self.chosen, self.asks) = (Some(what), false);
                let top: f32 = match self.tab {
                    Tab::Details => n as f32 * ROW,
                    _ => self.rows[..n].iter().map(|r| if matches!(r, Row::Head(..)) { HEAD } else { ROW }).sum(),
                };
                self.keep_in_sight(top, ROW);
            }
            _ => {}
        }
    }

    /// Right opens a group, Left closes it, or goes from one of its lines to it.
    fn folding(&mut self, open: bool) {
        let Some((key, whole)) = self.chosen else { return };
        if whole {
            if self.open.contains(&key) != open {
                self.fold_group(key);
            }
        } else if !open {
            let group = self.groups.iter().find(|g| g.members.len() > 1 && g.members.iter().any(|&i| self.all[i].key() == key));
            if let Some(root) = group.map(|g| g.root(&self.all).key()) {
                self.chosen = Some((root, true));
                self.fold_group(root);
            }
        }
    }

    /// Opens a group or folds it up. The lines below make room as fast as its own come out.
    fn fold_group(&mut self, key: Key) {
        if self.open.remove(&key) {
            self.closing.insert(key);
        } else {
            self.open.insert(key);
            self.closing.remove(&key);
        }
        // Only the fold moves: a glide would lag behind it and let lines lie over each other.
        self.glide = None;
        self.lay();
    }

    /// How far a group is open, 0 to 1.
    fn openness(&mut self, key: Key) -> f32 {
        let goal = if self.open.contains(&key) { 1.0 } else { 0.0 };
        self.ui.spring(id(("open", key)), 0, goal, 0.3, 1.0).clamp(0.0, 1.0)
    }

    /// Enter: a process's details, its Properties from there, a service's process.
    fn enter(&mut self) {
        let p = self.chosen.and_then(|c| self.all.iter().find(|p| p.key() == c.0));
        match (self.tab, p) {
            (Tab::Processes, Some(p)) => self.go_to(p.pid),
            (Tab::Details, Some(p)) if !p.known.path.is_empty() => self.act.push(Do::About(p.known.path.clone())),
            (Tab::Services, _) => {
                if let Some(pid) = self.services.iter().flatten().find(|s| Some(&s.name) == self.service_chosen.as_ref()).map(|s| s.pid).filter(|p| *p != 0) {
                    self.go_to(pid);
                }
            }
            _ => {}
        }
    }

    fn keep_in_sight(&mut self, top: f32, high: f32) {
        let s = &mut self.scroll[self.tab as usize];
        *s = s.clamp((top + high - self.room.h).min(top), top).max(0.0);
    }

    /// Scrolls to the chosen one, once it is there.
    fn seek_row(&mut self, chosen: &[bool], high: f32) {
        if self.reveal && let Some(n) = chosen.iter().position(|c| *c) {
            self.reveal = false;
            self.tall = self.tall.max(chosen.len() as f32 * high);
            self.keep_in_sight(n as f32 * high, high);
        }
    }

    fn stands_for(&self, r: Row) -> Option<(Key, bool)> {
        match r {
            Row::Head(..) => None,
            Row::Group(n) => Some((self.groups[n].root(&self.all).key(), self.groups[n].members.len() > 1)),
            Row::Child(i) => Some((self.all[i].key(), false)),
        }
    }

    /// Whether the pointer here drags the window.
    pub fn handle(&self, p: Point) -> bool {
        let w = self.ui.board.bounds().w;
        let buttons = if self.buttons > 0.0 { self.buttons } else { w - 156.0 };
        // The small window is dragged by all of it but its button.
        if self.mini {
            return !(p.x > w - 40.0 && p.y < 38.0);
        }
        let button = side::button(&self.ui, SIDE, 40.0);
        let on_it = p.x >= button.x && p.x < button.right() && p.y >= button.y && p.y < button.bottom();
        !on_it && self.alert.is_none() && p.y < NAV + 24.0 && p.x < buttons && !(p.x >= self.field.x && p.x < self.field.right() && p.y >= self.field.y) && !self.popup.covers(p)
    }

    // ---- drawing

    pub fn frame(&mut self, dt: f32) -> Result<(bool, Vec<Do>)> {
        self.ui.mirror(ui::say::from_the_right());
        // A press for the keyboard, made as the pointer would.
        let pointer = self.tap.take().map(|at| {
            let was = self.ui.pointer;
            (self.ui.pointer.at, self.ui.pointer.pressed, self.ui.pointer.released) = (Some(at), true, true);
            was
        });
        if pointer.is_none() && self.ui.pointer.pressed {
            self.ring = None;
        }
        self.stops.clear();
        self.ui.advance(dt);
        self.turned();
        self.step_menu();
        self.ui.begin();
        let b = self.ui.board.bounds();
        let ink = self.ui.ink;
        self.ui.paint.plate(b, 0.0, ink.page);
        if self.mini {
            (self.drawn, self.going) = (None, Vec::new());
            self.small(b);
            return Ok((self.ui.end()?, std::mem::take(&mut self.act)));
        }
        // A right click beside the open menu asks for another one there.
        let menu = self.popup.is_open() && !(self.ui.pointer.menu && self.ui.pointer.at.is_some_and(|p| !self.popup.covers(p)));
        let covered = self.alert.is_some() || menu || self.affinity.as_ref().is_some_and(|a| a.open) || self.running();
        self.ui.covered.set(covered.then_some(b));
        side::step(&self.ui);
        let left = side::beside(&self.ui, SIDE);
        let page = Rect::new(left, 0.0, b.w - left, b.h);
        match self.tab {
            Tab::Processes => self.processes(page),
            Tab::Details => self.details(page),
            Tab::Performance => self.performance(page),
            Tab::Services => self.services_page(page),
            Tab::Users => self.users_page(page),
            Tab::Startup => self.startup(page),
        }
        self.sidebar(Rect::new(0.0, 0.0, SIDE, b.h));
        let r = Rect::new(b.right() - 16.0 - 176.0, 18.0, 176.0, 44.0);
        let icons = [Icon::Dots, Icon::Min, if self.maximized { Icon::Restore } else { Icon::Max }, Icon::Close];
        match bar(&self.ui, "window", r, &icons) {
            Some(Icon::Dots) => self.open_menu(Of::Options, Rect::new(r.x + 4.0, r.y + 4.0, 36.0, 36.0)),
            Some(Icon::Min) => self.act.push(Do::Min),
            Some(Icon::Close) => self.act.push(Do::Close),
            Some(_) => self.act.push(Do::Max),
            None => {}
        }
        // What can be done on every page, and on this one.
        let paused = self.options.speed == PAUSED;
        let mut tools = vec![if paused { (Icon::Play, "Go on") } else { (Icon::Pause, "Pause") }];
        if self.tab == Tab::Performance {
            tools.push((Icon::Windowed, "Small view"));
        }
        let wide = 8.0 + 40.0 * tools.len() as f32;
        let at = Rect::new(r.x - 8.0 - wide, r.y, wide, r.h);
        let cell = |i: usize| Rect::new(at.x + 4.0 + 40.0 * i as f32, at.y + 4.0, 40.0, 36.0);
        self.stops.extend((0..tools.len()).map(cell));
        match ui::controls::bar_of(&self.ui, "tools", at, &tools) {
            Some(Icon::Windowed) => self.act.push(Do::Mini(true)),
            Some(_) => {
                if !paused {
                    self.speed = self.options.speed;
                }
                self.options.speed = if paused { self.speed } else { PAUSED };
                self.act.push(Do::Options(self.options));
            }
            None => {}
        }
        // With its name where there is room for it.
        let words = ui::say::say("Run new task");
        let named = 50.0 + self.ui.paint.width(&words, 14.5, Weight::Medium);
        let new = if b.w > ROOMY { named } else { 44.0 };
        let new = Rect::new(at.x - 8.0 - new, r.y, new, r.h);
        self.stops.push(new);
        if b.w > ROOMY {
            if ui::controls::glass(&self.ui, id("run-new"), new, "", 1.0) {
                self.act.push(Do::NewTask(new));
            }
            self.ui.paint.icon(point(new.x + 23.0, new.center().y), Icon::Add, 17.0, self.ui.ink.text, 0.0);
            self.ui.paint.text(Rect::new(new.x + 37.0, new.y, new.w - 40.0, new.h), &words, 14.5, Weight::Medium, Side::Left, self.ui.ink.text);
        } else if ui::controls::bar_of(&self.ui, "run-new", new, &[(Icon::Add, "Run new task")]).is_some() {
            self.act.push(Do::NewTask(new));
        }
        let mut left = new.x;
        match self.tab {
            Tab::Processes | Tab::Details => {
                let chosen = self.chosen.filter(|c| !self.of(*c).is_empty());
                let at = Rect::new(left - 108.0, 18.0, 100.0, 44.0);
                // It comes with something chosen and goes with it.
                let there = self.ui.spring(id("end-there"), 0, if chosen.is_some() { 1.0 } else { 0.0 }, 0.18, 1.0).clamp(0.0, 1.0);
                let mut ends = false;
                if there > 0.01 {
                    let ui = &self.ui;
                    // While it fades away, it takes no press and shows no hover.
                    let asleep = ui.asleep.get();
                    ui.asleep.set(asleep || chosen.is_none());
                    ends = ui::controls::glass(ui, id("end-task"), at, "End task", there);
                    ui.asleep.set(asleep);
                }
                if let Some(chosen) = chosen {
                    left = at.x;
                    self.stops.push(at);
                    if ends {
                        self.end(chosen, false, at);
                    }
                }
            }
            Tab::Services => left = self.service_buttons(left),
            _ => {}
        }
        self.stops.push(Rect::new(r.x + 4.0, r.y + 4.0, 36.0, 36.0));
        self.buttons = left - 8.0;
        self.search_bar(b, left);
        self.leaving();
        self.ui.covered.set(None);
        self.draw_affinity(b);
        self.draw_run(b);
        self.said(b);
        self.draw_menu();
        if let Some(alert) = &mut self.alert {
            let mut done = false;
            let picked = alert.draw(&self.ui, &mut done);
            if done {
                self.alert = None;
            }
            if let Some(yes) = picked {
                self.answered(yes);
            }
        }
        if let Some(r) = self.ring.and_then(|i| self.stops.get(i)) {
            self.ui.paint.ring(r.grown(3.0), (r.h / 2.0 + 3.0).min(22.0), 2.0, self.ui.ink.accent);
        }
        self.ui.show_hint();
        if let Some(was) = pointer {
            self.ui.pointer = was;
            self.ui.go_on(true);
        }
        Ok((self.ui.end()?, std::mem::take(&mut self.act)))
    }

    /// Another tab, or another measured thing: what was there is kept, to dissolve over what comes.
    fn turned(&mut self) {
        let now = (self.tab, if self.tab == Tab::Performance { self.item } else { Item::Cpu });
        let Some(was) = self.drawn.replace(now).filter(|d| *d != now && !self.ui.still && !self.mini) else { return };
        let b = self.ui.board.bounds();
        let (room, card) = (self.room, self.card);
        // The whole page, or only what stands beside the list, which glides, without the graph, which bends.
        let areas = if was.0 != now.0 {
            let left = side::beside(&self.ui, SIDE);
            vec![Rect::new(left, 0.0, b.w - left, b.h)]
        } else if (card.y - room.y - performance::HEAD).abs() < 0.5 {
            vec![Rect { h: performance::HEAD, ..room }, Rect { y: card.bottom(), h: room.bottom() - card.bottom(), ..room }]
        } else {
            vec![room]
        };
        self.going = areas.into_iter().filter_map(|a| self.ui.board.before(a).ok()).collect();
        self.ui.put(id("tasks-turn"), 0, 0.0);
    }

    fn leaving(&mut self) {
        if self.going.is_empty() {
            return;
        }
        let k = self.ui.spring(id("tasks-turn"), 0, 1.0, 0.22, 1.0);
        if k < 0.99 {
            // It is gone before what comes stands there: words never lie over other words.
            self.going.iter().for_each(|p| self.ui.board.again_at(p, (1.0 - 1.9 * k).clamp(0.0, 1.0)));
        } else {
            self.going.clear();
        }
    }

    /// The search, in the middle of the window's top, between the page's name and what stands `left` of
    /// the window's buttons.
    fn search_bar(&mut self, b: Rect, left: f32) {
        // What comes and goes there does not move it.
        let right = left.min(b.right() - if b.w > ROOMY { 508.0 } else { 400.0 });
        // Clear of the longest name of a page, and on every page the same.
        let from = side::beside(&self.ui, SIDE) + side::head(&self.ui) + 30.0 + self.ui.paint.width("Performance", NAME, Weight::Bold);
        let w = (right - 8.0 - from).clamp(84.0, 300.0);
        let at = Rect::new(((from + right - w) / 2.0).clamp(from, (right - 8.0 - w).max(from)), 20.0, w, 40.0);
        let ui = &self.ui;
        let field = Rect { x: ui.spring(id("find"), 8, at.x, 0.3, 1.0), w: ui.spring(id("find"), 9, at.w, 0.3, 1.0), ..at };
        self.field = field;
        self.stops.push(field);
        let looks = !self.search.words().is_empty();
        // What it says while it is open is never cut off.
        let none = if field.w - 110.0 > ui.paint.width("Name or PID", 15.0, Weight::Regular) { "Name or PID" } else { "Search" };
        let find = ui::controls::finder(ui, id("find"), field, looks || self.asks, true);
        let field = find.field;
        self.search.seek(ui, id("find"), &find, 15.0, self.asks, none);
        if !looks && ui.pointer.pressed {
            self.asks = ui.over(field);
        }
        if find.stop {
            self.search.say("");
            self.asks = false;
            self.look_for();
        }
    }

    fn sidebar(&mut self, r: Rect) {
        let ui = &self.ui;
        let stops = &mut self.stops;
        let (mut go, mut settings) = (None, false);
        side::draw(ui, r.w, 40.0, "Tasks", || {
            let top = NAV + 30.0;
            let now = TABS.iter().position(|t| t.2 == self.tab).unwrap_or(0);
            let spot = |i: usize| Rect::new(r.x + 14.0, top + ITEM * i as f32, r.w - 28.0, ITEM);
            let at = ui.length(id("side-pick"), 0, spot(now).y, 0.34, 0.82);
            side::chosen(ui, apart(Rect { y: at, ..spot(now) }), 1.0);
            let plate = side::plate(ui, 0.0);
            for (i, (icon, name, tab)) in TABS.iter().enumerate() {
                let a = spot(i);
                stops.push(a);
                let t = ui.touch(id(("side", i)), a);
                if t.hover && i != now {
                    plate.on(apart(a));
                }
                ui.paint.icon(point(a.x + 23.0, a.center().y), *icon, 19.0 - t.flex(), side::ink(ui, id(("side", i)), i == now), t.t);
                ui.paint.text(Rect::new(a.x + 45.0, a.y, a.w - 49.0, a.h), name, 14.5, if i == now { Weight::Bold } else { Weight::Medium }, Side::Left, ui.ink.text);
                if t.clicked {
                    go = Some(*tab);
                }
            }
            // At the foot, from every page.
            let foot = Rect::new(r.x + 14.0, r.bottom() - ITEM - side::GAP - 8.0, r.w - 28.0, ITEM);
            stops.push(foot);
            let t = ui.touch(id("side-settings"), foot);
            if t.hover {
                plate.on(apart(foot));
            }
            ui.paint.icon(point(foot.x + 23.0, foot.center().y), Icon::Gear, 19.0 - t.flex(), ui.ink.second, t.t);
            ui.paint.text(Rect::new(foot.x + 45.0, foot.y, foot.w - 49.0, foot.h), "Settings", 14.5, Weight::Medium, Side::Left, ui.ink.text);
            settings = t.clicked;
        });
        self.act.extend(settings.then_some(Do::Settings));
        if let Some(tab) = go.filter(|t| *t != self.tab) {
            self.show(tab);
        }
    }

    /// The name of the page, beside the button of the sidebar while that is put away.
    fn title_at(&self, r: Rect) -> Rect {
        Rect::new(r.x + 20.0 + side::head(&self.ui), NAV - 22.0, 200.0, 36.0)
    }

    /// What is scrolled in `r` dissolves at its ends.
    fn edges(&self, r: Rect, off: f32) {
        edge::above(&self.ui, Rect { h: 34.0, ..r }, 0.0, off);
        edge::below(&self.ui, Rect::new(r.x, r.bottom() - 56.0, r.w, 56.0), 0.0, self.tall - r.h - off);
    }

    /// Keeps the wheel within the page; gives how far it is scrolled.
    fn scrolled(&mut self, room: f32) -> f32 {
        let s = &mut self.scroll[self.tab as usize];
        *s = s.clamp(0.0, (self.tall - room).max(0.0));
        let goal = *s;
        self.ui.length(id(("scroll", self.tab as u8)), 0, goal, 0.2, 1.0)
    }

    fn picture(&mut self, image: Option<&Arc<Image>>, tile: procs::Tile, r: Rect, seen: f32) {
        let r = Rect::new(r.x.round(), r.y.round(), r.w.round(), r.h.round());
        let Some(image) = image else {
            tile_icon(&self.ui, tile, r, seen);
            return;
        };
        let key = Arc::as_ptr(image) as usize;
        if self.images.len() > 300 {
            self.images.clear();
            self.icon_fade.clear();
        }
        if !self.images.contains_key(&key)
            && let Ok(b) = self.ui.paint.picture(image.width, image.height, &image.to_premultiplied_bgra())
        {
            self.images.insert(key, b);
            self.icon_fade.insert(key, 0.0);
        }
        let fade = match self.icon_fade.get_mut(&key) {
            Some(f) => {
                *f = (*f + self.ui.dt() / 0.18).min(1.0);
                *f
            }
            None => 1.0,
        };
        if fade < 1.0 {
            self.ui.go_on(true);
        }
        if let Some(b) = self.images.get(&key) {
            self.ui.paint.image(r, b, seen * fade);
        }
    }

    fn processes(&mut self, r: Rect) {
        let list = Rect::new(r.x + 12.0, TOP, r.w - 24.0, r.h - TOP - 8.0);
        self.room = list;
        let off = self.scrolled(list.h);
        let keys: Vec<(usize, Key)> = self.groups.iter().enumerate().filter(|g| g.1.members.len() > 1).map(|(n, g)| (n, g.root(&self.all).key())).collect();
        let mut open = vec![0.0; self.groups.len()];
        for (n, key) in &keys {
            open[*n] = self.openness(*key);
        }
        let (rows, mut edge_over) = (std::mem::take(&mut self.rows), self.psizing.is_some());
        let (places, high) = stack(&rows, &open);
        // Compute animated column widths & positions (right-to-left from right edge; order[0] leftmost).
        let order = pcols::normalized_order(&self.proc_layout.order);
        let mut pcols_drawn: Vec<(ProcCol, f32, f32)> = Vec::new();
        let mut cursor = list.right() - 12.0;
        let mut col_k: [f32; pcols::COUNT] = [0.0; pcols::COUNT];
        for &col in order.iter().rev() {
            let on = pcols::has(self.proc_layout.mask, col);
            let k = self.ui.spring(id(("pcol-k", col as u8)), 0, if on { 1.0 } else { 0.0 }, 0.24, 1.0).clamp(0.0, 1.0);
            col_k[col as usize] = k;
            if k <= 0.004 {
                continue;
            }
            let w = col.width(&self.proc_layout.widths) * k;
            cursor -= w;
            pcols_drawn.push((col, cursor, w));
        }
        let gliding = self.glide.is_some_and(|t| t.elapsed().as_secs_f32() <= 0.7);
        let (mut fold, mut stood) = (None, HashMap::new());
        // Those that move are drawn last, over the others.
        let mut moving = Vec::new();
        for (row, place) in rows.iter().zip(&places) {
            let spot = place.top;
            let key = match self.stands_for(*row) {
                Some(what) => id(("glide", what.0, matches!(row, Row::Child(_)))),
                None => id(("glide", matches!(row, Row::Head(true, _)))),
            };
            // A sort cross-fades rows that changed place so none ever slices through another.
            let far = self.stood.get(&key).is_some_and(|was| (was - spot).abs() > 1.0);
            if !gliding || far {
                self.ui.put(key, 0, spot);
                if gliding && far {
                    self.ui.put(key, 1, 0.15);
                }
            }
            stood.insert(key, spot);
            let top = self.ui.length(key, 0, spot, 0.3, 1.0);
            let seen = self.ui.spring(key, 1, 1.0, 0.16, 1.0).clamp(0.0, 1.0);
            let shift = list.y - off + top - spot;
            let at = Rect::new(list.x, list.y - off + top, list.w, place.high);
            let from = (place.from + shift).max(list.y);
            let clip = Rect::new(list.x, from, list.w, ((place.to + shift).min(list.bottom()) - from).max(0.0));
            if clip.h <= 0.0 || at.y >= clip.bottom() || at.bottom() <= clip.y {
                continue;
            }
            if (top - spot).abs() > 0.5 {
                moving.push((*row, at, clip, seen));
            } else {
                fold = fold.or(self.row(*row, at, clip, seen, open.as_slice(), false, &pcols_drawn, &col_k));
            }
        }
        for (row, at, clip, seen) in moving {
            fold = fold.or(self.row(row, at, clip, seen, open.as_slice(), true, &pcols_drawn, &col_k));
        }
        self.stood = stood;
        self.rows = rows;
        self.tall = high + 8.0;
        // Lines that are all the way back under their group are let go.
        let shut = keys.iter().filter(|(n, k)| open[*n] < 0.002 && self.closing.contains(k)).map(|k| k.1).collect::<Vec<_>>();
        if !shut.is_empty() {
            self.closing.retain(|k| !shut.contains(k));
            self.lay();
        }
        if self.all.is_empty() {
            placeholders(&self.ui, list, ROW, 10, false);
        } else if self.rows.is_empty() {
            self.ui.paint.text(Rect::new(list.x, list.y + 40.0, list.w, 24.0), "Nothing found", 17.0, Weight::Bold, Side::Middle, self.ui.ink.text);
        }
        // The headings cover the rows that left under them.
        self.ui.paint.plate(Rect::new(r.x, 0.0, r.w, TOP), 0.0, self.ui.ink.page);
        self.edges(list, off);
        let head_band = Rect::new(list.x, TOP - 48.0, list.w, 48.0);
        let mut open_cols = None;
        if self.ui.over(head_band) && self.ui.pointer.menu {
            open_cols = self.ui.pointer.at;
        }
        // The headings, each with what all of it comes to.
        // `sum` on an empty f32 iterator starts from -0.0, which formats as "-0%".
        let total: f32 = self.all.iter().map(|p| p.cpu).fold(0.0, |a, b| a + b);
        let busiest = self.perf.disks.iter().map(|d| d.line.last()).fold(0.0, f32::max);
        let card = self.perf.cards.iter().map(|c| c.busy).reduce(f32::max);
        let mut sort = None;
        // Edges first so resizing takes precedence over heading clicks/drags.
        for &(col, x, w) in &pcols_drawn {
            let k = col_k[col as usize];
            if k < 0.85 {
                continue;
            }
            let edge = Rect::new(x - 5.0, TOP - 46.0, 10.0, 44.0);
            let t = self.ui.touch(id(("pedge", col as u8)), edge);
            edge_over |= t.hover;
            if t.hover || t.held {
                self.ui.paint.plate(Rect::new(edge.x + 4.0, edge.y + 10.0, 2.0, 24.0), 1.0, self.ui.ink.second);
            }
            if let Some(at) = self.ui.pointer.at
                && t.held
                && self.psizing.is_none_or(|s| s.0 != col)
            {
                self.psizing = Some((col, at.x, w));
            }
        }
        if let Some((col, from, was)) = self.psizing {
            if let Some(at) = self.ui.pointer.at
                && (at.x - from).abs() >= 2.0
            {
                if self.proc_layout.widths.len() < pcols::COUNT {
                    self.proc_layout.widths.resize(pcols::COUNT, 0);
                }
                let nw = (was + (from - at.x)).clamp(col.min_width(), 600.0) as u16;
                self.proc_layout.widths[col as usize] = nw;
                self.ui.go_on(true);
            }
            if self.ui.pointer.released || !self.ui.pointer.down {
                self.psizing = None;
                self.act.push(Do::ProcLayout(self.proc_layout.clone()));
            }
        }
        self.edge = edge_over;
        for &(col, x, w) in &pcols_drawn {
            let k = col_k[col as usize];
            let h = Rect::new(x, TOP - 46.0, w, 44.0);
            let t = self.ui.touch(id(("phead", col as u8)), h);
            let all = match col {
                ProcCol::Cpu => Some(format!("{:.0}%", total.min(100.0))),
                ProcCol::Memory => Some(format!("{:.0}%", self.perf.memory.last())),
                ProcCol::Gpu => Some(card.map_or_else(|| "\u{2013}".into(), |c| format!("{c:.0}%"))),
                ProcCol::Disk => Some(format!("{busiest:.0}%")),
                _ => None,
            };
            // Nothing to add up before the first reading: no zeros.
            self.pheading(h, col, all.as_deref().filter(|_| !self.all.is_empty()), t.wash, k);
            if t.hover && self.ui.pointer.menu {
                open_cols = self.ui.pointer.at;
            }
            if t.held
                && self.psizing.is_none()
                && self.pdragging.is_none()
                && let Some(at) = self.ui.pointer.at
            {
                self.pdragging = Some((col, at.x));
            }
            if t.clicked && let Some(by) = col.sort_by() {
                let dragged = self.pdragging.is_some_and(|d| self.ui.pointer.at.is_some_and(|a| (a.x - d.1).abs() > 6.0));
                if !dragged {
                    sort = Some(by);
                }
            }
        }
        if let Some((drag_col, start_x)) = self.pdragging {
            if let Some(at) = self.ui.pointer.at
                && (at.x - start_x).abs() > 14.0
            {
                let mut cur_order = pcols::normalized_order(&self.proc_layout.order);
                if let Some(&(over_col, _, _)) = pcols_drawn.iter().find(|&&(_, x, w)| at.x >= x && at.x < x + w)
                    && over_col != drag_col
                    && let (Some(a), Some(b)) = (cur_order.iter().position(|c| *c == drag_col), cur_order.iter().position(|c| *c == over_col))
                {
                    cur_order.swap(a, b);
                    self.proc_layout.order = cur_order.into_iter().map(|c| c as u8).collect();
                    self.pdragging = Some((drag_col, at.x));
                    self.ui.go_on(true);
                }
            }
            if self.ui.pointer.released || !self.ui.pointer.down {
                self.pdragging = None;
                self.act.push(Do::ProcLayout(self.proc_layout.clone()));
            }
        }
        let name_h = Rect::new(list.x + 8.0, TOP - 46.0, (cursor - list.x - 16.0).max(80.0), 44.0);
        let t = self.ui.touch(id(("heading", "Name")), name_h);
        self.heading(name_h, "Name", None, By::Name, Side::Left, t.wash);
        if t.clicked {
            sort = Some(By::Name);
        }
        if t.hover && self.ui.pointer.menu {
            open_cols = self.ui.pointer.at;
        }
        self.ui.paint.hairline(list.x + 8.0, list.right() - 8.0, TOP - 1.0, self.ui.ink.line);
        self.ui.paint.text(self.title_at(r), "Processes", NAME, Weight::Bold, Side::Left, self.ui.ink.text);
        if let Some(at) = open_cols {
            self.ask_menu(Of::ProcColumns, at);
        }
        if let Some(key) = fold {
            self.fold_group(key);
        }
        if let Some(by) = sort {
            self.sort_by(by);
        }
    }

    fn pheading(&self, h: Rect, col: ProcCol, all: Option<&str>, wash: f32, seen: f32) {
        let ui = &self.ui;
        let on = col.sort_by().is_some_and(|b| self.by == b);
        let side = col.side();
        let metric = col.metric().map(|m| metric_color(m, ui.dark()));
        let figure_ink = faded(metric.unwrap_or(if on { ui.ink.text } else { ui.ink.second }), seen);
        let label_ink = faded(if on { ui.ink.text } else { ui.ink.second }, seen);
        ui.paint.plate(h.grown(-1.0), 12.0, faded(ui.ink.hover, wash * seen));
        if h.w < 16.0 {
            return;
        }
        ui.paint.cut(h);
        if let Some(all) = all {
            ui.paint.text(Rect::new(h.x + 4.0, h.y + 3.0, (h.w - 12.0).max(0.0), 22.0), all, 17.0, Weight::Bold, side, figure_ink);
        }
        let low = Rect::new(h.x + 4.0, h.y + 24.0, (h.w - 12.0).max(0.0), 18.0);
        ui.paint.text(low, col.name(), 12.5, Weight::Bold, side, label_ink);
        if on {
            let w = ui.paint.width(col.name(), 12.5, Weight::Bold);
            let x = if matches!(side, Side::Right) { low.right() - w - 10.0 } else { low.x + w + 10.0 };
            let c = point(x, low.center().y);
            // Up means the other way round.
            let way = if self.down { 2.2 } else { -2.2 };
            ui.paint.stroke(&[point(c.x - 3.5, c.y - way), point(c.x, c.y + way), point(c.x + 3.5, c.y - way)], 1.5, faded(metric.unwrap_or(ui.ink.accent), seen));
        }
        ui.paint.whole();
    }

    fn heading(&self, h: Rect, name: &str, all: Option<&str>, by: By, side: Side, wash: f32) {
        let ui = &self.ui;
        let on = self.by == by;
        let metric = metric_of_by(by).map(|m| metric_color(m, ui.dark()));
        let figure_ink = metric.unwrap_or(if on { ui.ink.text } else { ui.ink.second });
        let label_ink = if on { ui.ink.text } else { ui.ink.second };
        ui.paint.plate(h.grown(-1.0), 12.0, faded(ui.ink.hover, wash));
        if let Some(all) = all {
            ui.paint.text(Rect::new(h.x, h.y + 3.0, h.w - 8.0, 22.0), all, 17.0, Weight::Bold, side, figure_ink);
        }
        let low = Rect::new(h.x, h.y + 24.0, h.w - 8.0, 18.0);
        ui.paint.text(low, name, 12.5, Weight::Bold, side, label_ink);
        if on {
            let w = ui.paint.width(name, 12.5, Weight::Bold);
            let x = if matches!(side, Side::Right) { low.right() - w - 10.0 } else { low.x + w + 10.0 };
            let c = point(x, low.center().y);
            // Up means the other way round.
            let way = if self.down { 2.2 } else { -2.2 };
            ui.paint.stroke(&[point(c.x - 3.5, c.y - way), point(c.x, c.y + way), point(c.x + 3.5, c.y - way)], 1.5, metric.unwrap_or(ui.ink.accent));
        }
    }

    /// Draws one line. Gives the group to fold or unfold.
    fn row(&mut self, row: Row, at: Rect, clip: Rect, seen: f32, open: &[f32], moving: bool, cols: &[(ProcCol, f32, f32)], col_k: &[f32; pcols::COUNT]) -> Option<Key> {
        let what = self.stands_for(row);
        let mut turn = 0.0;
        let (p, cpu, mem, io, gpu, more, child) = match row {
            Row::Head(app, n) => {
                let words = format!("{} ({n})", if app { "Apps" } else { "Background" });
                let r = Rect::new(at.x + 12.0, at.y + 8.0, at.w - 24.0, at.h - 8.0);
                self.ui.paint.cut(clip);
                if moving {
                    self.ui.paint.plate(at, 0.0, faded(self.ui.ink.page, seen));
                }
                self.ui.paint.text(r, &words, 13.0, Weight::Bold, Side::Left, faded(self.ui.ink.second, seen));
                self.ui.paint.whole();
                return None;
            }
            Row::Group(n) => {
                turn = open.get(n).copied().unwrap_or(0.0);
                let g = &self.groups[n];
                (g.root(&self.all).clone(), g.cpu, g.mem, g.io, g.gpu, g.members.len(), false)
            }
            Row::Child(i) => {
                let p = self.all[i].clone();
                let (c, m, d, gpu) = (p.cpu, p.mem, p.io, p.gpu);
                (p, c, m, d, gpu, 1, true)
            }
        };
        let what = what?;
        // Only the part that has come out can be pressed.
        let out = Rect::new(at.x, at.y.max(clip.y), at.w, (at.bottom().min(clip.bottom()) - at.y.max(clip.y)).max(0.0));
        let key = id(("proc", p.pid, child));
        // The chevron has its own press.
        let chevron = Rect::new(at.x, out.y, 30.0, out.h);
        let fold = (more > 1).then(|| self.ui.touch(key.with("fold"), chevron));
        let t = self.ui.touch(key, out);
        let chosen = self.chosen == Some(what);
        if t.hover && (self.ui.pointer.pressed || self.ui.pointer.menu) {
            (self.chosen, self.asks) = (Some(what), false);
        }
        if t.hover
            && self.ui.pointer.menu
            && let Some(at) = self.ui.pointer.at
        {
            self.ask_menu(Of::Proc(what.0), at);
        }
        let indent = if child { 22.0 } else { 0.0 };
        let name = if child && p.known.name() == p.known.exe.trim_end_matches(".exe") { p.known.exe.clone() } else { procs::group_name(&p, more).to_string() };
        let name = match (child, more) {
            (true, _) => format!("{name}  \u{00b7}  {}", p.pid),
            (_, 1) => name,
            _ => format!("{name} ({more})"),
        };
        // Its own lines come out from under a group, fading in.
        let seen = if child { seen * ((at.bottom().min(clip.bottom()) - at.y) / at.h).clamp(0.0, 1.0) } else { seen };
        let icon = p.known.icon().cloned();
        let hung = p.hung || !child && more > 1 && self.of(what).iter().any(|&i| self.all[i].hung);
        let saves = p.known.saves.load(std::sync::atomic::Ordering::Relaxed);
        let suspended = p.suspended;
        let mut ink = self.ui.ink;
        (ink.text, ink.second, ink.third, ink.warn) = (faded(ink.text, seen), faded(ink.second, seen), faded(ink.third, seen), faded(ink.warn, seen));
        let columns = |page: &mut Self| {
            let ui = &page.ui;
            ui.paint.cut(clip);
            if moving {
                // Rows that pass each other must not be read through one another.
                ui.paint.plate(at, 0.0, faded(ink.page, seen));
            }
            ui.paint.plate(apart(at), 12.0, faded(if chosen { ink.pick } else { faded(ink.hover, t.wash) }, seen));
            if let Some(f) = &fold {
                chevron_at(ui, point(at.x + 16.0, at.center().y), turn, if f.hover { ink.accent } else { ink.third });
            }
            let mut right = at.right() - 12.0;
            for &(col, cx, cw) in cols {
                let k = col_k[col as usize];
                right = right.min(cx);
                if cw < 12.0 {
                    continue;
                }
                let cell = Rect::new(cx + 4.0, at.y, (cw - 12.0).max(0.0), at.h);
                let (words, heat) = col.cell(&p, cpu, mem, io, gpu, more);
                if heat > 0.0
                    && let Some(m) = col.metric()
                {
                    let base = metric_color(m, ui.dark());
                    let a = if ui.dark() { 0.14 + 0.18 * heat.min(1.0) } else { 0.10 + 0.15 * heat.min(1.0) };
                    let heat_box = Rect::new(cx + 4.0, at.y + 4.0, (cw - 6.0).max(0.0), at.h - 8.0);
                    ui.paint.plate(heat_box, 8.0, faded(base, a * seen * k));
                }
                let quiet = words.starts_with("0%") || words.starts_with("0 KB") || words == "0 MB" || words == "\u{2013}";
                let c_ink = faded(if col == ProcCol::Status && hung { ink.warn } else if quiet || suspended { ink.third } else { ink.text }, k);
                ui.paint.cut(Rect::new(cx.max(clip.x), clip.y, (cw).min(clip.right() - cx.max(clip.x)).max(0.0), clip.h));
                ui.paint.text(cell, &words, 13.0, Weight::Regular, col.side(), c_ink);
                ui.paint.whole();
            }
            let x = at.x + 32.0 + indent;
            page.picture(icon.as_ref(), procs::tile_for(&p.known.exe, &p.known.path), Rect::new(x, at.center().y - 10.0, 20.0, 20.0), seen);
            let mut room = right - x - 38.0;
            let mut named = if suspended { ink.third } else { ink.text };
            // Words about it stand only where the name keeps room beside them.
            let beside = |w: f32| room - w - 8.0 >= 90.0;
            if hung {
                let words = "Not responding";
                let w = page.ui.paint.width(words, 12.5, Weight::Bold) + 4.0;
                if beside(w) {
                    page.ui.paint.text(Rect::new(right - w - 4.0, at.y, w, at.h), words, 12.5, Weight::Bold, Side::Right, ink.warn);
                    room -= w + 8.0;
                } else {
                    named = ink.warn;
                }
            } else if saves {
                let leaf_c = faded(metric_color(Metric::Disk, page.ui.dark()), seen);
                page.ui.paint.icon(point(right - 14.0, at.center().y), Icon::Leaf, 14.0, leaf_c, 0.0);
                room -= 22.0;
            } else if suspended {
                let words = "Suspended";
                let w = page.ui.paint.width(words, 12.0, Weight::Regular) + 4.0;
                if beside(w) {
                    page.ui.paint.text(Rect::new(right - w - 4.0, at.y, w, at.h), words, 12.0, Weight::Regular, Side::Right, ink.third);
                    room -= w + 8.0;
                }
            }
            page.ui.paint.text(Rect::new(x + 30.0, at.y, room, at.h), &name, 14.0, Weight::Regular, Side::Left, named);
            page.ui.paint.whole();
        };
        columns(self);
        (fold.is_some_and(|f| f.clicked) || t.clicked && more > 1 && self.double(what.0)).then_some(what.0)
    }

    /// Two clicks on one row in a short time.
    fn double(&mut self, key: Key) -> bool {
        let twice = self.clicked.is_some_and(|c| c.0 == key && c.1.elapsed().as_secs_f32() < 0.5);
        self.clicked = (!twice).then(|| (key, Instant::now()));
        twice
    }

    fn startup(&mut self, r: Rect) {
        let page = Rect::new(r.x + 20.0, NAV + 36.0, r.w - 40.0, r.h - NAV - 36.0);
        self.room = page;
        let off = self.scrolled(page.h);
        let words = self.search.words().to_lowercase();
        let entries = self.entries.take();
        let mut y = page.y - off;
        let mut flip = None;
        let prev_covered = self.ui.covered.get();
        if prev_covered.is_none() {
            self.ui.covered.set(Some(Rect::new(r.x, 0.0, r.w, NAV + 32.0)));
        }
        if let Some(all) = &entries {
            let shown: Vec<&startup::Entry> = all.iter().filter(|e| e.name.to_lowercase().contains(words.trim())).collect();
            if !shown.is_empty() {
                ui::controls::tile(&self.ui, Rect::new(page.x, y, page.w, ENTRY * shown.len() as f32), 22.0, self.ui.ink.card, 1.0);
            }
            for (i, e) in shown.iter().enumerate() {
                let at = Rect::new(page.x, y, page.w, ENTRY);
                y += ENTRY;
                if at.bottom() < page.y || at.y > page.bottom() {
                    continue;
                }
                if i > 0 {
                    self.ui.paint.hairline(at.x + 62.0, at.right() - 18.0, at.y, self.ui.ink.line);
                }
                self.picture(e.icon.as_ref(), procs::tile_for(&e.value, &e.name), Rect::new(at.x + 18.0, at.center().y - 14.0, 28.0, 28.0), 1.0);
                let ui = &self.ui;
                let w = at.w - 62.0 - 96.0;
                ui.paint.text(Rect::new(at.x + 62.0, at.y + 8.0, w, 22.0), &e.name, 15.0, Weight::Regular, Side::Left, ui.ink.text);
                let dot_c = if e.on { metric_color(Metric::Disk, ui.dark()) } else { ui.ink.third };
                ui.paint.disc(point(at.x + 66.0, at.y + 39.0), 3.0, dot_c);
                let whose = if e.free { format!("{}  \u{00b7}  {}", if e.on { "On" } else { "Off" }, e.from.words()) } else { format!("{}  \u{00b7}  {}  \u{00b7}  needs administrator rights", if e.on { "On" } else { "Off" }, e.from.words()) };
                let sub_c = if e.free { ui.ink.second } else { metric_color(Metric::Network, ui.dark()) };
                ui.paint.text(Rect::new(at.x + 74.0, at.y + 30.0, w - 12.0, 18.0), &whose, 12.0, Weight::Regular, Side::Left, sub_c);
                let middle = point(at.right() - 50.0, at.center().y);
                let spot = Rect::around(middle, 70.0, ENTRY);
                let key = id(("startup", i, &e.value));
                self.stops.push(Rect::around(middle, 63.0, 28.0));
                if switch(ui, key, middle, e.on, spot) {
                    flip = Some(((*e).clone(), !e.on));
                }
            }
            if shown.is_empty() {
                let words = if all.is_empty() { "Nothing starts at sign-in" } else { "Nothing found" };
                self.ui.paint.text(Rect::new(page.x, page.y + 30.0, page.w, 24.0), words, 17.0, Weight::Bold, Side::Middle, self.ui.ink.text);
            }
        } else {
            placeholders(&self.ui, page, ENTRY, 5, true);
        }
        self.ui.covered.set(prev_covered);
        self.tall = y + off - page.y + 12.0;
        self.entries = entries;
        let ui = &self.ui;
        ui.paint.plate(Rect::new(r.x, 0.0, r.w, page.y), 0.0, ui.ink.page);
        self.edges(page, off);
        ui.paint.text(self.title_at(r), "Startup", NAME, Weight::Bold, Side::Left, ui.ink.text);
        if let Some((e, on)) = flip {
            let what = Admin::Startup(e.from, on, e.value.clone());
            if !e.free {
                return self.needs(what);
            }
            // Moved at once; the next reading says how it is.
            if let Some(x) = self.entries.iter_mut().flatten().find(|x| x.value == e.value && x.from == e.from) {
                x.on = on;
            }
            self.act.push(Do::Act(what));
        }
    }

    /// For the pictures: opens or folds the group of this program, or asks to end it.
    pub fn fold(&mut self, exe: &str) {
        if let Some(key) = self.all.iter().find(|p| p.known.exe == exe).map(Proc::key) {
            self.fold_group(key);
        }
    }

    pub fn show_affinity(&mut self, name: &str, all: u64, chosen: u64) {
        self.affinity = Some(Affinity { key: (0, 0), name: name.into(), all, chosen, from: Rect::default(), open: true });
        self.ui.put(id("affinity"), 0, 0.0);
    }

    pub fn choose_service(&mut self, name: &str) {
        self.service_chosen = Some(name.into());
    }

    pub fn unfold_user(&mut self, id: u32) {
        self.users_open.insert(id);
    }

    pub fn ask_about(&mut self, exe: &str) {
        if let Some(p) = self.all.iter().find(|p| p.known.exe == exe || p.known.face.get().is_some_and(|f| f.0 == exe)).cloned() {
            self.chosen = Some((p.key(), false));
            self.end((p.key(), false), false, Rect::default());
        }
    }
}


/// Meniscus' own coloured gradient tile for a process without an embedded icon.
pub(super) fn tile_icon(ui: &Ui, tile: procs::Tile, r: Rect, seen: f32) {
    use procs::Tile;
    use ui::ink::rgb;
    let (top, bottom, glyph) = match tile {
        Tile::System => (rgb(112, 128, 152), rgb(78, 92, 114), Icon::Gear),
        Tile::Security => (rgb(52, 202, 134), rgb(26, 150, 96), Icon::Shield),
        Tile::Sound => (rgb(255, 112, 138), rgb(228, 62, 96), Icon::Sound),
        Tile::Network => (rgb(58, 172, 255), rgb(18, 120, 228), Icon::Globe),
        Tile::Fonts => (rgb(255, 178, 64), rgb(232, 128, 22), Icon::Letters),
        Tile::Display => (rgb(168, 118, 255), rgb(118, 68, 224), Icon::Screen),
        Tile::Console => (rgb(88, 92, 102), rgb(52, 56, 64), Icon::Windowed),
        Tile::Driver => (rgb(46, 204, 212), rgb(18, 148, 168), Icon::Chip),
        Tile::App => (rgb(104, 142, 255), rgb(68, 98, 222), Icon::Windowed),
    };
    ui.paint.gradient_plate(r, r.w * 0.25, faded(top, seen), faded(bottom, seen));
    ui.paint.icon(r.center(), glyph, r.w * 0.62, faded(ui::ink::WHITE, seen), 0.0);
}

/// Soft skeleton rows drawn while a list has not arrived yet: never a word like "Reading…".
pub(super) fn placeholders(ui: &Ui, area: Rect, row_h: f32, count: usize, card: bool) {
    let shown = count.min((area.h / row_h).floor().max(0.0) as usize);
    if shown == 0 {
        return;
    }
    if card {
        ui::controls::tile(ui, Rect::new(area.x, area.y, area.w, row_h * shown as f32), 22.0, ui.ink.card, 1.0);
    }
    let widths = [0.36, 0.28, 0.42, 0.24, 0.34, 0.30, 0.40, 0.26, 0.38, 0.32];
    for i in 0..shown {
        let y = area.y + i as f32 * row_h;
        if card && i > 0 {
            ui.paint.hairline(area.x + 62.0, area.right() - 18.0, y, ui.ink.line);
        }
        let mid = y + row_h / 2.0;
        let icon = if card { 28.0 } else { 20.0 };
        let x = area.x + if card { 18.0 } else { 32.0 };
        ui.paint.plate(Rect::new(x, mid - icon / 2.0, icon, icon), icon * 0.28, ui.ink.fill);
        let nw = (area.w * widths[i % widths.len()]).min(260.0);
        ui.paint.plate(Rect::new(x + icon + 14.0, mid - 6.0, nw, 12.0), 6.0, ui.ink.fill);
        let rw = 44.0 + (i % 3) as f32 * 10.0;
        ui.paint.plate(Rect::new(area.right() - 18.0 - rw, mid - 5.5, rw, 11.0), 5.5, ui.ink.fill);
    }
}

/// An arrow that points right when shut and down when open.
fn chevron_at(ui: &Ui, at: Point, open: f32, ink: ui::ink::Rgba) {
    let (sin, cos) = (open * std::f32::consts::FRAC_PI_2).sin_cos();
    let turned = |(x, y): (f32, f32)| point(at.x + x * cos - y * sin, at.y + x * sin + y * cos);
    ui.paint.stroke(&[(-1.8, -3.6), (1.8, 0.0), (-1.8, 3.6)].map(turned), 1.5, ink);
}

/// Where a line of the list stands, and between which heights it may be seen.
#[derive(Clone, Copy, Debug)]
struct Place {
    top: f32,
    high: f32,
    from: f32,
    to: f32,
}

/// The places of the lines. A group's own lines stand under it at full height, seen only as far as
/// the group is `open`, and what follows begins there: so no line ever lies over another. Gives the
/// height of it all.
fn stack(rows: &[Row], open: &[f32]) -> (Vec<Place>, f32) {
    let mut places = Vec::with_capacity(rows.len());
    let (mut y, mut i) = (0.0, 0);
    while i < rows.len() {
        let high = if matches!(rows[i], Row::Head(..)) { HEAD } else { ROW };
        places.push(Place { top: y, high, from: y, to: y + high });
        y += high;
        if let Row::Group(n) = rows[i] {
            let own = rows[i + 1..].iter().take_while(|r| matches!(r, Row::Child(_))).count();
            let out = own as f32 * ROW * open.get(n).copied().unwrap_or(0.0).clamp(0.0, 1.0);
            places.extend((0..own).map(|k| Place { top: y + k as f32 * ROW, high: ROW, from: y, to: y + out }));
            (y, i) = (y + out, i + own);
        }
        i += 1;
    }
    (places, y)
}

#[cfg(test)]
mod stacking {
    use super::*;

    #[test]
    fn processes_sort_cycles_largest_smallest_default() {
        let Ok(dev) = Device::new() else { return };
        let mut page = Page::new(&dev, (960, 700), 1.0, true).unwrap();
        assert_eq!((page.by, page.down), (By::Cpu, true));
        page.sort_by(By::Memory);
        assert_eq!((page.by, page.down), (By::Memory, true));
        page.sort_by(By::Memory);
        assert_eq!((page.by, page.down), (By::Memory, false));
        page.sort_by(By::Memory);
        assert_eq!((page.by, page.down), (By::Cpu, true));
    }

    #[test]
    fn metric_colors_meet_wcag_aa_contrast() {
        let lum = |c: ui::ink::Rgba| {
            let lin = |v: f32| if v <= 0.03928 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) };
            0.2126 * lin(c[0]) + 0.7152 * lin(c[1]) + 0.0722 * lin(c[2])
        };
        let contrast = |a: ui::ink::Rgba, b: ui::ink::Rgba| {
            let (l1, l2) = (lum(a), lum(b));
            (l1.max(l2) + 0.05) / (l1.min(l2) + 0.05)
        };
        for m in [Metric::Cpu, Metric::Memory, Metric::Disk, Metric::Network, Metric::Gpu] {
            for (dark, bg) in [(true, ui::ink::rgb(0, 0, 0)), (true, ui::ink::rgb(28, 28, 30)), (false, ui::ink::rgb(242, 242, 247)), (false, ui::ink::WHITE)] {
                let c = contrast(metric_color(m, dark), bg);
                assert!(c >= 4.5, "{m:?} dark={dark} bg={bg:?}: contrast {c:.2}");
            }
        }
    }

    /// At whatever point of opening and folding the groups are, also turned about half-way, no line
    /// is seen over another.
    #[test]
    fn no_line_ever_lies_over_another() {
        let mut rows = vec![Row::Head(true, 3)];
        for n in 0..3 {
            rows.push(Row::Group(n));
            rows.extend((0..n + 2).map(Row::Child));
        }
        rows.extend([Row::Head(false, 1), Row::Group(3)]);
        let (mut open, mut goal) = ([0.0f32; 4], [0.0f32; 4]);
        for frame in 0..2000 {
            // Pressed again and again, faster than it can follow.
            if frame % 7 == 0 {
                goal[frame / 7 % 3] = 1.0 - goal[frame / 7 % 3];
            }
            open = std::array::from_fn(|i| open[i] + (goal[i] - open[i]) * 0.12);
            let (places, high) = stack(&rows, &open);
            let mut end = 0.0;
            for p in places {
                let (top, bottom) = (p.top.max(p.from), (p.top + p.high).min(p.to));
                if bottom <= top {
                    continue;
                }
                assert!(top >= end - 0.001, "frame {frame}: {p:?} over what ends at {end}");
                end = bottom;
            }
            assert!(end <= high + 0.001);
        }
    }
}

//! The whole desktop, one frame at a time.

use crate::art::{App, Art};
use crate::dock::{self, Clock, Did, Dock};
use crate::launcher::{self, Go, Launcher};
use crate::runbox::{self, Got as RunGot, RunBox};
use crate::config::{Config, Placed};
use crate::icons::{self, Grid, Icons, key};
use crate::deskmenu::{self, DeskMenu};
use crate::peek::Peek;
use crate::now::{self, Ask, Now, State, Wish};
use crate::fileops::File;
use crate::files::zip;
use crate::menu::{self, Pick};
use crate::open::{self, Start};
use render::Device;
use start::power::Power;
use render::glass::{Canvas, Low};
use render::glass::recipe::Recipe;
use ui::panel::Panel;
use ui::ink::Rgba;
use ui::{Point, Rect, Touch, Ui, point};
use windows::Win32::Graphics::Direct2D::ID2D1Bitmap1;
use shelldata::apps;
use crate::window::lap;
use std::collections::HashSet;
use std::rc::Rc;
use windows_core::Result;

/// Between a panel and the dock.
const ABOVE: f32 = 14.0;
/// How high above the dock a picture of the dock alone reaches: names, the raised glass and every shadow.
const STANDS: f32 = 100.0;
/// How far above a panel its shadow and its swing reach, with room to spare.
const AROUND: f32 = 108.0;
/// How far around itself a part of the dock at rest draws: its shadow, and what sticks out of an icon.
const SHADE: f32 = 44.0;
/// So much of the foot of the picture behind the dock stays whole at rest: more than its glass ever reads.
const WHOLE: f32 = 240.0;

/// Where the picture behind the glass is as fine as the screen, after it was kept small: boxes of it, in pixels.
/// None: everywhere. One that is not known to be is asked for once more, so boxes are never joined.
#[derive(Default)]
struct Sharp(Option<Vec<[u32; 4]>>);

impl Sharp {
    fn of((x, y): (u32, u32), (w, h): (u32, u32)) -> Self {
        Self(Some(vec![[x, y, x + w, y + h]]))
    }

    fn holds(&self, (x, y): (u32, u32), (w, h): (u32, u32)) -> bool {
        self.0.as_ref().is_none_or(|all| all.iter().any(|b| b[0] <= x && b[1] <= y && b[2] >= x + w && b[3] >= y + h))
    }

    fn add(&mut self, at: (u32, u32), size: (u32, u32)) {
        if self.holds(at, size) {
            return;
        }
        let new = Self::of(at, size);
        let Some(all) = &mut self.0 else { return };
        all.retain(|b| !new.holds((b[0], b[1]), (b[2] - b[0], b[3] - b[1])));
        // The first is the foot, which the dock stands on.
        if all.len() >= 8 {
            all.remove(1);
        }
        all.extend(new.0.into_iter().flatten());
    }
}
/// Fewer boxes with all that is in these, where one around two is not larger than the two.
fn together(mut all: Vec<Rect>) -> Vec<Rect> {
    let size = |r: &Rect| r.w * r.h;
    let mut i = 0;
    while i < all.len() {
        match (i + 1..all.len()).find(|j| size(&all[i].union(&all[*j])) <= size(&all[i]) + size(&all[*j])) {
            Some(j) => {
                let other = all.swap_remove(j);
                all[i] = all[i].union(&other);
                i = 0;
            }
            None => i += 1,
        }
    }
    all
}

/// How far around its outline glass reads what is behind it, with room to spare.
const REACH: f32 = 96.0;

/// The wallpaper at the size of one screen: what the glass bends, and what is shown.
pub struct Wall(pub Canvas, pub ID2D1Bitmap1);

/// Where which part of a picture of `size` pixels goes on a screen.
fn lays(fit: shelldata::wallpaper::Fit, (w, h): (f32, f32), room: Rect, scale: f32) -> Vec<(Rect, Rect)> {
    use shelldata::wallpaper::Fit;
    let all = Rect::new(0.0, 0.0, w, h);
    let middle = point(w / 2.0, h / 2.0);
    // As large as the picture is itself.
    let own = |x: f32, y: f32| Rect::new(x, y, w / scale, h / scale);
    match fit {
        Fit::Fill => {
            // It covers the screen; what does not fit is cut off on both sides.
            let k = (room.w / w).max(room.h / h);
            vec![(room, Rect::around(middle, room.w / k, room.h / k))]
        }
        Fit::Stretch => vec![(room, all)],
        Fit::Whole => {
            let k = (room.w / w).min(room.h / h);
            vec![(Rect::around(room.center(), w * k, h * k), all)]
        }
        Fit::Centre => {
            let edge = |v: f32| (v * scale).round() / scale;
            vec![(own(edge(room.center().x - w / scale / 2.0), edge(room.center().y - h / scale / 2.0)), all)]
        }
        Fit::Tile => {
            // One of a few pixels would be drawn a million times.
            if w < 8.0 || h < 8.0 {
                return vec![(room, all)];
            }
            let (across, down) = ((room.w * scale / w).ceil() as u32, (room.h * scale / h).ceil() as u32);
            (0..down).flat_map(|y| (0..across).map(move |x| (x as f32, y as f32))).map(|(x, y)| (own(room.x + x * w / scale, room.y + y * h / scale), all)).collect()
        }
    }
}

/// What every window of ours shows of this PC, on the graphics card once.
#[derive(Clone)]
pub struct Stock {
    docked: Vec<Entry>,
    all: Rc<Vec<Entry>>,
    wall: Rc<Wall>,
}

/// An app's icon: on the graphics card for good, or only while it is looked at.
pub struct Face {
    size: (u32, u32),
    far: Option<crate::art::Far>,
    on: std::cell::RefCell<Option<ID2D1Bitmap1>>,
}

impl Face {
    /// None where it cannot be read or the card is gone.
    pub fn on(&self, ui: &Ui) -> Option<ID2D1Bitmap1> {
        let mut on = self.on.borrow_mut();
        if on.is_none() {
            let (w, h) = self.size;
            let mut px = vec![0; (w * h * 4) as usize];
            if self.far.as_ref()?.read(&mut px) {
                *on = ui.paint.picture(w, h, &px).ok();
            }
        }
        on.clone()
    }

    /// Nobody looks at it: it goes, where it can come back.
    pub(crate) fn off(&self) {
        if self.far.is_some() {
            self.on.take();
        }
    }
}

/// An app with its icon.
/// How much of the screen's edge brings a hidden dock back, in DIPs.
pub const EDGE: f32 = 2.0;

#[derive(Clone)]
pub struct Entry {
    pub name: String,
    pub start: Start,
    pub path: String,
    pub icon: Rc<Face>,
    pub light: Rgba,
    pub running: bool,
    pub active: bool,
    pub kept: bool,
    /// It was started here and has no window yet, or it asks for the user: its icon hops.
    pub calls: bool,
}

/// An app pressed in the dock, and carried once it moved.
struct Tug {
    path: String,
    from: Point,
    /// From its middle to the pointer.
    grab: f32,
    live: bool,
}

/// Something only the window can do.
#[derive(Clone, Debug)]
pub enum Asked {
    /// Files in the hand go with the pointer to another window.
    Carry(Vec<String>),
    /// A menu of the desktop, which stands above all windows: the dock's layer shows it.
    Above(Open, Point),
    Now(Ask),
    Clips,
    Keyboard,
    Tray,
    TrayClick(crate::tray::Target, bool),
    Actions(Start, u64),
    /// What an app itself has for its menu.
    Jump(String, Start),
    Sub(u64, isize, usize, usize),
    Command(u64, u32),
    /// Which programs can open this file.
    With(String),
    Found(crate::find::Act),
    Tool(menu::Tool),
    File(File, Vec<String>),
    Rename(String),
    Settings,
    Power(Power),
    Desk(deskmenu::Pick, Point),
    /// The Run box's commands.
    RunLine(String, bool),
    RunBrowse,
    Uninstall(crate::uninstall::Removal),
    /// The config changed here: keep it.
    Save,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum DockFocus {
    App(usize),
    Keyboard,
    Corner,
}

/// The panes that go by what is behind them, next to the panels: see [`Ui::stand`].
#[derive(Hash)]
enum Who {
    Dock,
    Peek,
    Loud,
    Hint,
    Panel(Open),
}

impl Who {
    fn key(self) -> ui::Id {
        ui::id(self)
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum Open {
    Tray,
    Launcher,
    /// The menu of the Windows button.
    Tools,
    /// The Run box of Windows + R.
    Run,
    Now,
    /// The menu of one app of the dock.
    Menu(usize),
    /// The menu of the desktop, opened at a point: each one is a new one.
    Desk(i32, i32, u32),
    /// The menu of one thing on the desktop.
    Item(usize),
}

/// What lies on the desktop, for a menu of it that another window shows.
pub struct Lent {
    files: Vec<Entry>,
    all: Rc<Vec<Entry>>,
    chosen: std::collections::HashSet<String>,
}

pub struct Scene {
    pub find: crate::find::Find,
    /// What of the Windows button's menu waits for a second click.
    asks: Option<menu::Tool>,
    /// The open menu turned into a question; what is picked says whether to go on.
    sure: Option<ui::alert::Alert<bool>>,
    /// The keys of the volume were used just now.
    pub loud: bool,
    /// Virtual desktop name shown for a second after Win+Ctrl+arrows.
    pub desk_pill: Option<String>,
    pub ui: Ui,
    /// The wallpaper as large as the screen: what the dock's glass bends.
    wall: Option<Rc<Wall>>,
    /// Live screen behind the dock in `--dock` mode, captured on demand.
    backdrop: Option<Canvas>,
    /// The same while the dock stands alone and nothing moves: see [`Low`].
    low_down: Option<Low>,
    /// All of it but the foot is only as sharp as that kept it, until the next photo.
    sharp: Sharp,
    /// Counts the pictures taken of it.
    shot: u64,
    /// Set for each frame: nothing but what is behind the glass changed since the one before.
    pub only_behind: bool,
    /// How many such frames came one after another, and what the open panel holds, as a picture for them.
    alike: u32,
    /// The glass its words were drawn for.
    kept_on: render::glass::recipe::Tone,
    kept: Option<(Open, Rect, Rect, windows::Win32::Graphics::Direct2D::ID2D1Bitmap1)>,
    /// The dock at rest, as an earlier frame drew it, and what it depends on.
    print: Option<(u64, render::glass::board::Print, ui::Moves)>,
    /// The app of the dock in the hand.
    tug: Option<Tug>,
    /// The launcher's drop and the time, while the pointer is on the apps between them.
    sides: Option<(u64, render::glass::board::Print, ui::Moves)>,
    pub docked: Vec<Entry>,
    groups: std::collections::HashMap<String, Vec<Entry>>,
    browsing: String,
    /// Apps that have just left the dock and where each stood, while they draw in.
    parted: Vec<(Entry, f32)>,
    all: Rc<Vec<Entry>>,
    /// Bottom first: one can still be closing while the next one opens.
    pub(crate) panels: Vec<Panel<Open>>,
    pub launcher: Launcher,
    pub runbox: RunBox,
    pub now: Now,
    pub desk: DeskMenu,
    pub extra: crate::commands::Commands,
    tray: crate::tray::Tray,
    pub peek: Peek,
    pub icons: Icons,
    /// The files of Windows' desktop.
    files: Vec<Entry>,
    icon_hits: Vec<Rect>,
    /// Something new is about to lie on the desktop: what lay there before, where it was asked for,
    /// and since when.
    expected: Option<(HashSet<String>, Option<Point>, std::time::Instant)>,
    /// The file the long menu is about.
    about: Option<String>,
    action_images: std::collections::HashMap<u32, ID2D1Bitmap1>,
    action_id: u64,
    action_key: String,
    actions: Vec<::menu::model::Entry>,
    /// The rows of the menu of an app in the dock, and what the apps have for theirs.
    sheet: menu::Sheet,
    jumps: std::collections::HashMap<String, (std::time::Instant, crate::jump::Jump)>,
    /// How many menus of the desktop were opened.
    menus: u32,
    /// The box drawn over the bare desktop: where it began, where it is, whether it is still held.
    band: Option<(Point, Point, bool)>,
    /// The programs that were open when the dock was read: those it does not show, it cannot.
    known: Vec<String>,
    /// The app of a window that called for the user before the dock had it.
    early: Option<String>,
    user: String,
    pub config: Config,
    pub state: State,
    /// What the window has to do for the user.
    pub asked: Vec<Asked>,
    /// The time, the short date, the day, the date.
    clock: [String; 5],
    /// The time with its seconds.
    exact: String,
    /// Live taskbar overlay: transparent outside the dock and its open panels.
    pub dock_only: bool,
    /// Custom desktop layer behind all normal apps (wallpaper, icons, selection box, desktop menu).
    pub desktop_only: bool,
    /// Draw desktop icons on this desktop window (primary monitor only).
    pub desktop_icons: bool,
    /// Last drawn gliding dock rects, so `SetWindowRgn` never crops a moving dock.
    live_dock: Option<[Rect; 3]>,
    /// The dock is below the edge of the screen.
    pub away: bool,
    /// Keyboard focus ring on the dock (Win+T / Win+B).
    pub dock_focus: Option<DockFocus>,
    /// The last panel closed because something in it was picked: another window is coming.
    pub picked: bool,
    /// An app that leaves the dock once this frame is drawn.
    gone: Option<usize>,
    /// Files that go to the bin.
    leaving: Vec<String>,
    /// The thing on the desktop whose menu the dock's layer shows, and how much of it is still there.
    pub lent: Option<(usize, f32)>,
}

/// The question before the bin is emptied, or that there is nothing in it.
pub fn bin_question(ui: &Ui) -> ui::alert::Alert<bool> {
    use ui::alert::{Alert, Tone};
    let (n, size) = crate::fileops::in_bin();
    let long = crate::files::folder::bytes(size);
    match n {
        0 => Alert::new(ui, Rect::default(), "The Recycle Bin is empty", "There is nothing in it to delete.", [("OK", Tone::Plain, false)]),
        _ => {
            let about = if n == 1 { format!("The one item in it ({long}) will be gone for good. You can\u{2019}t undo this.") } else { format!("All {n} items in it ({long}) will be gone for good. You can\u{2019}t undo this.") };
            Alert::new(ui, Rect::default(), "Empty the Recycle Bin?", about, [("Cancel", Tone::Cancel, false), ("Empty", Tone::Red, true)])
        }
    }
}

/// What an action of the search asks of the window; the rest is opened as it is.
fn found(act: &crate::find::Act) -> Asked {
    use crate::actions::Action;
    use crate::find::Act;
    match act {
        Act::Do(Action::Radio(i, on)) => Asked::Now(Ask::Radio(*i, *on)),
        Act::Do(Action::Theme(dark)) => Asked::Now(Ask::Theme(usize::from(*dark))),
        Act::Do(Action::Mute) => Asked::Now(Ask::Mute),
        Act::Do(Action::Lock) => Asked::Power(Power::Lock),
        Act::Do(Action::Sleep) => Asked::Power(Power::Sleep),
        act => Asked::Found(act.clone()),
    }
}

pub(crate) fn start_path(s: &Start) -> String {
    match s {
        Start::Path(p) => p.clone(),
        Start::Id(i) => format!(r"shell:AppsFolder\{i}"),
    }
}

impl Scene {
    pub fn new(dev: &Device, size: (u32, u32), scale: f32, dark: bool) -> Result<Self> {
        Ok(Self {
            ui: Ui::new(dev, size, scale, dark)?,
            wall: None,
            backdrop: None,
            low_down: None,
            sharp: Sharp::default(),
            shot: 0,
            only_behind: false,
            alike: 0,
            kept_on: render::glass::recipe::Tone::from(dark),
            kept: None,
            print: None,
            sides: None,
            tug: None,
            docked: Vec::new(),
            groups: Default::default(),
            browsing: String::new(),
            parted: Vec::new(),
            all: Rc::default(),
            panels: Vec::new(),
            launcher: Launcher::default(),
            runbox: RunBox::default(),
            now: Now::default(),
            desk: DeskMenu::default(),
            extra: Default::default(),
            tray: crate::tray::Tray::default(),
            peek: Peek::new(0, 0),
            icons: Icons::default(),
            files: Vec::new(),
            icon_hits: Vec::new(),
            expected: None,
            about: None,
            action_images: Default::default(),
            action_id: 1 << 63,
            action_key: String::new(),
            actions: Vec::new(),
            sheet: Default::default(),
            jumps: Default::default(),
            menus: 0,
            lent: None,
            band: None,
            user: std::env::var("USERNAME").unwrap_or_default(),
            known: Vec::new(),
            early: None,
            config: Config::load(),
            state: State::default(),
            asked: Vec::new(),
            clock: clock(),
            exact: shelldata::clock::exact(),
            dock_only: false,
            desktop_only: false,
            desktop_icons: true,
            live_dock: None,
            away: false,
            dock_focus: None,
            picked: false,
            gone: None,
            leaving: Vec::new(),
            find: Default::default(),
            asks: None,
            sure: None,
            loud: false,
            desk_pill: None,
        })
    }

    /// Puts what was read on the graphics card; the pixels in memory go.
    pub fn stock(&self, art: Art) -> Result<Stock> {
        Ok(Stock { docked: self.entries(art.docked), all: Rc::new(self.entries(art.all)), wall: Rc::new(self.hang(art.wallpaper.as_ref())?) })
    }

    pub fn furnish(&mut self, stock: Stock) {
        (self.docked, self.all, self.wall) = (stock.docked, stock.all, Some(stock.wall));
        self.arrange();
        let mut apps = std::mem::take(&mut self.docked);
        self.groups = self.collect_apps(&mut apps);
        if !self.desktop_only { self.find_apps(); }
        self.docked = apps;
    }

    /// Fold the saved groups first. Overflow is local to this screen and never saved.
    fn collect_apps(&self, apps: &mut Vec<Entry>) -> std::collections::HashMap<String, Vec<Entry>> {
        let mut groups = std::collections::HashMap::new();
        let mut group = |apps: &mut Vec<Entry>, members: Vec<Entry>, pos: usize, path: String, name: String| {
            let mut icon = members[0].clone();
            icon.name = name;
            icon.path = path.clone();
            icon.start = Start::Path(path.clone());
            (icon.active, icon.running, icon.calls, icon.kept) = (false, false, false, true);
            groups.insert(path, members);
            apps.insert(pos.min(apps.len()), icon);
        };
        for folder in &self.config.stacks {
            let includes = |a: &Entry| folder.apps.contains(&start_path(&a.start));
            let Some(pos) = apps.iter().position(includes) else { continue };
            let members: Vec<_> = apps.iter().filter(|a| includes(a)).cloned().collect();
            if members.len() < 2 { continue; }
            apps.retain(|a| !includes(a));
            let key = crate::config::folder_key(&folder.id);
            group(apps, members, pos, key, folder.name.clone());
        }
        let limit = dock::capacity(self.ui.board.bounds(), &self.config, &self.state);
        if apps.len() > limit {
            let bin = apps.last().is_some_and(|a| a.path == crate::art::BIN).then(|| apps.pop()).flatten();
            let pos = limit - 1 - usize::from(bin.is_some());
            let more = apps.split_off(pos);
            group(apps, more, pos, dock::MORE.into(), "More apps".into());
            apps.extend(bin);
        }
        groups
    }

    fn collection(&mut self, i: usize, path: String, page: usize) {
        if let Some(members) = self.groups.get(&path) {
            self.sheet = menu::Sheet::collection(members, page, path != dock::MORE, self.ui.board.bounds().h - 96.0);
            self.browsing = path;
            let to = self.ends(&self.dock(), Open::Menu(i)).1;
            if let Some(p) = self.panels.last_mut().filter(|p| p.what == Open::Menu(i)) { p.retarget(to); }
            self.ui.go_on(true);
        }
    }

    /// The dock in the order it was given by hand. The others stay behind those in it.
    pub fn arrange(&mut self) {
        let order = &self.config.order;
        if self.tug.is_none() {
            self.docked.sort_by_key(|a| order.iter().position(|p| *p == a.path).unwrap_or(usize::MAX));
            self.docked.sort_by_key(|a| a.path == crate::art::BIN);
        }
    }

    /// How many stand in the dock, for the test pictures.
    pub fn apps_docked(&self) -> usize {
        self.docked.len()
    }

    /// How many of the dock's apps can be carried to another place: all but the bin.
    fn movable(&self) -> usize {
        self.docked.len() - usize::from(self.docked.last().is_some_and(|a| a.path == crate::art::BIN))
    }

    /// Files are held over the dock, or no longer: over its bin they can be let go.
    pub fn held_over_bin(&mut self, at: Option<Point>, files: &[String]) -> Option<String> {
        let dock = self.dock();
        let bin = self.movable();
        let on = !files.is_empty() && bin < self.docked.len() && at.is_some_and(|p| inside(p, dock.cell(bin)));
        self.ui.put(ui::id("bin aimed"), 0, f32::from(on));
        if on { return Some(crate::art::BIN.into()); }
        (!files.is_empty() && at.is_some_and(|p| inside(p, dock.apps))).then(|| crate::drop::DOCK.into())
    }

    /// Picks up an app of the dock, carries it along and makes room for it. Gives its place now, and
    /// whether this is the frame it was let go in.
    fn tug(&mut self, dock: &Dock) -> (Option<usize>, bool) {
        let pointer = self.ui.pointer;
        let Some(at) = pointer.at else {
            self.tug = None;
            return (None, false);
        };
        if pointer.pressed && self.opened().is_none() && self.docked.len() > 1 && let Some(i) = dock::under(&self.ui, dock, self.movable()) {
            self.tug = Some(Tug { path: self.docked[i].path.clone(), from: at, grab: dock.axis(at) - dock.axis(dock.cell(i).center()), live: false });
        }
        let last = self.movable().saturating_sub(1);
        let Some(tug) = &mut self.tug else { return (None, false) };
        let i = self.docked.iter().position(|a| a.path == tug.path);
        let Some(i) = i.filter(|_| pointer.down || pointer.released) else {
            self.tug = None;
            return (None, false);
        };
        if !tug.live && pointer.down && (dock.axis(at) - dock.axis(tug.from)).abs() > 6.0 {
            tug.live = true;
            self.peek.hide();
            self.panels.retain(|p| !matches!(p.what, Open::Menu(_)));
        }
        if !tug.live {
            if pointer.released {
                self.tug = None;
            }
            return (None, false);
        }
        let (first, step) = (dock.axis(dock.cell(0).center()), if dock::lies(dock.edge) { dock.cell(0).w } else { dock.cell(0).h });
        let x = (dock.axis(at) - tug.grab).clamp(first, first + step * last as f32);
        let to = (((x - first) / step).round().max(0.0) as usize).min(last);
        if crate::field::held(windows::Win32::UI::Input::KeyboardAndMouse::VK_SHIFT)
            && !self.groups.contains_key(&self.docked[i].path) && self.docked[to].path != dock::MORE {
            self.ui.go_on(true);
            if pointer.released {
                self.tug = None;
                if to != i && inside(at, dock.cell(to)) {
                    self.config.group(start_path(&self.docked[i].start), start_path(&self.docked[to].start));
                    self.asked.push(Asked::Save);
                }
            }
            return (Some(to), pointer.released);
        }
        if to != i {
            let app = self.docked.remove(i);
            self.docked.insert(to, app);
        }
        dock::hold(&self.ui, dock, &self.docked[to], x);
        self.ui.go_on(true);
        if pointer.released {
            self.tug = None;
            // No preview of what was only moved.
            self.peek.hide();
            // Those that are not open now keep their place for later, behind these.
            let mut order: Vec<String> = self.docked[..self.movable()].iter().map(|a| a.path.clone()).collect();
            order.extend(self.config.order.iter().filter(|p| !order.contains(p)).cloned().collect::<Vec<_>>());
            self.config.order = order;
            self.asked.push(Asked::Save);
            return (Some(to), true);
        }
        (Some(to), false)
    }

    /// Every app of this PC, once they are read.
    pub fn apps(&mut self, all: Rc<Vec<Entry>>) {
        self.all = all;
        if !self.desktop_only { self.find_apps(); }
        if !self.launcher.query.is_empty() {
            self.find.ask(&self.launcher.query, &self.config);
        }
        if self.config.pins.is_none() {
            self.config.pins = Some(self.pins());
        }
    }

    /// What the home starts with: the apps of the dock, and a few everybody has.
    fn pins(&self) -> Vec<String> {
        let usual = ["File Explorer", "Files", "Settings", "Calculator", "Notepad", "Photos", "Microsoft Store"];
        let names = self.docked.iter().map(|a| a.name.as_str()).chain(usual);
        let mut out: Vec<String> = Vec::new();
        for name in names {
            if let Some(a) = self.all.iter().find(|a| a.name.eq_ignore_ascii_case(name))
                && !out.iter().any(|k| k == key(&a.start))
            {
                out.push(key(&a.start).into());
            }
        }
        out.truncate(12);
        out
    }

    pub fn grid(&self) -> Grid {
        let (dock, b) = (self.dock_at_rest(), self.ui.board.bounds());
        // Beside a dock at the side, as far as that reaches.
        let beside = if self.config.hides { 0.0 } else { self.reserve_dips() };
        let (from, to) = match dock.edge {
            1 => (beside, b.w),
            2 => (0.0, b.w - beside),
            _ => (0.0, b.w),
        };
        Grid::new(self.config.icons, (from, to), (if dock.edge == dock::TOP { beside } else { 0.0 }, self.panel_floor(&dock) - 40.0))
    }

    /// The files of Windows' desktop, read anew.
    pub fn file(&mut self, files: Vec<Entry>) {
        self.files = files;
        let Some((had, at, since)) = self.expected.take() else { return };
        let new: Vec<&Entry> = self.files.iter().filter(|e| !had.contains(key(&e.start))).collect();
        match new.as_slice() {
            // Put where it was asked for, and its name typed right there.
            [one] => {
                let k = key(&one.start).to_string();
                if let Some(at) = at {
                    let (col, row) = self.grid().nearest(at);
                    self.config.placed.retain(|p| p.app || p.key != k);
                    self.config.placed.push(crate::config::Placed { key: k.clone(), app: false, col, row });
                    self.asked.push(Asked::Save);
                }
                self.asked.push(Asked::Rename(k));
            }
            [] if since.elapsed().as_secs() < 20 => self.expected = Some((had, at, since)),
            _ => {}
        }
    }

    /// What lies on the desktop, by its place in the list.
    pub fn desk_items(&self) -> Vec<String> {
        icons::items(&self.files, &self.all, &self.config, &self.grid()).iter().map(|i| i.key.to_string()).collect()
    }

    /// Any app there is, to make up others from.
    pub fn any(&self) -> Option<Entry> {
        self.all.first().cloned()
    }

    /// A command was given that makes something new.
    pub fn expect(&mut self, at: Option<Point>) {
        self.expected = Some((self.files.iter().map(|e| key(&e.start).to_string()).collect(), at, std::time::Instant::now()));
    }

    /// Starts the typing of a name on its icon. False when it does not lie here.
    pub fn name(&mut self, k: &str) -> bool {
        let Some(e) = self.files.iter().find(|e| key(&e.start) == k && k != crate::art::BIN) else { return false };
        self.icons.name(k, &e.name.clone());
        true
    }

    /// The typing is over, with what was typed or without it.
    pub fn end_name(&mut self, keep: bool) {
        let Some((old, new)) = self.icons.named().filter(|_| keep) else { return };
        let to = std::path::Path::new(&old).with_file_name(&new).to_string_lossy().into_owned();
        // Shown at once and in its place; the disk follows.
        if let Some(e) = self.files.iter_mut().find(|e| key(&e.start) == old) {
            let hidden = std::path::Path::new(&old).file_name().is_some_and(|n| n.to_string_lossy() != e.name);
            e.name = if hidden { std::path::Path::new(&to).file_stem().unwrap_or_default().to_string_lossy().into_owned() } else { new.clone() };
            (e.start, e.path) = (Start::Path(to.clone()), to.clone());
        }
        for p in self.config.placed.iter_mut().filter(|p| !p.app && p.key == old) {
            p.key = to.clone();
        }
        self.icons.chosen = HashSet::from([to]);
        self.asked.push(Asked::Save);
        self.asked.push(Asked::File(File::Rename(new), vec![old]));
    }

    /// A key while the desktop has them. Whether it was one for it.
    pub fn desk_key(&mut self, k: windows::Win32::UI::Input::KeyboardAndMouse::VIRTUAL_KEY) -> bool {
        use windows::Win32::UI::Input::KeyboardAndMouse::*;
        let (ctrl, shift) = (crate::field::ctrl(), crate::field::held(VK_SHIFT));
        if self.icons.names() {
            match k {
                VK_RETURN | VK_TAB => self.end_name(true),
                VK_ESCAPE => self.end_name(false),
                _ => self.icons.key(k, ctrl, shift),
            }
            return true;
        }
        if self.dock_only || self.opened().is_some() || !self.desktop_icons {
            return false;
        }
        let grid = self.grid();
        let items = icons::items(&self.files, &self.all, &self.config, &grid);
        let picked: Vec<&icons::Item> = items.iter().filter(|i| self.icons.chosen.contains(i.key)).collect();
        let files: Vec<String> = picked.iter().filter(|i| !i.app && i.key != crate::art::BIN).map(|i| i.key.to_string()).collect();
        let steps = [(VK_LEFT, (-1, 0)), (VK_RIGHT, (1, 0)), (VK_UP, (0, -1)), (VK_DOWN, (0, 1))];
        match k {
            VK_RETURN if crate::field::held(VK_MENU) => {
                if !files.is_empty() {
                    self.asked.push(Asked::File(File::Properties, files));
                }
            }
            VK_RETURN => picked.iter().for_each(|i| open::start(&i.entry.start)),
            VK_ESCAPE => self.icons.chosen.clear(),
            VK_F2 => self.asked.extend(files.first().map(|f| Asked::Rename(f.clone()))),
            VK_F5 => self.asked.push(Asked::Desk(deskmenu::Pick::Do(crate::desktop::Do::Refresh), Point::default())),
            VK_DELETE => {
                if let Some(f) = files.first().cloned() {
                    self.icons.chosen = files.into_iter().collect();
                    self.delete(f);
                }
            }
            VK_A if ctrl => self.icons.chosen = items.iter().map(|i| i.key.to_string()).collect(),
            VK_C if ctrl && !files.is_empty() => self.asked.push(Asked::File(File::Copy, files)),
            VK_X if ctrl && !files.is_empty() => self.asked.push(Asked::File(File::Cut, files)),
            VK_V if ctrl => self.asked.extend(crate::files::known(&windows::Win32::UI::Shell::FOLDERID_Desktop).map(|d| Asked::File(File::Paste(d), Vec::new()))),
            VK_Z if ctrl => self.asked.push(Asked::File(File::Undo, Vec::new())),
            _ => {
                let Some((_, (dx, dy))) = steps.iter().find(|s| s.0 == k) else { return false };
                // To the nearest one on that side.
                let from = picked.last().map(|i| i.cell());
                let to = items.iter().filter(|i| Some(i.cell()) != from).min_by_key(|i| {
                    let (c, f) = (i.cell(), from.unwrap_or((-1, 0)));
                    let (x, y) = (c.0 - f.0, c.1 - f.1);
                    let (on, off) = if *dx != 0 { (x * dx, y.abs()) } else { (y * dy, x.abs()) };
                    if from.is_some() && on <= 0 { i32::MAX } else { on + off * 4 }
                });
                if let Some(to) = to.filter(|t| from.is_none_or(|f| (t.cell().0 - f.0) * dx + (t.cell().1 - f.1) * dy > 0)) {
                    self.icons.chosen = HashSet::from([to.key.to_string()]);
                }
            }
        }
        true
    }

    /// What a menu of one of several chosen things is about.
    fn group(&self, k: &str) -> Vec<String> {
        if !self.icons.chosen.contains(k) {
            return vec![k.to_string()];
        }
        let app = |c: &String| self.config.placed.iter().any(|p| p.app && p.key == *c);
        self.icons.chosen.iter().filter(|c| c.as_str() != crate::art::BIN && !app(c)).cloned().collect()
    }

    /// Opens an app of the launcher's list, and remembers it.
    /// Off the desktop at once; the bin follows on a thread of its own.
    fn delete(&mut self, k: String) {
        let all = self.group(&k);
        self.leaving = all.clone();
        self.asked.push(Asked::File(File::Delete, all));
    }

    /// The menu of the bin becomes the question whether to empty it.
    pub fn ask_empty(&mut self, what: Open) {
        self.sure = Some(bin_question(&self.ui));
        self.ui.put(ui::id("sure"), 0, 0.0);
        let to = self.ends(&self.dock(), what).1;
        if let Some(panel) = self.panels.last_mut() {
            panel.retarget(to);
        }
    }

    fn launch(&mut self, i: usize) {
        // One that has a window is brought to the front rather than started again.
        let app = &self.all[i];
        let shown = match &app.start {
            Start::Id(id) => {
                let docked: Vec<(&str, &str)> = self.docked.iter().map(|a| (a.name.as_str(), a.path.as_str())).collect();
                open::window_of(id, &app.name, &docked).is_some_and(open::raise)
            }
            Start::Path(_) => false,
        };
        if !shown {
            open::start(&app.start);
        }
        let k = key(&self.all[i].start).to_string();
        self.config.recent.retain(|r| *r != k);
        self.config.recent.insert(0, k);
        self.config.recent.truncate(12);
        self.asked.push(Asked::Save);
    }

    /// Puts an app on the desktop, or takes it away.
    fn put(&mut self, i: usize, at: Option<Option<Point>>) {
        let k = key(&self.all[i].start).to_string();
        self.config.placed.retain(|p| !(p.app && p.key == k));
        if let Some(at) = at {
            let grid = self.grid();
            let taken = icons::items(&self.files, &self.all, &self.config, &grid).iter().map(|i| i.cell()).collect();
            let (col, row) = grid.free(at.map_or((0, 0), |p| grid.nearest(p)), &taken);
            self.config.placed.push(Placed { key: k, app: true, col, row });
        }
        self.asked.push(Asked::Save);
    }

    fn pin(&mut self, k: &str) {
        let pins = self.config.pins.get_or_insert_default();
        if pins.iter().any(|p| p == k) { pins.retain(|p| p != k) } else { pins.push(k.into()) }
        self.asked.push(Asked::Save);
    }

    /// The wallpaper at the size of this screen.
    pub fn hang(&self, image: Option<&shelldata::Image>) -> Result<Wall> {
        let bounds = self.ui.board.bounds();
        let paint = &self.ui.paint;
        // The tests look the same on every PC.
        let (fit, [b, g, r]) = if cfg!(test) { (shelldata::wallpaper::Fit::Fill, [70, 52, 40]) } else { shelldata::wallpaper::laid() };
        let ground = self.ui.board.upload(1, 1, &[b, g, r, 255])?;
        let file = image.map(|i| Ok::<_, windows_core::Error>((self.ui.board.upload(i.width, i.height, &i.bgra)?, (i.width as f32, i.height as f32)))).transpose()?;
        let canvas = self.ui.board.canvas_to_show(|| {
            paint.part(bounds, &ground, Rect::new(0.0, 0.0, 1.0, 1.0));
            if let Some((file, size)) = &file {
                lays(fit, *size, bounds, self.ui.board.scale).into_iter().for_each(|(to, from)| paint.part(to, file, from));
            }
        })?;
        // The desktop shows the very pixels the glass bends.
        let sharp = canvas.flat(&self.ui.board.ctx)?;
        Ok(Wall(canvas, sharp))
    }

    /// Whether the wallpaper has to be hung again after it.
    pub fn resize(&mut self, size: (u32, u32), scale: f32) -> Result<bool> {
        let new = self.ui.board.bounds();
        let was_scale = self.ui.board.scale;
        self.ui.board.resize(size, scale)?;
        let changed = new != self.ui.board.bounds() || (was_scale - scale).abs() > 0.001;
        if changed {
            let mut apps = self.ungrouped();
            self.groups = self.collect_apps(&mut apps);
            self.docked = apps;
            self.reset_screen();
        }
        Ok(changed)
    }

    /// Drops screen-sized cached pictures after a monitor size or scale change.
    pub fn reset_screen(&mut self) {
        self.no_behind();
        self.print = None;
        self.sides = None;
        self.live_dock = None;
    }

    fn ungrouped(&self) -> Vec<Entry> {
        let mut entries = Vec::new();
        for a in &self.docked {
            let row = if a.path == dock::MORE { self.groups.get(&a.path).map(Vec::as_slice) } else { None };
            for app in row.unwrap_or(std::slice::from_ref(a)) {
                match self.groups.get(&app.path) {
                    Some(items) => entries.extend_from_slice(items),
                    None => entries.push(app.clone()),
                }
            }
        }
        entries
    }

    /// Shares this scene's already-loaded wallpaper and icons with a newly added monitor.
    pub fn stock_clone(&self) -> Option<Stock> {
        Some(Stock { docked: self.ungrouped(), all: self.all.clone(), wall: self.wall.clone()? })
    }

    pub fn set_dark(&mut self, dark: bool) {
        self.ui.set_night(dark);
    }

    /// Whether the dock misses an open app, or shows one that is neither kept nor open.
    pub fn stale(&mut self) -> bool {
        let windows = apps::open_windows();
        // One that closed is new again when it comes back.
        self.known.retain(|k| windows.iter().any(|w| w.1 == *k));
        let new = |(_, exe): &(isize, String)| !self.known.contains(exe);
        let has = |exe: &String| self.docked.iter().chain(self.groups.values().flatten()).any(|a| apps::windows_of(&[(0, exe.clone())], &a.path).next().is_some());
        let gone = |a: &Entry| !a.kept && apps::windows_of(&windows, &a.path).next().is_none();
        windows.iter().any(|w| new(w) && !has(&w.1)) || self.docked.iter().chain(self.groups.values().flatten()).any(gone)
    }

    /// Whatever is open may be new.
    pub fn unknown(&mut self) {
        self.known.clear();
    }

    /// The windows there are now are being read for the dock. Those that come later are new.
    pub fn reading(&mut self) {
        self.known = apps::open_windows().into_iter().map(|w| w.1).collect();
    }

    /// A window asks for the user. True when its app stands in the dock.
    pub fn call(&mut self, hwnd: isize) -> bool {
        let windows: Vec<_> = apps::open_windows().into_iter().filter(|w| w.0 == hwnd).collect();
        let app = self.docked.iter_mut().find(|a| apps::windows_of(&windows, &a.path).next().is_some());
        match app {
            Some(a) if a.active => false,
            Some(a) => {
                a.calls = true;
                true
            }
            // It called before the dock was read with it.
            None => {
                self.early = windows.into_iter().map(|w| w.1).next();
                false
            }
        }
    }

    /// The apps of the dock, read again. Their icons move over to where they belong now.
    pub fn restock(&mut self, mut docked: Vec<Entry>) {
        if matches!(self.opened(), Some(Open::Menu(_))) {
            self.toggle(None);
        }
        self.panels.retain(|p| !matches!(p.what, Open::Menu(_)));
        for a in &mut docked {
            a.calls = !a.active && self.docked.iter().any(|d| d.path == a.path && d.calls && d.running == a.running);
        }
        if let Some(key) = self.early.take()
            && let Some(a) = docked.iter_mut().find(|a| !a.active && apps::windows_of(&[(0, key.clone())], &a.path).next().is_some())
        {
            a.calls = true;
        }
        // Windows lists the one used last first. Here an app stays where it came up.
        let place = |a: &Entry| self.docked.iter().position(|d| d.path == a.path).unwrap_or(usize::MAX);
        docked.sort_by_key(|a| (!a.kept, if a.kept { 0 } else { place(a) }));
        by_hand(&mut docked, &self.config.order, |a| a.kept || place(a) != usize::MAX);
        self.groups = self.collect_apps(&mut docked);
        // At the first sight of the dock all of them are there.
        if !self.docked.is_empty() {
            for a in docked.iter().filter(|a| place(a) == usize::MAX) {
                dock::comes(&self.ui, &a.path, &a.name);
            }
        }
        // Those that left are remembered where they stood.
        let stood = self.dock_at_rest();
        for (i, a) in std::mem::replace(&mut self.docked, docked).into_iter().enumerate() {
            if !self.docked.iter().any(|d| d.path == a.path) {
                self.parted.push((a, stood.axis(stood.cell(i).center())));
            }
        }
        self.relight();
    }

    /// A few at a time: see [`render::Device::landed`].
    pub fn entries(&self, apps: Vec<App>) -> Vec<Entry> {
        let mut all = Vec::with_capacity(apps.len());
        for (i, a) in apps.into_iter().enumerate() {
            if i % 24 == 23 {
                self.ui.board.device().landed();
            }
            all.extend(self.entry(a).ok());
        }
        all
    }

    pub fn entry(&self, a: App) -> Result<Entry> {
        entry(&self.ui, a)
    }

    /// Another window came to the front: the lights follow. True when one changed.
    pub fn relight(&mut self) -> bool {
        use windows::Win32::UI::WindowsAndMessaging::{GA_ROOT, GetAncestor, GetForegroundWindow};
        let windows = apps::open_windows();
        // SAFETY: plain foreground window query.
        let fg = unsafe {
            let h = GetForegroundWindow();
            let root = GetAncestor(h, GA_ROOT);
            if root.0.is_null() { h.0 as isize } else { root.0 as isize }
        };
        // A window that was just minimised may still be the one in front to Windows.
        // SAFETY: a plain query.
        let front = (fg != 0 && !unsafe { windows::Win32::UI::WindowsAndMessaging::IsIconic(windows::Win32::Foundation::HWND(fg as _)) }.as_bool()).then_some(fg);
        // A menu of ours has the keys: the app it was opened over is still the one in use.
        let menu = front.is_some_and(crate::photos::ours);
        let mut new = false;
        for app in self.docked.iter_mut().chain(self.groups.values_mut().flatten()) {
            let mut now = apps::windows_of(&windows, &app.path).fold((false, false), |(_, active), h| (true, active || Some(h) == front));
            now.1 |= menu && now.0 && app.active;
            new |= now != (app.running, app.active);
            if now.1 || now.0 && !app.running {
                app.calls = false;
            }
            (app.running, app.active) = now;
        }
        new
    }

    /// Whether the dock shows a time that changes with every second.
    pub fn counts(&self) -> bool {
        self.config.seconds && dock::lies(self.config.edge) && self.config.corner[crate::config::CLOCK]
    }

    /// The second changed. Whether it is a new minute too.
    pub fn second(&mut self) -> bool {
        self.exact = shelldata::clock::exact();
        shelldata::clock::now().0 != self.clock[0]
    }

    /// The minute changed. True when something shown is different.
    pub fn tick(&mut self) -> bool {
        let now = clock();
        let new = now != self.clock;
        self.clock = now;
        // What did not come within a minute is not waited for.
        self.docked.iter_mut().filter(|a| !a.running).for_each(|a| a.calls = false);
        new
    }

    /// The window lost the pointer with the button down: what was carried or drawn is let go of.
    pub fn let_go(&mut self) {
        self.ui.let_go();
        (self.tug, self.band) = (None, None);
    }

    /// The dock leaves the screen: what is open goes at once, and nothing of the pointer is kept.
    pub fn forget(&mut self) {
        self.let_go();
        self.ui.pointer.at = None;
        self.panels.clear();
        self.extra = Default::default();
        self.peek.gone();
        (self.sure, self.loud) = (None, false);
    }

    /// Whether anything answers to a pointer here: over the bare wallpaper nothing has to be drawn.
    pub fn feels(&self, at: Option<ui::Point>) -> bool {
        self.opened().is_some() || self.landing() || self.band.is_some() || self.peek.shown() || self.icons.holding() || self.tug.is_some() || at.is_some_and(|p| self.lies(p)) || self.near_dock(at)
    }

    /// Whether the pointer is at the dock, or nearly.
    pub fn near_dock(&self, at: Option<ui::Point>) -> bool {
        let dock = self.dock();
        at.is_some_and(|p| [dock.launcher, dock.apps, dock.now].into_iter().any(|r| r.w > 0.0 && inside(p, r.grown(24.0))))
    }

    /// Only Files can reuse the standby window's surface. Start and ordinary
    /// app hover must not load a second graphics driver for a hidden window.
    pub fn over_files_button(&self, at: Option<Point>) -> bool {
        let Some(p) = at else { return false };
        if self.opened().is_some() || self.landing() {
            return false;
        }
        let dock = self.dock();
        self.docked.iter().enumerate().any(|(i, app)| app.path == "meniscus:files" && inside(p, dock.cell(i)))
    }

    /// The place of the first open app of the dock.
    pub fn running(&self) -> Option<usize> {
        self.docked.iter().position(|a| a.running)
    }

    pub fn menus(&self) -> u32 {
        self.menus
    }

    /// What the open panel covers.
    pub fn cover(&self) -> Option<Rect> {
        self.panels.last().filter(|p| p.is_open()).map(Panel::cover)
    }

    /// What it holds on the card, for `MENISCUS_HEAPS`.
    pub fn holds(&self) -> String {
        format!("wall {:?} backdrop {:?} low {:?}", self.wall.as_ref().map(|w| (w.0.size(), Rc::strong_count(w))), self.backdrop.as_ref().map(|b| b.size()), self.low_down.as_ref().map(|l| l.stands()))
    }

    /// Nothing moves: what only drawing needs goes, and the smaller sizes of the picture behind the dock.
    pub fn rest(&mut self) {
        (self.print, self.sides) = (None, None);
        let dev = self.ui.board.device();
        if let Some(b) = &mut self.backdrop {
            // In steps of 64: the smaller sizes of the foot are then the ones all of it has.
            let top = b.size().1.saturating_sub((WHOLE * self.ui.board.scale) as u32) / 64 * 64;
            if self.dock_only && self.config.edge == 0 && self.panels.is_empty() && !self.extra.shown() && !self.peek.shown() && top > 0 && let Ok(low) = b.low(dev, top) {
                self.sharp = Sharp::of((0, top), (b.size().0, b.size().1 - top));
                (self.low_down, self.backdrop) = (Some(low), None);
            } else {
                let _ = b.fold(dev);
            }
        }
        // Most of the time nothing lies over the wallpaper there, which is on the card anyway.
        if let (Some(low), Some(wall)) = (&mut self.low_down, &self.wall) {
            let _ = low.borrow(dev, &wall.0);
        }
        if let Some(low) = &mut self.low_down {
            let _ = low.fold(dev);
        }
        if self.opened() != Some(Open::Launcher) {
            self.all.iter().for_each(|a| a.icon.off());
        }
        if !matches!(self.opened(), Some(Open::Menu(_))) {
            self.jumps.retain(|_, (when, _)| when.elapsed().as_secs() < 30);
        }
        self.jumps.shrink_to_fit();
        self.groups.values().flatten().for_each(|a| a.icon.off());
        self.ui.rest();
    }

    /// Whether the picture behind the glass is as fine as the screen is there. Where it was kept small meanwhile a
    /// photo counts, even if it is as the last one was.
    pub fn fine(&self, at: (u32, u32), size: (u32, u32)) -> bool {
        self.has_behind() && self.sharp.holds(at, size)
    }

    /// Nothing is known of the screen behind the glass: it stands before the wallpaper.
    pub fn no_behind(&mut self) {
        (self.backdrop, self.low_down, self.sharp) = (None, None, Sharp::default());
    }

    /// The smaller sizes are there again before anything is drawn with them.
    fn unfold(&mut self) {
        if let Some(mut low) = self.low_down.take() {
            self.backdrop = low.whole(self.ui.board.device(), &self.ui.board.ctx).ok();
        }
        if let Some(b) = &mut self.backdrop {
            let _ = b.unfold(self.ui.board.device());
        }
    }

    /// What is on the screen behind the glass now, inside one box of it, in pixels. False where it could not be
    /// taken over: what was known stays.
    pub fn behind(&mut self, (x, y): (u32, u32), (w, h): (u32, u32), bgra: &[u8]) -> bool {
        if let Some(low) = self.low_down.as_mut().filter(|l| l.holds((x, y), (w, h))) {
            let dev = self.ui.board.device();
            let taken = low.own(dev).and_then(|()| low.foot().patch(dev, (x, y), (w, h), bgra)).is_ok();
            self.shot += 1;
            return taken;
        }
        self.unfold();
        let dev = self.ui.board.device();
        let whole = self.wall.as_ref().map(|w| w.0.size());
        self.shot += 1;
        match &self.backdrop {
            Some(b) if x + w <= b.size().0 && y + h <= b.size().1 => {
                if b.patch(dev, (x, y), (w, h), bgra).is_err() {
                    return false;
                }
            }
            // A piece of the screen is not taken for all of it.
            _ if whole != Some((w, h)) => return false,
            _ => match Canvas::of_pixels(dev, w, h, bgra) {
                Ok(new) => (self.backdrop, self.sharp) = (Some(new), Sharp::default()),
                Err(_) => return false,
            },
        }
        self.sharp.add((x, y), (w, h));
        true
    }

    /// What is behind it now in one place, off the graphics card.
    pub fn lay(&mut self, piece: &render::glass::Piece) {
        if let Some(low) = self.low_down.as_mut().filter(|l| l.holds(piece.at, piece.size)) {
            let dev = self.ui.board.device();
            let _ = low.own(dev).and_then(|()| low.foot().lay(dev, piece));
            return;
        }
        self.unfold();
        if let Some(b) = &self.backdrop {
            if b.lay(self.ui.board.device(), piece).is_ok() {
                self.sharp.add(piece.at, piece.size);
            }
        }
    }

    /// What was laid stays for now: the dock, which was not drawn anew each time, sees it too.
    pub fn laid(&mut self) {
        self.shot += 1;
    }

    /// The dock with what stands over it, and a little around: down to the edge of the screen.
    pub fn standing(&self) -> Rect {
        if self.config.edge != 0 {
            let r = dock::reach(&self.ui, &self.dock());
            return if self.peek.shown() { r.union(&self.peek.place().grown(32.0)) } else { r };
        }
        let (d, b) = (self.dock(), self.ui.board.bounds());
        let (mut l, mut r, mut top) = (d.launcher.x.min(d.apps.x), if d.cornered() { d.apps.right().max(d.now.right()) } else { d.apps.right() }, d.apps.y - 76.0);
        if self.peek.shown() {
            let p = self.peek.place();
            (l, r, top) = (l.min(p.x), r.max(p.right()), top.min(p.y - 24.0));
        }
        let (l, r) = ((l - 40.0).max(0.0), (r + 40.0).min(b.w));
        Rect::new(l, top.max(0.0), r - l, b.h - top.max(0.0))
    }

    /// Another wallpaper came.
    pub fn rehang(&mut self, wall: Rc<Wall>) {
        // The old one does not stand in for the screen any more.
        if self.low_down.as_ref().is_some_and(Low::is_lent) {
            self.no_behind();
        }
        self.wall = Some(wall);
    }

    pub fn hung(&self) -> Option<Rc<Wall>> {
        self.wall.clone()
    }

    /// While a desktop shows its wallpaper with nothing but icons on it: the wallpaper, and the boxes with icons in
    /// pixels. None where they are most of the screen.
    pub fn plain(&self) -> Option<(Rc<Wall>, Vec<Rect>)> {
        let bare = self.desktop_only && self.panels.is_empty() && !self.extra.shown() && !self.peek.shown() && self.band.is_none() && !self.icons.names() && !self.icons.holding() && self.ui.hint_rect().is_none();
        let wall = self.wall.clone().filter(|_| bare)?;
        // As the last frame painted them, with the plate under a long name.
        let boxes = together(self.icon_hits.iter().map(|r| r.grown(14.0)).collect());
        let (k, all) = (self.ui.board.scale, self.ui.board.bounds());
        (boxes.iter().map(|b| b.w * b.h).sum::<f32>() < all.w * all.h * 0.4).then(|| (wall, boxes.iter().map(|b| Rect::new(b.x * k, b.y * k, b.w * k, b.h * k)).collect()))
    }

    /// While nothing but the dock is drawn: the row of pixels above which the screen stays clear, so that the
    /// window can do with a picture of what is below.
    pub fn low(&self) -> Option<u32> {
        if self.config.edge != 0 { return None; }
        let top = ((self.dock_at_rest().apps.y - STANDS) * self.ui.board.scale).floor();
        let alone = self.dock_only && self.panels.is_empty() && !self.extra.shown() && !self.peek.shown() && !self.loud && self.desk_pill.is_none() && self.ui.spring_now(ui::id("loud"), 0) < 0.004 && self.ui.spring_now(ui::id("desk-pill"), 0) < 0.004;
        // A name of something in the dock stands within its room; one elsewhere may not.
        let named = self.ui.hint_rect().is_some_and(|r| (r.y - 24.0) * self.ui.board.scale < top);
        (alone && !named && top >= 1.0).then_some(top as u32)
    }

    /// While the dock alone stands there and nothing about it moves or is pointed at: [`Self::low`], and the boxes with
    /// all that is drawn, in pixels.
    pub fn still(&self) -> Option<(u32, Vec<Rect>)> {
        let calm = self.ui.hint_rect().is_none() && self.tug.is_none() && !self.near_dock(self.ui.pointer.at) && !self.docked.iter().any(|a| a.calls);
        let (top, d, k) = (self.low().filter(|_| calm)?, self.dock(), self.ui.board.scale);
        let parts = [d.launcher, d.apps, d.now].into_iter().filter(|r| r.w > 0.0).map(|r| r.grown(SHADE)).collect();
        Some((top, together(parts).into_iter().map(|b| Rect::new(b.x * k, b.y * k, b.w * k, b.h * k)).collect()))
    }

    /// The row of pixels above which the last frame is clear, in steps; 0 where that is not sure.
    pub fn high(&self) -> u32 {
        if self.config.edge != 0 { return 0; }
        if let Some(top) = self.low() {
            return top;
        }
        let quiet = self.dock_only && !self.loud && self.desk_pill.is_none() && self.ui.spring_now(ui::id("loud"), 0) < 0.004 && self.ui.spring_now(ui::id("desk-pill"), 0) < 0.004;
        // What is carried goes wherever the pointer does.
        if !quiet || self.launcher.drag_file.is_some() || self.launcher.carried().is_some() {
            return 0;
        }
        let open = self.panels.iter().flat_map(|p| [Some(p.place()), Some(p.home()), if let Open::Desk(_, _, n) = p.what { self.desk.side(n) } else { None }]);
        let all = open.flatten().chain(self.extra.rects()).chain(self.ui.hint_rect()).chain(self.peek.shown().then(|| self.peek.place()));
        // Its shadow, and how far it swings past its place.
        let top = all.map(|r| r.y - AROUND).fold(self.dock_at_rest().apps.y - STANDS, f32::min);
        (top * self.ui.board.scale).max(0.0) as u32 / 32 * 32
    }

    /// The boxes of the screen whose picture the glass needs while something stands above the dock: the
    /// dock with its preview, and what is open around where it will be, as far as its glass reads.
    pub fn stood_on(&self) -> Vec<Rect> {
        let dock = self.standing();
        let Some(above) = self.over_dock() else { return vec![dock] };
        // One box where the two mostly cover one another, else each for itself.
        let both = dock.union(&above);
        if both.w * both.h <= dock.w * dock.h + above.w * above.h { vec![both] } else { vec![dock, above] }
    }

    /// The box of the screen that what is open reads, without the dock's.
    pub fn over_dock(&self) -> Option<Rect> {
        let room = self.ui.board.bounds();
        let open = self.panels.iter().filter(|p| p.is_open()).flat_map(|p| {
            let side = if let Open::Desk(_, _, n) = p.what { self.desk.side(n) } else { None };
            [Some(p.place()), Some(p.home()), side]
        });
        let above = open.flatten().chain(self.extra.rects()).reduce(|a, b| a.union(&b));
        let above = above?.grown(REACH);
        let (x, y) = (above.x.max(0.0), above.y.max(0.0));
        Some(Rect::new(x, y, above.right().min(room.w) - x, above.bottom().min(room.h) - y))
    }

    /// The box around all that is open.
    pub fn covers(&self) -> Option<Rect> {
        let open = self.panels.iter().filter(|p| p.is_open()).flat_map(|p| [Some(p.place()), if let Open::Desk(_, _, n) = p.what { self.desk.side(n) } else { None }]);
        open.flatten().chain(self.extra.rects()).reduce(|a, b| a.union(&b))
    }

    pub fn has_behind(&self) -> bool {
        self.backdrop.is_some() || self.low_down.is_some()
    }

    /// How many DIPs at the bottom of the screen belong to the dock strip: as much is free above it as below.
    pub fn reserve_dips(&self) -> f32 {
        if self.config.hides {
            return 0.0;
        }
        let dock = self.dock_at_rest();
        if !dock::lies(dock.edge) { return dock.apps.w + 12.0; }
        if dock.edge == dock::TOP {
            (dock.apps.bottom() + dock.apps.y).ceil()
        } else {
            let floor = self.ui.board.bounds().bottom();
            (floor - dock.apps.y + floor - dock.apps.bottom()).ceil()
        }
    }

    /// The places of this window that take the pointer. The glass is drawn on a window of its own,
    /// so they are as large as what they stand for and cut nothing off.
    pub fn hit_rects(&self) -> Vec<Rect> {
        let mut out: Vec<Rect> = self.live_dock.map_or_else(|| {
            let d = self.dock();
            vec![d.launcher, d.apps, d.now]
        }, |d| d.to_vec());
        // Down to the edge of the screen: the pointer thrown there hits the dock.
        let floor = self.ui.board.bounds().bottom();
        let edge = self.config.edge;
        if edge == 0 { out.iter_mut().for_each(|r| r.h = floor - r.y); }
        else if edge == dock::TOP { out.iter_mut().for_each(|r| *r = Rect::new(r.x, 0.0, r.w, r.bottom().max(0.0))); }
        else { for r in &mut out { if edge == 1 { r.x -= 6.0; } r.w += 6.0; } }
        // The edge that brings it back. It stays while the dock shows: a pointer resting there holds it.
        if self.away || self.config.hides {
            let w = self.ui.board.bounds().w;
            out.push(match edge {
                1 => Rect::new(0.0, 0.0, EDGE, floor),
                2 => Rect::new(w - EDGE, 0.0, EDGE, floor),
                dock::TOP => Rect::new(0.0, 0.0, w, EDGE),
                _ => Rect::new(0.0, floor - EDGE, w, EDGE),
            });
        }
        for p in self.panels.iter().filter(|p| p.is_open()) {
            // Where it will stand, from the first frame of its way there: Windows takes as long as half a frame to be
            // told of another shape, and would be at every step.
            out.push(p.place());
            match p.what {
                Open::Desk(_, _, n) => out.extend(self.desk.side(n)),
                _ => {}
            }
        }
        out.extend(self.extra.rects());
        if self.peek.shown() {
            // And the way there from the dock.
            let r = self.peek.place();
            out.push(match edge {
                1 => Rect::new(r.x - 16.0, r.y, r.w + 16.0, r.h),
                2 => Rect::new(r.x, r.y, r.w + 16.0, r.h),
                dock::TOP => {
                    let from = self.dock().apps.bottom() - 2.0;
                    Rect::new(r.x, from, r.w, r.bottom() - from)
                }
                _ => Rect::new(r.x, r.y, r.w, self.dock().apps.y - r.y + 2.0),
            });
        }
        out
    }

    /// The first thing on the desktop.
    pub fn first_icon(&self) -> Option<Point> {
        let grid = self.grid();
        icons::items(&self.files, &self.all, &self.config, &grid).first().map(|i| Icons::face(&grid, i).center())
    }

    /// Files are held over the desktop, or no longer: the folder they would go to, which lights up.
    pub fn held_over(&mut self, at: Option<Point>, files: &[String]) -> Option<String> {
        self.icons.aimed = None;
        let grid = self.grid();
        let items = icons::items(&self.files, &self.all, &self.config, &grid);
        let on = items.iter().find(|i| at.is_some_and(|p| inside(p, grid.rect(i.cell()).grown(-3.0))) && std::path::Path::new(i.key).is_dir() && !files.iter().any(|f| f == i.key));
        at?;
        if let Some(on) = on {
            self.icons.aimed = Some(on.key.to_string());
            return self.icons.aimed.clone();
        }
        let desktop = crate::files::known(&windows::Win32::UI::Shell::FOLDERID_Desktop)?;
        let there = |f: &String| std::path::Path::new(f).parent().is_some_and(|p| p.to_string_lossy().eq_ignore_ascii_case(&desktop));
        (!files.is_empty() && !files.iter().all(there)).then_some(desktop)
    }

    /// The pointer left the desktop for another window with files in its hand.
    pub fn carry_out(&mut self) {
        let grid = self.grid();
        let items = icons::items(&self.files, &self.all, &self.config, &grid);
        let files = self.icons.hand_over(&items);
        if !files.is_empty() {
            self.asked.push(Asked::Carry(files));
        }
    }

    /// Whether something of the desktop lies there.
    /// Whether the pointer is on something that lies on the desktop.
    pub fn on_file(&self, at: Option<Point>) -> bool {
        at.is_some_and(|p| self.lies(p))
    }

    fn lies(&self, p: Point) -> bool {
        self.icon_hits.iter().any(|r| inside(p, *r))
    }

    /// Whether a panel is on its way.
    pub fn landing(&self) -> bool {
        self.panels.iter().any(Panel::moving)
    }

    /// The wallpaper as large as the screen.
    pub fn sharp(&self) -> Option<&ID2D1Bitmap1> {
        self.wall.as_ref().map(|w| &w.1)
    }

    /// For the shots: open or close a launcher folder tile by id.
    pub fn open_folder(&mut self, fid: &str) {
        self.launcher.open_folder(fid);
    }

    pub fn close_folder(&mut self) {
        self.launcher.close_folder();
    }

    /// For the shots: the menu of an app in the launcher.
    pub fn asks(&self) -> Option<Rect> {
        self.launcher.asks()
    }

    pub fn opened(&self) -> Option<Open> {
        self.panels.last().filter(|p| p.is_open()).map(|p| p.what)
    }

    /// What a menu of the desktop is about.
    pub fn lend(&self) -> Lent {
        Lent { files: self.files.clone(), all: self.all.clone(), chosen: self.icons.chosen.clone() }
    }

    /// Shows a menu of the desktop below, with what lies there.
    pub fn above(&mut self, what: Open, at: Point, lent: Lent) {
        (self.files, self.all, self.icons.chosen) = (lent.files, lent.all, lent.chosen);
        self.ui.pointer.at = Some(at);
        if self.opened() == Some(what) {
            self.toggle(None);
        }
        self.toggle(Some(what));
    }

    /// The thing on the desktop below that is a menu here.
    pub fn borrowed(&self) -> Option<(usize, f32)> {
        self.panels.iter().rev().find_map(|p| if let Open::Item(i) = p.what { Some((i, p.face_opacity())) } else { None })
    }

    /// Files that are on their way to the bin leave the desktop.
    pub fn leave(&mut self, paths: &[String]) {
        self.leaving.extend_from_slice(paths);
    }

    fn menu_of_desktop(&mut self, what: Open, at: Point) {
        if self.desktop_only { self.asked.push(Asked::Above(what, at)) } else { self.toggle(Some(what)) }
    }

    /// A button whose panel is still on its way back into it is not drawn, and feels nothing by
    /// itself. To the user it is there already: a press on it counts at once.
    fn pressed_early(&self, dock: &Dock) -> Option<Did> {
        let (p, at) = (&self.ui.pointer, self.ui.pointer.at?);
        if self.opened().is_some() || !(p.pressed || p.menu) {
            return None;
        }
        let what = self.panels.iter().rev().find(|p| !p.is_open() && !p.leaves_it() && inside(at, p.home()))?.what;
        match what {
            Open::Launcher | Open::Tools | Open::Run => Some(Did::Open(if p.menu { Open::Tools } else { Open::Launcher })),
            Open::Menu(i) if i < self.docked.len() => Some(if p.menu { Did::Menu(i) } else { Did::App(i) }),
            Open::Now if p.pressed && inside(at, dock.tray()) => Some(Did::Tray),
            Open::Now if p.pressed && inside(at, dock.clips()) => Some(Did::Clips),
            Open::Now if p.pressed && inside(at, dock.keyboard()) => Some(Did::Keyboard),
            Open::Now if p.pressed => Some(Did::Open(Open::Now)),
            _ => None,
        }
    }

    /// A click on an app of the dock: starts it, brings it forward or puts it away.
    fn app(&mut self, i: usize) {
        if self.docked.get(i).is_some_and(|a| self.groups.contains_key(&a.path)) {
            return self.toggle(Some(Open::Menu(i)));
        }
        // Picked while a panel has the keys, it comes to the front: that never puts it away.
        let over = self.opened().is_some();
        self.picked = true;
        self.toggle(None);
        let active = !over && self.docked[i].active && open::stands(&self.docked[i].path);
        if self.docked[i].path == crate::art::BIN {
            return crate::files::open(&[crate::art::BIN.into()]);
        }
        if active && !self.config.shrink {
            return;
        }
        let running = self.docked[i].running;
        let path = self.docked[i].path.clone();
        let start = self.docked[i].start.clone();
        if active {
            open::minimize(&path);
            self.docked[i].active = false;
        } else if running && open::show(&path) {
            for (j, a) in self.docked.iter_mut().enumerate() {
                a.active = j == i;
            }
        } else {
            self.docked[i].calls = true;
            open::start(&start);
        }
    }

    /// Win and a number. Of several windows each comes in turn.
    pub fn nth(&mut self, i: usize, another: bool) {
        let Some(app) = self.docked.get(i) else { return };
        if another && app.path != crate::art::BIN && !self.groups.contains_key(&app.path) {
            open::start(&app.start);
        } else if app.active && open::count(&app.path) > 1 {
            open::next(&app.path);
        } else {
            self.app(i);
        }
    }

    /// The middle button: a new window of the app under it.
    pub fn middle(&mut self) {
        let dock = self.dock();
        if self.opened().is_none() && let Some(i) = dock::under(&self.ui, &dock, self.docked.len()) {
            self.peek.hide();
            if self.config.closes { open::close(&self.docked[i].path) } else { self.nth(i, true) }
        }
    }

    /// The search learns which apps there are.
    fn find_apps(&mut self) {
        self.find.set_apps(self.all.iter().map(|a| (a.name.clone(), key(&a.start).to_string())));
    }

    /// Opens a panel, closes it when it is open already; the one before it closes.
    pub fn toggle(&mut self, what: Option<Open>) {
        if what.is_some() {
            self.dock_focus = None;
        }
        let was = self.opened();
        self.extra.leave();
        let dock = self.dock();
        // What comes out of the same button turns into the other, without a way back into it first.
        let start = |o: Option<Open>| matches!(o, Some(Open::Launcher | Open::Tools | Open::Run));
        let turns = was != what && start(was) && start(what);
        for i in 0..self.panels.len() {
            let home = self.ends(&dock, self.panels[i].what).0;
            if !(turns && self.panels[i].is_open()) {
                self.panels[i].turn(false, home);
            }
        }
        let Some(what) = what.filter(|w| was != Some(*w)) else { return };
        // The place of the dock with nothing open: a launcher that just closed gives the button back.
        let dock = self.dock();
        self.peek.hide();
        self.picked = false;
        self.sure = None;
        match what {
            Open::Launcher => {
                let face = self.launcher.face.take();
                self.launcher = Launcher::default();
                self.launcher.face = face;
                crate::person::look_again();
                self.find.clear();
                // The search catalog was prepared when the app list changed.
                if !self.find.catalogued(self.all.len()) { self.find_apps(); }
            }
            Open::Tools => self.asks = None,
            Open::Run => self.runbox = RunBox::default(),
            Open::Now => {
                self.now.month = Default::default();
                self.now.all = false;
                self.now.more.renew();
            }
            Open::Menu(i) => {
                self.reads(i);
                self.write(i);
            }
            Open::Desk(_, _, n) => self.desk.open(n),
            Open::Item(i) => {
                if let Some(item) = icons::items(&self.files, &self.all, &self.config, &self.grid()).get(i) {
                    self.action_id += 1;
                    self.action_key = item.key.to_string();
                    self.actions.clear();
                    self.action_images.clear();
                    self.asked.push(Asked::Actions(item.entry.start.clone(), self.action_id));
                }
            }
            _ => {}
        }
        let (from, to) = self.ends(&dock, what);
        if turns && let Some(i) = self.panels.iter().position(Panel::is_open) {
            let mut panel = self.panels.remove(i);
            self.panels.retain(|p| p.what != what);
            panel.become_one(what, to);
            return self.panels.push(panel);
        }
        // One that is still closing turns around.
        let panel = match self.panels.iter().position(|p| p.what == what) {
            Some(i) => {
                let mut panel = self.panels.remove(i);
                panel.turn(true, from);
                panel
            }
            None => Panel::new(what, from, to),
        };
        self.panels.push(panel);
    }

    /// Escape steps back inside the panel (password, list, all notifications, zoomed calendar) before closing it.
    pub fn back_in_panel(&mut self) -> bool {
        if self.opened() != Some(Open::Now) {
            return false;
        }
        if self.now.more.back() {
            self.now_fits();
            return true;
        }
        if self.now.all {
            self.now.all = false;
            return true;
        }
        false
    }

    /// The networks in reach were read.
    pub fn heard_wifi(&mut self) {
        let Some(nets) = crate::wifi::take() else { return };
        self.now.more.nets = nets;
        self.now_fits();
    }

    /// Paired Bluetooth devices were read.
    pub fn heard_bt(&mut self) {
        let Some(bt) = crate::bt::take() else { return };
        self.now.more.bt = bt;
        self.now_fits();
    }

    /// The speakers and the apps that sound were read.
    pub fn heard(&mut self) {
        let Some((sounds, faces)) = crate::sound::take() else { return };
        for (exe, i) in faces {
            if let Ok(p) = self.ui.paint.picture(i.width, i.height, &i.to_premultiplied_bgra()) {
                self.now.more.faces.insert(exe, p);
            }
        }
        self.now.more.faces.retain(|exe, _| sounds.apps.iter().any(|a| &a.exe == exe));
        self.now.more.sounds = sounds;
        self.now_fits();
    }

    /// Something else plays: the open panel makes room for it.
    pub fn plays(&mut self) {
        let Some((plays, cover)) = crate::media::take() else { return };
        self.now.plays = plays;
        if let Some(c) = cover {
            self.now.covered(&self.ui, c.as_ref());
        }
        self.now_fits();
    }

    /// The notifications dismissed since the last time.
    pub fn dismissed(&mut self) -> Vec<u32> {
        std::mem::take(&mut self.now.gone)
    }

    /// The app a notification came from; the notification is done with.
    pub fn opened_note(&mut self, id: u32) -> Option<String> {
        let at = self.now.notes.iter().position(|n| n.id == id)?;
        Some(self.now.notes.remove(at).from).filter(|f| !f.is_empty())
    }

    /// What apps told the user since.
    pub fn noted(&mut self) {
        let Some((notes, faces)) = crate::notes::take() else { return };
        self.now.room = self.ui.board.bounds().h;
        for (from, i) in faces.into_iter().filter(|f| !self.now.faces.contains_key(&f.0)).collect::<Vec<_>>() {
            if let Ok(p) = self.ui.paint.picture(i.width, i.height, &i.to_premultiplied_bgra()) {
                self.now.faces.insert(from, p);
            }
        }
        if self.now.notes != notes {
            self.now.notes = notes;
            self.now_fits();
        }
    }

    /// The open panel grows or shrinks to what it holds.
    /// Has what the app offers read, unless that was just done.
    fn reads(&mut self, i: usize) {
        let Some(app) = self.docked.get(i) else { return };
        if self.groups.contains_key(&app.path) { return; }
        let old = self.jumps.get(&app.path);
        if old.is_none_or(|j| j.0.elapsed().as_secs() > 15) {
            let was = old.map(|j| j.1.clone()).unwrap_or_default();
            self.asked.push(Asked::Jump(app.path.clone(), app.start.clone()));
            self.jumps.insert(app.path.clone(), (std::time::Instant::now(), was));
        }
    }

    fn write(&mut self, i: usize) {
        if let Some(app) = self.docked.get(i) {
            if self.groups.contains_key(&app.path) { return self.collection(i, app.path.clone(), 0); }
            self.sheet = menu::Sheet::of(app, open::count(&app.path), open::stands(&app.path), self.jumps.get(&app.path).map(|j| &j.1));
            if self.config.replacements.contains_key(&start_path(&app.start)) { self.sheet.restore_icon(); }
        }
    }

    /// What the apps offer was read: an open menu takes it in.
    pub fn jumped(&mut self) {
        for (path, jump) in crate::jump::take() {
            let new = self.jumps.get(&path).is_none_or(|j| j.1 != jump);
            self.jumps.insert(path.clone(), (std::time::Instant::now(), jump));
            if let Some(what @ Open::Menu(i)) = self.opened()
                && new
                && self.docked.get(i).is_some_and(|a| a.path == path)
            {
                self.write(i);
                let to = self.ends(&self.dock(), what).1;
                if let Some(p) = self.panels.last_mut() {
                    p.retarget(to);
                }
            }
        }
    }

    pub fn now_fits(&mut self) {
        let to = self.ends(&self.dock(), Open::Now).1;
        if let Some(p) = self.panels.iter_mut().find(|p| p.what == Open::Now && p.is_open()) {
            p.retarget(to);
        }
    }

    pub fn run_fits(&mut self) {
        let to = self.ends(&self.dock(), Open::Run).1;
        if let Some(p) = self.panels.iter_mut().find(|p| p.what == Open::Run && p.is_open()) {
            p.retarget(to);
        }
    }

    fn run_go(&mut self, go: runbox::Go) {
        match go {
            runbox::Go::Run(line, admin) => self.asked.push(Asked::RunLine(line, admin)),
            runbox::Go::Browse => {
                self.runbox.browsing = true;
                self.asked.push(Asked::RunBrowse);
            }
        }
    }

    pub fn run_got(&mut self, got: RunGot) {
        match got {
            RunGot::Offered(line, hints, icons) => {
                self.runbox.offered(&self.ui, &line, hints, icons);
                self.run_fits();
            }
            RunGot::Started(line, Ok(())) => {
                self.runbox.remember(&line);
                if self.opened() == Some(Open::Run) {
                    self.picked = true;
                    self.toggle(None);
                }
            }
            RunGot::Started(_, Err(why)) => {
                self.runbox.refused(&self.ui, why);
                self.run_fits();
            }
            RunGot::Picked(path) => {
                self.runbox.picked(path);
                self.run_fits();
            }
        }
    }

    pub fn tray_ready(&mut self, host: Option<&taskbar::tray::Tray>) {
        match host {
            Some(host) => self.tray.hosted(&self.ui, host),
            None => self.tray.ready(&self.ui),
        }
        if self.opened() == Some(Open::Tray) {
            let to = self.ends(&self.dock(), Open::Tray).1;
            if let Some(panel) = self.panels.last_mut() { panel.retarget(to); }
        }
    }

    /// All that can be done, in a menu that grows out of the row just clicked and lies over the one it
    /// is in, which stays.
    pub fn expand(&mut self, desktop: Option<u64>) -> u64 {
        let gn = desktop.unwrap_or_else(|| {
            self.action_id += 1;
            self.action_id
        });
        let at = self.ui.pointer.at.unwrap_or_else(|| self.ui.board.bounds().center());
        let name = match self.opened() {
            Some(Open::Launcher | Open::Menu(_)) => "More actions",
            _ => "Show more options",
        };
        let row = self.ui.clicked.get();
        let floor = self.panel_floor(&self.dock()) - ABOVE;
        self.extra.begin(&self.ui, gn, at, row, name, floor);
        if desktop.is_some() {
            self.about = None;
            self.extra.short.clear();
            self.extra.set(&self.ui, self.desk.root.clone());
        }
        gn
    }

    /// Whether this command of the desktop's menu pastes: then we do it, Windows would show its own
    /// window for it.
    pub fn pastes(&self, id: u32) -> bool {
        self.desk.verb(id).unwrap_or(&self.extra.verb).eq_ignore_ascii_case("paste")
    }

    /// The programs that can open what the menu is about, grown out of its row.
    pub fn open_with(&mut self, gn: u64) {
        let at = self.ui.pointer.at.unwrap_or_else(|| self.ui.board.bounds().center());
        let floor = self.panel_floor(&self.dock()) - ABOVE;
        self.extra.begin(&self.ui, gn, at, self.ui.clicked.get(), "Open with", floor);
    }

    /// The ways to pack, or to extract, what the menu is about, grown out of its row.
    pub fn zips(&mut self, archives: bool) {
        let at = self.ui.pointer.at.unwrap_or_else(|| self.ui.board.bounds().center());
        let floor = self.panel_floor(&self.dock()) - ABOVE;
        let (icon, name) = zip::row(archives);
        // A number none of Windows' menus has: nothing is waited for.
        self.extra.begin(&self.ui, 1 << 61, at, self.ui.clicked.get(), name, floor);
        self.extra.wears(icon);
        self.extra.short.clear();
        let row = |(i, (_, label, how)): (usize, &(ui::Icon, &str, zip::How))| ::menu::model::Entry { id: i as u32 + 1, label: (*label).into(), verb: format!("meniscus:{how:?}"), enabled: true, ..Default::default() };
        self.extra.set(&self.ui, zip::offers(archives).iter().enumerate().map(row).collect());
    }

    pub fn actions(&mut self, gn: u64, entries: Vec<::menu::model::Entry>) {
        if self.extra.is_open() && self.extra.gn == gn {
            self.extra.set(&self.ui, entries);
            return;
        }
        if gn != self.action_id { return; }
        let Some(what @ Open::Item(_)) = self.opened() else { return };
        self.action_images = entries.iter().filter_map(|e| {
            let (w, h, pixels) = e.bitmap.as_ref()?;
            Some((e.id, self.ui.paint.picture(*w, *h, pixels).ok()?))
        }).collect();
        self.actions = entries;
        let to = self.ends(&self.dock(), what).1;
        if let Some(panel) = self.panels.last_mut() {
            panel.retarget(to);
        }
    }

    fn commands(&self, item: &icons::Item) -> &[::menu::model::Entry] {
        if item.key == self.action_key { &self.actions } else { &[] }
    }

    pub fn typed(&mut self, c: char) {
        if self.opened() == Some(Open::Run) {
            self.runbox.typed(c);
            self.run_fits();
            return;
        }
        if self.opened() == Some(Open::Now) && self.now.more.typed(c) {
            return;
        }
        self.extra.close();
        self.icons.typed(c);
        if self.opened() == Some(Open::Launcher) {
            self.launcher.typed(c);
            self.find.ask(&self.launcher.query, &self.config);
        }
    }

    /// What currencies are worth is known now.
    pub fn rates_came(&mut self) {
        if self.find.wants_rates() {
            self.find.ask(&self.launcher.query, &self.config);
        }
    }

    /// The files of the search came.
    pub fn found_files(&mut self) {
        self.find.ready(&self.ui, self.launcher.chosen_apart());
    }

    /// A key that is no letter: whether a text box took it.
    pub fn key(&mut self, k: windows::Win32::UI::Input::KeyboardAndMouse::VIRTUAL_KEY) -> bool {
        use crate::field::held;
        use windows::Win32::UI::Input::KeyboardAndMouse::VK_SHIFT;
        if self.opened() == Some(Open::Run) {
            let took = self.runbox.key(k, crate::field::ctrl(), held(VK_SHIFT));
            if took {
                self.run_fits();
            }
            return took;
        }
        if self.opened() == Some(Open::Now) && self.now.more.key(k, crate::field::ctrl(), held(VK_SHIFT)) {
            return true;
        }
        if self.opened() != Some(Open::Launcher) || !self.launcher.key(k) {
            return false;
        }
        self.find.ask(&self.launcher.query, &self.config);
        true
    }

    /// Enter answers the question that is open, or starts what is chosen in the launcher.
    pub fn enter(&mut self) {
        if self.opened() == Some(Open::Run) {
            use crate::field::held;
            use windows::Win32::UI::Input::KeyboardAndMouse::VK_SHIFT;
            if let Some(go) = self.runbox.enter(crate::field::ctrl() && held(VK_SHIFT)) {
                self.run_go(go);
            }
            return;
        }
        if self.opened() == Some(Open::Now) && self.now.more.key(windows::Win32::UI::Input::KeyboardAndMouse::VK_RETURN, false, false) {
            return;
        }
        if let Some(Open::Item(_) | Open::Menu(_)) = self.opened()
            && let Some(sure) = &mut self.sure
        {
            if sure.enter() == Some(true) {
                self.asked.push(Asked::File(File::EmptyNow, Vec::new()));
            }
            return self.toggle(None);
        }
        if self.opened() == Some(Open::Launcher)
            && let Some(go) = self.launcher.chosen(&self.all, &self.find, &self.config)
        {
            let closes = go.closes();
            self.go(go);
            if closes {
                self.picked = true;
                self.toggle(None);
            }
        }
    }

    pub fn arrow(&mut self, by: (isize, isize)) {
        if self.opened() == Some(Open::Launcher) {
            self.launcher.arrow(by, &self.all, &self.find, &self.config);
        }
    }

    /// Win+T: puts the keyboard ring on the dock apps and advances through them.
    pub fn focus_dock_apps(&mut self) {
        if self.docked.is_empty() {
            return;
        }
        self.toggle(None);
        self.away = false;
        self.dock_focus = Some(match self.dock_focus {
            Some(DockFocus::App(i)) => DockFocus::App((i + 1) % self.docked.len()),
            _ => DockFocus::App(0),
        });
    }

    /// Win+B: puts the keyboard ring on the dock corner (tray/status).
    pub fn focus_dock_corner(&mut self) {
        self.toggle(None);
        self.away = false;
        // With all of it off, the ring goes to the apps.
        let to = if self.dock().cornered() { DockFocus::Corner } else { DockFocus::App(0) };
        self.dock_focus = (self.dock_focus != Some(to)).then_some(to);
    }

    fn keyboard_button(&mut self) {
        if !self.config.corner[crate::config::OSK] { return; }
        self.toggle(None);
        self.asked.push(Asked::Keyboard);
    }

    /// Handles keys while the dock ring is active.
    pub fn dock_focus_key(&mut self, k: windows::Win32::UI::Input::KeyboardAndMouse::VIRTUAL_KEY) -> bool {
        use windows::Win32::UI::Input::KeyboardAndMouse::*;
        let Some(at) = self.dock_focus else { return false };
        let n = self.docked.len();
        let cornered = self.dock().cornered();
        let keyboard = self.config.corner[crate::config::OSK];
        let shift = crate::field::held(VK_SHIFT);
        match k {
            VK_ESCAPE => self.dock_focus = None,
            VK_RIGHT | VK_DOWN if n > 0 => {
                self.dock_focus = Some(match at {
                    DockFocus::App(i) if i + 1 < n => DockFocus::App(i + 1),
                    DockFocus::App(_) if keyboard => DockFocus::Keyboard,
                    DockFocus::Keyboard if cornered => DockFocus::Corner,
                    DockFocus::App(_) if cornered => DockFocus::Corner,
                    _ => DockFocus::App(0),
                });
            }
            VK_LEFT | VK_UP if n > 0 => {
                self.dock_focus = Some(match at {
                    DockFocus::App(0) if cornered => DockFocus::Corner,
                    DockFocus::App(0) => DockFocus::App(n - 1),
                    DockFocus::App(i) => DockFocus::App(i - 1),
                    DockFocus::Corner if keyboard => DockFocus::Keyboard,
                    DockFocus::Corner | DockFocus::Keyboard => DockFocus::App(n - 1),
                });
            }
            VK_RETURN | VK_SPACE => {
                self.dock_focus = None;
                match at {
                    DockFocus::App(i) if i < n => self.app(i),
                    DockFocus::Keyboard => self.keyboard_button(),
                    DockFocus::Corner => {
                        self.toggle(Some(Open::Tray));
                        if self.opened() == Some(Open::Tray) {
                            self.asked.push(Asked::Tray);
                        }
                    }
                    _ => {}
                }
            }
            VK_APPS => {
                self.dock_focus = None;
                match at {
                    DockFocus::App(i) if i < n => self.toggle(Some(Open::Menu(i))),
                    DockFocus::Corner => self.toggle(Some(Open::Now)),
                    _ => {}
                }
            }
            VK_F10 if shift => {
                self.dock_focus = None;
                match at {
                    DockFocus::App(i) if i < n => self.toggle(Some(Open::Menu(i))),
                    DockFocus::Corner => self.toggle(Some(Open::Now)),
                    _ => {}
                }
            }
            _ => return false,
        }
        true
    }

    /// Opens or closes the Run box.
    pub fn run(&mut self) {
        self.toggle(Some(Open::Run));
    }

    pub fn wheel(&mut self, notches: f32) {
        self.peek.hide();
        if self.extra.is_open() {
            return self.extra.wheel(self.ui.pointer.at, notches);
        }
        // Over the loudspeaker it turns the sound, in the panel's calendar the months.
        let dock = self.dock();
        if self.opened().is_none() && self.ui.over(dock.sound()) && let Some((v, _)) = self.state.sound {
            self.asked.push(Asked::Now(Ask::Level((v + notches * 0.02).clamp(0.0, 1.0))));
        }
        if self.opened() == Some(Open::Now) {
            if !self.now.more.wheel(notches) && !self.now.wheel(&self.ui, notches) {
                self.now.month.wheel(&self.ui, notches);
            }
        }
        if self.opened() == Some(Open::Launcher) {
            self.launcher.turn(-notches.signum() as isize, &self.all, &self.find, &self.config);
        }
    }

    pub fn dock(&self) -> Dock {
        let mut dock = self.dock_at_rest();
        // Only where the button is the panel now.
        if self.panels.last().is_some_and(|p| p.is_open() && !p.leaves_it() && matches!(p.what, Open::Launcher | Open::Tools | Open::Run)) {
            dock.close_up(&self.config);
        }
        if self.away {
            let (down, up) = (self.ui.board.bounds().bottom() - dock.apps.y + 40.0, dock.apps.bottom() + 40.0);
            for r in [&mut dock.launcher, &mut dock.apps, &mut dock.now] {
                match dock.edge {
                    1 => r.x -= r.w + 48.0,
                    2 => r.x += r.w + 48.0,
                    dock::TOP => r.y -= up,
                    _ => r.y += down,
                }
            }
        }
        dock
    }

    fn dock_at_rest(&self) -> Dock {
        Dock::place(self.ui.board.bounds(), self.docked.len(), &self.config, &self.state)
    }

    /// Whether nobody needs the dock now: one that hides may go.
    pub fn idle(&self) -> bool {
        !(self.config.hides && self.on_edge(self.ui.pointer.at)) && self.opened().is_none() && !self.peek.shown() && self.tug.is_none() && !self.landing() && !self.near_dock(self.ui.pointer.at) && !self.docked.iter().any(|a| a.calls)
    }

    /// Whether the pointer is at the screen's edge, where it calls a hidden dock.
    pub fn on_edge(&self, at: Option<Point>) -> bool {
        let b = self.ui.board.bounds();
        at.is_some_and(|p| match self.config.edge {
            1 => p.x <= EDGE + 1.0,
            2 => p.x >= b.right() - EDGE - 1.0,
            dock::TOP => p.y <= EDGE + 1.0,
            _ => p.y >= b.bottom() - EDGE - 1.0,
        })
    }

    /// The drop a panel comes from, and its place once open: on whole pixels, where words and icons are sharp.
    pub fn ends(&self, dock: &Dock, what: Open) -> (Rect, Rect) {
        let s = self.ui.board.scale;
        let whole = |v: f32| (v * s).round() / s;
        let (from, to) = self.between(dock, what);
        (from, Rect::new(whole(to.x), whole(to.y), whole(to.w), whole(to.h)))
    }

    fn panel_floor(&self, dock: &Dock) -> f32 {
        if dock.edge == 0 { dock.apps.y } else { self.ui.board.bounds().bottom() }
    }

    fn between(&self, dock: &Dock, what: Open) -> (Rect, Rect) {
        let floor = self.panel_floor(&dock) - ABOVE;
        // Below a dock at the top.
        let roof = if dock.edge == dock::TOP { dock.apps.bottom() + ABOVE } else { 12.0 };
        let panel = |x: f32, w: f32, h: f32| {
            let room = self.ui.board.bounds();
            if !dock::lies(dock.edge) {
                let x = if dock.edge == 1 { dock.apps.right() + 16.0 } else { dock.apps.x - w - 16.0 };
                let cy = match what {
                    Open::Menu(i) => dock.cell(i).center().y,
                    Open::Launcher | Open::Tools => dock.launcher.center().y,
                    Open::Tray if dock.tray().shorter() > 1.0 => dock.tray().center().y,
                    _ => dock.now.center().y,
                };
                return Rect::new(x.clamp(12.0, (room.right() - w - 12.0).max(12.0)), (cy - h / 2.0).clamp(12.0, (floor - h).max(12.0)), w, h);
            }
            Rect::new(x.clamp(12.0, (room.right() - w - 12.0).max(12.0)), if dock.edge == dock::TOP { roof } else { (floor - h).max(12.0) }, w, h)
        };
        match what {
            Open::Desk(x, y, _) => {
                let (at, h, room) = (point(x as f32, y as f32), self.desk.height(), self.ui.board.bounds());
                // Down and to the right of the pointer, the other way where there is no room.
                let w = self.desk.wide(&self.ui);
                let left = if at.x + w + 12.0 > room.right() { at.x - w } else { at.x };
                let top = if at.y + h + 12.0 > floor { at.y - h } else { at.y };
                let top = top.clamp(roof, (floor - h).max(roof));
                (Rect::around(at, 14.0, 14.0), Rect::new(left.max(12.0), top, w, h))
            }
            Open::Item(i) => {
                let grid = self.grid();
                let items = icons::items(&self.files, &self.all, &self.config, &grid);
                let Some(item) = items.get(i) else { return (Rect::new(0.0, 0.0, 8.0, 8.0), Rect::new(0.0, 0.0, menu::W, 100.0)) };
                let rows = icons::rows(item, false, zip::archives(&self.group(item.key)), self.commands(item));
                let from = Icons::face(&grid, item);
                let (w, h) = match self.sure.as_ref().filter(|_| self.opened() == Some(what)) {
                    Some(sure) => sure.size(&self.ui),
                    None => (menu::item_wide(&self.ui, &rows), menu::item_height(&rows)),
                };
                let room = self.ui.board.bounds();
                let y = (from.y - 12.0).clamp(roof, (floor - h).max(roof));
                (from, Rect::new((from.x - 12.0).clamp(12.0, room.right() - w - 12.0), y, w, h))
            }
            Open::Tray => {
                // With its arrow not shown it grows out of the corner itself.
                let anchor = if dock.tray().shorter() > 1.0 { dock.tray().center() } else { dock.now.center() };
                (Rect::around(anchor, 28.0, 28.0), panel(anchor.x - crate::tray::WIDTH / 2.0, crate::tray::WIDTH, self.tray.height()))
            }
            Open::Launcher => {
                let room = self.ui.board.bounds();
                let (w, h) = launcher::Geo::of(&self.config, (room.w - 24.0, floor - roof)).size();
                let x = if self.config.left { dock.launcher.x.min(dock.apps.x) } else { (self.ui.board.bounds().w - w) / 2.0 };
                (dock.launcher, panel(x, w, h))
            }
            Open::Tools => (dock.launcher, panel(dock.launcher.x, menu::ITEM_W, menu::tools_height())),
            // Over the middle of the dock, as the launcher is.
            Open::Run => {
                let x = if self.config.left { dock.launcher.x.min(dock.apps.x) } else { (self.ui.board.bounds().w - runbox::WIDTH) / 2.0 };
                (dock.launcher, panel(x, runbox::WIDTH, self.runbox.height()))
            }
            // Without a corner it comes out of the place where that was.
            Open::Now if !dock.cornered() => (Rect::around(dock.now.center(), 28.0, 28.0), panel(dock.now.right() + dock.apps.h / 2.0 - now::W, now::W, self.now.height())),
            Open::Now => (dock.now, panel(dock.now.right() - now::W, now::W, self.now.height())),
            Open::Menu(i) => {
                let cell = dock.cell(i);
                let drop = self.docked.get(i).map_or_else(|| dock.icon(i, 0.0), |a| dock.icon(i, dock::up(&self.ui, dock, a, i)));
                let asks = self.sure.as_ref().filter(|_| self.opened() == Some(what));
                let (w, h) = asks.map_or_else(|| (self.sheet.wide(&self.ui), self.sheet.height()), |sure| sure.size(&self.ui));
                (drop, panel(cell.center().x - w / 2.0, w, h))
            }
        }
    }

    /// Where the thing behind this key lies: of an app its program, not the shortcut to it.
    fn home_of(&self, k: &str) -> Option<String> {
        let app = self.all.iter().find(|a| key(&a.start) == k).map(|a| a.path.clone());
        [app.unwrap_or_default(), k.to_string()].into_iter().find(|p| std::path::Path::new(p).exists())
    }

    /// What was picked of all that can be done. True when that was the end of it.
    fn does(&mut self, ask: Asked) -> bool {
        if matches!(ask, Asked::Sub(..)) {
            self.asked.push(ask);
            return false;
        }
        // What we do ourselves, and on the spot.
        let own = matches!(ask, Asked::Command(..)).then(|| self.extra.verb.to_ascii_lowercase()).unwrap_or_default();
        let desk = !matches!(self.opened(), Some(Open::Launcher | Open::Menu(_)));
        // The bin is emptied with our question, not Windows'.
        if let (Some(what @ Open::Item(_)), "empty") = (self.opened(), own.as_str())
            && self.about.as_deref() == Some(crate::art::BIN)
        {
            self.extra.close();
            self.ask_empty(what);
            return false;
        }
        match (self.about.clone(), own.as_str()) {
            (Some(k), "rename") if desk => self.asked.push(Asked::Rename(k)),
            (Some(k), "delete") if desk || std::path::Path::new(&k).exists() => self.delete(k),
            (Some(k), "paste") if std::path::Path::new(&k).is_dir() => self.asked.push(Asked::File(File::Paste(k), Vec::new())),
            (Some(k), own) if let Some(how) = zip::said(own) => zip::run(self.group(&k), how, crate::busy::post(), false),
            (Some(k), "meniscus:extract") => zip::run(self.group(&k), zip::How::Folder, crate::busy::post(), false),
            (Some(k), "cut" | "copy") if desk => {
                let what = if own == "cut" { File::Cut } else { File::Copy };
                self.asked.push(Asked::File(what, self.group(&k)));
            }
            (Some(k), "edit") if crate::notepad::instead(&k) => self.group(&k).iter().filter(|k| crate::notepad::instead(k)).for_each(|k| crate::notepad::open(k)),
            // Folders open in our Files.
            (Some(k), "explore" | "opencontaining" | "openfilelocation") if self.home_of(&k).is_some() => open::reveal(&self.home_of(&k).unwrap_or(k)),
            (Some(k), "open" | "opennewwindow" | "opennewtab" | "opennewprocess") if std::path::Path::new(&k).is_dir() => open::start(&Start::Path(k)),
            _ => self.asked.push(ask),
        }
        true
    }

    /// Does what was picked in the launcher.
    fn go(&mut self, go: Go) {
        match go {
            Go::Scope(scope) => {
                self.find.scope = scope;
                self.find.ask(&self.launcher.query, &self.config);
                self.ui.go_on(true);
            }
            Go::Place(i, Some(p)) if inside(p, self.dock().apps) => {
                self.config.set_docked(crate::art::dock_key(&self.all[i].start), true);
                self.asked.push(Asked::Save);
            }
            Go::Dock(path, keep) => {
                self.config.set_docked(path, keep);
                self.asked.push(Asked::Save);
            }
            Go::More(i) => {
                self.about = Some(key(&self.all[i].start).into());
                self.asked.push(Asked::Actions(self.all[i].start.clone(), 0));
            }
            Go::MoreOf(path) => {
                self.about = Some(path.clone());
                self.asked.push(Asked::Actions(Start::Path(path), 0));
            }
            Go::Reveal(path) => open::reveal(&path),
            Go::With(path) => self.asked.push(Asked::With(path)),
            Go::Files(what, path) => self.asked.push(Asked::File(what, vec![path])),
            Go::Zip(how, path) => zip::run(vec![path], how, crate::busy::post(), true),
            Go::App(i) => self.launch(i),
            Go::Row(i) => self.asked.extend(self.find.rows.get(i).map(|r| found(&r.act))),
            Go::Copy(s) => self.asked.push(Asked::Found(crate::find::Act::Copy(s))),
            Go::Uninstall(what) => self.asked.push(Asked::Uninstall(what)),
            Go::EmptyBin => self.asked.push(Asked::File(File::EmptyNow, Vec::new())),
            Go::Pins(pins) => {
                self.config.pins = Some(pins);
                self.asked.push(Asked::Save);
            }
            Go::PinsAndFolders(pins, folders) => {
                self.config.pins = Some(pins);
                self.config.pin_folders = folders;
                self.asked.push(Asked::Save);
            }
            Go::Place(i, at) => self.put(i, Some(at)),
            Go::Unplace(i) => self.put(i, None),
            Go::Settings => self.asked.push(Asked::Settings),
            Go::Me => open::start(&Start::Path("ms-settings:yourinfo".into())),
            Go::Power(p) => self.asked.push(Asked::Power(p)),
        }
    }

    /// Draws what a panel holds at `at`. True once it did its work and may close.
    fn contents(&mut self, what: Open, at: Rect) -> bool {
        match what {
            Open::Desk(x, y, n) => {
                let picked = self.desk.draw(&self.ui, at, n);
                self.asked.extend(picked.map(|p| Asked::Desk(p, point(x as f32, y as f32))));
                picked.is_some_and(|p| p != deskmenu::Pick::More)
            }
            Open::Item(_) | Open::Menu(_) if self.sure.is_some() && self.opened() == Some(what) => {
                let seen = self.ui.spring_from(ui::id("sure"), 0, 0.0, 1.0, 0.24, 1.0).clamp(0.0, 1.0);
                let picked = self.sure.as_mut().and_then(|s| s.within(&self.ui, at, seen));
                if picked == Some(true) {
                    self.asked.push(Asked::File(File::EmptyNow, Vec::new()));
                }
                picked.is_some()
            }
            Open::Item(i) => {
                let grid = self.grid();
                let items = icons::items(&self.files, &self.all, &self.config, &grid);
                let Some(item) = items.get(i) else { return true };
                let pinned = self.config.pins.iter().flatten().any(|p| p == item.key);
                let rows = icons::rows(item, pinned, zip::archives(&self.group(item.key)), self.commands(item));
                let picked = menu::item(&self.ui, at, item.entry, &self.action_images, &rows);
                let (k, start) = (item.key.to_string(), item.entry.start.clone());
                match picked {
                    Some(icons::Pick::Open) => open::start(&start),
                    Some(icons::Pick::Pin) => self.pin(&k),
                    Some(icons::Pick::Remove) => {
                        self.config.placed.retain(|p| !(p.app && p.key == k));
                        self.asked.push(Asked::Save);
                    }
                    Some(icons::Pick::Shell(id)) => self.asked.push(Asked::Command(self.action_id, id)),
                    Some(icons::Pick::More) => {
                        self.extra.short = rows.acts().map(|a| a.name.to_lowercase()).collect();
                        self.about = Some(k.clone());
                        self.asked.push(Asked::Actions(start, 0));
                    }
                    Some(icons::Pick::Folder) => open::reveal(&k),
                    Some(icons::Pick::Path) => self.asked.push(Asked::File(File::Names, self.group(&k))),
                    Some(icons::Pick::With) => self.asked.push(Asked::With(k.clone())),
                    Some(icons::Pick::Rename) => self.asked.push(Asked::Rename(k.clone())),
                    Some(icons::Pick::Cut) => self.asked.push(Asked::File(File::Cut, self.group(&k))),
                    Some(icons::Pick::Copy) => self.asked.push(Asked::File(File::Copy, self.group(&k))),
                    Some(icons::Pick::Empty) => self.ask_empty(what),
                    Some(icons::Pick::Zips(archives)) => {
                        self.about = Some(k.clone());
                        self.zips(archives);
                    }
                    Some(icons::Pick::Delete) => self.delete(k.clone()),
                    None => {}
                }
                picked.is_some_and(|p| !matches!(p, icons::Pick::More | icons::Pick::With | icons::Pick::Zips(_) | icons::Pick::Empty))
            }
            Open::Launcher => {
                if let Some((file, i)) = crate::person::face(self.launcher.face.as_ref().map_or("", |f| f.0.as_str())) {
                    self.launcher.face = self.ui.paint.picture(i.width, i.height, &i.to_premultiplied_bgra()).ok().map(|p| (file, p));
                }
                let picked = self.launcher.draw(&self.ui, at, &self.all, &self.find, &self.user, &self.config, &self.docked);
                if !self.ui.flat.get() && self.ui.pointer.released
                    && let Some((path, from)) = self.launcher.drag_file.take()
                    && let Some(at) = self.ui.pointer.at
                    && (at.x - from.x).hypot(at.y - from.y) > 8.0 && inside(at, self.dock().apps) {
                    self.go(Go::Dock(path, true));
                    return true;
                }
                let closes = picked.as_ref().is_some_and(Go::closes);
                if let Some(go) = picked {
                    self.go(go);
                }
                closes
            }
            Open::Tools => {
                let picked = menu::tools(&self.ui, at, &mut self.asks);
                // The menu itself turns into the box: it does not close first.
                if picked == Some(menu::Tool::Run) {
                    self.asked.push(Asked::Tool(menu::Tool::Run));
                    return false;
                }
                self.asked.extend(picked.map(Asked::Tool));
                picked.is_some()
            }
            Open::Run => {
                let was = self.runbox.height();
                if let Some(go) = self.runbox.draw(&self.ui, at) {
                    self.run_go(go);
                }
                if self.runbox.height() != was {
                    self.run_fits();
                }
                false
            }
            Open::Tray => {
                let Some((target, right)) = self.tray.draw(&self.ui, at) else { return false };
                let stays = target.stays(right);
                self.asked.push(Asked::TrayClick(target, right));
                !stays
            }
            Open::Now => {
                let was = self.now.height();
                let ask = self.now.draw(&self.ui, at, (&self.clock[2], &self.clock[3]), &self.state.shown(&self.config));
                if let Some(Ask::All(all)) = ask {
                    self.now.spread(&self.ui, all);
                }
                if self.now.height() != was {
                    self.now_fits();
                }
                self.asked.extend(ask.map(Asked::Now));
                if let Some(Ask::Drop(what)) = ask {
                    let (gone, left) = std::mem::take(&mut self.now.notes).into_iter().partition(|n| what.is_none_or(|w| w == n.id));
                    self.now.notes = left;
                    self.now.gone.extend(gone.iter().map(|n: &crate::notes::Note| n.id));
                    self.now_fits();
                }
                if let Some(Ask::DropStack(id)) = ask
                    && let Some(app_key) = self.now.notes.iter().find(|n| n.id == id).map(|n| if n.from.is_empty() { n.app.clone() } else { n.from.clone() })
                {
                    let (gone, left) = std::mem::take(&mut self.now.notes).into_iter().partition(|n| (if n.from.is_empty() { &n.app } else { &n.from }) == &app_key);
                    self.now.notes = left;
                    if self.now.expanded.as_deref() == Some(app_key.as_str()) {
                        self.now.expanded = None;
                    }
                    self.now.gone.extend(gone.iter().map(|n: &crate::notes::Note| n.id));
                    self.now_fits();
                }
                matches!(ask, Some(Ask::Settings | Ask::Note(_)))
            }
            Open::Menu(i) => {
                let Some(app) = self.docked.get(i) else { return true };
                let picked = self.sheet.draw(&self.ui, at, app);
                match picked {
                    Some(Pick::Open) if app.path == crate::art::BIN => crate::files::open(&[crate::art::BIN.into()]),
                    Some(Pick::Open) => open::start(&app.start),
                    Some(Pick::Empty) => {
                        self.ask_empty(what);
                        return false;
                    }
                    Some(Pick::More) => {
                        self.extra.short = self.sheet.names();
                        self.about = Some(start_path(&app.start));
                        self.asked.push(Asked::Actions(app.start.clone(), 0));
                    }
                    Some(Pick::Folder) => open::reveal(&start_path(&app.start)),
                    Some(Pick::Snap) => {
                        self.sheet.split = Some(self.config.split);
                        let to = self.ends(&self.dock(), what).1;
                        if let Some(p) = self.panels.last_mut() { p.retarget(to); }
                        self.ui.go_on(true);
                        return false;
                    }
                    Some(Pick::Zone(layout, zone)) => crate::snap::apply(&app.path, layout, zone, &self.config),
                    Some(Pick::Page(page)) => {
                        self.collection(i, self.browsing.clone(), page);
                        return false;
                    }
                    Some(Pick::Member(n)) => {
                        if let Some(a) = self.groups.get(&self.browsing).and_then(|g| g.get(n)) {
                            if self.groups.contains_key(&a.path) {
                                self.collection(i, a.path.clone(), 0);
                                return false;
                            }
                            if !a.running || !open::show(&a.path) { open::start(&a.start); }
                        }
                    }
                    Some(Pick::Ungroup) => {
                        self.config.stacks.retain(|g| crate::config::folder_key(&g.id) != self.browsing);
                        self.asked.push(Asked::Save);
                    }
                    Some(Pick::ChangeIcon) => crate::preferences::ask("icon", &start_path(&app.start)),
                    Some(Pick::RestoreIcon) => {
                        self.config.replacements.remove(&start_path(&app.start));
                        self.asked.push(Asked::Save);
                    }
                    Some(Pick::Keep) => {
                        let k = start_path(&app.start);
                        self.config.set_docked(k, true);
                        self.docked[i].kept = true;
                        self.asked.push(Asked::Save);
                    }
                    Some(Pick::Drop) => {
                        let k = start_path(&app.start);
                        self.config.set_docked(k, false);
                        if app.running {
                            self.docked[i].kept = false;
                        } else {
                            self.gone = Some(i);
                        }
                        self.asked.push(Asked::Save);
                    }
                    Some(Pick::Show) => drop(open::show(&app.path)),
                    Some(Pick::Minimize) => open::minimize(&app.path),
                    Some(Pick::Close) => open::close(&app.path),
                    Some(Pick::End) => open::end(&app.path, &self.docked.iter().map(|a| a.path.clone()).collect::<Vec<_>>()),
                    Some(Pick::Admin) => open::admin(&app.path),
                    Some(p @ (Pick::Task(n) | Pick::Last(n))) => {
                        let of = self.jumps.get(&app.path).map(|j| if matches!(p, Pick::Task(_)) { &j.1.tasks } else { &j.1.last });
                        if let Some(way) = of.and_then(|w| w.get(n)) {
                            crate::jump::go(way, &app.start);
                        }
                    }
                    None => {}
                }
                picked.is_some_and(|p| p != Pick::More)
            }
        }
    }

    /// The lists over the panel of now, whether it moves or not.
    fn lists(&mut self, i: usize) {
        self.ui.covered.set(self.extra.is_open().then(|| self.ui.board.bounds()));
        let was = self.now.height();
        let ask = self.now.lists(&self.ui, &self.panels[i]);
        self.asked.extend(ask.map(Asked::Now));
        match self.now.more.wish.take() {
            Some(Wish::Nearby) => {
                self.config.nearby = true;
                self.asked.push(Asked::Save);
            }
            Some(Wish::Location) => self.asked.push(Asked::Tool(menu::Tool::Location)),
            None => {}
        }
        if self.now.height() != was {
            self.now_fits();
        }
    }

    /// One frame, `dt` seconds after the last one. True when another one is needed.
    pub fn frame(&mut self, dt: f32) -> Result<bool> {
        if let Some(i) = self.gone.take_if(|i| *i < self.docked.len()) {
            self.docked.remove(i);
        }
        if !self.leaving.is_empty() && self.opened().is_none() {
            let away = std::mem::take(&mut self.leaving);
            self.files.retain(|f| !away.iter().any(|a| a == key(&f.start)));
        }
        lap("");
        self.ui.advance(dt);
        self.away &= self.config.hides && self.opened().is_none() && !self.docked.iter().any(|a| a.calls);
        self.desk.show_icons = self.config.show_icons;
        self.desk.lock_bin = self.config.lock_bin;
        self.desk.sort = self.config.sort;
        (self.desk.icons, self.desk.arrange) = (self.config.icons, self.config.arrange);
        self.now.more.nearby = self.config.nearby;
        if std::mem::replace(&mut self.now.shows, self.config.panel) != self.config.panel {
            self.now_fits();
        }
        let down = if self.config.hides { self.config.slide() } else { 0.3 };
        // The apps close up once the glass that comes out from beside them has risen over them.
        let goal = if self.panels.iter().any(Panel::leaves) { self.dock_at_rest() } else { self.dock() };
        let dock = Dock::gliding(&self.ui, &goal, down, goal.deep() + 40.0);
        self.ui.beside.set(match dock.edge {
            e if dock::lies(e) => None,
            _ => Some((dock.apps.x, dock.apps.right())),
        });
        self.live_dock = Some([dock.launcher, dock.apps, dock.now]);
        let step = self.ui.dt();
        for i in 0..self.panels.len() {
            let what = self.panels[i].what;
            if self.panels[i].moving() && matches!(what, Open::Launcher | Open::Tools | Open::Run | Open::Now | Open::Tray | Open::Menu(_)) {
                let home = self.ends(&dock, what).0;
                self.panels[i].follow(home);
            }
        }
        for panel in &mut self.panels {
            panel.step(step, self.ui.still);
        }
        self.panels.retain(Panel::shown);
        for i in 0..self.panels.len() {
            if !self.panels[i].moving()
                && let Open::Desk(_, _, n) = self.panels[i].what
            {
                let goal = self.ends(&dock, self.panels[i].what).1;
                let key = ui::id(("desk-box", n));
                let was = self.panels[i].place();
                let (y, h) = (self.ui.spring_from(key, 0, was.y, goal.y, 0.34, 0.86), self.ui.spring_from(key, 1, was.h, goal.h, 0.34, 0.86));
                self.panels[i].reshape(Rect { y, h, ..goal });
            }
        }
        if (self.ui.pointer.pressed || self.ui.pointer.menu) && self.ui.pointer.at.is_some_and(|p| self.icons.pressed_beside(p)) {
            self.end_name(true);
        }
        let (tug, dropped) = if self.desktop_only { (None, false) } else { self.tug(&dock) };
        let quiet = self.opened().is_some() || !self.config.peek || self.band.is_some() || tug.is_some();
        let on = dock::under(&self.ui, &dock, self.docked.len()).map(|i| (i, dock.cell(i).center().x));
        if let Some((i, _)) = on {
            self.reads(i);
        }
        self.peek.step(&mut self.ui, &self.docked, on, dock.floor(&self.config), quiet, &dock)?;

        // While the dock stands alone its strip is all that is drawn, and all of the picture behind it that is needed.
        if self.low().is_none() || tug.is_some() || self.low_down.is_none() {
            self.unfold();
        }
        let photo = self.backdrop.as_ref().or(self.low_down.as_ref().map(Low::foot)).filter(|_| self.dock_only);
        if let Some(under) = photo.or(self.wall.as_ref().map(|w| &w.0)) {
            let panels = self.panels.iter().map(|p| Who::Panel(p.what).key());
            self.ui.look(under, self.shot, panels.chain((!self.desktop_only).then(|| Who::Dock.key())));
        }

        // What the moving panels carry is drawn anew each frame, so that it feels the pointer from
        // the first one on.
        let mut done = false;
        for i in 0..self.panels.len() {
            if let Some((what, r)) = self.panels[i].before() {
                self.ui.asleep.set(true);
                self.stand_on_panel(i);
                let rows = self.rows(what, r, Rect::new(0.0, 0.0, r.w, r.h), None);
                self.panels[i].remember(rows.ok().map(|r| r.0));
            }
            // A closing panel no longer takes input. Reuse its two textures until it lands.
            if self.panels[i].moving() && (self.panels[i].is_open() || self.panels[i].bare()) {
                self.stand_on_panel(i);
                let calm = self.calm(i);
                if calm.is_none() || self.panels[i].bare() || self.panels[i].calm != calm {
                    self.ui.moved();
                    let (faces, picked) = self.faces(i)?;
                    let rests = !self.ui.moved();
                    self.panels[i].carries(Some(faces));
                    self.panels[i].calm = calm.filter(|_| rests && !picked);
                    done |= picked;
                }
                self.ui.go_on(true);
            }
        }

        self.keep_contents();
        lap("faces");
        lap("beside");
        self.ui.stand_free();
        let grid = self.grid();
        let show_items = !self.dock_only && (!self.desktop_only || self.desktop_icons);
        let items = if show_items { icons::items(&self.files, &self.all, &self.config, &grid) } else { Vec::new() };
        if show_items {
            self.icons.prepare(&self.ui, &grid, &items);
        }
        let there = self.panels.last().is_some_and(|p| p.is_open() && p.what == Open::Launcher);
        self.launcher.step(&mut self.ui, there);
        self.ui.board.only(if self.dock_only { self.high() } else { 0 });
        self.ui.begin();
        let Some(hung) = self.wall.clone() else {
            self.ui.end()?;
            return Ok(false);
        };
        let (wall, sharp) = (&hung.0, &hung.1);
        let photo = self.backdrop.as_ref().or(self.low_down.as_ref().map(Low::foot));
        let under = if self.dock_only { photo.unwrap_or(wall) } else { wall };
        if !self.dock_only {
            self.ui.paint.image(self.ui.board.bounds(), sharp, 1.0);
        }

        let open = self.opened();
        // The open panel takes the pointer; a press beside it closes it.
        let top = self.panels.last().filter(|p| p.is_open()).map(|p| match p.what {
            Open::Desk(_, _, n) => self
                .desk
                .side(n)
                .filter(|r| self.ui.pointer.at.is_some_and(|p| inside(p, *r)))
                .unwrap_or_else(|| p.cover()),
            _ => p.cover(),
        });
        let top = self.ui.pointer.at.and_then(|at| self.extra.over(at)).or(top);
        self.ui.covered.set(top.or(self.peek.shown().then(|| self.peek.place())));
        // What lies on the desktop, and the box around it.
        let lying = if self.dock_only {
            None
        } else {
            // The mouse can report thousands of moves per second. Reuse the last painted grid.
            self.icon_hits.clear();
            self.icon_hits.extend(items.iter().map(|i| grid.rect(i.cell()).grown(-3.0)));
            let on_item = self.ui.pointer.at.is_some_and(|p| self.icon_hits.iter().any(|r| inside(p, *r)));
            let lent = self.lent;
            let away = |i| self.panels.iter().find(|p| p.what == Open::Item(i)).map(Panel::face_opacity).or(lent.filter(|l| l.0 == i).map(|l| l.1));
            // The icons lie over the box: its glass shows the wallpaper only.
            band(&self.ui, &mut self.band, open.is_none() && !on_item, &dock, self.peek.shown());
            let boxed = self.band.filter(|b| b.2).map(|b| Rect::new(b.0.x.min(b.1.x), b.0.y.min(b.1.y), (b.1.x - b.0.x).abs(), (b.1.y - b.0.y).abs()));
            if show_items {
                self.icons.draw(&self.ui, &grid, &items, boxed.filter(|b| b.w.max(b.h) > 4.0), away)
            } else {
                None
            }
        };
        self.ui.covered.set(top);
        let clock = Clock { long: &self.clock[4], time: if self.config.seconds && dock::lies(dock.edge) { &self.exact } else { &self.clock[0] }, counts: self.config.seconds, tall: !dock::lies(dock.edge), date: if self.config.date { &self.clock[1] } else { "" }, state: &self.state, tray: self.opened() == Some(Open::Tray) };
        let away: Vec<Open> = self.panels.iter().filter(|p| !p.leaves_it()).map(|p| p.what).collect();
        self.ui.stand(Who::Dock.key(), dock.apps);
        let button = Recipe::panel(self.ui.tone());
        lap("under");
        let did = if self.desktop_only {
            None
        } else {
            // While nothing about the dock changes, its picture of an earlier frame will do.
            let looks = dock::looks(&self.ui, &dock, &self.docked, &away, &clock, &self.config, self.shot);
            if self.dock_only && let (Some(new), Some((old, print, moves))) = (looks, &self.print) && new == *old {
                self.ui.board.again(print);
                self.ui.keep_up(moves);
                lap("again");
                None
            } else {
                let ((did, rests), moves) = self.ui.noted(|| self.ui.rests(|| {
                    let sides = dock::sides(&self.ui, &dock, &away, &clock, self.shot).filter(|_| self.dock_only);
                    let did = dock::draw(&self.ui, under, &dock, &self.docked, &away, open.is_some(), &clock, &self.config, self.peek.shown(), sides, &mut self.sides, tug);
                    dock::leaving(&self.ui, &dock, &mut self.parted);
                    did
                }));
                lap(match (looks.is_some(), rests) { (false, _) => "drawn-pointer", (_, false) => "drawn-moving", _ => "drawn-new" });
                let kept = looks.filter(|_| self.dock_only && rests && did.is_none());
                self.print = kept.and_then(|l| Some((l, self.ui.board.keep(dock::reach(&self.ui, &dock)).ok()?, moves)));
                did
            }
        };
        lap("dock");
        let did = if self.desktop_only { did } else { self.pressed_early(&dock).or(did) }.filter(|_| !dropped);
        if did.is_some() {
            self.peek.hide();
            self.dock_focus = None;
        }
        if !self.desktop_only
            && let Some(focus) = self.dock_focus
        {
            let ring = match focus {
                DockFocus::App(i) if i < self.docked.len() => Some((dock.cell(i).grown(-3.0), 16.0)),
                DockFocus::Keyboard if self.config.corner[crate::config::OSK] => Some((dock.keyboard().grown(-3.0), 15.0)),
                DockFocus::Corner => Some((dock.now.grown(-2.0), dock.now.shorter() / 2.0)),
                _ => None,
            };
            if let Some((r, rad)) = ring {
                self.ui.paint.ring(r, rad, 2.5, self.ui.ink.lit);
            }
        }
        if !self.desktop_only {
            self.ui.stand(Who::Peek.key(), self.peek.place());
            self.peek.draw(&self.ui, under)?;
        }
        let bare = !self.dock_only && did.is_none() && self.ui.pointer.menu && !(self.peek.shown() && self.ui.over(self.peek.place()));
        let menu = self.ui.pointer.at.filter(|p| bare && lying.is_none() && !top.is_some_and(|r| inside(*p, r)) && (self.desktop_only || !dock.covers(*p)));
        // A button of the dock does its own when let go of. Closing at the press would give the keys
        // back to a game below, which then hides the dock before the click is one.
        let beside = self.ui.pointer.pressed
            && self.ui.pointer.at.is_some_and(|p| !top.is_some_and(|r| inside(p, r)) && !(!self.desktop_only && dock.button(self.docked.len(), &away, p)));

        for i in 0..self.panels.len() {
            self.stand_on_panel(i);
            if !self.panels[i].moving() {
                // Under all that can be done nothing answers. Its glass feels the pointer as well.
                self.ui.covered.set(self.extra.is_open().then(|| self.ui.board.bounds()));
            }
            if let Some(under) = self.dock_only.then(|| self.backdrop.as_ref().or(self.low_down.as_ref().map(Low::foot))).flatten().or_else(|| self.wall.as_ref().map(|w| &w.0)) {
                let p = &self.panels[i];
                // A menu comes out of a bare icon on the dock's own glass, the others out of a drop.
                let bare = matches!(p.what, Open::Tray | Open::Menu(_) | Open::Desk(..) | Open::Item(_)) || p.what == Open::Now && !dock.cornered() || dock.joined > 0.5 && matches!(p.what, Open::Launcher | Open::Tools | Open::Run);
                let button = (!bare).then_some(button);
                p.draw(&self.ui, button, (!bare || self.dock_only).then_some(under))?;
            }
            if !self.panels[i].moving() {
                match &self.kept {
                    Some((what, r, on, picture)) if *what == self.panels[i].what && *r == self.panels[i].place() => {
                        self.ui.hold();
                        self.ui.paint.image(*on, picture, 1.0);
                    }
                    _ => done |= self.contents(self.panels[i].what, self.panels[i].place()),
                }
            }
            if self.panels[i].what == Open::Now {
                self.lists(i);
            }
        }
        lap("panels");
        let beside_picked;
        {
            let behind = self.dock_only.then(|| self.backdrop.as_ref().or(self.low_down.as_ref().map(Low::foot)).unwrap_or(wall).clone());
            let menu = self.panels.last().filter(|p| p.is_open()).and_then(|p| if let Open::Desk(_, _, n) = p.what { Some((n, p.place())) } else { None });
            let at = self.ui.pointer.at;
            self.ui.covered.set(self.extra.is_open().then(|| self.ui.board.bounds()));
            beside_picked = self.desk.sides(&self.ui, behind.as_ref(), menu, self.panel_floor(&dock) - ABOVE);
            self.ui.covered.set(None);
            if self.extra.shown() {
                let below = self.panels.last().filter(|p| p.is_open()).map(|p| match p.what {
                    // It is the small menu of an app that it lies on there.
                    Open::Launcher => {
                        let r = self.launcher.asks().unwrap_or(p.place());
                        (r, ui::panel::corner(r))
                    },
                    _ => (p.place(), p.corner()),
                });
                if let Some(ask) = self.extra.draw(&self.ui, below, behind.as_ref()) {
                    done |= self.does(ask);
                }
                // Beside it, on the menu it lies on: only the menu on top goes.
                let onto = below.is_some_and(|b| at.is_some_and(|p| inside(p, b.0) && self.extra.over(p).is_none()));
                if self.extra.is_open() && onto && (self.ui.pointer.pressed || self.ui.pointer.menu) {
                    self.extra.close();
                    self.ui.go_on(true);
                }
            }
        }
        if let (Some(pick), Some(Open::Desk(x, y, _))) = (beside_picked, open) {
            self.asked.push(Asked::Desk(pick, point(x as f32, y as f32)));
            done = true;
        }
        if let Some(i) = tug.filter(|_| crate::field::held(windows::Win32::UI::Input::KeyboardAndMouse::VK_SHIFT)) {
            let cell = dock.cell(i);
            self.ui.paint.plate(cell.grown(-3.0), 14.0, ui::ink::faded(self.ui.ink.accent, 0.34));
            self.ui.paint.icon(cell.center(), ui::Icon::Folder, 24.0, self.ui.ink.text, 0.0);
        }
        if let Some((ref path, from)) = self.launcher.drag_file && let Some(at) = self.ui.pointer.at
            && (at.x - from.x).hypot(at.y - from.y) > 8.0 && open == Some(Open::Launcher) {
            let name = path.rsplit('\\').next().unwrap_or(path);
            let r = Rect::around(at, (self.ui.paint.width(name, 13.0, ui::Weight::Medium) + 32.0).min(240.0), 32.0);
            self.ui.paint.plate(r, 16.0, self.ui.ink.page);
            self.ui.paint.text(r, name, 13.0, ui::Weight::Medium, ui::Side::Middle, self.ui.ink.text);
        }
        // An app in the hand, over everything.
        if self.opened() == Some(Open::Launcher)
            && let (Some(i), Some(p)) = (self.launcher.carried(), self.ui.pointer.at)
        {
            let size = tidy(&self.all[i], 62.0);
            if let Some(icon) = self.all[i].icon.on(&self.ui) {
                self.ui.paint.image(Rect::around(p, size, size), &icon, 0.92);
            }
        }
        if open.is_none() || top.is_none_or(|r| !self.ui.pointer.at.is_some_and(|p| inside(p, r))) {
            match lying {
                Some(icons::Did::Open(k)) => {
                    let entry = self.files.iter().chain(self.all.iter()).find(|e| key(&e.start) == k);
                    if let Some(e) = entry {
                        open::start(&e.start);
                    }
                }
                Some(icons::Did::Menu(i)) => {
                    let at = self.ui.pointer.at.unwrap_or_default();
                    self.menu_of_desktop(Open::Item(i), at);
                }
                Some(icons::Did::Into(to, files)) => {
                    self.leaving = files.clone();
                    let what = if to == crate::art::BIN {
                        File::Delete
                    } else {
                        let moves = crate::fileops::moves(&files, &to, false);
                        if !moves {
                            self.leaving.clear();
                        }
                        File::Put(to, moves)
                    };
                    self.asked.push(Asked::File(what, files));
                }
                Some(icons::Did::Moved(new)) => {
                    self.config.placed.retain(|p| !new.iter().any(|n| n.app == p.app && n.key == p.key));
                    self.config.placed.extend(new);
                    self.asked.push(Asked::Save);
                }
                None => {}
            }
        }
        if !self.desktop_only {
            let quiet = self.opened().is_some() || self.peek.shown();
            let floor = self.panel_floor(&dock);
            self.ui.stand(Who::Loud.key(), Rect::around(point(self.ui.board.bounds().w / 2.0, floor - 46.0), 220.0, 52.0));
            let under = if self.dock_only { self.backdrop.as_ref().or(self.low_down.as_ref().map(Low::foot)).unwrap_or(&hung.0) } else { &hung.0 };
            crate::hud::draw(&self.ui, under, self.panel_floor(&dock), self.loud && !quiet, self.state.sound);
            let desk_on = self.desk_pill.is_some() && !self.loud && !quiet;
            crate::hud::draw_desk(&self.ui, under, self.panel_floor(&dock), desk_on, self.desk_pill.as_deref().unwrap_or(""));
        }
        let hint_under = self.dock_only.then(|| self.backdrop.as_ref().or(self.low_down.as_ref().map(Low::foot)).or_else(|| self.wall.as_ref().map(|w| &w.0))).flatten();
        if let Some(r) = self.ui.hinted() {
            self.ui.stand(Who::Hint.key(), r);
        }
        self.ui.show_hint_over(hint_under);
        self.ui.stand_free();
        match did {
            Some(Did::Open(what)) => self.toggle(Some(what)),
            Some(Did::Menu(i)) => self.toggle(Some(Open::Menu(i))),
            Some(Did::App(i)) => self.app(i),
            Some(Did::Tray) => {
                self.toggle(Some(Open::Tray));
                if self.opened() == Some(Open::Tray) { self.asked.push(Asked::Tray); }
            }
            Some(Did::Keyboard) => self.keyboard_button(),
            Some(Did::Clips) => {
                self.picked = true;
                self.toggle(None);
                self.asked.push(Asked::Clips);
            }
            Some(Did::Settings) => {
                self.picked = true;
                self.asked.push(Asked::Settings);
            }
            None if menu.is_none() && open.is_some() && (done || beside) => {
                self.picked = done;
                self.toggle(None);
            }
            None => {
                if let Some(p) = menu {
                    self.menus += 1;
                    self.band = self.band.map(|b| (b.0, b.1, false));
                    self.menu_of_desktop(Open::Desk(p.x as i32, p.y as i32, self.menus), p);
                }
            }
        }
        lap("rest");
        let moving = self.ui.end()?;
        lap("end");
        Ok(moving || self.panels.iter().any(Panel::moving))
    }

    /// The button a panel comes from and what the panel holds, as they are now. True once something
    /// in it was picked.
    /// What a moving menu shows, in a number. None while the pointer is on it: then its rows answer.
    fn calm(&self, i: usize) -> Option<u64> {
        use std::hash::{Hash, Hasher};
        let p = &self.panels[i];
        let looks = match p.what {
            Open::Desk(_, _, n) => self.desk.looks(n),
            Open::Menu(i) => {
                let app = self.docked.get(i)?;
                let mut h = std::hash::DefaultHasher::new();
                (&app.path, app.running, self.sheet.looks()).hash(&mut h);
                h.finish()
            }
            _ => return None,
        };
        let to = p.place();
        let free = self.within(i).is_none_or(|at| !inside(at, Rect::new(0.0, 0.0, to.w, to.h)));
        free.then(|| looks ^ u64::from(to.h.to_bits()) ^ (self.ui.tone().shade() * 255.0) as u64 ^ u64::from(self.ui.dark()) << 9)
    }

    /// The pointer as the contents of a moving panel see it. Rows sweep past the click that opened
    /// a menu: they do not feel it there.
    fn within(&self, i: usize) -> Option<Point> {
        let p = &self.panels[i];
        let at = self.ui.pointer.at?;
        match p.what {
            Open::Desk(x, y, _) if (at.x - x as f32).abs() < 1.0 && (at.y - y as f32).abs() < 1.0 => None,
            Open::Menu(_) if self.config.edge == 0 && at.y >= self.dock().apps.y - 4.0 => None,
            Open::Menu(_) if self.config.edge == dock::TOP && at.y <= self.dock().apps.bottom() + 4.0 => None,
            _ => p.inward(at),
        }
    }

    fn stand_on_panel(&mut self, i: usize) {
        let p = &self.panels[i];
        self.ui.stand(Who::Panel(p.what).key(), p.place());
    }

    /// Whether what is open is shown as a picture right now.
    pub fn keeps(&self) -> bool {
        self.kept.is_some()
    }

    /// While only what is behind it changes, as with a page that is scrolled, what a panel holds is drawn once.
    fn keep_contents(&mut self) {
        if !self.only_behind {
            (self.alike, self.kept) = (0, None);
            return;
        }
        if let Some(i) = self.panels.len().checked_sub(1) {
            self.stand_on_panel(i);
        }
        if std::mem::replace(&mut self.kept_on, self.ui.tone()) != self.ui.tone() {
            (self.alike, self.kept) = (0, None);
        }
        self.alike += 1;
        // A single such frame is not worth a picture.
        if self.alike != 3 || self.extra.shown() || self.ui.pointer.down {
            return;
        }
        let Some(p) = self.panels.last().filter(|p| p.is_open() && !p.moving()) else { return };
        let (what, r, s) = (p.what, p.place(), self.ui.board.scale);
        // Under the pointer it answers.
        if self.ui.pointer.at.is_some_and(|p| inside(p, r)) {
            return;
        }
        let before = self.ui.moved();
        // A picture lies on whole pixels, what is in it where it would be without one.
        let (x, y) = ((r.x * s).floor() / s, (r.y * s).floor() / s);
        let size = |far: f32, from: f32| ((far - from) * s).ceil() / s;
        let on = Rect::new(x, y, size(r.right(), x), size(r.bottom(), y));
        let rows = self.rows(what, on, r.shifted(-x, -y), None);
        let moved = self.ui.moved();
        self.ui.go_on(before || moved);
        self.kept = rows.ok().filter(|_| !moved).and_then(|(rows, _)| Some((what, r, on, rows.flat(&self.ui.board.ctx).ok()?)));
    }

    fn faces(&mut self, i: usize) -> Result<([Canvas; 2], bool)> {
        let (what, open) = (self.panels[i].what, self.panels[i].is_open());
        let (dev, ctx, s) = (self.ui.board.device().clone(), self.ui.board.ctx.clone(), self.ui.board.scale);
        let (r, to) = (self.panels[i].face(s), self.panels[i].place());
        let px = |v: f32| (v * s).ceil().max(1.0) as u32;
        self.ui.asleep.set(true);
        self.ui.stand(Who::Dock.key(), self.live_dock.map_or(r, |d| d[1]));
        // A large one leaves its button where it is.
        let size = if self.panels[i].leaves_it() { [1, 1] } else { [px(r.right()), px(r.bottom())] };
        let button = Canvas::draw(&dev, &ctx, size[0], size[1], |_| {
            match what {
                _ if size == [1, 1] => {}
                Open::Desk(..) | Open::Tray => {}
                Open::Item(i) => {
                    let grid = self.grid();
                    if let Some(item) = icons::items(&self.files, &self.all, &self.config, &grid).get(i) {
                        dock::app_face(&self.ui, r, item.entry);
                    }
                }
                Open::Launcher | Open::Tools | Open::Run => dock::launcher_face(&self.ui, r, Touch::default()),
                Open::Now => dock::now_face(&self.ui, r, &self.dock().parts, &Clock { long: &self.clock[4], time: if self.counts() { &self.exact } else { &self.clock[0] }, counts: self.config.seconds, tall: !dock::lies(self.config.edge), date: if self.config.date { &self.clock[1] } else { "" }, state: &self.state, tray: false }, [0.0; 5]),
                Open::Menu(i) => {
                    if let Some(app) = self.docked.get(i) {
                        dock::app_face(&self.ui, r, app);
                    }
                }
            }
            Ok(())
        });
        // The pointer, seen from the contents where they are now.
        let at = self.within(i);
        self.stand_on_panel(i);
        self.ui.asleep.set(!open);
        let (rows, picked) = self.rows(what, to, Rect::new(0.0, 0.0, to.w, to.h), at)?;
        Ok(([button?, rows], picked && open))
    }

    /// A picture as large as `to` of what a panel holds, laid out in `r` of it, with the pointer `at`, and whether something in it was picked.
    fn rows(&mut self, what: Open, to: Rect, r: Rect, at: Option<Point>) -> Result<(Canvas, bool)> {
        let (dev, ctx, s) = (self.ui.board.device().clone(), self.ui.board.ctx.clone(), self.ui.board.scale);
        let px = |v: f32| (v * s).ceil().max(1.0) as u32;
        let at = std::mem::replace(&mut self.ui.pointer.at, at);
        self.ui.flat.set(true);
        let mut picked = false;
        let clicked = self.ui.clicked.replace(Rect::default());
        let rows = Canvas::draw(&dev, &ctx, px(to.w), px(to.h), |_| {
            picked = self.contents(what, r);
            Ok(())
        });
        self.ui.asleep.set(false);
        self.ui.flat.set(false);
        // Clicked in the picture: from there to the screen.
        let on = self.ui.clicked.get();
        self.ui.clicked.set(if on == Rect::default() { clicked } else { on.shifted(to.x, to.y) });
        self.ui.pointer.at = at;
        Ok((rows?, picked))
    }
}

impl Scene {
    fn keyboard_node(&self) -> Option<usize> {
        self.config.corner[crate::config::OSK].then(|| 2 + self.docked.len() + usize::from(self.opened() == Some(Open::Launcher)))
    }
}

// One UIA fragment per dock, including the live Start search field while Start is open.
impl crate::files::accessibility::Nodes for Scene {
    fn ui(&self) -> &Ui { &self.ui }
    fn name(&self) -> &'static str { "MeniscusDock" }
    fn end_node(&self) -> usize { 2 + self.docked.len() + usize::from(self.opened() == Some(Open::Launcher)) + usize::from(self.config.corner[crate::config::OSK]) }
    fn node_id(&self, i: usize) -> Option<String> {
        match i {
            0 => Some("Start".into()),
            1 => Some("ControlCenter".into()),
            _ if Some(i) == self.keyboard_node() => Some("OnScreenKeyboard".into()),
            _ if i >= self.end_node() => None,
            _ => Some(self.docked.get(i - 2).map_or_else(|| "Search".into(), |a| format!("Dock:{}", start_path(&a.start)))),
        }
    }
    fn node_name(&self, i: usize) -> String {
        let name = match i {
            0 => "Start",
            1 => "Clock panel",
            _ if Some(i) == self.keyboard_node() => "On-Screen Keyboard",
            _ => self.docked.get(i - 2).map_or("Search", |a| &a.name),
        };
        ui::say::say(name).into_owned()
    }
    fn node_box(&self, i: usize) -> Rect {
        let dock = self.dock();
        match i {
            0 => dock.launcher,
            1 => dock.now,
            _ if Some(i) == self.keyboard_node() => dock.keyboard(),
            _ if i < 2 + self.docked.len() => dock.cell(i - 2),
            _ => {
                let r = self.ends(&dock, Open::Launcher).1;
                Rect::new(r.x + 24.0, r.y + 24.0, r.w - 48.0, 52.0)
            }
        }
    }
    fn node_value(&self, _: usize) -> String { self.launcher.query.clone() }
    fn node_enabled(&self, i: usize) -> bool {
        i < self.end_node() && self.sure.is_none() && !self.extra.is_open() && !self.launcher.menu_open()
    }
    fn set_node(&mut self, i: usize, text: &str) -> bool {
        if i != self.docked.len() + 2 || self.opened() != Some(Open::Launcher) { return false; }
        self.launcher.set_search(text);
        self.find.ask(&self.launcher.query, &self.config);
        true
    }
    fn act_node(&mut self, i: usize, focus: bool) {
        self.away = false;
        if focus {
            self.dock_focus = match i {
                1 => Some(DockFocus::Corner),
                _ if Some(i) == self.keyboard_node() => Some(DockFocus::Keyboard),
                n if n >= 2 && n < 2 + self.docked.len() => Some(DockFocus::App(i - 2)),
                _ => None,
            };
            return;
        }
        match i {
            0 => self.toggle(Some(Open::Launcher)),
            1 => self.toggle(Some(Open::Now)),
            _ if Some(i) == self.keyboard_node() => self.keyboard_button(),
            _ if i < self.docked.len() + 2 => self.app(i - 2),
            _ => {}
        }
    }
    fn focused(&self) -> Option<usize> {
        match self.dock_focus {
            Some(DockFocus::App(i)) => Some(i + 2),
            Some(DockFocus::Corner) => Some(1),
            Some(DockFocus::Keyboard) => self.keyboard_node(),
            _ => (self.opened() == Some(Open::Launcher)).then_some(2 + self.docked.len()),
        }
    }
}

/// The box a drag over the bare desktop draws: a breath of colour. Let go, it fades.
fn band(ui: &Ui, band: &mut Option<(Point, Point, bool)>, free: bool, dock: &Dock, peeking: bool) {
    let at = ui.pointer.at;
    if ui.pointer.pressed && free && !peeking {
        *band = at.filter(|p| !dock.covers(*p)).map(|p| (p, p, true));
    }
    let Some((from, to, held)) = band else { return };
    if *held {
        *to = at.unwrap_or(*to);
        *held = ui.pointer.down && !ui.pointer.released;
    }
    let (w, h) = ((to.x - from.x).abs(), (to.y - from.y).abs());
    // A click is not a drag.
    let drawn = w.max(h) > 4.0;
    let seen = ui.spring_from(ui::id("band"), 0, 0.0, if *held && drawn { 1.0 } else { 0.0 }, if *held { 0.1 } else { 0.24 }, 1.0).clamp(0.0, 1.0);
    if !*held && (seen < 0.004 || !drawn) {
        *band = None;
        return;
    }
    if seen < 0.004 || w < 2.0 || h < 2.0 {
        return;
    }
    let r = Rect::new(from.x.min(to.x), from.y.min(to.y), w, h);
    let round = 8.0_f32.min(r.shorter() / 2.0);
    ui.paint.plate(r, round, ui::ink::faded(ui.ink.accent, 0.15 * seen));
    ui.paint.ring(r, round, 1.0, ui::ink::faded(ui.ink.accent, 0.8 * seen));
}

fn inside(p: Point, r: Rect) -> bool {
    p.x >= r.x && p.x < r.right() && p.y >= r.y && p.y < r.bottom()
}

/// The time, the date, its weekday, the day without that and all of it.
/// What was put in order by hand stays so; an app that comes up anew, and is not `known`, goes to the end.
pub fn by_hand(apps: &mut [Entry], order: &[String], known: impl Fn(&Entry) -> bool) {
    apps.sort_by_key(|a| order.iter().position(|p| *p == a.path).filter(|_| known(a)).unwrap_or(usize::MAX));
    apps.sort_by_key(|a| a.path == crate::art::BIN);
}

pub fn clock() -> [String; 5] {
    use windows::Win32::Globalization::{ENUM_DATE_FORMATS_FLAGS, GetDateFormatEx};
    use windows_core::{HSTRING, PCWSTR};
    // Where Windows speaks the same language, dates are as it is set there.
    // The month beside it is the one of January to December: where Windows would count in another
    // calendar, the English date is put into the language when it is drawn.
    let other = matches!(ui::say::code(), "ar" | "fa" | "th");
    let own = HSTRING::from(if other { "en-US" } else { ui::say::code() });
    let tongue = if ui::say::now() == 0 { PCWSTR::null() } else { PCWSTR(own.as_ptr()) };
    let [short, day, long] = match ui::say::code() {
        "ja" | "zh-Hans" | "zh-Hant" => ["M月d日 ddd", "M月d日", "yyyy年M月d日 dddd"],
        "ko" => ["M월 d일 ddd", "M월 d일", "yyyy년 M월 d일 dddd"],
        _ if other => ["dddd d MMM", "d MMMM", "dddd d MMMM yyyy"],
        _ => ["ddd d MMM", "d MMMM", "dddd d MMMM yyyy"],
    };
    let date = |format: &str| {
        let mut out = [0u16; 80];
        // SAFETY: the user's own language, and a buffer with its length.
        let n = unsafe { GetDateFormatEx(tongue, ENUM_DATE_FORMATS_FLAGS(0), None, &HSTRING::from(format), Some(&mut out), PCWSTR::null()) };
        String::from_utf16_lossy(&out[..(n.max(1) - 1) as usize])
    };
    [shelldata::clock::now().0, date(short), date("dddd"), date(day), date(long)]
}

/// An app with its icon on the graphics card.
pub fn entry(ui: &Ui, a: App) -> Result<Entry> {
    let on = if a.far.is_some() { None } else { Some(ui.paint.picture(a.icon.width, a.icon.height, &a.icon.to_premultiplied_bgra())?) };
    let icon = Rc::new(Face { size: (a.icon.width, a.icon.height), far: a.far, on: on.into() });
    Ok(Entry { name: a.name, start: a.start, path: a.path, icon, light: a.light, running: a.running, active: a.active, kept: a.kept, calls: false })
}

/// How large an icon is drawn in a place of `room` DIPs: a small one is not blown up to mush.
pub fn tidy(app: &Entry, room: f32) -> f32 {
    let pixels = app.icon.size.0 as f32;
    room.min((pixels * 1.15).max(room * 0.7))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn on_screen_keyboard_is_optional_and_separate_from_control_center() {
        use crate::files::accessibility::Nodes;
        let dev = Device::new().unwrap();
        for edge in 0..=3 {
            let mut s = Scene::new(&dev, (1050, 740), 1.0, true).unwrap();
            s.dock_only = true;
            s.ui.still = true;
            let stock = s.stock(Art { wallpaper: None, docked: Vec::new(), all: Vec::new() }).unwrap();
            s.furnish(stock);
            s.config = Config { edge, ..Config::default() };
            assert!(s.keyboard_node().is_none());
            assert!(s.dock().keyboard().shorter() <= 0.0);
            s.config.corner[crate::config::OSK] = true;
            for _ in 0..3 { s.frame(0.02).unwrap(); }
            let node = s.keyboard_node().unwrap();
            assert_eq!(s.node_id(node).as_deref(), Some("OnScreenKeyboard"));
            let key = s.node_box(node);
            assert!(key.shorter() > 25.0 && inside(key.center(), s.dock().now));
            s.asked.clear();
            s.ui.pointer.at = Some(key.center());
            s.ui.pointer.pressed = true;
            s.ui.pointer.down = true;
            s.frame(0.02).unwrap();
            s.ui.pointer.pressed = false;
            s.ui.pointer.down = false;
            s.ui.pointer.released = true;
            s.frame(0.02).unwrap();
            assert_eq!(s.opened(), None);
            assert_eq!(s.asked.iter().filter(|a| matches!(a, Asked::Keyboard)).count(), 1, "dock edge {edge}");
            s.asked.clear();
            s.act_node(node, false);
            assert!(matches!(s.asked.as_slice(), [Asked::Keyboard]));
            s.config.corner[crate::config::OSK] = false;
            assert!(!s.node_enabled(node));
        }
    }

    #[test]
    fn overflow_groups_and_side_docks_keep_every_launch_target() {
        let dev = Device::new().unwrap();
        let mut scene = Scene::new(&dev, (1050, 740), 1.0, true).unwrap();
        scene.dock_only = true;
        scene.ui.still = true;
        let stock = scene.stock(Art { wallpaper: None, docked: Vec::new(), all: Vec::new() }).unwrap();
        scene.furnish(stock);
        scene.config = Config::default();
        scene.config.group("one".into(), "two".into());
        let list = (0..42).map(|i| {
            let name = match i { 0 => "one".into(), 1 => "two".into(), _ => format!("Program {i}") };
            let icon = shelldata::Image { width: 4, height: 4, bgra: vec![255; 64] };
            let mut app = crate::art::app(name.clone(), Start::Path(name.clone()), icon);
            app.path = name;
            app.kept = true;
            app
        }).collect();
        let entries = scene.entries(list);
        for edge in 0..=3 {
            scene.config.edge = edge;
            scene.restock(entries.clone());
            let dock = scene.dock();
            assert!(scene.groups.contains_key(dock::MORE));
            assert_eq!(scene.ungrouped().len(), 42);
            assert_eq!(scene.docked.len() + scene.groups.values().map(|v| v.len()-1).sum::<usize>(), 42);
            assert!(dock.launcher.x >= 0.0 && dock.launcher.y >= 0.0 && dock.now.bottom() <= 740.0 && dock.now.right() <= 1050.0);
            for i in 0..scene.docked.len() { assert!(inside(dock.cell(i).center(), dock.apps)); }
            for _ in 0..3 { scene.frame(0.02).unwrap(); }
            let i = scene.docked.iter().position(|e| e.path == dock::MORE).unwrap();
            scene.app(i);
            for _ in 0..3 { scene.frame(0.02).unwrap(); }
            assert!(scene.sheet.names().contains(&"next".to_string()));
            scene.toggle(None);
            scene.frame(0.02).unwrap();
            use crate::files::accessibility::Nodes;
            scene.act_node(0, false);
            assert_eq!(scene.opened(), Some(Open::Launcher));
            assert!(scene.set_node(scene.end_node() - 1, "report"));
            assert_eq!(scene.launcher.query, "report");
            scene.frame(0.02).unwrap();
            scene.toggle(None);
            scene.frame(0.02).unwrap();
        }
        scene.resize((820, 620), 1.0).unwrap();
        assert_eq!(scene.ungrouped().len(), 42);
        assert!(scene.dock().now.bottom() <= 620.0);
        scene.config.set_docked("one".into(), false);
        assert!(scene.config.stacks.is_empty());
    }

    #[test]
    fn paging_keeps_nearby_icons_and_can_bring_old_ones_back() {
        let dev = Device::new().unwrap();
        let mut s = Scene::new(&dev, (1280, 800), 1.0, true).unwrap();
        s.config = Config { joined: true, apart: true, most_used: false, start_all: true, ..Config::default() };
        s.dock_only = true;
        s.ui.still = true;
        let app = |n| App {
            name: format!("App {n}"), start: Start::Id(format!("app{n}")), path: format!("{n}.exe"),
            icon: shelldata::Image { width: 4, height: 4, bgra: vec![255; 64] }, light: [1.; 4],
            running: false, active: false, kept: true, far: None,
        };
        let mut all: Vec<_> = (0..280).map(app).collect();
        crate::art::far(&mut all);
        let mut files = app(0);
        files.path = "meniscus:files".into();
        let stock = s.stock(Art { wallpaper: None, docked: vec![files, app(1)], all }).unwrap();
        s.furnish(stock);
        let d = s.dock();
        assert!(s.over_files_button(Some(d.cell(0).center())));
        assert!(!s.over_files_button(Some(d.launcher.center())));
        assert!(!s.over_files_button(Some(d.cell(1).center())));
        s.toggle(Some(Open::Launcher));
        s.frame(0.01).unwrap();
        let loaded = |s: &Scene| s.all.iter().filter(|a| a.icon.on.borrow().is_some()).count();
        let per = loaded(&s);
        assert!(per > 0 && per < 60);
        for _ in 0..6 {
            s.wheel(-1.);
            s.frame(0.01).unwrap();
            assert!(loaded(&s) <= 3 * per);
        }
        assert!(s.all[0].icon.on.borrow().is_none());
        assert!(s.all[6 * per].icon.on.borrow().is_some());
        for _ in 0..6 {
            s.wheel(1.);
            s.frame(0.01).unwrap();
        }
        assert!(s.all[0].icon.on.borrow().is_some());
    }

    #[test]
    fn a_wallpaper_lies_as_windows_lays_it() {
        use shelldata::wallpaper::Fit;
        let room = Rect::new(0.0, 0.0, 960.0, 540.0);
        // A square picture on a wide screen of twice the points.
        let one = |fit| lays(fit, (400.0, 400.0), room, 2.0);
        let all = Rect::new(0.0, 0.0, 400.0, 400.0);
        let same = |a: Rect, b: Rect| [(a.x, b.x), (a.y, b.y), (a.w, b.w), (a.h, b.h)].iter().all(|(a, b)| (a - b).abs() < 0.01);
        let is = |fit, to, from| {
            let l = one(fit);
            assert!(l.len() == 1 && same(l[0].0, to) && same(l[0].1, from), "{fit:?}: {}", l.len());
        };
        is(Fit::Fill, room, Rect::new(0.0, 87.5, 400.0, 225.0));
        is(Fit::Stretch, room, all);
        is(Fit::Whole, Rect::new(210.0, 0.0, 540.0, 540.0), all);
        is(Fit::Centre, Rect::new(380.0, 170.0, 200.0, 200.0), all);
        let tiles = one(Fit::Tile);
        assert_eq!(tiles.len(), 5 * 3);
        assert!(same(tiles[6].0, Rect::new(200.0, 200.0, 200.0, 200.0)));
        assert_eq!(lays(Fit::Tile, (1.0, 1.0), room, 2.0).len(), 1);
        assert_eq!(lays(Fit::Tile, (8.0, 8.0), room, 2.0).len(), 240 * 135);
    }
    use taskbar::tray::{NIF_TIP, NIM_ADD, Notify, Tray};

    /// After a rest only the foot is as fine as the screen. A photo of one place says nothing about another, and
    /// one that could not be taken over nothing at all.
    #[test]
    fn a_photo_of_one_place_does_not_count_for_another() {
        let Ok(dev) = Device::new() else { return };
        for scale in [1.0, 1.25, 1.5] {
            let (w, h) = ((800.0 * scale) as u32, (600.0 * scale) as u32);
            let mut s = Scene::new(&dev, (w, h), scale, true).unwrap();
            s.dock_only = true;
            let px = vec![90u8; (w * h * 4) as usize];
            s.backdrop = Canvas::of_pixels(&dev, w, h, &px).ok();
            assert!(s.fine((0, 0), (w, h)));
            s.rest();
            let foot = h - (WHOLE * scale) as u32;
            assert!(s.fine((0, foot), (w, h - foot)));
            let (a, b, size) = ((0, 10), (w - 100, 10), (100, 100));
            assert!(!s.fine(a, size) && !s.fine(b, size));
            assert!(s.behind(a, size, &px));
            assert!(s.fine(a, size) && !s.fine(b, size));
            assert!(!s.fine((50, 10), size), "half of it is known");
            // Out of the picture: neither taken over nor counted, and the picture stays.
            assert!(!s.behind((w - 50, 10), size, &px) && !s.fine((w - 50, 10), (50, 100)));
            assert_eq!(s.backdrop.as_ref().map(|b| b.size()), Some((w, h)));
            assert!(s.behind((0, 0), (w, h), &px) && s.fine(b, size));
            s.rest();
            assert!(!s.fine(a, size), "kept small again");
            s.no_behind();
            assert!(!s.fine(a, size) && !s.behind(a, size, &px) && !s.has_behind());
        }
    }

    /// A dock that stands still is shown as a few boxes: nothing of it lies beside them, in any place and at any size.
    /// Over the bare wallpaper it holds no picture of its own, and looks the same after it.
    #[test]
    fn a_still_dock_lies_in_its_boxes() {
        let Ok(dev) = Device::new() else { return };
        for (scale, left, apart, size) in [(1.0f32, false, true, 0), (1.25, false, false, 1), (1.5, true, true, 2), (1.0, true, false, 0)] {
            let (w, h) = ((1920.0 * scale) as u32, (1000.0 * scale) as u32);
            let mut s = Scene::new(&dev, (w, h), scale, false).unwrap();
            (s.dock_only, s.ui.still) = (true, true);
            (s.config.left, s.config.apart, s.config.size) = (left, apart, size);
            let app = |n: usize| crate::art::App { name: format!("App {n}"), start: crate::open::Start::Id(String::new()), path: format!(r"C:\Apps\{n}.exe"), icon: shelldata::Image { width: 48, height: 48, bgra: vec![200; 48 * 48 * 4] }, light: ui::ink::WHITE, running: n < 3, active: n == 0, kept: true, far: None };
            let paper = shelldata::Image { width: 96, height: 50, bgra: (0..96 * 50u32).flat_map(|i| [(i * 5) as u8, (i / 96 * 5) as u8, 120, 255]).collect() };
            let stock = s.stock(crate::art::Art { wallpaper: Some(paper), docked: (0..6).map(app).collect(), all: Vec::new() }).unwrap();
            s.furnish(stock);
            s.clock = std::array::from_fn(|_| "12:34".into());
            let wall = s.wall.as_ref().unwrap().0.read(&dev).unwrap();
            assert!(s.behind((0, 0), (w, h), &wall));
            let mut seen = Vec::new();
            for round in 0..3 {
                for _ in 0..4 { s.frame(0.02).unwrap(); }
                let (top, boxes) = s.still().unwrap();
                let px = s.ui.board.read().unwrap();
                let beside = (0..w * h).filter(|i| px[*i as usize * 4..][..4] != [0; 4]).map(|i| ((i % w) as f32, (i / w) as f32)).filter(|(x, y)| *y < top as f32 || !boxes.iter().any(|b| b.x.floor() <= *x && *x < b.right().ceil() && b.y.floor() <= *y && *y < b.bottom().ceil())).count();
                assert_eq!(beside, 0, "at {scale}, left {left}, apart {apart}");
                seen.push(px);
                s.rest();
                let low = s.low_down.as_ref().unwrap();
                assert_eq!(low.is_lent(), round < 2, "round {round}");
                assert_eq!(low.foot().same(&s.wall.as_ref().unwrap().0), round < 2);
                if round == 1 {
                    // Something comes to lie over the wallpaper: into a picture of its own, never into the wallpaper.
                    assert!(s.behind((64, h - 80), (300, 60), &[30; 300 * 60 * 4]) && !s.low_down.as_ref().unwrap().is_lent());
                    assert!(s.wall.as_ref().unwrap().0.read(&dev).unwrap() == wall);
                    let hung = s.wall.clone().unwrap();
                    s.rehang(hung);
                    assert!(s.has_behind(), "a photo of its own outlives the wallpaper");
                }
            }
            let off = seen[0].iter().zip(&seen[1]).map(|(a, b)| a.abs_diff(*b)).max().unwrap();
            assert!(off <= 1, "{off} at {scale}");
            assert!(s.behind((0, 0), (w, h), &wall));
            s.rest();
            assert!(s.low_down.as_ref().is_some_and(Low::is_lent));
            let hung = s.wall.clone().unwrap();
            s.rehang(hung);
            assert!(!s.has_behind(), "the old wallpaper is let go of");
        }
    }

    /// The dock alone is drawn into its strip, over the foot of what is behind it. It looks as it does when all of the
    /// screen is there: at rest, under the pointer, and with a new piece of the screen behind it.
    #[test]
    fn the_strip_looks_as_the_whole_does() {
        let Ok(dev) = Device::new() else { return };
        for scale in [1.0f32, 1.25, 1.5] {
            let (w, h) = ((1280.0 * scale) as u32, (800.0 * scale) as u32);
            // Soft and hard edges, so that both the bend and the blur have something to show.
            let screen = |shift: u32| -> Vec<u8> {
                (0..w * h).flat_map(|i| { let (x, y) = (i % w + shift, i / w); [(x / 6) as u8, (y / 3) as u8, if (x / 37 + y / 29) % 2 == 0 { 210 } else { 40 }, 255] }).collect()
            };
            let run = |whole: bool| -> Vec<Vec<u8>> {
                let mut s = Scene::new(&dev, (w, h), scale, true).unwrap();
                (s.dock_only, s.ui.still) = (true, true);
                let app = |n: usize| crate::art::App { name: format!("App {n}"), start: crate::open::Start::Id(String::new()), path: format!(r"C:\Apps\{n}.exe"), icon: shelldata::Image { width: 48, height: 48, bgra: vec![200; 48 * 48 * 4] }, light: ui::ink::WHITE, running: n < 3, active: n == 0, kept: true, far: None };
                let stock = s.stock(crate::art::Art { wallpaper: None, docked: (0..6).map(app).collect(), all: Vec::new() }).unwrap();
                s.furnish(stock);
                s.clock = std::array::from_fn(|_| "12:34".into());
                assert!(s.behind((0, 0), (w, h), &screen(0)));
                let mut out = Vec::new();
                for step in 0..4 {
                    for _ in 0..4 { s.frame(0.02).unwrap(); }
                    s.rest();
                    if whole {
                        s.unfold();
                        s.ui.board.only(0);
                        s.ui.board.begin();
                        s.ui.board.end().unwrap();
                    }
                    if step == 2 {
                        let top = h - (170.0 * scale) as u32;
                        assert!(s.behind((0, top), (w, h - top), &screen(19)[(top * w * 4) as usize..]));
                    }
                    s.ui.pointer.at = (step > 0).then(|| s.dock().cell(step - 1).center());
                    for _ in 0..4 { s.frame(0.02).unwrap(); }
                    assert_eq!(s.low_down.is_none(), whole);
                    out.push(s.ui.board.read().unwrap());
                }
                out
            };
            for (n, (a, b)) in run(true).iter().zip(&run(false)).enumerate() {
                assert!(a.iter().any(|v| *v > 0), "nothing drawn");
                let off = a.iter().zip(b).map(|(a, b)| a.abs_diff(*b));
                let (most, many) = (off.clone().max().unwrap(), off.filter(|o| *o > 1).count());
                println!("scale {scale}, step {n}: off by {most} at most, {many} by more than 1");
                assert!(most <= 3 && many < 200, "scale {scale}, step {n}: off by {most}, {many} by more than 1");
            }
        }
    }

    /// The window has no picture for what is above `high`: whatever opens and closes, nothing may be drawn there.
    #[test]
    fn nothing_is_cut_off_above_what_is_open() {
        let Ok(dev) = Device::new() else { return };
        for scale in [1.0f32, 1.5] {
            let (w, h) = ((1280.0 * scale) as u32, (800.0 * scale) as u32);
            let mut s = Scene::new(&dev, (w, h), scale, true).unwrap();
            s.dock_only = true;
            s.ui.still = false;
            let app = |n: usize| crate::art::App {
                name: format!("App {n}"),
                start: crate::open::Start::Id(String::new()),
                path: format!(r"C:\Apps\{n}.exe"),
                icon: shelldata::Image { width: 1, height: 1, bgra: vec![255; 4] },
                light: ui::ink::WHITE,
                running: n < 3,
                active: n == 0,
                kept: true,
                far: None,
            };
            let stock = s.stock(crate::art::Art { wallpaper: None, docked: (0..6).map(app).collect(), all: (0..40).map(app).collect() }).unwrap();
            s.furnish(stock);
            let _ = s.behind((0, 0), (w, h), &vec![90u8; (w * h * 4) as usize]);
            let look = |s: &mut Scene, n: usize, what: &str| {
                for i in 0..n {
                    s.frame(1.0 / 90.0).unwrap();
                    let top = s.high();
                    if i % 4 == 0 {
                        let all = s.ui.board.read().unwrap();
                        let first = all.chunks_exact(4).position(|p| p != [0; 4]).map_or(h, |p| p as u32 / w);
                        assert!(first >= top, "{what}, frame {i} at {scale}: drawn from {first} on, room from {top}");
                    }
                }
            };
            look(&mut s, 6, "the dock");
            for open in [Open::Launcher, Open::Now, Open::Tray, Open::Tools, Open::Run] {
                s.toggle(Some(open));
                look(&mut s, 60, &format!("{open:?} opens"));
                s.toggle(None);
                look(&mut s, 45, &format!("{open:?} closes"));
            }
            // The pointer all over them, with the names, the previews and the menus of what lies there.
            for open in [None, Some(Open::Launcher), Some(Open::Now), Some(Open::Tray), Some(Open::Tools)] {
                s.toggle(open);
                look(&mut s, 45, "open again");
                let all = s.covers().unwrap_or(s.standing());
                for n in (0..20).filter(|_| scale == 1.0) {
                    let (x, y) = ((n % 5) as f32 + 0.5, (n / 5) as f32 + 0.5);
                    s.ui.pointer.at = Some(ui::point(all.x + all.w * x / 5.0, all.y + all.h * y / 4.0));
                    s.ui.pointer.menu = n % 2 == 1;
                    look(&mut s, 1, "a click");
                    s.ui.pointer.menu = false;
                    look(&mut s, 9, &format!("the pointer at {n} of {open:?}"));
                }
                s.ui.pointer.at = None;
                s.toggle(None);
                look(&mut s, 45, "shut again");
            }
            for (a, b) in [(Open::Launcher, Open::Now), (Open::Now, Open::Tools), (Open::Tools, Open::Launcher)] {
                s.toggle(Some(a));
                look(&mut s, 12, "on the way");
                s.toggle(Some(b));
                look(&mut s, 30, &format!("{a:?}, then {b:?}"));
            }
            s.toggle(None);
            look(&mut s, 60, "all shut");
        }
    }

    #[test]
    fn icons_in_a_row_are_one_box() {
        let cell = |c: i32, r: i32| Rect::new(c as f32 * 98.0, r as f32 * 96.0, 98.0, 96.0).grown(11.0);
        let all: Vec<_> = (0..9).map(|r| cell(0, r)).chain((0..4).map(|r| cell(1, r))).chain([cell(12, 3)]).collect();
        let few = together(all.clone());
        assert!(few.len() <= 3, "{}", few.len());
        assert!(all.iter().all(|a| few.iter().any(|f| f.x <= a.x && f.y <= a.y && f.right() >= a.right() && f.bottom() >= a.bottom())));
    }

    #[test]
    fn known_places_stay_few_and_the_foot_among_them() {
        let mut s = Sharp::of((0, 900), (1920, 180));
        (0..40).for_each(|i| s.add((i * 20, 0), (30, 30)));
        assert!(s.0.as_ref().unwrap().len() <= 8 && s.holds((0, 900), (1920, 180)) && s.holds((780, 0), (30, 30)));
        s.add((0, 0), (1920, 1080));
        assert_eq!(s.0.as_ref().unwrap().len(), 1);
    }

    /// The menu of an app of the tray comes up over it, so it stays. Any other click there ends it.
    #[test]
    fn a_right_click_in_the_tray_leaves_it_open() {
        let Ok(dev) = Device::new() else { return };
        let mut scene = Scene::new(&dev, (640, 480), 1.0, true).unwrap();
        let mut host = Tray::default();
        for uid in 1..=2 {
            host.apply(&Notify { uid, msg: NIM_ADD, tip: format!("App {uid}"), flags: NIF_TIP, ..Default::default() }, false);
        }
        scene.tray_ready(Some(&host));
        let mut click = |right: bool| {
            // On the first icon.
            let p = &mut scene.ui.pointer;
            (p.at, p.menu, p.pressed, p.released) = (Some(point(48.0, 76.0)), right, !right, !right);
            scene.ui.advance(0.01);
            scene.ui.begin();
            let done = scene.contents(Open::Tray, Rect::new(0.0, 0.0, crate::tray::WIDTH, 200.0));
            scene.ui.end().unwrap();
            let asked: Vec<bool> = scene.asked.drain(..).filter_map(|a| if let Asked::TrayClick(_, right) = a { Some(right) } else { None }).collect();
            (done, asked)
        };
        assert_eq!(click(true), (false, vec![true]));
        assert_eq!(click(false), (true, vec![false]));
    }
}

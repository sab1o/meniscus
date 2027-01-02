//! The page of a folder: a sidebar of places, what lies in the folder as tiles or as a list, and
//! glass for what floats over it: the buttons, the path, the menu.

use super::ages::{self, Ages};
use super::views;
use super::bin::{self, BIN};
use super::eject;
use super::first;
use super::{beyond, sizes};
use super::folder::{self, Drive, Faces, Got, HOME, Post, RECENT, Row, Watch, gathered};
use super::line::{self, Goes, Line};
use super::look::{self, Seen};
use super::within;
use super::zip::{self, inside};
use crate::commands::Commands;
use crate::config::Config;
use crate::field::Field;
use crate::fileops::{self, File};
use crate::job::Job;
use crate::tabs;
use render::Device;
use render::glass::board::{Pane, Print};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::mpsc::{Receiver, channel};
use std::time::Instant;
mod batch;
mod film;
mod pane;
mod search;
mod split;
pub mod wish;

use ui::alert::{Alert, Tone};
use ui::controls::bar;
use ui::ink::{Ink, faded};
use ui::list::{List, act, choice};
use ui::popup::Popup;
use ui::{apart, Icon, Point, Rect, Side, Ui, Weight, edge, id, point, side};
use windows::Win32::Graphics::Direct2D::ID2D1Bitmap1;
use windows_core::Result;

pub const SIDE: f32 = 228.0;
/// One of the rows at the foot of the sidebar, and the one that is no place.
const SETTINGS: &str = "meniscus:settings";
pub const TOP: f32 = 112.0;
/// The buttons and the path, below the tabs.
pub const ROW: f32 = 58.0;
const TILE: (f32, f32) = (122.0, 128.0);
/// What a tile's size takes below its name.
const FACT: f32 = 18.0;
/// How high a row is: compact, regular, roomy.
const LINES: [f32; 3] = [29.0, 36.0, 44.0];
/// Files held over a tab this long bring it to the front.
const HOVER: f32 = 0.45;
pub const HEAD: f32 = 34.0;
/// Room for the name of the second part of Home.
const PART: f32 = 52.0;
const CLOSE: f32 = 38.0;
pub const PAD: f32 = 22.0;
const ITEM: f32 = 40.0;
/// A drive, with how full it is.
const DRIVE: f32 = 56.0;
const TWICE: f32 = 0.45;
/// Pictures kept on the graphics card.
const FACES: usize = 420;

/// What the window has to do.
#[derive(Clone, Debug, PartialEq)]
pub enum Do {
    Min,
    Max,
    Close,
    Drag(Vec<String>),
    /// Everything Windows and other programs offer for a file, a level below, and one of it.
    Ask(u64, String),
    /// The same for the empty place in a folder.
    Ground(u64, String),
    Level(u64, isize, usize, usize),
    Command(u64, u32),
    /// Which programs can open this file.
    With(String),
}

#[derive(Clone, Copy, Default)]
pub struct Held {
    pub ctrl: bool,
    pub shift: bool,
}

struct Tab {
    path: String,
    back: Vec<String>,
    next: Vec<String>,
    scroll: f32,
    pending_scroll: Option<f32>,
    /// Its own number: it keeps its place on the screen when others come and go.
    n: u64,
}

impl Tab {
    fn new(path: &str) -> Self {
        static N: AtomicU64 = AtomicU64::new(0);
        Self { path: path.into(), back: Vec::new(), next: Vec::new(), scroll: 0.0, pending_scroll: None, n: N.fetch_add(1, Relaxed) }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Typing {
    Search,
    Path,
    Name,
    /// The name another program gets.
    Wish,
    /// A text box it added.
    Control(usize),
}

/// The row a file of this kind wants: what it says, whether it takes the place of "Open" or stands
/// under it, and what it does.
fn kind_row(ext: &str) -> Option<(bool, Icon, &'static str, Pick)> {
    Some(match ext {
        "iso" => (true, Icon::Windowed, "Mount", Pick::Mount),
        "ttf" | "otf" | "msi" => (true, Icon::Add, "Install", Pick::Open),
        "bat" | "cmd" => (true, Icon::Play, "Run", Pick::Open),
        "mp3" | "m4a" | "aac" | "flac" | "wav" | "ogg" | "wma" | "mp4" | "mkv" | "mov" | "avi" | "webm" | "wmv" | "m4v" => (true, Icon::Play, "Play", Pick::Open),
        "ps1" => (false, Icon::Play, "Run with PowerShell", Pick::Script),
        "jpg" | "jpeg" | "png" | "bmp" => (false, Icon::Sun, "Set as wallpaper", Pick::Wall),
        _ => return None,
    })
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Pick {
    /// What a kind of file has a row of its own for.
    Mount,
    Script,
    Wall,
    Open,
    Look,
    Tab,
    Cut,
    Copy,
    Rename,
    Delete,
    Path,
    With,
    Admin,
    Properties,
    Paste,
    New,
    NewWith,
    NewText,
    Terminal,
    Refresh,
    /// Opens the ways to pack, or to extract.
    Zips(bool),
    Zip(zip::How),
    More,
    Undo,
    /// Shows a file in the folder it lies in.
    Reveal,
    Edit,
    /// Pins what is chosen, or the folder on show; and takes it from the sidebar.
    Pin,
    Unpin,
    /// Of the thing in the sidebar the menu is about.
    SideTab,
    SidePath,
    SideOff,
    Usual,
    SideWindow,
    /// Shows or hides one of the kinds of places there.
    Side(usize),
    Window,
    /// The drive the menu is about is taken out.
    Eject,
    /// Copies only the names.
    Names,
    /// Of things in the Recycle Bin: back to where they were, or gone for good.
    Restore,
    AskWipe,
    Wipe,
    AskEmpty,
    AskAll,
    All,
    Empty,
    Keep,
    /// For a program that picks files here: the file there is replaced, another kind, more kinds.
    Swap,
    Type(usize),
    Types(usize),
    /// An item of a control it added, a page of those items, one behind the arrow of its button.
    Item(usize, usize),
    Items(usize, usize),
    Drop(usize),
    /// What becomes of things whose names are taken where they go.
    Taken(fileops::Way),
    /// Header bar "More" menu actions.
    Split,
    TogglePane,
    NewTab,
    ReopenTab,
    Invert,
    /// Picture submenu and its actions.
    Picture,
    Pic(super::picture::Action),
}

/// A file looked into.
struct Peek {
    row: Row,
    /// Where its tile is.
    from: Rect,
    open: bool,
    picture: Option<ID2D1Bitmap1>,
    words: Option<Vec<String>>,
    holds: Option<(u64, u64, u64, bool)>,
    scroll: f32,
    since: u64,
}

pub struct Files {
    pub ui: Ui,
    pub maximized: bool,
    pub(super) high_unit: Option<u16>,
    pub held: Held,
    /// What another program picks files for, if this is its window for that.
    pub wish: Option<wish::Wish>,
    tabs: Vec<Tab>,
    now: usize,
    /// Recently closed tabs `(path, back, next, scroll)` for Ctrl+Shift+T.
    closed_tabs: Vec<(String, Vec<String>, Vec<String>, f32)>,
    /// All of the folder, and which of them are on show.
    rows: Vec<Row>,
    shown: Vec<usize>,
    trouble: Option<String>,
    chosen: HashSet<String>,
    /// Where a range starts and where the arrows go on from.
    anchor: usize,
    cursor: Option<usize>,
    /// True after keyboard Ctrl+arrow focus movement so a subtle ring marks `cursor`.
    focus_ring: bool,
    /// Drawn without a folder, for `first`: 1; with every place of the sidebar chosen: 2.
    bare: u8,
    /// The first frame was seen before this could draw.
    pub there: bool,
    /// Pictures of kinds of files: those kept from before, squeezed, and of those read now what was not kept.
    kept: HashMap<String, first::Squeezed>,
    pub learned: HashMap<String, first::Face>,
    grid: bool,
    sort: (usize, bool),
    conf: Config,
    /// The archive on show and the way inside it.
    archive: Option<(String, String)>,
    /// Places beyond the drives.
    far: Vec<(Icon, String, String)>,
    /// The tabs on the screen, and the one files are held over since when.
    strip: tabs::Strip,
    hovers: Option<(usize, Instant)>,
    /// Files on their way out of an archive to be dragged, and the folder in it they come from.
    lifted: Option<String>,
    tall: f32,
    typing: Option<(Typing, Field)>,
    line: Line,
    /// Where the path is, for the rows below it.
    bar: Rect,
    /// The path as it was typed last: it fades once it is not any more.
    typed: Field,
    query: String,
    /// The folder as it was before the words.
    left: Option<search::Left>,
    /// What the question about deleting for good is about.
    doomed: Vec<String>,
    /// Whether words are looked for inside the files, not only in names.
    contents: bool,
    /// For each found so, the line that has them.
    lines: HashMap<String, within::Line>,
    /// The rows are still those of the words before, and whether more are to come.
    stale: bool,
    looking: bool,
    /// What a new folder or a renamed file will be called: chosen when it shows up.
    awaited: Option<String>,
    naming_next: bool,
    menu: Popup<Pick>,
    /// Where it was asked for; whether all that is chosen can be turned.
    menu_at: Point,
    turns: bool,
    /// The long menu: it takes the place of the short one it was asked from.
    extra: Commands,
    asks: u64,
    /// What it will hold, asked for with the short menu, and whether it is waited for.
    full: Option<Vec<::menu::model::Entry>>,
    /// What becomes of an archive, instead of the count.
    note: Option<&'static str>,
    peek: Option<Peek>,
    pane: pane::Pane,
    /// The batch-rename sheet while open.
    batch: Option<batch::Sheet>,
    /// The inactive pane while split view is open. None costs nothing.
    split: Option<Box<split::Split>>,
    /// A question over the page, and what waits for its answer.
    alert: Option<Alert<Pick>>,
    waits: Option<(File, Vec<String>, bool)>,
    /// Questions that came while another one was open.
    later: Vec<Got>,
    /// What is being done to files, with how high its card stands.
    jobs: Vec<Arc<Job>>,
    /// Whether it is there or on its way.
    paned: bool,
    /// What the page scrolled by itself when the pane last came or went.
    slip: f32,
    /// Which look is the latest: older ones are not waited for.
    looks: Arc<AtomicU64>,
    band: Option<(Point, HashSet<String>)>,
    hand: Option<Point>,
    last: Option<(String, Instant, Point)>,
    pub drives: Vec<Drive>,
    places: Vec<(String, String)>,
    /// The one in the hand, where it was taken, and whether it moved.
    side_hand: Option<(String, Point, bool)>,
    /// How far the sidebar is scrolled, and what a menu of it is about.
    side_off: f32,
    side_most: f32,
    aside: String,
    /// Where the second part of Home begins.
    parts: Rc<[Part]>,
    /// The names of parts whose rows are not shown.
    folded: HashSet<&'static str>,
    /// Of each: the picture, the frame it was last seen in, and the print of its pixels.
    faces: HashMap<String, (Option<ID2D1Bitmap1>, u64, u64)>,
    asked: HashSet<String>,
    fetch: Faces,
    /// Where files are held over the window, and the folder they would go to.
    over: Option<Point>,
    aimed: Option<String>,
    /// The places of the sidebar.
    spots: Vec<(Rect, String)>,
    post: Post,
    get: Receiver<Got>,
    turn: Arc<AtomicU64>,
    watch: Option<Watch>,
    frame: u64,
    /// The rows came just now: they rise into place.
    fresh: bool,
    /// The selection was made by asking for its menu.
    asked_for: bool,
    /// The page as it was in the other view, dissolving.
    old: Option<Print>,
    /// What the pill says, and what it said before.
    said: (String, String),
    /// Columns of the tiles in the last frame, for the arrows.
    cols: usize,
    act: Vec<Do>,
}

pub(super) fn flag(name: &str) -> bool {
    crate::settings::number(crate::settings::ADVANCED, name) == Some(1)
}

pub fn title(path: &str) -> String {
    if path == HOME {
        return "Home".into();
    }
    if path == RECENT {
        return "Recent".into();
    }
    if path == BIN {
        return "Recycle Bin".into();
    }
    if path == beyond::NET {
        return "Network".into();
    }
    if let Some(far) = path.strip_prefix(r"\\") {
        return far.trim_end_matches('\\').rsplit('\\').next().unwrap_or(far).into();
    }
    let p = std::path::Path::new(path);
    p.file_name().map_or_else(|| path.trim_end_matches('\\').to_string(), |n| n.to_string_lossy().into_owned())
}

/// How a folder was shown last, or as Settings say.
pub fn view(path: &str, conf: &Config) -> views::View {
    // These start with what was thrown away or opened last.
    let bin = path == BIN || path == RECENT;
    views::of(path).unwrap_or(views::View { list: conf.list, by: usize::from(bin), down: bin })
}

/// Of the places of the sidebar the folder itself, or the nearest one it lies in.
pub fn nearest<'a>(all: impl Iterator<Item = &'a str>, path: &str) -> Option<usize> {
    let low = path.to_lowercase();
    all.enumerate().filter(|(_, s)| s.eq_ignore_ascii_case(path) || path != HOME && *s != HOME && low.starts_with(&(s.trim_end_matches('\\').to_lowercase() + "\\"))).max_by_key(|(_, s)| s.len()).map(|(i, _)| i)
}

/// The way to a folder: paths and names.
pub fn steps(path: &str) -> Vec<(String, String)> {
    let mut steps = vec![(HOME.to_string(), "Home".to_string())];
    if path == BIN || path == RECENT {
        steps.push((path.into(), title(path)));
    } else if path == beyond::NET || path.starts_with(r"\\") {
        let mut all: Vec<String> = std::iter::successors(Some(path.to_string()), |p| parent(p)).take_while(|p| p != HOME).collect();
        all.reverse();
        steps.extend(all.into_iter().map(|p| (p.clone(), title(&p))));
    } else if path != HOME {
        let mut all: Vec<_> = std::path::Path::new(path).ancestors().map(|p| p.to_string_lossy().into_owned()).filter(|p| !p.is_empty()).collect();
        all.reverse();
        steps.extend(all.into_iter().map(|p| (p.clone(), title(&p))));
    }
    steps
}

/// Between two steps of it, where the arrow is.
pub const BETWEEN: f32 = 16.0;

/// The first step that has room in a bar so wide, and how wide each is, by the width of its words. The front ones go
/// when there is none for all of them. The folder above stays for a click whatever it is called: a long name of it is cut
/// first, then the one that is open.
pub fn crumbs_in(words: &[f32], wide: f32) -> (usize, Vec<f32>) {
    let (room, last) = (wide - 18.0, words.len().saturating_sub(1));
    let mut widths: Vec<f32> = words.iter().enumerate().map(|(i, w)| if i < last { (w + 22.0).min(190.0) } else { w + 22.0 }).collect();
    let mut from = 0;
    while from < last && widths[from..].iter().sum::<f32>() + BETWEEN * (last - from) as f32 > room {
        from += 1;
    }
    let both = room - BETWEEN;
    if last > 0 && from == last && both > 130.0 {
        from -= 1;
        // A short name is whole, where that leaves enough for the other.
        let least = widths[from].min(if widths[from] <= 110.0 { 110.0 } else { 84.0 }).min(0.4 * both);
        widths[last] = widths[last].min(both - least);
        widths[from] = widths[from].min(both - widths[last]);
    }
    if let Some(w) = widths.last_mut() {
        *w = w.min(room).max(0.0);
    }
    (from, widths)
}

/// How wide the files are in a window so wide, with nothing chosen.
pub fn room(w: f32) -> f32 {
    w - SIDE
}

/// Where the path stands in a window so wide, with nothing else open beside it.
pub fn crumbs_at(w: f32) -> Rect {
    let from = SIDE + PAD + 88.0 + 12.0;
    let view = w - 14.0 - 22.0 - 54.0;
    Rect::new(from, ROW, view - 34.0 - 44.0 - 12.0 - from, 44.0)
}

/// Where the rows of a folder are, not scrolled.
/// Rows that belong together under a name: from which one on, and how many, folded away or not.
#[derive(Clone, PartialEq, Debug)]
pub struct Part {
    pub at: usize,
    pub name: &'static str,
    pub many: usize,
}

/// The rows to be shown, and the parts they fall into: on Home the files opened last stand by themselves,
/// by date the days do.
pub fn parts(rows: &[Row], all: impl Iterator<Item = usize>, path: &str, by: usize, folded: &HashSet<&'static str>) -> (Vec<usize>, Rc<[Part]>) {
    let ages = Ages::now();
    let (mut shown, mut parts): (Vec<usize>, Vec<Part>) = Default::default();
    for i in all {
        let name = match path {
            // Only those have a date.
            HOME => (rows[i].date != 0).then_some("Recent files"),
            _ => (by == 1).then(|| ages::NAMES[ages.of(rows[i].date)]),
        };
        if let Some(name) = name {
            if parts.last().is_none_or(|p| p.name != name) {
                parts.push(Part { at: shown.len(), name, many: 0 });
            }
            if let Some(p) = parts.last_mut() {
                p.many += 1;
            }
            if folded.contains(name) {
                continue;
            }
        }
        shown.push(i);
    }
    (shown, parts.into())
}

/// What is written beside a name: easy to read, and still not the name.
pub fn quiet(ink: &Ink) -> ui::ink::Rgba {
    faded(ink.text, 0.76)
}

pub struct Layout {
    pub grid: bool,
    pub cols: usize,
    pub parts: Rc<[Part]>,
    /// How wide the page is beside the sidebar.
    wide: f32,
    tile: f32,
    line: f32,
}

/// A piece of a row: where, what, its size, weight and side, and whether it is the name.
pub type Words = (Rect, String, f32, Weight, Side, bool);

impl Layout {
    pub fn new(wide: f32, grid: bool, parts: Rc<[Part]>, conf: &Config) -> Self {
        let cols = (((wide - 2.0 * PAD) / TILE.0) as usize).max(1);
        Self { grid, cols, parts, wide, tile: TILE.1 + if conf.facts { FACT } else { 0.0 }, line: LINES[if conf.compact { 0 } else { conf.rows.min(2) }] }
    }

    /// How many stand side by side, and how high a line of them is.
    fn step(&self) -> (usize, f32) {
        if self.grid { (self.cols, self.tile) } else { (1, self.line) }
    }

    /// The first row after so many names of parts, and where it stands.
    fn begin(&self, parts: usize) -> (usize, f32) {
        let (cols, high) = self.step();
        let (mut first, mut y) = (0, TOP + 6.0 + if self.grid { 0.0 } else { HEAD });
        for p in &self.parts[..parts] {
            // Right below the head of the list, or below a part folded away, the name stands closer.
            y += high * (p.at - first).div_ceil(cols) as f32 + if p.at > first { PART } else { CLOSE };
            first = p.at;
        }
        (first, y)
    }

    pub fn place(&self, i: usize) -> Rect {
        let (cols, high) = self.step();
        let (first, y) = self.begin(self.parts.partition_point(|p| p.at <= i));
        let y = y + high * ((i - first) / cols) as f32;
        if self.grid {
            let step = (self.wide - 2.0 * PAD) / cols as f32;
            Rect::new(SIDE + PAD + step * ((i - first) % cols) as f32 + (step - TILE.0) / 2.0, y, TILE.0, high)
        } else {
            Rect::new(SIDE + PAD, y, self.wide - 2.0 * PAD, high)
        }
    }

    /// Where the name of a part stands.
    pub fn title(&self, part: usize) -> Rect {
        Rect::new(SIDE + PAD, self.begin(part + 1).1 - 36.0, self.wide - 2.0 * PAD, 28.0)
    }

    /// Where `n` rows end.
    fn end(&self, n: usize) -> f32 {
        let (cols, high) = self.step();
        let (first, y) = self.begin(self.parts.len());
        y + high * (n - first).div_ceil(cols) as f32
    }

    /// Of a row at `r`.
    pub fn icon(&self, r: Rect) -> Rect {
        if self.grid { Rect::around(point(r.center().x, r.y + 46.0), 64.0, 64.0) } else { Rect::around(point(r.x + 26.0, r.center().y), 22.0, 22.0) }
    }

    pub fn name(&self, r: Rect) -> Rect {
        if self.grid { Rect::new(r.x + 9.0, r.y + 88.0, r.w - 18.0, 28.0) } else { Rect::new(r.x + 50.0, r.y, r.w * 0.5 - 50.0, r.h) }
    }

    /// All that is written in a row, its name first. `short`: endings are hidden, by Windows' setting.
    pub fn words(&self, r: Rect, row: &Row, short: bool, facts: bool) -> Vec<Words> {
        let hidden = !row.dir && !row.ext().is_empty() && (short || matches!(row.ext(), "lnk" | "url"));
        let name = std::path::Path::new(row.name()).file_stem().filter(|_| hidden).map_or_else(|| row.name().to_string(), |s| s.to_string_lossy().into_owned());
        let at = self.name(r);
        if self.grid {
            let mut all = vec![(at, name, 13.5, Weight::Medium, Side::Middle, true)];
            if facts {
                let fact = if !row.dir || row.size < sizes::NONE { folder::bytes(row.size) } else { folder::day(row.date) };
                all.push((Rect::new(at.x, at.bottom() - 2.0, at.w, FACT), fact, 12.0, Weight::Regular, Side::Middle, false));
            }
            return all;
        }
        let col = |from: f32, to: f32| Rect::new(r.x + r.w * from, r.y, r.w * (to - from) - 14.0, r.h);
        let kind = if row.ext() == "drive" { "Drive".into() } else if row.dir { "Folder".into() } else if row.ext().is_empty() { "File".into() } else { row.ext().to_uppercase() };
        let mut all = vec![
            (at, name, 15.0, Weight::Regular, Side::Left, true),
            (col(0.52, 0.76), folder::when(row.date), 14.0, Weight::Regular, Side::Left, false),
            (col(0.76, 0.88), kind, 14.0, Weight::Regular, Side::Left, false),
        ];
        if row.size != sizes::NONE {
            let size = if row.size == sizes::SOON { "\u{2026}".into() } else { folder::bytes(row.size) };
            all.push((col(0.88, 1.0), size, 14.0, Weight::Regular, Side::Right, false));
        }
        all
    }
}

/// A line with the words in it, each on a wash of the accent.
fn marked(ui: &Ui, r: Rect, line: &within::Line, seen: f32) {
    let (size, weight) = (13.5, Weight::Regular);
    for &(from, to) in &line.marks {
        let x = ui.paint.width(&line.text[..from], size, weight);
        let w = ui.paint.width(&line.text[from..to], size, weight);
        if x + w <= r.w {
            ui.paint.plate(Rect::new(r.x + x - 1.0, r.center().y - 10.0, w + 2.0, 20.0), 5.0, faded(ui.ink.accent, 0.3 * seen));
        }
    }
    ui.paint.text(r, &line.text, size, weight, Side::Left, faded(ui.ink.text, 0.82 * seen));
}

/// A number that tells one picture from another.
fn print_of(face: &first::Face) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::hash::DefaultHasher::new();
    face.hash(&mut h);
    h.finish().max(1)
}

fn parent(path: &str) -> Option<String> {
    if path == HOME {
        return None;
    }
    if path == BIN || path == RECENT || path == beyond::NET {
        return Some(HOME.into());
    }
    // What a computer shares lies in it, and it in the network.
    if let Some(far) = path.strip_prefix(r"\\").filter(|f| !f.starts_with(['?', '.'])) {
        return Some(match far.trim_end_matches('\\').rsplit_once('\\') {
            Some((up, _)) if up.to_lowercase().starts_with("wsl") && !up.contains('\\') => HOME.into(),
            Some((up, _)) => format!(r"\\{up}"),
            None => beyond::NET.into(),
        });
    }
    Some(std::path::Path::new(path).parent().map_or_else(|| HOME.to_string(), |p| p.to_string_lossy().into_owned()))
}

impl Files {
    pub fn new(dev: &Device, size: (u32, u32), scale: f32, dark: bool, to: isize, path: &str, select: Option<String>, ahead: folder::Ahead) -> Result<Self> {
        let mut ui = Ui::new(dev, size, scale, dark)?;
        ui.ink = Ink::page(dark);
        crate::ground::lay(&ui);
        let conf = Config::load();
        let (send, get) = channel();
        let post = Post { to, send };
        if to != 0 {
            fileops::tells(Some(post.clone()));
        }
        let mut out = Self {
            ui,
            maximized: false,
            high_unit: None,
            held: Held::default(),
            wish: None,
            tabs: vec![Tab::new(path)],
            now: 0,
            closed_tabs: Vec::new(),
            rows: Vec::new(),
            shown: Vec::new(),
            trouble: None,
            chosen: HashSet::new(),
            anchor: 0,
            cursor: None,
            focus_ring: false,
            bare: 0,
            there: false,
            kept: first::faces(),
            learned: HashMap::new(),
            grid: !conf.list,
            sort: (0, false),
            archive: None,
            far: Vec::new(),
            strip: tabs::Strip::default(),
            hovers: None,
            lifted: None,
            tall: 0.0,
            typing: None,
            line: Line::default(),
            bar: Rect::default(),
            typed: Field::default(),
            query: String::new(),
            left: None,
            doomed: Vec::new(),
            contents: false,
            lines: HashMap::new(),
            stale: false,
            looking: false,
            awaited: select,
            naming_next: false,
            menu: Popup::default(),
            menu_at: Point::default(),
            turns: false,
            extra: Commands::default(),
            asks: 1 << 63,
            full: None,
            note: None,
            peek: None,
            looks: Arc::default(),
            pane: Default::default(),
            batch: None,
            split: None,
            alert: None,
            waits: None,
            later: Vec::new(),
            jobs: Vec::new(),
            paned: false,
            slip: 0.0,
            band: None,
            hand: None,
            last: None,
            drives: Vec::new(),
            places: folder::pins(conf.places.as_deref()),
            side_hand: None,
            side_off: 0.0,
            side_most: 0.0,
            aside: String::new(),
            parts: Rc::new([]),
            folded: HashSet::new(),
            conf,
            faces: HashMap::new(),
            over: None,
            aimed: None,
            spots: Vec::new(),
            asked: HashSet::new(),
            fetch: Faces::new(post.clone(), (64.0 * scale).ceil().max(64.0) as i32),
            post,
            get,
            turn: Arc::default(),
            watch: None,
            frame: 0,
            fresh: true,
            asked_for: false,
            old: None,
            said: Default::default(),
            cols: 1,
            act: Vec::new(),
        };
        folder::read_drives(out.post.clone());
        static TIDIED: std::sync::Once = std::sync::Once::new();
        TIDIED.call_once(|| {
            let _ = std::thread::spawn(inside::tidy);
        });
        side::fold(&out.ui, out.conf.side_away, true);
        out.settle();
        out.ahead(ahead);
        Ok(out)
    }

    /// The picture of a window without a folder in it.
    pub fn plate(dev: &Device, key: &first::Key) -> Result<first::Plate> {
        let (send, ahead) = channel();
        let _ = send.send((Ok(Vec::new()), (0, false, true)));
        let mut files = Self::new(dev, key.size, key.scale, key.dark, 0, &key.path, None, ahead)?;
        files.show_as(key.view);
        files.ui.still = true;
        files.bare = 1;
        for _ in 0..200 {
            files.ready();
            files.frame(1.0 / 60.0)?;
            if !files.drives.is_empty() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        files.frame(1.0 / 60.0)?;
        let pixels = files.ui.board.read()?;
        files.bare = 2;
        files.frame(1.0 / 60.0)?;
        let side = first::Plate::left(&files.ui.board.read()?, key.size, key.scale);
        Ok(first::Plate { pixels, side, spots: files.spots.clone() })
    }

    /// The file it was opened for gets a new name as soon as it is there.
    pub fn name_when_there(&mut self, on: bool) {
        self.naming_next = on;
    }

    /// The folders of all tabs and which one is in front.
    pub fn tabs(&self) -> (Vec<String>, usize) {
        (self.tabs.iter().map(|t| t.path.clone()).collect(), self.now)
    }

    /// Restores split view at the given divider ratio without animation.
    pub fn restore_split(&mut self, ratio: f32) {
        if self.split.is_none() {
            let path = self.path();
            self.split = Some(Box::new(split::Split::new(self.post.to, &path, &self.conf, ratio)));
            self.ui.put(id("files-split"), 0, 1.0);
        }
    }

    /// Selects all visible items and opens the batch rename sheet (for screenshots).
    pub fn batch_film(&mut self) {
        self.chosen = self.shown_paths().into_iter().collect();
        self.batch_rename();
    }

    /// Selects `name` and opens its right-click menu, plus the Picture submenu if it is a picture.
    pub fn pic_menu_film(&mut self, name: &str) {
        if let Some(i) = self.shown.iter().position(|r| self.rows[*r].name().eq_ignore_ascii_case(name)) {
            self.choose_only(i);
            let p = self.place(i);
            self.ask(point(p.x + 80.0, p.center().y));
            self.menu.turn(Some(Pick::Picture));
        }
    }

    /// Opens the header bar "More" menu (for screenshots).
    pub fn bar_more_film(&mut self) {
        let b = self.ui.board.bounds();
        let more_rect = Rect::around(point(b.right() - 36.0, ROW + 22.0), 44.0, 44.0);
        let rows = List::default()
            .and([
                choice("Split view", self.is_split(), Pick::Split).keys("Ctrl+Shift+S"),
                choice("Preview pane", self.conf.pane, Pick::TogglePane).keys("Alt+P"),
            ])
            .and([act(Icon::Marquee, "Invert selection", Pick::Invert).on(!self.shown.is_empty()).keys("Ctrl+I")])
            .and([
                act(Icon::Add, "New tab", Pick::NewTab).keys("Ctrl+T"),
                act(Icon::Undo, "Reopen closed tab", Pick::ReopenTab).on(true).keys("Ctrl+Shift+T"),
            ]);
        self.menu_of(more_rect, rows);
    }

    /// Current split view state `(open, ratio)` for persistence on close.
    pub fn saved_split(&self) -> (bool, f32) {
        self.split_state().unwrap_or((false, 0.5))
    }

    /// Puts more tabs beside the one it was made with, which stays in front as number `now`.
    pub fn beside(&mut self, mut paths: Vec<String>, now: usize) {
        if now < paths.len() {
            paths.remove(now);
            self.tabs.splice(0..0, paths.drain(..now).map(|p| Tab::new(&p)));
            self.tabs.extend(paths.iter().map(|p| Tab::new(p)));
            self.now = now;
        }
    }

    pub fn title(&self) -> String {
        if let Some(w) = &self.wish {
            return w.title().into();
        }
        title(&self.tabs[self.now].path)
    }

    /// What was read before the window was there. The first frame waits a moment for it, to come with its
    /// contents.
    fn ahead(&mut self, ahead: folder::Ahead) {
        let turn = self.turn.fetch_add(1, Relaxed) + 1;
        match ahead.recv_timeout(std::time::Duration::from_millis(60)) {
            Ok(rows) => {
                let _ = self.post.send.send(Got::Rows(turn, rows));
                self.ready();
            }
            Err(_) => {
                let post = self.post.clone();
                std::thread::spawn(move || ahead.recv().map(|rows| post.give(Got::Rows(turn, rows))));
            }
        }
    }

    /// Whether a picture is worth keeping: of a kind of file, of a place or of a drive.
    fn lasting(&self, key: &str) -> bool {
        first::shared(key) || self.places.iter().any(|p| p.1 == key) || self.drives.iter().any(|d| d.path == key)
    }

    pub fn show_as(&mut self, v: views::View) {
        (self.grid, self.sort) = (!v.list, (v.by, v.down));
        self.arrange();
    }

    /// Whether the folder was read.
    pub fn filled(&self) -> bool {
        self.trouble.is_some() || !self.rows.is_empty()
    }

    pub fn post(&self) -> Post {
        self.post.clone()
    }

    pub fn path(&self) -> String {
        self.tabs[self.now].path.clone()
    }

    /// Lets go of the drive ourselves, then asks Windows to: what looks after a folder on it would
    /// hold it.
    fn eject(&mut self, root: String) {
        let on = |p: &str| p.get(..2).is_some_and(|d| root.starts_with(&d.to_uppercase()));
        if on(&self.path()) {
            self.go(HOME);
        }
        for t in self.tabs.iter_mut().filter(|t| on(&t.path)) {
            t.path = HOME.into();
        }
        let name = self.drives.iter().find(|d| d.path == root).map_or_else(|| root.clone(), |d| d.name.clone());
        let post = self.post.clone();
        self.note = Some("Ejecting\u{2026}");
        std::thread::spawn(move || {
            // A moment for the watch on the folder to close.
            std::thread::sleep(std::time::Duration::from_millis(250));
            let out = eject::eject(&root);
            post.give(Got::Ejected(name, out));
        });
    }

    fn ejected(&mut self, name: &str, out: bool) {
        if out {
            self.note = Some("You can take the drive out now");
            folder::read_drives(self.post.clone());
        } else {
            self.note = None;
            self.tell(&format!("\u{201c}{name}\u{201d} is still in use"), "Close what is open from it, then eject it again.");
        }
    }

    /// Looks after the folder it is in now, or the one its archive is in: that is one file.
    fn settle(&mut self) {
        let path = self.path();
        self.archive = inside::split(&path);
        self.watch = Watch::new(&self.archive.as_ref().and_then(|a| parent(&a.0)).unwrap_or(path), self.post.to);
        self.view();
    }

    /// As this folder was shown last, or as Settings say.
    fn view(&mut self) {
        let v = view(&self.path(), &self.conf);
        self.fresh |= self.grid == v.list;
        (self.grid, self.sort) = (!v.list, (v.by, v.down));
    }

    fn keep_view(&self) {
        views::keep(&self.path(), views::View { list: !self.grid, by: self.sort.0, down: self.sort.1 });
    }

    fn read(&mut self) {
        // Reading the folder would put all of its files among those found.
        if self.inside() {
            self.settle();
            return self.searched();
        }
        let turn = self.turn.fetch_add(1, Relaxed) + 1;
        self.settle();
        folder::read(self.path(), flag("Hidden"), self.sort, turn, self.turn.clone(), self.post.clone());
    }

    /// Settings changed, here or in another window.
    pub fn again(&mut self) {
        let was = std::mem::replace(&mut self.conf, Config::load());
        self.view();
        if was != self.conf {
            self.places = folder::pins(self.conf.places.as_deref());
            folder::read_drives(self.post.clone());
            self.read();
            if let Some(split) = &mut self.split {
                split.mate.read();
            }
        }
    }

    // ---- what is pinned

    fn pinned(&self, path: &str) -> bool {
        self.places.iter().any(|p| p.1.eq_ignore_ascii_case(path))
    }

    pub fn pin(&mut self, files: &[String], at: usize) {
        let mut all: Vec<String> = self.places.iter().map(|p| p.1.clone()).collect();
        let at = at.min(all.len());
        // Those that move leave their old places first.
        let before = all[..at].iter().filter(|p| files.contains(p)).count();
        all.retain(|p| !files.contains(p));
        let at = at - before;
        all.splice(at..at, files.iter().cloned());
        self.set_pins(Some(all));
    }

    fn set_pins(&mut self, pins: Option<Vec<String>>) {
        self.places = folder::pins(pins.as_deref());
        self.set(|c| c.places = pins);
        if gathered(&self.path()) {
            self.changed();
        }
    }

    fn unpin(&mut self, paths: &[String]) {
        self.set_pins(Some(self.places.iter().map(|p| p.1.clone()).filter(|p| !paths.contains(p)).collect()));
    }

    fn set(&mut self, f: impl FnOnce(&mut Config)) {
        self.conf = Config::change(f);
    }

    /// Where a new tab starts.
    pub fn start(first: usize) -> String {
        let name = ["", "Desktop", "Downloads", "Documents"][first.min(3)];
        folder::places().into_iter().find(|p| p.0 == name).map_or_else(|| HOME.into(), |p| p.1)
    }

    /// The disk changed under it: the same page, read again.
    pub fn changed(&mut self) {
        if self.query.is_empty() {
            let turn = self.turn.fetch_add(1, Relaxed) + 1;
            folder::read(self.path(), flag("Hidden"), self.sort, turn, self.turn.clone(), self.post.clone());
        }
        if let Some(split) = &mut self.split
            && split.mate.query.is_empty()
        {
            split.mate.read();
        }
    }

    fn arrive(&mut self) {
        for k in self.fetch.forget() {
            self.asked.remove(&k);
        }
        self.chosen.clear();
        (self.cursor, self.anchor, self.typing, self.band, self.hand) = (None, 0, None, None, None);
        self.query.clear();
        self.left = None;
        self.fresh = true;
        self.name_on();
        self.read();
    }

    /// Drives changed (USB plugged in or removed): refresh list and leave a vanished drive.
    pub fn devices_changed(&mut self) {
        folder::read_drives(self.post.clone());
        let cur = self.path();
        // The drive of another computer is not asked: it may take many seconds to answer.
        if cur != HOME && cur.get(1..3) == Some(":\\") && !crate::open::far(&cur) && !std::path::Path::new(&cur).exists() {
            self.go(HOME);
        }
    }

    fn go(&mut self, path: &str) {
        let tab = &mut self.tabs[self.now];
        if tab.path.eq_ignore_ascii_case(path) {
            return;
        }
        let from = std::mem::replace(&mut tab.path, path.to_string());
        // Coming back out of a folder, it is the one chosen.
        self.awaited = parent(&from).filter(|p| p.eq_ignore_ascii_case(path)).map(|_| from.clone());
        tab.back.push(from);
        tab.next.clear();
        tab.scroll = 0.0;
        self.arrive();
    }

    fn step(&mut self, back: bool) {
        let tab = &mut self.tabs[self.now];
        let (from, to) = if back { (&mut tab.back, &mut tab.next) } else { (&mut tab.next, &mut tab.back) };
        let Some(path) = from.pop() else { return };
        let left = std::mem::replace(&mut tab.path, path);
        to.push(left.clone());
        tab.scroll = 0.0;
        self.awaited = Some(left);
        self.arrive();
    }

    fn up(&mut self) {
        if let Some(p) = parent(&self.path()) {
            self.go(&p);
        }
    }

    fn new_tab(&mut self, path: &str) {
        self.tabs.push(Tab::new(path));
        self.now = self.tabs.len() - 1;
        self.arrive();
    }

    fn show_tab(&mut self, i: usize) {
        if i != self.now && i < self.tabs.len() {
            self.now = i;
            self.arrive();
        }
    }

    fn close_tab(&mut self, i: usize) {
        if self.tabs.len() == 1 {
            self.act.push(Do::Close);
            return;
        }
        let gone = self.tabs.remove(i);
        self.closed_tabs.push((gone.path, gone.back, gone.next, gone.scroll));
        if self.closed_tabs.len() > 20 {
            self.closed_tabs.remove(0);
        }
        let was = self.now;
        self.now = if i < was { was - 1 } else { was.min(self.tabs.len() - 1) };
        if i == was {
            self.arrive();
        }
    }

    fn reopen_tab(&mut self) {
        let Some((path, back, next, scroll)) = self.closed_tabs.pop() else { return };
        let mut tab = Tab::new(&path);
        tab.back = back;
        tab.next = next;
        tab.pending_scroll = Some(scroll);
        self.tabs.push(tab);
        self.now = self.tabs.len() - 1;
        self.arrive();
    }

    /// Takes in what the threads read.
    pub fn ready(&mut self) {
        let turn = self.turn.load(Relaxed);
        while let Ok(got) = self.get.try_recv() {
            match got {
                Got::Rows(t, (rows, order)) if t == turn => {
                    if rows.is_err() {
                        let cur = self.path();
                        let up = split::existing_ancestor(&cur);
                        if !up.eq_ignore_ascii_case(&cur) {
                            self.tabs[self.now].path = up;
                            self.arrive();
                            continue;
                        }
                    }
                    self.trouble = rows.as_ref().err().cloned();
                    self.rows = rows.unwrap_or_default();
                    self.arrange_from(Some(order));
                    if let Some(s) = self.tabs[self.now].pending_scroll.take() {
                        self.tabs[self.now].scroll = s;
                        self.fresh = true;
                    }
                    if self.counts() {
                        let folders = self.rows.iter().filter(|r| r.dir).map(|r| r.path().to_string()).collect();
                        sizes::count(folders, turn, self.turn.clone(), self.post.clone());
                    }
                    self.read_anew();
                    // What is gone is not chosen anymore.
                    if !self.chosen.is_empty() {
                        let there: HashSet<&str> = self.rows.iter().map(|r| r.path()).collect();
                        self.chosen.retain(|c| there.contains(c.as_str()));
                    }
                    if let Some(want) = self.awaited.take() {
                        if let Some(i) = self.shown.iter().position(|i| self.rows[*i].path().eq_ignore_ascii_case(&want)) {
                            self.choose_only(i);
                            if std::mem::take(&mut self.naming_next) {
                                self.name();
                            }
                        } else if self.naming_next {
                            self.awaited = Some(want);
                        }
                    }
                }
                Got::Found(t, rows) if t == turn => {
                    if folder::join(&mut self.rows, rows) {
                        self.arrange();
                    }
                }
                Got::Inside(t, hits, done) if t == turn => {
                    if std::mem::take(&mut self.stale) {
                        self.rows.clear();
                        self.lines.clear();
                    }
                    for (row, line) in hits {
                        self.lines.insert(row.path().to_string(), line);
                        self.rows.push(row);
                    }
                    self.looking = !done;
                    self.arrange();
                }
                Got::Icon(key, image) => {
                    self.asked.remove(&key);
                    let image = image.map(|i| (i.width, i.height, i.to_premultiplied_bgra()));
                    let print = image.as_ref().map_or(0, print_of);
                    // The same as is on show already, mostly.
                    if print != 0 && self.faces.get(&key).is_some_and(|f| f.2 == print && f.0.is_some()) {
                        continue;
                    }
                    let pic = image.as_ref().and_then(|face| self.picture(face, print));
                    if let Some(face) = image.filter(|_| self.lasting(&key)) {
                        // Only what the file does not hold already is written to it.
                        if self.kept.get(&key).and_then(first::Squeezed::face).as_ref() == Some(&face) {
                            self.learned.remove(&key);
                        } else {
                            self.learned.insert(key.clone(), face);
                        }
                    }
                    self.faces.insert(key, (pic, self.frame, print));
                }
                Got::Drives(d, far) => (self.drives, self.far) = (d, far),
                Got::Ejected(name, out) => self.ejected(&name, out),
                Got::Below(dir, names) => {
                    let here = self.path();
                    self.line.below(dir, names, &here);
                }
                Got::Goes(to) => {
                    if to == Goes::Nowhere {
                        self.note = Some("Could not find a folder, a file or a program by that name");
                    } else if self.typing.as_ref().is_some_and(|t| t.0 == Typing::Path) {
                        self.typing = None;
                    }
                    if let Goes::Folder(to) = to {
                        self.go(&to);
                    }
                }
                Got::Look(t, seen) if t == self.looks.load(Relaxed) => {
                    let pic = |i: shelldata::Image| self.ui.paint.picture(i.width, i.height, &i.to_premultiplied_bgra()).ok();
                    if let Some(p) = &mut self.peek {
                        match seen {
                            Seen::Picture(i) => p.picture = pic(i),
                            Seen::Face(i) => p.picture = i.and_then(pic),
                            Seen::Words(w) => p.words = Some(w),
                            Seen::Holds(a, b, c, d) => p.holds = Some((a, b, c, d)),
                        }
                    }
                }
                Got::Beside(t, seen) if self.pane_turn(t) => self.pane_got(seen),
                Got::Facts(t, facts) if self.pane_turn(t) => self.pane_facts(facts),
                Got::Sum(t, sum) if self.pane_turn(t) => self.pane_sum(sum),
                Got::Weight(t, path, n) if t == turn => {
                    if let Some(r) = self.rows.iter_mut().find(|r| r.path() == path) {
                        r.size = n;
                    }
                    if self.sort.0 == 3 {
                        self.arrange();
                    }
                }
                Got::Out(drag, Ok(files)) => {
                    self.note = None;
                    if !drag {
                        self.start_all(files);
                    } else if self.ui.pointer.down {
                        self.act.push(Do::Drag(files));
                    } else {
                        self.lifted = None;
                    }
                }
                Got::Out(_, Err(why)) => (self.note, self.lifted) = (Some(why), None),
                Got::Packed(Ok(path)) if self.archive.is_some() => {
                    self.note = None;
                    let at = std::path::Path::new(&path);
                    if at.is_dir() {
                        self.go(&path);
                    } else if let Some(dir) = at.parent() {
                        self.go(&dir.to_string_lossy());
                        self.awaited = Some(path);
                    }
                }
                Got::Packed(Ok(path)) => {
                    self.note = None;
                    // Shown as soon as the folder is read again.
                    self.awaited = Some(path);
                    self.read();
                }
                Got::Edit(path) => {
                    self.note = None;
                    self.awaited = Some(path);
                    self.naming_next = true;
                    self.read();
                }
                Got::PictureDone(what) => fileops::record_picture(what),
                Got::Packed(Err(why)) => {
                    self.note = None;
                    if !why.is_empty() {
                        self.tell("That did not work", why);
                    }
                }
                Got::Failed(why) => {
                    self.tell("That did not work", &why);
                    self.read();
                }
                Got::Job(job) => self.jobs.push(job),
                Got::Step => {}
                Got::Told(fine) => self.told(fine),
                Got::Clash(..) if self.asking() => self.later.push(got),
                Got::Clash(what, files, names, clip) => self.clash(what, files, &names, clip),
                Got::Rows(..) | Got::Found(..) | Got::Inside(..) | Got::Look(..) | Got::Weight(..) | Got::Beside(..) | Got::Facts(..) | Got::Sum(..) => {}
            }
        }
    }

    /// Whether the folders on show get their sizes.
    fn counts(&self) -> bool {
        let path = self.path();
        self.conf.weigh && self.query.is_empty() && self.archive.is_none() && !gathered(&path) && path != BIN && !path.starts_with(r"\\")
    }

    /// Sorts the rows and picks out those the search is about.
    fn arrange(&mut self) {
        self.arrange_from(None);
    }

    /// `lie`: how the rows are sorted already, where that is known.
    fn arrange_from(&mut self, lie: Option<folder::Order>) {
        if self.path() != HOME {
            let counts = self.counts();
            for r in self.rows.iter_mut().filter(|r| r.dir && counts) {
                r.size = sizes::known(r.path()).unwrap_or(sizes::SOON);
            }
            // The sizes of folders were only put in now.
            if self.sort.0 == 3 || lie != Some((self.sort.0, self.sort.1, self.conf.folders_first)) {
                folder::sort(&mut self.rows, self.sort.0, self.sort.1, self.conf.folders_first);
            }
        }
        let words = seek::Query::new(&self.query, seek::Clock::now());
        let path = self.path();
        let inside = self.inside();
        let order = if !inside && !words.terms.is_empty() && self.sort == (0, false) { folder::nearest(&self.rows, &self.query) } else { (0..self.rows.len()).collect() };
        let all = if inside { order } else { folder::asked_for(&self.rows, order, &words, &path) };
        let all = all.into_iter().filter(|i| self.wish.as_ref().is_none_or(|w| w.shows(&self.rows[*i])));
        (self.shown, self.parts) = parts(&self.rows, all, &path, self.sort.0, &self.folded);
    }

    fn searched(&mut self) {
        self.tabs[self.now].scroll = 0.0;
        self.chosen.clear();
        self.cursor = None;
        self.arrange();
        let turn = self.turn.fetch_add(1, Relaxed) + 1;
        let (path, words) = (self.path(), self.query.to_lowercase());
        if words.is_empty() {
            self.put_back();
            folder::read(path, flag("Hidden"), self.sort, turn, self.turn.clone(), self.post.clone());
        } else if self.inside() {
            // What was found for the words before stays until the first of these is there.
            (self.stale, self.looking) = (true, true);
            within::search(path, words, flag("Hidden"), turn, self.turn.clone(), self.post.clone());
        } else if path != BIN && path != RECENT {
            folder::search(path, words, flag("Hidden"), turn, self.turn.clone(), self.post.clone());
        }
    }

    /// Whether what is on show was looked for inside files.
    fn inside(&self) -> bool {
        self.contents && !self.query.is_empty() && self.searches_inside()
    }

    fn searches_inside(&self) -> bool {
        let path = self.path();
        self.archive.is_none() && path != BIN && path != RECENT && path != beyond::NET
    }

    /// Tiles, unless there is a line to be read beside each name.
    fn tiles(&self) -> bool {
        self.grid && !self.inside()
    }

    // ---- what is chosen

    fn row(&self, i: usize) -> Option<&Row> {
        self.rows.get(*self.shown.get(i)?)
    }

    fn choose_only(&mut self, i: usize) {
        if let Some(p) = self.row(i).map(|r| r.path().to_string()) {
            self.chosen = HashSet::from([p]);
            (self.anchor, self.cursor) = (i, Some(i));
            self.reveal(i);
        }
    }

    fn shown_paths(&self) -> Vec<String> {
        self.shown.iter().map(|i| self.rows[*i].path().to_string()).collect()
    }

    fn choose(&mut self, i: usize) {
        if self.wish.as_ref().is_some_and(wish::Wish::single) {
            self.held = Held::default();
        }
        let all = self.shown_paths();
        super::select::choose(&all, &mut self.chosen, &mut self.anchor, &mut self.cursor, i, self.held.ctrl, self.held.shift);
        self.focus_ring = false;
    }

    fn invert_selection(&mut self) {
        if self.wish.as_ref().is_some_and(wish::Wish::single) {
            return;
        }
        let all = self.shown_paths();
        self.chosen = super::select::invert(&all, &self.chosen);
    }

    /// In the order they stand in.
    fn picked(&self) -> Vec<String> {
        self.shown.iter().map(|i| self.rows[*i].path()).filter(|p| self.chosen.contains(*p)).map(String::from).collect()
    }

    fn open(&mut self) {
        if self.wish.is_some() {
            return self.wished();
        }
        // First it has to come back from there.
        if self.path() == BIN {
            return self.look();
        }
        let picked: Vec<Row> = self.shown.iter().map(|i| &self.rows[*i]).filter(|r| self.chosen.contains(r.path())).cloned().collect();
        if let [one] = picked.as_slice()
            && (one.dir || self.conf.enter && self.archive.is_none() && zip::known(one.ext()))
        {
            let path = one.path().to_string();
            self.go(&path);
            return;
        }
        let (dirs, files): (Vec<Row>, Vec<Row>) = picked.into_iter().partition(|r| r.dir);
        for r in dirs {
            self.new_tab(r.path());
        }
        let files: Vec<String> = files.into_iter().map(|r| r.path().to_string()).collect();
        if self.archive.is_some() && !files.is_empty() {
            self.note = Some("Opening\u{2026}");
            folder::take_out(files, false, self.post.clone());
        } else {
            self.start_all(files);
        }
    }

    fn start_all(&mut self, files: Vec<String>) {
        if self.wish.is_some() {
            return self.give(files);
        }
        for f in files {
            // An archive in an archive is one more folder.
            if self.conf.enter && self.archive.is_some() && zip::known(&folder::ending(&f)) {
                self.go(&f);
            } else {
                crate::open::start(&crate::open::Start::Path(f));
            }
        }
    }

    /// The archive on show can be changed, or there is none.
    fn changeable(&mut self) -> bool {
        if self.path() == BIN {
            self.note = Some("The Recycle Bin only takes things to throw away");
            return false;
        }
        if beyond::is(&self.path()) {
            self.note = Some("Could not do that: open one of the folders first");
            return false;
        }
        let fine = self.archive.as_ref().is_none_or(|a| inside::writable(&a.0));
        if !fine {
            self.note = Some("Could not do that: only ZIP archives can be changed");
        }
        fine
    }

    /// The middle button went up: a folder opens behind, a tab closes.
    pub fn middle(&mut self) {
        if self.asking() {
            return;
        }
        let Some(at) = self.ui.pointer.at else { return };
        if let Some(i) = self.strip.at.iter().position(|r| inside(*r, at)) {
            self.close_tab(i);
        } else if at.x > self.side_end() && at.y > self.top() {
            let bin = self.path() == BIN;
            let enter = self.conf.enter;
            let row = (0..self.shown.len()).find(|i| inside(self.place(*i), at)).and_then(|i| self.row(i)).filter(|r| opens_in_tab(bin, r.dir, r.ext(), enter));
            if let Some(path) = row.map(|r| r.path().to_string()) {
                self.tabs.push(Tab::new(&path));
            }
        } else if let Some(path) = self.spots.iter().find(|s| inside(s.0, at)).map(|s| s.1.clone()) {
            self.tabs.push(Tab::new(&path));
        }
    }

    fn name(&mut self) {
        if self.chosen.len() > 1 && self.path() != BIN && !gathered(&self.path()) && self.archive.is_none() {
            return self.batch_rename();
        }
        if let Some(r) = self.cursor.and_then(|i| self.row(i)).filter(|r| r.ext() != "drive" && self.path() != BIN && self.chosen.contains(r.path())) {
            // The ending stays as it is unless it is typed over.
            let whole = r.name().chars().count();
            let stem = if r.dir || r.ext().is_empty() { whole } else { whole - r.ext().chars().count() - 1 };
            self.typing = Some((Typing::Name, Field::new(r.name(), stem)));
        }
    }

    fn named(&mut self, new: String) {
        let new = new.trim().to_string();
        if let Some(r) = self.cursor.and_then(|i| self.row(i)).cloned()
            && !new.is_empty()
            && new != r.name()
            && self.changeable()
        {
            let to = std::path::Path::new(r.path()).with_file_name(&new).to_string_lossy().into_owned();
            fileops::run(File::Rename(new.clone()), vec![r.path().to_string()]);
            // Shown at once; the disk confirms it a moment later, or puts the old name back.
            if let Some(i) = self.cursor.and_then(|i| self.shown.get(i).copied()) {
                self.rows[i] = self.rows[i].moved(&new, &to);
            }
            self.chosen = HashSet::from([to.clone()]);
            self.awaited = Some(to);
        }
    }

    fn delete(&mut self) {
        let gone = self.picked();
        if self.path() == BIN {
            if !gone.is_empty() {
                self.act(Pick::AskWipe);
            }
            return;
        }
        if gone.is_empty() || self.path() == HOME || !self.changeable() {
            return;
        }
        // With Shift it is for good, which is asked first. In an archive there is one way only.
        if self.held.shift && self.archive.is_none() {
            return self.act(Pick::AskWipe);
        }
        // Off the page at once. If the disk disagrees, the next reading brings it back.
        self.rows.retain(|r| !self.chosen.contains(r.path()));
        self.chosen.clear();
        self.arrange();
        self.cursor = None;
        fileops::run(File::Delete, gone);
    }

    /// A new folder, or an empty text file, that asks for its name.
    fn make(&mut self, text: bool) {
        let path = self.path();
        if gathered(&path) || !self.changeable() {
            return;
        }
        let name = (1..)
            .map(|n| {
                let (name, end) = if text { ("New text file", ".txt") } else { ("New folder", "") };
                if n == 1 { format!("{name}{end}") } else { format!("{name} ({n}){end}") }
            })
            .find(|n| !self.rows.iter().any(|r| r.name().eq_ignore_ascii_case(n)))
            .unwrap_or_default();
        let to = std::path::Path::new(&path).join(&name).to_string_lossy().into_owned();
        (self.awaited, self.naming_next) = (Some(to), true);
        fileops::run(if text { File::Text(path) } else { File::Folder(path) }, Vec::new());
    }

    fn sure(&mut self, title: String, about: &str, yes: &'static str, pick: Pick) {
        self.alert = Some(Alert::new(&self.ui, self.ui.clicked.get(), title, about, [("Cancel", Tone::Cancel, Pick::Keep), (yes, Tone::Red, pick)]));
    }

    fn tell(&mut self, title: &str, about: &str) {
        self.alert = Some(Alert::new(&self.ui, Rect::default(), title, about, [("OK", Tone::Plain, Pick::Keep)]));
    }

    /// Where these go there are others of their names.
    fn clash(&mut self, what: File, files: Vec<String>, taken: &[String], clip: bool) {
        use fileops::Way;
        let name = |p: &str| std::path::Path::new(p).file_name().unwrap_or_default().to_string_lossy().into_owned();
        let to = if let File::Put(to, _) = &what { name(to) } else { String::new() };
        let place = if to.is_empty() { "There".into() } else { format!("In \u{201c}{to}\u{201d} there") };
        let (title, about) = match taken {
            [one] => (format!("Replace \u{201c}{}\u{201d}?", name(one)), format!("{place} is one with this name already.")),
            all => (format!("Replace {} items?", all.len()), format!("{place} are {} with the same names already.", all.len())),
        };
        self.waits = Some((what, files, clip));
        let picks = [("Cancel", Tone::Cancel, Pick::Keep), ("Skip", Tone::Plain, Pick::Taken(Way::Skip)), ("Keep both", Tone::Plain, Pick::Taken(Way::Both)), ("Replace", Tone::Main, Pick::Taken(Way::Replace))];
        // With nothing else to bring, to skip it is to cancel.
        let all = self.waits.as_ref().is_some_and(|w| w.1.len() == taken.len());
        self.alert = Some(Alert::new(&self.ui, Rect::default(), title, about, picks.into_iter().filter(|p| !all || p.0 != "Skip")));
    }

    fn draw_alert(&mut self) {
        let Some(alert) = &mut self.alert else { return };
        let mut done = false;
        let picked = alert.draw(&self.ui, &mut done);
        if done {
            self.alert = None;
            if let Some(Got::Clash(what, files, names, clip)) = self.later.pop() {
                self.clash(what, files, &names, clip);
            }
        }
        if let Some(pick) = picked {
            self.act(pick);
        }
    }

    /// What takes a while, each on a card in the corner.
    fn draw_jobs(&mut self) {
        let b = self.ui.board.bounds();
        let right = b.right() - 18.0 - pane::WIDE * self.open_by();
        let floor = b.bottom() - 58.0 - self.foot();
        crate::job::cards(&self.ui, &mut self.jobs, None, right, floor, 0.4);
    }

    /// Whether a question or sheet is open: it alone takes keys and clicks.
    fn asking(&self) -> bool {
        self.alert.as_ref().is_some_and(Alert::is_open) || self.batch.as_ref().is_some_and(|b| b.open)
    }

    fn act(&mut self, pick: Pick) {
        let picked = self.picked();
        let at = self.menu_at;
        let binned = |post: Post, wrong: &'static str| {
            move |fine: bool| {
                if !fine {
                    post.give(Got::Packed(Err(wrong)));
                }
                post.again();
            }
        };
        match pick {
            Pick::Keep => self.waits = None,
            Pick::Swap => self.replace(),
            Pick::Type(n) => self.kind_is(n),
            Pick::Types(page) => self.kinds_menu(page),
            Pick::Item(i, n) => self.item_is(i, n),
            Pick::Items(i, page) => self.items_menu(i, Some(page)),
            Pick::Drop(n) => self.open_as(n),
            Pick::Taken(way) => {
                if let Some((what, files, clip)) = self.waits.take() {
                    fileops::run_as(what, files, way, clip);
                }
            }
            // What was asked about goes, whatever has been picked since.
            Pick::Wipe => {
                let doomed = std::mem::take(&mut self.doomed);
                self.rows.retain(|r| !doomed.iter().any(|d| d == r.path()));
                self.chosen.clear();
                self.cursor = None;
                self.arrange();
                if self.path() == BIN {
                    bin::run(doomed, false, binned(self.post.clone(), "Could not delete all of it"));
                } else {
                    fileops::run(File::Wipe, doomed);
                }
            }
            Pick::Restore => {
                self.rows.retain(|r| !self.chosen.contains(r.path()));
                self.chosen.clear();
                self.cursor = None;
                self.arrange();
                bin::run(picked, true, binned(self.post.clone(), "Could not put all of it back"));
            }
            Pick::AskWipe => {
                self.doomed = self.picked();
                let names: Vec<_> = self.rows.iter().filter(|r| self.doomed.iter().any(|d| d == r.path())).map(|r| r.name().to_string()).collect();
                let title = if let [one] = names.as_slice() { format!("Delete \u{201c}{one}\u{201d}?") } else { format!("Delete {} items?", names.len()) };
                self.sure(title, if names.len() == 1 { "It will be gone for good. You can\u{2019}t undo this." } else { "They will be gone for good. You can\u{2019}t undo this." }, "Delete", Pick::Wipe);
            }
            Pick::AskAll => {
                let n = self.rows.len();
                let about = if n == 1 { "The one item in it goes back to where it was.".into() } else { format!("All {n} items in it go back to where they were.") };
                let words = [("Cancel", Tone::Cancel, Pick::Keep), ("Restore", Tone::Plain, Pick::All)];
                self.alert = Some(Alert::new(&self.ui, self.ui.clicked.get(), "Restore everything?", &about, words));
            }
            Pick::All => {
                self.chosen = self.rows.iter().map(|r| r.path().to_string()).collect();
                self.shown = (0..self.rows.len()).collect();
                self.act(Pick::Restore);
            }
            Pick::AskEmpty => {
                let n = self.rows.len();
                self.sure("Empty the Recycle Bin?".into(), &if n == 1 { "The one item in it will be gone for good. You can\u{2019}t undo this.".into() } else { format!("All {n} items in it will be gone for good. You can\u{2019}t undo this.") }, "Empty", Pick::Empty);
            }
            Pick::Empty => {
                self.rows.clear();
                self.chosen.clear();
                self.cursor = None;
                self.arrange();
                fileops::run(File::EmptyNow, Vec::new());
            }
            // What lies in the bin has another name there.
            Pick::Cut | Pick::Copy | Pick::Path | Pick::Zip(_) | Pick::Terminal | Pick::Pin | Pick::Unpin if self.path() == BIN => {}
            Pick::Open => self.open(),
            Pick::Look => self.look(),
            Pick::Tab => {
                if let Some(p) = picked.first() {
                    self.new_tab(p);
                }
            }
            Pick::Cut => fileops::run(File::Cut, picked),
            Pick::Copy => fileops::run(File::Copy, picked),
            Pick::Path => fileops::run(File::Names, if picked.is_empty() { vec![self.path()] } else { picked }),
            Pick::Rename => self.name(),
            Pick::Delete => self.delete(),
            Pick::With if self.archive.is_some() => fileops::run(File::OpenWith, picked),
            Pick::With => self.act.extend(picked.first().cloned().map(Do::With)),
            Pick::Mount => picked.iter().for_each(|p| crate::open::verb(p, "mount")),
            // "Run with PowerShell" goes by this name among programs.
            Pick::Script => picked.iter().for_each(|p| crate::open::verb(p, "0")),
            Pick::Wall => {
                picked.into_iter().next().into_iter().for_each(crate::viewer::wallpaper);
                self.note = Some("Set as wallpaper");
            }
            Pick::Admin => fileops::run(File::Administrator, picked),
            Pick::Properties => fileops::run(File::Properties, if picked.is_empty() { vec![self.path()] } else { picked }),
            Pick::Paste if !gathered(&self.path()) && self.changeable() => fileops::run(File::Paste(self.path()), Vec::new()),
            Pick::Paste => {}
            // What lies in several folders, as on Home, is shown where it was made.
            Pick::Zip(how) => zip::run(picked, how, self.post.clone(), gathered(&self.path())),
            Pick::More => {
                let floor = self.ui.board.bounds().h - 12.0;
                self.extra.begin(&self.ui, self.asks, at, self.ui.clicked.get(), "Show more options", floor);
                if let Some(entries) = self.full.clone() {
                    self.extra.set(&self.ui, entries);
                }
            }
            Pick::Undo => fileops::run(File::Undo, Vec::new()),
            Pick::Reveal => {
                if let Some(p) = picked.first() {
                    let folder = std::path::Path::new(p).parent().map(|d| d.to_string_lossy().into_owned());
                    if let Some(f) = folder {
                        self.go(&f);
                        self.awaited = Some(p.clone());
                    }
                }
            }
            Pick::Edit => picked.iter().for_each(|p| crate::notepad::open(p)),
            Pick::Pin => {
                let what = if picked.is_empty() { vec![self.path()] } else { picked };
                self.pin(&what, usize::MAX);
            }
            Pick::Unpin => self.unpin(&if picked.is_empty() { vec![self.path()] } else { picked }),
            Pick::SideTab => {
                let to = self.aside.clone();
                self.new_tab(&to);
            }
            Pick::Eject => self.eject(self.aside.clone()),
            Pick::SidePath => fileops::run(File::Names, vec![self.aside.clone()]),
            Pick::SideOff => self.unpin(&[self.aside.clone()]),
            Pick::Usual => self.set_pins(None),
            Pick::SideWindow => super::open(&[&self.aside]),
            Pick::Side(k) => {
                self.set(|c| {
                    c.side[k] = !c.side[k];
                    // Without Home there is no starting there.
                    if !c.side[0] {
                        c.first = c.first.max(1);
                    }
                });
                folder::read_drives(self.post.clone());
            }
            Pick::Window => picked.iter().for_each(|p| super::open(&[p])),
            Pick::Names => {
                let names: Vec<String> = picked.iter().map(|p| title(p)).collect();
                fileops::run(File::Words(names.join("\r\n")), Vec::new());
            }
            Pick::New => self.make(false),
            Pick::NewWith => fileops::run(File::FolderWith(self.path()), picked),
            Pick::NewText => self.make(true),
            Pick::Split => self.toggle_split(),
            Pick::TogglePane => self.set(|c| c.pane = !c.pane),
            Pick::NewTab => self.new_tab(&Self::start(self.conf.first)),
            Pick::ReopenTab => self.reopen_tab(),
            Pick::Invert => self.invert_selection(),
            Pick::Picture | Pick::Zips(_) => {}
            Pick::Pic(action) => {
                let pics: Vec<String> = self
                    .shown
                    .iter()
                    .map(|i| &self.rows[*i])
                    .filter(|r| self.chosen.contains(r.path()) && !r.dir && super::picture::is_picture(r.ext()))
                    .map(|r| r.path().to_string())
                    .collect();
                super::picture::run(pics, action, self.post.clone());
            }
            Pick::Refresh => {
                sizes::forget();
                self.read();
            }
            Pick::Terminal => {
                let at = picked.first().filter(|p| std::path::Path::new(p).is_dir()).cloned().unwrap_or_else(|| self.path());
                line::go("wt".into(), at, false, self.post.clone());
            }
        }
    }

    fn ask(&mut self, at: Point) {
        let all: Vec<&Row> = self.rows.iter().filter(|r| self.chosen.contains(r.path())).collect();
        if self.path() == BIN {
            let one = all.len() == 1;
            let rows = if !all.is_empty() {
                List::default()
                    .and([act(Icon::Left, "Restore", Pick::Restore)])
                    .and(one.then(|| act(Icon::Reveal, "Quick look", Pick::Look)))
                    .and([act(Icon::Trash, "Delete forever", Pick::AskWipe)])
            } else {
                List::default().and([act(Icon::Refresh, "Refresh", Pick::Refresh)]).and([act(Icon::Trash, "Empty Recycle Bin", Pick::AskEmpty).on(!self.rows.is_empty())])
            };
            return self.menu_of(spot(at), rows);
        }
        // On Home are the user's folders, in no folder of the disk nothing is made.
        let real = self.path() != HOME;
        let makes = !gathered(&self.path());
        let zipped = self.archive.is_some();
        let writes = self.archive.as_ref().is_none_or(|a| inside::writable(&a.0));
        let turns = all.iter().all(|r| super::picture::can_rotate_ext(r.ext()));
        let rows = if let Some(first) = all.first() {
            let one = all.len() == 1;
            let file = one && !first.dir;
            let drive = first.ext() == "drive";
            if drive && one {
                self.aside = first.path().to_string();
            }
            let eject = drive && one && eject::ejectable(first.path());
            let some = |on: bool, icon, name, pick| on.then(|| act(icon, name, pick));
            let own = if file && !zipped { kind_row(first.ext()) } else { None };
            let open = own.filter(|k| k.0).map_or((Icon::Open, "Open", Pick::Open), |k| (k.1, k.2, k.3));
            let under = own.filter(|k| !k.0).map(|k| act(k.1, k.2, k.3));
            let quick = [
                act(Icon::Scissors, "Cut", Pick::Cut).on(!zipped),
                act(Icon::Clipboard, "Copy", Pick::Copy),
                act(Icon::Pen, "Rename", Pick::Rename).on(writes && (one || !zipped)),
            ];
            let on = all.iter().all(|r| self.pinned(r.path()));
            let all_pics = !all.is_empty() && !zipped && all.iter().all(|r| !r.dir && super::picture::is_picture(r.ext()));
            let archives = zipped || all.iter().all(|r| !r.dir && zip::known(r.ext()));
            let pack = all.iter().all(|r| r.ext() != "drive").then(|| {
                let (icon, name) = zip::row(archives);
                act(icon, name, Pick::Zips(archives)).more()
            });
            List::new(quick.into_iter().filter(|_| real))
                .and(
                    [
                        some(true, open.0, open.1, open.2).map(|a| a.keys("Enter")),
                        under,
                        some(one && first.dir, Icon::Add, "Open in new tab", Pick::Tab),
                        some(one && first.dir && !zipped, Icon::Windowed, "Open in new window", Pick::Window),
                        some(file, Icon::Grid, "Open with", Pick::With).map(|a| if zipped { a } else { a.more() }),
                        some(file && !zipped && crate::notepad::edits(first.ext()), Icon::Marker, "Edit in Notepad", Pick::Edit),
                        some(file && !zipped && matches!(first.ext(), "exe" | "bat" | "cmd" | "msi"), Icon::Person, "Run as administrator", Pick::Admin),
                        some(eject, Icon::Eject, "Eject", Pick::Eject),
                        some(one && !drive, Icon::Reveal, "Quick look", Pick::Look).map(|a| a.keys("Space")),
                        some(file && !zipped && (!makes || !self.query.is_empty()), Icon::Folder, "Show in its folder", Pick::Reveal),
                    ]
                    .into_iter()
                    .flatten(),
                )
                .and(
                    [
                        pack,
                        some(all_pics, Icon::Sun, "Picture", Pick::Picture).map(|a| a.more()),
                        some(makes && writes && !zipped && !drive, Icon::Folder, "New folder with these", Pick::NewWith),
                        some(one && first.dir && !zipped, Icon::Keyboard, "Open in Terminal", Pick::Terminal),
                        some(true, Icon::Link, "Copy as path", Pick::Path).map(|a| a.keys("Ctrl+Shift+C")),
                        some(!drive, Icon::Letters, "Copy name", Pick::Names),
                        some(!zipped && !drive, Icon::Pin, if on { "Unpin from sidebar" } else { "Pin to sidebar" }, if on { Pick::Unpin } else { Pick::Pin }),
                    ]
                    .into_iter()
                    .flatten(),
                )
                .and(
                    [some(!zipped, Icon::Gear, "Properties", Pick::Properties).map(|a| a.on(one)), some(!zipped && one, Icon::Dots, "Show more options", Pick::More).map(|a| a.more())]
                        .into_iter()
                        .flatten(),
                )
                .and(some(real, Icon::Trash, "Delete", Pick::Delete).map(|a| a.on(writes).keys("Del")))
        } else {
            let here = makes && !zipped;
            let pinned = self.pinned(&self.path());
            let undo = fileops::undoes();
            // "Undo delete" is too much for so small a place.
            let back = undo.and_then(|u| u.split(' ').next()).unwrap_or("Undo");
            List::new([
                act(Icon::Clipboard, "Paste", Pick::Paste).on(makes && writes && fileops::ready()),
                act(Icon::Undo, back, Pick::Undo).on(undo.is_some()),
                act(Icon::Refresh, "Refresh", Pick::Refresh),
            ])
            .and([act(Icon::Folder, "New folder", Pick::New).on(makes && writes).keys("Ctrl+Shift+N"), act(Icon::List, "New text file", Pick::NewText).on(here)])
            .and([
                act(Icon::Keyboard, "Open in Terminal", Pick::Terminal).on(here),
                act(Icon::Link, "Copy as path", Pick::Path).on(makes),
                act(Icon::Pin, if pinned { "Unpin this folder" } else { "Pin this folder" }, if pinned { Pick::Unpin } else { Pick::Pin }).on(here),
            ])
            .and([act(Icon::Gear, "Properties", Pick::Properties).on(here), act(Icon::Dots, "Show more options", Pick::More).on(here).more()])
        };
        self.turns = turns;
        self.menu_of(spot(at), rows);
    }

    /// `from`: the button it grows out of, or the `spot` that was clicked.
    fn menu_of(&mut self, from: Rect, rows: List<'static, Pick>) {
        self.extra.leave();
        self.full = None;
        if rows.acts().any(|a| a.what == Pick::More && a.on) {
            self.asks += 1;
            // With nothing picked it is the menu of the empty place that is asked for.
            self.act.push(match self.picked().into_iter().next() {
                Some(first) => Do::Ask(self.asks, first),
                None => Do::Ground(self.asks, self.path()),
            });
        }
        self.extra.short = rows.acts().filter(|a| a.on).map(|a| a.name.to_lowercase()).collect();
        self.menu_at = self.ui.pointer.at.unwrap_or(from.center());
        self.menu.open(&self.ui, from, rows, 238.0);
    }

    /// Files are held over the window: where they would go.
    pub fn drag_over(&mut self, at: Point, files: &[String]) -> Option<String> {
        self.over = Some(at);
        // Held over a tab for a moment, it comes to the front.
        let on = self.strip.at.iter().position(|r| inside(*r, at)).filter(|i| *i != self.now);
        match (on, self.hovers) {
            (Some(i), Some((was, since))) if was == i => {
                if since.elapsed().as_secs_f32() > HOVER {
                    self.show_tab(i);
                }
            }
            (Some(i), _) => self.hovers = Some((i, Instant::now())),
            (None, _) => self.hovers = None,
        }
        // At its edges the page moves along.
        let b = self.ui.board.bounds();
        let by = (self.top() + 24.0 - at.y).max(0.0) - (at.y - b.h + 40.0).max(0.0);
        if at.x > self.side_end() && by != 0.0 && at.y > ROW {
            self.tabs[self.now].scroll -= by * 0.6;
        }
        self.aimed = self.aim(files);
        self.aimed.clone()
    }

    pub fn drag_gone(&mut self) {
        (self.over, self.aimed, self.hovers) = (None, None, None);
    }

    /// The drag that started here is over.
    pub fn landed(&mut self) {
        self.lifted = None;
    }

    /// The folder under the files held: one of the sidebar, one on the page, else the page itself.
    /// None where they lie already.
    pub fn aim(&self, files: &[String]) -> Option<String> {
        let at = self.over?;
        let side = self.spots.iter().find(|s| inside(s.0, at)).map(|s| s.1.clone());
        let tab = self.strip.at.iter().position(|r| inside(*r, at));
        // Between two things of the sidebar it is pinned there.
        if at.x < self.side_end() && !files.is_empty() && self.archive.is_none() {
            let n = self.places.len();
            let edge = (0..=n).find(|i| (self.pin_line(*i) - at.y).abs() < 9.0);
            if let Some(i) = edge {
                return Some(format!("{}{i}", super::PIN));
            }
        }
        if at.x >= self.side_end() && self.mate_rect().is_some_and(|r| inside(r, at)) {
            return self.mate_aim(at, files);
        }
        let into = if at.x < self.side_end() {
            side?
        } else if let Some(i) = tab {
            self.tabs[i].path.clone()
        } else if self.path() == BIN {
            BIN.into()
        } else {
            let row = (0..self.shown.len()).find(|i| inside(self.place(*i), at)).and_then(|i| self.row(i));
            row.filter(|r| (r.dir || self.archive.is_none() && r.ext() == "zip") && !files.iter().any(|f| f == r.path())).map_or_else(|| self.path(), |r| r.path().to_string())
        };
        // Nothing goes back to where it is just taken from, or into an archive that cannot be written.
        if self.lifted.as_ref() == Some(&into) || inside::split(&into).is_some_and(|a| !inside::writable(&a.0)) {
            return None;
        }
        let there = |f: &String| std::path::Path::new(f).parent().is_some_and(|p| p.to_string_lossy().trim_end_matches('\\').eq_ignore_ascii_case(into.trim_end_matches('\\')));
        let within = |f: &String| into.to_lowercase().starts_with(&(f.to_lowercase() + "\\")) || into.eq_ignore_ascii_case(f);
        (!gathered(&into) && !files.is_empty() && !files.iter().any(within) && !files.iter().all(there)).then_some(into)
    }

    // ---- a look inside

    /// Looks into the file the cursor is on.
    fn look(&mut self) {
        let Some(i) = self.cursor else { return };
        let from = self.place(i);
        let Some(row) = self.row(i).filter(|r| r.ext() != "drive").cloned() else { return };
        if !self.peek.as_ref().is_some_and(|p| p.open) {
            self.ui.put(id("files-look"), 0, 0.0);
        }
        let turn = self.looks.fetch_add(1, Relaxed) + 1;
        look::read(row.clone(), turn, self.looks.clone(), self.post.clone());
        self.peek = Some(Peek { row, from, open: true, picture: None, words: None, holds: None, scroll: 0.0, since: self.frame });
    }

    fn look_away(&mut self) {
        self.looks.fetch_add(1, Relaxed);
        let home = self.cursor.map(|i| self.place(i));
        if let Some(p) = &mut self.peek {
            p.open = false;
            p.from = home.unwrap_or(p.from);
        }
    }

    fn draw_look(&mut self) {
        let Some(row) = self.peek.as_ref().map(|p| p.row.clone()) else { return };
        let small = self.faces.get(&folder::face(&row)).and_then(|f| f.0.clone());
        let Some(p) = &mut self.peek else { return };
        let ui = &self.ui;
        let key = id("files-look");
        let k = ui.spring_from(key, 0, 0.0, if p.open { 1.0 } else { 0.0 }, if p.open { 0.34 } else { 0.24 }, if p.open { 0.84 } else { 1.0 });
        if !p.open && k < 0.015 {
            self.peek = None;
            return;
        }
        let seen = (k * 2.2).clamp(0.0, 1.0);
        let b = ui.board.bounds();
        ui.paint.plate(b, 0.0, faded(ui.ink.page, 0.55 * k.clamp(0.0, 1.0)));
        // SAFETY: a plain query of our own bitmap.
        let size = |pic: &ID2D1Bitmap1| unsafe { (pic.GetPixelSize().width.max(1) as f32, pic.GetPixelSize().height.max(1) as f32) };
        let photo = !row.dir && !matches!(row.ext(), "exe" | "lnk" | "url" | "ico" | "msi") && folder::face(&row) == row.path();
        let most = (b.w - 72.0, b.h - 72.0);
        const BAR: f32 = 64.0;
        // A small picture is not blown up; an icon stands in the middle.
        let (w, h) = if p.words.is_some() {
            (760.0, 860.0)
        } else if let Some((pw, ph)) = p.picture.as_ref().or(small.as_ref()).map(size).filter(|_| photo) {
            let real = p.picture.is_some();
            let fit = ((most.0 - 20.0) / pw).min((most.1 - BAR - 10.0) / ph);
            let fit = if real { fit.min((1.0 / ui.board.scale).max(360.0 / pw.max(ph))) } else { fit };
            ((pw * fit + 20.0).max(420.0), ph * fit + BAR + 10.0)
        } else {
            (460.0, 330.0)
        };
        let (w, h) = (w.min(most.0), h.min(most.1));
        let new = p.since == self.frame || k < 0.02;
        if new && ui.spring_now(key, 0) < 0.02 {
            ui.put(key, 1, w);
            ui.put(key, 2, h);
        }
        let (w, h) = (ui.spring(key, 1, w, 0.3, 0.9), ui.spring(key, 2, h, 0.3, 0.9));
        let full = Rect::around(b.center(), w, h);
        let mix = |a: f32, z: f32| a + (z - a) * k;
        let (l, t) = (mix(p.from.x, full.x), mix(p.from.y, full.y));
        let r = Rect::new(l, t, mix(p.from.right(), full.right()) - l, mix(p.from.bottom(), full.bottom()) - t);
        let round = 28.0_f32.min(r.shorter() / 2.0);
        let _ = ui.board.pane(&Pane { opacity: seen, ..Pane::new(r, round, ui.tone()) });
        let (mut open, mut close) = (false, false);
        ui.paint.rounded(r, round, seen, || {
            let body = Rect::new(r.x + 10.0, r.y + BAR, r.w - 20.0, r.h - BAR - 10.0);
            if let Some(lines) = &p.words {
                let line = 21.0;
                let end = (lines.len() as f32 * line + 24.0 - body.h).max(0.0);
                p.scroll = p.scroll.clamp(0.0, end);
                let off = ui.spring(id(("files-look-scroll", row.path())), 0, p.scroll, 0.18, 1.0);
                ui.paint.plate(body, 20.0, faded(ui.ink.page, 0.6));
                ui.paint.rounded(body, 20.0, 1.0, || {
                    let first = (off / line).floor().max(0.0) as usize;
                    for (n, words) in lines.iter().enumerate().skip(first.saturating_sub(1)).take((body.h / line) as usize + 3) {
                        let at = Rect::new(body.x + 18.0, body.y + 12.0 + n as f32 * line - off, body.w - 30.0, line);
                        ui.paint.text(at, words, 14.0, Weight::Regular, Side::Left, ui.ink.text);
                    }
                });
                if lines.is_empty() {
                    ui.paint.text(body, "Nothing in it", 16.0, Weight::Medium, Side::Middle, ui.ink.second);
                }
            } else if let Some(pic) = p.picture.as_ref().or(small.as_ref()) {
                let (pw, ph) = size(pic);
                let fit = (body.w / pw).min(body.h / ph);
                if photo {
                    let at = Rect::around(body.center(), pw * fit, ph * fit);
                    ui.paint.rounded(at, 20.0_f32.min(at.shorter() / 2.0), 1.0, || {
                        // The small one stays below until the big one covers it.
                        if let Some(s) = small.as_ref().filter(|_| p.picture.is_some()) {
                            ui.paint.image(at, s, 1.0);
                        }
                        let sharp = if p.picture.is_some() { ui.spring_from(id(("files-look", row.path())), 3, 0.0, 1.0, 0.16, 1.0).clamp(0.0, 1.0) } else { 1.0 };
                        ui.paint.image(at, pic, sharp);
                    });
                } else {
                    let side = 160.0_f32.min(body.shorter() - 20.0).max(0.0);
                    ui.paint.image(Rect::around(body.center(), side, side), pic, 1.0);
                }
            }
            let head = Rect::new(r.x + 24.0, r.y + 11.0, r.w - 24.0 - 116.0, 24.0);
            ui.paint.own(head, row.name(), 17.0, Weight::Bold, Side::Left, ui.ink.text);
            ui.paint.text(Rect { y: head.y + 22.0, h: 20.0, ..head }, &look::facts(&row, p.holds), 13.0, Weight::Regular, Side::Left, ui.ink.second);
            for (n, (icon, name)) in [(Icon::Open, "Open"), (Icon::Close, "Close")].into_iter().enumerate() {
                let spot = Rect::around(point(r.right() - 74.0 + 42.0 * n as f32, r.y + BAR / 2.0), 36.0, 36.0);
                let t = if p.open { ui.touch(id(("files-look", n)), spot) } else { Default::default() };
                ui::controls::knob(ui, id(("files-look", n)), &t, spot, (icon, if n == 0 { 18.0 } else { 14.0 }), ui.ink.fill, 1.0);
                ui.hint(&t, name, spot);
                if t.clicked {
                    if n == 0 { open = true } else { close = true }
                }
            }
        });
        let away = p.open && p.since != self.frame && (ui.pointer.pressed || ui.pointer.menu) && !ui.over(r);
        if open || close || away {
            self.look_away();
        }
        if open {
            self.open();
        }
    }

    // ---- keys

    /// Goes where a typed line leads. `admin`: what it starts may do everything.
    fn lead(&mut self, words: String, admin: bool) {
        (self.line.open, self.note) = (false, None);
        line::go(words, self.path(), admin, self.post.clone());
    }

    /// The words of the search or of the path may have changed.
    fn searches(&mut self) {
        let here = self.path();
        if let Some((Typing::Path, field)) = &self.typing {
            self.line.typed(&field.words(), &here, &self.post);
            self.note = self.note.filter(|n| !n.starts_with("Could"));
        }
        if let Some((Typing::Search, field)) = &self.typing {
            let words = field.words();
            if words != self.query {
                if self.query.is_empty() {
                    self.leaves();
                }
                self.query = words;
                self.searched();
            }
        }
    }

    pub fn typed(&mut self, c: char) {
        if let Some(sheet) = self.batch.as_mut().filter(|b| b.open) {
            sheet.typed(c);
            return;
        }
        if self.asking() {
            return;
        }
        // Space on what the keys are on.
        if let Some(stop) = self.wish.as_ref().and_then(|w| w.focus).filter(|_| c == ' ' && self.typing.is_none() && !self.menu.is_open() && !self.peek.as_ref().is_some_and(|p| p.open)) {
            return self.press(stop);
        }
        if let Some((_, field)) = &mut self.typing {
            field.typed(c);
            self.searches();
        } else if self.peek.as_ref().is_some_and(|p| p.open) {
            if c == ' ' {
                self.look_away();
            }
        } else if c != ' ' {
            self.search_from(c);
        } else if self.cursor.and_then(|i| self.row(i)).is_some_and(|r| self.chosen.contains(r.path())) {
            self.look();
        }
    }

    /// A key that is no letter. `alt`: held with it.
    pub fn key(&mut self, vk: u16, alt: bool) {
        use windows::Win32::UI::Input::KeyboardAndMouse::*;
        let (ctrl, shift) = (self.held.ctrl, self.held.shift);
        let vk = VIRTUAL_KEY(vk);
        self.asked_for = false;
        if let Some(sheet) = self.batch.as_mut().filter(|b| b.open) {
            if let Some(pairs) = sheet.key(vk, ctrl, shift) {
                fileops::run(File::RenameMany(pairs), Vec::new());
            }
            return;
        }
        if let Some(alert) = self.alert.as_mut().filter(|a| a.is_open()) {
            let picked = match vk {
                VK_ESCAPE => alert.escape(),
                VK_RETURN => alert.enter(),
                _ => None,
            };
            if let Some(pick) = picked {
                self.act(pick);
            }
            return;
        }
        if self.extra.is_open() {
            if vk == VK_ESCAPE {
                self.extra.back();
            }
            return;
        }
        let turns = self.turns;
        if self.menu.key(&self.ui, vk, &|p| behind(p, turns)) {
            return;
        }
        if self.wish.is_some() && !self.peek.as_ref().is_some_and(|p| p.open) && self.wish_key(vk) {
            return;
        }
        if matches!(self.typing, Some((Typing::Wish | Typing::Control(_), _))) {
            match vk {
                VK_ESCAPE => return self.act.push(Do::Close),
                VK_RETURN => return self.accept(),
                VK_L if ctrl => return self.type_path(),
                VK_F if ctrl => return self.search(),
                VK_LEFT | VK_RIGHT | VK_UP if alt => self.typing = None,
                // On to the files.
                VK_UP | VK_DOWN | VK_PRIOR | VK_NEXT => self.typing = None,
                _ => {}
            }
        } else if self.wish.is_some() && self.typing.is_none() && !self.peek.as_ref().is_some_and(|p| p.open) {
            match vk {
                VK_ESCAPE if self.query.is_empty() => return self.act.push(Do::Close),
                VK_RETURN if self.chosen.is_empty() => return self.accept(),
                VK_N if ctrl && !shift => return,
                VK_A if ctrl && self.wish.as_ref().is_some_and(wish::Wish::single) => return,
                _ => {}
            }
        }
        if let Some((what, field)) = &mut self.typing {
            match vk {
                VK_ESCAPE => {
                    let was = *what;
                    self.typing = None;
                    if was == Typing::Search && !self.query.is_empty() {
                        self.end_search();
                    }
                }
                VK_UP | VK_DOWN if *what == Typing::Path => self.line.step(vk == VK_DOWN),
                VK_TAB if *what == Typing::Path => {
                    if let Some(words) = self.line.rest() {
                        field.say(&words);
                        self.searches();
                    }
                }
                // The field stays until it is known where the line leads.
                VK_RETURN if *what == Typing::Path => {
                    let words = self.line.picked().unwrap_or_else(|| field.words());
                    if words.trim().is_empty() {
                        self.typing = None;
                    } else {
                        self.lead(words, ctrl && shift);
                    }
                }
                VK_RETURN => {
                    let (what, words) = (*what, field.words());
                    self.typing = None;
                    match what {
                        Typing::Name => self.named(words),
                        Typing::Path | Typing::Wish | Typing::Control(_) => {}
                        // The first that begins with the words, however they are sorted, or else the first.
                        Typing::Search => {
                            let names: Vec<String> = self.shown.iter().map(|i| self.rows[*i].name().to_string()).collect();
                            self.choose_only(super::select::type_jump(&names, None, &words).unwrap_or(0));
                        }
                    }
                }
                _ => {
                    field.key(vk, ctrl, shift);
                    self.searches();
                }
            }
            return;
        }
        // The arrows go where they point, also in a mirrored window.
        let vk = self.ui.arrow(vk);
        let cols = if self.tiles() { self.cols as isize } else { 1 };
        if self.peek.as_ref().is_some_and(|p| p.open) {
            // The look goes along with the arrows.
            let by = match vk {
                VK_LEFT => -1,
                VK_RIGHT => 1,
                VK_UP => -cols,
                VK_DOWN => cols,
                _ => 0,
            };
            match vk {
                _ if by != 0 => {
                    let was = self.cursor;
                    self.held = Held::default();
                    self.walk(by);
                    if self.cursor != was {
                        self.look();
                    }
                }
                VK_ESCAPE => self.look_away(),
                VK_RETURN => {
                    self.look_away();
                    self.open();
                }
                VK_PRIOR => self.wheel(5.0),
                VK_NEXT => self.wheel(-5.0),
                _ => {}
            }
            return;
        }
        match vk {
            VK_LEFT if alt => self.step(true),
            VK_RIGHT if alt => self.step(false),
            VK_UP if alt => self.up(),
            VK_P if alt => self.set(|c| c.pane = !c.pane),
            VK_BACK => self.up(),
            VK_LEFT if self.tiles() => self.walk(-1),
            VK_RIGHT if self.tiles() => self.walk(1),
            VK_UP => self.climb(false),
            VK_DOWN => self.climb(true),
            VK_HOME => self.walk(isize::MIN / 2),
            VK_END => self.walk(isize::MAX / 2),
            VK_PRIOR => self.walk(-cols * 5),
            VK_NEXT => self.walk(cols * 5),
            VK_RETURN if alt => {
                if !gathered(&self.path()) && self.path() != BIN {
                    self.act(Pick::Properties);
                }
            }
            VK_RETURN if ctrl => {
                if !self.query.is_empty() && self.picked().len() == 1 {
                    self.act(Pick::Reveal);
                } else {
                    let bin = self.path() == BIN;
                    let enter = self.conf.enter;
                    let picked: Vec<Row> = self.shown.iter().map(|i| &self.rows[*i]).filter(|r| self.chosen.contains(r.path())).cloned().collect();
                    if let [one] = picked.as_slice()
                        && opens_in_tab(bin, one.dir, one.ext(), enter)
                    {
                        self.new_tab(one.path());
                    } else {
                        self.open();
                    }
                }
            }
            VK_RETURN => self.open(),
            VK_DELETE => self.delete(),
            VK_F2 => self.name(),
            VK_F5 => self.act(Pick::Refresh),
            VK_ESCAPE if !self.query.is_empty() => self.end_search(),
            VK_ESCAPE => self.chosen.clear(),
            VK_APPS => {
                let at = self.cursor.map_or(point(self.side_end() + 60.0, TOP + 60.0), |i| self.place(i).center());
                self.ask(at);
            }
            VK_Z if ctrl => self.act(Pick::Undo),
            VK_A if ctrl => {
                let all = self.shown_paths();
                self.chosen = super::select::all(&all);
                self.focus_ring = false;
            }
            VK_I if ctrl && !shift => self.invert_selection(),
            VK_SPACE if ctrl && !self.wish.as_ref().is_some_and(wish::Wish::single) => {
                let all = self.shown_paths();
                super::select::toggle_focus(&all, &mut self.chosen, &mut self.anchor, self.cursor);
            }
            VK_C if ctrl && shift => self.act(Pick::Path),
            VK_C if ctrl => self.act(Pick::Copy),
            VK_X if ctrl => self.act(Pick::Cut),
            VK_V if ctrl => self.act(Pick::Paste),
            VK_N if ctrl && shift => self.make(false),
            VK_N if ctrl => super::open(&[&self.path()]),
            VK_T if ctrl && shift => self.reopen_tab(),
            VK_T if ctrl => self.new_tab(&Self::start(self.conf.first)),
            VK_1 | VK_2 | VK_3 | VK_4 | VK_5 | VK_6 | VK_7 | VK_8 | VK_9 if ctrl && !shift => {
                if let Some(i) = tab_shortcut(vk.0, self.tabs.len()) {
                    self.show_tab(i);
                }
            }
            VK_W if ctrl => self.close_tab(self.now),
            VK_TAB if ctrl => self.show_tab((self.now + if shift { self.tabs.len() - 1 } else { 1 }) % self.tabs.len()),
            VK_TAB if self.is_split() => self.swap_panes(),
            VK_S if ctrl && shift => self.toggle_split(),
            VK_F6 if self.is_split() => self.send_to_other(!shift),
            VK_F if ctrl => self.search(),
            VK_L if ctrl => self.type_path(),
            _ => {}
        }
    }

    fn walk(&mut self, by: isize) {
        let n = self.shown.len();
        if self.held.ctrl && !self.held.shift && !self.wish.as_ref().is_some_and(wish::Wish::single) {
            if let Some(to) = super::select::move_focus(n, &mut self.cursor, by) {
                self.focus_ring = true;
                self.reveal(to);
            }
        } else if let Some(to) = super::select::step_index(n, self.cursor, by) {
            self.choose(to);
            self.reveal(to);
        }
    }

    /// To the line above or below, whatever part that is in: there to what stands nearest.
    fn climb(&mut self, down: bool) {
        let (n, l) = (self.shown.len(), self.layout());
        let Some(c) = self.cursor.filter(|c| *c < n) else { return self.walk(1) };
        let here = l.place(c);
        let next = if down { (c + 1..n).find(|i| l.place(*i).y > here.y) } else { (0..c).rev().find(|i| l.place(*i).y < here.y) };
        let Some(next) = next else { return };
        let y = l.place(next).y;
        let far = |i: &usize| (l.place(*i).x - here.x).abs();
        let on = (next.saturating_sub(l.cols)..(next + l.cols).min(n)).filter(|i| l.place(*i).y == y);
        if let Some(to) = on.min_by(|a, b| far(a).total_cmp(&far(b))) {
            self.walk(to as isize - c as isize);
        }
    }

    fn search(&mut self) {
        let n = self.query.chars().count();
        self.typing = Some((Typing::Search, Field::new(&self.query, n)));
    }

    /// Done with typing a path or what to look for, and nothing comes of it.
    pub fn unfocus(&mut self) {
        if matches!(self.typing, Some((Typing::Path | Typing::Search, _))) {
            self.typing = None;
        }
    }

    fn type_path(&mut self) {
        let path = if self.path() == HOME { String::new() } else if self.path() == BIN || self.path() == RECENT { title(&self.path()) } else { self.path() };
        self.typing = Some((Typing::Path, Field::new(&path, path.chars().count())));
        self.line = Line::default();
        self.searches();
    }

    pub fn wheel(&mut self, by: f32) {
        if let Some(sheet) = self.batch.as_mut().filter(|b| b.open) {
            sheet.wheel(by);
            return;
        }
        if self.asking() {
            return;
        }
        if let Some(p) = &mut self.peek {
            p.scroll -= by * 110.0;
        } else if !self.menu.is_open() && !self.extra.is_open() && self.ui.pointer.at.is_some_and(|p| p.x < self.side_end()) {
            self.side_off = (self.side_off - by * 80.0).clamp(0.0, self.side_most);
        } else if self.extra.is_open() {
            self.extra.wheel(self.ui.pointer.at, by);
        } else if !self.menu.is_open() && let Some(p) = self.ui.pointer.at && self.mate_rect().is_some_and(|r| inside(r, p)) {
            if let Some(split) = &mut self.split {
                split.mate.scroll -= by * 110.0;
            }
        } else if !self.menu.wheel(by) {
            self.tabs[self.now].scroll -= by * 110.0;
        }
    }

    // ---- where things are

    fn top(&self) -> f32 {
        TOP
    }

    fn area(&self) -> Rect {
        self.active_rect()
    }

    /// How far the page is scrolled at this moment.
    fn off(&self) -> f32 {
        self.ui.spring_now(id("files-scroll"), 0) - self.slip * (self.open_by() - if self.paned { 1.0 } else { 0.0 }).abs()
    }

    /// Where the page begins beside the sidebar.
    pub(super) fn side_end(&self) -> f32 {
        side::beside(&self.ui, SIDE)
    }

    /// Something of the page, between where it stands without the pane/split and with it, and so for the sidebar.
    fn between(&self, at: impl Fn(&Layout) -> Rect) -> Rect {
        self.parted(at, false).0
    }

    /// As [`Self::between`], and how much of it shows. `hops`: where the rows come to hold
    /// more or fewer, nothing crosses the others on its way to its new place: all of it goes here and comes up there.
    fn parted(&self, at: impl Fn(&Layout) -> Rect, hops: bool) -> (Rect, f32) {
        type Spot = (Rect, f32, usize);
        let mix = |a: Spot, b: Spot, t: f32| {
            if hops && a.2 != b.2 {
                let (r, seen, cols) = if t < 0.5 { a } else { b };
                return (r, seen * (2.0 * t - 1.0).abs().sqrt(), cols);
            }
            let m = |x: f32, y: f32| x + (y - x) * t;
            (Rect::new(m(a.0.x, b.0.x), m(a.0.y, b.0.y), m(a.0.w, b.0.w), m(a.0.h, b.0.h)), m(a.1, b.1), b.2)
        };
        // Each of what may be under way: how far, and what it is at either end.
        let way = |t: f32, of: &dyn Fn(bool) -> Spot| if t <= 0.0 || t >= 1.0 { of(t > 0.0) } else { mix(of(false), of(true), t) };
        let split = if self.split.is_some() { self.split_k() } else { 0.0 };
        let (r, seen, _) = way(self.open_by(), &|paned| {
            way(split, &|parted| {
                way(side::gone(&self.ui), &|alone| {
                    let l = self.layout_at_split(paned, if parted { 1.0 } else { 0.0 }, alone);
                    (at(&l), 1.0, l.cols)
                })
            })
        });
        (r.shifted(0.0, self.split_head()), seen)
    }

    /// Where row `i` is now, scrolled.
    fn place(&self, i: usize) -> Rect {
        self.stands(i).0
    }

    /// The same, and how much of it shows.
    fn stands(&self, i: usize) -> (Rect, f32) {
        let dx = self.active_rect().x - SIDE;
        let (r, seen) = self.parted(|l| l.place(i), self.tiles());
        (r.shifted(dx, -self.off()), seen)
    }

    /// Where everything goes in the end.
    fn layout(&self) -> Layout {
        self.layout_at(self.paned)
    }

    fn layout_at(&self, paned: bool) -> Layout {
        let sk = if self.is_split() { 1.0 } else { 0.0 };
        self.layout_at_split(paned, sk, side::folded(&self.ui))
    }

    /// `alone`: without the sidebar.
    fn layout_at_split(&self, paned: bool, sk: f32, alone: bool) -> Layout {
        let whole = room(self.ui.board.bounds().w) + if alone { SIDE } else { 0.0 } - if paned { pane::WIDE } else { 0.0 };
        let base = if let Some(split) = &self.split {
            let full = whole;
            let r = Rect::new(SIDE, 0.0, full, 0.0);
            let (left, _, right) = split::geometry(r, split.ratio, sk);
            if split.right_active { right.w } else { left.w }
        } else {
            whole
        };
        Layout::new(base, self.tiles(), self.parts.clone(), &self.conf)
    }

    fn reveal(&mut self, i: usize) {
        let r = self.layout().place(i);
        // Above the status words at the bottom.
        let (top, floor) = (self.top() + 6.0, self.ui.board.bounds().h - 56.0 - self.foot());
        let s = &mut self.tabs[self.now].scroll;
        if r.y - *s < top {
            *s = r.y - top;
        } else if r.bottom() - *s > floor {
            *s = r.bottom() - floor;
        }
    }

    /// Whether the pointer here drags the window.
    pub fn handle(&self, x: f32, y: f32) -> bool {
        let b = self.ui.board.bounds();
        if self.asking() || self.menu.is_open() || self.extra.is_open() || self.peek.is_some() || y >= ROW - 4.0 && (x > self.side_end() || y > 72.0) || inside(side::button(&self.ui, SIDE, 29.0), point(x, y)) {
            return false;
        }
        let end = self.strip.end().unwrap_or(self.side_end());
        x < self.side_end() || x < b.w - 156.0 && (y < 10.0 || x > end)
    }

    // ---- drawing

    /// The picture of a file in an archive, once it is there; until then, and for all else there, the
    /// icon of its kind stands in.
    fn inner(&mut self, i: usize) -> Option<ID2D1Bitmap1> {
        let r = self.row(i)?;
        if self.archive.is_none() || r.dir || look::plain(r.ext()) || folder::face(r) != r.path() {
            return None;
        }
        let key = r.path().to_string();
        if let Some((pic, seen, _)) = self.faces.get_mut(&key) {
            *seen = self.frame;
            return pic.clone();
        }
        if self.asked.insert(key.clone()) {
            self.fetch.ask(key.clone(), key, self.frame);
        }
        None
    }

    fn face(&mut self, i: usize) -> Option<ID2D1Bitmap1> {
        let r = self.row(i)?.clone();
        let zipped = self.archive.is_some();
        self.face_for(&r, zipped)
    }

    /// Looks up (or starts fetching) the icon/thumbnail for `r` in the shared cache.
    pub(super) fn face_for(&mut self, r: &Row, zipped: bool) -> Option<ID2D1Bitmap1> {
        let (key, path) = if zipped {
            (format!("in {}", if r.dir { "folder" } else { r.ext() }), String::new())
        } else {
            (folder::face(r), r.path().to_string())
        };
        if let Some((pic, seen, _)) = self.faces.get_mut(&key) {
            *seen = self.frame;
            return pic.clone();
        }
        // Where Windows has only a white page, ours stands: nobody has to be asked for it.
        if let Some(face) = key.strip_prefix('.').filter(|e| folder::bare(e)).and_then(|ext| first::sheet(ext, self.ui.board.scale)) {
            let pic = self.picture(&face, print_of(&face));
            self.faces.insert(key, (pic.clone(), self.frame, print_of(&face)));
            return pic;
        }
        // As it was last, until Windows gives it anew.
        if let Some(face) = self.learned.get(&key).cloned().or_else(|| self.kept.get(&key)?.face()) {
            let print = print_of(&face);
            let pic = self.picture(&face, print);
            self.faces.insert(key.clone(), (pic, self.frame, print));
        }
        if self.asked.insert(key.clone()) {
            let path = if path.is_empty() { inside::like(r)? } else { path };
            self.fetch.ask(key.clone(), path, self.frame);
        }
        self.faces.get(&key).and_then(|f| f.0.clone())
    }

    /// This picture on the card. Most programs have the same one, which is then there once.
    fn picture(&self, (w, h, pixels): &first::Face, print: u64) -> Option<ID2D1Bitmap1> {
        let same = self.faces.values().find(|f| f.2 == print).and_then(|f| f.0.clone());
        same.or_else(|| self.ui.paint.picture(*w, *h, pixels).ok())
    }

    pub fn frame(&mut self, dt: f32) -> Result<(bool, Vec<Do>)> {
        self.ui.mirror(ui::say::from_the_right());
        self.ui.advance(dt);
        self.frame += 1;
        if self.faces.len() > FACES {
            let old = self.frame.saturating_sub(300);
            self.faces.retain(|_, f| f.1 >= old);
        }
        let turns = self.turns;
        self.menu.step(&mut self.ui, &|p| behind(p, turns));
        self.ui.begin();
        let whole = self.ui.board.bounds();
        self.ui.paint.plate(whole, 0.0, self.ui.ink.page);
        // Under an open menu nothing answers. A right-click beside it asks for the next one at once.
        let aside = self.ui.pointer.menu && self.ui.pointer.at.is_some_and(|p| self.extra.over(p).is_none() && !self.menu.covers(p));
        if aside {
            self.shut();
        }
        let menu = self.menu.is_open() || self.peek.as_ref().is_some_and(|p| p.open) || self.extra.is_open() || self.asking();
        let rows = self.listed();
        self.ui.covered.set(if menu { Some(whole) } else { rows });
        let was = (self.path(), self.grid);
        side::step(&self.ui);
        self.contents();
        self.draw_split();
        self.draw_pane();
        self.header();
        self.sidebar();
        // Another folder, or the other view: the page that was drawn a moment ago dissolves over it.
        if (self.path(), self.grid) != was && !self.ui.still {
            let (a, b, under) = (self.area(), self.ui.board.bounds(), self.top() + 14.0);
            self.old = self.ui.board.keep(Rect::new(a.x, under, b.w - a.x, b.h - under)).ok();
            self.ui.put(id("files-switch"), 0, 0.0);
            self.ui.go_on(true);
        }
        self.draw_wish();
        self.ui.covered.set(menu.then_some(whole));
        self.below();
        self.draw_jobs();
        self.ui.covered.set(None);
        self.draw_look();
        self.draw_menu();
        self.draw_extra();
        self.draw_batch();
        self.draw_alert();
        self.ui.show_hint();
        Ok((self.ui.end()?, std::mem::take(&mut self.act)))
    }

    fn contents(&mut self) {
        self.twice();
        self.pane_turns();
        let a = self.area();
        let top = self.top();
        let n = self.shown.len();
        let layout = self.layout();
        self.cols = layout.cols;
        self.tall = layout.end(n) + 64.0;
        let most = (self.tall - a.h).max(0.0);
        let scroll = &mut self.tabs[self.now].scroll;
        *scroll = scroll.clamp(0.0, most);
        let goal = *scroll;
        let scroll_id = id("files-scroll");
        if std::mem::take(&mut self.fresh) {
            self.ui.put(scroll_id, 0, goal);
            // Seen already: nothing fades in again.
            self.ui.put(scroll_id, 1, if std::mem::take(&mut self.there) { 1.0 } else { 0.0 });
        }
        self.ui.spring(scroll_id, 0, goal, 0.2, 1.0);
        let off = self.off();
        let seen = self.ui.spring(scroll_id, 1, 1.0, 0.24, 1.0).clamp(0.0, 1.0);
        let rise = 10.0 * (1.0 - seen);

        // The rows in sight, no others: each stands no higher than the one before it.
        let sight = |y: f32| {
            let (mut from, mut to) = (0, n);
            while from < to {
                let mid = from + (to - from) / 2;
                if self.parted(|l| l.place(mid), self.tiles()).0.bottom() - off < y { from = mid + 1 } else { to = mid }
            }
            from
        };
        let (first, last) = (sight(top - 20.0), (sight(a.h) + self.layout_at(false).cols).min(n));
        let mut fold = None;
        let dx = a.x - SIDE;
        for (i, p) in layout.parts.iter().enumerate() {
            let r = self.between(|l| l.title(i)).shifted(dx, rise - off);
            if r.bottom() < top || r.y > a.h {
                continue;
            }
            let ui = &self.ui;
            let t = if r.y > top + if self.tiles() { 0.0 } else { HEAD } { ui.touch(id(("part", p.name)), r) } else { Default::default() };
            let away = ui.spring(id(("part", p.name)), 0, if self.folded.contains(p.name) { 1.0 } else { 0.0 }, 0.2, 1.0).clamp(0.0, 1.0);
            let many = p.many.to_string();
            let (wide, count) = (ui.paint.width(p.name, 15.0, Weight::Bold), ui.paint.width(&many, 14.0, Weight::Medium));
            ui.paint.text(Rect::new(r.x + 14.0, r.y, wide + 4.0, r.h), p.name, 15.0, Weight::Bold, Side::Left, faded(ui.ink.text, seen));
            ui.paint.text(Rect::new(r.x + 24.0 + wide, r.y, count + 4.0, r.h), &many, 14.0, Weight::Medium, Side::Left, faded(ui.ink.second, seen));
            let line = r.x + 36.0 + wide + count;
            ui.paint.hairline(line, r.right() - 14.0 - 22.0 * t.wash.max(away), r.center().y.round(), faded(ui.ink.line, seen));
            // The mark of what a click does shows when it is near, and stays while it is folded.
            ui.paint.icon(point(r.right() - 20.0, r.center().y), if self.folded.contains(p.name) { Icon::Right } else { Icon::Down }, 11.0, faded(ui.ink.second, t.wash.max(away) * seen), 0.0);
            if t.clicked && self.band.as_ref().is_none_or(|b| b.1.is_empty()) {
                fold = Some(p.name);
            }
        }
        let page = Rect::new(a.x, top - 4.0, a.w, a.h - top + 4.0);
        let on_page = self.ui.over(page);
        let at = self.ui.pointer.at;
        let (mut pressed, mut asked) = (None, None);
        let bare = crate::settings::number(crate::settings::ADVANCED, "HideFileExt") != Some(0);
        let mut waiting = HashSet::new();
        let clip = self.split.is_some().then(|| Rect::new(a.x, top, a.w, (a.h - top).max(0.0)));
        for i in first..last {
            let (r, there) = self.stands(i);
            let (r, seen) = (r.shifted(0.0, rise), seen * there);
            if let Some(c) = clip && (r.right() < c.x || r.x > c.right() || r.bottom() < c.y || r.y > c.bottom()) {
                continue;
            }
            let pic = self.face(i);
            let inner = self.inner(i);
            if self.archive.is_some() && inner.is_none() && let Some(row) = self.row(i) {
                waiting.insert(folder::face(row));
            }
            if pic.is_none() && let Some(row) = self.row(i) {
                waiting.insert(folder::face(row));
                waiting.insert(format!("in {}", if row.dir { "folder" } else { row.ext() }));
            }
            let Some(row) = self.row(i).cloned() else { continue };
            let key = id(("file", row.path()));
            let over = on_page && self.band.is_none() && self.ui.over(r.grown(-3.0));
            let ui = &self.ui;
            let on = self.chosen.contains(row.path());
            let lit = ui.spring(key, 0, if on { 1.0 } else { 0.0 }, 0.14, 1.0).clamp(0.0, 1.0);
            let wash = ui.spring(key, 1, if over { 1.0 } else { 0.0 }, 0.16, 1.0).clamp(0.0, 1.0);
            let plate = if self.tiles() { r.grown(-3.0) } else { Rect::new(r.x, r.y + 1.0, r.w, r.h - 2.0) };
            let round = if self.tiles() { 20.0 } else { plate.h / 2.0 };
            ui.paint.plate(plate, round, faded(ui.ink.hover, wash * (1.0 - lit) * seen));
            ui.paint.plate(plate, round, faded(ui.ink.accent, 0.2 * lit * seen));
            if self.focus_ring && self.cursor == Some(i) && !on {
                ui.paint.ring(plate, round, 1.5, faded(ui.ink.accent, 0.65 * seen));
            }
            let aimed = ui.spring(key, 7, if self.over.is_some_and(|p| p.x >= self.side_end()) && self.aimed.as_deref() == Some(row.path()) { 1.0 } else { 0.0 }, 0.18, 1.0).clamp(0.0, 1.0);
            if aimed > 0.01 {
                ui.paint.plate(plate, round, faded(ui.ink.accent, 0.35 * aimed));
                ui.paint.ring(plate, round, 1.5, faded(ui.ink.accent, aimed));
            }
            let mut written = layout.words(r, &row, bare, self.conf.facts);
            // Found by what is in it: the name, and the line beside it.
            let line = self.lines.get(row.path()).filter(|_| !self.query.is_empty() && self.contents);
            if line.is_some() {
                written.truncate(1);
                written[0].0.w = r.w * 0.34 - 50.0;
            }
            // Of what a search found it counts where it lies.
            let lies = row.path().rsplit_once('\\').map(|p| p.0).filter(|p| !self.query.is_empty() && self.archive.is_none() && !p.is_empty() && self.path() != BIN);
            if let Some(lies) = lies && self.tiles() && let Some(fact) = written.get_mut(1) {
                fact.1 = lies.rsplit('\\').next().unwrap_or(lies).into();
            }
            let name = written[0].1.clone();
            let naming = self.cursor == Some(i) && self.typing.as_ref().is_some_and(|t| t.0 == Typing::Name) && on;
            let (icon, words) = (layout.icon(r), layout.name(r));
            if let Some(pic) = &pic {
                // SAFETY: a plain query of our own bitmap.
                let s = unsafe { pic.GetPixelSize() };
                let k = (icon.w / s.width.max(1) as f32).min(icon.h / s.height.max(1) as f32).min(if self.tiles() { 1.0 } else { 9.0 } / 1.0_f32.min(ui.board.scale));
                let came = ui.spring_from(key, 2, if self.lasting(&folder::face(&row)) { 1.0 } else { 0.0 }, 1.0, 0.14, 1.0).clamp(0.0, 1.0);
                let box_ = Rect::around(icon.center(), s.width as f32 * k, s.height as f32 * k);
                // Its own picture takes the place of the icon.
                let own = ui.spring_from(key, 6, 0.0, if inner.is_some() { 1.0 } else { 0.0 }, 0.16, 1.0).clamp(0.0, 1.0);
                if let Some(pic) = &inner {
                    // SAFETY: as above.
                    let s = unsafe { pic.GetPixelSize() };
                    let k = (icon.w / s.width.max(1) as f32).min(icon.h / s.height.max(1) as f32).min(if self.tiles() { 1.0 } else { 9.0 } / 1.0_f32.min(ui.board.scale));
                    let box_ = Rect::around(icon.center(), s.width as f32 * k, s.height as f32 * k);
                    ui.paint.rounded(box_, 7.0_f32.min(box_.shorter() / 5.0), own * seen, || ui.paint.image(box_, pic, 1.0));
                }
                let came = came * (1.0 - own);
                let photo = !row.dir && !matches!(row.ext(), "exe" | "lnk" | "url" | "ico" | "msi") && self.archive.is_none() && folder::face(&row) == row.path();
                if photo {
                    ui.paint.rounded(box_, 7.0_f32.min(box_.shorter() / 5.0), came * seen, || ui.paint.image(box_, pic, 1.0));
                } else {
                    ui.paint.image(box_, pic, came * seen);
                }
            } else {
                ui.paint.icon(icon.center(), if row.dir { Icon::Folder } else { Icon::List }, icon.w * 0.5, faded(ui.ink.third, seen), 0.0);
            }
            if naming {
                if let Some((_, field)) = &mut self.typing {
                    let well = words.grown(3.0);
                    let come = ui.spring_from(id(("files-naming", row.path())), 0, 0.0, 1.0, 0.18, 1.0).clamp(0.0, 1.0);
                    ui.paint.plate(well, well.h.min(30.0) / 2.0, faded(ui.ink.page, come));
                    ui.paint.ring(well, well.h.min(30.0) / 2.0, 1.5, faded(ui.ink.accent, come));
                    let (r, size, side) = (Rect::new(words.x + 6.0, words.y, words.w - 12.0, words.h), if layout.grid { 13.5 } else { 15.0 }, if layout.grid { Side::Middle } else { Side::Left });
                    field.mouse(ui, words, r, size, side);
                    field.draw(ui, r, size, side, "");
                }
            } else {
                let (at, words, size, weight, side, _) = &written[0];
                ui.paint.text(*at, words, *size, *weight, *side, faded(ui.ink.text, seen));
            }
            for (at, words, size, weight, side, _) in &written[1..] {
                if !(naming && self.tiles()) {
                    ui.paint.text(*at, words, *size, *weight, *side, faded(quiet(&ui.ink), seen));
                }
            }
            if let Some(line) = line {
                let at = Rect::new(r.x + r.w * 0.34, r.y, r.w * 0.66 - 14.0, r.h);
                marked(ui, at, line, seen);
                // Which folder it lies in, for who asks.
                if over && let Some(lies) = lies {
                    ui.hint(&ui::Touch::over(), lies, plate);
                }
            }
            // How long ago it was says not when.
            if !self.tiles() && row.date != 0 && over && written.get(1).is_some_and(|w| ui.over(w.0)) {
                ui.hint(&ui::Touch::over(), &folder::stamp(row.date), written[1].0);
            }
            if self.tiles() && !naming {
                if over && let Some(lies) = lies {
                    let t = ui::Touch::over();
                    ui.hint(&t, lies, plate);
                } else if over && ui.paint.width(&name, 13.5, Weight::Medium) > words.w {
                    let t = ui::Touch::over();
                    ui.hint(&t, row.name(), plate);
                }
            }
            if over && ui.pointer.pressed {
                pressed = Some(i);
            }
            if over && ui.pointer.menu {
                asked = Some(i);
            }
        }
        if n == 0 && seen > 0.98 && self.bare == 0 {
            if self.trouble.is_none() && !self.query.is_empty() && self.inside() && self.looking {
                let wait = ui::controls::wait_seen(&self.ui, id("files-wait"));
                if wait > 0.01 {
                    for i in 0..3 {
                        let w = (a.w * [0.46, 0.34, 0.4][i]).min(320.0);
                        self.ui.paint.plate(Rect::new(a.x + 24.0, top + 28.0 + i as f32 * 38.0, w, 12.0), 6.0, faded(self.ui.ink.fill, wait));
                    }
                }
            } else {
                let come = self.ui.spring_from(id("files-empty"), 0, 0.0, 1.0, 0.3, 1.0).clamp(0.0, 1.0);
                let (icon, title, detail): (Icon, String, &str) = if let Some(trouble) = &self.trouble {
                    let ic = if trouble.contains("permission") {
                        Icon::Lock
                    } else if trouble.contains("network") || trouble.contains("computer") {
                        Icon::Globe
                    } else if trouble.contains("asleep") || trouble.contains("drive") {
                        Icon::Eject
                    } else {
                        Icon::Folder
                    };
                    (ic, trouble.clone(), "Press Backspace to go back, or F5 to try again.")
                } else if self.path() == BIN && self.query.is_empty() {
                    (Icon::Trash, "The Recycle Bin is empty".into(), "Items you delete show up here until you empty it.")
                } else if self.path() == RECENT && self.query.is_empty() {
                    (Icon::Recent, "Nothing here".into(), "Files you open show up here.")
                } else if self.query.is_empty() {
                    (Icon::Folder, "This folder is empty".into(), "Drag files here or press Ctrl+Shift+N for a new folder.")
                } else if self.inside() {
                    (Icon::Search, "Nothing found".into(), "Try another word, or clear the search to see everything.")
                } else {
                    (Icon::Search, "Nothing found yet".into(), "Try another word, or clear the search to see everything.")
                };
                let cx = a.center().x;
                let cy = (top + (a.h - top) * 0.36).max(top + 80.0);
                self.ui.paint.icon(point(cx, cy - 30.0), icon, 34.0, faded(self.ui.ink.third, come), 0.0);
                self.ui.paint.text(Rect::new(a.x + 24.0, cy, a.w - 48.0, 30.0), &title, 18.0, Weight::Bold, Side::Middle, faded(self.ui.ink.text, come));
                self.ui.paint.text(Rect::new(a.x + 24.0, cy + 32.0, a.w - 48.0, 24.0), detail, 14.0, Weight::Regular, Side::Middle, faded(self.ui.ink.second, come));
            }
        }
        if !self.asked.is_empty() && self.split.is_none() {
            for k in self.fetch.only(&waiting) {
                self.asked.remove(&k);
            }
        }
        self.pointer(on_page, at, pressed, asked);
        if let Some(name) = fold {
            if !self.folded.remove(name) {
                self.folded.insert(name);
            }
            (self.cursor, self.band) = (None, None);
            self.chosen.clear();
            self.arrange();
            self.ui.go_on(true);
        }
        if !self.tiles() {
            self.columns(off);
        }
        if let Some(old) = &self.old {
            let k = self.ui.spring(id("files-switch"), 0, 1.0, 0.26, 1.0).clamp(0.0, 1.0);
            self.ui.board.again_at(old, 1.0 - k);
            if k > 0.996 {
                self.old = None;
            }
        }
    }

    /// The second click of two is about the same file, though the files made room in between.
    fn twice(&mut self) {
        let p = &self.ui.pointer;
        let bare = !self.menu.is_open() && !self.extra.is_open() && self.peek.is_none() && self.typing.is_none() && !self.held.ctrl && !self.held.shift;
        let (true, true, Some(at)) = (p.pressed, bare, p.at) else { return };
        let same = self.last.as_ref().is_some_and(|(_, t, from)| t.elapsed().as_secs_f32() < TWICE && (at.x - from.x).hypot(at.y - from.y) < 5.0);
        if !same {
            return;
        }
        let path = self.last.take().map(|l| l.0).unwrap_or_default();
        if let Some(i) = (0..self.shown.len()).find(|i| self.row(*i).is_some_and(|r| r.path() == path)) {
            self.ui.pointer.pressed = false;
            self.choose_only(i);
            self.open();
        }
    }

    fn pointer(&mut self, on_page: bool, at: Option<Point>, pressed: Option<usize>, asked: Option<usize>) {
        let Some(p) = at.filter(|_| !self.peek.as_ref().is_some_and(|p| p.open) && !self.extra.is_open()) else { return };
        let off = self.off();
        if self.ui.pointer.pressed && on_page && !(self.typing.is_some() && pressed.is_some() && pressed == self.cursor && self.typing.as_ref().is_some_and(|t| t.0 == Typing::Name)) {
            if let Some((Typing::Name, field)) = self.typing.take() {
                let words = field.words();
                self.named(words);
            }
            if let Some(i) = pressed {
                let path = self.row(i).map(|r| r.path().to_string()).unwrap_or_default();
                let again = self.last.take().is_some_and(|(k, t, _)| k == path && t.elapsed().as_secs_f32() < TWICE);
                if again && !self.held.ctrl && !self.held.shift {
                    self.choose_only(i);
                    self.open();
                    return;
                }
                self.last = Some((path.clone(), Instant::now(), p));
                // One of several chosen stays so until the button goes up: they may be dragged.
                if !self.chosen.contains(&path) || self.held.ctrl || self.held.shift {
                    self.choose(i);
                }
                (self.cursor, self.hand) = (Some(i), Some(p));
            } else {
                let kept = if self.held.ctrl { self.chosen.clone() } else { HashSet::new() };
                self.chosen = kept.clone();
                if !self.wish.as_ref().is_some_and(wish::Wish::single) {
                    self.band = Some((point(p.x, p.y + off), kept));
                }
            }
        }
        if let Some(from) = self.hand {
            if self.ui.pointer.released {
                self.hand = None;
                if !self.held.ctrl && !self.held.shift && let Some(i) = self.cursor {
                    if self.chosen.len() > 1 {
                        self.choose_only(i);
                    }
                    if self.conf.single {
                        self.last = None;
                        self.open();
                        return;
                    }
                }
            } else if (p.x - from.x).hypot(p.y - from.y) > 7.0 {
                self.hand = None;
                self.last = None;
                let files = self.picked();
                if self.path() == BIN {
                    self.note = Some("Restore it first: right-click it");
                } else if self.archive.is_some() {
                    self.note = Some("Taking it out\u{2026}");
                    self.lifted = Some(self.path());
                    folder::take_out(files, true, self.post.clone());
                } else {
                    self.act.push(Do::Drag(files));
                }
            }
        }
        if let Some((from, kept)) = &self.band {
            let b = self.ui.board.bounds();
            // At the edge the page moves along.
            let speed = (self.top() - p.y).max(0.0) - (p.y - b.h + 20.0).max(0.0);
            if speed != 0.0 {
                self.tabs[self.now].scroll -= speed * self.ui.dt() * 9.0;
                self.ui.go_on(true);
            }
            let y = from.y - off;
            let r = Rect::new(from.x.min(p.x), y.min(p.y), (from.x - p.x).abs(), (y - p.y).abs());
            if r.w + r.h > 5.0 {
                let mut chosen = kept.clone();
                for i in 0..self.shown.len() {
                    let t = self.place(i).grown(-10.0);
                    if t.x < r.right() && r.x < t.right() && t.y < r.bottom() && r.y < t.bottom() {
                        chosen.insert(self.rows[self.shown[i]].path().to_string());
                    }
                }
                self.chosen = chosen;
                let round = 9.0_f32.min(r.shorter() / 2.0);
                self.ui.paint.plate(r, round, faded(self.ui.ink.accent, 0.13));
                self.ui.paint.ring(r, round, 1.0, faded(self.ui.ink.accent, 0.6));
            }
            if self.ui.pointer.released || !self.ui.pointer.down {
                self.band = None;
            }
        }
        // What a menu is asked for does not bring the pane: that waits for a plain choice.
        if self.ui.pointer.pressed {
            self.asked_for = false;
        }
        if self.ui.pointer.menu && on_page {
            self.asked_for = !self.paned;
            match asked {
                Some(i) => {
                    if !self.row(i).is_some_and(|r| self.chosen.contains(r.path())) {
                        self.choose_only(i);
                    }
                    self.cursor = Some(i);
                }
                None => self.chosen.clear(),
            }
            self.ask(p);
        }
    }

    /// The names of the columns, which sort by them.
    fn columns(&mut self, off: f32) {
        let a = self.area();
        let top = self.top() + self.split_head();
        let r = Rect::new(a.x + PAD, top + 2.0, a.w - 2.0 * PAD, HEAD);
        // From where the edge of the toolbar begins to clear: between the two the rows would show. It is all there before
        // the first row has come through under the names.
        let from = self.top() - 24.0;
        edge::above(&self.ui, Rect::new(a.x, from, a.w, top + HEAD + 40.0 - from), top + HEAD - 12.0 - from, 3.0 * off);
        if self.inside() {
            let ink = self.ui.ink.second;
            self.ui.paint.text(Rect::new(r.x + 14.0, r.y, r.w * 0.34, r.h), "Name", 13.0, Weight::Bold, Side::Left, ink);
            self.ui.paint.text(Rect::new(r.x + r.w * 0.34, r.y, r.w * 0.66, r.h), "Found in it", 13.0, Weight::Bold, Side::Left, ink);
            return;
        }
        let mut by = None;
        for (i, (name, from, to)) in [("Name", 0.0, 0.52), ("Date", 0.52, 0.76), ("Kind", 0.76, 0.88), ("Size", 0.88, 1.0)].into_iter().enumerate() {
            let c = Rect::new(r.x + r.w * from, r.y, r.w * (to - from) - 14.0, r.h);
            let t = self.ui.touch(id(("column", i)), c);
            let on = self.sort.0 == i;
            let ink = if on || t.hover { self.ui.ink.text } else { self.ui.ink.second };
            let words = if on { format!("{name} {}", if self.sort.1 { "↓" } else { "↑" }) } else { name.to_string() };
            let side = if i == 3 { Side::Right } else { Side::Left };
            let c = if i == 0 { Rect::new(c.x + 14.0, c.y, c.w, c.h) } else { c };
            self.ui.paint.text(c, &words, 13.0, Weight::Bold, side, ink);
            if t.clicked {
                by = Some(i);
            }
        }
        if let Some(i) = by {
            // What is new or large is looked for more often than what is old or small.
            self.sort = (i, if self.sort.0 == i { !self.sort.1 } else { i == 1 || i == 3 });
            self.keep_view();
            self.arrange();
        }
    }

    fn header(&mut self) {
        let b = self.ui.board.bounds();
        let a = self.full_area();
        // What is scrolled goes under the buttons, and out at the foot.
        let off = self.off().max(self.split.as_ref().map_or(0.0, |s| s.mate.scroll));
        edge::above(&self.ui, Rect::new(a.x, 0.0, b.w - a.x, self.top() + if self.tiles() { 34.0 } else { 14.0 }), if self.tiles() { ROW } else { self.top() - 34.0 }, off);
        let page = self.area();
        edge::below(&self.ui, Rect::new(page.x, page.h - 64.0, page.w, 64.0), 0.0, self.tall - page.h - self.off());
        let y = ROW;
        // Back and on again.
        let nav = Rect::new(a.x + PAD, y, 88.0, 44.0);
        match bar(&self.ui, "files-nav", nav, &[Icon::Left, Icon::Right]) {
            Some(Icon::Left) => self.step(true),
            Some(_) => self.step(false),
            None => {}
        }
        let icons = [Icon::Min, if self.maximized { Icon::Restore } else { Icon::Max }, Icon::Close];
        // A window another one waits for is not put away.
        let icons = if self.wish.is_some() { &icons[2..] } else { &icons[..] };
        let wide = 42.0 * icons.len() as f32;
        let win = Rect::new(b.right() - 14.0 - wide, 9.0, wide, 40.0);
        match bar(&self.ui, "window", win, icons) {
            Some(Icon::Min) => self.act.push(Do::Min),
            Some(Icon::Close) => self.act.push(Do::Close),
            Some(_) => self.act.push(Do::Max),
            None => {}
        }
        let more = point(b.right() - 14.0 - 22.0, y + 22.0);
        let more_rect = Rect::around(more, 44.0, 44.0);
        let t = ui::controls::orb(&self.ui, "files-more", more, 44.0, Icon::Dots);
        self.ui.hint(&t, "More", more_rect);
        if t.clicked {
            let rows = List::default()
                .and([
                    choice("Split view", self.is_split(), Pick::Split).keys("Ctrl+Shift+S"),
                    choice("Preview pane", self.conf.pane, Pick::TogglePane).keys("Alt+P"),
                ])
                .and([
                    act(Icon::Marquee, "Invert selection", Pick::Invert).on(!self.shown.is_empty()).keys("Ctrl+I"),
                ])
                .and([
                    act(Icon::Add, "New tab", Pick::NewTab).keys("Ctrl+T"),
                    act(Icon::Undo, "Reopen closed tab", Pick::ReopenTab).on(!self.closed_tabs.is_empty()).keys("Ctrl+Shift+T"),
                ]);
            self.menu_of(more_rect, rows);
        }
        let beside = point(more.x - 54.0, y + 22.0);
        let on = self.conf.pane;
        let t = ui::controls::orb(&self.ui, "files-beside", beside, 44.0, Icon::Beside);
        self.ui.hint(&t, if on { "Hide the preview" } else { "Show a preview" }, Rect::around(beside, 44.0, 44.0));
        if t.clicked {
            self.set(|c| c.pane = !on);
            if !on && self.chosen.is_empty() {
                self.note = Some("Choose a file to see its preview");
            }
        }
        let view = point(beside.x - 54.0, y + 22.0);
        let t = ui::controls::orb(&self.ui, "files-view", view, 44.0, if self.grid { Icon::List } else { Icon::Grid });
        self.ui.hint(&t, if self.grid { "Show as a list" } else { "Show as tiles" }, Rect::around(view, 44.0, 44.0));
        if t.clicked {
            self.grid = !self.grid;
            self.fresh = true;
            self.keep_view();
        }
        // The search grows when it is used.
        let searching = self.typing.as_ref().is_some_and(|t| t.0 == Typing::Search) || !self.query.is_empty();
        let room = view.x - 34.0 - nav.right() - 12.0;
        let opened = if searching { 292.0_f32.min(room * 0.5) } else { 44.0 };
        let wide = self.ui.spring(id("files-search"), 9, opened, 0.3, 0.8);
        let s = Rect::new(view.x - 34.0 - wide, y, wide, 44.0);
        let find = ui::controls::finder(&self.ui, id("files-search"), s, searching, true);
        let (t, words) = (find.touch, find.words);
        if !searching {
            self.ui.hint(&t, "Search", s);
        }
        // The words come as there is room for them, and go with it.
        if words.w > crate::field::NARROW {
            match &mut self.typing {
                Some((Typing::Search, typed)) => typed.seek(&self.ui, ui::id("files-search"), &find, 15.0, true, "Search"),
                _ if self.query.is_empty() => {
                    let ink = faded(self.ui.ink.second, crate::field::room(words));
                    self.ui.paint.text(words, "Search", 15.0, Weight::Regular, Side::Left, ink);
                }
                _ => self.ui.paint.own(words, &self.query, 15.0, Weight::Medium, Side::Left, self.ui.ink.text),
            }
        }
        if find.stop {
            self.typing = None;
            if !self.query.is_empty() {
                self.end_search();
            }
        } else if t.clicked && !self.typing.as_ref().is_some_and(|t| t.0 == Typing::Search) {
            self.search();
        }
        // Everything out of the archive on show.
        let mut end = s.x - 12.0;
        // How much further that is once all has come to rest.
        let mut more = wide - opened;
        // What the words are looked for in.
        let choice = searching && self.searches_inside() && end + more - nav.right() > 300.0;
        let come = self.ui.spring(id("files-within-comes"), 0, if choice { 1.0 } else { 0.0 }, 0.24, 1.0).clamp(0.0, 1.0);
        if come > 0.01 && choice {
            let r = Rect::new(end - 168.0, y + 4.0, 168.0, 36.0);
            let mut picked = None;
            let _ = self.ui.board.pane(&Pane { opacity: come, ..Pane::new(r, 18.0, self.ui.tone()) });
            self.ui.paint.rounded(r, 18.0, come, || picked = ui::controls::segmented(&self.ui, id("files-within"), r, &["Names", "Contents"], usize::from(self.contents)));
            if let Some(n) = picked.filter(|n| (*n == 1) != self.contents) {
                self.contents = n == 1;
                self.rows.clear();
                self.lines.clear();
                self.searched();
            }
            end -= (r.w + 12.0) * come;
            more -= (r.w + 12.0) * (1.0 - come);
        }
        if let Some((archive, _)) = self.archive.clone() {
            let w = self.ui.paint.width("Extract all", 15.0, Weight::Bold) + 40.0;
            if ui::controls::button(&self.ui, id("files-extract"), Rect::new(end - w, y, w, 44.0), "Extract all", true) {
                zip::run(vec![archive], zip::How::Folder, self.post.clone(), false);
            }
            end -= w + 12.0;
        }
        if self.path() == BIN && self.bare == 0 {
            let some = !self.chosen.is_empty();
            // What can be done here, for what is chosen or for all of it. Restoring all gives way first.
            let left = end - nav.right() - 12.0;
            let tools = if some { [("Delete", true, Pick::AskWipe), ("Restore", false, Pick::Restore)] } else { [("Empty", true, Pick::AskEmpty), ("Restore all", false, Pick::AskAll)] };
            let live = !self.rows.is_empty();
            for (n, (name, red, pick)) in tools.into_iter().enumerate() {
                let goal = self.ui.paint.width(name, 15.0, Weight::Bold) + 38.0;
                if n == 1 && left < 460.0 && !some {
                    break;
                }
                let key = id(("bin-tool", n));
                let w = self.ui.spring(key, 9, goal, 0.3, 0.86);
                let r = Rect::new(end - w, y, w, 44.0);
                let t = if live { self.ui.touch(key, r) } else { Default::default() };
                let light = self.ui.light(key.with("light"), r);
                let r = self.ui.give(key, &t, r);
                let _ = self.ui.board.pane(&Pane { light, ..Pane::new(r, r.h / 2.0, self.ui.tone()) });
                self.ui.paint.plate(r, r.h / 2.0, faded(self.ui.ink.hover, t.wash));
                let ink = if !live { self.ui.ink.third } else if red { self.ui.ink.warn } else { self.ui.ink.text };
                self.ui.paint.text(r, name, 15.0, Weight::Bold, Side::Middle, ink);
                if t.clicked {
                    self.act(pick);
                }
                end -= w + 10.0;
            }
        }
        let bar = Rect::new(nav.right() + 12.0, y, (end - nav.right() - 12.0).max(60.0), 44.0);
        self.crumbs(bar, (bar.w + more).max(60.0));
        let head = side::head(&self.ui) * 0.9;
        self.strip(Rect::new(a.x + PAD - 6.0 + head, 11.0, win.x - a.x - PAD - 6.0 - head, 36.0));
        if self.bare > 0 {
            return;
        }
        // How much there is.
        let n = self.chosen.len();
        // What was done or could not be is told until the next click.
        if self.ui.pointer.pressed && self.note.is_some_and(|n| !n.ends_with('\u{2026}')) {
            self.note = None;
        }
        let words = if let Some(note) = self.note {
            note.into()
        } else if n > 0 {
            let sum: u64 = self.rows.iter().filter(|r| self.chosen.contains(r.path())).map(Row::bytes).sum();
            let picked = grouped(n);
            if sum > 0 { format!("{picked} selected  ·  {}", folder::bytes(sum)) } else { format!("{picked} selected") }
        } else {
            let items = format!("{} item{}", grouped(self.shown.len()), if self.shown.len() == 1 { "" } else { "s" });
            let path = self.path();
            let held: u64 = if path == BIN { self.rows.iter().map(Row::bytes).sum() } else { 0 };
            let items = if held > 0 { format!("{items}  \u{b7}  {}", folder::bytes(held)) } else { items };
            let drive = self.drives.iter().find(|d| !gathered(&path) && path.to_lowercase().starts_with(&d.path.to_lowercase()));
            drive.map_or(items.clone(), |d| format!("{items}  \u{b7}  {} free", folder::bytes(d.free)))
        };
        // Other words come in where the old ones go.
        let key = id("files-count");
        if words != self.said.0 {
            self.said.1 = std::mem::replace(&mut self.said.0, words.clone());
            self.ui.put(key, 2, 0.0);
        }
        let new = self.ui.spring(key, 2, 1.0, 0.22, 1.0).clamp(0.0, 1.0);
        let w = self.ui.spring(id("files-count"), 0, self.ui.paint.width(&words, 13.0, Weight::Medium) + 30.0, 0.3, 0.85);
        let right = self.active_rect().right() - 14.0;
        if self.active_rect().w < 460.0 {
            return;
        }
        let r = Rect::new(right - w, b.bottom() - 46.0 - self.foot(), w, 30.0);
        let seen = self.ui.spring_from(id("files-count"), 1, 0.0, 1.0, 0.2, 1.0).clamp(0.0, 1.0);
        let _ = self.ui.board.pane(&Pane { opacity: seen, ..Pane::new(r, 15.0, self.ui.tone()) });
        if new < 0.996 {
            self.ui.paint.text(r, &self.said.1, 13.0, Weight::Medium, Side::Middle, faded(self.ui.ink.text, seen * (1.0 - 2.0 * new).max(0.0)));
        }
        self.ui.paint.text(r, &words, 13.0, Weight::Medium, Side::Middle, faded(self.ui.ink.text, seen * (2.0 * new - 1.0).max(0.0)));
    }

    /// Where the rows below the path are, while they are open.
    fn listed(&self) -> Option<Rect> {
        let open = self.line.open && self.typing.as_ref().is_some_and(|t| t.0 == Typing::Path);
        open.then(|| self.rows_at())
    }

    fn rows_at(&self) -> Rect {
        Rect::new(self.bar.x, self.bar.bottom() + 8.0, self.bar.w.min(560.0), ITEM * self.line.rows.len() as f32 + 16.0)
    }

    /// What the line being typed could become.
    fn below(&mut self) {
        let open = self.listed().is_some();
        let key = id("line");
        let seen = self.ui.spring_from(key, 0, 0.0, if open { 1.0 } else { 0.0 }, 0.16, 1.0).clamp(0.0, 1.0);
        if seen < 0.004 {
            return;
        }
        let ui = &self.ui;
        let to = self.rows_at();
        let tall = if open { ui.spring_from(key, 1, to.h, to.h, 0.2, 0.9) } else { ui.spring_now(key, 1) };
        let r = Rect::new(to.x, to.y - 8.0 * (1.0 - seen), to.w, tall);
        let _ = ui.board.pane(&Pane { opacity: seen, ..Pane::new(r, 24.0, ui.tone()) });
        ui.asleep.set(!open);
        let mut go = None;
        ui.paint.clipped(r, || {
            for (i, h) in self.line.rows.iter().enumerate() {
                let c = Rect::new(r.x + 8.0, r.y + 8.0 + ITEM * i as f32, r.w - 16.0, ITEM);
                let t = ui.touch(id(("line", i)), c);
                let on = ui.spring(id(("line-on", i)), 0, if self.line.pick == Some(i) { 1.0 } else { 0.0 }, 0.12, 1.0).clamp(0.0, 1.0);
                ui.paint.plate(c, c.h / 2.0, faded(ui.ink.hover, t.wash.max(on * 1.5) * seen));
                ui.paint.icon(point(c.x + 22.0, c.center().y), h.icon, 17.0, faded(ui.ink.second, seen), t.t);
                let wide = (ui.paint.width(&h.name, 15.0, Weight::Medium) + 4.0).min(c.w - 60.0);
                ui.paint.text(Rect::new(c.x + 44.0, c.y, wide, c.h), &h.name, 15.0, Weight::Medium, Side::Left, faded(ui.ink.text, seen));
                ui.paint.text(Rect::new(c.x + 56.0 + wide, c.y, (c.w - wide - 72.0).max(0.0), c.h), h.note, 13.5, Weight::Regular, Side::Left, faded(ui.ink.second, seen));
                if t.clicked && open {
                    go = Some(h.line.clone());
                }
            }
        });
        ui.asleep.set(false);
        if let Some(line) = go {
            self.lead(line, false);
        }
    }

    /// The path, a step at a time. The bare glass beside it lets one be typed. `rests`: how wide it comes to be. The
    /// steps are laid out for that at once and glide there: they do not change with each frame of the way.
    fn crumbs(&mut self, r: Rect, rests: f32) {
        self.bar = r;
        let ui = &self.ui;
        let _ = ui.board.pane(&Pane::new(r, 22.0, ui.tone()));
        let words = Rect::new(r.x + 20.0, r.y, r.w - 40.0, r.h);
        let beside = ui.pointer.pressed && !ui.over(r) && self.listed().is_none_or(|l| !ui.over(l));
        if beside && self.typing.as_ref().is_some_and(|t| t.0 == Typing::Path) {
            self.typing = None;
        }
        let typing = self.typing.as_ref().is_some_and(|t| t.0 == Typing::Path);
        // The steps glide to where they stand in the path as it is typed, and turn into that on the way.
        let k = ui.spring(id("crumbs typed"), 0, if typing { 1.0 } else { 0.0 }, 0.3, 1.0).clamp(0.0, 1.0);
        let part = |a: f32, b: f32| ((k - a) / (b - a)).clamp(0.0, 1.0);
        let path = self.path();
        // One that is too long to glide into waits until the steps are gone: no words over words.
        let fits = ui.paint.width(&path, 15.0, Weight::Medium) <= words.w;
        let (typed, stepped) = if fits { (part(0.35, 0.95), 1.0 - part(0.3, 0.8)) } else { (part(0.5, 1.0), 1.0 - part(0.0, 0.5)) };
        if let Some((Typing::Path, field)) = &mut self.typing {
            field.mouse(ui, r, words, 15.0, Side::Left);
            self.typed = field.ghost();
        }
        if typed > 0.0 {
            let draw = |f: &Field| f.draw(ui, words, 15.0, Side::Left, "A folder, a program or a command");
            match &self.typing {
                Some((Typing::Path, field)) if typed >= 1.0 => draw(field),
                Some((Typing::Path, field)) => ui.paint.rounded(r, 22.0, typed, || draw(field)),
                _ => ui.paint.rounded(r, 22.0, typed, || draw(&self.typed)),
            }
        }
        if self.bare > 0 || stepped <= 0.0 {
            return;
        }
        let steps = steps(&path);
        let weight = |i: usize| if i + 1 == steps.len() { Weight::Bold } else { Weight::Medium };
        let long: Vec<f32> = steps.iter().enumerate().map(|(i, s)| ui.paint.width(&s.1, 15.0, weight(i))).collect();
        let (from, widths) = crumbs_in(&long, rests);
        let gone: f32 = widths[..from].iter().map(|w| w + BETWEEN).sum();
        // Another folder has its own: nothing glides from one to the next.
        let off = ui.length(id(("crumbs off", &path)), 0, gone, 0.3, 1.0);
        let (mut x, mut go, mut on, mut edit) = (r.x + 9.0 - off, None, false, false);
        let inside = Rect::new(r.x + 9.0, r.y, r.w - 18.0, r.h);
        let mut read = 0;
        ui.paint.clipped(inside, || for i in 0..steps.len() {
            let last = i + 1 == steps.len();
            let w = widths[i];
            let c = Rect::new(x, r.y + 6.0, w, r.h - 12.0);
            // The front ones dissolve on their way out.
            let seen = (1.0 - (inside.x - x) / (0.6 * w).max(1.0)).clamp(0.0, 1.0) * stepped;
            x = c.right() + BETWEEN;
            // Its own place in the path, if that is all on show.
            let there = path.get(read..).and_then(|p| p.find(&steps[i].1)).map(|n| read + n);
            if let Some(n) = there {
                read = n + steps[i].1.len();
            }
            let c = match there.filter(|_| k > 0.0 && fits) {
                Some(n) => c.shifted((words.x + ui.paint.width(&path[..n], 15.0, Weight::Medium) - c.x - 11.0) * k, 0.0),
                None => c,
            };
            if seen <= 0.0 {
                continue;
            }
            let t = ui.touch(id(("crumb", i)), if i >= from && !typing { c } else { Rect::default() });
            // The folder one is in already: a click on it types, as beside it.
            on |= (t.hover || t.held) && !last;
            ui.paint.plate(c, 16.0, faded(ui.ink.hover, t.wash * seen));
            ui.paint.text(Rect::new(c.x + 9.0, c.y, c.w - 18.0, c.h), &steps[i].1, 15.0, weight(i), Side::Middle, faded(if last { ui.ink.text } else { ui.ink.second }, seen));
            if long[i] > c.w - 18.0 {
                ui.hint(&t, &steps[i].1, c);
            }
            if !last {
                ui.paint.icon(point(c.right() + 8.0, c.center().y), Icon::Right, 10.0, faded(ui.ink.third, seen), 0.0);
            }
            if t.clicked && !last {
                go = Some(steps[i].0.clone());
            }
            edit |= t.clicked && last;
        });
        if typing {
            return;
        }
        let rest = ui.touch(id("crumbs"), r);
        if let Some(to) = go {
            self.go(&to);
        } else if edit || rest.clicked && !on {
            self.type_path();
        }
    }

    /// The tabs, always there: a click brings one forward, the middle button closes it, and it is
    /// dragged along to another place.
    fn strip(&mut self, r: Rect) {
        let over = self.over;
        let tabs: Vec<tabs::Look> = self
            .tabs
            .iter()
            .enumerate()
            .map(|(i, tab)| tabs::Look {
                n: tab.n,
                icon: if tab.path == HOME { Icon::Grid } else if tab.path == RECENT { Icon::Recent } else if tab.path == BIN { Icon::Trash } else { Icon::Folder },
                name: if self.bare > 0 { String::new() } else { title(&tab.path) },
                full: &tab.path,
                dot: false,
                aimed: self.aimed.as_ref() == Some(&tab.path) && over.zip(self.strip.at.get(i)).is_some_and(|(o, c)| inside(*c, o)),
            })
            .collect();
        match self.strip.draw(&self.ui, r, &tabs, self.now) {
            Some(tabs::Act::Shut(i)) => self.close_tab(i),
            Some(tabs::Act::Show(i)) => self.show_tab(i),
            Some(tabs::Act::Add) => self.new_tab(&Self::start(self.conf.first)),
            Some(tabs::Act::Move(from, to)) => {
                let front = self.tabs[self.now].n;
                let tab = self.tabs.remove(from);
                self.tabs.insert(to, tab);
                self.now = self.tabs.iter().position(|t| t.n == front).unwrap_or(0);
            }
            None => {}
        }
    }

    /// Whether the files opened last have a place of their own.
    fn recents(&self) -> bool {
        self.conf.side[6] && self.conf.recents
    }

    /// How many places stand above the pinned ones.
    fn tops(&self) -> usize {
        usize::from(self.conf.side[0]) + usize::from(self.recents())
    }

    /// Where the line before the pinned thing `i` is.
    fn pin_line(&self, i: usize) -> f32 {
        72.0 + ITEM * (i + self.tops()) as f32 - self.side_off
    }

    fn sidebar(&mut self) {
        let ui = &self.ui;
        let high = ui.board.bounds().h;
        let path = self.path();
        let mut spots: Vec<(Rect, Icon, String, String, Option<f32>)> = Vec::new();
        let off = ui.spring(id("files-side"), 2, self.side_off, 0.2, 1.0);
        let mut y = 72.0 - off;
        let mut add = |y: &mut f32, icon, name: &str, to: String, used: Option<f32>| {
            let h = if used.is_some() { DRIVE } else { ITEM };
            spots.push((Rect::new(14.0, *y, SIDE - 28.0, h), icon, name.to_string(), to, used));
            *y += h;
        };
        let show = self.conf.side;
        let (base, recents) = (self.tops(), self.recents());
        if show[0] {
            add(&mut y, Icon::Grid, "Home", HOME.into(), None);
        }
        if recents {
            add(&mut y, Icon::Recent, "Recent", RECENT.into(), None);
        }
        for (name, to) in &self.places {
            let icon = match name.as_str() {
                "Desktop" => Icon::Windowed,
                "Downloads" => Icon::Reveal,
                "Documents" => Icon::List,
                "Pictures" => Icon::Sun,
                "Music" => Icon::Music,
                "Videos" => Icon::Video,
                _ => Icon::Folder,
            };
            add(&mut y, icon, name, to.clone(), None);
        }
        let drives = show[4] && !self.drives.is_empty();
        let title_at = y + 12.0;
        if drives {
            y += 36.0;
            for d in &self.drives {
                add(&mut y, Icon::Folder, &d.name, d.path.clone(), Some(d.used));
            }
        }
        y += 8.0;
        for (icon, name, to) in &self.far {
            add(&mut y, *icon, name, to.clone(), None);
        }
        // At its foot, whatever is scrolled above.
        let feet = if self.wish.is_some() { 0 } else { 1 + usize::from(show[5]) };
        let foot = high - side::GAP - 8.0 - feet as f32 * ITEM;
        let most = (y + off + 10.0 - foot).max(0.0);
        let held = spots.len();
        for (n, (icon, name, to)) in [(Icon::Trash, "Recycle Bin", BIN), (Icon::Gear, "Settings", SETTINGS)].into_iter().skip(2 - feet).enumerate() {
            let at = Rect::new(14.0, foot + n as f32 * ITEM, SIDE - 28.0, ITEM);
            spots.push((at, icon, name.to_string(), to.to_string(), None));
        }
        // The place itself, or the nearest one it lies in.
        let now = nearest(spots.iter().map(|s| s.3.as_str()), &path).filter(|_| self.bare == 0);
        let (mut go, mut asks, mut took) = (None, None, None);
        let n = self.places.len();
        let hand = self.side_hand.clone();
        let p = ui.pointer;
        let (over, left) = (self.over, side::beside(ui, SIDE));
        let turned = side::draw(ui, SIDE, 29.0, self.wish.as_ref().map_or("Files", |w| w.title()), || {
            let lit = now.map(|i| {
                // Those at the foot do not scroll.
                let off = if i < held { off } else { 0.0 };
                let at = ui.spring(id("files-side"), 0, spots[i].0.y + off, 0.34, 0.82) - off;
                let h = ui.spring(id("files-side"), 1, spots[i].0.h, 0.34, 0.82);
                apart(Rect { y: at, h, ..spots[i].0 })
            });
            let mut row = |i: usize, plate: &ui::plate::Plate| {
                let (a, icon, name, to, used) = &spots[i];
                if i < held && (a.y > foot || a.bottom() < 40.0) {
                    return;
                }
                // Those that are pinned glide when they change places; the one in the hand goes with it.
                let pin = i >= base && i < base + n;
                let carried = hand.as_ref().filter(|h| h.2 && h.0 == *to).and(p.at);
                let a = &match carried {
                    Some(at) => {
                        let y = (at.y - a.h / 2.0).clamp(72.0, (foot - a.h).max(72.0));
                        ui.put(id(("pin", to)), 3, y + off);
                        Rect { y, ..*a }
                    }
                    None if pin => Rect { y: ui.spring_from(id(("pin", to)), 3, a.y + off, a.y + off, 0.3, 0.86) - off, ..*a },
                    None => *a,
                };
                let t = ui.touch(id(("place", to)), if i < held { Rect { h: a.h.min(foot - 6.0 - a.y).max(0.0), ..*a } } else { *a });
                if pin && p.pressed && t.hover {
                    took = Some((to.clone(), p.at.unwrap_or_default(), false));
                }
                if p.menu && t.hover {
                    asks = Some((i, to.clone()));
                }
                let here = Some(i) == now || self.bare == 2;
                if carried.is_some() || self.bare == 2 {
                    side::chosen(ui, apart(*a), 1.0);
                } else if t.hover && !here {
                    plate.on(apart(*a));
                }
                let (lift, size) = if used.is_some() { (-12.0, 14.0) } else { (0.0, 15.0) };
                let weight = if here { Weight::Bold } else { Weight::Medium };
                if ui.paint.width(name, size, weight) > a.w - 54.0 {
                    ui.hint(&t, to, *a);
                }
                let aimed = ui.spring(id(("place", i)), 7, if over.is_some_and(|p| p.x < left) && self.aimed.as_ref() == Some(to) { 1.0 } else { 0.0 }, 0.18, 1.0);
                ui.paint.plate(apart(*a), 18.0, faded(ui.ink.accent, 0.35 * aimed));
                ui.paint.icon(point(a.x + 23.0, a.center().y), *icon, 19.0 - t.flex(), side::ink(ui, id(("place", to)), here), t.t);
                ui.paint.text(Rect::new(a.x + 45.0, a.y + lift, a.w - 54.0, a.h), name, size, weight, Side::Left, ui.ink.text);
                if let Some(used) = used {
                    let well = Rect::new(a.x + 45.0, a.y + 28.0, a.w - 63.0, 4.0);
                    ui::controls::gauge(ui, well, 0.0, *used, if *used > 0.9 { ui.ink.red } else { ui.ink.accent }, 1.0);
                    if let Some(d) = self.drives.iter().find(|d| d.path == *to) {
                        let words = format!("{} free of {}", folder::bytes(d.free), folder::bytes(d.all));
                        ui.paint.text(Rect::new(well.x, well.bottom() + 3.0, a.w - 52.0, 16.0), &words, 11.5, Weight::Regular, Side::Left, ui.ink.second);
                    }
                }
                if t.clicked && hand.as_ref().is_none_or(|h| !h.2) {
                    go = Some(to.clone());
                }
            };
            let list = Rect::new(0.0, 62.0, SIDE, (foot - 64.0).max(0.0));
            ui.paint.dissolved(list, off, most - off, || {
                if let Some(lit) = lit.filter(|_| now.is_some_and(|i| i < held)) {
                    side::chosen(ui, lit, 1.0);
                }
                if drives {
                    side::title(ui, Rect::new(26.0, title_at, SIDE - 52.0, 20.0), "Drives");
                }
                let plate = side::plate(ui, off);
                (0..held).for_each(|i| row(i, &plate));
                // The line where it would be pinned.
                if let Some(i) = self.aimed.as_ref().and_then(|a| a.strip_prefix(super::PIN)?.parse::<usize>().ok()).filter(|_| over.is_some()) {
                    ui.paint.plate(Rect::new(22.0, self.pin_line(i) - 1.5, SIDE - 44.0, 3.0), 1.5, ui.ink.accent);
                }
            });
            if feet > 0 {
                ui.paint.hairline(26.0, SIDE - 26.0, foot - 4.0, ui.ink.line);
            }
            if let Some(lit) = lit.filter(|_| now.is_some_and(|i| i >= held)) {
                side::chosen(ui, lit, 1.0);
            }
            let plate = side::foot(ui);
            (held..spots.len()).for_each(|i| row(i, &plate));
        });
        if side::folded(ui) {
            spots.clear();
        }
        if asks.is_none() && p.menu && p.at.is_some_and(|p| p.x < left && p.y > 64.0) {
            asks = Some((usize::MAX, String::new()));
        }
        // Pulled up or down, it changes places with those it passes.
        let mut drop = false;
        if let (Some((path, from, live)), Some(at)) = (&mut self.side_hand, p.at) {
            *live |= (at.y - from.y).abs() > 6.0;
            if p.released || !p.down {
                drop = true;
            } else if *live
                && let Some(i) = self.places.iter().position(|x| x.1 == *path)
            {
                let to = (((at.y + off - 72.0) / ITEM) as usize).clamp(base, base + n - 1) - base;
                if to != i {
                    let one = self.places.remove(i);
                    self.places.insert(to, one);
                    ui.go_on(true);
                }
            }
        }
        if turned {
            let away = side::folded(&self.ui);
            self.set(|c| c.side_away = away);
        }
        // The scrolled ones only as far as they show.
        self.spots = spots.into_iter().enumerate().filter(|(i, s)| (*i >= held || s.0.bottom() < foot + 8.0) && s.3 != SETTINGS).map(|(_, s)| (s.0, s.3)).collect();
        (self.side_most, self.side_off) = (most, self.side_off.min(most));
        if drop && self.side_hand.take().is_some_and(|h| h.2) {
            let all = self.places.iter().map(|p| p.1.clone()).collect();
            self.set_pins(Some(all));
        } else if let Some(t) = took {
            self.side_hand = Some(t);
        }
        if let Some((i, to)) = asks {
            let pin = i >= base && i < base + n;
            let to = if to == SETTINGS { String::new() } else { to };
            let file = std::path::Path::new(&to).is_file();
            let rows = if to.is_empty() {
                // What it shows at all.
                let all = crate::config::SIDE_ROW.into_iter().filter(|k| *k != 6 || self.conf.recents).map(|k| choice(crate::config::SIDE[k], show[k], Pick::Side(k)));
                List::default().and(all).and([act(Icon::Refresh, "Reset pins", Pick::Usual).on(self.conf.places.is_some())])
            } else {
                let kind = match to.as_str() {
                    HOME => 0,
                    RECENT => 6,
                    BIN => 5,
                    beyond::NET => 3,
                    t if self.drives.iter().any(|d| d.path == t) => 4,
                    t if t.starts_with(r"\\") => 2,
                    _ => 1,
                };
                let away = if pin { act(Icon::Pin, "Unpin from sidebar", Pick::SideOff) } else { act(Icon::Close, if kind == 4 { "Hide drives" } else { "Hide from sidebar" }, Pick::Side(kind)) };
                List::default()
                    .and([act(Icon::Add, "Open in new tab", Pick::SideTab).on(!file), act(Icon::Windowed, "Open in new window", Pick::SideWindow).on(!file)])
                    .and((pin || kind != 0 && kind != 5 && kind != 3).then(|| act(Icon::Link, "Copy as path", Pick::SidePath)))
                    .and((kind == 4 && eject::ejectable(&to)).then(|| act(Icon::Eject, "Eject", Pick::Eject)))
                    .and([away])
            };
            self.aside = to;
            self.menu_of(spot(p.at.unwrap_or_default()), rows);
        } else if let Some(to) = go {
            if to == SETTINGS {
                crate::config::open_settings_at("Files");
            } else if std::path::Path::new(&to).is_file() {
                self.start_all(vec![to]);
            } else {
                self.go(&to);
            }
        }
    }

    fn shut(&mut self) {
        self.menu.close();
        self.extra.leave();
    }

    pub fn left(&mut self) {
        self.shut();
    }

    /// The programs that can open the chosen file, grown out of the row of the menu.
    pub fn open_with(&mut self, gn: u64) {
        let at = self.ui.pointer.at.unwrap_or_else(|| self.ui.board.bounds().center());
        self.extra.begin(&self.ui, gn, at, self.ui.clicked.get(), "Open with", self.ui.board.bounds().h - 12.0);
    }

    /// The long menu's rows are there.
    pub fn more(&mut self, gn: u64, entries: Vec<::menu::model::Entry>) {
        if self.extra.is_open() && self.extra.gn == gn && gn != self.asks {
            return self.extra.set(&self.ui, entries);
        }
        if gn == self.asks {
            if self.extra.is_open() {
                self.extra.set(&self.ui, entries.clone());
            }
            // Kept as long as the menu is there: it may be opened again.
            self.full = Some(entries);
        }
    }

    /// A level below, asked for by the pointer on its row.
    pub fn level(&mut self, gn: u64, serial: usize, entries: Vec<::menu::model::Entry>) {
        self.extra.sub(&self.ui, gn, serial, entries);
    }

    /// Everything Windows and other programs offer, grown out of the last row of the menu.
    fn draw_extra(&mut self) {
        if !self.extra.shown() {
            return;
        }
        let ui = &self.ui;
        let below = self.menu.place().map(|r| (r, ui::panel::corner(r)));
        let asked = self.extra.draw(ui, below, None);
        // On the menu it lies on, beside it: only this one goes.
        let onto = below.is_some_and(|b| ui.over(b.0)) && ui.pointer.at.is_some_and(|p| self.extra.over(p).is_none());
        match asked {
            Some(crate::scene::Asked::Sub(gn, menu, row, serial)) => self.act.push(Do::Level(gn, menu, row, serial)),
            Some(crate::scene::Asked::Command(gn, n)) => {
                self.shut();
                // What we do ourselves, for all that is chosen.
                match self.extra.verb.to_ascii_lowercase().as_str() {
                    "rename" => self.name(),
                    "delete" => self.delete(),
                    "cut" => self.act(Pick::Cut),
                    "copy" => self.act(Pick::Copy),
                    "paste" if self.picked().iter().any(|p| std::path::Path::new(p).is_dir()) => fileops::run(File::Paste(self.picked().remove(0)), Vec::new()),
                    "empty" if self.picked().iter().any(|p| p == BIN) => self.act(Pick::AskEmpty),
                    "meniscus:extract" => zip::run(self.picked(), zip::How::Folder, self.post(), false),
                    // Not in Windows' own explorer.
                    "open" | "explore" if self.picked().iter().any(|p| std::path::Path::new(p).is_dir()) => self.open(),
                    "opennewwindow" | "opennewprocess" => self.act(Pick::Window),
                    "edit" if self.picked().iter().all(|p| crate::notepad::instead(p)) => self.act(Pick::Edit),
                    "opennewtab" => self.act(Pick::Tab),
                    "opencontaining" => self.act(Pick::Reveal),
                    _ => self.act.push(Do::Command(gn, n)),
                }
            }
            _ if onto && (ui.pointer.pressed || ui.pointer.menu) => self.extra.close(),
            _ => {}
        }
        self.ui.go_on(self.extra.shown() && !self.extra.is_open());
    }

    fn draw_menu(&mut self) {
        let ui = &self.ui;
        let turns = self.turns;
        // The long menu lies on it and takes the pointer; a click beside both sends both away.
        self.menu.covered = self.extra.is_open();
        let picked = self.menu.draw(ui, &|p| behind(p, turns));
        let beside = |p: Point| !self.menu.covers(p) && self.extra.over(p).is_none();
        if self.menu.is_open() && self.menu.covered && ui.pointer.pressed && ui.pointer.at.is_none_or(beside) {
            return self.shut();
        }
        let Some(pick) = picked else { return };
        // What only leads on leaves it open.
        if !matches!(pick, Pick::More | Pick::Types(_) | Pick::Items(..)) && (pick != Pick::With || self.archive.is_some()) {
            self.shut();
        }
        self.act(pick);
    }
}

/// The place that was clicked, for a menu to grow out of.
fn spot(at: Point) -> Rect {
    Rect::around(at, 14.0, 14.0)
}

/// What lies behind a row that has more: what can be done with pictures, and the ways to pack and extract.
fn behind(pick: Pick, turns: bool) -> Option<List<'static, Pick>> {
    use super::picture::Action;
    if let Pick::Zips(archives) = pick {
        return Some(List::default().and(zip::offers(archives).iter().map(|(i, name, how)| act(*i, *name, Pick::Zip(*how)))));
    }
    if pick != Pick::Picture {
        return None;
    }
    let turn = [act(Icon::Undo, "Rotate left", Pick::Pic(Action::RotateLeft)), act(Icon::Turn, "Rotate right", Pick::Pic(Action::RotateRight))];
    Some(
        List::default()
            .and(turn.into_iter().filter(|_| turns))
            .and([act(Icon::Refresh, "Convert to PNG", Pick::Pic(Action::ToPng)), act(Icon::Refresh, "Convert to JPG", Pick::Pic(Action::ToJpg))])
            .and([
                act(Icon::Crop, "Half the size", Pick::Pic(Action::Half)),
                act(Icon::Crop, "1920 wide", Pick::Pic(Action::Width(1920))),
                act(Icon::Crop, "1080 wide", Pick::Pic(Action::Width(1080))),
            ]),
    )
}

/// Target tab index for `Ctrl+1..9` (`Ctrl+9` always selects the last tab).
fn tab_shortcut(vk: u16, len: usize) -> Option<usize> {
    if len == 0 || !(b'1' as u16..=b'9' as u16).contains(&vk) {
        return None;
    }
    let n = (vk - b'1' as u16) as usize;
    if n == 8 { Some(len - 1) } else { (n < len).then_some(n) }
}

fn inside(r: Rect, p: Point) -> bool {
    p.x >= r.x && p.x < r.right() && p.y >= r.y && p.y < r.bottom()
}

/// Whether a row can open as its own tab (middle-click / Ctrl+Enter).
fn opens_in_tab(in_bin: bool, dir: bool, ext: &str, enter_archives: bool) -> bool {
    !in_bin && (dir || enter_archives && zip::known(ext))
}

/// Formats counts with thousands separators so 100,000 reads cleanly.
fn grouped(n: usize) -> String {
    let s = n.to_string();
    let mut out = String::with_capacity(s.len() + s.len() / 3);
    for (i, ch) in s.chars().enumerate() {
        if i > 0 && (s.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(ch);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The folder above can be clicked whatever it and the open one are called, and a name is whole where there is room.
    #[test]
    fn the_folder_above_stays_in_the_path() {
        let home = 40.0;
        // An archive in a folder, both with long names, beside a wide button.
        let (from, w) = crumbs_in(&[home, 20.0, 35.0, 70.0, 205.0, 245.0], 370.0);
        assert!(from == 4 && w[4] >= 84.0 && w[5] >= 245.0, "{from} {w:?}");
        assert!(w[4] + BETWEEN + w[5] <= 352.0);
        // A short one above is whole.
        let (from, w) = crumbs_in(&[home, 72.0, 260.0], 370.0);
        assert!(from == 1 && w[1] == 94.0 && w[2] == 242.0, "{from} {w:?}");
        // With room nothing is cut, however long, and all of it is there.
        let (from, w) = crumbs_in(&[home, 20.0, 400.0], 900.0);
        assert!(from == 0 && w[2] == 422.0, "{from} {w:?}");
        // At its narrowest the open one alone, and no more than the bar.
        for wide in [60.0, 120.0, 164.0, 165.0, 190.0, 300.0, 500.0] {
            let (from, w) = crumbs_in(&[home, 90.0, 300.0, 300.0], wide);
            assert!(w[from..].iter().sum::<f32>() + BETWEEN * (w.len() - 1 - from) as f32 <= wide - 17.9, "{wide}: {from} {w:?}");
            assert!((from < 3) == (wide > 164.0) && w[from..].iter().all(|w| *w > 40.0 - 1.0), "{wide}: {from} {w:?}");
        }
        assert_eq!(crumbs_in(&[home], 400.0), (0, vec![62.0]));
    }

    fn spread(mut all: Vec<f64>) -> String {
        all.sort_by(f64::total_cmp);
        format!("middle {:5.2}  95 % {:5.2}  worst {:5.2} ms", all[all.len() / 2], all[all.len() * 95 / 100], all[all.len() - 1])
    }

    /// Ten thousand files: opened, scrolled, sorted, narrowed.
    #[test]
    #[ignore = "a measurement"]
    fn ten_thousand() {
        use std::time::Instant;
        let ms = |t: Instant| t.elapsed().as_secs_f64() * 1000.0;
        let dir = std::env::temp_dir().join(format!("meniscus-pace-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        for n in 0..10_000 {
            std::fs::write(dir.join(format!("{} {n}.{}", ["Report", "holiday", "Invoice", "notes"][n % 4], ["txt", "pdf", "zip", "docx", "json"][n % 5])), "x").unwrap();
        }
        let path = dir.to_string_lossy().into_owned();
        for _ in 0..3 {
            let t = Instant::now();
            let mut rows = folder::list(&path, false).unwrap();
            let read = ms(t);
            for by in 0..4 {
                let t = Instant::now();
                folder::sort(&mut rows, by, false, true);
                print!("sort {by}: {:.1}  ", ms(t));
            }
            println!("read {read:.1} ms, {} rows", rows.len());
        }
        let dev = Device::new().unwrap();
        for (list, name) in [(true, "list"), (false, "tiles")] {
            let t = Instant::now();
            let mut f = Files::new(&dev, (1400, 900), 1.0, true, 0, &path, None, folder::ahead(&path)).unwrap();
            f.show_as(views::View { list, by: 0, down: false });
            while !f.filled() {
                f.ready();
                f.frame(1.0 / 165.0).unwrap();
            }
            println!("{name}: first full frame after {:.1} ms", ms(t));
            let go = |f: &mut Files, what: &str, act: &mut dyn FnMut(&mut Files, usize)| {
                let mut all = Vec::new();
                for n in 0..300 {
                    let t = Instant::now();
                    act(f, n);
                    f.ready();
                    f.frame(1.0 / 165.0).unwrap();
                    all.push(ms(t));
                    std::thread::sleep(std::time::Duration::from_millis(3));
                }
                println!("  {name} {what:16} {}", spread(all));
            };
            go(&mut f, "at rest", &mut |_, _| {});
            go(&mut f, "scrolled", &mut |f, n| if n % 6 == 0 { f.wheel(-1.0) });
            go(&mut f, "scrolled fast", &mut |f, _| f.wheel(-6.0));
            go(&mut f, "pointer moves", &mut |f, n| f.ui.pointer.at = Some(point(400.0 + n as f32, 200.0 + n as f32)));
            go(&mut f, "typed", &mut |f, n| if n % 60 == 0 { f.typed(['r', 'e', 'p', 'o', 'r'][n / 60]) });
        }
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn above_a_drive_is_home() {
        assert_eq!(parent(r"C:\Windows").as_deref(), Some(r"C:\"));
        assert_eq!(parent(r"C:\").as_deref(), Some(HOME));
        assert_eq!(parent(HOME), None);
        assert_eq!(parent(r"\\pc\share\a").as_deref(), Some(r"\\pc\share"));
        assert_eq!(parent(r"\\pc\share").as_deref(), Some(r"\\pc"));
        assert_eq!(parent(r"\\pc").as_deref(), Some("net:"));
        assert_eq!(parent(r"\\wsl.localhost\Ubuntu").as_deref(), Some(HOME));
        assert_eq!(steps(r"\\pc\share").iter().map(|s| s.1.as_str()).collect::<Vec<_>>(), ["Home", "Network", "pc", "share"]);
        assert_eq!((title(r"C:\"), title(r"C:\Users")), ("C:".into(), "Users".into()));
    }

    #[test]
    fn tab_shortcuts_pick_right_tab() {
        assert_eq!(tab_shortcut(b'1' as u16, 4), Some(0));
        assert_eq!(tab_shortcut(b'3' as u16, 4), Some(2));
        assert_eq!(tab_shortcut(b'5' as u16, 4), None);
        assert_eq!(tab_shortcut(b'9' as u16, 4), Some(3));
        assert_eq!(tab_shortcut(b'9' as u16, 12), Some(11));
        assert_eq!(tab_shortcut(b'1' as u16, 0), None);
    }

    #[test]
    fn opens_in_tab_rules() {
        assert!(opens_in_tab(false, true, "", false));
        assert!(opens_in_tab(false, true, "drive", true));
        assert!(opens_in_tab(false, false, "zip", true));
        assert!(!opens_in_tab(false, false, "zip", false));
        assert!(!opens_in_tab(false, false, "txt", true));
        assert!(!opens_in_tab(true, true, "", true));
        assert!(!opens_in_tab(true, false, "zip", true));
    }

    #[test]
    fn grouped_counts_use_commas() {
        assert_eq!(grouped(0), "0");
        assert_eq!(grouped(42), "42");
        assert_eq!(grouped(999), "999");
        assert_eq!(grouped(1000), "1,000");
        assert_eq!(grouped(100_000), "100,000");
        assert_eq!(grouped(1_234_567), "1,234,567");
    }
}

#[cfg(test)]
mod gap {
    use super::*;

    /// Between the toolbar and the names of the columns nothing of the list shows, however far it is scrolled.
    #[test]
    fn no_row_shows_above_the_names_of_the_columns() {
        const SIZE: (u32, u32) = (900, 600);
        let dir = std::env::temp_dir().join(format!("meniscus-gap-{}", std::process::id()));
        let (full, bare) = (dir.join("same"), dir.join("bare").join("same"));
        std::fs::create_dir_all(&full).unwrap();
        std::fs::create_dir_all(&bare).unwrap();
        for i in 0..80 {
            std::fs::write(full.join(format!("MMMMMMMM {i:02}.txt")), "x").unwrap();
        }
        let dev = Device::new().unwrap();
        // A busy computer may take its time to read the folder.
        let of = |at: &std::path::Path, files: usize| {
            let mut f = crate::files::film_of(&dev, SIZE, true, &at.to_string_lossy()).unwrap();
            f.ui.still = true;
            for n in 0..2000 {
                f.ready();
                if n >= 40 && f.shown.len() == files {
                    break;
                }
                f.frame(0.016).unwrap();
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
            f
        };
        // The strip between the two, over the whole width of the list but for the path, whose shadow lies in it.
        let strip = |f: &mut Files| {
            let px = f.ui.board.read().unwrap();
            (103..112usize).flat_map(|y| px[(y * SIZE.0 as usize + SIDE as usize + 4) * 4..][..640 * 4].to_vec()).collect::<Vec<u8>>()
        };
        let (mut list, mut none) = (of(&full, 80), of(&bare, 0));
        let want = strip(&mut none);
        let mut worst = 0;
        for down in (25..105).step_by(8) {
            list.tabs[list.now].scroll = down as f32;
            for _ in 0..3 {
                list.frame(0.016).unwrap();
            }
            assert!((list.off() - down as f32).abs() < 1.0, "{} {down}", list.off());
            worst = worst.max(strip(&mut list).iter().zip(&want).map(|(a, b)| a.abs_diff(*b)).max().unwrap());
        }
        let _ = std::fs::remove_dir_all(&dir);
        assert!(worst <= 4, "{worst}");
    }
}

//! The launcher: a home of pinned apps, every app on the pages after it, and one field that searches
//! at once and answers what can be answered. An app can be picked up: to another place at home, or out onto the desktop.

use crate::uninstall::Removal;
use crate::config::{Config, PinFolder, folder_id, folder_key};
use crate::actions::Action;
use crate::field::{Field, held};
use crate::fileops::File;
use crate::files::zip;
use crate::find::{Act, Find, Row, Top};
use crate::icons::key;
use crate::learned;
use crate::scene::{Entry, tidy};
use render::glass::board::Pane;
use start::power::Power;
use start::search::fold;
use start::units::Answer;
use ui::alert::Alert;
use ui::ink::{WHITE, faded, mixed, white};
use ui::popup::Popup;
use ui::list::{List, act};
use ui::{Icon, Point, Rect, Side, Ui, Weight, id, point};
use windows::Win32::UI::Input::KeyboardAndMouse::*;

const PAD: f32 = 24.0;
const FIELD: f32 = 52.0;
/// How far what was found goes aside for another kind of things.
const SLIDES: f32 = 56.0;
/// All of its height that is not the apps' room.
const AROUND: f32 = 2.0 * PAD + FIELD + 16.0 + 16.0 + 46.0;
/// The least room, so that an answer and what was found fit under each other.
const LEAST: f32 = 390.0;
/// A line for a file, a setting or an action.
const ROW: f32 = 46.0;
/// The card of an answer.
const CARD: f32 = 116.0;
/// The heading over pinned apps and over those opened last.
const HEAD: f32 = 26.0;
const MENU: f32 = 226.0;

/// Where the middle of the page dots goes: in the middle of the foot, and where the name or the buttons
/// come too near that, midway between those two, never pushed against one.
fn dots_middle(centre: f32, (left, right): (f32, f32), wide: f32) -> f32 {
    let clear = wide / 2.0 + 14.0;
    if centre - clear >= left && centre + clear <= right { centre } else { (left + right) / 2.0 }
}

/// The measures of the launcher, as it is set and as the screen allows.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Geo {
    pub cols: usize,
    tile_w: f32,
    /// A tile of all apps, and one of the home.
    tile_h: f32,
    home_h: f32,
    icon: f32,
    names: bool,
    /// Rows of pinned apps, rows of a page of all apps, and whether there is room for the recent ones.
    pins: usize,
    rows: usize,
    recent: bool,
    area: f32,
}

impl Geo {
    pub fn of(c: &Config, (wide, high): (f32, f32)) -> Self {
        let extent = if c.compact { 0 } else { c.extent.min(2) };
        let tile_w = [100.0, 113.34, 128.0][extent];
        let icon = [44.0, 58.0, 70.0][if c.compact { 0 } else { c.app_icons.min(2) }];
        // With names there is room for a second line of one, which the widest tiles have already.
        let under = if !c.app_names { 18.0 } else if c.extent < 2 { 48.0 } else { 40.0 };
        let home_h = icon + under + [2.0, 0.0, 10.0][extent];
        let tile_h = home_h + 13.0;
        let whole = |pins: usize| 2.0 * HEAD + home_h * (pins + 1) as f32;
        let room = high - AROUND;
        let mut pins = if c.compact { 2 } else { c.pin_rows.clamp(2, 4) };
        while pins > 1 && whole(pins) > room + 0.5 {
            pins -= 1;
        }
        let area = whole(pins).max(LEAST).min(room.max(tile_h));
        let mut cols = c.columns.clamp(5, 7);
        while cols > 3 && 2.0 * PAD + tile_w * cols as f32 > wide {
            cols -= 1;
        }
        let rows = ((area / tile_h) as usize).max(1);
        Self { cols, tile_w, tile_h, home_h, icon, names: c.app_names, pins, rows, recent: c.last && whole(pins) <= area, area }
    }

    pub fn size(&self) -> (f32, f32) {
        (2.0 * PAD + self.tile_w * self.cols as f32, AROUND + self.area)
    }
}

/// What can be chosen of what was found, in the order it is shown.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Item {
    Answer,
    /// The so many-th app found.
    App(usize),
    Row(usize),
}

/// How what was found lies.
#[derive(Clone, Copy, Default)]
struct Plan {
    answer: bool,
    /// Rows above the apps, apps shown, rows below them.
    above: usize,
    apps: usize,
    below: usize,
    /// The apps have one line, as other things are shown too.
    line: bool,
}

impl Plan {
    fn of(found: &[usize], apps: &[Entry], find: &Find, query: &str, g: Geo) -> Self {
        let answer = find.answer.is_some();
        let q = fold(query.trim());
        let above = usize::from(!find.rows.is_empty() && match find.top {
            Top::Learned => true,
            Top::Meant => !found.iter().any(|&i| fold(&apps[i].name).starts_with(&q)),
            Top::No => false,
        });
        let line = answer || !find.rows.is_empty();
        let shown = if line { found.len().min(g.cols) } else { found.len() };
        let used = if answer { CARD + 10.0 } else { 0.0 } + ROW * above as f32 + if shown > 0 { g.tile_h + 6.0 } else { 0.0 };
        let below = (find.rows.len() - above).min(((g.area - used + 2.0) / ROW).max(0.0) as usize);
        Self { answer, above, apps: shown, below, line }
    }

    /// Where the apps begin among what can be chosen, and how much that is.
    fn first_app(&self) -> usize {
        usize::from(self.answer) + self.above
    }

    fn len(&self) -> usize {
        self.first_app() + self.apps + self.below
    }

    fn item(&self, n: usize) -> Option<Item> {
        let (answer, apps) = (usize::from(self.answer), self.first_app());
        if n >= self.len() {
            None
        } else if n < answer {
            Some(Item::Answer)
        } else if n < apps {
            Some(Item::Row(n - answer))
        } else if n < apps + self.apps {
            Some(Item::App(n - apps))
        } else {
            Some(Item::Row(self.above + n - apps - self.apps))
        }
    }

    /// Where an arrow leads from `n`.
    fn step(&self, n: usize, (dx, dy): (isize, isize), cols: usize) -> usize {
        let (from, last) = (self.first_app(), self.len().saturating_sub(1));
        if !self.line {
            return n.saturating_add_signed(dx + dy * cols as isize).min(last);
        }
        if (from..from + self.apps).contains(&n) {
            return match dy {
                0 => n.saturating_add_signed(dx).clamp(from, from + self.apps - 1),
                1.. => (from + self.apps).min(last),
                _ => from.saturating_sub(1).min(n),
            };
        }
        let next = n.saturating_add_signed(if dy != 0 { dy } else { dx }).min(last);
        // Into the line of apps at its beginning, from either side.
        if (from..from + self.apps).contains(&next) { from } else { next }
    }
}

/// An app in the hand.
#[derive(Clone, Copy)]
struct Hand {
    app: usize,
    from: Point,
    moved: bool,
    /// Seconds at the edge: the page turns.
    edge: f32,
    /// Folder id it is being dragged out of, if any.
    from_folder: bool,
}

/// Pure folder operations for the launcher home.
pub fn next_folder_id(folders: &[PinFolder]) -> String {
    let mut n = 1usize;
    loop {
        let id = format!("f{n}");
        if !folders.iter().any(|f| f.id == id) {
            return id;
        }
        n += 1;
    }
}

/// Dissolves any folder with 0 or 1 apps left, promoting the lone remaining app back to `pins`.
pub fn dissolve_single(pins: &mut Vec<String>, folders: &mut Vec<PinFolder>) {
    let doomed: Vec<(String, Option<String>)> = folders
        .iter()
        .filter(|f| f.apps.len() <= 1)
        .map(|f| (f.id.clone(), f.apps.first().cloned()))
        .collect();
    for (id, survivor) in doomed {
        let fk = folder_key(&id);
        if let Some(pos) = pins.iter().position(|p| p == &fk) {
            match survivor {
                Some(app) => pins[pos] = app,
                None => {
                    pins.remove(pos);
                }
            }
        } else if let Some(app) = survivor
            && !pins.contains(&app)
        {
            pins.push(app);
        }
        folders.retain(|f| f.id != id);
    }
}

/// Drops `from_key` onto `onto_pin` (either creating a folder from two apps or adding to an existing folder).
pub fn drop_onto_pin(pins: &[String], folders: &[PinFolder], from_key: &str, onto_pin: &str) -> (Vec<String>, Vec<PinFolder>) {
    let mut pins = pins.to_vec();
    let mut folders = folders.to_vec();
    if from_key == onto_pin {
        return (pins, folders);
    }
    for f in &mut folders {
        f.apps.retain(|a| a != from_key);
    }
    if let Some(fid) = folder_id(onto_pin) {
        if let Some(f) = folders.iter_mut().find(|f| f.id == fid)
            && !f.apps.iter().any(|a| a == from_key)
        {
            f.apps.push(from_key.to_string());
        }
        pins.retain(|p| p != from_key);
    } else if folder_id(from_key).is_none() {
        let id = next_folder_id(&folders);
        let fk = folder_key(&id);
        if let Some(pos) = pins.iter().position(|p| p == onto_pin) {
            pins[pos] = fk;
        }
        pins.retain(|p| p != from_key);
        folders.push(PinFolder { id, name: "Folder".into(), apps: vec![onto_pin.to_string(), from_key.to_string()] });
    }
    dissolve_single(&mut pins, &mut folders);
    (pins, folders)
}

/// Removes `app_key` from `fid`, placing it back in `pins`, and dissolves the folder if 1 or 0 remain.
pub fn remove_from_folder(pins: &[String], folders: &[PinFolder], fid: &str, app_key: &str, insert_at: Option<usize>) -> (Vec<String>, Vec<PinFolder>) {
    let mut pins = pins.to_vec();
    let mut folders = folders.to_vec();
    let mut removed = false;
    if let Some(f) = folders.iter_mut().find(|f| f.id == fid) {
        let before = f.apps.len();
        f.apps.retain(|a| a != app_key);
        removed = f.apps.len() < before;
    }
    if removed && !pins.iter().any(|p| p == app_key) {
        let at = insert_at.unwrap_or(pins.len()).min(pins.len());
        pins.insert(at, app_key.to_string());
    }
    dissolve_single(&mut pins, &mut folders);
    (pins, folders)
}

pub fn rename_folder(folders: &[PinFolder], fid: &str, name: &str) -> Vec<PinFolder> {
    let mut out = folders.to_vec();
    let trimmed = name.trim();
    if !trimmed.is_empty()
        && let Some(f) = out.iter_mut().find(|f| f.id == fid)
    {
        f.name = trimmed.to_string();
    }
    out
}

/// True when `p` falls in the inner center of a pin tile (merge into folder vs reorder gap).
pub fn over_center(tile: Rect, p: Point) -> bool {
    let inner = tile.grown(-tile.w.min(tile.h) * 0.22);
    p.x >= inner.x && p.x < inner.right() && p.y >= inner.y && p.y < inner.bottom()
}

#[derive(Default)]
pub struct Launcher {
    /// The picture of the user's account.
    pub face: Option<(String, windows::Win32::Graphics::Direct2D::ID2D1Bitmap1)>,
    field: Field,
    /// What it says.
    pub query: String,
    pub page: usize,
    /// The power button that waits for a yes.
    asks: Option<usize>,
    /// The found program that waits for a second Enter before it is ended.
    ending: Option<usize>,
    /// The one that asked last: its drop is still on the way back.
    asked: usize,
    hand: Option<Hand>,
    pub drag_file: Option<(String, Point)>,
    menu: Popup<Pick>,
    /// Where the launcher itself is.
    place: Option<Rect>,
    /// What a menu was just asked for, and where.
    wants: Option<(About, Point)>,
    /// What the menu is about.
    about: Option<About>,
    /// Captured at right-click time so new search results cannot change the target.
    dock_key: String,
    /// The press that closed the menu does nothing else.
    hush: bool,
    /// Which of the things found Enter takes.
    pick: usize,
    /// The measures it was last drawn with.
    geo: Option<Geo>,
    /// The page it opens on is set.
    placed: bool,
    /// Last all-apps page whose neighbours still have textures.
    resident_page: usize,
    was_searching: Option<bool>,
    /// The kind of things that was picked, until what stands there has gone out for it.
    scope: Option<usize>,
    /// How long what comes in still waits for the files, in seconds.
    scope_waits: f32,
    /// The result that was copied, and whether the button has yet to show it.
    copied: (String, bool),
    /// The bin's question: asked for, and shown.
    emptying: bool,
    bin: Option<Alert<bool>>,
    /// The app that is uninstalled after a yes, and the one its menu offers that for.
    removing: Option<Removal>,
    offered: Option<Removal>,
    /// The open pinned folder (id, source tile rect) and inline name editor.
    folder_open: Option<(String, Rect)>,
    /// The folder goes back into its tile.
    folder_shut: bool,
    folder_naming: Option<Field>,
    folder_scroll: f32,
    /// Last rendered home folder tile rects for morph origin.
    folder_rects: Vec<(String, Rect)>,
    /// Pin index currently highlighted as a folder drop target.
    folder_hover: Option<usize>,
}

/// What a menu can be about.
#[derive(Clone)]
enum About {
    App(usize),
    /// Something found beside the apps, by itself: the list can be another one by the time something is picked.
    Row(Act),
}

/// What its menu does with it.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Pick {
    Open,
    Pin,
    Dock(bool),
    Place,
    More,
    Uninstall,
    With,
    Reveal,
    Admin,
    Copy,
    /// Its path, its link or its command, as text.
    Words,
    /// Opens the ways to pack, or to extract.
    Zips(bool),
    Zip(zip::How),
}

/// What was picked.
pub enum Go {
    App(usize),
    Dock(String, bool),
    Scope(usize),
    /// One of the rows found beside the apps.
    Row(usize),
    /// An answer, for the clipboard.
    Copy(String),
    EmptyBin,
    /// Asked and answered with yes.
    Uninstall(crate::uninstall::Removal),
    More(usize),
    /// The same for a file.
    MoreOf(String),
    /// The programs that can open it.
    With(String),
    /// In the folder it lies in.
    Reveal(String),
    Files(File, String),
    Zip(zip::How, String),
    Settings,
    /// The user's account.
    Me,
    Power(Power),
    /// The home's apps, anew.
    Pins(Vec<String>),
    /// The home's apps and folders, anew.
    PinsAndFolders(Vec<String>, Vec<PinFolder>),
    /// Onto the desktop: there, or wherever there is room.
    Place(usize, Option<Point>),
    Unplace(usize),
}

impl Go {
    /// Whether the launcher is done with it.
    pub fn closes(&self) -> bool {
        !matches!(self, Self::Scope(_) | Self::Dock(..) | Self::Pins(_) | Self::PinsAndFolders(_, _) | Self::Unplace(_) | Self::More(_) | Self::MoreOf(_) | Self::With(_) | Self::Copy(_))
    }
}

impl Launcher {
    fn searching(&self) -> bool {
        !self.query.trim().is_empty()
    }

    /// The apps in the order they are shown: all of them, those opened most first where that is wanted, or
    /// those that match what is typed.
    fn found(&self, apps: &[Entry], find: &Find, c: &Config) -> Vec<usize> {
        if !self.searching() {
            let mut all: Vec<usize> = (0..apps.len()).collect();
            if c.most_used {
                let picks = learned::picks("", c.learn);
                all.sort_by_cached_key(|&i| std::cmp::Reverse((picks.uses(&format!("a:{}", key(&apps[i].start))) * 100.0) as u32));
            }
            return all;
        }
        find.matched.iter().copied().filter(|&i| i < apps.len()).collect()
    }

    /// Whether the arrows have left the first thing found.
    pub fn chosen_apart(&self) -> bool {
        self.pick > 0
    }

    fn pages(&self, found: usize, g: Geo) -> usize {
        found.div_ceil(g.cols * g.rows).max(1) + usize::from(!self.searching())
    }

    fn measures(&self, c: &Config) -> Geo {
        self.geo.unwrap_or_else(|| Geo::of(c, (f32::MAX, f32::MAX)))
    }

    /// What Enter takes of what was typed.
    pub fn chosen(&mut self, apps: &[Entry], find: &Find, c: &Config) -> Option<Go> {
        if let (Some((fid, _)), Some(field)) = (self.folder_open.clone(), self.folder_naming.take()) {
            let updated = rename_folder(&c.pin_folders, &fid, &field.words());
            return Some(Go::PinsAndFolders(c.pins.clone().unwrap_or_default(), updated));
        }
        if self.emptying || self.removing.is_some() {
            return self.bin.as_mut().and_then(Alert::enter).filter(|yes| *yes).map(|_| self.sure());
        }
        if !self.searching() {
            return None;
        }
        let found = self.found(apps, find, c);
        let plan = Plan::of(&found, apps, find, &self.query, self.measures(c));
        match plan.item(self.pick)? {
            Item::Answer => Some(self.copy(find.answer.as_ref()?)),
            Item::App(n) => found.get(n).map(|&i| self.opens(apps, i, c)),
            // The web is not searched by a bare Enter where that is not wanted.
            Item::Row(n) if !c.web_enter && plan.len() == 1 && matches!(&find.rows[n].act, Act::Page(l) if l.starts_with("http")) => None,
            Item::Row(n) => self.take(n, &find.rows, c),
        }
    }

    fn copy(&mut self, a: &Answer) -> Go {
        self.copied = (a.right.clone(), true);
        Go::Copy(a.right.clone())
    }

    fn opens(&self, apps: &[Entry], i: usize, c: &Config) -> Go {
        if c.learn {
            learned::note(&self.query, &format!("a:{}", key(&apps[i].start)));
        }
        Go::App(i)
    }

    /// A row was picked. What ends the session or empties the bin asks first, right here.
    fn take(&mut self, n: usize, rows: &[Row], c: &Config) -> Option<Go> {
        let act = &rows.get(n)?.act;
        if c.learn && let Some(k) = act.key() {
            learned::note(&self.query, &k);
        }
        match act {
            Act::Do(a @ (Action::Restart | Action::Off)) => {
                let i = if *a == Action::Restart { 2 } else { 3 };
                (self.asks, self.asked) = (Some(i), i);
                None
            }
            Act::End(_) if self.ending != Some(n) => {
                self.ending = Some(n);
                None
            }
            Act::Do(Action::EmptyBin) => {
                self.emptying = true;
                None
            }
            _ => Some(Go::Row(n)),
        }
    }

    /// An arrow key: from one thing found to the next, or from page to page.
    pub fn arrow(&mut self, by: (isize, isize), apps: &[Entry], find: &Find, c: &Config) {
        if !self.searching() {
            return if by.0 != 0 { self.turn(by.0, apps, find, c) };
        }
        let g = self.measures(c);
        let plan = Plan::of(&self.found(apps, find, c), apps, find, &self.query, g);
        self.ending = None;
        self.pick = plan.step(self.pick, by, g.cols);
        if !plan.line {
            self.page = self.pick / (g.cols * g.rows);
        }
    }

    pub fn typed(&mut self, c: char) {
        if let Some(f) = self.folder_naming.as_mut() {
            f.typed(c);
            return;
        }
        self.field.typed(c);
        self.asked();
    }

    pub fn menu_open(&self) -> bool {
        self.menu.is_open() || self.emptying || self.removing.is_some() || self.folder_naming.is_some()
    }

    pub fn set_search(&mut self, query: &str) {
        self.field.say(query);
        self.asked();
    }

    fn asked(&mut self) {
        let words = self.field.words();
        if words != self.query {
            (self.query, self.page, self.pick) = (words, 0, 0);
            self.menu.close();
            self.close_folder();
            (self.placed, self.emptying, self.removing, self.bin, self.ending) = (false, false, None, None, None);
        }
    }

    /// A key that is no letter: whether the search box took it. The arrows lead from one thing
    /// found to the next, unless something in the box is chosen or its caret was moved.
    pub fn key(&mut self, k: VIRTUAL_KEY) -> bool {
        let (ctrl, shift) = (crate::field::ctrl(), held(VK_SHIFT));
        if self.folder_naming.is_some() {
            if k == VK_ESCAPE {
                self.folder_naming = None;
                return true;
            }
            if k == VK_RETURN {
                return false;
            }
            if let Some(f) = self.folder_naming.as_mut() {
                return f.key(k, ctrl, shift);
            }
        }
        if k == VK_ESCAPE && self.folder_open.is_some() && !self.folder_shut && !self.menu.is_open() {
            self.close_folder();
            return true;
        }
        let arrow = matches!(k, VK_LEFT | VK_RIGHT);
        if self.query.is_empty() && k != VK_INSERT || arrow && !ctrl && !shift && !self.field.busy() && !(k == VK_LEFT && self.pick == 0) {
            return false;
        }
        let took = self.field.key(k, ctrl, shift);
        self.asked();
        took
    }

    pub fn turn(&mut self, by: isize, apps: &[Entry], find: &Find, c: &Config) {
        if self.folder_open.is_some() && !self.folder_shut {
            self.menu.close();
            self.folder_scroll = (self.folder_scroll + by as f32 * 56.0).max(0.0);
            return;
        }
        let count = if self.searching() { self.found(apps, find, c).len() } else { apps.len() };
        let last = self.pages(count, self.measures(c)) - 1;
        self.page = self.page.saturating_add_signed(by).min(last);
        self.menu.close();
    }

    /// The menu of an app, while it is open.
    pub fn asks(&self) -> Option<Rect> {
        self.menu.place()
    }

    /// Where it was last drawn, for the pictures.
    pub fn place(&self) -> Option<Rect> {
        self.place
    }

    /// How the menu of an app moves: before the frame begins. `there`: the launcher is open; a menu
    /// does not outlive it.
    pub fn step(&mut self, ui: &mut Ui, there: bool) {
        if !there {
            self.menu.drop();
        }
        self.menu.step(ui, &behind);
    }

    /// The app in the hand, for the scene to draw over everything.
    pub fn carried(&self) -> Option<usize> {
        self.hand.filter(|h| h.moved).map(|h| h.app)
    }

    pub fn draw(&mut self, ui: &Ui, r: Rect, apps: &[Entry], find: &Find, user: &str, c: &Config, dock: &[Entry]) -> Option<Go> {
        let room = ui.board.bounds();
        // The panel was made to these measures: its height says how many rows there are.
        let mut g = Geo::of(c, (room.w - 24.0, r.h));
        let filters = if self.searching() { 38.0 } else { 0.0 };
        g.area -= filters;
        g.rows = ((g.area / g.tile_h) as usize).max(1);
        (self.geo, self.place) = (Some(g), Some(r));
        if !self.searching() && !std::mem::replace(&mut self.placed, true) {
            self.page = usize::from(c.start_all);
        }
        let calm = !ui.flat.get();
        // Under its menu or a question nothing feels the pointer.
        let cover = ui.covered.get();
        self.menu.covered = cover.is_some();
        if let Some(m) = self.menu.place().filter(|_| calm && cover.is_none()) {
            ui.covered.set(Some(m));
            if ui.pointer.pressed && ui.over(r) && ui.pointer.at.is_some_and(|p| !self.menu.covers(p)) {
                self.hush = true;
            }
        }
        if (self.emptying || self.removing.is_some()) && calm {
            ui.covered.set(Some(r));
        }
        if self.folder_open.is_some() && !self.folder_shut && calm {
            ui.covered.set(Some(r));
        }

        self.search(ui, Rect::new(r.x + PAD, r.y + PAD, r.w - 2.0 * PAD, FIELD));
        let searching = self.searching();
        if !ui.pointer.down && !ui.pointer.released { self.drag_file = None; }
        let mut scope = None;
        if searching {
            let tabs = ["All", "Apps", "Files", "Folders", "Settings", "Web"];
            let shown = |i: usize| match i { 2 | 3 => c.find_files, 4 => c.find_pages, 5 => c.web != 0, _ => true };
            let there: Vec<usize> = (0..tabs.len()).filter(|i| shown(*i)).collect();
            let names: Vec<&str> = there.iter().map(|i| tabs[*i]).collect();
            let at = |scope: usize| there.iter().position(|i| *i == scope).unwrap_or(0);
            let next = self.scope.unwrap_or(find.scope);
            let picked = ui::controls::segmented(ui, id("search-scope"), Rect::new(r.x + PAD, r.y + PAD + FIELD + 6.0, r.w - 2.0 * PAD, 32.0), &names, at(next));
            if let Some(i) = picked.filter(|_| calm) {
                self.scope = Some(there[i]).filter(|n| *n != find.scope);
            }
        } else {
            self.scope = None;
        }
        // What was found goes out to one side, and what the other has comes in from there.
        let slide = id("launcher-scope");
        let aim = self.scope.map_or(0.0, |n| if n > find.scope { -1.0 } else { 1.0 });
        // Files are looked for beside this: a moment is waited for them, so that they come in with the rest.
        self.scope_waits = (self.scope_waits - ui.dt()).max(0.0);
        let held = ui.spring_now(slide, 0);
        let waits = self.scope.is_none() && find.pending && self.scope_waits > 0.0;
        let mut aside = ui.spring(slide, 0, if waits { held } else { aim }, if aim == 0.0 { 0.34 } else { 0.13 }, 1.0);
        ui.go_on(waits);
        if let Some(n) = self.scope.filter(|_| (aside - aim).abs() < 0.12) {
            (self.page, self.pick, self.ending, self.hand, self.scope) = (0, 0, None, None, None);
            scope = Some(Go::Scope(n));
            self.scope_waits = 0.15;
            aside = aim;
            ui.put(slide, 0, -aim);
            ui.go_on(true);
        }
        let aside = if searching { aside.clamp(-1.0, 1.0) } else { 0.0 };
        // Alphabetical order is already the order of the catalog.
        let ordered = searching || c.most_used;
        let mut found = if ordered { self.found(apps, find, c) } else { Vec::new() };
        let plan = if searching { Plan::of(&found, apps, find, &self.query, g) } else { Plan::default() };
        if plan.line {
            found.truncate(plan.apps);
        }
        let count = if ordered { found.len() } else { apps.len() };
        let rows = if searching { &find.rows[..] } else { &[] };
        let pages = self.pages(count, g);
        self.pick = self.pick.min(plan.len().max(count).saturating_sub(1));
        self.page = self.page.min(pages - 1);
        let area = Rect::new(r.x + PAD + aside * SLIDES, r.y + PAD + FIELD + 16.0 + filters, r.w - 2.0 * PAD, g.area);
        let turned = ui.spring(id("launcher-page"), 0, self.page as f32, 0.42, 0.86);
        let home = usize::from(!searching);
        let picked = if searching { plan.item(self.pick) } else { None };
        let per = g.cols * g.rows;
        let index = |n: usize| if ordered { found[n] } else { n };
        let page = turned.round() as usize;
        if !searching && page != self.resident_page {
            self.resident_page = page;
            // Keep both neighbours for quick reversals. File-backed icons can be read again.
            if page >= 2 {
                let first = ((page - 2) * per).min(count);
                let end = ((page + 1) * per).min(count);
                for n in (0..first).chain(end..count) {
                    apps[index(n)].icon.off();
                }
            }
        }
        let mut go = None;
        let clip = Rect::new(r.x + 1.0, area.y, r.w - 2.0, area.h);
        // Home and what is found come in where the other stood.
        if self.was_searching.replace(searching).is_some_and(|was| was != searching) {
            ui.put(id("launcher-mode"), 0, 0.0);
        }
        let come = ui.spring(id("launcher-mode"), 0, 1.0, 0.22, 1.0).clamp(0.0, 1.0) * (1.0 - aside.abs());
        let body = || {
            if home == 1 && turned < 0.999 {
                go = self.home(ui, area.shifted(-turned * r.w, 0.0), apps, c, turned < 0.02);
            }
            let mut top = area.y;
            if let Some(a) = find.answer.as_ref().filter(|_| plan.answer) {
                if self.answer(ui, Rect::new(area.x, top, area.w, CARD), a, picked == Some(Item::Answer)) {
                    go = Some(self.copy(a));
                }
                top += CARD + 10.0;
            }
            let ending = self.ending;
            let asks = |n: usize, row: &Row| if ending == Some(n) { asking(row) } else { row.clone() };
            for (n, row) in rows.iter().enumerate().take(plan.above) {
                match found_row(ui, Rect::new(area.x, top, area.w, ROW), n, &asks(n, row), picked == Some(Item::Row(n))) {
                    Hit::File(path, p) => self.drag_file = Some((path, p)),
                    Hit::Click => go = self.take(n, rows, c),
                    Hit::Menu(p) => self.wants = Some((About::Row(row.act.clone()), p)),
                    Hit::None => {}
                }
                top += ROW;
            }
            let first = turned.floor() as usize;
            let start = first.saturating_sub(home) * per;
            let end = ((first + 2 - home) * per).min(count);
            let w = area.w / if plan.line { count.clamp(4.min(g.cols), g.cols) } else { g.cols } as f32;
            for n in start..end {
                let off = (n / per + home) as f32 - turned;
                if off.abs() > 0.999 {
                    continue;
                }
                let (col, row) = (n % g.cols, n % per / g.cols);
                let from = if plan.line { top } else { area.y };
                let tile = Rect::new(area.x + w * col as f32 + off * r.w, from + g.tile_h * row as f32, w, g.tile_h);
                // Do not upload an entire incoming page on its first frame.
                if tile.right() < clip.x || tile.x > clip.right() {
                    continue;
                }
                let i = index(n);
                if picked.is_some_and(|p| p == if plan.line { Item::App(n) } else { plan.item(n).unwrap_or(Item::Answer) }) {
                    ui.paint.plate(Rect::new(tile.x + 5.0, tile.y + 2.0, tile.w - 10.0, tile.h - 4.0), 24.0, ui.ink.hover);
                }
                if self.tile(ui, tile, 0, i, &apps[i], off.abs() < 0.02) {
                    go = Some(Go::App(i));
                }
            }
            if plan.apps > 0 && plan.line {
                top += g.tile_h + 6.0;
            }
            for (n, row) in rows.iter().enumerate().skip(plan.above).take(plan.below) {
                let b = Rect::new(area.x, top + ROW * (n - plan.above) as f32, area.w, ROW);
                match found_row(ui, b, n, &asks(n, row), picked == Some(Item::Row(n))) {
                    Hit::File(path, p) => self.drag_file = Some((path, p)),
                    Hit::Click => go = self.take(n, rows, c),
                    Hit::Menu(p) => self.wants = Some((About::Row(row.act.clone()), p)),
                    Hit::None => {}
                }
            }
        };
        if come < 0.996 {
            ui.paint.rounded(clip, 0.0, come, body);
        } else {
            ui.paint.clipped(clip, body);
        }
        if found.is_empty() && self.searching() && plan.len() == 0 && !find.pending {
            ui.paint.text(area, "Nothing by that name", 17.0, Weight::Medium, Side::Middle, faded(ui.ink.second, 1.0 - aside.abs()));
        }
        let foot = self.foot(ui, Rect::new(r.x + PAD, r.bottom() - PAD - 46.0, r.w - 2.0 * PAD, 46.0), pages, turned, user, c);
        go = go.or(foot).filter(|_| !self.hush);
        if calm {
            // The menu of an app in the folder lies over the folder.
            ui.covered.set(cover.or(self.menu.place()));
            go = self.folder_panel(ui, r, apps, c).or(go);
            ui.covered.set(cover);
            go = self.carry(ui, r, area, apps, c, pages).or(go);
            go = self.ask(ui, apps, rows, c, dock).or(go);
            go = self.question(ui, r).or(go);
        }
        if ui.pointer.released {
            self.hush = false;
        }
        match scope.or(go) {
            Some(Go::App(i)) => Some(self.opens(apps, i, c)),
            go => go,
        }
    }

    /// The card of an answer: the question, "=", what it comes to, and a button that copies it.
    /// True when that was clicked.
    fn answer(&mut self, ui: &Ui, r: Rect, a: &Answer, on: bool) -> bool {
        let seen = ui.spring_from(id("answer"), 0, 0.0, 1.0, 0.25, 1.0).clamp(0.0, 1.0);
        if std::mem::take(&mut self.copied.1) {
            ui.put(id("copied"), 0, 1.6);
            ui.go_on(true);
        }
        let done = ui.spring(id("copied"), 0, 0.0, 2.0, 1.0) > 0.25 && self.copied.0 == a.right;
        let mut clicked = false;
        ui.paint.rounded(r, 28.0, seen, || {
            ui::controls::tile(ui, r, 28.0, ui.ink.fill, 1.0);
            // Under the units' names all stands a little lower.
            let middle = r.center().y + if a.from.is_empty() { 0.0 } else { 9.0 };
            let button = Rect::new(r.right() - 104.0, middle - 17.0, 84.0, 34.0);
            let half = (button.x - r.x - 72.0) / 2.0;
            let left = Rect::new(r.x + 24.0, r.y, half, r.h);
            let right = Rect::new(left.right() + 28.0, r.y, half, r.h);
            ui.paint.text(Rect::around(point(left.right() + 14.0, middle - 2.0), 28.0, 40.0), "=", 24.0, Weight::Medium, Side::Middle, ui.ink.third);
            for (side, unit, value, size, ink) in [(left, &a.from, &a.left, 24.0, ui.ink.second), (right, &a.to, &a.right, 34.0, ui.ink.text)] {
                ui.paint.text(Rect::new(side.x, middle - 46.0, side.w, 18.0), unit, 13.0, Weight::Medium, Side::Middle, ui.ink.second);
                // Long ones are written smaller rather than cut.
                let wide = ui.paint.width(value, size, Weight::Bold);
                let size = (size * (side.w - 12.0) / wide.max(side.w - 12.0)).max(12.0);
                ui.paint.text(Rect::around(point(side.x + side.w / 2.0, middle), side.w, 48.0), value, size, Weight::Bold, Side::Middle, ink);
            }
            clicked = ui::controls::button(ui, id("copy"), button, if done { "Copied" } else { "Copy" }, on && !done);
        });
        clicked
    }

    /// What a yes to the open question means.
    fn sure(&mut self) -> Go {
        self.emptying = false;
        self.removing.take().map_or(Go::EmptyBin, Go::Uninstall)
    }

    /// The question before the bin is emptied or an app is uninstalled, on a pane of its own over the launcher.
    fn question(&mut self, ui: &Ui, r: Rect) -> Option<Go> {
        if !self.emptying && self.removing.is_none() {
            return None;
        }
        let what = &self.removing;
        let ask = self.bin.get_or_insert_with(|| what.as_ref().map_or_else(|| crate::scene::bin_question(ui), |w| w.question(ui)));
        let seen = ui.spring_from(id("launcher-bin"), 0, 0.0, 1.0, 0.24, 1.0).clamp(0.0, 1.0);
        ui::sheet::dim(ui, r, ui::panel::corner(r), seen);
        let (w, h) = ask.size(ui);
        let full = Rect::around(r.center(), w, h);
        let _ = ui.board.pane(&Pane { opacity: seen, ..Pane::new(full, 34.0, ui.tone()) });
        let picked = ask.within(ui, full, seen);
        let over = picked.is_some() || !ask.is_open();
        let go = picked.filter(|yes| *yes).map(|_| self.sure());
        if over {
            (self.emptying, self.removing, self.bin) = (false, None, None);
        }
        go
    }

    /// Opens or closes a folder on the home grid by id (used by shots and interaction).
    pub fn open_folder(&mut self, fid: &str) {
        let from = self.folder_rects.iter().find(|(id, _)| id == fid).map(|(_, r)| *r).unwrap_or(Rect::new(60.0, 120.0, 110.0, 110.0));
        (self.folder_open, self.folder_shut) = (Some((fid.to_string(), from)), false);
        self.folder_naming = None;
        self.folder_scroll = 0.0;
    }

    pub fn close_folder(&mut self) {
        self.folder_shut = true;
        self.folder_naming = None;
    }

    /// The folder that is open: it grows out of its tile and goes back into it. Its name can be
    /// changed, and what is pulled out of it leaves it.
    fn folder_panel(&mut self, ui: &Ui, r: Rect, apps: &[Entry], c: &Config) -> Option<Go> {
        let (fid, from) = self.folder_open.clone()?;
        let folder = c.pin_folders.iter().find(|f| f.id == fid).cloned();
        let open = folder.is_some() && !self.folder_shut;
        let folder = folder.unwrap_or_default();
        let items: Vec<usize> = folder.apps.iter().filter_map(|k| apps.iter().position(|a| key(&a.start) == k)).collect();
        let cols = if items.len() <= 4 { 2 } else { 3 };
        let (cw, ch) = (116.0, self.measures(c).home_h);
        let whole = items.len().max(1).div_ceil(cols) as f32 * ch;
        let full = Rect::around(r.center(), (cols as f32 * cw + 32.0).min(r.w - 32.0), (62.0 + whole + 16.0).min(r.h - 68.0));
        let Some(s) = ui::sheet::sheet(ui, id("folder-open"), from, full, 34.0, open, Some((r, ui::panel::corner(r)))) else {
            (self.folder_open, self.folder_scroll, self.folder_shut) = (None, 0.0, false);
            return None;
        };
        let (mut go, mut held) = (None, false);
        s.show(ui, |full| {
            let head = Rect::new(full.x + 16.0, full.y + 14.0, full.w - 32.0, 36.0);
            if let Some(field) = self.folder_naming.as_mut() {
                field.well(ui, head, 16.0, true, "Folder name");
            } else {
                let t = if open { ui.touch(id("folder-name"), head) } else { Default::default() };
                ui.paint.plate(head, head.h / 2.0, faded(ui.ink.hover, t.wash));
                ui.paint.text(head, &folder.name, 17.0, Weight::Bold, Side::Middle, ui.ink.text);
                ui.hint(&t, "Rename", head);
                if t.clicked {
                    self.folder_naming = Some(Field::new(&folder.name, folder.name.chars().count()));
                }
            }
            let grid = Rect::new(full.x + 16.0, full.y + 58.0, full.w - 32.0, full.h - 74.0);
            self.folder_scroll = self.folder_scroll.clamp(0.0, (whole - grid.h).max(0.0));
            let off = ui.spring(id("folder-scroll"), 0, self.folder_scroll, 0.2, 1.0);
            ui.paint.dissolved(grid, off, whole - grid.h - off, || {
                for (n, &i) in items.iter().enumerate() {
                    let tile = Rect::new(grid.x + cw * (n % cols) as f32, grid.y + ch * (n / cols) as f32 - off, cw, ch);
                    if tile.bottom() < grid.y || tile.y > grid.bottom() {
                        continue;
                    }
                    if self.tile(ui, tile, 3, i, &apps[i], open && ui.over(grid)) {
                        go = Some(Go::App(i));
                    }
                }
            });
            if ui.pointer.pressed && let Some(h) = self.hand.as_mut() {
                (h.from_folder, held) = (true, true);
            }
            ui::controls::scrolled(ui, Rect { w: grid.w + 8.0, ..grid }, whole, off);
        });
        if !open {
            return None;
        }
        // What is let go outside of it leaves the folder.
        if let Some(h) = self.hand.filter(|h| h.from_folder && h.moved)
            && ui.pointer.released
            && !ui.over(s.r)
        {
            self.hand = None;
            let (pins, folders) = remove_from_folder(c.pins.as_deref().unwrap_or(&[]), &c.pin_folders, &fid, key(&apps[h.app].start), None);
            return Some(Go::PinsAndFolders(pins, folders));
        }
        // A press beside it closes it; a new name is kept.
        if ui.pointer.pressed && !held && !ui.over(s.r) && !self.menu.is_open() {
            let named = self.folder_naming.take();
            self.close_folder();
            if let Some(field) = named {
                return Some(Go::PinsAndFolders(c.pins.clone().unwrap_or_default(), rename_folder(&c.pin_folders, &fid, &field.words())));
            }
        }
        go
    }

    /// Pinned apps (and folders), and those opened last.
    fn home(&mut self, ui: &Ui, r: Rect, apps: &[Entry], c: &Config, still: bool) -> Option<Go> {
        let g = self.measures(c);
        let find = |k: &String| apps.iter().position(|a| key(&a.start) == k);
        let w = r.w / g.cols as f32;
        let head = |y: f32, s: &str| ui.paint.text(Rect::new(r.x + 10.0, y, r.w, HEAD - 6.0), s, 15.0, Weight::Bold, Side::Left, ui.ink.second);
        head(r.y, "Pinned");
        let mut go = None;
        let carried_key = self.carried().map(|a| key(&apps[a].start).to_string());
        let pins: Vec<String> = c
            .pins
            .iter()
            .flatten()
            .filter(|k| {
                if let Some(fid) = folder_id(k) {
                    c.pin_folders.iter().any(|f| f.id == fid && !f.apps.is_empty())
                } else {
                    find(k).is_some()
                }
            })
            .filter(|k| carried_key.as_deref() != Some(k.as_str()))
            .cloned()
            .collect();
        // Hovering the center of a tile merges into a folder; hovering an edge opens a gap.
        let mut merge_target = None;
        if carried_key.is_some() && let Some(p) = ui.pointer.at {
            for (n, _) in pins.iter().take(g.cols * g.pins).enumerate() {
                let tr = Rect::new(r.x + w * (n % g.cols) as f32, r.y + HEAD + g.home_h * (n / g.cols) as f32, w, g.home_h);
                if over_center(tr, p) {
                    merge_target = Some(n);
                    break;
                }
            }
        }
        self.folder_hover = merge_target;
        let gap = if merge_target.is_none() { self.carried().and_then(|a| Some((a, self.slot(ui, r, c)?))) } else { None };
        let most = g.cols * g.pins;
        self.folder_rects.clear();
        for (n, pk) in pins.iter().take(most).enumerate() {
            let slot_n = n + usize::from(gap.is_some_and(|g| n >= g.1.min(pins.len())));
            let target_ring = merge_target == Some(n);
            if slot_n >= most {
                continue;
            }
            let x = r.x + w * (slot_n % g.cols) as f32;
            let y = r.y + HEAD + g.home_h * (slot_n / g.cols) as f32;
            let tile_r = Rect::new(x, y, w, g.home_h);
            if target_ring {
                ui.paint.plate(tile_r.grown(-4.0), 22.0, faded(ui.ink.accent, 0.16));
                ui.paint.ring(tile_r.grown(-4.0), 22.0, 2.0, ui.ink.accent);
            }
            if let Some(fid) = folder_id(pk) {
                self.folder_rects.push((fid.to_string(), tile_r));
                if let Some(folder) = c.pin_folders.iter().find(|f| f.id == fid)
                    && self.folder_tile(ui, tile_r, folder, apps, still)
                {
                    (self.folder_open, self.folder_shut) = (Some((fid.to_string(), tile_r)), false);
                    (self.folder_naming, self.folder_scroll) = (None, 0.0);
                }
            } else if let Some(i) = find(pk) {
                let id_key = id(("pin", &apps[i].name));
                let sx = ui.spring(id_key, 0, w * (slot_n % g.cols) as f32, 0.34, 0.82) + r.x;
                let sy = ui.spring(id_key, 1, HEAD + g.home_h * (slot_n / g.cols) as f32, 0.34, 0.82) + r.y;
                if self.tile(ui, Rect::new(sx, sy, w, g.home_h), 1, i, &apps[i], still) {
                    go = Some(Go::App(i));
                }
            }
        }
        if pins.is_empty() && gap.is_none() {
            let at = Rect::new(r.x, r.y + HEAD + g.home_h, r.w, g.home_h);
            ui.paint.text(at, "Right-click an app to pin it here", 15.0, Weight::Medium, Side::Middle, ui.ink.second);
        }
        let last: Vec<usize> = c.recent.iter().filter(|_| g.recent).filter_map(find).take(g.cols).collect();
        if !last.is_empty() {
            let y = r.y + HEAD + g.home_h * g.pins as f32;
            head(y, "Recent");
            for (n, i) in last.into_iter().enumerate() {
                if self.tile(ui, Rect::new(r.x + w * n as f32, y + HEAD, w, g.home_h), 2, i, &apps[i], still) {
                    go = Some(Go::App(i));
                }
            }
        }
        go
    }

    /// A folder tile: four small app icons on a frosted glass square with the folder name below.
    fn folder_tile(&self, ui: &Ui, r: Rect, folder: &PinFolder, apps: &[Entry], still: bool) -> bool {
        let area = Rect::new(r.x + 5.0, r.y + 2.0, r.w - 10.0, r.h - 4.0);
        let me = id(("folder", &folder.id));
        let touch = if still { ui.touch(me, area) } else { Default::default() };
        let g = self.geo.map_or((58.0, true), |g| (g.icon, g.names));
        let (icon, named) = g;
        let top = if named { r.y + (r.h - icon - 20.0) / 2.0 + icon / 2.0 - 7.0 } else { r.center().y };
        let scale = 1.0 + 0.06 * touch.wash - 0.08 * touch.flex();
        let plate_r = Rect::around(point(r.center().x, top), icon * scale, icon * scale);
        ui.paint.plate(area, 24.0, faded(ui.ink.hover, touch.wash));
        ui::controls::tile(ui, plate_r, 14.0 * scale, ui.ink.fill, 1.0);
        let pad = 6.0 * scale;
        let gap = 3.0 * scale;
        let mini = ((plate_r.w - 2.0 * pad - gap) / 2.0).max(8.0);
        for (idx, ak) in folder.apps.iter().take(4).enumerate() {
            if let Some(a) = apps.iter().find(|e| key(&e.start) == ak) {
                let (cx, cy) = (idx % 2, idx / 2);
                let mr = Rect::new(plate_r.x + pad + (mini + gap) * cx as f32, plate_r.y + pad + (mini + gap) * cy as f32, mini, mini);
                if let Some(icon) = a.icon.on(ui) {
                    ui.paint.image(mr, &icon, 1.0);
                }
            }
        }
        if named {
            let words = Rect::new(area.x + 4.0, top + icon / 2.0 + 5.0, area.w - 8.0, 20.0);
            ui.paint.text(words, &folder.name, 13.0, Weight::Medium, Side::Middle, ui.ink.text);
        } else {
            ui.hint(&touch, &folder.name, area);
        }
        touch.clicked && self.carried().is_none()
    }

    /// The place at home under the pointer.
    fn slot(&self, ui: &Ui, area: Rect, c: &Config) -> Option<usize> {
        let p = ui.pointer.at?;
        let g = self.measures(c);
        let (x, y) = (p.x - area.x, p.y - area.y - HEAD);
        if self.page != 0 || self.searching() || x < 0.0 || x >= area.w || y < -HEAD || y >= g.home_h * g.pins as f32 {
            return None;
        }
        Some((y.max(0.0) / g.home_h) as usize * g.cols + (x / (area.w / g.cols as f32)) as usize)
    }

    /// Moves what is in the hand along, and lets it go.
    fn carry(&mut self, ui: &Ui, r: Rect, area: Rect, apps: &[Entry], c: &Config, pages: usize) -> Option<Go> {
        let slot = self.slot(ui, area, c);
        let hand = self.hand.as_mut()?;
        let Some(p) = ui.pointer.at else {
            return None;
        };
        hand.moved |= (p.x - hand.from.x).hypot(p.y - hand.from.y) > 8.0;
        let (app, moved) = (hand.app, hand.moved);
        if moved && !ui.pointer.released {
            // Held at an edge, the page turns.
            let by = if p.x < r.x + 34.0 && p.x > r.x - 20.0 { -1 } else if p.x > r.right() - 34.0 && p.x < r.right() + 20.0 { 1 } else { 0 };
            hand.edge = if by == 0 { 0.0 } else { hand.edge + ui.dt() };
            if by != 0 {
                ui.go_on(true);
            }
            if hand.edge > 0.55 {
                hand.edge = 0.0;
                self.page = self.page.saturating_add_signed(by).min(pages - 1);
            }
        }
        if !ui.pointer.released {
            return None;
        }
        let from_folder = hand.from_folder;
        self.hand = None;
        if !moved || from_folder {
            return None;
        }
        let k = key(&apps[app].start);
        if let Some(slot) = slot {
            let cur_pins: Vec<String> = c.pins.iter().flatten().cloned().collect();
            let visible: Vec<String> = cur_pins
                .iter()
                .filter(|pk| *pk != k)
                .filter(|pk| folder_id(pk).map_or_else(|| apps.iter().any(|a| key(&a.start) == *pk), |fid| c.pin_folders.iter().any(|f| f.id == fid && !f.apps.is_empty())))
                .cloned()
                .collect();
            if let Some(target_idx) = self.folder_hover
                && let Some(onto) = visible.get(target_idx)
            {
                let (new_pins, new_folders) = drop_onto_pin(&cur_pins, &c.pin_folders, k, onto);
                self.folder_hover = None;
                return Some(Go::PinsAndFolders(new_pins, new_folders));
            }
            let mut pins: Vec<String> = cur_pins.into_iter().filter(|p| *p != k).collect();
            pins.insert(slot.min(pins.len()), k.to_string());
            return Some(Go::Pins(pins));
        }
        let inside = p.x >= r.x && p.x < r.right() && p.y >= r.y && p.y < r.bottom();
        (!inside).then_some(Go::Place(app, Some(p)))
    }

    /// What can be done with one app, or with something found.
    fn ask(&mut self, ui: &Ui, apps: &[Entry], rows: &[Row], c: &Config, dock: &[Entry]) -> Option<Go> {
        if let Some((about, at)) = self.wants.take() {
            let key = match &about {
                About::App(i) => crate::art::dock_key(&apps.get(*i)?.start),
                About::Row(Act::File(path)) => path.clone(),
                _ => String::new(),
            };
            let (key, kept) = dock_state(key, dock, c);
            self.dock_key = key;
            let list = match &about {
                About::App(i) => {
                    let app = apps.get(*i)?;
                    let (_, pinned, placed) = standing(app, c);
                    self.offered = crate::uninstall::of(&app.name, &app.start);
                    offers(pinned, placed, self.offered.is_some(), kept)
                }
                About::Row(act) => offers_of(act, kept),
            };
            (self.about, self.menu.room) = (Some(about), self.place);
            self.menu.ask(ui, at, list, MENU - 18.0);
        }
        let pick = self.menu.draw(ui, &behind)?;
        // All that can be done lies over this menu, and so do the programs.
        if !matches!(pick, Pick::More | Pick::With) {
            self.menu.close();
        }
        if let Pick::Dock(keep) = pick {
            return (!self.dock_key.is_empty()).then(|| Go::Dock(self.dock_key.clone(), keep));
        }
        let i = match self.about.clone()? {
            About::App(i) => i,
            About::Row(act) if pick == Pick::Open => {
                let n = rows.iter().position(|r| r.act == act)?;
                return self.take(n, rows, c);
            }
            About::Row(act) => return with(pick, &act),
        };
        let (k, pinned, placed) = standing(apps.get(i)?, c);
        Some(match pick {
            Pick::Open => Go::App(i),
            Pick::Pin => {
                let mut pins: Vec<String> = c.pins.iter().flatten().filter(|p| *p != k).cloned().collect();
                if !pinned {
                    pins.push(k.to_string());
                }
                Go::Pins(pins)
            }
            Pick::More => Go::More(i),
            Pick::Uninstall => {
                (self.removing, self.bin) = (self.offered.take(), None);
                return None;
            }
            _ if placed => Go::Unplace(i),
            _ => Go::Place(i, None),
        })
    }

    fn search(&mut self, ui: &Ui, r: Rect) {
        let find = ui::controls::finder(ui, id("search"), r, !self.field.words().is_empty(), false);
        self.field.mouse(ui, find.field, find.words, 17.0, Side::Left);
        self.field.draw(ui, find.words, 17.0, Side::Left, "Search");
        if find.stop {
            self.field.say("");
            (self.query, self.page, self.pick) = (String::new(), 0, 0);
            ui.go_on(true);
        }
    }

    /// `part`: the list it stands in, as one app can stand in several.
    fn tile(&mut self, ui: &Ui, r: Rect, part: u8, i: usize, app: &Entry, still: bool) -> bool {
        let area = Rect::new(r.x + 5.0, r.y + 2.0, r.w - 10.0, r.h - 4.0);
        let me = id(("tile", part, &app.name));
        let touch = if still { ui.touch(me, area) } else { Default::default() };
        let g = self.geo.map_or((58.0, true), |g| (g.icon, g.names));
        let (icon, named) = g;
        let top = if named { r.y + (r.h - icon - 20.0) / 2.0 + icon / 2.0 - 7.0 } else { r.center().y };
        // The app lights its own place.
        if touch.wash > 0.01 {
            ui.paint.plate(area, 24.0, faded(ui.ink.hover, touch.wash));
            ui.paint.glow(point(r.center().x, top), 0.8 * icon, 0.72 * icon, faded(app.light, 0.34 * touch.wash));
        }
        let away = self.carried() == Some(i) && part != 1;
        let size = tidy(app, icon) * (1.0 + 0.07 * touch.wash - 0.1 * touch.flex());
        if let Some(icon) = app.icon.on(ui) {
            ui.paint.image(Rect::around(point(r.center().x, top), size, size), &icon, if away { 0.3 } else { 1.0 });
        }
        if named {
            let words = Rect::new(area.x + 4.0, top + icon / 2.0 + 5.0, area.w - 8.0, 20.0);
            if let Some((one, two)) = ui.paint.halves(&app.name, words.w, 13.0, Weight::Medium) {
                ui.paint.own(words, one, 13.0, Weight::Medium, Side::Middle, ui.ink.text);
                ui.paint.own(words.shifted(0.0, 16.0), two, 13.0, Weight::Medium, Side::Middle, ui.ink.text);
                if ui.paint.width(two, 13.0, Weight::Medium) > words.w {
                    ui.hint(&touch, &app.name, area);
                }
            } else if !crate::menu::slide(ui, me, words, &app.name, 13.0, Weight::Medium, ui.ink.text, touch.hover && !away) {
                ui.paint.text(words, &app.name, 13.0, Weight::Medium, Side::Middle, ui.ink.text);
            }
        } else {
            ui.hint(&touch, &app.name, area);
        }
        if ui.flat.get() {
            return touch.clicked;
        }
        if let Some(p) = ui.pointer.at {
            if ui.holds(me) && ui.pointer.pressed {
                self.hand = Some(Hand { app: i, from: p, moved: false, edge: 0.0, from_folder: false });
            }
            if touch.hover && ui.pointer.menu {
                self.wants = Some((About::App(i), p));
            }
        }
        touch.clicked && self.carried().is_none()
    }

    fn foot(&mut self, ui: &Ui, r: Rect, pages: usize, turned: f32, user: &str, c: &Config) -> Option<Go> {
        let y = r.center().y;
        let buttons: Vec<usize> = (0..4).filter(|&i| c.foot[i]).collect();
        let shown = pages.min(12);
        let step = if shown > 8 && r.w < 560.0 { 13.0 } else { 18.0 };
        let dots = ui::controls::dots(shown, step);
        // What the name may take beside the dots and the buttons.
        let free = r.w - 46.0 * buttons.len() as f32 - dots - 16.0;
        let mut me = false;
        let mut left = r.x;
        if c.person {
            let name = ui.paint.width(user, 15.0, Weight::Medium).min(170.0).min(free - 68.0);
            // With no room for some of the name, the picture stands alone.
            let named = name >= ui.paint.width(user, 15.0, Weight::Medium).min(40.0);
            let at = Rect::new(r.x, r.y + 2.0, if named { 68.0 + name } else { 42.0 }, r.h - 4.0);
            let t = ui.touch(id("me"), at);
            me = t.clicked;
            left = at.right();
            ui::controls::pressed(ui, id("me"), &t, at, white(0.0), 1.0);
            let round = Rect::around(point(r.x + 21.0, y), 36.0, 36.0);
            if let Some((_, face)) = &self.face {
                ui.paint.rounded(round, 18.0, 1.0, || ui.paint.image(round, face, 1.0));
                // A dark picture would look like a hole in the glass.
                ui.paint.ring(Rect::around(round.center(), round.w - 1.0, round.h - 1.0), 18.0, 1.0, faded(ui.ink.text, 0.28));
            } else {
                ui.paint.disc(round.center(), round.w / 2.0, ui.ink.accent);
                let first = user.chars().next().unwrap_or('·').to_uppercase().to_string();
                ui.paint.text(round, &first, 17.0, Weight::Bold, Side::Middle, WHITE);
            }
            if named {
                ui.paint.text(Rect::new(r.x + 52.0, r.y, name + 4.0, r.h), user, 15.0, Weight::Medium, Side::Left, ui.ink.text);
            } else {
                ui.hint(&t, user, at);
            }
        }

        // One drop runs along the pages, in the middle where it fits.
        if pages > 1 {
            let right = r.right() - 46.0 * buttons.len() as f32;
            let middle = dots_middle(r.center().x, (left, right), dots);
            // The question takes their place where it needs it.
            if self.asks.is_none() || middle + dots / 2.0 < r.right() - 232.0 {
                let first = if self.searching() { "" } else { "Home" };
                self.page = ui::controls::pages(ui, id("page"), point(middle, y), shown, step, turned, first).unwrap_or(self.page);
            }
        }

        self.power(ui, r, &buttons).or(me.then_some(Go::Me))
    }

    /// What ends the session asks first. The button that was clicked fills with colour and spreads over the end of the
    /// row; what is left of the row draws back into the way out.
    fn power(&mut self, ui: &Ui, r: Rect, buttons: &[usize]) -> Option<Go> {
        let icons = [(Icon::Gear, "Settings"), (Icon::Moon, "Sleep"), (Icon::Refresh, "Restart"), (Icon::Power, "Shut down")];
        let (step, round) = (46.0, r.h / 2.0);
        let wide = step * buttons.len() as f32;
        let row = Rect::new(r.right() - wide, r.y, wide, r.h);
        let cell = |i: usize| Rect::new(row.x + step * i as f32, r.y, step, r.h);
        let me = id("power");
        let open = self.asks.is_some();
        let far = ui.spring(me, 0, if open { 1.0 } else { 0.0 }, 0.34, 0.9);
        let t = far.clamp(0.0, 1.0);
        let mid = |a: f32, b: f32| a + (b - a) * t;
        // One that has no button here comes from the end of the row.
        let from = buttons.iter().position(|&i| i == self.asked).map_or(Rect::new(r.right() - step, r.y, step, r.h), cell);
        let to = Rect::new(r.right() - 124.0, r.y, 124.0, r.h);
        let yes = Rect::new(mid(from.x, to.x), r.y, mid(from.w, to.w), r.h);
        // It never touches the other: the row ends where that one begins, and a gap opens between them.
        let no = Rect::new(mid(row.x, r.right() - 224.0), r.y, 0.0, r.h);
        let no = Rect { w: (mid(row.right(), yes.x - 8.0 * t) - no.x).max(r.h * t), ..no };
        let mut go = None;

        // The words feel the pointer where they end up. The yes waits until its word can be read, so
        // that a double click ends nothing.
        let (back, on) = match open {
            true => (ui.touch(id("power-no"), no), ui.touch(id("power-yes"), yes)),
            false => Default::default(),
        };
        let (no, yes) = (ui.give(id("power-no"), &back, no), ui.give(id("power-yes"), &on, yes));
        if wide == 0.0 && far < 0.004 && !open {
            return None;
        }
        ui::controls::tile(ui, no, round, ui.ink.fill, 1.0);
        ui.paint.plate(no, round, faded(ui.ink.hover, back.wash));
        ui.paint.plate(yes, yes.shorter() / 2.0, faded(ui.ink.lit, t * 3.0));
        ui.paint.plate(yes, yes.shorter() / 2.0, faded(white(0.1), on.wash));
        ui.shine(id("power-shine"), if open { yes } else { no }, round);

        let mut touches: Vec<ui::Touch> = buttons.iter().enumerate().map(|(n, &i)| if open { Default::default() } else { ui.touch(id(("power", i)), cell(n)) }).collect();
        let drop = (!open && !buttons.is_empty()).then(|| ui::controls::mark(ui, id("power-mark"), Rect::new(row.x - 4.0, row.y, row.w + 8.0, row.h), step, &mut touches));

        for (n, (&i, touch)) in buttons.iter().zip(&touches).enumerate() {
            let (icon, name) = icons[i];
            let chosen = i == self.asked;
            let at = if chosen { yes.center() } else { cell(n).center() };
            let seen = 1.0 - t * if chosen { 2.2 } else { 3.6 };
            if !open {
                ui.hint(touch, name, cell(n));
            }
            if seen > 0.0 {
                let size = 19.0 * (0.7 + 0.3 * seen) * (1.0 + 0.12 * touch.flex());
                ui.paint.icon(at, icon, size, faded(if chosen { mixed(ui.ink.text, ui.ink.on_lit, t * 3.0) } else { ui.ink.text }, seen), touch.t);
            }
            if touch.clicked && !self.hush {
                if i == 0 { go = Some(Go::Settings) } else { (self.asks, self.asked) = (Some(i), i) }
            }
        }
        if let Some(drop) = drop {
            drop.draw(ui);
        }
        let words = (t - 0.42) / 0.5;
        if words > 0.0 {
            ui.paint.text(no, "Cancel", 15.0, Weight::Bold, Side::Middle, faded(ui.ink.text, words));
            ui.paint.text(yes, icons[self.asked].1, 15.0, Weight::Bold, Side::Middle, faded(ui.ink.on_lit, words));
        }
        if back.clicked {
            self.asks = None;
        }
        if let Some(i) = self.asks.filter(|_| on.clicked && words > 0.6) {
            self.asks = None;
            go = Some(Go::Power([Power::Lock, Power::Sleep, Power::Restart, Power::Shutdown][i]));
        }
        go
    }
}

/// The row of a program to be ended, as it asks.
fn asking(row: &Row) -> Row {
    let name = format!("{}?  Press again", row.name);
    Row { name, ..row.clone() }
}

enum Hit {
    None,
    Click,
    File(String, Point),
    /// Its menu is asked for, there.
    Menu(Point),
}

/// Something found beside the apps, and what was done to it.
fn found_row(ui: &Ui, r: Rect, n: usize, row: &Row, on: bool) -> Hit {
    let me = id(("found", n));
    let touch = ui.touch(me, r);
    let plate = Rect::new(r.x, r.y + 1.0, r.w, r.h - 2.0);
    ui.paint.plate(plate, plate.h / 2.0, faded(ui.ink.hover, touch.wash.max(if on { 1.0 } else { 0.0 })));
    let at = point(r.x + 30.0, r.center().y);
    let spot = Rect::around(at, 28.0, 28.0);
    match (&row.picture, row.ending.as_deref()) {
        (_, Some(ending)) if crate::files::folder::bare(ending) => crate::files::folder::sheet(ui, spot, ending),
        (Some(p), _) => ui.paint.image(spot, p, 1.0),
        (None, Some(ending)) => crate::files::folder::sheet(ui, spot, ending),
        (None, None) => ui.paint.icon(at, row.icon, 20.0, ui.ink.text, touch.t),
    }
    let note = (ui.paint.width(&row.note, 13.0, Weight::Regular) + 4.0).min(220.0);
    let words = Rect::new(r.x + 58.0, r.y, r.w - 58.0 - note - 34.0, r.h);
    if !crate::menu::slide(ui, me, words, &row.name, 15.0, Weight::Medium, ui.ink.text, touch.hover) {
        ui.paint.text(words, &row.name, 15.0, Weight::Medium, Side::Left, ui.ink.text);
    }
    ui.paint.text(Rect::new(r.right() - note - 20.0, r.y, note, r.h), &row.note, 13.0, Weight::Regular, Side::Right, ui.ink.second);
    if ui.pointer.pressed && ui.holds(me) && !ui.flat.get()
        && let (Some(p), Act::File(path)) = (ui.pointer.at, &row.act) {
        return Hit::File(path.clone(), p);
    }
    match ui.pointer.at {
        _ if touch.clicked => Hit::Click,
        Some(p) if touch.hover && ui.pointer.menu => Hit::Menu(p),
        _ => Hit::None,
    }
}

/// An app's key, whether it is pinned, and whether it stands on the desktop.
fn standing<'a>(app: &'a Entry, c: &Config) -> (&'a str, bool, bool) {
    let k = key(&app.start);
    (k, c.pins.iter().flatten().any(|p| p == k), c.placed.iter().any(|p| p.app && p.key == k))
}

// A Windows taskbar shortcut and a Start result can point at the same app. Remove the actual pin.
fn dock_state(key: String, dock: &[Entry], c: &Config) -> (String, bool) {
    if key.is_empty() {
        return (key, false);
    }
    if c.kept.iter().any(|k| k.eq_ignore_ascii_case(&key)) {
        return (key, true);
    }
    if dock.is_empty() || c.dropped.iter().any(|k| k.eq_ignore_ascii_case(&key)) {
        return (key, false);
    }
    let program = crate::art::dock_program(&key);
    if let Some(entry) = dock.iter().find(|a| a.kept && (crate::scene::start_path(&a.start).eq_ignore_ascii_case(&key) || a.path.eq_ignore_ascii_case(&program))) {
        return (crate::scene::start_path(&entry.start), true);
    }
    (key, false)
}

fn dock_action(kept: bool) -> ui::list::Act<'static, Pick> {
    act(Icon::Pin, if kept { "Remove from dock" } else { "Keep in dock" }, Pick::Dock(!kept))
}

/// What can be done with an app.
fn offers(pinned: bool, placed: bool, removable: bool, kept: bool) -> List<'static, Pick> {
    List::default()
        .and([act(Icon::Open, "Open", Pick::Open)])
        .and([
            act(Icon::Pin, if pinned { "Unpin from home" } else { "Pin to home" }, Pick::Pin),
            dock_action(kept),
            act(Icon::Windowed, if placed { "Remove from desktop" } else { "Put on desktop" }, Pick::Place),
        ])
        .and([act(Icon::Dots, "More actions", Pick::More).more()])
        .and(removable.then(|| act(Icon::Trash, "Uninstall", Pick::Uninstall).red(true)))
}

/// The same for something found beside the apps.
fn offers_of(what: &Act, kept: bool) -> List<'static, Pick> {
    let path = match what {
        Act::File(path) => path,
        Act::Copy(_) => return List::default().and([act(Icon::Clipboard, "Copy", Pick::Open)]),
        Act::Page(link) => {
            let web = link.starts_with("http");
            return List::default().and([act(if web { Icon::Globe } else { Icon::Open }, "Open", Pick::Open)]).and([act(Icon::Link, "Copy link", Pick::Words)]);
        }
        Act::Run(_) | Act::Terminal(_) => return List::default().and([act(Icon::Play, "Run", Pick::Open)]).and([act(Icon::Clipboard, "Copy command", Pick::Words)]),
        Act::Do(a) => return List::default().and([act(a.icon(), "Do it", Pick::Open)]),
        Act::End(_) => return List::default().and([act(Icon::Close, "End task", Pick::Open).red(true)]),
    };
    let ending = crate::files::folder::ending(path);
    let folder = std::path::Path::new(path).is_dir();
    let runs = matches!(ending.as_str(), "exe" | "bat" | "cmd" | "msi");
    List::default()
        .and(
            [
                Some(act(Icon::Open, "Open", Pick::Open)),
                (!folder && !runs && !matches!(ending.as_str(), "lnk" | "url")).then(|| act(Icon::Grid, "Open with", Pick::With).more()),
                (!folder && runs).then(|| act(Icon::Person, "Run as administrator", Pick::Admin)),
                Some(act(Icon::Folder, "Show in folder", Pick::Reveal)),
                Some(dock_action(kept)),
            ]
            .into_iter()
            .flatten(),
        )
        .and([act(Icon::Clipboard, "Copy", Pick::Copy), act(Icon::Link, "Copy as path", Pick::Words)])
        .and({
            let archive = !folder && zip::known(&ending);
            let (icon, name) = zip::row(archive);
            [act(icon, name, Pick::Zips(archive)).more()]
        })
        .and([act(Icon::Dots, "More actions", Pick::More).more()])
}

/// What lies behind a row that has more, beside the menu.
fn behind(pick: Pick) -> Option<List<'static, Pick>> {
    let Pick::Zips(archive) = pick else { return None };
    Some(List::default().and(zip::offers(archive).iter().map(|(i, name, how)| act(*i, *name, Pick::Zip(*how)))))
}

/// What of that was picked, but for opening it.
fn with(pick: Pick, what: &Act) -> Option<Go> {
    let words = |s: &str| Go::Files(File::Words(s.into()), String::new());
    let path = match what {
        Act::File(path) => path.clone(),
        Act::Page(s) | Act::Run(s) | Act::Terminal(s) if pick == Pick::Words => return Some(words(s)),
        _ => return None,
    };
    Some(match pick {
        Pick::With => Go::With(path),
        Pick::Reveal => Go::Reveal(path),
        Pick::Admin => Go::Files(File::Administrator, path),
        Pick::Copy => Go::Files(File::Copy, path),
        Pick::Words => words(&path),
        Pick::Zip(how) => Go::Zip(how, path),
        Pick::More => Go::MoreOf(path),
        Pick::Open | Pick::Pin | Pick::Dock(_) | Pick::Place | Pick::Uninstall | Pick::Zips(_) => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn right_click_a_search_result_then_keep_and_remove() {
        let dev = render::Device::new().unwrap();
        let mut scene = crate::scene::Scene::new(&dev, (1280, 800), 1.0, true).unwrap();
        scene.ui.still = true;
        let icon = shelldata::Image { width: 4, height: 4, bgra: vec![255; 64] };
        let start = crate::open::Start::Id("Example.Application".into());
        let apps = scene.entries(vec![crate::art::app("Example".into(), start, icon)]);
        scene.find.matched = vec![0];
        let mut c = Config::default();
        for keep in [true, false] {
            let mut launcher = Launcher { query: "example".into(), ..Default::default() };
            let ui = &mut scene.ui;
            ui.pointer.at = Some(point(72.0, 166.0));
            ui.pointer.menu = true;
            ui.advance(0.02);
            ui.begin();
            let area = Rect::new(0.0, 0.0, 728.0, 654.0);
            assert!(launcher.draw(ui, area, &apps, &scene.find, "", &c, &[]).is_none());
            assert!(launcher.menu.is_open());
            ui.pointer.menu = false;
            for k in [VK_DOWN, VK_DOWN, VK_DOWN, VK_RETURN] {
                assert!(launcher.menu.key(ui, k, &behind));
            }
            let Some(Go::Dock(path, on)) = launcher.ask(ui, &apps, &[], &c, &[]) else { panic!("missing dock command") };
            assert_eq!(path, r"shell:AppsFolder\Example.Application");
            assert_eq!(on, keep);
            c.set_docked(path, on);
            ui.end().unwrap();
        }
        assert!(c.kept.is_empty());
    }

    #[test]
    fn dock_choices_are_independent_of_home_and_only_for_launchable_results() {
        for kept in [false, true] {
            let file = Act::File(r"C:\Missing\document.txt".into());
            for list in [offers(!kept, false, false, kept), offers_of(&file, kept)] {
                let row = list.acts().find(|a| a.what == Pick::Dock(!kept)).unwrap();
                assert_eq!(row.name, if kept { "Remove from dock" } else { "Keep in dock" });
            }
            assert!(!offers_of(&Act::Copy("42".into()), kept).acts().any(|a| matches!(a.what, Pick::Dock(_))));
        }
    }

    /// Every setting of its measures, on a large screen and a small one: it stays on the screen, the
    /// home's rows fit in it, and the foot keeps room for its buttons.
    #[test]
    fn every_measure_fits() {
        for room in [(1896.0, 940.0), (1256.0, 620.0), (1000.0, 500.0)] {
            for n in 0..3 * 3 * 3 * 3 * 2 * 2 {
                let c = Config { extent: n % 3, app_icons: n / 3 % 3, pin_rows: 2 + n / 9 % 3, columns: 5 + n / 27 % 3, app_names: n / 81 % 2 == 0, last: n / 162 == 0, ..Config::default() };
                let g = Geo::of(&c, room);
                let (w, h) = g.size();
                assert!(w <= room.0 && h <= room.1, "{g:?} {room:?}");
                assert!(HEAD + g.home_h * g.pins as f32 <= g.area || g.pins == 1, "{g:?}");
                assert!(!g.recent || 2.0 * HEAD + g.home_h * (g.pins + 1) as f32 <= g.area, "{g:?}");
                assert!(g.rows >= 1 && g.tile_h <= g.area && w >= 500.0, "{g:?}");
            }
        }
        let g = Geo::of(&Config::default(), (1896.0, 940.0));
        assert_eq!((g.size().0.round(), g.size().1, g.pins, g.rows, g.recent), (728.0, 654.0, 3, 4, true));
    }

    #[test]
    fn the_page_dots_never_crowd_the_name_or_the_buttons() {
        // With room they stand in the middle; with little, as far from the one as from the other.
        assert_eq!(dots_middle(250.0, (100.0, 450.0), 160.0), 250.0);
        let m = dots_middle(250.0, (108.0, 316.0), 156.0);
        assert_eq!((m - 78.0) - 108.0, 316.0 - (m + 78.0));
    }

    #[test]
    fn arrows_go_through_what_was_found_in_order() {
        let p = Plan { answer: true, above: 1, apps: 4, below: 3, line: true };
        assert_eq!((p.item(0), p.item(1), p.item(2), p.item(6), p.item(8), p.item(9)), (Some(Item::Answer), Some(Item::Row(0)), Some(Item::App(0)), Some(Item::Row(1)), Some(Item::Row(3)), None));
        assert_eq!(p.step(0, (0, 1), 6), 1);
        assert_eq!(p.step(1, (0, 1), 6), 2);
        assert_eq!(p.step(3, (1, 0), 6), 4);
        assert_eq!(p.step(4, (0, 1), 6), 6);
        assert_eq!(p.step(6, (0, -1), 6), 2);
        assert_eq!(p.step(4, (0, -1), 6), 1);
        assert_eq!(p.step(8, (0, 1), 6), 8);
    }

    #[test]
    fn dragging_pin_onto_pin_creates_folder_and_last_leaving_dissolves_it() {
        let pins = vec!["a".into(), "b".into(), "c".into()];
        let (pins, folders) = drop_onto_pin(&pins, &[], "b", "a");
        assert_eq!(folders.len(), 1);
        assert_eq!(folders[0].apps, vec!["a", "b"]);
        assert_eq!(pins, vec![folder_key(&folders[0].id), "c".into()]);

        // Add third app onto the folder tile.
        let fid = folders[0].id.clone();
        let fk = folder_key(&fid);
        let (pins, folders) = drop_onto_pin(&pins, &folders, "c", &fk);
        assert_eq!(folders[0].apps, vec!["a", "b", "c"]);
        assert_eq!(pins, vec![fk.clone()]);

        // Rename folder.
        let folders = rename_folder(&folders, &fid, "  Utilities ");
        assert_eq!(folders[0].name, "Utilities");

        // Drag one out -> still 2 inside, folder stays.
        let (pins, folders) = remove_from_folder(&pins, &folders, &fid, "c", None);
        assert_eq!(folders.len(), 1);
        assert_eq!(folders[0].apps, vec!["a", "b"]);
        assert_eq!(pins, vec![fk, "c".into()]);

        // Drag another out -> only 1 left, folder dissolves cleanly to its survivor.
        let (pins, folders) = remove_from_folder(&pins, &folders, &fid, "b", Some(1));
        assert!(folders.is_empty());
        assert_eq!(pins, vec!["a".to_string(), "b".to_string(), "c".to_string()]);
    }

    #[test]
    fn over_center_distinguishes_folder_drop_from_reorder_edge() {
        let tile = Rect::new(0.0, 0.0, 100.0, 100.0);
        assert!(over_center(tile, point(50.0, 50.0)));
        assert!(!over_center(tile, point(5.0, 50.0)));
        assert!(!over_center(tile, point(95.0, 50.0)));
    }
}

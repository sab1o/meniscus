//! The Meniscus desktop grid combines shortcuts, desktop files and the Recycle Bin.
//! Dragging one or more items previews their insertion before saving any positions.

use crate::config::{Config, Placed};
use crate::files::zip;
use crate::open::Start;
use crate::scene::{Entry, tidy};
use crate::field::Field;
use std::collections::HashSet;
use std::time::Instant;
use ui::ink::{WHITE, black, faded, white};
use ui::list::{Act, List, act};
use ui::{Icon, Point, Rect, Side, Ui, Weight, id, point};

const EDGE: f32 = 18.0;
/// Two clicks within this many seconds open.
const TWICE: f32 = 0.5;

/// One thing on the desktop, where it lies in the grid.
pub struct Item<'a> {
    pub key: &'a str,
    pub entry: &'a Entry,
    pub app: bool,
    locked: bool,
    cell: (i32, i32),
}

pub enum Did {
    Open(String),
    Menu(usize),
    /// New places for these.
    Moved(Vec<Placed>),
    /// These files were let go of over a folder or the bin.
    Into(String, Vec<String>),
}

#[derive(Default)]
pub struct Icons {
    pub chosen: HashSet<String>,
    /// The folder that files held over it would go to.
    pub aimed: Option<String>,
    labels: std::collections::HashMap<String, windows::Win32::Graphics::Direct2D::ID2D1Bitmap1>,
    label_size: (f32, f32),
    last: Option<(String, Instant)>,
    /// What is in the hand: where it was picked up, and whether it left its place.
    hand: Option<(Point, bool)>,
    /// The file whose name is being typed on its icon.
    naming: Option<Naming>,
}

struct Naming {
    key: String,
    field: Field,
    /// The ending, where it is not shown: it stays.
    ending: String,
    place: Rect,
}

pub fn key(start: &Start) -> &str {
    match start {
        Start::Path(s) | Start::Id(s) => s,
    }
}

/// The grid of a desktop as high as `floor`, for icons of `px`.
/// From one line of a name to the next, and what a label of two takes.
const LINE: f32 = 15.0;
const LABEL: f32 = 26.0 + LINE;

#[derive(Clone, Copy)]
pub struct Grid {
    pub px: f32,
    /// Where its first column begins.
    x: f32,
    w: f32,
    h: f32,
    y: f32,
    rows: i32,
    cols: i32,
}

impl Grid {
    /// From one place across the screen to another, and down from `top` to `floor`.
    pub fn new(size: usize, (from, to): (f32, f32), (top, floor): (f32, f32)) -> Self {
        let px = [36.0, 54.0, 88.0][size.min(2)];
        let (w, h) = (px + 44.0, px + 42.0);
        Self { px, x: from + EDGE, w, h, y: top + EDGE, rows: (((floor - top - EDGE) / h) as i32).max(1), cols: (((to - from - 2.0 * EDGE) / w) as i32).max(1) }
    }

    pub fn rect(&self, (col, row): (i32, i32)) -> Rect {
        Rect::new(self.x + self.w * col as f32, self.y + self.h * row as f32, self.w, self.h)
    }

    pub fn nearest(&self, p: Point) -> (i32, i32) {
        ((((p.x - self.x) / self.w) as i32).clamp(0, self.cols - 1), (((p.y - self.y) / self.h) as i32).clamp(0, self.rows - 1))
    }

    /// The free cell closest to `want`.
    pub fn free(&self, want: (i32, i32), taken: &HashSet<(i32, i32)>) -> (i32, i32) {
        let want = (want.0.clamp(0, self.cols - 1), want.1.clamp(0, self.rows - 1));
        if !taken.contains(&want) { return want; }
        let all = (0..self.cols).flat_map(|c| (0..self.rows).map(move |r| (c, r)));
        all.filter(|c| !taken.contains(c)).min_by_key(|c| (c.0 - want.0).pow(2) + (c.1 - want.1).pow(2)).unwrap_or(want)
    }

}

/// Everything that is shown, each in a cell of its own.
pub fn items<'a>(files: &'a [Entry], all: &'a [Entry], c: &Config, grid: &Grid) -> Vec<Item<'a>> {
    if !c.show_icons {
        return Vec::new();
    }
    let mut cells = (0..grid.cols).flat_map(|col| (0..grid.rows).map(move |row| (col, row)));
    let locked = |k: &str| c.lock_bin && k == crate::art::BIN;
    let mut taken = HashSet::new();
    let mut out = Vec::new();
    let mut put = |out: &mut Vec<Item<'a>>, entry: &'a Entry, app: bool, at: Option<(i32, i32)>| {
        let cell = match at {
            Some(at) => grid.free(at, &taken),
            None => cells.find(|cell| !taken.contains(cell)).unwrap_or((grid.cols - 1, grid.rows - 1)),
        };
        taken.insert(cell);
        out.push(Item { key: key(&entry.start), entry, app, locked: locked(key(&entry.start)), cell });
    };
    // Reserve the corner before any saved positions or the current sort are applied.
    if let Some(bin) = files.iter().find(|e| locked(key(&e.start))) {
        put(&mut out, bin, false, Some((0, 0)));
    }
    // Where they were put, unless they are to stand in rows.
    for p in &c.placed {
        if locked(&p.key) || c.arrange && !p.app || out.iter().any(|i| i.app == p.app && i.key == p.key) { continue; }
        let from = if p.app { all } else { files };
        if let Some(e) = from.iter().find(|e| key(&e.start) == p.key) {
            put(&mut out, e, p.app, (!c.arrange).then_some((p.col, p.row)));
        }
    }
    for e in files {
        if !locked(key(&e.start)) && (c.arrange || !c.placed.iter().any(|p| !p.app && p.key == key(&e.start))) {
            put(&mut out, e, false, None);
        }
    }
    out
}

fn touching(a: Rect, b: Rect) -> bool {
    a.x < b.right() && b.x < a.right() && a.y < b.bottom() && b.y < a.bottom()
}

impl Item<'_> {
    pub fn cell(&self) -> (i32, i32) {
        self.cell
    }
}

/// A name, on two lines when one will not hold it.
fn label(ui: &Ui, item: &Item, r: Rect, opacity: f32) {
    // Readable on any wallpaper: a dim rim all around, or white words are lost on a white one.
    let words = Rect::new(r.x + 7.0, r.y + 3.0, r.w - 14.0, 20.0);
    let name = &item.entry.name;
    let (one, two) = ui.paint.halves(name, words.w, 12.5, Weight::Medium).map_or((name.as_str(), ""), |h| h);
    let rim = black(0.3);
    for (dx, dy, c) in [(-1.0, 0.0, rim), (1.0, 0.0, rim), (0.0, -1.0, rim), (0.0, 1.5, black(0.5)), (0.0, 0.75, black(0.4)), (0.0, 0.0, WHITE)] {
        ui.paint.own(words.shifted(dx, dy), one, 12.5, Weight::Medium, Side::Middle, faded(c, opacity));
        ui.paint.own(words.shifted(dx, dy + LINE), two, 12.5, Weight::Medium, Side::Middle, faded(c, opacity));
    }
}

impl Icons {
    // Rasterize each name and its shadows once per cell width and DPI.
    pub fn prepare(&mut self, ui: &Ui, grid: &Grid, items: &[Item]) {
        let size = (grid.w, ui.board.scale);
        if self.label_size != size || self.labels.len() > items.len() + 16 {
            self.labels.clear();
            self.label_size = size;
        }
        for item in items {
            let name = &item.entry.name;
            if !self.labels.contains_key(name) {
                let r = Rect::new(0.0, 0.0, grid.w, LABEL);
                if let Ok(bitmap) = ui.board.flat(r.w, r.h, || label(ui, item, r, 1.0)) {
                    self.labels.insert(name.clone(), bitmap);
                }
            }
        }
    }

    /// The icon alone, as it lies in its cell.
    pub fn face(grid: &Grid, item: &Item) -> Rect {
        let r = grid.rect(item.cell);
        Rect::around(point(r.center().x, r.y + 8.0 + grid.px / 2.0), grid.px, grid.px)
    }

    pub fn hit(grid: &Grid, items: &[Item], p: Point) -> bool {
        items.iter().any(|i| {
            let r = grid.rect(i.cell).grown(-3.0);
            p.x >= r.x && p.x < r.right() && p.y >= r.y && p.y < r.bottom()
        })
    }

    /// Lets the name of a file be typed where it stands, all of it chosen but its ending.
    pub fn name(&mut self, key: &str, shown: &str) {
        let path = std::path::Path::new(key);
        let whole = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
        let ending = whole.strip_prefix(shown).unwrap_or_default().to_string();
        let stem = if ending.is_empty() && !path.is_dir() { path.file_stem().unwrap_or_default().to_string_lossy().chars().count() } else { shown.chars().count() };
        self.chosen = HashSet::from([key.to_string()]);
        self.naming = Some(Naming { key: key.into(), field: Field::new(shown, stem), ending, place: Rect::default() });
        (self.hand, self.last) = (None, None);
    }

    pub fn names(&self) -> bool {
        self.naming.is_some()
    }

    pub fn typed(&mut self, c: char) {
        if let Some(n) = self.naming.as_mut().filter(|_| !"<>:\"/\\|?*".contains(c)) {
            n.field.typed(c);
        }
    }

    pub fn key(&mut self, k: windows::Win32::UI::Input::KeyboardAndMouse::VIRTUAL_KEY, ctrl: bool, shift: bool) {
        if let Some(n) = &mut self.naming {
            n.field.key(k, ctrl, shift);
        }
    }

    /// A press beside the field ends the typing.
    pub fn pressed_beside(&self, p: Point) -> bool {
        self.naming.as_ref().is_some_and(|n| !(p.x >= n.place.x && p.x < n.place.right() && p.y >= n.place.y && p.y < n.place.bottom()))
    }

    /// The typing is over: the file and what it is to be called. None for the name it had.
    pub fn named(&mut self) -> Option<(String, String)> {
        let n = self.naming.take()?;
        let words: String = n.field.words().chars().filter(|c| !"<>:\"/\\|?*".contains(*c)).collect();
        let words = words.trim().trim_end_matches('.');
        let new = format!("{words}{}", n.ending);
        let old = std::path::Path::new(&n.key).file_name()?.to_string_lossy().into_owned();
        (!words.is_empty() && new != old).then_some((n.key, new))
    }

    pub fn holding(&self) -> bool {
        self.hand.is_some()
    }

    /// The files in the hand, which another window gets: the hand is empty then.
    pub fn hand_over(&mut self, items: &[Item]) -> Vec<String> {
        let out = self.files(items);
        if !out.is_empty() {
            (self.hand, self.aimed) = (None, None);
        }
        out
    }

    /// The files in the hand. None while an app is among them, which is no file.
    fn files(&self, items: &[Item]) -> Vec<String> {
        let held: Vec<&Item> = items.iter().filter(|i| self.hand.is_some_and(|h| h.1) && self.chosen.contains(i.key)).collect();
        if held.iter().any(|i| i.app || i.key == crate::art::BIN) {
            return Vec::new();
        }
        held.iter().map(|i| i.key.to_string()).collect()
    }

    /// `band`: the box being drawn; `away`: the one that is a menu now.
    pub fn draw(&mut self, ui: &Ui, grid: &Grid, items: &[Item], band: Option<Rect>, away: impl Fn(usize) -> Option<f32>) -> Option<Did> {
        let mut did = None;
        let mut naming = self.naming.take();
        let at = ui.pointer.at;
        if let Some(b) = band {
            self.chosen = items.iter().filter(|i| touching(grid.rect(i.cell).grown(-12.0), b)).map(|i| i.key.to_string()).collect();
        } else if ui.pointer.pressed && at.is_some_and(|p| ui.over(Rect::around(p, 2.0, 2.0)) && !Self::hit(grid, items, p)) {
            self.chosen.clear();
        }
        if let (Some((from, moved)), Some(p)) = (&mut self.hand, at) {
            *moved |= (p.x - from.x).hypot(p.y - from.y) > 6.0;
        }
        let off = match (self.hand, at) {
            (Some((from, true)), Some(p)) => point(p.x - from.x, p.y - from.y),
            _ => point(0.0, 0.0),
        };
        // Those in the hand come last: over the others.
        let carried = |i: &Item| !i.locked && self.hand.is_some_and(|h| h.1) && self.chosen.contains(i.key);
        // Over a folder or the bin they go into it, and nobody makes room.
        let files = if self.hand.is_some_and(|h| h.1) { self.files(items) } else { Vec::new() };
        if !files.is_empty() {
            let under = items.iter().find(|i| at.is_some_and(|p| !self.chosen.contains(i.key) && {
                let c = grid.rect(i.cell).center();
                (p.x - c.x).abs() < 24.0 && (p.y - c.y).abs() < 30.0
            }));
            self.aimed = under.filter(|i| i.key == crate::art::BIN || std::path::Path::new(i.key).is_dir()).map(|i| i.key.to_string());
        }
        let into = self.aimed.clone().filter(|_| !files.is_empty());
        // Always plan from the original cells, so reversing a drag unwinds the preview.
        let preview = self.hand.and_then(|(from, moved)| {
            let to = at?;
            if !moved || into.is_some() { return None; }
            let slots: Vec<_> = items.iter().map(|i| (i.cell, carried(i), i.locked)).collect();
            Some(grid.insert(&slots, grid.nearest(from), grid.nearest(to)))
        });
        let mut order: Vec<usize> = (0..items.len()).collect();
        order.sort_by_key(|i| carried(&items[*i]));
        let (mut pressed, mut let_go) = (None, false);
        for n in order {
            let item = &items[n];
            let face = away(n);
            let opacity = face.unwrap_or(1.0);
            let up = carried(item);
            let cell = preview.as_ref().filter(|_| !up).map_or(item.cell, |cells| cells[n]);
            let home = grid.rect(cell);
            let id = id(("desk-icon", item.key));
            let goal = if up { point(home.x + off.x, home.y + off.y) } else { point(home.x, home.y) };
            let quick = if up { 0.05 } else { 0.36 };
            let r = Rect::new(ui.spring(id, 0, goal.x, quick, 0.84), ui.spring(id, 1, goal.y, quick, 0.84), home.w, home.h);
            // The menu covers its source while open. Once it retreats, the icon is
            // immediately reachable, even while the last frames still draw its face.
            let touch = ui.touch(id, r.grown(-3.0));
            let on = ui.spring(id, 2, if self.chosen.contains(item.key) { 1.0 } else { 0.0 }, 0.16, 1.0).clamp(0.0, 1.0) * opacity;
            // It reaches under the second line of a long name.
            let two = ui.paint.halves(&item.entry.name, r.w - 14.0, 12.5, Weight::Medium).is_some();
            let plate = r.grown(-3.0);
            let plate = Rect { h: plate.h + if two { 8.0 } else { 0.0 }, ..plate };
            ui.paint.plate(plate, 18.0, faded(white(0.14), touch.wash.max(on)));
            ui.paint.plate(plate, 18.0, faded(ui.ink.accent, 0.26 * on));
            ui.paint.ring(plate, 18.0, 1.0, faded(white(0.34), on));
            let aimed = ui.spring(id, 7, if self.aimed.as_deref() == Some(item.key) { 1.0 } else { 0.0 }, 0.18, 1.0).clamp(0.0, 1.0);
            if aimed > 0.01 {
                ui.paint.plate(plate, 18.0, faded(ui.ink.accent, 0.4 * aimed));
                ui.paint.ring(plate, 18.0, 1.5, faded(white(0.8), aimed));
            }
            if face.is_none() {
                let size = tidy(item.entry, grid.px) * (1.0 + 0.04 * touch.wash - 0.07 * touch.flex());
                if let Some(icon) = item.entry.icon.on(ui) {
                    ui.paint.image(Rect::around(point(r.center().x, r.y + 8.0 + grid.px / 2.0), size, size), &icon, if up { 0.85 } else { 1.0 });
                }
            }
            let area = Rect::new(r.x, r.bottom() - 33.0, r.w, LABEL);
            let words = Rect::new(area.x + 7.0, area.y + 3.0, area.w - 14.0, 20.0);
            // Its menu goes back into the icon first: the field would lie under it on its way.
            let there = naming.as_ref().is_some_and(|n| n.key == item.key);
            // It is there to the eye after a quarter of a second, whatever its springs still do.
            let landed = ui.spring(id, 9, if there { 1.0 } else { 0.0 }, 0.4, 1.0) > 0.9;
            let shown = ui.spring(id, 8, if there && (landed || face.is_none()) { 1.0 } else { 0.0 }, 0.1, 1.0).clamp(0.0, 1.0);
            let typing = naming.as_mut().filter(|n| n.key == item.key && shown > 0.01);
            let types = typing.is_some();
            if let Some(n) = typing {
                let size = 12.5;
                let wide = (ui.paint.width(&n.field.words(), size, Weight::Medium) + 26.0).clamp(area.w - 6.0, 240.0);
                let well = Rect::around(area.center(), wide, 22.0);
                n.place = well;
                let under = if ui.white() { black(0.42) } else { white(0.82) };
                ui.paint.plate(well, 8.0, faded(under, shown));
                ui.paint.ring(well, 8.0, 1.0, faded(ui.ink.accent, 0.9 * shown));
                let inside = Rect::new(well.x + 10.0, well.y, well.w - 20.0, well.h);
                n.field.mouse(ui, well, inside, size, Side::Middle);
                n.field.draw(ui, inside, size, Side::Middle, "");
            } else if !two && crate::menu::slide(ui, id, words, &item.entry.name, 12.5, Weight::Medium, WHITE, touch.hover && !up && face.is_none()) {
                // Moving text is drawn directly through the clipped label area.
            } else if let Some(bitmap) = self.labels.get(&item.entry.name) {
                ui.paint.image(area, bitmap, opacity);
            } else {
                label(ui, item, area, opacity);
            }
            if types && naming.as_ref().is_some_and(|n| ui.over(n.place)) {
                continue;
            }
            if touch.held && ui.pointer.pressed {
                pressed = Some(item.key.to_string());
            }
            if ui.pointer.menu && touch.hover {
                did = Some(Did::Menu(n));
                pressed = Some(item.key.to_string());
            }
            if ui.holds(id) && ui.pointer.released {
                let_go = true;
                if touch.clicked && !self.hand.is_some_and(|h| h.1) {
                    let twice = self.last.take().is_some_and(|(k, t)| k == item.key && t.elapsed().as_secs_f32() < TWICE);
                    if twice {
                        did = Some(Did::Open(item.key.to_string()));
                    } else {
                        self.last = Some((item.key.to_string(), Instant::now()));
                    }
                }
            }
        }
        if let (Some(k), Some(p)) = (pressed, at) {
            if !self.chosen.contains(&k) {
                self.chosen = HashSet::from([k.clone()]);
            }
            if ui.pointer.down && !items.iter().any(|i| i.locked && i.key == k) {
                self.hand = Some((p, false));
            }
        }

        if let_go || (self.hand.is_some() && !ui.pointer.down) {
            self.hand = None;
            if let Some(to) = into {
                (self.aimed, self.last) = (None, None);
                did = Some(Did::Into(to, files));
                ui.go_on(true);
            }
            if let Some(cells) = preview {
                self.last = None;
                let changes: Vec<_> = items.iter().zip(cells).filter(|(i, cell)| i.cell != *cell)
                    .map(|(i, (col, row))| Placed { key: i.key.to_string(), app: i.app, col, row }).collect();
                if !changes.is_empty() {
                    did = Some(Did::Moved(changes));
                }
                ui.go_on(true);
            }
        }
        self.naming = naming;
        did
    }

}

impl Grid {
    /// Move a selection as one block. Slide neighbours into the vacated spaces,
    /// stopping at gaps so a separate group across the desktop stays put.
    fn insert(&self, items: &[((i32, i32), bool, bool)], from: (i32, i32), to: (i32, i32)) -> Vec<(i32, i32)> {
        let index = |(x, y)| (x * self.rows + y) as usize;
        let mut out: Vec<_> = items.iter().map(|i| i.0).collect();
        let mut slots = vec![None; (self.rows * self.cols) as usize];
        let mut group = Vec::new();
        let mut first = 0;
        for (i, &(cell, selected, locked)) in items.iter().enumerate() {
            if locked {
                first = 1;
            } else if selected {
                group.push(i);
            } else {
                slots[index(cell)] = Some(i);
            }
        }
        if group.is_empty() || to == from || items.len() > slots.len() {
            return out;
        }
        group.sort_by_key(|&i| out[i]);
        let anchor = group.iter().position(|&i| out[i] == from).unwrap_or(0);
        let start = index(to).saturating_sub(anchor).clamp(first, slots.len() - group.len());
        let end = start + group.len();
        let mut displaced = Vec::new();
        for slot in &mut slots[start..end] {
            if let Some(i) = slot.take() { displaced.push(i); }
        }
        let mut left = start;
        let mut right = end;
        // Take one free slot per displaced icon on the side of the original selection.
        for _ in 0..displaced.len() {
            let before = (first..left).rev().find(|&j| slots[j].is_none());
            let after = (right..slots.len()).find(|&j| slots[j].is_none());
            if let Some(j) = before.filter(|_| from < to || after.is_none()) {
                left = j;
            } else if let Some(j) = after {
                right = j + 1;
            }
        }
        let neighbours = slots[left..start].iter().flatten().copied().chain(displaced)
            .chain(slots[end..right].iter().flatten().copied());
        let cell = |j: usize| (j as i32 / self.rows, j as i32 % self.rows);
        for (i, j) in neighbours.zip((left..start).chain(end..right)).chain(group.into_iter().zip(start..end)) {
            out[i] = cell(j);
        }
        out
    }
}

/// What can be done with one of them.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Pick {
    Open,
    With,
    Pin,
    Remove,
    Folder,
    Path,
    Cut,
    Copy,
    Rename,
    Delete,
    Empty,
    /// Opens the ways to pack, or to extract.
    Zips(bool),
    Shell(u32),
    More,
}

/// `archives`: whether all that the menu is about can be taken apart.
pub fn rows<'a>(item: &Item, pinned: bool, archives: bool, actions: &'a [menu::model::Entry]) -> List<'a, Pick> {
    // What Windows and other programs add, but for what is here already.
    let ours = ["open", "copyaspath", "rename", "delete", "cut", "copy", "link", "paste", "pastelink", "empty", "opencontaining", "explore", "opennewwindow", "opennewtab", "opennewprocess"];
    let theirs = actions
        .iter()
        .filter(|e| e.kind == menu::model::Kind::Command && !e.label.is_empty() && e.id != 0 && !e.label.eq_ignore_ascii_case("Open"))
        .filter(|e| !ours.contains(&e.verb.to_ascii_lowercase().as_str()) && !e.label.to_lowercase().starts_with("copy as path"))
        // Packing and extracting have rows of their own.
        .filter(|e| item.app || !["extract", "compress"].iter().any(|s| e.label.to_lowercase().starts_with(s)))
        .map(|e| Act { icon: crate::commands::glyph(e).filter(|g| !matches!(g, Icon::Pen | Icon::Clipboard | Icon::Folder | Icon::Open | Icon::Grid | Icon::Trash | Icon::Dots)), red: false, ..act(Icon::Dots, &e.label, Pick::Shell(e.id)) }.on(e.enabled))
        .take(4);
    let more = [act(Icon::Dots, "Show more options", Pick::More).more()];
    let open = act(Icon::Open, "Open", Pick::Open);
    if item.app {
        let pin = act(Icon::Pin, if pinned { "Unpin from home" } else { "Pin to home" }, Pick::Pin);
        List::default().and([open]).and([pin, act(Icon::Close, "Remove from desktop", Pick::Remove)]).and(theirs).and(more)
    } else if item.key == crate::art::BIN {
        List::default().and([open]).and(theirs).and(more).and([act(Icon::Trash, "Empty Recycle Bin", Pick::Empty)])
    } else {
        // Programs and folders open by themselves.
        let with = std::path::Path::new(item.key).extension().is_some_and(|e| !["lnk", "url", "exe"].contains(&e.to_string_lossy().to_ascii_lowercase().as_str()));
        List::new([act(Icon::Scissors, "Cut", Pick::Cut), act(Icon::Clipboard, "Copy", Pick::Copy), act(Icon::Pen, "Rename", Pick::Rename)])
            .and([Some(open), with.then(|| act(Icon::Grid, "Open with", Pick::With).more()), Some(act(Icon::Folder, "Show in folder", Pick::Folder))].into_iter().flatten())
            .and({
                let (icon, name) = zip::row(archives);
                [act(Icon::Link, "Copy as path", Pick::Path), act(icon, name, Pick::Zips(archives)).more()]
            })
            .and(theirs)
            .and(more)
            .and([act(Icon::Trash, "Delete", Pick::Delete)])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nothing_lies_on_anything_else() {
        let g = Grid::new(1, (0.0, 1920.0), (0.0, 990.0));
        let mut taken = HashSet::new();
        for _ in 0..(g.rows * g.cols) {
            assert!(taken.insert(g.free((3, 2), &taken)));
        }
    }

    #[test]
    fn inserting_shifts_neighbours_but_never_the_locked_bin() {
        let g = Grid::new(1, (0.0, 1920.0), (0.0, 990.0));
        let mut items: Vec<_> = (0..6).map(|i| ((0, i), i == 1, i == 0)).collect();
        assert_eq!(g.insert(&items, (0, 1), (0, 4)), [(0,0), (0,4), (0,1), (0,2), (0,3), (0,5)]);
        items[1].1 = false;
        items[3].1 = true;
        items[4].1 = true;
        assert_eq!(g.insert(&items, (0, 4), (0, 0)), [(0,0), (0,3), (0,4), (0,1), (0,2), (0,5)]);
        assert_eq!(g.insert(&items, (0, 4), (3, 5)), [(0,0), (0,1), (0,2), (3,4), (3,5), (0,5)]);
    }

    #[test]
    fn all_small_group_drops_are_collision_free() {
        let g = Grid { x: 0.0, y: EDGE, w: 1.0, h: 1.0, px: 1.0, rows: 4, cols: 2 };
        let cell = |i| (i / 4, i % 4);
        for mask in 1..128 {
            let mut items = vec![(cell(0), false, true)];
            items.extend((1..8).map(|i| (cell(i), mask & (1 << (i - 1)) != 0, false)));
            let from = items.iter().find(|i| i.1).unwrap().0;
            for to in 0..8 {
                let out = g.insert(&items, from, cell(to));
                assert_eq!(out[0], cell(0));
                assert_eq!(out.into_iter().collect::<HashSet<_>>().len(), items.len());
            }
        }
    }

    #[test]
    fn a_point_finds_its_cell() {
        let g = Grid::new(1, (0.0, 1920.0), (0.0, 990.0));
        assert_eq!(g.nearest(g.rect((4, 5)).center()), (4, 5));
        assert_eq!(g.nearest(point(-50.0, 9000.0)), (0, g.rows - 1));
    }
}

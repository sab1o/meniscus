//! Windows supplies command data. Meniscus lays out and draws each level: a pane that grows out of the
//! row it belongs to and lies over the menu that row is in.
use crate::scene::Asked;
use menu::model::{Entry, Kind};
use render::glass::Canvas;
use ui::ink::faded;
use ui::list::{self, ROW, grow, head, line, named};
use ui::{Icon, Id, Point, Rect, Side, Ui, Weight, id};
use windows::Win32::Graphics::Direct2D::ID2D1Bitmap1;

const W: f32 = 304.0;
const PAD: f32 = ui::popup::PAD;
/// How much wider each level is than the one below it.
const WIDER: f32 = 8.0;
/// The row it came out of, with the line below it.
const HEAD: f32 = ROW + list::LINE;
/// The pointer rests on a row this long before it grows, and beside a level before that one goes back.
const REST: (f32, f32) = (0.2, 0.14);

struct Row {
    source: usize,
    entry: Entry,
    icon: Option<ID2D1Bitmap1>,
    glyph: Option<Icon>,
    y: f32,
}

struct Level {
    /// The row it is the inside of, and where that lies.
    icon: Option<Icon>,
    picture: Option<ID2D1Bitmap1>,
    name: String,
    from: Rect,
    to: Rect,
    rows: Vec<Row>,
    /// Windows is still putting its menu together.
    waits: bool,
    scroll: f32,
    max: f32,
    parent: Option<usize>,
    /// The serial number of that one.
    of: usize,
    serial: usize,
    /// Its menu is gone: it goes at once.
    goes: bool,
}

/// Whether the short menu has this already, by what the command is called among programs, else by name.
fn repeats(e: &Entry, short: &[String]) -> bool {
    let label = e.label.to_lowercase();
    let same = match e.verb.to_ascii_lowercase().as_str() {
        "open" => "open",
        "openas" | "openwith" => "open with",
        "cut" => "cut",
        "copy" => "copy",
        "copyaspath" => "copy as path",
        "delete" => "delete",
        "rename" => "rename",
        "properties" => "properties",
        "runas" => "run as administrator",
        "meniscus:extract" => "extract",
        _ if label.starts_with("compress to") => "compress",
        _ => label.trim_end_matches('\u{2026}'),
    };
    // "Extract here" is our "Extract".
    // Opening it is what "Play" and the like do.
    let opens = same == "open" && short.iter().any(|s| matches!(s.as_str(), "play" | "run" | "mount" | "install"));
    opens || short.iter().any(|s| s.trim_end_matches('\u{2026}') == same || same == "extract" && s.starts_with("extract"))
}

pub fn glyph(e: &Entry) -> Option<Icon> {
    if e.checked { return Some(Icon::Check); }
    let name = e.label.to_lowercase();
    Some(match e.verb.to_ascii_lowercase().as_str() {
        "open" => Icon::Open,
        "meniscus:files" => Icon::Folder,
        "meniscus:pack" => Icon::Zip,
        "meniscus:here" => Icon::Down,
        "meniscus:folder" => Icon::Folder,
        "meniscus:packto" | "meniscus:outto" => Icon::Open,
        "meniscus:view" => Icon::Windowed,
        "meniscus:play" => Icon::Play,
        "meniscus:note" => Icon::Pen,
        "copy" | "paste" => Icon::Clipboard,
        "copypath" | "copyaspath" => Icon::Link,
        "cut" => Icon::Scissors,
        "delete" | "empty" | "emptyrecyclebin" => Icon::Trash,
        "rename" | "edit" | "personalize" => Icon::Pen,
        "properties" => Icon::Gear,
        "pintohome" | "unpinfromhome" | "pintoquickaccess" | "unpinfromquickaccess" => Icon::Pin,
        "pintostartscreen" | "unpinfromstartscreen" | "startpin" | "startunpin" => Icon::Windows,
        "taskbarpin" | "taskbarunpin" => Icon::Dock,
        "refresh" => Icon::Refresh,
        "new" | "link" => Icon::Add,
        "print" => Icon::List,
        "play" => Icon::Play,
        "runas" | "runasuser" => Icon::Person,
        "openas" | "openwith" => Icon::Grid,
        "opencontaining" | "openfilelocation" | "explore" => Icon::Folder,
        "sendto" | "modernsharing" => Icon::Share,
        "previousversions" => Icon::Recent,
        _ if name.contains("quick access") => Icon::Pin,
        _ if name.contains("to taskbar") || name.contains("from taskbar") => Icon::Dock,
        _ if name.contains("to start") || name.contains("from start") => Icon::Windows,
        _ if name.contains("empty recycle") || name.starts_with("uninstall") => Icon::Trash,
        _ if name.contains("favorites") => Icon::Heart,
        _ if name.contains("previous versions") => Icon::Recent,
        _ if name.contains("copy as path") => Icon::Link,
        _ if name.starts_with("open file location") => Icon::Folder,
        _ if name.starts_with("open new window") => Icon::Add,
        _ if name.starts_with("create shortcut") => Icon::Reveal,
        _ if name.starts_with("share") || name.starts_with("send to") => Icon::Share,
        _ if name.starts_with("give access") => Icon::Person,
        _ if name.starts_with("extract") || name.starts_with("open archive") => Icon::Folder,
        _ if name.starts_with("test archive") => Icon::Check,
        _ if name.starts_with("add to") => Icon::Add,
        _ if name.starts_with("compress") => Icon::Zip,
        _ if name.starts_with("open with") || name.starts_with("choose another") => Icon::Grid,
        _ if name.starts_with("open git") || name.contains("terminal") => Icon::Keyboard,
        _ if e.kind == Kind::Submenu => Icon::Folder,
        _ => return None,
    })
}

impl Level {
    fn key(&self) -> Id {
        id(("extra-level", self.serial))
    }

    /// Takes its rows in and finds its place: its head on the row it came out of, as far as the screen
    /// allows.
    fn fill(&mut self, ui: &Ui, entries: Vec<Entry>, floor: f32, short: &[String]) {
        self.waits = false;
        let mut y = 0.0;
        let mut gap = false;
        for (source, mut e) in entries.into_iter().enumerate() {
            if e.kind == Kind::Separator {
                gap = !self.rows.is_empty();
                continue;
            }
            if e.label.trim().is_empty() {
                if e.verb.is_empty() {
                    continue;
                }
                e.label = e.verb.clone();
            }
            if ["explore", "opencontaining", "openfilelocation"].iter().any(|v| e.verb.eq_ignore_ascii_case(v)) {
                e.label = "Show in folder".into();
            }
            // What "Send to" does, and Windows' own extraction, show Windows' progress window.
            let words = e.label.to_lowercase();
            if e.verb.eq_ignore_ascii_case("sendto") || words.starts_with("send to") {
                continue;
            }
            if words.starts_with("extract all") {
                e.verb = "meniscus:extract".into();
                e.label = "Extract".into();
            }
            // Lines that would stand alone go with it: one is drawn only before the next row.
            if repeats(&e, short) {
                continue;
            }
            if std::mem::take(&mut gap) {
                y += list::LINE;
            }
            // As wide as its longest name.
            self.to.w = self.to.w.max(list::room(ui, &e.label) + 44.0 + 32.0 + 2.0 * PAD).min(list::MOST + 20.0);
            let icon = e.bitmap.take().and_then(|(w, h, b)| ui.paint.picture(w, h, &b).ok());
            // Two rows never wear the same drawing: the later one goes without.
            let drawn = glyph(&e).filter(|g| *g == Icon::Check || !self.rows.iter().any(|r| r.glyph == Some(*g)));
            self.rows.push(Row { source, glyph: drawn, entry: e, icon, y });
            y += ROW;
        }
        self.place(ui, y.max(ROW), floor);
    }

    fn place(&mut self, ui: &Ui, rows: f32, floor: f32) {
        let full = rows + HEAD + 2.0 * PAD;
        let h = full.min((floor - 24.0).max(160.0));
        self.max = full - h;
        let w = self.to.w;
        let x = self.to.x.clamp(8.0, (ui.board.bounds().w - w - 8.0).max(8.0));
        let y = (self.from.center().y - PAD - ROW / 2.0).min(floor - h).max(12.0);
        self.to = Rect::new(x, y, w, h);
    }
}

#[derive(Default)]
pub struct Commands {
    /// What the short menu it grew out of already says, in small letters: not said again.
    pub short: Vec<String>,
    /// What the last command is called among programs, as `rename`.
    pub verb: String,
    pub gn: u64,
    at: Point,
    floor: f32,
    levels: Vec<Level>,
    /// On their way back into their rows.
    gone: Vec<Level>,
    pending: Option<(usize, usize, usize)>,
    serial: usize,
    hover: Option<(usize, usize, f32)>,
    /// The row that was just gone back to: it grows again once the pointer has left it.
    mute: Option<(usize, usize)>,
    /// Something opened, closed or scrolled under the pointer: where the pointer was then. Until it
    /// moves from there, only clicks count; else menus would open one another by themselves.
    under: Under,
    leave: list::Leave,
}

#[derive(Default, Clone, Copy, PartialEq, Debug)]
enum Under {
    #[default]
    Moved,
    Fresh,
    At(Point),
}

impl Under {
    fn next(self, at: Option<Point>) -> Self {
        match (self, at) {
            (Self::Fresh, Some(p)) => Self::At(p),
            (Self::At(a), Some(p)) if (a.x - p.x).hypot(a.y - p.y) > 4.0 => Self::Moved,
            (same, _) => same,
        }
    }
}

impl Commands {
    /// Grows out of `row`, which says `name`. `at`: where the user asked for it.
    pub fn begin(&mut self, ui: &Ui, gn: u64, at: Point, row: Rect, name: &str, floor: f32) {
        self.close();
        (self.gn, self.at, self.floor) = (gn, at, floor);
        self.serial += 1;
        // One that is still on its way back into this very row goes: there are no two of them.
        self.gone.retain(|l| l.parent.is_some() || l.from != row);
        let w = W.max(row.w + 2.0 * PAD + WIDER);
        // Its icon stays where it was.
        let to = Rect::new(row.x - PAD, 0.0, w, 0.0);
        let mut l = Level { icon: Some(Icon::Dots), picture: None, name: name.into(), from: row, to, rows: Vec::new(), waits: true, scroll: 0.0, max: 0.0, parent: None, of: 0, serial: self.serial, goes: false };
        l.place(ui, ROW, floor);
        self.levels.push(l);
    }

    /// The icon of the row it grew out of.
    pub fn wears(&mut self, icon: Icon) {
        if let Some(l) = self.levels.first_mut() {
            l.icon = Some(icon);
        }
    }

    pub fn set(&mut self, ui: &Ui, entries: Vec<Entry>) {
        self.under = Under::Fresh;
        if let Some(l) = self.levels.first_mut() {
            l.fill(ui, entries, self.floor, &self.short);
        }
    }

    pub fn sub(&mut self, ui: &Ui, gn: u64, serial: usize, entries: Vec<Entry>) {
        let Some((level, index, request)) = self.pending else { return };
        if gn != self.gn || request != serial {
            return;
        }
        self.pending = None;
        self.under = Under::Fresh;
        let p = &self.levels[level];
        let r = &p.rows[index];
        let from = Rect::new(p.to.x + PAD, p.to.y + PAD + HEAD + r.y - p.scroll, p.to.w - 2.0 * PAD, ROW);
        let to = Rect::new(p.to.x - WIDER / 2.0, 0.0, p.to.w + WIDER, 0.0);
        let of = p.serial;
        let mut l = Level { icon: r.glyph, picture: r.icon.clone(), name: r.entry.label.clone(), from, to, rows: Vec::new(), waits: false, scroll: 0.0, max: 0.0, parent: Some(index), of, serial, goes: false };
        l.fill(ui, entries, self.floor, &[]);
        self.levels.push(l);
    }

    pub fn is_open(&self) -> bool {
        !self.levels.is_empty()
    }

    pub fn shown(&self) -> bool {
        self.is_open() || !self.gone.is_empty()
    }

    /// The topmost level at a point.
    pub fn over(&self, p: Point) -> Option<Rect> {
        self.levels.iter().rev().map(|l| l.to).find(|r| inside(*r, p))
    }

    pub fn rects(&self) -> Vec<Rect> {
        self.levels.iter().map(|l| l.to).collect()
    }

    pub fn wheel(&mut self, p: Option<Point>, delta: f32) {
        if let Some(i) = self.levels.iter().rposition(|l| p.is_some_and(|p| inside(l.to, p))) {
            self.only(i + 1);
            let l = &mut self.levels[i];
            l.scroll = (l.scroll - delta * ROW * 2.0).clamp(0.0, l.max);
        }
    }

    /// The levels above the first `n` go back into their rows.
    fn only(&mut self, n: usize) {
        self.under = Under::Fresh;
        self.gone.extend(self.levels.drain(n.min(self.levels.len())..).rev());
        self.pending = None;
        self.hover = None;
    }

    /// The menu it lies on closes too.
    pub fn leave(&mut self) {
        self.close();
        self.gone.iter_mut().for_each(|l| l.goes = true);
    }

    pub fn close(&mut self) {
        self.only(0);
        self.mute = None;
    }

    /// One level back. False when there was none.
    pub fn back(&mut self) -> bool {
        let n = self.levels.len();
        if let (Some(i), true) = (self.levels.last().and_then(|l| l.parent), n > 1) {
            self.mute = Some((n - 2, i));
        }
        self.only(n.saturating_sub(1));
        n > 0
    }

    /// Draws all of it over `below`, the menu it stands on, with the corner that one has.
    pub fn draw(&mut self, ui: &Ui, below: Option<(Rect, f32)>, wall: Option<&Canvas>) -> Option<Asked> {
        self.under = self.under.next(ui.pointer.at);
        for l in &self.levels {
            // Noted, so that a move from one to another counts.
            let _ = ui.over(l.to);
        }
        let active = ui.pointer.at.and_then(|p| self.levels.iter().rposition(|l| inside(l.to, p)));
        let (mut hit, mut picked, mut back) = (None, None, None);
        // The rows that are without their words, as those are on their way.
        let lent: Vec<(usize, usize)> = self.levels.iter().chain(&self.gone).filter_map(|l| Some((l.of, l.parent?))).collect();
        for (depth, l) in self.levels.iter().enumerate() {
            if l.parent.is_none() {
                ui.lend(l.from);
            }
            let Some(g) = grow(ui, l.key(), l.from, l.to, true) else { continue };
            match depth.checked_sub(1).map(|d| &self.levels[d]) {
                Some(p) => g.veil(ui, p.to, list::ROUND),
                None => {
                    if let Some((r, round)) = below {
                        g.veil(ui, r, round);
                    }
                }
            }
            let lit = self.levels.get(depth + 1).and_then(|n| n.parent);
            let (on, clicked) = level(ui, l, g, wall, active == Some(depth), lit, &lent);
            match on {
                Some(None) if clicked => back = Some(depth),
                Some(Some(i)) => {
                    hit = Some((depth, i, clicked));
                    let e = &l.rows[i].entry;
                    if clicked && e.kind != Kind::Submenu {
                        picked = Some((e.id, e.verb.clone()));
                    }
                }
                _ => {}
            }
        }
        self.gone.retain_mut(|l| {
            l.goes |= below.is_none();
            if l.parent.is_none() {
                ui.lend(l.from);
            }
            let g = if l.goes { list::go(ui, l.key(), l.from, l.to) } else { grow(ui, l.key(), l.from, l.to, false) };
            match g {
                Some(g) => _ = level(ui, l, g, wall, false, None, &lent),
                // For this frame its row has no words of its own yet.
                None if !l.goes => _ = head(ui, l.key().with("head"), l.from, l.icon, l.picture.as_ref(), &l.name, less(&l.name).filter(|_| l.parent.is_none()), 0.0, 1.0, false),
                None => {}
            }
            g.is_some()
        });
        if let Some(depth) = back {
            self.only(depth + 1);
            self.back();
            ui.go_on(true);
            return None;
        }
        if self.mute.is_some_and(|m| hit.is_none_or(|h| (h.0, h.1) != m)) {
            self.mute = None;
        }
        if let Some((id, verb)) = picked {
            self.verb = verb;
            return Some(if self.gn >= 1 << 63 { Asked::Desk(crate::deskmenu::Pick::Shell(id), self.at) } else { Asked::Command(self.gn, id) });
        }
        // Off all of them, or beside the top one: it goes back into its row, then the next one does.
        if self.under == Under::Moved && hit.is_none_or(|h| h.0 + 1 < self.levels.len()) && let Some(top) = self.levels.last().filter(|l| !l.waits).map(|l| l.to) {
            if self.leave.left(ui, top) {
                self.only(self.levels.len() - 1);
                // One after another, as long as the pointer stays away.
                self.under = Under::Moved;
                ui.go_on(true);
                return None;
            }
        }
        let Some((d, i, clicked)) = hit else {
            self.hover = None;
            return None;
        };
        let rested = self.hover.filter(|h| (h.0, h.1) == (d, i)).map_or(0.0, |h| h.2) + ui.dt();
        self.hover = Some((d, i, rested));
        let sub = self.levels[d].rows[i].entry.kind == Kind::Submenu;
        let open = self.levels.get(d + 1).is_some_and(|l| l.parent == Some(i)) || self.pending.is_some_and(|p| (p.0, p.1) == (d, i));
        if open || !sub && self.levels.len() <= d + 1 && self.pending.is_none() || self.mute == Some((d, i)) && !clicked {
            return None;
        }
        if self.under != Under::Moved && !clicked {
            return None;
        }
        if rested < if sub { REST.0 } else { REST.1 } && !clicked {
            ui.go_on(true);
            return None;
        }
        self.only(d + 1);
        ui.go_on(true);
        if !sub {
            return None;
        }
        self.serial += 1;
        self.pending = Some((d, i, self.serial));
        let row = &self.levels[d].rows[i];
        Some(Asked::Sub(self.gn, row.entry.submenu, row.source, self.serial))
    }
}

/// What the row that shows more says once it did.
fn less(name: &str) -> Option<&'static str> {
    match name {
        "Show more options" => Some("Show fewer options"),
        "More actions" => Some("Fewer actions"),
        _ => None,
    }
}

/// Draws one level. What the pointer is on, None within for its head, and whether it was clicked.
fn level(ui: &Ui, l: &Level, g: list::Grown, wall: Option<&Canvas>, live: bool, lit: Option<usize>, lent: &[(usize, usize)]) -> (Option<Option<usize>>, bool) {
    g.pane(ui, wall);
    let near = PAD * g.k.min(1.0);
    let top = Rect::new(g.r.x + near, g.r.y + near, g.r.w - 2.0 * near, ROW);
    let area = Rect::new(top.x, top.y + HEAD, top.w, (g.r.h - near - HEAD - PAD).max(0.0));
    let scroll = ui.spring(l.key(), 9, l.scroll, 0.18, 1.0);
    let came = ui.spring_from(l.key(), 10, 0.0, if l.waits { 0.0 } else { 1.0 }, 0.18, 1.0).clamp(0.0, 1.0);
    let (mut on, mut clicked) = (None, false);
    let t = head(ui, l.key().with("head"), top, l.icon, l.picture.as_ref(), &l.name, less(&l.name).filter(|_| l.parent.is_none()), g.k, g.head, live);
    if t.hover {
        (on, clicked) = (Some(None), t.clicked);
    }
    ui.paint.rounded(g.r, g.round(), g.seen, || {
        line(ui, top, top.bottom() + list::LINE / 2.0, g.k);
        if l.rows.is_empty() && !l.waits {
            ui.paint.text(area, "Nothing here", 14.0, Weight::Regular, Side::Middle, faded(ui.ink.second, came));
        }
        let rows = || ui.paint.dissolved(area, scroll, l.max - scroll, || {
            let mut last = 0.0;
            let plate = list::plate(ui, l.key(), Rect { y: area.y - scroll, ..area });
            for (i, row) in l.rows.iter().enumerate() {
                let e = &row.entry;
                let r = Rect::new(area.x, area.y + row.y - scroll, area.w, ROW);
                let apart_by = row.y > last;
                last = row.y + ROW;
                if r.bottom() < area.y || r.y > area.bottom() {
                    continue;
                }
                if apart_by {
                    line(ui, area, r.y - list::LINE / 2.0, came);
                }
                let k = id(("extra-row", l.serial, i));
                let sub = e.kind == Kind::Submenu;
                let can = e.enabled && (sub || e.id > 0);
                let t = if can && live && !l.waits && ui.over(area) { ui.touch(k, r) } else { Default::default() };
                if t.hover || lit == Some(i) && !ui.over(area) {
                    plate.on(list::lies(r));
                }
                if t.hover {
                    (on, clicked) = (Some(Some(i)), t.clicked);
                }
                if lent.contains(&(l.serial, i)) {
                    continue;
                }
                let red = row.glyph == Some(Icon::Trash);
                let ink = faded(if !can { ui.ink.third } else if red { ui.ink.warn } else { ui.ink.text }, came);
                let p = ui::point(r.x + list::ICON, r.center().y);
                if let Some(icon) = row.icon.as_ref().filter(|_| !e.checked) {
                    ui.paint.image(Rect::around(p, 18.0, 18.0), icon, came);
                } else if let Some(icon) = row.glyph {
                    ui.paint.icon(p, icon, list::PX, ink, t.t);
                }
                let right = if sub {
                    32.0
                } else if e.shortcut.is_empty() {
                    12.0
                } else {
                    74.0
                };
                named(ui, k, Rect::new(r.x + list::WORDS, r.y, r.w - list::WORDS - right, ROW), &e.label, ink, t.hover);
                if sub {
                    ui.paint.icon(ui::point(r.right() - 18.0, p.y), Icon::Right, 12.0, faded(ui.ink.third, came), 0.0);
                } else if !e.shortcut.is_empty() {
                    ui.paint.text(Rect::new(r.x, r.y, r.w - 12.0, ROW), &e.shortcut, 12.0, Weight::Regular, Side::Right, faded(ui.ink.second, came));
                }
            }
        });
        g.rows(ui, rows);
    });
    if l.max > 0.0 {
        let height = area.h * area.h / (area.h + l.max);
        ui.paint.plate(Rect::new(area.right() + 3.0, area.y + (area.h - height) * scroll / l.max, 3.0, height), 1.5, faded(ui.ink.third, g.seen));
    }
    (on, clicked)
}

fn inside(r: Rect, p: Point) -> bool {
    p.x >= r.x && p.x < r.right() && p.y >= r.y && p.y < r.bottom()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pointer_that_lies_still_opens_nothing() {
        let p = |x: f32| Some(ui::point(x, 10.0));
        let mut u = Under::Fresh;
        for _ in 0..50 {
            u = u.next(p(10.0));
        }
        assert_ne!(u, Under::Moved);
        assert_ne!(u.next(p(12.0)), Under::Moved);
        assert_eq!(u.next(p(16.0)).next(p(16.0)), Under::Moved);
        assert_eq!(Under::Moved.next(None), Under::Moved);
    }
}

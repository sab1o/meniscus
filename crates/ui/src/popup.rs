//! The one menu of every window: it grows out of the place that was clicked or out of its button, a
//! row with more behind it grows into a pane that lies over it, and all of it goes back the way it
//! came. The menu of the desktop has the same parts.

use crate::list::{self, Did, Leave, List, Look, go, grow, head, line};
use crate::controls::{Finder, finder, scrolled};
use crate::panel::{Panel, corner};
use crate::{Icon, Id, Point, Rect, Ui, Weight, id};
use render::glass::Canvas;
use std::hash::{Hash, Hasher};
use std::rc::Rc;
use windows::Win32::UI::Input::KeyboardAndMouse::{VIRTUAL_KEY, VK_DOWN, VK_ESCAPE, VK_LEFT, VK_RETURN, VK_RIGHT, VK_UP};

/// From the edge of a menu to its rows.
pub const PAD: f32 = 8.0;
/// How much wider a pane is than the menu it lies on.
pub const WIDER: f32 = 10.0;
/// The row it came out of, with the line below it.
const HEAD: f32 = list::ROW + list::LINE;
/// No menu comes closer to the edge of its window.
const EDGE: f32 = 12.0;
/// The pointer rests on a row this long before it grows into its pane, so that it can cross rows on
/// its way; and beside an open pane before that one goes back.
const REST: (f32, f32) = (0.2, 0.14);

/// A pane over a menu, and the row it grows out of.
struct Beside<T> {
    of: T,
    icon: Option<Icon>,
    name: String,
    row: Rect,
    to: Rect,
    gone: bool,
}

/// The panes that grow out of the rows of one menu, one at a time.
pub struct Sides<T> {
    /// The row whose pane lies on the menu.
    open: Option<T>,
    /// The row that was just gone back to: it grows again once the pointer has left it.
    mute: Option<T>,
    /// How long the pointer has rested on what wants another one.
    rest: f32,
    leave: Leave,
    panes: Vec<Beside<T>>,
}

impl<T> Default for Sides<T> {
    fn default() -> Self {
        Self { open: None, mute: None, rest: 0.0, leave: Leave::default(), panes: Vec::new() }
    }
}

/// What the panes of a menu lie on: its place, its rows, and how low they may reach.
pub struct Under<'a, 'b, T> {
    pub place: Rect,
    pub rows: &'b List<'a, T>,
    pub floor: f32,
}

impl<T: Copy + PartialEq> Sides<T> {
    /// The row whose pane is open.
    pub fn of(&self) -> Option<T> {
        self.open
    }

    /// The row that keeps its light, as its pane is open.
    pub fn lit(&self) -> Option<T> {
        self.open.filter(|_| self.rest == 0.0)
    }

    pub fn turn(&mut self, to: Option<T>) {
        (self.open, self.rest) = (to, 0.0);
    }

    /// Goes back into the row, which stays a row until the pointer has left it.
    pub fn back(&mut self) {
        (self.mute, self.open, self.rest) = (self.open, None, 0.0);
    }

    /// What the open pane covers.
    pub fn cover(&self) -> Option<Rect> {
        self.panes.iter().find(|p| Some(p.of) == self.open).map(|p| p.to)
    }

    /// The pointer on the menu below. `over`: the row it is on; within, whether that row has a pane.
    pub fn feel(&mut self, ui: &Ui, over: Option<Option<T>>) {
        let calm = !ui.flat.get();
        if over.flatten().is_none_or(|t| Some(t) != self.mute) {
            self.mute = None;
        }
        // Off the menu, or on the pane over it: all stays as it is. While the menu still grows, rows
        // pass under the pointer that nobody chose.
        match over.filter(|_| calm) {
            Some(to) if to != self.open && (to.is_none() || to != self.mute) => {
                self.rest += ui.dt();
                ui.go_on(true);
                if self.rest > if to.is_none() { REST.1 } else { REST.0 } {
                    self.turn(to);
                }
            }
            _ => self.rest = 0.0,
        }
        if let Some(on) = self.cover().filter(|_| calm && over.is_none())
            && self.leave.left(ui, on)
        {
            self.turn(None);
        }
    }

    /// Where the pane of a row lies on the menu at `r`: its head on the row it is, as far as the
    /// window allows.
    pub fn place(r: Rect, row: Rect, rows: f32, wide: f32, floor: f32) -> Rect {
        let (w, h) = (r.w + WIDER, (rows + 2.0 * PAD + HEAD).min(floor - EDGE));
        let x = (r.x - WIDER / 2.0).clamp(8.0, (wide - w - 8.0).max(8.0));
        Rect::new(x, (row.y - PAD).min(floor - h).max(EDGE), w, h)
    }

    /// Draws the panes. `under`: the menu, while it is open. `wall`: what their glass bends where the
    /// window has nothing of its own behind them. What was picked on one of them.
    pub fn draw<'a>(&mut self, ui: &Ui, key: Id, wall: Option<&Canvas>, under: Option<Under<T>>, look: &Look<T>, rows: impl Fn(T) -> List<'a, T>) -> Option<T> {
        if let (Some(of), Some(u)) = (self.open, &under) {
            let row = u.rows.place(u.place.grown(-PAD), of).unwrap_or(u.place);
            let to = Self::place(u.place, row, rows(of).height(), ui.board.bounds().w, u.floor);
            match self.panes.iter_mut().find(|p| p.of == of) {
                Some(p) => (p.row, p.to) = (row, to),
                None => {
                    let (icon, name) = u.rows.acts().find(|a| a.what == of).map_or((None, String::new()), |a| (a.icon, a.name.to_string()));
                    self.panes.push(Beside { of, icon, name, row, to, gone: false });
                }
            }
        }
        let (mut picked, mut back) = (None, false);
        for (n, p) in self.panes.iter_mut().enumerate() {
            let below = under.as_ref().filter(|_| self.open == Some(p.of));
            let key = key.with(("side", p.name.as_str(), n * usize::from(p.name.is_empty())));
            let Some(g) = (if under.is_some() { grow(ui, key, p.row, p.to, below.is_some()) } else { go(ui, key, p.row, p.to) }) else {
                p.gone = true;
                if under.is_some() {
                    // For this frame the row has no words of its own yet.
                    head(ui, key.with("head"), p.row, p.icon, None, &p.name, None, 0.0, 1.0, false);
                }
                continue;
            };
            if let Some(u) = below {
                g.veil(ui, u.place, corner(u.place));
            }
            ui.lend(p.row);
            g.pane(ui, wall);
            let rows = rows(p.of);
            let inner = Rect::new(g.r.x + PAD, g.r.y + PAD, g.r.w - 2.0 * PAD, list::ROW);
            // As a row it has no edge of its own around it.
            let inner = Rect { x: inner.x - PAD * (1.0 - g.k), y: inner.y - PAD * (1.0 - g.k), w: inner.w + 2.0 * PAD * (1.0 - g.k), ..inner };
            let at = Rect { y: inner.bottom() + list::LINE, h: rows.height(), ..inner };
            let live = below.is_some() && look.live;
            back |= head(ui, key.with("head"), inner, p.icon, None, &p.name, None, g.k, g.head, live).clicked;
            ui.paint.rounded(g.r, g.round(), g.seen, || {
                line(ui, inner, inner.bottom() + list::LINE / 2.0, g.k);
                g.rows(ui, || picked = picked.or(rows.draw(ui, key.with("row"), at, &Look { live, lit: look.lit, image: look.image }).clicked));
            });
        }
        self.panes.retain(|p| !p.gone);
        if back {
            self.back();
            ui.go_on(true);
        }
        picked
    }
}

/// A menu that is too long for a glance has a field on top that says what is sought, and its first rows stay below that.
struct Long<T: 'static> {
    stays: List<'static, T>,
    all: List<'static, T>,
    words: String,
    says: Says,
}

/// Draws what is typed in that field. It belongs to whoever opened the menu, and is emptied once the finder says so.
pub type Says = Rc<dyn Fn(&Ui, Id, &Finder)>;

/// The field, what is between it and the rows, and how many of them are seen at once.
const FIELD: f32 = 38.0;
const BELOW: f32 = 6.0;
const ROWS: f32 = 7.0;

impl<T: Copy + PartialEq> Long<T> {
    /// From the top of the menu to its rows.
    fn top(&self) -> f32 {
        PAD + FIELD + BELOW + self.stays.height() + list::LINE
    }
}

/// Where the rows of a menu at `r` are seen.
fn view<T: Copy + PartialEq>(r: Rect, long: Option<&Long<T>>) -> Rect {
    let top = long.map_or(PAD, Long::top);
    Rect::new(r.x + PAD, r.y + top, r.w - 2.0 * PAD, (r.h - top - PAD).max(0.0))
}

/// What stands on a menu at `r`, its rows moved up by `up`. Also whether nothing is sought any more.
fn inside<T: Copy + PartialEq>(ui: &Ui, key: Id, r: Rect, long: Option<&Long<T>>, rows: &List<T>, up: f32, look: &Look<T>) -> (Did<T>, bool) {
    let seen = view(r, long);
    let at = Rect { y: seen.y - up, h: rows.height(), ..seen };
    let Some(long) = long else {
        let mut did = Did { clicked: None, over: None };
        let mut draw = || did = rows.draw(ui, key.with("row"), at, look);
        if at.h > seen.h + 0.5 { ui.paint.rounded(r, corner(r), 1.0, draw) } else { draw() }
        return (did, false);
    };
    let find = finder(ui, key.with("find"), Rect { y: r.y + PAD, h: FIELD, ..seen }, look.live && !long.words.is_empty(), false);
    (long.says)(ui, key.with("find"), &find);
    let stays = Rect { y: r.y + PAD + FIELD + BELOW, h: long.stays.height(), ..seen };
    let mut did = long.stays.draw(ui, key.with("stay"), stays, look);
    line(ui, seen, seen.y - list::LINE / 2.0, 1.0);
    // What is scrolled away does not feel the pointer.
    let look = Look { live: look.live && ui.over(seen), lit: look.lit, image: look.image };
    let mut other = Did { clicked: None, over: None };
    ui.paint.dissolved(seen, up, at.h - up - seen.h, || other = rows.draw(ui, key.with("row"), at, &look));
    if rows.acts().next().is_none() {
        ui.paint.text(Rect { h: list::ROW, ..seen }, "Nothing found", 14.0, Weight::Medium, crate::Side::Middle, ui.ink.second);
    }
    scrolled(ui, seen.grown(-4.0).shifted(6.0, 0.0), at.h - 8.0, up);
    (did.clicked, did.over) = (did.clicked.or(other.clicked), did.over.or(other.over));
    (did, find.stop)
}

/// One menu on its way back.
struct Gone<T: 'static> {
    /// Its button has said what was picked in it: that is what it turns into.
    told: bool,
    /// The button it belongs to, while it still does.
    of: Option<Id>,
    n: u64,
    panel: Panel<()>,
    rows: List<'static, T>,
    long: Option<Long<T>>,
    /// How far it was scrolled.
    up: f32,
    sides: Sides<T>,
}

pub struct Popup<T: 'static> {
    /// Each opened one is a new one: an older one may still be closing.
    n: u64,
    /// The button the open menu came out of, if any.
    of: Option<Id>,
    panel: Option<Panel<()>>,
    /// Those that are shown: of a long one what was found.
    rows: List<'static, T>,
    long: Option<Long<T>>,
    least: f32,
    sides: Sides<T>,
    gone: Vec<Gone<T>>,
    /// Where the pointer was as it opened: rows sweep past there that nobody chose.
    at: Option<Point>,
    /// Its button has yet to say what it looks like, for one frame at most.
    waits: bool,
    /// It was opened in this frame, by the click that would close it.
    fresh: bool,
    picked: Option<T>,
    /// The row the keys are on, and where the pointer was then: once it moves, it says what is lit.
    keys: Option<(T, Option<Point>)>,
    /// Something of another kind lies over it, which takes the pointer.
    pub covered: bool,
    /// It stays within this, where that is less than the window.
    pub room: Option<Rect>,
    scroll: f32,
    up: f32,
}

impl<T> Default for Popup<T> {
    fn default() -> Self {
        Self {
            n: 0,
            of: None,
            panel: None,
            rows: List::default(),
            long: None,
            least: 0.0,
            sides: Sides::default(),
            gone: Vec::new(),
            at: None,
            waits: false,
            fresh: false,
            picked: None,
            keys: None,
            covered: false,
            room: None,
            scroll: 0.0,
            up: 0.0,
        }
    }
}

type Side<'s, T> = &'s dyn Fn(T) -> Option<List<'static, T>>;

impl<T: Copy + PartialEq + 'static> Popup<T> {
    /// Opens where the pointer asked for it.
    pub fn ask(&mut self, ui: &Ui, at: Point, rows: List<'static, T>, least: f32) {
        self.open(ui, Rect::around(at, 14.0, 14.0), rows, least);
    }

    /// One too long for a glance, out of a button: `stays` on top, the others scroll, and `now` is in the middle of them.
    pub fn open_long(&mut self, ui: &Ui, from: Rect, stays: List<'static, T>, rows: List<'static, T>, now: T, says: Says) {
        self.open(ui, from, rows.sought(""), 0.0);
        self.long = Some(Long { stays, all: rows, words: String::new(), says });
        let to = self.home(ui, from, &|_| None);
        let seen = view(to, self.long.as_ref());
        let at = self.rows.place(Rect::new(0.0, 0.0, seen.w, 0.0), now).map_or(0.0, |r| r.center().y - seen.h / 2.0);
        self.scroll = at.clamp(0.0, (self.rows.height() - seen.h).max(0.0));
        self.up = self.scroll;
        let mut panel = Panel::new((), from, to);
        panel.dense = true;
        self.panel = Some(panel);
    }

    /// Whether it has a field: then what is typed goes there, but for the arrows, Return and Esc.
    pub fn seeks(&self) -> bool {
        self.is_open() && self.long.is_some()
    }

    /// What is typed in its field now: only what has that in its name is left, and Return takes the first.
    pub fn sought(&mut self, ui: &Ui, words: &str) {
        let Some(long) = self.long.as_mut().filter(|l| l.words != words) else { return };
        long.words = words.into();
        self.rows = long.all.sought(words);
        self.scroll = 0.0;
        let first = self.rows.acts().next().map(|a| a.what).filter(|_| !words.trim().is_empty());
        self.light(ui, first);
        ui.go_on(true);
    }

    /// Grows out of `from`, a button. `least`: how wide its rows are at least.
    pub fn open(&mut self, ui: &Ui, from: Rect, rows: List<'static, T>, least: f32) {
        let of = (from.w > 14.0 || from.h > 14.0).then(|| ui.source_id(from)).flatten();
        // The next page of the same one takes its place.
        if self.panel.as_ref().is_some_and(|p| of.is_some_and(|id| self.of == Some(id)) || p.home() == from) {
            (self.rows, self.long, self.keys, self.scroll, self.up) = (rows, None, None, 0.0, 0.0);
            self.sides.turn(None);
            return;
        }
        self.close();
        if let Some(id) = of {
            for g in &mut self.gone {
                if g.of == Some(id) {
                    g.panel.detach();
                    g.of = None;
                }
            }
        }
        self.n = self.gone.last().map_or(self.n, |g| g.n) + 1;
        self.long = None;
        (self.rows, self.least, self.sides, self.keys, self.picked, self.scroll, self.up) = (rows, least, Sides::default(), None, None, 0.0, 0.0);
        (self.at, self.fresh, self.covered, self.waits, self.of) = (ui.pointer.at, true, false, true, of);
        let to = self.home(ui, from, &|_| None);
        self.panel = Some(Panel::new((), from, to));
        ui.menued.set(true);
        ui.go_on(true);
    }

    pub fn close(&mut self) {
        if let Some(mut panel) = self.panel.take() {
            panel.turn(false, panel.home());
            self.gone.push(Gone { told: false, of: self.of.take(), n: self.n, panel, rows: std::mem::take(&mut self.rows), long: self.long.take(), up: self.up, sides: std::mem::take(&mut self.sides) });
        }
    }

    /// At once, as when the window goes.
    pub fn drop(&mut self) {
        (self.panel, self.of, self.gone) = (None, None, Vec::new());
    }

    pub fn is_open(&self) -> bool {
        self.panel.is_some()
    }

    /// Whether any of it is still to be seen.
    pub fn shown(&self) -> bool {
        self.is_open() || !self.gone.is_empty()
    }

    /// Where it is, while it is open.
    pub fn place(&self) -> Option<Rect> {
        self.panel.as_ref().map(Panel::cover)
    }

    /// Whether a point is on it or on a pane of it.
    pub fn covers(&self, p: Point) -> bool {
        let inside = |r: Rect| p.x >= r.x && p.x < r.right() && p.y >= r.y && p.y < r.bottom();
        self.place().is_some_and(inside) || self.is_open() && self.sides.cover().is_some_and(inside)
    }

    pub fn rows(&self) -> &List<'static, T> {
        &self.rows
    }

    /// Its rows as they are now: what is chosen may have changed under it.
    pub fn set(&mut self, rows: List<'static, T>) {
        if self.is_open() {
            self.rows = rows;
        }
    }

    /// The row the keys are on.
    pub fn light(&mut self, ui: &Ui, row: Option<T>) {
        self.keys = row.map(|r| (r, ui.pointer.at));
    }

    /// Opens the pane of a row, as the pointer on it does.
    pub fn turn(&mut self, row: Option<T>) {
        self.sides.turn(row);
    }

    /// Down and to the right of the pointer, or over the button that it turns into it; the other way where there is no room.
    fn home(&self, ui: &Ui, from: Rect, side: Side<T>) -> Rect {
        let b = self.room.unwrap_or_else(|| ui.board.bounds());
        if let Some(long) = &self.long {
            let w = long.stays.wide(ui, long.all.wide(ui, 260.0)) + 2.0 * PAD;
            let h = (long.top() + long.all.height().min(ROWS * list::ROW) + PAD).min(b.h - 2.0 * EDGE);
            return Self::lies(b, from, w, h);
        }
        let more = self.rows.acts().filter(|a| a.more).filter_map(|a| side(a.what));
        let w = more.fold(self.rows.wide(ui, self.least), |w, r| w.max(r.wide(ui, w))) + 2.0 * PAD;
        let h = (self.rows.height() + 2.0 * PAD).min(b.h - 2.0 * EDGE);
        Self::lies(b, from, w, h)
    }

    /// Where one as large as that goes within `b`.
    fn lies(b: Rect, from: Rect, w: f32, h: f32) -> Rect {
        let button = from.w > 14.0 || from.h > 14.0;
        let c = from.center();
        let (x, y) = if button {
            let x = if c.x > b.center().x { from.right() - w } else { from.x };
            (x, if from.y + h > b.bottom() - EDGE && from.y > b.center().y { from.bottom() - h } else { from.y })
        } else {
            (if c.x + w > b.right() - EDGE { c.x - w } else { c.x }, if c.y + h > b.bottom() - EDGE { c.y - h } else { c.y })
        };
        let (l, t) = (b.x + EDGE, b.y + EDGE);
        Rect::new(x.clamp(l, (b.right() - w - EDGE).max(l)), y.clamp(t, (b.bottom() - h - EDGE).max(t)), w, h)
    }

    /// The wheel over it, where not all of it fits. True if it was for the menu.
    pub fn wheel(&mut self, delta: f32) -> bool {
        self.scroll -= delta * list::ROW * 2.0;
        self.is_open()
    }

    /// The arrows, Return and Esc. True if it was for the menu, which then wants a frame.
    pub fn key(&mut self, ui: &Ui, vk: VIRTUAL_KEY, side: Side<T>) -> bool {
        if !self.is_open() {
            return false;
        }
        let on = self.sides.of().and_then(side);
        let inner = on.is_some();
        let list = on.as_ref().unwrap_or(&self.rows);
        let stays = self.long.iter().filter(|l| l.words.is_empty()).flat_map(|l| l.stays.acts());
        let all: Vec<T> = stays.chain(list.acts()).filter(|a| a.on).map(|a| a.what).collect();
        let at = self.keys.and_then(|k| all.iter().position(|a| *a == k.0));
        match ui.arrow(vk) {
            VK_UP | VK_DOWN if !all.is_empty() => {
                let to = match (at, vk == VK_UP) {
                    (None, false) => 0,
                    (None, true) => all.len() - 1,
                    (Some(i), false) => (i + 1) % all.len(),
                    (Some(i), true) => (i + all.len() - 1) % all.len(),
                };
                self.light(ui, Some(all[to]));
                // It comes into view.
                if let (Some(r), Some(_)) = (self.place(), &self.long) {
                    let seen = view(r, self.long.as_ref());
                    if let Some(at) = self.rows.place(Rect::new(0.0, 0.0, seen.w, 0.0), all[to]) {
                        self.scroll = self.scroll.min(at.y).max(at.bottom() - seen.h);
                    }
                }
            }
            VK_RIGHT | VK_RETURN => {
                if let Some(what) = at.map(|i| all[i]) {
                    if let Some(rows) = side(what).filter(|_| !inner) {
                        self.sides.turn(Some(what));
                        self.light(ui, rows.acts().find(|a| a.on).map(|a| a.what));
                    } else if vk == VK_RETURN {
                        self.picked = Some(what);
                    }
                }
            }
            VK_LEFT if inner => {
                self.light(ui, self.sides.of());
                self.sides.turn(None);
            }
            VK_ESCAPE => self.close(),
            _ => {}
        }
        true
    }

    /// What it says, but for the pointer.
    fn looks(&self, ui: &Ui, up: f32) -> u64 {
        let mut h = std::hash::DefaultHasher::new();
        for a in self.rows.acts() {
            (&a.name, &a.keys, a.on, a.checked, self.keys.is_some_and(|k| k.0 == a.what)).hash(&mut h);
        }
        (ui.dark(), ui.tone(), (up * 8.0).round() as i32).hash(&mut h);
        h.finish()
    }

    /// Clamps and smooths the scroll offset for a menu at `r`.
    fn scroll_up(&mut self, ui: &Ui, key: Id, r: Rect) -> f32 {
        let most = (self.rows.height() - view(r, self.long.as_ref()).h).max(0.0);
        self.scroll = if self.sides.of().is_some() { self.scroll.min(most) } else { self.scroll.clamp(0.0, most) };
        self.up = if most > 0.0 { ui.length(key, 9, self.scroll, 0.26, 1.0) } else { 0.0 };
        self.up
    }

    /// Moves it. What it carries on its way is a picture, made here: after [`Ui::advance`] and before
    /// [`Ui::begin`].
    pub fn step(&mut self, ui: &mut Ui, side: Side<T>) {
        if !self.shown() {
            return;
        }
        let (dt, still) = (ui.dt(), ui.still);
        // Its button is not there while it is the menu.
        if self.of.is_none()
            && let Some(p) = &self.panel
            && p.from_button()
        {
            self.of = ui.source_id(p.home());
        }
        let known = self.panel.as_ref().is_none_or(|p| !p.from_button() || ui.is_menu(self.of, p.home()));
        if std::mem::take(&mut self.waits) && !known {
            for g in &mut self.gone {
                if g.panel.moving() && g.panel.from_button() {
                    if g.of.is_none() {
                        g.of = ui.source_id(g.panel.home());
                    }
                    _ = ui.is_menu(g.of, g.panel.home());
                }
            }
            return ui.go_on(true);
        }
        if let Some(p) = &mut self.panel
            && p.from_button()
            && let Some(at) = ui.stands(self.of, p.home())
        {
            p.follow(at);
        }
        if let Some(from) = self.panel.as_ref().map(Panel::home) {
            let to = self.home(ui, from, side);
            let key = self.id(self.n);
            let Some(p) = &mut self.panel else { return };
            if p.moving() {
                p.retarget(to);
            } else if p.place() != to {
                // Other rows: it changes its size.
                let was = p.place();
                let edge = |part, a: f32, b: f32| ui.spring_from(key, part, a, b, 0.34, 0.86);
                p.reshape(Rect::new(edge(0, was.x, to.x), edge(1, was.y, to.y), edge(2, was.w, to.w), edge(3, was.h, to.h)));
            }
            p.step(dt, still);
            if p.moving() {
                let place = p.place();
                let up = self.scroll_up(ui, key, place);
                let looks = self.looks(ui, up);
                let Some(p) = &mut self.panel else { return };
                let at = ui.pointer.at.filter(|at| self.at.is_none_or(|was| (at.x - was.x).abs() > 1.0 || (at.y - was.y).abs() > 1.0)).and_then(|at| p.inward(at));
                let free = at.is_none_or(|a| a.x < 0.0 || a.y < 0.0 || a.x >= place.w || a.y >= place.h);
                if p.bare() || !free || p.calm != Some(looks) {
                    let lit = self.keys.map(|k| k.0);
                    let moved = ui.moved();
                    let mut clicked = None;
                    let here = Rect::new(0.0, 0.0, place.w, place.h);
                    let faces = faces(ui, (self.of, p.home(), p.face(ui.board.scale)), place, at, true, |ui| clicked = inside(ui, key, here, self.long.as_ref(), &self.rows, up, &Look { lit, ..Default::default() }).0.clicked);
                    p.carries(faces);
                    let rests = !ui.moved();
                    ui.go_on(moved);
                    p.calm = (rests && free).then_some(looks);
                    if let Some(r) = clicked {
                        self.picked = Some(r);
                    }
                }
                ui.go_on(true);
            }
        }
        for g in &mut self.gone {
            g.panel.step(dt, still);
            if g.panel.moving() {
                let had = !g.panel.bare();
                if g.panel.from_button() {
                    if g.of.is_none() {
                        g.of = ui.source_id(g.panel.home());
                    }
                    _ = ui.is_menu(g.of, g.panel.home());
                    if let Some(at) = ui.stands(g.of, g.panel.home()) {
                        g.panel.follow(at);
                    }
                }
                if g.panel.bare() || g.panel.from_button() && had && !std::mem::replace(&mut g.told, true) {
                    let (key, place) = (id(("popup", g.n)), g.panel.place());
                    let faces = faces(ui, (g.of, g.panel.home(), g.panel.face(ui.board.scale)), place, None, false, |ui| {
                        inside(ui, key, Rect::new(0.0, 0.0, place.w, place.h), g.long.as_ref(), &g.rows, g.up, &Look { live: false, ..Default::default() });
                    });
                    g.panel.carries(faces);
                }
                ui.go_on(true);
            }
        }
        self.gone.retain(|g| g.panel.shown() || !g.sides.panes.is_empty());
    }

    fn id(&self, n: u64) -> Id {
        id(("popup", n))
    }

    /// Draws it over all else. What was picked, if anything: whoever asked closes it, or leaves it open
    /// where several can be picked. `side`: the rows behind a row that has more.
    pub fn draw(&mut self, ui: &Ui, side: Side<T>) -> Option<T> {
        let none = || List::default();
        for g in &mut self.gone {
            if g.panel.moving() {
                if g.panel.from_button() {
                    if let Some((at, true)) = ui.stands_now(g.of, g.panel.home()) {
                        g.panel.follow(at);
                    } else {
                        g.panel.detach();
                        g.of = None;
                    }
                }
                let _ = g.panel.draw(ui, ui.source(g.of, g.panel.home()).and_then(|s| s.0), None);
            }
            g.sides.draw(ui, id(("popup", g.n)), None, None, &Look { live: false, ..Default::default() }, |t| side(t).unwrap_or_else(none));
        }
        let key = self.id(self.n);
        if let Some(p) = &mut self.panel
            && p.from_button()
            && let Some((at, _)) = ui.stands_now(self.of, p.home())
        {
            p.follow(at);
        }
        let p = self.panel.as_ref()?;
        let _ = p.draw(ui, ui.source(self.of, p.home()).and_then(|s| s.0), None);
        let r = p.place();
        let asleep = self.covered;
        let lit = self.keys.filter(|k| k.1 == ui.pointer.at).map(|k| k.0);
        if lit.is_none() {
            self.keys = None;
        }
        let (mut picked, mut stops) = (self.picked.take(), false);
        let moving = p.moving();
        if !moving {
            let up = self.scroll_up(ui, key, r);
            // Under the pane on it nothing feels the pointer.
            let was = ui.covered.get();
            if let Some(on) = self.sides.cover() {
                ui.covered.set(Some(on));
            }
            let look = Look { live: !asleep, lit: self.sides.lit().or(lit), ..Default::default() };
            let (did, stop) = inside(ui, key, r, self.long.as_ref(), &self.rows, up, &look);
            ui.covered.set(was);
            if !asleep {
                let has = |t: T| self.rows.acts().any(|a| a.what == t && a.more && a.on) && side(t).is_some();
                self.sides.feel(ui, did.over.map(|t| has(t).then_some(t)));
                (picked, stops) = (picked.or(did.clicked), stop);
            }
        }
        if stops {
            self.sought(ui, "");
        }
        // A click on a row with more behind it opens its pane at once.
        if let Some(t) = picked.filter(|t| side(*t).is_some()) {
            self.sides.turn(Some(t));
            picked = None;
            ui.go_on(true);
        }
        let most = (self.rows.height() - view(r, self.long.as_ref()).h).max(0.0);
        let below = Rect { y: r.y - self.up, h: self.rows.height() + 2.0 * PAD, ..r };
        let under = Under { place: if most > 0.0 { below } else { r }, rows: &self.rows, floor: ui.board.bounds().h - EDGE };
        let on = self.sides.draw(ui, key, None, Some(under), &Look { live: !asleep, lit, ..Default::default() }, |t| side(t).unwrap_or_else(none));
        let off = (ui.pointer.pressed || ui.pointer.menu) && !self.fresh && !asleep && ui.pointer.at.is_none_or(|p| !self.covers(p));
        self.fresh = false;
        if off {
            self.close();
            ui.go_on(true);
        }
        let picked = on.or(picked);
        ui.go_on(picked.is_some());
        picked
    }
}

/// The two pictures a menu carries on its way: the face of its button, if it came out of one, and its rows. `at`: the
/// pointer as the rows see it.
fn faces(ui: &mut Ui, (of, from, on): (Option<Id>, Rect, Rect), to: Rect, at: Option<Point>, live: bool, rows: impl FnOnce(&Ui)) -> Option<[Canvas; 2]> {
    let face = ui.source(of, from).map(|s| s.1);
    let button = ui.board.canvas(on.right(), on.bottom(), || face.iter().for_each(|f| f(ui, on)));
    let was = std::mem::replace(&mut ui.pointer.at, at);
    let clicked = ui.clicked.replace(Rect::default());
    let (asleep, flat) = (ui.asleep.replace(!live), ui.flat.replace(true));
    let rows = ui.board.canvas(to.w, to.h, || rows(ui));
    ui.asleep.set(asleep);
    ui.flat.set(flat);
    // Clicked in the picture: from there to the window.
    let on = ui.clicked.get();
    ui.clicked.set(if on == Rect::default() { clicked } else { on.shifted(to.x, to.y) });
    ui.pointer.at = was;
    Some([button.ok()?, rows.ok()?])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::point;

    /// The button is the menu while that is there: the menu lies over it, has its face, and gives it back.
    #[test]
    fn a_button_turns_into_its_menu() {
        let mut ui = Ui::new(&render::Device::new().unwrap(), (600, 400), 1.0, true).unwrap();
        let mut menu = Popup::<u8>::default();
        let at = Rect::around(point(550.0, 40.0), 44.0, 44.0);
        let mut frame = |menu: &mut Popup<u8>, clicked: bool| {
            ui.advance(1.0 / 60.0);
            menu.step(&mut ui, &|_| None);
            ui.begin();
            let gone = ui.turns(id("button"), at, clicked, None, |_, _| ());
            if clicked {
                menu.open(&ui, at, List::default(), 200.0);
            }
            menu.draw(&ui, &|_| None);
            ui.end().unwrap();
            gone
        };
        assert!(!frame(&mut menu, false) && !frame(&mut menu, true));
        for _ in 0..120 {
            assert!(frame(&mut menu, false));
        }
        let r = menu.place().unwrap();
        assert!((r.y - at.y).abs() < 0.1 && (r.right() - at.right()).abs() < 0.1, "{r:?}");
        menu.close();
        assert!(frame(&mut menu, false));
        assert!((0..120).any(|_| !frame(&mut menu, false)) && !menu.shown());
        // Asked for by a key: the button is there until it is known what it looks like.
        let mut other = Popup::<u8>::default();
        other.n = 7;
        assert!(!frame(&mut other, false));
    }

    /// The window that owns it learns of each new menu once, and closing one is no reason to tell.
    #[test]
    fn a_new_menu_is_told_of_once() {
        let ui = Ui::new(&render::Device::new().unwrap(), (400, 400), 1.0, true).unwrap();
        let mut menu = Popup::<u8>::default();
        menu.ask(&ui, point(50.0, 50.0), List::default(), 100.0);
        assert!(ui.menued.take() && !ui.menued.take());
        // The next page of the same one.
        menu.ask(&ui, point(50.0, 50.0), List::default(), 100.0);
        assert!(!ui.menued.take() && menu.is_open());
        // Closed because another window opened one: it goes its usual way and is still to be seen.
        menu.close();
        assert!(!ui.menued.take() && !menu.is_open() && menu.shown());
        menu.ask(&ui, point(90.0, 50.0), List::default(), 100.0);
        assert!(ui.menued.take());
    }

    /// Scrolling a button away while its menu closes keeps the menu following it instead of leaving a ghost behind.
    #[test]
    fn a_closing_menu_follows_its_button_when_it_moves() {
        let mut ui = Ui::new(&render::Device::new().unwrap(), (600, 500), 1.0, true).unwrap();
        let mut menu = Popup::<u8>::default();
        let mut at = Rect::new(400.0, 320.0, 160.0, 32.0);
        let mut frame = |menu: &mut Popup<u8>, at: Rect, clicked: bool| {
            ui.advance(1.0 / 60.0);
            menu.step(&mut ui, &|_| None);
            ui.begin();
            let gone = ui.turns(id("lang"), at, clicked, None, |_, _| ());
            if clicked {
                menu.open(&ui, at, List::default(), 200.0);
            }
            menu.draw(&ui, &|_| None);
            ui.end().unwrap();
            gone
        };
        assert!(!frame(&mut menu, at, false) && !frame(&mut menu, at, true));
        for _ in 0..80 {
            assert!(frame(&mut menu, at, false));
        }
        menu.close();
        // Move far faster than the 4 DIP rect tolerance on every frame while closing.
        let mut closed = false;
        for _ in 0..120 {
            at.y = (at.y - 40.0).max(100.0);
            let gone = frame(&mut menu, at, false);
            if let Some(g) = menu.gone.first() {
                assert!(gone, "real button must stay hidden while its menu closes into it");
                assert!(g.panel.from_button());
                assert!((g.panel.home().y - at.y).abs() < 0.01, "expected {}, got {}", at.y, g.panel.home().y);
            } else {
                assert!(!gone);
                closed = true;
                break;
            }
        }
        assert!(closed && !menu.shown());
    }

    /// When a closing menu's button scrolls behind a header or disappears, it detaches instead of drawing a ghost button.
    #[test]
    fn a_closing_menu_detaches_when_its_button_is_covered_or_gone() {
        let mut ui = Ui::new(&render::Device::new().unwrap(), (600, 500), 1.0, true).unwrap();
        let header = Rect::new(0.0, 0.0, 600.0, 72.0);
        for disappear in [false, true] {
            let mut menu = Popup::<u8>::default();
            let mut at = Rect::new(400.0, 320.0, 160.0, 32.0);
            let mut frame = |menu: &mut Popup<u8>, at: Option<Rect>, clicked: bool| {
                ui.advance(1.0 / 60.0);
                menu.step(&mut ui, &|_| None);
                ui.begin();
                ui.covered.set(Some(if menu.is_open() { ui.board.bounds() } else { header }));
                let gone = at.is_some_and(|at| ui.turns(id("lang"), at, clicked, None, |_, _| ()));
                ui.covered.set(None);
                if clicked && let Some(at) = at {
                    menu.open(&ui, at, List::default(), 200.0);
                }
                menu.draw(&ui, &|_| None);
                ui.end().unwrap();
                gone
            };
            assert!(!frame(&mut menu, Some(at), false) && !frame(&mut menu, Some(at), true));
            for _ in 0..80 {
                assert!(frame(&mut menu, Some(at), false));
            }
            menu.close();
            // Either scroll the button behind the header or stop drawing it altogether.
            at.y = 20.0;
            let gone = frame(&mut menu, (!disappear).then_some(at), false);
            assert!(!gone, "a hidden or gone button must not stay suppressed");
            assert!(menu.gone.first().is_none_or(|g| !g.panel.from_button()), "closing panel must detach");
            assert!((0..120).any(|_| {
                frame(&mut menu, (!disappear).then_some(at), false);
                !menu.shown()
            }));
        }
    }

    /// Scrolling a long menu while it is still opening glides smoothly instead of jumping a row at a time.
    #[test]
    fn scrolling_while_opening_is_smooth() {
        let mut ui = Ui::new(&render::Device::new().unwrap(), (600, 500), 1.0, true).unwrap();
        let mut menu = Popup::<usize>::default();
        let at = Rect::new(360.0, 260.0, 160.0, 32.0);
        let rows = List::default().and((0..40).map(|i| crate::list::choice(format!("Language {i}"), i == 0, i)));
        let stays = List::default().and([crate::list::choice("Default", true, 99)]);
        ui.advance(1.0 / 60.0);
        ui.begin();
        ui.turns(id("lang"), at, true, None, |_, _| ());
        menu.open_long(&ui, at, stays, rows, 0, Rc::new(|_, _, _| ()));
        menu.draw(&ui, &|_| None);
        ui.end().unwrap();
        // Advance two frames so it is mid-open, then scroll.
        for _ in 0..2 {
            ui.advance(1.0 / 60.0);
            menu.step(&mut ui, &|_| None);
            ui.begin();
            ui.turns(id("lang"), at, false, None, |_, _| ());
            menu.draw(&ui, &|_| None);
            ui.end().unwrap();
        }
        assert!(menu.panel.as_ref().is_some_and(Panel::moving));
        menu.wheel(-2.0);
        let target = menu.scroll;
        let mut steps = Vec::new();
        for _ in 0..6 {
            ui.advance(1.0 / 60.0);
            menu.step(&mut ui, &|_| None);
            ui.begin();
            ui.turns(id("lang"), at, false, None, |_, _| ());
            menu.draw(&ui, &|_| None);
            ui.end().unwrap();
            steps.push(menu.up);
        }
        assert!(steps[0] > 0.0 && steps[0] < target * 0.5, "first frame must ease instead of jumping: {steps:?} toward {target}");
        assert!(steps.windows(2).all(|w| w[1] > w[0]), "scroll must keep gliding while opening: {steps:?}");
    }
}

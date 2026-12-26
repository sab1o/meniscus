//! The controls a program adds to the window of its own: what it told of them, their row above the name,
//! the arrow beside the button that opens, and the way through all of it with Tab.

use super::*;
use windows::Win32::UI::Input::KeyboardAndMouse::{VIRTUAL_KEY, VK_BACK, VK_DELETE, VK_DOWN, VK_END, VK_ESCAPE, VK_F2, VK_HOME, VK_LEFT, VK_NEXT, VK_PRIOR, VK_RETURN, VK_RIGHT, VK_TAB, VK_UP};

/// How high one is, and a row of them with what parts it from the next.
const HIGH: f32 = 44.0;
const ROW: f32 = HIGH + 10.0;
/// Between a name and what it names, and between one control and the next.
const CLOSE: f32 = 10.0;
const APART: f32 = 22.0;
/// The arrow's part of the button.
pub(super) const ARROW: f32 = 36.0;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Widget {
    Drop,
    Combo,
    Check,
    Edit,
    Line,
    Text,
}

#[derive(Debug)]
pub struct Control {
    pub what: Widget,
    pub id: u32,
    /// Can be used.
    pub on: bool,
    pub label: String,
    /// What is typed, the item chosen, or "1" for one that is checked.
    pub value: String,
    /// Their numbers, whether they can be picked, and their words, which stay for good: menus have them.
    pub items: Vec<(u32, bool, &'static str)>,
}

impl Control {
    /// A line `control`, without that word.
    pub fn read(line: &str) -> Option<Self> {
        let mut f = line.splitn(5, '\t');
        let what = match f.next()? {
            "drop" => Widget::Drop,
            "combo" => Widget::Combo,
            "check" => Widget::Check,
            "edit" => Widget::Edit,
            "line" => Widget::Line,
            "text" => Widget::Text,
            _ => return None,
        };
        let (id, on, label) = (f.next()?.parse().ok()?, f.next()? == "1", f.next()?.replace('&', ""));
        Some(Self { what, id, on, label, value: f.next().unwrap_or_default().into(), items: Vec::new() })
    }

    /// A line `item`, without that word.
    pub fn item(&mut self, line: &str) {
        let mut f = line.splitn(3, '\t');
        if let (Some(Ok(id)), Some(on), Some(words)) = (f.next().map(str::parse), f.next(), f.next()) {
            self.items.push((id, on == "1", String::leak(words.replace('&', ""))));
        }
    }

    fn chosen(&self) -> Option<usize> {
        self.items.iter().position(|i| i.0.to_string() == self.value)
    }
}

/// Where the keys are.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Stop {
    Control(usize),
    Name,
    Kind,
    Cancel,
    Ok,
    Arrow,
}

/// Puts things of these widths into rows: for each its row, where it begins and how wide it is. A name
/// (`true`) stays in the row of what follows it.
fn flow(all: &[(f32, bool)], room: f32) -> Vec<(usize, f32, f32)> {
    let mut out = Vec::new();
    let (mut row, mut x, mut i) = (0, 0.0, 0);
    while i < all.len() {
        let named = all[i].1 && all.get(i + 1).is_some_and(|n| !n.1);
        let first = all[i].0.min(if named { room * 0.4 } else { room });
        let second = named.then(|| all[i + 1].0.min(room - first - CLOSE));
        let need = first + second.map_or(0.0, |w| CLOSE + w);
        if x > 0.0 && x + need > room {
            (row, x) = (row + 1, 0.0);
        }
        out.push((row, x, first));
        if let Some(w) = second {
            out.push((row, x + first + CLOSE, w));
        }
        x += need + APART;
        i += if named { 2 } else { 1 };
    }
    out
}

/// The next of `n` after `at`, or the one before it, round and round.
fn round(at: usize, n: usize, back: bool) -> usize {
    (at + if back { n - 1 } else { 1 }) % n
}

enum Hit {
    Toggle(usize),
    Menu(usize),
    Type(usize),
}

impl Files {
    /// Which controls stand in rows, and where, from the top of their part of the bar.
    fn placed(&self) -> Vec<(usize, Rect)> {
        let Some(w) = &self.wish else { return Vec::new() };
        let paint = &self.ui.paint;
        let words = |s: &str| paint.width(s, 14.0, Weight::Medium).ceil() + 2.0;
        let (at, wide): (Vec<usize>, Vec<(f32, bool)>) = w.ask.controls.iter().enumerate().filter(|c| c.1.what != Widget::Drop).map(|(i, c)| {
            let wide = match c.what {
                Widget::Text => words(&c.label).min(260.0),
                Widget::Check => (73.0 + words(&c.label)).min(330.0),
                Widget::Combo => (c.items.iter().map(|i| words(i.2)).fold(0.0, f32::max) + 54.0).clamp(110.0, 230.0),
                Widget::Edit => 200.0,
                _ => 1.0,
            };
            (i, (wide, c.what == Widget::Text))
        }).unzip();
        let room = (self.ui.board.bounds().w - SIDE - 2.0 * PAD).max(160.0);
        let rects = flow(&wide, room).into_iter().map(|(row, x, w)| Rect::new(SIDE + PAD + x, 14.0 + row as f32 * ROW, w, HIGH));
        let all: Vec<(usize, Rect)> = at.into_iter().zip(rects).collect();
        // A line parts two things: at either end of a row there is nothing to part.
        let parts = |n: usize| n > 0 && all.get(n + 1).is_some_and(|next| next.1.y == all[n].1.y) && all[n - 1].1.y == all[n].1.y;
        all.iter().enumerate().filter(|(n, p)| w.ask.controls[p.0].what != Widget::Line || parts(*n)).map(|(_, p)| *p).collect()
    }

    /// What the rows of them add to the bar.
    pub fn added(&self) -> f32 {
        self.placed().last().map_or(0.0, |(_, r)| r.y - 14.0 + ROW)
    }

    /// A control's place in the window.
    fn place_of(&self, i: usize) -> Rect {
        let top = self.ui.board.bounds().h - BAR - self.added();
        self.placed().into_iter().find(|p| p.0 == i).map_or_else(Rect::default, |p| p.1.shifted(0.0, top))
    }

    /// Their rows, from `top` down.
    pub fn draw_added(&mut self, top: f32) {
        let places = self.placed();
        let typing = self.typing.as_ref().and_then(|t| if let Typing::Control(i) = t.0 { Some(i) } else { None });
        let Some(w) = &mut self.wish else { return };
        if let (Some(i), Some((_, field))) = (typing, &self.typing) {
            w.ask.controls[i].value = field.words();
        }
        let ui = &self.ui;
        let mut hit = None;
        for (i, r) in places {
            let r = r.shifted(0.0, top);
            let c = &w.ask.controls[i];
            let key = id(("wish-control", c.id));
            let ink = if c.on { ui.ink.text } else { faded(ui.ink.second, 0.78) };
            let round = r.h / 2.0;
            let feels = |r: Rect| if c.on { r } else { Rect::default() };
            match c.what {
                Widget::Text => {
                    let t = ui.touch(key, r);
                    ui::list::label(ui, key, r, &c.label, 14.0, ui.ink.second, t.hover);
                }
                Widget::Line => ui.paint.plate(Rect::around(r.center(), 1.0, 24.0), 0.0, ui.ink.line),
                Widget::Check => {
                    let mut flipped = false;
                    ui.paint.rounded(r.grown(8.0), 0.0, if c.on { 1.0 } else { 0.45 }, || {
                        flipped = ui::controls::switch(ui, key, point(r.x + 31.5, r.center().y), c.value == "1", feels(r));
                    });
                    ui.paint.text(Rect::new(r.x + 73.0, r.y, r.w - 73.0, r.h), &c.label, 14.0, Weight::Medium, Side::Left, ink);
                    if flipped {
                        hit = Some(Hit::Toggle(i));
                    }
                }
                Widget::Combo => {
                    let t = ui.touch(key, feels(r));
                    let _ = ui.board.pane(&Pane::new(r, round, ui.tone()));
                    ui.paint.plate(r, round, faded(ui.ink.hover, t.wash));
                    let words = c.chosen().map_or("", |n| c.items[n].2);
                    ui::list::label(ui, key.with("words"), Rect::new(r.x + 18.0, r.y, r.w - 50.0, r.h), words, 14.0, ink, t.hover);
                    ui.paint.icon(point(r.right() - 20.0, r.center().y), Icon::Down, 12.0, ui.ink.second, 0.0);
                    if t.clicked {
                        hit = Some(Hit::Menu(i));
                    }
                }
                Widget::Edit => {
                    let t = ui.touch(key, feels(r));
                    let on = typing == Some(i);
                    let _ = ui.board.pane(&Pane::new(r, round, ui.tone()));
                    ui.paint.plate(r, round, faded(ui.ink.hover, if on { 0.0 } else { t.wash }));
                    let words = Rect::new(r.x + 18.0, r.y, r.w - 36.0, r.h);
                    match &mut self.typing {
                        Some((Typing::Control(_), field)) if on => {
                            field.mouse(ui, r, words, 15.0, Side::Left);
                            field.draw(ui, words, 15.0, Side::Left, "");
                        }
                        _ => ui.paint.clipped(words, || ui.paint.text(words, &c.value, 15.0, Weight::Medium, Side::Left, ink)),
                    }
                    if t.clicked && !on {
                        hit = Some(Hit::Type(i));
                    }
                }
                Widget::Drop => {}
            }
            if w.focus == Some(Stop::Control(i)) {
                ring(ui, r);
            }
        }
        match hit {
            Some(Hit::Toggle(i)) => self.flip(i),
            Some(Hit::Menu(i)) => self.items_menu(i, None),
            Some(Hit::Type(i)) => self.type_in(i),
            None => {}
        }
    }

    fn flip(&mut self, i: usize) {
        if let Some(c) = self.wish.as_mut().and_then(|w| w.ask.controls.get_mut(i)) {
            c.value = if c.value == "1" { "0".into() } else { "1".into() };
        }
    }

    fn type_in(&mut self, i: usize) {
        let Some(c) = self.wish.as_ref().and_then(|w| w.ask.controls.get(i)) else { return };
        self.typing = Some((Typing::Control(i), Field::new(&c.value, c.value.chars().count())));
    }

    /// The arrow beside the button, if there is something behind it.
    pub fn arrow(&self) -> Option<usize> {
        self.wish.as_ref()?.ask.controls.iter().position(|c| c.what == Widget::Drop && c.on && c.items.iter().any(|i| i.1))
    }

    /// The items of a combo box, or those behind the arrow: the page the chosen one is on, if none is named.
    pub fn items_menu(&mut self, i: usize, page: Option<usize>) {
        let Some(c) = self.wish.as_ref().and_then(|w| w.ask.controls.get(i)) else { return };
        let arrow = c.what == Widget::Drop;
        let n = c.items.len();
        let page = page.unwrap_or_else(|| c.chosen().unwrap_or(0) / PAGE);
        let from = (page * PAGE).min(n.saturating_sub(1));
        let rows = c.items[from..(from + PAGE).min(n)].iter().enumerate().map(|(k, item)| {
            let at = from + k;
            choice(item.2, !arrow && c.chosen() == Some(at), if arrow { Pick::Drop(at) } else { Pick::Item(i, at) }).on(item.1)
        });
        let rows: List<'static, Pick> = List::default().and(rows).and((n > PAGE).then(|| act(Icon::Dots, "More", Pick::Items(i, if from + PAGE >= n { 0 } else { page + 1 }))));
        // It grows out of the arrow, or the box.
        let from = if arrow { self.wish.as_ref().map_or(Rect::default(), |w| w.more_at) } else { self.place_of(i) };
        self.menu_of(from, rows);
    }

    pub fn item_is(&mut self, i: usize, n: usize) {
        if let Some(c) = self.wish.as_mut().and_then(|w| w.ask.controls.get_mut(i))
            && let Some(item) = c.items.get(n)
        {
            c.value = item.0.to_string();
        }
    }

    /// Picked behind the arrow: that opens, and the program is told as which.
    pub fn open_as(&mut self, n: usize) {
        let Some(i) = self.arrow() else { return };
        let Some(w) = &mut self.wish else { return };
        w.dropped = w.ask.controls[i].items.get(n).map(|item| item.0);
        self.accept();
        if let Some(w) = self.wish.as_mut().filter(|w| !w.waits) {
            w.dropped = None;
        }
    }

    /// For the run without a window: `id=value` for each, as if chosen by hand.
    pub fn choose_controls(&mut self, all: &str) {
        let Some(w) = &mut self.wish else { return };
        for (id, value) in all.split('|').filter_map(|p| p.split_once('=')) {
            if let Some(c) = w.ask.controls.iter_mut().find(|c| c.id.to_string() == id) {
                match c.what {
                    Widget::Drop => w.dropped = value.parse().ok(),
                    _ => c.value = value.into(),
                }
            }
        }
    }

    // ---- with the keys

    fn stops(&self) -> Vec<Stop> {
        let Some(w) = &self.wish else { return Vec::new() };
        let usable = |c: &Control| c.on && matches!(c.what, Widget::Combo | Widget::Check | Widget::Edit);
        let mut all: Vec<Stop> = w.ask.controls.iter().enumerate().filter(|c| usable(c.1)).map(|c| Stop::Control(c.0)).collect();
        all.push(Stop::Name);
        all.extend((w.ask.types.len() > 1).then_some(Stop::Kind));
        all.extend([Stop::Cancel, Stop::Ok]);
        all.extend(self.arrow().map(|_| Stop::Arrow));
        all
    }

    fn stopped(&self) -> Option<Stop> {
        match self.typing {
            Some((Typing::Wish, _)) => Some(Stop::Name),
            Some((Typing::Control(i), _)) => Some(Stop::Control(i)),
            _ => self.wish.as_ref().and_then(|w| w.focus),
        }
    }

    /// Tab: on to the next, or back.
    fn hop(&mut self, back: bool) {
        let all = self.stops();
        let at = self.stopped().and_then(|s| all.iter().position(|a| *a == s));
        // From among the files it is the name that comes first.
        let to = at.map_or(Stop::Name, |at| all[round(at, all.len(), back)]);
        self.typing = None;
        let Some(w) = &mut self.wish else { return };
        w.focus = None;
        match to {
            Stop::Name => {
                let all = w.name.chars().count();
                self.typing = Some((Typing::Wish, Field::new(&w.name, all)));
            }
            Stop::Control(i) if w.ask.controls[i].what == Widget::Edit => self.type_in(i),
            _ => w.focus = Some(to),
        }
    }

    /// Return or space on what the keys are on.
    pub fn press(&mut self, stop: Stop) {
        match stop {
            Stop::Control(i) => match self.wish.as_ref().map(|w| (w.ask.controls[i].what, w.ask.controls[i].chosen())) {
                Some((Widget::Check, _)) => self.flip(i),
                Some((Widget::Combo, n)) => {
                    self.items_menu(i, None);
                    self.menu.light(&self.ui, Some(Pick::Item(i, n.unwrap_or(0))));
                }
                _ => {}
            },
            Stop::Kind => {
                let n = self.wish.as_ref().map_or(0, |w| w.ask.typ);
                self.kinds_menu(n / PAGE);
                self.menu.light(&self.ui, Some(Pick::Type(n)));
            }
            Stop::Arrow => {
                if let Some(i) = self.arrow() {
                    self.items_menu(i, Some(0));
                    self.menu.light(&self.ui, Some(Pick::Drop(0)));
                }
            }
            Stop::Cancel => self.act.push(Do::Close),
            Stop::Ok => self.accept(),
            Stop::Name => {}
        }
    }

    /// A key while the window is another program's. True if it was for Tab or what Tab leads to.
    pub fn wish_key(&mut self, vk: VIRTUAL_KEY) -> bool {
        let ours = matches!(self.typing, None | Some((Typing::Wish | Typing::Control(_), _)));
        if vk == VK_TAB && ours && !self.held.ctrl {
            self.hop(self.held.shift);
            return true;
        }
        let Some(stop) = self.wish.as_ref().and_then(|w| w.focus).filter(|_| self.typing.is_none()) else { return false };
        match vk {
            VK_RETURN => self.press(stop),
            VK_ESCAPE => self.act.push(Do::Close),
            VK_UP | VK_DOWN | VK_LEFT | VK_RIGHT if !self.held.ctrl => {
                let back = matches!(vk, VK_UP | VK_LEFT);
                match stop {
                    Stop::Control(i) => {
                        let Some(c) = self.wish.as_ref().map(|w| &w.ask.controls[i]).filter(|c| c.what == Widget::Combo) else { return true };
                        let all: Vec<usize> = (0..c.items.len()).filter(|n| c.items[*n].1).collect();
                        if !all.is_empty() {
                            let at = c.chosen().and_then(|n| all.iter().position(|a| *a == n));
                            let to = at.map_or(0, |at| round(at, all.len(), back));
                            self.item_is(i, all[to]);
                        }
                    }
                    Stop::Kind => {
                        if let Some((typ, n)) = self.wish.as_ref().map(|w| (w.ask.typ, w.ask.types.len())) {
                            self.kind_is(round(typ, n, back));
                        }
                    }
                    _ => {}
                }
            }
            // Keys that move among the files take the keys there.
            VK_HOME | VK_END | VK_PRIOR | VK_NEXT | VK_BACK | VK_DELETE | VK_F2 => {
                if let Some(w) = &mut self.wish {
                    w.focus = None;
                }
                return false;
            }
            _ => return false,
        }
        true
    }
}

/// Where the keys are, on something that shows no caret.
pub(super) fn ring(ui: &Ui, r: Rect) {
    ui.paint.ring(r.grown(3.0), r.h / 2.0 + 3.0, 2.0, faded(ui.ink.text, 0.8));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn controls_are_understood() {
        let lines = ["control\tcombo\t3\t0\t\t31", "item\t30\t1\tANSI", "item\t31\t0\t&UTF-8", "control\tcheck\t4\t1\tRead &only\t1", "control\tnews\t5\t1\t\t", "control\tedit\t6\t1\t\t", ""];
        let a = Ask::read(lines.into_iter().map(String::from));
        assert_eq!(a.controls.iter().map(|c| (c.what, c.id, c.on, c.label.as_str(), c.value.as_str())).collect::<Vec<_>>(), [(Widget::Combo, 3, false, "", "31"), (Widget::Check, 4, true, "Read only", "1"), (Widget::Edit, 6, true, "", "")]);
        assert_eq!(a.controls[0].items, [(30, true, "ANSI"), (31, false, "UTF-8")]);
        assert_eq!(a.controls[0].chosen(), Some(1));
    }

    #[test]
    fn answers_say_each_value() {
        let lines = ["control\tdrop\t1\t1\t\t", "item\t10\t1\tOpen", "control\ttext\t2\t1\tEncoding:\t", "control\tcombo\t3\t1\t\t30", "control\tcombo\t7\t1\t\t", "control\tcheck\t4\t1\tRead only\t0", "control\tedit\t5\t1\t\t"];
        let a = Ask::read(lines.into_iter().map(String::from));
        assert_eq!(answers(&a.controls, None), "set\t3\t30\nset\t4\t0\nset\t5\t\n");
        assert!(answers(&a.controls, Some(10)).starts_with("set\t1\t10\n"));
    }

    #[test]
    fn rows_never_overlap() {
        let all = [(90.0, true), (200.0, false), (150.0, false), (80.0, true), (500.0, false), (1.0, false), (300.0, true)];
        for room in [160.0, 300.0, 640.0, 2000.0] {
            let at = flow(&all, room);
            assert_eq!(at.len(), all.len());
            for (i, a) in at.iter().enumerate() {
                assert!(a.1 >= 0.0 && a.2 > 0.0 && a.1 + a.2 <= room, "{room} {a:?}");
                assert!(at[i + 1..].iter().all(|b| b.0 != a.0 || b.1 >= a.1 + a.2), "{room} {at:?}");
            }
            // A name stays with its own.
            assert_eq!((at[0].0, at[3].0), (at[1].0, at[4].0));
        }
    }
}

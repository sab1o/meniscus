//! The menu of the desktop: Windows' own options and whatever other programs added to them, on our
//! glass. A row with more behind it grows into a pane that lies over the menu, on hover.

use crate::desktop::{Do, State};
use menu::model::{Entry, Kind};
use render::glass::Canvas;
use std::collections::HashMap;
use ui::list::{Act, List, Look, act, choice};
use ui::popup::{PAD, Sides, Under};
use ui::{Icon, Rect, Ui, id};
use windows::Win32::Graphics::Direct2D::ID2D1Bitmap1;

pub const W: f32 = 276.0;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Page {
    #[default]
    Root,
    View,
    Sort,
    New,
}

/// What was picked.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Pick {
    Do(Do),
    Icons,
    LockBin,
    Undo,
    Sort(usize),
    Size(usize),
    Arrange,
    /// A command of the menu Windows filled.
    Shell(u32),
    /// A new text file, where Windows' own menu has none.
    Text,
    /// The complete list of commands in a larger glass menu.
    More,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Go {
    Page(Page),
    Pick(Pick),
}

type Menu<'a> = List<'a, Go>;

fn go(icon: Icon, name: &str, what: Pick) -> Act<'_, Go> {
    act(icon, name, Go::Pick(what))
}

fn one(name: &str, checked: bool, what: Pick) -> Act<'_, Go> {
    choice(name, checked, Go::Pick(what))
}

fn page(icon: Icon, name: &str, page: Page) -> Act<'_, Go> {
    act(icon, name, Go::Page(page)).more()
}

/// One opened menu: an older one may still be closing, with what lay on it.
struct View {
    n: u32,
    sides: Sides<Go>,
}

#[derive(Default)]
pub struct DeskMenu {
    views: Vec<View>,
    pub root: Vec<Entry>,
    new: Vec<Entry>,
    pictures: HashMap<u32, ID2D1Bitmap1>,
    pub state: State,
    pub show_icons: bool,
    pub lock_bin: bool,
    pub sort: usize,
    /// How large the icons are, and whether they stand in rows without gaps.
    pub icons: usize,
    pub arrange: bool,
    /// What can be taken back, as it was when the menu opened.
    undo: Option<&'static str>,
}

impl DeskMenu {
    pub fn open(&mut self, n: u32) {
        self.views.retain(|v| v.n + 4 > n);
        self.views.push(View { n, sides: Sides::default() });
        self.undo = crate::fileops::undoes();
        self.state = crate::desktop::now();
    }

    /// The entries of Windows, as the menu of another screen has them.
    pub fn like(&mut self, other: &(Vec<Entry>, Vec<Entry>, HashMap<u32, ID2D1Bitmap1>)) {
        (self.root, self.new, self.pictures) = other.clone();
    }

    pub fn entries(&self) -> (Vec<Entry>, Vec<Entry>, HashMap<u32, ID2D1Bitmap1>) {
        (self.root.clone(), self.new.clone(), self.pictures.clone())
    }

    /// The name Windows knows a command of its menu by.
    pub fn verb(&self, id: u32) -> Option<&str> {
        self.root.iter().chain(&self.new).find(|e| e.id == id).map(|e| e.verb.as_str())
    }

    /// Whether this command makes something new that wants a name. A shortcut asks for it by itself.
    pub fn makes(&self, id: u32) -> bool {
        self.new.iter().any(|e| e.id == id && !e.verb.eq_ignore_ascii_case("newlink"))
    }

    fn of(&self, n: u32) -> Page {
        match self.views.iter().find(|v| v.n == n).and_then(|v| v.sides.of()) {
            Some(Go::Page(p)) => p,
            _ => Page::Root,
        }
    }

    pub fn turn(&mut self, page: Page) {
        if let Some(v) = self.views.last_mut() {
            v.sides.turn((page != Page::Root).then_some(Go::Page(page)));
        }
    }

    /// For the shots: whether something lies on the menu.
    pub fn shows(&self, n: u32) -> bool {
        self.of(n) != Page::Root
    }

    /// For the shots: a menu as Windows fills it.
    pub fn pretend(&mut self) {
        let e = |id, label: &str, verb: &str| Entry { id, label: label.into(), verb: verb.into(), kind: Kind::Command, enabled: true, ..Default::default() };
        self.root = vec![e(1, "NVIDIA App", ""), e(2, "Display settings", "display"), e(3, "Personalize", "personalize")];
        self.new = vec![e(4, "Folder", "newfolder"), e(5, "Shortcut", "newlink")];
    }

    /// Takes in what Windows put in its menu.
    pub fn filled(&mut self, ui: &Ui, root: Option<Vec<Entry>>, new: Option<Vec<Entry>>) {
        for e in root.iter().chain(&new).flatten() {
            if let Some((w, h, px)) = &e.bitmap
                && let Ok(p) = ui.paint.picture(*w, *h, px)
            {
                self.pictures.insert(e.id, p);
            }
        }
        self.root = root.unwrap_or_else(|| std::mem::take(&mut self.root));
        self.new = new.unwrap_or_else(|| std::mem::take(&mut self.new));
    }

    fn shell<'a>(&self, e: &'a Entry) -> Act<'a, Go> {
        let own = match e.verb.to_ascii_lowercase().as_str() {
            "display" => Some(Icon::Windowed),
            "personalize" => Some(Icon::Pen),
            "newfolder" => Some(Icon::Folder),
            "newlink" => Some(Icon::Reveal),
            _ => None,
        };
        let what = Go::Pick(Pick::Shell(e.id));
        Act { icon: own, checked: e.checked, ..act(Icon::Dots, &e.label, what) }.on(e.enabled).keys(&e.shortcut)
    }

    fn rows(&self, of: Page) -> Menu<'_> {
        let s = self.state;
        match of {
            Page::Root => {
                let known = |e: &&Entry| matches!(e.verb.to_ascii_lowercase().as_str(), "display" | "personalize");
                let commands = || self.root.iter().filter(|e| e.kind == Kind::Command && !e.label.is_empty());
                let undo = self.undo.and_then(|u| u.split(' ').next()).unwrap_or("Undo");
                List::new([
                    go(Icon::Clipboard, "Paste", Pick::Do(Do::Paste)).on(s.paste),
                    go(Icon::Left, undo, Pick::Undo).on(self.undo.is_some()),
                    go(Icon::Refresh, "Refresh", Pick::Do(Do::Refresh)),
                ])
                .and([page(Icon::Grid, "View", Page::View), page(Icon::List, "Sort by", Page::Sort)].into_iter().chain((!self.new.is_empty()).then(|| page(Icon::Add, "New", Page::New))))
                .and(s.link.then(|| go(Icon::Reveal, "Paste shortcut", Pick::Do(Do::PasteLink))))
                .and(commands().filter(known).map(|e| self.shell(e)))
                .and([go(Icon::Keyboard, "Open in Terminal", Pick::Do(Do::Terminal))].into_iter().chain(commands().filter(|e| !known(e)).map(|e| self.shell(e))))
                .and([go(Icon::Dots, "Show more options", Pick::More).more()])
            }
            Page::View => List::default()
                .and([
                    one("Large icons", self.icons == 2, Pick::Size(2)),
                    one("Medium icons", self.icons == 1, Pick::Size(1)),
                    one("Small icons", self.icons == 0, Pick::Size(0)),
                ])
                .and([one("Auto arrange icons", self.arrange, Pick::Arrange)])
                .and([one("Show desktop icons", self.show_icons, Pick::Icons), one("Lock Recycle Bin in top left", self.lock_bin, Pick::LockBin)]),
            Page::Sort => List::default().and(["Name", "Size", "Item type", "Date modified"].iter().enumerate().map(|(i, n)| one(n, self.sort == i, Pick::Sort(i)))),
            Page::New => {
                let mut groups = vec![Vec::new()];
                for e in &self.new {
                    match e.kind {
                        Kind::Command if !e.label.is_empty() => groups.last_mut().unwrap().push(self.shell(e)),
                        Kind::Separator => groups.push(Vec::new()),
                        _ => {}
                    }
                }
                if !self.new.iter().any(|e| e.verb.eq_ignore_ascii_case(".txt") || e.label.to_lowercase().contains("text")) {
                    groups[0].push(go(Icon::List, "Text file", Pick::Text));
                }
                groups.into_iter().fold(List::default(), List::and)
            }
        }
    }

    pub fn height(&self) -> f32 {
        self.rows(Page::Root).height() + 2.0 * PAD
    }

    /// Wide enough for the menu and for all its pages.
    pub fn wide(&self, ui: &Ui) -> f32 {
        [Page::Root, Page::View, Page::Sort, Page::New].into_iter().fold(W - 2.0 * PAD, |w, p| self.rows(p).wide(ui, w)) + 2.0 * PAD
    }

    /// What the look of menu `n` depends on, but for the pointer.
    pub fn looks(&self, n: u32) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut h = std::hash::DefaultHasher::new();
        for e in &self.root {
            (e.id, &e.label, e.enabled, e.checked).hash(&mut h);
        }
        (self.new.len(), self.pictures.len(), self.of(n) as u8, self.show_icons, self.lock_bin, self.sort, self.icons, self.arrange, self.undo).hash(&mut h);
        format!("{:?}", self.state).hash(&mut h);
        h.finish()
    }

    fn image(&self, go: &Go) -> Option<ID2D1Bitmap1> {
        if let Go::Pick(Pick::Shell(e)) = go { self.pictures.get(e).cloned() } else { None }
    }

    /// The menu itself, inside its panel.
    pub fn draw(&mut self, ui: &Ui, r: Rect, n: u32) -> Option<Pick> {
        // Under the pane on it nothing feels the pointer. A row the pointer rests on takes over the
        // light at once, its pane follows.
        let was = ui.covered.get();
        if !ui.flat.get() && let Some(on) = self.side(n) {
            ui.covered.set(Some(on));
        }
        let lit = self.views.iter().find(|v| v.n == n).and_then(|v| v.sides.lit());
        let image = |g: &Go| self.image(g);
        // A closing menu still draws its rows while the next one opens.
        let did = self.rows(Page::Root).draw(ui, id(("desk-row", n, 0u8)), r.grown(-PAD), &Look { lit, image: &image, ..Default::default() });
        ui.covered.set(was);
        let v = self.views.iter_mut().find(|v| v.n == n)?;
        v.sides.feel(ui, did.over.map(|g| matches!(g, Go::Page(_)).then_some(g)));
        match did.clicked? {
            page @ Go::Page(_) => {
                v.sides.turn(Some(page));
                ui.go_on(true);
                None
            }
            Go::Pick(pick) => Some(pick),
        }
    }

    /// What the pane over the open menu covers.
    pub fn side(&self, n: u32) -> Option<Rect> {
        self.views.iter().find(|v| v.n == n).and_then(|v| v.sides.cover())
    }

    /// Draws the panes over the menu. `now`: the open menu and where it is. `wall`: what their glass
    /// bends where the window has nothing of its own behind them.
    pub fn sides(&mut self, ui: &Ui, wall: Option<&Canvas>, now: Option<(u32, Rect)>, floor: f32) -> Option<Pick> {
        let mut views = std::mem::take(&mut self.views);
        let mut picked = None;
        let image = |g: &Go| self.image(g);
        let root = self.rows(Page::Root);
        for v in &mut views {
            let under = now.filter(|w| w.0 == v.n).map(|w| Under { place: w.1, rows: &root, floor });
            let rows = |g| if let Go::Page(p) = g { self.rows(p) } else { List::default() };
            if let Some(Go::Pick(p)) = v.sides.draw(ui, id(("desk-side", v.n)), wall, under, &Look { image: &image, ..Default::default() }, rows) {
                picked = Some(p);
            }
        }
        self.views = views;
        picked
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pane_lies_on_its_row_and_stays_on_the_screen() {
        let mut m = DeskMenu::default();
        m.pretend();
        let (wide, floor) = (1920.0, 980.0);
        for (x, y) in [(100.0, 20.0), (1630.0, 400.0), (900.0, 540.0)] {
            let r = Rect::new(x, y, W, m.height());
            for page in [Page::View, Page::Sort, Page::New] {
                let row = m.rows(Page::Root).place(r.grown(-PAD), Go::Page(page)).unwrap();
                let b = Sides::<Go>::place(r, row, m.rows(page).height(), wide, floor);
                assert!(b.x >= 0.0 && b.right() <= wide && b.y >= 12.0 && b.bottom() <= floor);
                assert!(row.y >= r.y && row.bottom() <= r.bottom());
                assert!(b.y + PAD <= row.y + 0.1 && b.bottom() >= row.bottom(), "on the row");
            }
        }
    }

    #[test]
    fn a_new_menu_has_nothing_on_it() {
        let mut m = DeskMenu::default();
        m.open(1);
        m.turn(Page::New);
        m.open(2);
        assert!(m.of(2) == Page::Root && m.of(1) == Page::New);
    }
}

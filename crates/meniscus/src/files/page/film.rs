//! What the pictures of the menus need of a page: its rows, what a menu asked Windows for, and the
//! menu grown to all there is.

use super::{Files, Pick};
use ui::Point;

impl Files {
    pub fn middles(&self) -> Vec<(String, Point)> {
        (0..self.rows.len()).map(|i| (self.rows[i].name().to_string(), self.place(i).center())).collect()
    }

    pub fn grow(&mut self) {
        if let Some(r) = self.menu.place() {
            self.ui.clicked.set(self.menu.rows().place(r.grown(-ui::popup::PAD), Pick::More).unwrap_or(r));
        }
        self.act(Pick::More);
    }

    pub fn put_away(&mut self) {
        self.menu.drop();
        self.extra.close();
    }

    /// Words being looked for inside the files of the folder on show.
    pub fn within_film(&mut self, words: &str) {
        self.contents = true;
        self.search();
        words.chars().for_each(|c| self.typed(c));
    }

    /// Forces an empty or error state deterministically for screenshots (without touching the real Recycle Bin).
    pub fn state_film(&mut self, path: Option<&str>, query: &str, trouble: Option<&str>) {
        if let Some(p) = path {
            self.tabs[self.now].path = p.into();
        }
        self.rows.clear();
        self.shown.clear();
        self.parts = std::rc::Rc::from([]);
        self.chosen.clear();
        self.bare = 0;
        self.query = query.into();
        self.looking = false;
        self.trouble = trouble.map(String::from);
        self.there = true;
    }
}

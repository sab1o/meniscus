//! Looking for words in a folder. A letter typed with nothing else to take it begins it, and the way out
//! leads back to the folder as it was left.

use super::*;

/// The folder as it was when a search began in it.
pub struct Left {
    chosen: HashSet<String>,
    /// What the keys were on.
    on: Option<String>,
    scroll: f32,
    /// Whether that is to be in sight, wherever the page stood.
    shows: bool,
    /// What was chosen again when the search ended, until the folder is read anew.
    back: Option<HashSet<String>>,
}

/// Whether what a key makes begins a search. Space is for the look; Return, Escape and what Ctrl makes of a
/// letter are no signs. AltGr counts as no Ctrl here: see `files::held`.
fn begins(c: char, ctrl: bool) -> bool {
    !ctrl && !c.is_control() && !c.is_whitespace()
}

impl Files {
    /// Nothing else takes the keys: no words being typed, no menu, question, sheet, look or button.
    fn free(&self) -> bool {
        let looks = self.peek.as_ref().is_some_and(|p| p.open);
        let button = self.wish.as_ref().is_some_and(|w| w.focus.is_some());
        self.typing.is_none() && !looks && !button && !self.menu.is_open() && !self.extra.is_open() && !self.asking()
    }

    /// The search, with its first letter in it. The words of the last one are chosen in it, so that this
    /// takes their place.
    pub(super) fn search_from(&mut self, c: char) {
        if !self.free() || !begins(c, self.held.ctrl) {
            return;
        }
        self.search();
        if let Some((_, field)) = &mut self.typing {
            field.typed(c);
        }
        self.searches();
    }

    /// The first words come: how the folder is now is kept for the way back.
    pub(super) fn leaves(&mut self) {
        match &mut self.left {
            // Not read anew since the last search: it is as it was before that one.
            Some(left) if left.back.as_ref() == Some(&self.chosen) => left.back = None,
            left => {
                let on = self.cursor.and_then(|i| self.shown.get(i)).map(|i| self.rows[*i].path().to_string());
                *left = Some(Left { chosen: self.chosen.clone(), on, scroll: self.tabs[self.now].scroll, shows: false, back: None });
            }
        }
    }

    /// Out of the search. What was chosen among the results and lies in this very folder stays chosen, and
    /// comes in sight: so a few letters, Return and Escape lead to a file.
    pub(super) fn end_search(&mut self) {
        let here = self.path();
        let found: HashSet<String> = self.chosen.iter().filter(|p| parent(p).is_some_and(|up| up.eq_ignore_ascii_case(&here))).cloned().collect();
        let on = self.cursor.and_then(|i| self.row(i)).map(|r| r.path().to_string()).filter(|p| found.contains(p));
        if let Some(left) = self.left.as_mut().filter(|_| !found.is_empty()) {
            (left.chosen, left.on, left.shows) = (found, on, true);
        }
        self.query.clear();
        self.searched();
    }

    /// The words are gone: chosen is again what was. The folder is read anew then.
    pub(super) fn put_back(&mut self) {
        if let Some(mut left) = self.left.take() {
            self.choose_as(&left);
            left.back = Some(self.chosen.clone());
            self.left = Some(left);
        }
    }

    /// The folder was read: what lay in others is gone from the rows, and what the search had put aside is
    /// there. The same is chosen once more, unless something else was meanwhile.
    pub(super) fn read_anew(&mut self) {
        if let Some(left) = self.left.take_if(|l| l.back.is_some())
            && left.back.as_ref() == Some(&self.chosen)
        {
            self.choose_as(&left);
        }
    }

    fn choose_as(&mut self, left: &Left) {
        let shown = self.shown.iter().map(|i| self.rows[*i].path());
        self.cursor = left.on.as_ref().and_then(|on| shown.clone().position(|p| p == on));
        self.chosen = shown.filter(|p| left.chosen.contains(*p)).map(String::from).collect();
        self.anchor = self.cursor.unwrap_or(0);
        self.tabs[self.now].scroll = left.scroll;
        if let Some(i) = self.cursor.filter(|_| left.shows) {
            self.reveal(i);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::UI::Input::KeyboardAndMouse::*;

    #[test]
    fn signs_begin_a_search_and_keys_do_not() {
        for c in ['a', 'Z', '7', '.', '-', '_', '(', '\u{e9}', '\u{142}', '@', '\u{20ac}', '\u{5b57}'] {
            assert!(begins(c, false), "{c}");
        }
        // Space is the look. Return, Escape, Tab, Backspace; Ctrl+A, Ctrl+C, Ctrl+Backspace.
        for c in [' ', '\u{a0}', '\r', '\u{1b}', '\t', '\u{8}', '\u{1}', '\u{3}', '\u{7f}'] {
            assert!(!begins(c, false), "{c:?}");
        }
        assert!(!begins('5', true));
    }

    /// A page of a folder of its own with these files, read.
    fn page(name: &str) -> (Files, std::path::PathBuf) {
        let at = std::env::temp_dir().join(format!("meniscus-{name}-{}", std::process::id()));
        std::fs::create_dir(&at).unwrap();
        std::fs::create_dir_all(at.join("Deep")).unwrap();
        for f in ["Apple.txt", "Bread.txt", "Report 7.txt", "Zebra.txt", r"Deep\Report old.txt"] {
            std::fs::write(at.join(f), f).unwrap();
        }
        let mut f = crate::files::film_of(&render::Device::new().unwrap(), (1080, 690), true, &at.to_string_lossy()).unwrap();
        waits(&mut f, |f| f.rows.len() == 5);
        (f, at)
    }

    /// It lets go of its folders first: one that is looked after cannot always be taken away.
    fn ends(f: Files, at: &std::path::Path) {
        drop(f);
        std::thread::sleep(std::time::Duration::from_millis(60));
        let _ = std::fs::remove_dir_all(at);
    }

    fn waits(f: &mut Files, until: impl Fn(&Files) -> bool) {
        for _ in 0..400 {
            f.ready();
            if until(f) {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        panic!("it did not come");
    }

    fn names(f: &Files) -> Vec<&str> {
        f.shown.iter().map(|i| f.rows[*i].name()).collect()
    }

    fn words(f: &Files) -> Option<String> {
        f.typing.as_ref().filter(|t| t.0 == Typing::Search).map(|t| t.1.words())
    }

    fn choose(f: &mut Files, name: &str) {
        let i = names(f).iter().position(|n| *n == name).unwrap();
        f.choose_only(i);
    }

    #[test]
    fn the_first_letter_is_in_the_search_and_escape_leads_back() {
        let (mut f, at) = page("typed");
        choose(&mut f, "Zebra.txt");
        let was = f.picked();
        f.tabs[0].scroll = 12.0;
        f.typed('😀');
        f.typed('字');
        assert_eq!(words(&f).as_deref(), Some("😀字"));
        f.key(VK_ESCAPE.0, false);
        assert_eq!(f.picked(), was);
        f.typed('r');
        assert_eq!((words(&f).as_deref(), f.query.as_str()), (Some("r"), "r"));
        f.typed('e');
        f.typed('p');
        assert_eq!(words(&f).as_deref(), Some("rep"));
        // The one of the folder below comes too, from a thread.
        waits(&mut f, |f| f.shown.len() == 2);
        assert!(f.picked().is_empty());
        f.key(VK_ESCAPE.0, false);
        assert!(f.typing.is_none() && f.query.is_empty());
        assert_eq!(f.picked(), was);
        waits(&mut f, |f| f.rows.len() == 5);
        assert_eq!((f.picked(), f.tabs[0].scroll), (was, 12.0));
        assert_eq!(f.cursor.map(|i| names(&f)[i]), Some("Zebra.txt"));
        ends(f, &at);
    }

    #[test]
    fn a_few_letters_and_return_lead_to_a_file() {
        let (mut f, at) = page("leads");
        choose(&mut f, "Apple.txt");
        f.typed('b');
        f.key(VK_RETURN.0, false);
        assert_eq!((f.picked().len(), words(&f)), (1, None));
        // The next letter begins anew instead of going on.
        f.typed('z');
        assert_eq!(words(&f).as_deref(), Some("z"));
        f.key(VK_RETURN.0, false);
        f.key(VK_ESCAPE.0, false);
        waits(&mut f, |f| f.rows.len() == 5);
        assert_eq!(f.picked(), [at.join("Zebra.txt").to_string_lossy()]);
        ends(f, &at);
    }

    #[test]
    fn an_emptied_search_shows_the_folder_and_stays() {
        let (mut f, at) = page("emptied");
        choose(&mut f, "Bread.txt");
        let was = f.picked();
        f.typed('q');
        assert!(f.shown.is_empty());
        for _ in 0..3 {
            f.key(VK_BACK.0, false);
            f.typed('\u{8}');
        }
        // Not up a folder, however long the key is held.
        assert_eq!((words(&f).as_deref(), f.path()), (Some(""), at.to_string_lossy().into_owned()));
        assert_eq!((f.shown.len(), f.picked()), (5, was.clone()));
        // Written in again before or after the folder was read, the way back is the same.
        f.typed('q');
        f.typed('\u{8}');
        waits(&mut f, |f| f.left.is_none());
        f.typed('a');
        f.key(VK_ESCAPE.0, false);
        assert_eq!(f.picked(), was);
        ends(f, &at);
    }

    #[test]
    fn what_has_the_keys_keeps_them() {
        let (mut f, at) = page("keeps");
        choose(&mut f, "Bread.txt");
        let quiet = |f: &Files| words(f).is_none() && f.query.is_empty() && f.picked().len() == 1;
        // Space is the look; in an open one letters do nothing.
        f.typed(' ');
        assert!(f.peek.as_ref().is_some_and(|p| p.open));
        f.typed('a');
        assert!(quiet(&f));
        f.typed(' ');
        assert!(quiet(&f) && !f.peek.as_ref().is_some_and(|p| p.open));
        // What Ctrl makes of a letter.
        f.held.ctrl = true;
        for c in ['\u{1}', '\u{3}', '\u{6}'] {
            f.typed(c);
        }
        f.held.ctrl = false;
        assert!(quiet(&f));
        // A name being changed takes the letter, and so does the path.
        f.key(VK_F2.0, false);
        f.typed('x');
        assert!(quiet(&f) && f.typing.as_ref().is_some_and(|t| t.0 == Typing::Name && t.1.words() == "x.txt"));
        f.key(VK_ESCAPE.0, false);
        f.type_path();
        f.typed('x');
        assert!(quiet(&f) && f.typing.as_ref().is_some_and(|t| t.0 == Typing::Path));
        f.key(VK_ESCAPE.0, false);
        // An open menu, and a question.
        f.ask(point(400.0, 300.0));
        f.typed('x');
        assert!(quiet(&f) && f.menu.is_open());
        f.menu.drop();
        f.tell("A question", "about something");
        f.typed('x');
        assert!(quiet(&f));
        f.alert = None;
        f.typed('x');
        assert_eq!(words(&f).as_deref(), Some("x"));
        ends(f, &at);
    }

    #[test]
    fn the_pane_in_use_is_searched() {
        let (mut f, at) = page("panes");
        choose(&mut f, "Zebra.txt");
        f.split_film(&at.join("Deep").to_string_lossy(), 0.5);
        f.swap_panes();
        waits(&mut f, |f| f.rows.len() == 1);
        f.typed('r');
        assert_eq!((f.query.as_str(), names(&f)), ("r", vec!["Report old.txt"]));
        // Each has its own words and its own way back.
        f.swap_panes();
        assert_eq!((f.query.as_str(), f.picked().len()), ("", 1));
        f.typed('b');
        f.key(VK_ESCAPE.0, false);
        assert_eq!(f.picked(), [at.join("Zebra.txt").to_string_lossy()]);
        f.swap_panes();
        assert_eq!(f.query, "r");
        f.key(VK_ESCAPE.0, false);
        assert!(f.query.is_empty() && f.picked().is_empty());
        ends(f, &at);
    }
}

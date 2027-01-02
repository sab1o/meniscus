//! The Run box of Windows + R: one line, what is offered for it, and why it did not start.

use crate::field::Field;
use crate::runline::{self, History, Hint, Kind};
use std::collections::HashMap;
use std::sync::Mutex;
use std::sync::mpsc::{Sender, channel};
use ui::ink::white;
use ui::{Icon, Rect, Side, Ui, Weight, id, point};
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::Graphics::Direct2D::ID2D1Bitmap1;
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize};
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;

pub const WIDTH: f32 = 460.0;
const PAD: f32 = 16.0;
const HEAD: f32 = 26.0;
const FIELD: f32 = 46.0;
const ROW: f32 = 40.0;
const WHY: f32 = 26.0;
const ICON_PX: i32 = 48;

/// What the box asks to be done.
pub enum Go {
    /// The line, and whether as administrator.
    Run(String, bool),
    Browse,
}

/// What a thread of the box found.
pub enum Got {
    /// What is offered for this line, with the icons that were not sent before.
    Offered(String, Vec<Hint>, Vec<(String, shelldata::Image)>),
    /// Whether the line started.
    Started(String, Result<(), String>),
    Picked(Option<String>),
}

static GOT: Mutex<Vec<Got>> = Mutex::new(Vec::new());

pub fn give(window: isize, message: u32, got: Got) {
    if let Ok(mut all) = GOT.lock() {
        all.push(got);
    }
    // SAFETY: a post without pointers to our window, which may be gone.
    let _ = unsafe { PostMessageW(Some(HWND(window as _)), message, WPARAM(0), LPARAM(0)) };
}

pub fn take() -> Vec<Got> {
    GOT.lock().map(|mut g| std::mem::take(&mut *g)).unwrap_or_default()
}

#[derive(Default)]
pub struct RunBox {
    field: Field,
    history: History,
    hints: Vec<Hint>,
    /// The one the arrows are on.
    chosen: Option<usize>,
    /// How far back in the history the arrows went.
    back: usize,
    pub why: Option<String>,
    /// Windows' picker is open: it has the keys, the box stays.
    pub browsing: bool,
    /// A command is being started on a background thread.
    starting: bool,
    /// To the thread that looks things up; it ends, and lets go of all it read, with the box.
    ask: Option<Sender<String>>,
    icons: HashMap<String, ID2D1Bitmap1>,
}

/// Reads what there is to offer and answers each line as it comes.
fn look(window: isize, message: u32, before: Vec<String>) -> Sender<String> {
    let (ask, asked) = channel::<String>();
    let _ = std::thread::Builder::new().name("run".into()).spawn(move || {
        // SAFETY: COM for the icons, for as long as this thread lives.
        let com = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }.is_ok();
        let (programs, links) = (runline::programs(), runline::links());
        let mut sent = std::collections::HashSet::new();
        while let Ok(mut line) = asked.recv() {
            // Only the newest matters.
            while let Ok(newer) = asked.try_recv() {
                line = newer;
            }
            let hints = runline::suggest(&line, &before, &programs, &links, &mut runline::list);
            let icons = hints.iter().filter_map(|h| h.file.clone()).filter(|f| sent.insert(f.clone())).filter_map(|f| Some((f.clone(), shelldata::icons::icon_for_path(&f, ICON_PX)?))).collect();
            give(window, message, Got::Offered(line, hints, icons));
        }
        if com {
            // SAFETY: as above.
            unsafe { CoUninitialize() };
        }
    });
    ask
}

impl RunBox {
    /// Gets ready, once: the last line stands in it, all of it chosen.
    pub fn begin(&mut self, window: isize, message: u32) {
        if self.ask.is_some() {
            return;
        }
        let history = History::load();
        self.ask = Some(look(window, message, history.lines.clone()));
        self.fill(history);
    }

    /// Records a line that started, newest first.
    pub fn remember(&mut self, line: &str) {
        self.starting = false;
        self.history.add(line);
        self.history.save();
    }

    /// The history it starts from; for the test pictures, one that is made up.
    pub fn fill(&mut self, history: History) {
        let last = history.lines.first().cloned().unwrap_or_default();
        // What was typed before we were ready stays.
        if self.field.words().is_empty() {
            self.field = Field::new(&last, last.chars().count());
        }
        self.history = history;
    }

    fn changed(&mut self) {
        (self.why, self.chosen, self.back) = (None, None, 0);
        let words = self.field.words();
        if words.trim().is_empty() {
            self.hints.clear();
        }
        if let Some(ask) = &self.ask {
            let _ = ask.send(words);
        }
    }

    pub fn typed(&mut self, c: char) {
        let was = self.field.words();
        self.field.typed(c);
        if self.field.words() != was {
            self.changed();
        }
    }

    /// Takes what a thread found. A line that was typed on since is left out.
    pub fn offered(&mut self, ui: &Ui, line: &str, hints: Vec<Hint>, icons: Vec<(String, shelldata::Image)>) {
        for (file, i) in icons {
            if let Ok(picture) = ui.paint.picture(i.width, i.height, &i.to_premultiplied_bgra()) {
                self.icons.insert(file, picture);
            }
        }
        if line == self.field.words() && !line.trim().is_empty() {
            self.hints = hints;
            self.chosen = None;
        }
    }

    /// It did not start: the words stay, chosen, and the box shakes.
    pub fn refused(&mut self, ui: &Ui, why: String) {
        self.starting = false;
        let words = self.field.words();
        self.field = Field::new(&words, words.chars().count());
        (self.why, self.chosen) = (Some(why), None);
        self.hints.clear();
        ui.put(id("run-shake"), 0, 1.0);
    }

    /// Browse gave a file.
    pub fn picked(&mut self, path: Option<String>) {
        self.browsing = false;
        if let Some(path) = path {
            self.field.say(&runline::quoted(&path));
            self.changed();
        }
    }

    /// The rest of the first line offered that goes on from what is typed, while the caret is at its end.
    fn rest(&self) -> Option<&str> {
        let words = self.field.words();
        if words.is_empty() || self.field.busy() || self.chosen.is_some() {
            return None;
        }
        self.hints.iter().find(|h| h.line.len() > words.len() && h.line.is_char_boundary(words.len()) && h.line[..words.len()].eq_ignore_ascii_case(&words)).map(|h| &h.line[words.len()..])
    }

    fn complete(&mut self, line: String) {
        self.field.say(&line);
        self.changed();
    }

    /// A key that is no letter: whether it was for the box.
    pub fn key(&mut self, k: VIRTUAL_KEY, ctrl: bool, shift: bool) -> bool {
        let n = self.hints.len();
        match k {
            VK_DOWN if n > 0 => self.chosen = Some(self.chosen.map_or(0, |i| (i + 1).min(n - 1))),
            VK_UP if n > 0 => self.chosen = self.chosen.and_then(|i| i.checked_sub(1)),
            // With nothing offered, the arrows walk through the lines of before.
            VK_UP | VK_DOWN => {
                self.back = self.history.back(self.back, k == VK_UP);
                let line = self.back.checked_sub(1).map_or("", |i| &self.history.lines[i]);
                self.field = Field::new(line, line.chars().count());
                self.why = None;
            }
            VK_TAB => {
                let line = self.hints.get(self.chosen.unwrap_or(0)).map(|h| h.line.clone());
                if let Some(line) = line {
                    self.complete(line);
                }
            }
            VK_RIGHT if !ctrl && !shift && self.rest().is_some() => {
                let line = format!("{}{}", self.field.words(), self.rest().unwrap_or_default());
                self.complete(line);
            }
            _ => {
                let was = self.field.words();
                let took = self.field.key(k, ctrl, shift);
                if self.field.words() != was {
                    self.changed();
                }
                return took;
            }
        }
        true
    }

    /// What Enter runs: the line the arrows are on, else what stands in the field.
    pub fn enter(&mut self, admin: bool) -> Option<Go> {
        if self.starting {
            return None;
        }
        let line = self.chosen.and_then(|i| self.hints.get(i)).map_or_else(|| self.field.words(), |h| h.line.clone());
        let line = line.trim().to_string();
        if line.is_empty() {
            return None;
        }
        self.starting = true;
        Some(Go::Run(line, admin))
    }

    pub fn height(&self) -> f32 {
        let rows = if self.hints.is_empty() { 0.0 } else { 10.0 + self.hints.len() as f32 * ROW };
        PAD * 2.0 + HEAD + FIELD + rows + if self.why.is_some() { WHY } else { 0.0 }
    }

    pub fn draw(&mut self, ui: &Ui, r: Rect) -> Option<Go> {
        let mut go = None;
        let shake = ui.spring(id("run-shake"), 0, 0.0, 0.28, 0.22) * 11.0;
        let title = Rect::new(r.x + PAD + 14.0, r.y + PAD - 2.0, r.w - 2.0 * PAD - 28.0, HEAD - 4.0);
        ui.paint.text(title, "Run", 15.0, Weight::Bold, Side::Left, ui.ink.text);

        let bar = Rect::new(r.x + PAD + shake, r.y + PAD + HEAD, r.w - 2.0 * PAD, FIELD);
        ui::controls::tile(ui, bar, bar.h / 2.0, ui.ink.fill, 1.0);
        let mut hint = None;
        for (i, (icon, says)) in [(Icon::Folder, "Browse"), (Icon::Shield, "Run as administrator  Ctrl+Shift+Enter")].into_iter().enumerate() {
            let at = point(bar.right() - 24.0 - 36.0 * i as f32, bar.center().y);
            let t = ui::controls::round(ui, id(("run-button", i)), Rect::around(at, 34.0, 34.0), (icon, 18.0), white(0.0), 1.0);
            if t.hover {
                hint = Some(says);
            }
            if t.clicked {
                go = if i == 0 { Some(Go::Browse) } else { self.enter(true) };
            }
        }
        if let Some(says) = hint {
            ui.paint.text(title, says, 12.5, Weight::Medium, Side::Right, ui.ink.second);
        }
        let words = Rect::new(bar.x + 18.0, bar.y, bar.w - 18.0 - 82.0, bar.h);
        self.field.mouse(ui, words, words, 17.0, Side::Left);
        if let Some(rest) = self.rest() {
            let x = words.x + ui.paint.width(&self.field.words(), 17.0, Weight::Medium);
            if x < words.right() - 8.0 {
                ui.paint.text(Rect::new(x, words.y, words.right() - x, words.h), rest, 17.0, Weight::Medium, Side::Left, ui.ink.second);
            }
        }
        self.field.draw(ui, words, 17.0, Side::Left, "A program, folder or address");

        let mut y = bar.bottom();
        if let Some(why) = &self.why {
            let err = Rect::new(r.x + PAD + shake, y + 4.0, r.w - 2.0 * PAD, WHY - 4.0);
            ui.paint.text(Rect::new(err.x + 14.0, err.y, err.w - 28.0, err.h), why, 13.0, Weight::Medium, Side::Left, ui.ink.warn);
            y += WHY;
        }
        y += 6.0;
        let plate = ui::list::plate(ui, id("run-rows"), Rect::new(r.x + PAD, y, r.w - 2.0 * PAD, ROW));
        for (i, h) in self.hints.iter().enumerate() {
            let row = Rect::new(r.x + PAD, y + i as f32 * ROW, r.w - 2.0 * PAD, ROW);
            let t = ui.touch(id(("run-row", i)), row);
            if t.hover || self.chosen == Some(i) && !self.hints.iter().enumerate().any(|(n, _)| n != i && ui.over(Rect { y: y + n as f32 * ROW, ..row })) {
                plate.on(ui::list::lies(row));
            }
            let at = point(row.x + 24.0, row.center().y);
            match h.file.as_ref().and_then(|f| self.icons.get(f)) {
                Some(picture) => ui.paint.image(Rect::around(at, 24.0, 24.0), picture, 1.0),
                None => ui.paint.icon(at, match h.kind {
                    Kind::Before => Icon::Recent,
                    Kind::Program => Icon::Play,
                    Kind::Folder => Icon::Folder,
                    Kind::File => Icon::Open,
                    Kind::Link if h.line.starts_with("ms-settings:") => Icon::Gear,
                    Kind::Link => Icon::Folder,
                }, 17.0, ui.ink.text, t.t),
            }
            let kind = ["Run before", "Program", "Folder", "File", "Windows"][h.kind as usize];
            let wide = ui.paint.width(kind, 12.0, Weight::Regular) + 4.0;
            let text = Rect::new(row.x + 46.0, row.y, row.w - 46.0 - wide - 24.0, row.h);
            ui.paint.own(text, &h.line, 14.5, Weight::Medium, Side::Left, ui.ink.text);
            ui.paint.text(Rect::new(row.right() - wide - 14.0, row.y, wide, row.h), kind, 12.0, Weight::Regular, Side::Right, ui.ink.second);
            if t.clicked && !self.starting {
                self.starting = true;
                go = Some(Go::Run(h.line.clone(), false));
            }
        }
        go
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hint(line: &str) -> Hint {
        Hint { line: line.into(), kind: Kind::Program, file: None }
    }

    fn line(go: Option<Go>) -> Option<(String, bool)> {
        go.and_then(|g| match g {
            Go::Run(l, admin) => Some((l, admin)),
            Go::Browse => None,
        })
    }

    #[test]
    fn typing_replaces_the_last_line_and_enter_runs_it() {
        let mut b = RunBox::default();
        b.fill(History { lines: vec!["notepad".into(), "cmd".into()] });
        assert_eq!(line(b.enter(false)), Some(("notepad".into(), false)));
        // A second Enter while the first is in flight is ignored until it answers.
        assert_eq!(line(b.enter(false)), None);
        b.starting = false;
        for c in "cmd".chars() {
            b.typed(c);
        }
        assert_eq!(line(b.enter(true)), Some(("cmd".into(), true)));
    }

    #[test]
    fn what_was_typed_before_it_was_ready_stays() {
        let mut b = RunBox::default();
        b.typed('x');
        b.fill(History { lines: vec!["notepad".into()] });
        assert_eq!(line(b.enter(false)), Some(("x".into(), false)));
    }

    #[test]
    fn tab_and_the_right_arrow_complete_and_the_arrows_choose() {
        let mut b = RunBox::default();
        b.typed('r');
        b.hints = vec![hint("regedit"), hint("resmon")];
        assert_eq!(b.rest(), Some("egedit"));
        assert!(b.key(VK_DOWN, false, false) && b.key(VK_DOWN, false, false));
        assert_eq!(line(b.enter(false)), Some(("resmon".into(), false)));
        b.starting = false;
        assert!(b.key(VK_TAB, false, false));
        assert_eq!(b.field.words(), "resmon");
        b.field = Field::default();
        b.typed('r');
        assert!(b.key(VK_RIGHT, false, false));
        assert_eq!(b.field.words(), "regedit");
    }

    #[test]
    fn with_nothing_offered_the_arrows_walk_the_history() {
        let mut b = RunBox::default();
        b.fill(History { lines: vec!["a".into(), "b".into()] });
        for (k, want) in [(VK_UP, "a"), (VK_UP, "b"), (VK_UP, "b"), (VK_DOWN, "a"), (VK_DOWN, "")] {
            b.key(k, false, false);
            assert_eq!(b.field.words(), want);
        }
    }

    #[test]
    fn refused_keeps_the_words_chosen_and_picked_clears_browsing() {
        let ui = ui::Ui::new(&render::Device::new().unwrap(), (64, 64), 1.0, true).unwrap();
        let mut b = RunBox::default();
        b.browsing = true;
        b.picked(Some(r"C:\Program Files\app.exe".into()));
        assert!(!b.browsing);
        assert_eq!(b.field.words(), "\"C:\\Program Files\\app.exe\"");
        b.refused(&ui, "Could not find it".into());
        assert_eq!(b.why.as_deref(), Some("Could not find it"));
        // Typing after an error replaces the still-chosen words and clears the message.
        b.typed('c');
        assert_eq!(b.field.words(), "c");
        assert!(b.why.is_none());
    }
}

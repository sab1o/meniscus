//! Files as the window another program picks its files in: what that program asks for, a bar at the
//! foot with the name, the kinds and the two buttons, and what is answered.
//!
//! The program itself is not here: `dialog` stands in for Windows' own window inside of it, starts
//! this one and talks with it over its two pipes, one line for each thing.

use super::*;
use std::io::Write;
use std::path::Path;
use ui::ink::white;

mod custom;
use custom::{ARROW, Control, Widget, ring};
pub use custom::Stop;

/// How high the bar is.
pub const BAR: f32 = 72.0;
/// So many kinds are in the menu at once.
const PAGE: usize = 12;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Kind {
    #[default]
    Open,
    Save,
    Folders,
}

/// What a program asks for.
#[derive(Default, Debug)]
pub struct Ask {
    pub kind: Kind,
    many: bool,
    title: String,
    ok: String,
    cancel: String,
    label: String,
    pub name: String,
    /// The kinds of files it offers: their names, and what those files' names are like. The names stay
    /// for good: the menu has them, and this program lives as long as the question.
    types: Vec<(&'static str, Vec<String>)>,
    typ: usize,
    /// The ending a saved file gets that has none.
    ext: String,
    /// Where it starts: as the program wants, or if nothing was picked for it before.
    folder: String,
    instead: String,
    pub owner: isize,
    /// What comes to the front again afterwards: the same, or what was there when the program named none.
    pub back: isize,
    /// The program.
    who: String,
    replaces: bool,
    must: bool,
    /// Those the program added of its own.
    controls: Vec<Control>,
}

impl Ask {
    pub fn labels(&self) -> [&str; 3] {
        let ok = match self.kind {
            _ if !self.ok.is_empty() => self.ok.as_str(),
            Kind::Save => "Save",
            Kind::Folders => "Choose",
            Kind::Open => "Open",
        };
        let cancel = if self.cancel.is_empty() { "Cancel" } else { &self.cancel };
        let none = match self.kind {
            _ if !self.label.is_empty() => self.label.as_str(),
            Kind::Folders => "This folder",
            _ => "Name",
        };
        [none, cancel, ok]
    }

    pub fn read(lines: impl Iterator<Item = String>) -> Self {
        let mut a = Self::default();
        for line in lines.take_while(|l| !l.is_empty()) {
            let (key, v) = line.split_once('\t').unwrap_or((&line, ""));
            let v = v.to_string();
            match key {
                "kind" => {
                    a.kind = match v.as_str() {
                        "save" => Kind::Save,
                        "folders" => Kind::Folders,
                        _ => Kind::Open,
                    }
                }
                "many" => a.many = true,
                "title" => a.title = v,
                // Windows marks the letter for Alt with it.
                "ok" => a.ok = v.replace('&', ""),
                "cancel" => a.cancel = v.replace('&', ""),
                "label" => a.label = v.replace('&', "").trim_end_matches(':').into(),
                "name" => a.name = v,
                "type" => {
                    let (name, like) = v.split_once('\t').unwrap_or((&v, "*"));
                    let like = like.split(';').map(|s| s.trim().to_lowercase()).filter(|s| !s.is_empty()).collect();
                    a.types.push((String::leak(if name.is_empty() { "Files".into() } else { name.to_string() }), like));
                }
                "at" => a.typ = v.parse::<usize>().unwrap_or(1).saturating_sub(1),
                "ext" => a.ext = v.trim_start_matches('.').into(),
                "folder" => a.folder = v,
                "instead" => a.instead = v,
                "owner" => a.owner = v.parse().unwrap_or(0),
                "back" => a.back = v.parse().unwrap_or(0),
                "who" => a.who = v.to_lowercase(),
                "replaces" => a.replaces = true,
                "must" => a.must = true,
                "control" => a.controls.extend(Control::read(&v)),
                "item" => {
                    if let Some(c) = a.controls.last_mut() {
                        c.item(&v);
                    }
                }
                _ => {}
            }
        }
        a.typ = a.typ.min(a.types.len().saturating_sub(1));
        a
    }

    /// The folder it starts in.
    pub fn start(&self, first: usize) -> String {
        let there = |p: &String| !p.is_empty() && Path::new(p).is_dir();
        let last = || last().into_iter().find(|l| l.0 == self.who).map(|l| l.1);
        Some(self.folder.clone()).filter(there).or_else(|| last().filter(there)).or_else(|| Some(self.instead.clone()).filter(there)).unwrap_or_else(|| Files::start(first))
    }

    fn shows(&self, r: &Row) -> bool {
        r.dir || self.kind != Kind::Folders && self.types.get(self.typ).is_none_or(|t| t.1.is_empty() || t.1.iter().any(|like| fits(like, &r.name().to_lowercase())))
    }
}

fn file() -> Option<std::path::PathBuf> {
    Some(crate::boot::home()?.join("picked.txt"))
}

/// The folder each program picked from last, the latest first.
fn last() -> Vec<(String, String)> {
    let all = file().and_then(|f| std::fs::read_to_string(f).ok()).unwrap_or_default();
    all.lines().filter_map(|l| l.split_once('\t')).map(|(a, b)| (a.into(), b.into())).collect()
}

/// Whether a name is like `*.txt`, in small letters both.
fn fits(like: &str, name: &str) -> bool {
    if like == "*.*" {
        return true;
    }
    let (l, n): (Vec<char>, Vec<char>) = (like.chars().collect(), name.chars().collect());
    let (mut i, mut k, mut star) = (0, 0, None);
    while k < n.len() {
        if i < l.len() && l[i] == '*' {
            star = Some((i, k));
            i += 1;
        } else if i < l.len() && (l[i] == '?' || l[i] == n[k]) {
            (i, k) = (i + 1, k + 1);
        } else if let Some((at, from)) = star {
            (i, k, star) = (at + 1, from + 1, Some((at, from + 1)));
        } else {
            return false;
        }
    }
    l[i..].iter().all(|c| *c == '*')
}

/// The names in `"a.txt" "b.txt"`, or the one there is.
fn names(words: &str) -> Vec<String> {
    let words = words.trim();
    if words.starts_with('"') {
        return words.split('"').skip(1).step_by(2).map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect();
    }
    if words.is_empty() { Vec::new() } else { vec![words.into()] }
}

/// A name for a new file: `v1.2` has no ending, `a.txt` has one.
fn with_ending(name: &str, ending: &str) -> String {
    let has = folder::ending(name);
    let real = !has.is_empty() && has.len() <= 8 && has.chars().all(char::is_alphanumeric) && !has.chars().all(|c| c.is_ascii_digit());
    if real || ending.is_empty() { name.into() } else { format!("{}.{ending}", name.trim_end_matches('.')) }
}

/// What was chosen among the program's own controls: a line `set id value` for each.
fn answers(controls: &[Control], dropped: Option<u32>) -> String {
    let line = |c: &Control| {
        let value = match c.what {
            Widget::Drop => dropped?.to_string(),
            Widget::Combo if c.value.is_empty() => return None,
            Widget::Combo | Widget::Check | Widget::Edit => c.value.replace(['\t', '\r', '\n'], " "),
            Widget::Line | Widget::Text => return None,
        };
        Some(format!("set\t{}\t{value}\n", c.id))
    };
    controls.iter().filter_map(line).collect()
}

pub struct Wish {
    pub ask: Ask,
    name: String,
    /// What was chosen on the page in the last frame, and the name that made.
    had: Vec<String>,
    said: String,
    /// Answered, until the program says whether that is fine.
    pub waits: bool,
    pub answer: Vec<String>,
    /// What the keys are on, apart from the text boxes.
    pub focus: Option<Stop>,
    /// Hit boxes for UI Automation, in the order Name, Cancel, Accept.
    pub controls_at: [Rect; 3],
    /// Where the kinds and the arrow of the button stand, for their menus.
    kind_at: Rect,
    more_at: Rect,
    /// The item picked behind the arrow of the button.
    dropped: Option<u32>,
}

impl Wish {
    pub fn new(ask: Ask) -> Self {
        Self { name: ask.name.clone(), ask, had: Vec::new(), said: String::new(), waits: false, answer: Vec::new(), focus: None, controls_at: [Rect::default(); 3], kind_at: Rect::default(), more_at: Rect::default(), dropped: None }
    }

    pub fn title(&self) -> &str {
        match self.ask.kind {
            _ if !self.ask.title.is_empty() => &self.ask.title,
            Kind::Open => "Open",
            Kind::Save => "Save as",
            Kind::Folders => "Choose a folder",
        }
    }

    pub fn single(&self) -> bool {
        !self.ask.many
    }

    pub fn shows(&self, r: &Row) -> bool {
        self.ask.shows(r)
    }
}

impl Files {
    /// The same stops as Tab. A pending reply or a modal question owns the input.
    pub fn picker_ready(&self) -> bool {
        self.wish.as_ref().is_none_or(|w| !w.waits) && !self.asking() && !self.menu.is_open() && !self.extra.is_open() && self.peek.is_none()
    }

    // The footer has stable indices. A Files window begins at Back instead.
    pub fn first_node(&self) -> usize { if self.wish.is_some() { 0 } else { 3 } }
    pub fn first_row(&self) -> usize { 6 + usize::from(self.wish.as_ref().is_some_and(|w| !w.ask.types.is_empty())) }
    pub fn end_node(&self) -> usize { self.first_row() + self.shown.len() }

    pub fn node_id(&self, i: usize) -> Option<String> {
        if i < self.first_node() { return None; }
        if i < self.first_row() {
            return Some(["FileName", "Cancel", "Accept", "Back", "Forward", "Address", "FileType"][i].into());
        }
        self.row(i - self.first_row()).map(|r| format!("{}:{}", if r.dir { "Folder" } else { "File" }, r.path()))
    }

    pub fn node_name(&self, i: usize) -> String {
        if i < self.first_row() {
            let name = if i < 3 { self.wish.as_ref().unwrap().ask.labels()[i] } else { ["Back", "Forward", "Address", "File type"][i - 3] };
            return ui::say::say(name).into_owned();
        }
        self.row(i - self.first_row()).map_or_else(String::new, |r| r.name().to_string())
    }

    pub fn node_box(&self, i: usize) -> Rect {
        if i < self.first_row() {
            return match i {
                0..=2 => self.wish.as_ref().unwrap().controls_at[i],
                3 | 4 => Rect::new(self.full_area().x + PAD + (i - 3) as f32 * 44.0, ROW, 44.0, 44.0),
                5 => {
                    let (r, left) = (crumbs_at(self.ui.board.bounds().w), self.side_end());
                    Rect { x: r.x - SIDE + left, w: r.w + SIDE - left, ..r }
                }
                _ => self.wish.as_ref().unwrap().kind_at,
            };
        }
        let mut r = self.place(i - self.first_row());
        let end = r.bottom().min(self.ui.board.bounds().h - self.foot());
        r.y = r.y.max(self.top());
        r.h = (end - r.y).max(0.0);
        r
    }

    pub fn node_value(&self, i: usize) -> String {
        match i {
            0 => self.picker_name(),
            5 => self.path(),
            6 if i < self.first_row() => self.wish.as_ref().map_or_else(String::new, |w| w.ask.types[w.ask.typ].0.into()),
            _ => String::new(),
        }
    }

    pub fn node_enabled(&self, i: usize) -> bool {
        self.picker_ready() && match i {
            3 => !self.tabs[self.now].back.is_empty(),
            4 => !self.tabs[self.now].next.is_empty(),
            _ => true,
        }
    }

    pub fn set_node(&mut self, i: usize, text: &str) -> bool {
        match i {
            0 => self.picker_set(text),
            5 if Path::new(text).is_absolute() && Path::new(text).is_dir() => self.go(text),
            6 if i < self.first_row() => {
                let Some(w) = &self.wish else { return false };
                let index = w.ask.types.iter().position(|t| t.0.eq_ignore_ascii_case(text)).or_else(|| text.parse::<usize>().ok()?.checked_sub(1));
                let Some(n) = index.filter(|n| *n < w.ask.types.len()) else { return false };
                self.picker_focus_on(Stop::Kind);
                self.kind_is(n);
            }
            _ => return false,
        }
        true
    }

    pub fn node_selected(&self, i: usize) -> bool {
        i.checked_sub(self.first_row()).and_then(|n| self.row(n)).is_some_and(|r| self.chosen.contains(r.path()))
    }

    pub fn select_node(&mut self, i: usize, add: Option<bool>) -> bool {
        let Some(n) = i.checked_sub(self.first_row()) else { return false };
        if self.stale { return false; }
        let Some(path) = self.row(n).map(|r| r.path().to_string()) else { return false };
        if add == Some(true) && self.wish.as_ref().is_some_and(Wish::single) && !self.chosen.is_empty() && !self.chosen.contains(&path) { return false; }
        if let Some(w) = self.wish.as_mut() { w.focus = None; }
        if matches!(self.typing, Some((Typing::Wish, _))) { self.typing = None; }
        match add {
            None => self.choose_only(n),
            Some(true) => { self.chosen.insert(path); self.cursor = Some(n); self.reveal(n); }
            Some(false) => { self.chosen.remove(&path); }
        }
        self.focus_ring = true;
        self.sync_picked();
        true
    }

    pub fn act_node(&mut self, i: usize, focus: bool) {
        if i >= self.first_row() {
            let n = i - self.first_row();
            if self.select_node(i, None) && !focus && self.row(n).is_some_and(|r| r.dir) {
                // Enter the directory even in a folder-only chooser.
                if let Some(path) = self.row(n).map(|r| r.path().to_string()) { self.go(&path); }
            }
            return;
        }
        match i {
            3 | 4 if !focus => self.step(i == 3),
            5 if !focus => self.up(),
            0..=2 | 6 => {
                let stop = [Stop::Name, Stop::Cancel, Stop::Ok].get(i).copied().unwrap_or(Stop::Kind);
                if focus { self.picker_focus_on(stop); } else { self.press(stop); }
            }
            _ => {}
        }
    }

    pub fn picker_focus(&self) -> Option<Stop> {
        self.stopped()
    }

    pub fn picker_name(&self) -> String {
        match &self.typing {
            Some((Typing::Wish, field)) => field.words(),
            _ => self.wish.as_ref().map(|w| w.name.clone()).unwrap_or_default(),
        }
    }

    pub fn picker_set(&mut self, name: &str) {
        self.focus_stop(Stop::Name);
        if let Some((Typing::Wish, field)) = &mut self.typing {
            field.say(name);
        }
    }

    pub fn picker_focus_on(&mut self, stop: Stop) {
        if self.stopped() != Some(stop) {
            self.focus_stop(stop);
        }
    }

    /// Makes it the window of another program's question.
    pub fn wishes(&mut self, ask: Ask) {
        self.wish = Some(Wish::new(ask));
        self.name_it();
        self.arrange();
    }

    /// The name is typed in: of one to save under the ending stays.
    fn name_it(&mut self) {
        let Some(w) = &self.wish else { return };
        let all = w.name.chars().count();
        let stem = if w.ask.kind == Kind::Save { w.name.rfind('.').filter(|i| *i > 0).map_or(all, |i| w.name[..i].chars().count()) } else { all };
        self.typing = Some((Typing::Wish, Field::new(&w.name, stem)));
    }

    /// In another folder the file to save still needs its name.
    pub(super) fn name_on(&mut self) {
        if self.wish.as_ref().is_some_and(|w| w.ask.kind == Kind::Save) {
            self.name_it();
        }
    }

    /// What the bar at the foot takes from the page.
    pub(super) fn foot(&self) -> f32 {
        if self.wish.is_some() { BAR + self.added() } else { 0.0 }
    }

    /// Return, or two clicks: into a folder, or it is picked.
    pub(super) fn wished(&mut self) {
        let picked: Vec<Row> = self.shown.iter().map(|i| &self.rows[*i]).filter(|r| self.chosen.contains(r.path())).cloned().collect();
        match picked.as_slice() {
            [one] if one.dir => {
                let path = one.path().to_string();
                self.go(&path);
            }
            _ => self.accept(),
        }
    }

    /// The button: what is named is what the program gets, once it is found to be right.
    pub fn accept(&mut self) {
        let here = self.path();
        let Some(w) = self.wish.as_mut().filter(|w| !w.waits) else { return };
        match &self.typing {
            Some((Typing::Wish, field)) => w.name = field.words(),
            Some((Typing::Control(i), field)) => w.ask.controls[*i].value = field.words(),
            _ => {}
        }
        let real = Path::new(&here).is_dir();
        // As they were chosen, wherever they lie; or as they are typed, in this folder.
        let picked = if !w.had.is_empty() && w.name == w.said { w.had.clone() } else { Vec::new() };
        let typed = picked.is_empty();
        let mut all: Vec<String> = if typed {
            names(&w.name).into_iter().map(|n| {
                let n = n.replace('/', "\\");
                let p = Path::new(&n);
                if p.is_absolute() || !real { n } else { Path::new(&here).join(p).to_string_lossy().into_owned() }
            }).collect()
        } else {
            picked
        };
        let kind = w.ask.kind;
        if all.is_empty() {
            if kind == Kind::Folders && real {
                self.give(vec![here]);
            } else if let Some(dir) = self.picked().into_iter().find(|p| Path::new(p).is_dir()) {
                self.go(&dir);
            }
            return;
        }
        if let [one] = all.as_slice()
            && Path::new(one).is_dir()
        {
            let one = one.trim_end_matches('\\').to_string();
            let one = if one.ends_with(':') { format!("{one}\\") } else { one };
            if kind == Kind::Folders {
                self.give(vec![one]);
            } else {
                self.named_away();
                self.go(&one);
            }
            return;
        }
        let ending = w.ask.types.get(w.ask.typ).and_then(|t| t.1.iter().find_map(|l| l.strip_prefix("*.").filter(|e| !e.is_empty() && !e.contains(['*', '?'])))).map(str::to_string);
        let last = |p: &str| p.rsplit('\\').next().unwrap_or(p).to_string();
        if kind == Kind::Save {
            let one = all.swap_remove(0);
            let name = last(&one);
            if name.is_empty() || name.contains(['<', '>', ':', '"', '|', '?', '*']) {
                return self.tell("This name does not work", "A file\u{2019}s name cannot have any of these: \\ / : * ? \" < > |");
            }
            let dir = Path::new(&one).parent().map(Path::to_path_buf).unwrap_or_default();
            if !dir.is_dir() {
                return self.tell("Choose a folder first", "Files can only be saved in a folder of this PC.");
            }
            // Programs that want an ending say so.
            let name = if w.ask.ext.is_empty() { name } else { with_ending(&name, ending.as_deref().unwrap_or(&w.ask.ext)) };
            let to = dir.join(&name);
            let path = to.to_string_lossy().into_owned();
            if to.exists() && w.ask.replaces {
                w.answer = vec![path];
                self.alert = Some(Alert::new(&self.ui, self.ui.clicked.get(), format!("Replace \u{201c}{name}\u{201d}?"), "There is a file with this name already. What is in it now will be gone.", [("Cancel", Tone::Cancel, Pick::Keep), ("Replace", Tone::Red, Pick::Swap)]));
                return;
            }
            return self.give(vec![path]);
        }
        if typed && kind == Kind::Open {
            // `letter` finds `letter.txt`.
            for p in &mut all {
                if !Path::new(p.as_str()).exists()
                    && let Some(e) = ending.as_ref().or(Some(&w.ask.ext)).filter(|e| !e.is_empty())
                    && Path::new(&format!("{p}.{e}")).is_file()
                {
                    *p = format!("{p}.{e}");
                }
            }
        }
        if w.ask.must || kind == Kind::Folders {
            if let Some(gone) = all.iter().find(|p| !Path::new(p.as_str()).exists()) {
                let name = last(gone);
                return self.tell(&format!("\u{201c}{name}\u{201d} is not here"), "Check the name, or look for it in another folder.");
            }
        }
        if self.wish.as_ref().is_some_and(Wish::single) {
            all.truncate(1);
        }
        self.give(all);
    }

    /// Yes to the question whether the file named is to be replaced.
    pub fn replace(&mut self) {
        if let Some(all) = self.wish.as_ref().filter(|w| !w.waits && !w.answer.is_empty()).map(|w| w.answer.clone()) {
            self.give(all);
        }
    }

    fn named_away(&mut self) {
        if let Some(w) = &mut self.wish {
            (w.name, w.said) = Default::default();
        }
        if let Some((Typing::Wish, field)) = &mut self.typing {
            field.say("");
        }
    }

    /// Tells the program, and waits for what it says to it.
    pub(super) fn give(&mut self, all: Vec<String>) {
        let Some(w) = &mut self.wish else { return };
        let mut words = format!("pick {}\n", if w.ask.types.is_empty() { 0 } else { w.ask.typ + 1 });
        all.iter().for_each(|p| words += &format!("{p}\n"));
        words += &answers(&w.ask.controls, w.dropped);
        words += "done\n";
        (w.answer, w.waits) = (all, true);
        let folder = w.answer.first().map(Path::new).and_then(|p| if w.ask.kind == Kind::Folders { Some(p) } else { p.parent() }).map(|p| p.to_string_lossy().into_owned());
        if let Some(folder) = folder.filter(|f| !f.is_empty() && !w.ask.who.is_empty())
            && let Some(to) = file()
        {
            let mut all = last();
            all.retain(|l| l.0 != w.ask.who);
            all.insert(0, (w.ask.who.clone(), folder));
            all.truncate(60);
            let _ = std::fs::write(to, all.iter().map(|(a, b)| format!("{a}\t{b}\n")).collect::<String>());
        }
        let mut out = std::io::stdout().lock();
        if out.write_all(words.as_bytes()).and_then(|()| out.flush()).is_err() {
            // Nobody asks any more.
            self.act.push(Do::Close);
        }
    }

    /// The program said whether it takes them.
    pub(super) fn told(&mut self, fine: bool) {
        if let Some(w) = &mut self.wish {
            (w.waits, w.dropped) = (false, None);
        }
        if fine {
            self.act.push(Do::Close);
        }
    }

    pub(super) fn kinds_menu(&mut self, page: usize) {
        let Some(w) = &self.wish else { return };
        let n = w.ask.types.len();
        let from = (page * PAGE).min(n.saturating_sub(1));
        let rows = w.ask.types[from..(from + PAGE).min(n)].iter().enumerate().map(|(i, t)| choice(t.0, from + i == w.ask.typ, Pick::Type(from + i)));
        let rows: List<'static, Pick> = List::default().and(rows).and((n > PAGE).then(|| act(Icon::Dots, "More kinds", Pick::Types(if from + PAGE >= n { 0 } else { page + 1 }))));
        self.menu_of(w.kind_at, rows);
    }

    /// The menu of kinds, for pictures.
    pub fn kinds_film(&mut self) {
        self.kinds_menu(0);
    }

    pub(super) fn kind_is(&mut self, n: usize) {
        if let Some(w) = &mut self.wish {
            w.ask.typ = n;
            // A name to save under goes along: `a.png` becomes `a.jpg`.
            let ends = |t: &(&str, Vec<String>)| t.1.iter().filter_map(|l| l.strip_prefix("*.")).filter(|e| !e.contains(['*', '?'])).map(str::to_string).collect::<Vec<_>>();
            let has = folder::ending(&w.name);
            let known = w.ask.types.iter().any(|t| ends(t).contains(&has));
            if w.ask.kind == Kind::Save && known && let Some(to) = ends(&w.ask.types[n]).first().filter(|_| !ends(&w.ask.types[n]).contains(&has)) {
                w.name = format!("{}{to}", &w.name[..w.name.len() - has.len()]);
                if let Some((Typing::Wish, field)) = &mut self.typing {
                    field.say(&w.name);
                }
            }
        }
        self.chosen.clear();
        self.cursor = None;
        self.arrange();
    }

    fn sync_picked(&mut self) {
        if self.wish.is_none() {
            return;
        }
        let picked = self.picked();
        let folders = self.wish.as_ref().is_some_and(|w| w.ask.kind == Kind::Folders);
        let picked: Vec<String> = picked.into_iter().filter(|p| self.rows.iter().any(|r| r.path() == *p && r.dir == folders)).collect();
        let Some(w) = &mut self.wish else { return };
        if let Some((Typing::Wish, field)) = &self.typing {
            w.name = field.words();
        }
        if picked != w.had {
            let name = |p: &String| p.trim_end_matches('\\').rsplit('\\').next().unwrap_or(p).to_string();
            let new = match picked.as_slice() {
                [] if w.ask.kind != Kind::Save && w.name == w.said => Some(String::new()),
                [] => None,
                [one] => Some(name(one)),
                all => Some(all.iter().map(|p| format!("\"{}\"", name(p))).collect::<Vec<_>>().join(" ")),
            };
            if let Some(new) = new {
                (w.name, w.said) = (new.clone(), new);
                if let Some((Typing::Wish, field)) = &mut self.typing {
                    field.say(&w.name);
                }
            }
            w.had = picked;
        }
    }

    pub(super) fn draw_wish(&mut self) {
        if self.wish.is_none() { return; }
        self.sync_picked();
        let Some(w) = &mut self.wish else { return };
        // A press anywhere takes the keys from what they were on.
        if self.ui.pointer.pressed {
            w.focus = None;
        }
        let (b, added, arrow) = (self.ui.board.bounds(), self.added(), self.arrow());
        let left = self.side_end();
        let whole = Rect::new(left, b.h - BAR - added, b.w - left, BAR + added);
        self.ui.paint.plate(whole, 0.0, self.ui.ink.page);
        self.ui.paint.hairline(whole.x, whole.right(), whole.y, self.ui.ink.line);
        self.draw_added(whole.y);
        let Some(w) = &mut self.wish else { return };
        let ui = &self.ui;
        let r = Rect::new(left, b.h - BAR, b.w - left, BAR);
        let high = 44.0;
        let y = r.y + (BAR - high) / 2.0;
        let [none, cancel, ok] = w.ask.labels();
        let wide = |s: &str| (ui.paint.width(s, 15.0, Weight::Bold) + 44.0).clamp(92.0, 220.0);
        let part = if arrow.is_some() { ARROW } else { 0.0 };
        let mut x = r.right() - PAD - wide(ok) - part;
        let button = Rect::new(x, y, wide(ok) + part, high);
        w.more_at = Rect { x: button.right() - part, w: part, ..button };
        let (yes, more) = if arrow.is_some() { split(ui, button, ok) } else { (ui::controls::button(ui, id("wish-ok"), button, ok, true), false) };
        match w.focus {
            Some(Stop::Ok) => ring(ui, Rect { w: button.w - part, ..button }),
            Some(Stop::Arrow) => ring(ui, Rect::new(button.right() - part, y, part, high)),
            _ => {}
        }
        x -= 10.0 + wide(cancel);
        let cancel_at = Rect::new(x, y, wide(cancel), high);
        let no = ui::controls::button(ui, id("wish-no"), cancel_at, cancel, false);
        if w.focus == Some(Stop::Cancel) {
            ring(ui, Rect::new(x, y, wide(cancel), high));
        }
        let mut kinds = false;
        if let Some((name, _)) = w.ask.types.get(w.ask.typ) {
            // In a narrow window it gives way to the name.
            let goal = (ui.paint.width(name, 14.0, Weight::Medium) + 54.0).clamp(110.0, 230.0).min(((x - r.x) * 0.45).max(60.0));
            let wide = ui.spring(id("wish-kind"), 9, goal, 0.3, 0.86);
            x -= 10.0 + wide;
            let c = Rect::new(x, y, wide, high);
            w.kind_at = c;
            let t = ui.touch(id("wish-kind"), c);
            ui::controls::fold_glass(ui, id("wish-kind"), &t, c, name);
            kinds = t.clicked && w.ask.types.len() > 1;
            if w.focus == Some(Stop::Kind) {
                ring(ui, c);
            }
        }
        let c = Rect::new(r.x + PAD, y, (x - 12.0 - r.x - PAD).max(80.0), high);
        w.controls_at = [c, cancel_at, Rect { w: button.w - part, ..button }];
        let t = ui.touch(id("wish-name"), c);
        let on = matches!(self.typing, Some((Typing::Wish, _)));
        let _ = ui.board.pane(&Pane::new(c, high / 2.0, ui.tone()));
        ui.paint.plate(c, high / 2.0, faded(ui.ink.hover, if on { 0.0 } else { t.wash }));
        let words = Rect::new(c.x + 18.0, c.y, c.w - 36.0, c.h);
        match &mut self.typing {
            Some((Typing::Wish, field)) => {
                field.mouse(ui, c, words, 15.0, Side::Left);
                field.draw(ui, words, 15.0, Side::Left, none);
            }
            _ if w.name.is_empty() => ui.paint.text(words, none, 15.0, Weight::Regular, Side::Left, ui.ink.second),
            _ => ui.paint.own(words, &w.name, 15.0, Weight::Medium, Side::Left, ui.ink.text),
        }
        if t.clicked && !on {
            self.typing = Some((Typing::Wish, Field::new(&w.name, w.name.chars().count())));
        }
        if kinds {
            self.kinds_menu(self.wish.as_ref().map_or(0, |w| w.ask.typ / PAGE));
        } else if no {
            self.act.push(Do::Close);
        } else if yes {
            self.accept();
        } else if more {
            self.items_menu(arrow.unwrap_or_default(), Some(0));
        }
    }
}

/// The button that opens, with an arrow at its end: which of the two was pressed.
fn split(ui: &Ui, r: Rect, name: &str) -> (bool, bool) {
    let main = Rect { w: r.w - ARROW, ..r };
    let end = Rect::new(main.right(), r.y, ARROW, r.h);
    let (yes, more) = (ui.touch(id("wish-ok"), main), ui.touch(id("wish-more"), end));
    ui.paint.plate(r, r.h / 2.0, ui.ink.lit);
    ui.paint.rounded(r, r.h / 2.0, 1.0, || {
        ui.paint.plate(main, 0.0, faded(white(0.14), yes.wash));
        ui.paint.plate(end, 0.0, faded(white(0.14), more.wash));
    });
    ui.paint.plate(Rect::new(end.x, r.y + 11.0, 1.0, r.h - 22.0), 0.0, faded(ui.ink.on_lit, 0.35));
    ui.paint.text(main, name, 15.0, Weight::Bold, Side::Middle, ui.ink.on_lit);
    ui.paint.icon(point(end.center().x - 3.0, r.center().y), Icon::Down, 12.0, ui.ink.on_lit, 0.0);
    (yes.clicked, more.clicked)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_question_is_understood() {
        let a = Ask::read(["kind\tsave", "ok\t&Export", "type\tPictures\t*.PNG; *.jpg", "type\tAll\t*.*", "at\t2", "ext\t.png", "", "many"].into_iter().map(String::from));
        assert_eq!((a.kind, a.ok.as_str(), a.typ, a.ext.as_str(), a.many), (Kind::Save, "Export", 1, "png", false));
        assert_eq!(a.types[0], ("Pictures", vec!["*.png".to_string(), "*.jpg".into()]));
    }

    #[test]
    fn names_fit_or_not() {
        for (like, name, is) in [("*.txt", "a.txt", true), ("*.txt", "a.txt.md", false), ("*", "x", true), ("*.*", "x", true), ("a?c*.d", "abcdef.d", true), ("a?c", "ac", false), ("*.tar.*", "b.tar.gz", true)] {
            assert_eq!(fits(like, name), is, "{like} {name}");
        }
        assert_eq!(names(r#" "a b.txt" "c" "#), ["a b.txt", "c"]);
        assert_eq!(names("a b.txt"), ["a b.txt"]);
        for (name, is) in [("a", "a.txt"), ("a.md", "a.md"), ("v1.2", "v1.2.txt"), ("a.", "a.txt")] {
            assert_eq!(with_ending(name, "txt"), is);
        }
    }
}

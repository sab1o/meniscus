//! Emoji, symbols and kaomoji on Windows + . and Windows + ; : our own glass pane using
//! `panels::table`. Typing uses `SendInput` with `KEYEVENTF_UNICODE`, so the clipboard is never
//! touched. Holding Shift keeps the panel open. Everything is dropped when it closes.

use crate::config::Config;
use crate::field::{Field, held};
use crate::float::{self, Act, View};
use panels::table::{self, Entry, Group, Tones};
use panels::win::input;
use render::glass::board::Pane;
use render::glass::recipe::Recipe;
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::{Duration, Instant};
use ui::controls::{segmented, tile};
use ui::ink::faded;
use ui::{Icon, Rect, Side, Ui, Weight, id, point};
use windows::Win32::Foundation::{HWND, POINT, RECT};
use windows::Win32::Graphics::Gdi::ClientToScreen;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::{GUITHREADINFO, GetCursorPos, GetForegroundWindow, GetGUIThreadInfo, GetWindowThreadProcessId, IsWindowVisible, SetForegroundWindow};

pub const W: f32 = 420.0;
pub const H: f32 = 520.0;
const PAD: f32 = 18.0;
const TOP: f32 = 172.0;
const COLS: usize = 8;
const CELL: f32 = 47.0;
const K_COLS: usize = 2;
const K_CELL_H: f32 = 44.0;
const RECENT_MAX: usize = 48;
/// How long pressing an emoji opens its skin tones.
const HOLD_SECS: f32 = 0.35;

const TABS: [&str; 4] = ["Recent", "Emoji", "Symbols", "Kaomoji"];

/// Common German words mapped to English search words, since `panels::table` holds EN and FR.
const GERMAN: &[(&str, &str)] = &[
    ("herz", "heart"),
    ("lacheln", "smile"),
    ("lachen", "laugh"),
    ("grinsen", "grin"),
    ("freude", "joy"),
    ("liebe", "love"),
    ("kuss", "kiss"),
    ("traurig", "sad"),
    ("weinen", "cry"),
    ("wutend", "angry"),
    ("angst", "fear"),
    ("feuer", "fire"),
    ("daumen", "thumb"),
    ("hand", "hand"),
    ("stern", "star"),
    ("sonne", "sun"),
    ("mond", "moon"),
    ("wolke", "cloud"),
    ("regen", "rain"),
    ("schnee", "snow"),
    ("blitz", "lightning"),
    ("katze", "cat"),
    ("hund", "dog"),
    ("baum", "tree"),
    ("blume", "flower"),
    ("wasser", "water"),
    ("kaffee", "coffee"),
    ("bier", "beer"),
    ("apfel", "apple"),
    ("kuchen", "cake"),
    ("auto", "car"),
    ("haus", "house"),
    ("rakete", "rocket"),
    ("welt", "globe"),
    ("buch", "book"),
    ("geld", "money"),
    ("uhr", "clock"),
    ("pfeil", "arrow"),
    ("haken", "check"),
    ("flagge", "flag"),
    ("musik", "music"),
    ("geschenk", "gift"),
    ("achtung", "warning"),
    ("frage", "question"),
    ("auge", "eye"),
    ("ohr", "ear"),
    ("nase", "nose"),
    ("mund", "mouth"),
    ("schlussel", "key"),
    ("schloss", "lock"),
];

enum Leave {
    Type(String, bool),
    Back,
}

/// An open skin-tone choice floating over a cell.
#[derive(Clone)]
struct TonePop {
    variants: Vec<String>,
    anchor: Rect,
}

#[derive(Default)]
pub struct Emoji {
    entries: Vec<Entry>,
    /// Indices into `entries` for the current tab + query.
    shown: Vec<usize>,
    /// Recently typed strings, newest first (saved only on pick).
    recent: Vec<String>,
    tab: usize,
    field: Field,
    query: String,
    chosen: usize,
    scroll: f32,
    follow: bool,
    front: isize,
    leave: Option<Leave>,
    tone: Option<TonePop>,
    /// The same on its way back into its cell.
    tone_was: Option<TonePop>,
    /// Held cell waiting for skin tones: `(index, elapsed_secs)`.
    holding: Option<(usize, f32)>,
    /// Last hovered cell `(entry_idx, rect)` for right-click skin tones.
    last_hit: Option<(usize, Rect)>,
    /// For shots: skip loading the real file.
    fake: bool,
}

fn recent_file() -> Option<PathBuf> {
    crate::config::path().map(|p| p.with_file_name("emoji.txt"))
}

fn load_recent() -> Vec<String> {
    recent_file()
        .and_then(|f| std::fs::read_to_string(f).ok())
        .map(|s| s.lines().filter(|l| !l.is_empty()).take(RECENT_MAX).map(str::to_string).collect())
        .unwrap_or_default()
}

fn save_recent(list: &[String]) {
    if let Some(f) = recent_file() {
        let _ = std::fs::write(f, list.join("\n"));
    }
}

/// Search `entries` by English, French, keywords, or common German words.
pub fn find_entries(entries: &[Entry], query: &str) -> Vec<usize> {
    let mut found = table::search(entries, query);
    let folded = table::fold(query.trim());
    let words: Vec<&str> = folded.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).collect();
    let translated: Vec<&str> = words.iter().map(|w| GERMAN.iter().find(|(de, _)| de == w).map_or(*w, |(_, en)| *en)).collect();
    if translated != words {
        let alt = translated.join(" ");
        for i in table::search(entries, &alt) {
            if !found.contains(&i) {
                found.push(i);
            }
        }
    }
    found
}

/// Where the panel should open: next to the foreground caret if known, else the pointer.
fn anchor_point(front: HWND) -> POINT {
    // SAFETY: plain queries into sized locals.
    unsafe {
        let tid = GetWindowThreadProcessId(front, None);
        if tid != 0 {
            let mut info = GUITHREADINFO { cbSize: size_of::<GUITHREADINFO>() as u32, ..Default::default() };
            if GetGUIThreadInfo(tid, &mut info).is_ok() && !info.hwndCaret.is_invalid() && info.rcCaret != RECT::default() {
                let mut p = POINT { x: info.rcCaret.left, y: info.rcCaret.bottom + 8 };
                if ClientToScreen(info.hwndCaret, &mut p).as_bool() {
                    return p;
                }
            }
        }
        let mut p = POINT::default();
        let _ = GetCursorPos(&mut p);
        p
    }
}

/// UTF-16 `KEYEVENTF_UNICODE` inputs for any Unicode string (including surrogate pairs).
pub fn unicode_inputs(s: &str) -> Vec<INPUT> {
    let mut out = Vec::with_capacity(s.len() * 2);
    for unit in s.encode_utf16() {
        for flags in [KEYEVENTF_UNICODE, KEYEVENTF_UNICODE | KEYEVENTF_KEYUP] {
            out.push(INPUT {
                r#type: INPUT_KEYBOARD,
                Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: VIRTUAL_KEY(0), wScan: unit, dwFlags: flags, ..Default::default() } },
            });
        }
    }
    out
}

/// Asks again and again until it is so, for as long as `limit`. Whether it was.
fn comes(limit: Duration, mut so: impl FnMut() -> bool) -> bool {
    let end = Instant::now() + limit;
    loop {
        if so() {
            return true;
        }
        if Instant::now() >= end {
            return false;
        }
        std::thread::sleep(Duration::from_millis(2));
    }
}

/// Whether the keyboard goes to a window of the program in front.
fn has_focus() -> bool {
    let mut info = GUITHREADINFO { cbSize: size_of::<GUITHREADINFO>() as u32, ..Default::default() };
    // SAFETY: a query into a sized local; thread 0 is the one in front.
    unsafe { GetGUIThreadInfo(0, &mut info) }.is_ok() && !info.hwndFocus.is_invalid()
}

/// Types into the window that was in front before the panel, and into no other: what is typed goes to whatever is in
/// front at that moment, so nothing is where that window does not come back.
fn send_to(front: isize, me: isize, text: String, keep_open: bool) {
    /// One after another: a second pick while the first is typed would take the front from it.
    static TURN: Mutex<()> = Mutex::new(());
    let inputs = unicode_inputs(&text);
    if front == 0 || inputs.is_empty() {
        return;
    }
    std::thread::spawn(move || {
        let _turn = TURN.lock().unwrap_or_else(|e| e.into_inner());
        let target = HWND(front as _);
        // SAFETY: queries, and a call that a stale handle only fails.
        let in_front = || unsafe { GetForegroundWindow() } == target;
        // SAFETY: as above.
        let _ = unsafe { SetForegroundWindow(target) };
        if !comes(Duration::from_millis(500), in_front) {
            return;
        }
        // Not every program tells where its focus is: a moment is enough for those.
        comes(Duration::from_millis(40), has_focus);
        if !in_front() {
            return;
        }
        // SAFETY: keyboard events of our own making.
        unsafe { SendInput(&inputs, size_of::<INPUT>() as i32) };
        if keep_open && me != 0 {
            // What was typed is given to the window in front a moment later.
            std::thread::sleep(Duration::from_millis(20));
            // SAFETY: a window of ours, which may be closed by now.
            if in_front() && unsafe { IsWindowVisible(HWND(me as _)) }.as_bool() {
                // SAFETY: as above.
                let _ = unsafe { SetForegroundWindow(HWND(me as _)) };
            }
        }
    });
}

impl Emoji {
    pub fn new() -> Self {
        Self::default()
    }

    /// Loads the table on open.
    fn ensure_loaded(&mut self) {
        if self.entries.is_empty() {
            self.entries = table::all();
        }
        if !self.fake && self.recent.is_empty() {
            self.recent = load_recent();
        }
        self.refresh();
    }

    /// For shots: made-up recents only; never touches `emoji.txt`.
    pub fn pretend(&mut self, recent: Vec<String>) {
        self.fake = true;
        self.recent = recent;
        self.entries = table::all();
        self.refresh();
    }

    /// Releases everything once the panel is closed and hidden.
    pub fn rest(&mut self) {
        self.entries.clear();
        self.entries.shrink_to_fit();
        self.shown.clear();
        self.shown.shrink_to_fit();
        self.tone = None;
        self.holding = None;
        self.last_hit = None;
    }

    fn refresh(&mut self) {
        let q = self.query.trim();
        self.shown = if !q.is_empty() {
            find_entries(&self.entries, q)
                .into_iter()
                .filter(|&i| {
                    let g = self.entries[i].group;
                    match self.tab {
                        1 => !matches!(g, Group::Symbols | Group::Kaomoji),
                        2 => g == Group::Symbols,
                        3 => g == Group::Kaomoji,
                        _ => g != Group::Kaomoji || self.entries[i].text.chars().count() <= 3,
                    }
                })
                .collect()
        } else {
            match self.tab {
                0 => self
                    .recent
                    .iter()
                    .filter_map(|r| self.entries.iter().position(|e| e.text == r))
                    .collect(),
                1 => self
                    .entries
                    .iter()
                    .enumerate()
                    .filter(|(_, e)| !matches!(e.group, Group::Symbols | Group::Kaomoji))
                    .map(|(i, _)| i)
                    .collect(),
                2 => self.entries.iter().enumerate().filter(|(_, e)| e.group == Group::Symbols).map(|(i, _)| i).collect(),
                _ => self.entries.iter().enumerate().filter(|(_, e)| e.group == Group::Kaomoji).map(|(i, _)| i).collect(),
            }
        };
        self.chosen = self.chosen.min(self.shown.len().saturating_sub(1));
    }

    fn is_kaomoji_grid(&self) -> bool {
        self.tab == 3
    }

    fn cols(&self) -> usize {
        if self.is_kaomoji_grid() { K_COLS } else { COLS }
    }

    fn remember(&mut self, text: &str) {
        self.recent.retain(|r| r != text);
        self.recent.insert(0, text.to_string());
        self.recent.truncate(RECENT_MAX);
        if !self.fake {
            save_recent(&self.recent);
        }
    }

    fn pick(&mut self, text: String, keep_open: bool) -> Act {
        self.remember(&text);
        self.tone = None;
        self.leave = Some(Leave::Type(text, keep_open));
        if keep_open { Act::None } else { Act::Close }
    }

    pub fn clear_query(&mut self) {
        self.field = Field::default();
        self.query.clear();
        (self.chosen, self.scroll, self.tone) = (0, 0.0, None);
        self.refresh();
    }

    pub fn wheel(&mut self, notches: f32) {
        (self.scroll, self.follow, self.tone) = (self.scroll - notches * 88.0, false, None);
    }

    pub fn typed(&mut self, c: char) {
        self.tone = None;
        self.field.typed(c);
        let words = self.field.words();
        if words != self.query {
            (self.query, self.chosen, self.scroll) = (words, 0, 0.0);
            self.refresh();
        }
    }

    pub fn set_tab(&mut self, tab: usize) {
        self.tab = tab.min(TABS.len() - 1);
        (self.chosen, self.scroll, self.tone) = (0, 0.0, None);
        self.refresh();
    }

    pub fn show_tone(&mut self, index: usize, anchor: Rect) {
        if self.entries.is_empty() {
            self.entries = table::all();
        }
        if let Some(entry) = self.entries.get(index)
            && entry.tones != Tones::None
        {
            self.tone = Some(TonePop { variants: entry.toned(), anchor });
        }
    }

    /// Opens the skin-tone popup for the entry matching `text` (used by test pictures).
    pub fn show_tone_of(&mut self, text: &str, anchor: Rect) {
        if self.entries.is_empty() {
            self.entries = table::all();
        }
        if let Some(i) = self.entries.iter().position(|e| e.text == text) {
            self.show_tone(i, anchor);
        }
    }

    pub fn right_click(&mut self) {
        if let Some((idx, cell)) = self.last_hit {
            self.show_tone(idx, cell);
        }
    }

    pub fn key(&mut self, vk: VIRTUAL_KEY, _c: &Config) -> Act {
        if vk == VK_ESCAPE {
            if self.tone.take().is_some() {
                return Act::None;
            }
            self.leave = Some(Leave::Back);
            return Act::Close;
        }
        let cols = self.cols();
        let last = self.shown.len().saturating_sub(1);
        match vk {
            VK_RIGHT if !self.field.busy() && !self.shown.is_empty() => (self.chosen, self.follow) = ((self.chosen + 1).min(last), true),
            VK_LEFT if !self.field.busy() && !self.shown.is_empty() => (self.chosen, self.follow) = (self.chosen.saturating_sub(1), true),
            VK_DOWN if !self.shown.is_empty() => (self.chosen, self.follow) = ((self.chosen + cols).min(last), true),
            VK_UP if !self.shown.is_empty() => (self.chosen, self.follow) = (self.chosen.saturating_sub(cols), true),
            VK_TAB => self.set_tab((self.tab + if held(VK_SHIFT) { TABS.len() - 1 } else { 1 }) % TABS.len()),
            VK_RETURN => {
                if let Some(&idx) = self.shown.get(self.chosen) {
                    let text = self.entries[idx].text.to_string();
                    return self.pick(text, held(VK_SHIFT));
                }
            }
            _ => {
                self.field.key(vk, crate::field::ctrl(), held(VK_SHIFT));
                let words = self.field.words();
                if words != self.query {
                    (self.query, self.chosen, self.scroll) = (words, 0, 0.0);
                    self.refresh();
                }
            }
        }
        Act::None
    }

    pub fn draw(&mut self, ui: &Ui, r: Rect, _c: &Config) -> Act {
        let mut act = Act::None;
        let head = Rect::new(r.x + PAD + 4.0, r.y + 18.0, r.w - 2.0 * PAD - 8.0, 32.0);
        ui.paint.text(head, "Emoji", 24.0, Weight::Bold, Side::Left, ui.ink.text);
        if held(VK_SHIFT) {
            ui.paint.text(head, "Keep open", 12.5, Weight::Medium, Side::Right, ui.ink.second);
        }

        let field = Rect::new(r.x + PAD, r.y + 58.0, r.w - 2.0 * PAD, 44.0);
        let st = ui.touch(id("emoji-search"), field);
        tile(ui, field, 22.0, ui.ink.fill, 1.0);
        ui.paint.icon(point(field.x + 24.0, field.center().y), Icon::Search, 18.0, ui.ink.second, st.t);
        let words = Rect::new(field.x + 44.0, field.y, field.w - 60.0, field.h);
        self.field.mouse(ui, field, words, 15.5, Side::Left);
        self.field.draw(ui, words, 15.5, Side::Left, "Search emoji, symbols, kaomoji");

        let tabs = Rect::new(r.x + PAD, r.y + 114.0, r.w - 2.0 * PAD, 36.0);
        if let Some(pick) = segmented(ui, id("emoji-tabs"), tabs, &TABS, self.tab) {
            self.set_tab(pick);
        }

        // Visible slice only: never lay out all 2,300 entries per frame.
        let list = Rect::new(r.x + PAD, r.y + TOP, r.w - 2.0 * PAD, r.h - TOP - 14.0);
        let kaomoji = self.is_kaomoji_grid();
        let cols = self.cols();
        let cell_w = list.w / cols as f32;
        let cell_h = if kaomoji { K_CELL_H } else { CELL };
        let rows = self.shown.len().div_ceil(cols);
        let full = rows as f32 * cell_h;
        let most = (full - list.h).max(0.0);
        if self.follow {
            let cy = (self.chosen / cols) as f32 * cell_h;
            self.scroll = self.scroll.clamp((cy + cell_h - list.h).max(0.0), cy);
        }
        self.scroll = self.scroll.clamp(0.0, most);
        let off = ui.length(id("emoji-scroll"), 0, self.scroll, 0.22, 1.0);

        let first_row = (off / cell_h).floor().max(0.0) as usize;
        let last_row = ((off + list.h) / cell_h).ceil().max(0.0) as usize;
        let tone_open = self.tone.is_some();

        let mut hovered = None;
        let mut clicked_pick: Option<(String, bool)> = None;
        let mut open_tone: Option<(usize, Rect)> = None;
        let mut caption: Option<&str> = None;

        if self.shown.is_empty() {
            let msg = if self.tab == 0 && self.query.trim().is_empty() { "Emoji you use will show up here" } else { "Nothing found" };
            ui.paint.text(list, msg, 14.5, Weight::Medium, Side::Middle, ui.ink.second);
        } else {
            ui.paint.clipped(list, || {
                for row in first_row..last_row.min(rows) {
                    for col in 0..cols {
                        let n = row * cols + col;
                        let Some(&idx) = self.shown.get(n) else { break };
                        let entry = self.entries[idx];
                        let cell = Rect::new(list.x + col as f32 * cell_w, list.y + row as f32 * cell_h - off, cell_w, cell_h);
                        let key = id(("em", n));
                        let t = if tone_open { ui::Touch::default() } else { ui.touch(key, cell) };
                        if t.hover && !tone_open {
                            hovered = Some((idx, cell));
                            self.chosen = n;
                            let name = entry.name(false);
                            if !name.is_empty() {
                                caption = Some(name);
                            }
                        }
                        let sel = n == self.chosen && !tone_open;
                        if sel || t.wash > 0.01 {
                            ui.paint.plate(cell.grown(-3.0), 12.0, faded(ui.ink.pick, if sel { 1.0 } else { t.wash }));
                        }
                        let size = if kaomoji { 14.5 } else { 24.0 };
                        ui.paint.text(cell, entry.text, size, Weight::Regular, Side::Middle, ui.ink.text);
                        if entry.tones != Tones::None && !kaomoji {
                            // Subtle dot in corner indicates skin tones exist.
                            ui.paint.disc(point(cell.right() - 8.0, cell.bottom() - 8.0), 2.0, faded(ui.ink.third, 0.7));
                        }
                        if t.hover && ui.pointer.down && entry.tones != Tones::None {
                            let held = match self.holding {
                                Some((hi, secs)) if hi == idx => secs + ui.dt(),
                                _ => 0.0,
                            };
                            self.holding = Some((idx, held));
                            ui.go_on(true);
                            if held >= HOLD_SECS {
                                open_tone = Some((idx, cell));
                                self.holding = None;
                            }
                        } else if t.clicked && !tone_open {
                            self.holding = None;
                            clicked_pick = Some((entry.text.to_string(), held(VK_SHIFT)));
                        }
                    }
                }
            });
        }
        if !ui.pointer.down {
            self.holding = None;
        }
        if let Some((idx, cell)) = open_tone {
            self.show_tone(idx, cell);
        }
        // Subtle name hint on the right of the header while hovering an emoji.
        if let Some(name) = caption
            && !held(VK_SHIFT)
        {
            ui.paint.text(Rect::new(head.x + 90.0, head.y, head.w - 90.0, head.h), name, 12.0, Weight::Regular, Side::Right, ui.ink.second);
        }

        // The skin tones, on glass that grows out of the cell and goes back into it.
        let open = self.tone.is_some();
        if open {
            self.tone_was = self.tone.clone();
        }
        let k = ui.spring_from(id("tones"), 0, 0.0, if open { 1.0 } else { 0.0 }, if open { 0.28 } else { 0.18 }, if open { 0.8 } else { 1.0 });
        if !open && k < 0.02 {
            self.tone_was = None;
        }
        if let Some(pop) = &self.tone_was {
            let (w, h) = (pop.variants.len() as f32 * 44.0 + 12.0, 52.0);
            let x = (pop.anchor.center().x - w / 2.0).clamp(r.x + 12.0, r.right() - w - 12.0);
            let y = if pop.anchor.y - h - 6.0 > r.y + TOP - 20.0 { pop.anchor.y - h - 6.0 } else { pop.anchor.bottom() + 6.0 };
            let (from, full) = (pop.anchor.grown(-6.0), Rect::new(x, y, w, h));
            let mix = |a: f32, z: f32| a + (z - a) * k;
            let b = Rect::new(mix(from.x, full.x), mix(from.y, full.y), mix(from.w, full.w), mix(from.h, full.h));
            let (round, seen) = (b.shorter() / 2.0, (k * 1.6).clamp(0.0, 1.0));
            let _ = ui.board.pane(&Pane { look: Recipe::panel(ui.tone()), opacity: seen, ..Pane::new(b, round, ui.tone()) });
            let mut close = open && ui.pointer.pressed && !ui.over(full);
            ui.paint.rounded(b, round, ((k - 0.25) / 0.75).clamp(0.0, 1.0), || {
                for (i, v) in pop.variants.iter().enumerate() {
                    let c = Rect::new(b.center().x - w / 2.0 + 6.0 + i as f32 * 44.0, b.center().y - 22.0, 44.0, 44.0);
                    let t = if open { ui.touch(id(("tone", i)), c) } else { ui::Touch::default() };
                    ui.paint.disc(c.center(), 20.0, faded(ui.ink.hover, t.wash));
                    ui.paint.text(c, v, 24.0, Weight::Regular, Side::Middle, ui.ink.text);
                    if t.clicked {
                        clicked_pick = Some((v.clone(), held(VK_SHIFT)));
                        close = true;
                    }
                }
            });
            if close {
                self.tone = None;
                ui.go_on(true);
            }
        }
        let _ = hovered;
        self.last_hit = hovered;
        if let Some((text, keep)) = clicked_pick {
            act = self.pick(text, keep);
        }
        act
    }
}

/// Opens or closes the Emoji panel at the caret (or pointer).
pub fn toggle(float: HWND) {
    // SAFETY: plain query.
    let front = unsafe { GetForegroundWindow() };
    let opened = float::with(float, |f| {
        if f.is_open() {
            if let View::Emoji(v) = &mut f.view {
                v.leave = Some(Leave::Back);
            }
            f.close();
            return false;
        }
        let at = anchor_point(front);
        if let View::Emoji(v) = &mut f.view {
            v.ensure_loaded();
            (v.query, v.chosen, v.scroll, v.leave, v.tone, v.holding) = (String::new(), 0, 0.0, None, None, None);
            v.field = Field::default();
            v.front = front.0 as isize;
            v.tab = if v.recent.is_empty() { 1 } else { 0 };
            v.refresh();
        }
        f.show_at((W, H), at).is_ok()
    });
    if opened == Some(true) {
        input::take_foreground(float);
    }
    settle(float);
}

/// Executes whatever pick or cancel closed the panel.
pub fn settle(float: HWND) {
    float::with(float, |f| {
        let open = f.is_open();
        let View::Emoji(v) = &mut f.view else { return };
        let front = v.front;
        if let Some(leave) = v.leave.take() {
            match leave {
                Leave::Type(text, keep_open) => send_to(front, float.0 as isize, text, keep_open),
                Leave::Back if !open => {
                    if front != 0 {
                        // SAFETY: restores focus to the window that had it.
                        let _ = unsafe { SetForegroundWindow(HWND(front as _)) };
                    }
                }
                Leave::Back => {}
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn german_words_find_expected_emoji() {
        let entries = table::all();
        let first = |q: &str| find_entries(&entries, q).first().map(|&i| entries[i].text);
        assert_eq!(first("herz").is_some(), true);
        assert!(find_entries(&entries, "herz").iter().any(|&i| entries[i].text == "❤️"));
        assert!(find_entries(&entries, "lachen").iter().any(|&i| entries[i].text == "😂" || entries[i].text == "😄"));
        assert!(find_entries(&entries, "feuer").iter().any(|&i| entries[i].text == "🔥"));
    }

    #[test]
    fn waiting_ends_when_it_is_so_or_the_time_is_up() {
        let mut asked = 0;
        assert!(comes(Duration::from_secs(5), || {
            asked += 1;
            asked == 3
        }));
        assert_eq!(asked, 3);
        assert!(!comes(Duration::from_millis(5), || false));
    }

    #[test]
    fn unicode_inputs_handle_surrogate_pairs() {
        let down_up = unicode_inputs("😀");
        // 😀 is 2 UTF-16 code units * (down + up) = 4 INPUT events.
        assert_eq!(down_up.len(), 4);
        assert_eq!(unicode_inputs("✓").len(), 2);
    }

    #[test]
    fn rest_frees_loaded_entries() {
        let mut e = Emoji::default();
        e.pretend(vec!["🔥".into()]);
        assert!(!e.entries.is_empty() && !e.shown.is_empty());
        e.rest();
        assert!(e.entries.is_empty() && e.shown.is_empty());
    }
}

//! Clipboard history: Windows' own list, on our glass. What was copied stays in memory only; nothing
//! of it reaches a file or a log. A pick goes back to the window that was in front.

use crate::config::Config;
use crate::field::{Field, held};
use crate::float::{self, Act, View};
use panels::clip::{self, Body, Entry};
use panels::model::History;
use panels::win::worker::{Job, Jobs, WATCHING, spawn};
use panels::win::{MSG_HISTORY, input};
use std::collections::HashMap;
use std::sync::atomic::Ordering;
use ui::controls::button;
use ui::ink::{WHITE, faded};
use ui::{Icon, Rect, Side, Ui, Weight, id, point};
use windows::Win32::Foundation::{HWND, LPARAM};
use windows::Win32::Graphics::Direct2D::ID2D1Bitmap1;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow;

pub const W: f32 = 440.0;
pub const H: f32 = 600.0;
const PAD: f32 = 20.0;
const TOP: f32 = 136.0;
const GAP: f32 = 8.0;
/// The width of an entry's words: they end before the button that deletes it, so it never cuts them.
const WORDS: f32 = W - 2.0 * PAD - 60.0;

enum Leave {
    Paste(String),
    /// Closed without a pick: the window gets the keyboard back.
    Back,
}

pub struct Clips {
    me: isize,
    jobs: Option<Jobs>,
    state: History,
    all: Vec<Entry>,
    pictures: HashMap<String, ID2D1Bitmap1>,
    heights: HashMap<String, f32>,
    /// How much of each entry they are for.
    lines: usize,
    field: Field,
    query: String,
    chosen: usize,
    scroll: f32,
    /// Chosen with the keys last: it is kept in view.
    follow: bool,
    /// Where a pick goes.
    front: isize,
    leave: Option<Leave>,
    /// The row just thrown away: where it stood and what it said, while it slides out.
    gone: Option<(String, Rect, String)>,
}

impl Clips {
    pub fn new(me: HWND) -> Self {
        Self {
            me: me.0 as isize,
            jobs: None,
            state: History::Unknown,
            all: Vec::new(),
            pictures: HashMap::new(),
            heights: HashMap::new(),
            lines: 1,
            field: Field::default(),
            query: String::new(),
            chosen: 0,
            scroll: 0.0,
            follow: false,
            front: 0,
            leave: None,
            gone: None,
        }
    }

    fn job(&mut self, job: Job) {
        let me = HWND(self.me as _);
        self.jobs.get_or_insert_with(|| spawn(me)).send(job);
    }

    /// Takes in Windows' answer.
    pub fn ready(&mut self, ui: &Ui, msg: u32, lparam: LPARAM) {
        if msg != MSG_HISTORY {
            return;
        }
        // SAFETY: the message owns this box.
        let (state, all) = *unsafe { Box::from_raw(lparam.0 as *mut (History, Vec<Entry>)) };
        self.set(ui, state, all);
    }

    pub fn set(&mut self, ui: &Ui, state: History, mut all: Vec<Entry>) {
        self.pictures.retain(|id, _| all.iter().any(|e| e.id == *id));
        for e in &mut all {
            let Body::Image { width, height, pixels } = &mut e.body else { continue };
            // On the card from here on.
            let pixels = std::mem::take(pixels);
            if !self.pictures.contains_key(&e.id)
                && let Ok(picture) = ui.paint.picture(*width, *height, &pixels)
            {
                self.pictures.insert(e.id.clone(), picture);
            }
        }
        (self.state, self.all) = (state, all);
        self.measure(ui);
    }

    fn found(&self, c: &Config) -> Vec<usize> {
        let mut found = clip::filter(&self.all, &self.query);
        found.retain(|&i| c.pictures || matches!(self.all[i].body, Body::Text { .. }));
        found
    }

    fn height(&self, i: usize) -> f32 {
        self.heights.get(&self.all[i].id).copied().unwrap_or(38.0)
    }

    /// Measured once for every entry: one line, two or three, or a picture.
    fn measure(&mut self, ui: &Ui) {
        self.heights.retain(|id, _| self.all.iter().any(|e| e.id == *id));
        for e in &self.all {
            let high = match &e.body {
                Body::Text { preview, .. } => ui.paint.tall(WORDS, preview, 15.0, Weight::Regular).min([19.0, 56.0, 94.0][self.lines.min(2)]).ceil() + 26.0,
                Body::Image { height, .. } => (*height as f32 / 2.0).clamp(48.0, 110.0) + 20.0,
            };
            self.heights.entry(e.id.clone()).or_insert(high);
        }
    }

    pub fn wheel(&mut self, notches: f32) {
        (self.scroll, self.follow) = (self.scroll - notches * 96.0, false);
    }

    /// Closed without a pick: the window in front before gets the keyboard back.
    pub fn back(&mut self) {
        self.leave = Some(Leave::Back);
    }

    /// The pointer moved: it leads again.
    pub fn led(&mut self) {
        self.follow = false;
    }

    pub fn typed(&mut self, c: char) {
        self.field.typed(c);
        self.asked();
    }

    fn asked(&mut self) {
        let words = self.field.words();
        if words != self.query {
            (self.query, self.chosen, self.scroll) = (words, 0, 0.0);
        }
    }

    pub fn key(&mut self, vk: VIRTUAL_KEY, c: &Config) -> Act {
        let found = self.found(c);
        let last = found.len().saturating_sub(1);
        match vk {
            VK_ESCAPE => {
                self.leave = Some(Leave::Back);
                return Act::Close;
            }
            VK_DOWN => (self.chosen, self.follow) = ((self.chosen + 1).min(last), true),
            VK_UP => (self.chosen, self.follow) = (self.chosen.saturating_sub(1), true),
            VK_RETURN => {
                if let Some(&i) = found.get(self.chosen) {
                    self.pick(i);
                    return Act::Close;
                }
            }
            VK_DELETE if !self.field.busy() => {
                if let Some(&i) = found.get(self.chosen) {
                    self.remove(i);
                }
            }
            _ => {
                self.field.key(vk, crate::field::ctrl(), held(VK_SHIFT));
                self.asked();
            }
        }
        Act::None
    }

    fn pick(&mut self, i: usize) {
        self.leave = Some(Leave::Paste(self.all[i].id.clone()));
    }

    fn remove(&mut self, i: usize) {
        let gone = self.all.remove(i);
        self.job(Job::Delete(gone.id));
    }

    pub fn draw(&mut self, ui: &Ui, r: Rect, c: &Config) -> Act {
        let mut act = Act::None;
        if std::mem::replace(&mut self.lines, c.lines) != c.lines {
            self.heights.clear();
            self.measure(ui);
        }
        let found = self.found(c);
        self.chosen = self.chosen.min(found.len().saturating_sub(1));
        let list = Rect::new(r.x + PAD - 6.0, r.y + TOP, r.w - 2.0 * PAD + 12.0, r.h - TOP - 12.0);
        let full: f32 = found.iter().map(|&i| self.height(i) + GAP).sum::<f32>() - GAP;
        let most = (full - list.h + 8.0).max(0.0);
        if self.follow {
            let top: f32 = found[..self.chosen.min(found.len())].iter().map(|&i| self.height(i) + GAP).sum();
            let high = found.get(self.chosen).map_or(0.0, |&i| self.height(i));
            self.scroll = self.scroll.clamp((top + high - list.h).min(top), top);
        }
        self.scroll = self.scroll.clamp(0.0, most);
        let off = ui.length(id("clips-scroll"), 0, self.scroll, 0.24, 1.0);
        let (mut removed, mut picked) = (None, None);
        // Under the others, which close up over it.
        if let Some((key, row, words)) = &self.gone {
            let k = ui.spring_from(id(("clip-gone", key)), 0, 1.0, 0.0, 0.3, 1.0).clamp(0.0, 1.0);
            let row = row.shifted(60.0 * (1.0 - k), 0.0);
            ui.paint.clipped(list, || {
                ui.paint.rounded(row, 20.0, k, || {
                    ui::controls::tile(ui, row, 20.0, ui.ink.card, 1.0);
                    let at = Rect::new(row.x + 16.0, row.y + 13.0, WORDS, row.h - 25.0);
                    ui.paint.lines(at, words, 15.0, Weight::Regular, ui.ink.text);
                });
            });
            if k < 0.02 {
                self.gone = None;
            }
        }
        ui.paint.clipped(list, || {
            let mut y = list.y - off;
            for (n, &i) in found.iter().enumerate() {
                let high = self.height(i);
                let e = &self.all[i];
                let key = id(("clip", &e.id));
                // The others close up when one goes.
                let at = ui.spring(key, 0, y + off - list.y, 0.36, 0.84) - off + list.y;
                y += high + GAP;
                let row = Rect::new(list.x + 6.0, at, list.w - 12.0, high);
                if row.bottom() < list.y || row.y > list.bottom() {
                    continue;
                }
                let area = Rect { y: row.y.max(list.y), h: row.bottom().min(list.bottom()) - row.y.max(list.y), ..row };
                let touch = ui.touch(key, area);
                if touch.hover && ui.pointer.at.is_some() && !self.follow {
                    self.chosen = n;
                }
                let row = row.grown(-1.5 * touch.flex());
                let on = ui.spring(key, 1, if n == self.chosen { 1.0 } else { 0.0 }, 0.2, 1.0);
                ui::controls::tile(ui, row, 20.0, ui.ink.card, 1.0);
                ui.paint.plate(row, 20.0, faded(ui.ink.pick, on));
                match &e.body {
                    Body::Text { preview, .. } => {
                        let words = Rect::new(row.x + 16.0, row.y + 13.0, WORDS, row.h - 25.0);
                        _ = ui.paint.lines(words, preview, 15.0, Weight::Regular, ui.ink.text);
                    }
                    Body::Image { width, height, .. } => {
                        if let Some(p) = self.pictures.get(&e.id) {
                            let (w, h) = (*width as f32, *height as f32);
                            let k = ((row.h - 20.0) / h).min((row.w - 64.0) / w);
                            let at = Rect::new(row.x + 10.0, row.y + (row.h - h * k) / 2.0, w * k, h * k);
                            ui.paint.rounded(at, 12.0, 1.0, || ui.paint.image(at, p, 1.0));
                        }
                    }
                }
                // Away with it: the button comes with the pointer.
                let bin = point(row.right() - 24.0, row.y + 24.0_f32.min(row.h / 2.0));
                let over = ui.over(Rect::around(bin, 32.0, 32.0)) && ui.over(list);
                if over {
                    ui.hint(&touch, "Delete", Rect::around(bin, 32.0, 32.0));
                }
                if touch.wash > 0.01 {
                    ui.paint.disc(bin, 15.0, faded(if over { ui.ink.red } else { ui.ink.fill }, touch.wash));
                    ui.paint.icon(bin, Icon::Trash, 17.0, faded(if over { WHITE } else { ui.ink.text }, touch.wash), 0.0);
                }
                if touch.clicked {
                    if over { removed = Some((i, row)) } else { picked = Some(i) }
                }
            }
        });
        self.head(ui, r, &found);
        let middle = Rect::new(r.x + PAD, r.y + TOP + 90.0, r.w - 2.0 * PAD, 26.0);
        match self.state {
            History::Off => {
                ui.paint.text(middle, "Clipboard history is off", 17.0, Weight::Bold, Side::Middle, ui.ink.text);
                ui.paint.text(middle.shifted(0.0, 28.0), "Turn it on and what you copy shows up here", 14.0, Weight::Regular, Side::Middle, ui.ink.second);
                let at = Rect::around(point(middle.center().x, middle.y + 90.0), 150.0, 44.0);
                if button(ui, id("clips-on"), at, "Turn on", true) {
                    self.job(Job::Enable);
                }
            }
            History::Denied => ui.paint.text(middle, "Windows did not hand over the history", 15.0, Weight::Medium, Side::Middle, ui.ink.second),
            History::On if found.is_empty() => {
                let s = if self.query.is_empty() { "Nothing copied yet" } else { "Nothing like that" };
                ui.paint.text(middle, s, 15.0, Weight::Medium, Side::Middle, ui.ink.second);
            }
            _ => {}
        }
        if let Some((i, row)) = removed {
            let words = match &self.all[i].body {
                Body::Text { preview, .. } => preview.clone(),
                Body::Image { .. } => String::new(),
            };
            self.gone = Some((self.all[i].id.clone(), row, words));
            ui.go_on(true);
            self.remove(i);
        }
        if let Some(i) = picked {
            self.pick(i);
            act = Act::Close;
        }
        act
    }

    fn head(&mut self, ui: &Ui, r: Rect, found: &[usize]) {
        ui.paint.text(Rect::new(r.x + PAD + 4.0, r.y + 20.0, 240.0, 34.0), "Clipboard", 26.0, Weight::Bold, Side::Left, ui.ink.text);
        if !self.all.is_empty() {
            let at = Rect::new(r.right() - PAD - 92.0, r.y + 20.0, 92.0, 34.0);
            // Twice: the first press only asks.
            let armed = id("clips-clear");
            let left = ui.kept(armed, 0);
            let sure = left > 0.0;
            if button(ui, armed, at, if sure { "Sure?" } else { "Clear all" }, sure) {
                if sure {
                    self.all.clear();
                    self.job(Job::Clear);
                    ui.put(armed, 0, 0.0);
                } else {
                    ui.put(armed, 0, 1.0);
                }
            } else if sure && !ui.over(at) {
                ui.put(armed, 0, 0.0);
            }
        }
        let field = Rect::new(r.x + PAD, r.y + 70.0, r.w - 2.0 * PAD, 48.0);
        let touch = ui.touch(id("clips-search"), field);
        ui::controls::tile(ui, field, 24.0, ui.ink.fill, 1.0);
        ui.paint.icon(point(field.x + 26.0, field.center().y), Icon::Search, 20.0, ui.ink.second, touch.t);
        let words = Rect::new(field.x + 48.0, field.y, field.w - 100.0, field.h);
        self.field.mouse(ui, field, words, 16.0, Side::Left);
        self.field.draw(ui, words, 16.0, Side::Left, "Search what you copied");
        if !self.query.is_empty() {
            let count = Rect::new(field.right() - 60.0, field.y, 44.0, field.h);
            ui.paint.text(count, &found.len().to_string(), 14.0, Weight::Medium, Side::Right, ui.ink.third);
        }
    }
}

/// Win+V, or the button in the dock: opens it, closes it when it is open.
pub fn toggle(float: HWND) {
    // SAFETY: a plain query.
    let front = unsafe { GetForegroundWindow() };
    let opened = float::with(float, |f| {
        if f.is_open() {
            if let View::Clips(v) = &mut f.view {
                v.leave = Some(Leave::Back);
            }
            f.close();
            return false;
        }
        if let View::Clips(v) = &mut f.view {
            WATCHING.store(true, Ordering::Relaxed);
            (v.query, v.chosen, v.scroll, v.leave) = (String::new(), 0, 0.0, None);
            v.field = Field::default();
            v.front = front.0 as isize;
        }
        f.show((W, H), 0.62).is_ok()
    });
    if opened == Some(true) {
        // Windows hands its history to the program in front only.
        input::take_foreground(float);
        float::with(float, |f| {
            if let View::Clips(v) = &mut f.view {
                v.job(Job::Refresh);
            }
        });
    }
    settle(float);
}

/// Does what the pane was closed for, outside of any drawing.
pub fn settle(float: HWND) {
    float::with(float, |f| {
        let (open, paste, plain) = (f.is_open(), f.config.paste, f.config.plain);
        let View::Clips(v) = &mut f.view else { return };
        if open {
            return;
        }
        WATCHING.store(false, Ordering::Relaxed);
        let front = v.front;
        match v.leave.take() {
            Some(Leave::Paste(id)) if paste && plain => v.job(Job::Plain(id, front)),
            Some(Leave::Paste(id)) if paste => v.job(Job::Paste(id, front)),
            Some(Leave::Paste(id)) => v.job(Job::Put(id, front)),
            Some(Leave::Back) => v.job(Job::Back(Vec::new(), front)),
            None => {}
        }
    });
}

pub fn stop(float: HWND) {
    float::with(float, |f| {
        if let View::Clips(v) = &mut f.view
            && let Some(jobs) = v.jobs.take()
        {
            jobs.send(Job::Stop);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_end_before_the_button_that_deletes_them() {
        // A row is as wide as the pane within its padding; the words start 16 in, the button is a
        // disc of 15 around a point 24 from the right.
        assert!(16.0 + WORDS <= W - 2.0 * PAD - 24.0 - 15.0);
    }
}

//! The panel of now: the day, what is on, how loud, the theme, what plays, what apps told, and the
//! month.

mod pane;

use crate::config::{self, Config};
use crate::media;
use crate::notes::{self, Note};
use crate::radios::Radios;
use ui::controls::{level, round, segmented, small, tile};
use ui::ink::{Rgba, WHITE, black, faded, mixed, rgb, white};
use std::collections::HashMap;
use ui::{Icon, Rect, Side, Ui, Weight, id, point};
pub use pane::{More, Which, Wish};
use windows::Win32::Graphics::Direct2D::ID2D1Bitmap1;

pub const W: f32 = 392.0;
const PAD: f32 = 22.0;

/// Where each part stands in [`crate::config::PANEL`]. The first four are switches.
const ROUND: usize = 4;
const SOUND: usize = 4;
const THEME: usize = 5;
const PLAYS: usize = 6;
const NOTES: usize = 7;
const MONTH: usize = 8;
/// Drawn below the loudness; last among the settings, so that what was kept stays where it was.
const LIGHT: usize = 9;

/// How high each part is.
const DAY: f32 = 72.0;
const LOUD: f32 = 50.0;
const THEMES: f32 = 36.0;
const CALENDAR: f32 = 284.0;
/// How high one of its switches is, and how far the next is from it, each way. `low`: on a low screen.
const fn cells(low: bool) -> (f32, f32) {
    if low { (46.0, 8.0) } else { (54.0, 10.0) }
}
/// What is on, where it is not the chosen colour: Focus, and the light of a screen.
const INDIGO: Rgba = rgb(94, 92, 230);
const SUN: Rgba = rgb(255, 170, 0);
/// At the foot of the panel.
const FOOT: f32 = 16.0;

/// A switch under a press: it gives half as much as a button of its own, or it would touch the one next to it.
fn beside(at: Rect, given: Rect) -> Rect {
    let half = |a: f32, b: f32| (a + b) / 2.0;
    Rect::new(half(at.x, given.x), half(at.y, given.y), half(at.w, given.w), half(at.h, given.h))
}

/// What the PC says.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct State {
    /// How loud, 0 to 1, and whether it is muted. None without an output.
    pub sound: Option<(f32, bool)>,
    pub radios: Radios,
    /// Light, dark, or as the PC is.
    pub theme: usize,
    pub wired: bool,
    pub online: bool,
    /// Do not disturb is on: calls and alarms still come through.
    pub dnd: bool,
    /// Laptop battery: `(percent 0..=100, charging)`. None on desktops without a battery.
    pub battery: Option<(u8, bool)>,
    /// Keyboard layout code (e.g. `['E', 'N']`) when more than one layout is installed.
    pub lang: Option<[char; 2]>,
}

impl State {
    /// Without the battery and the language of the keyboard where their switches are off.
    pub fn shown(self, c: &Config) -> Self {
        Self { battery: self.battery.filter(|_| c.corner[config::BATTERY]), lang: self.lang.filter(|_| c.corner[config::KEYBOARD]), ..self }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Quiet {
    Toggle,
    /// Until it is turned off.
    On,
    Off,
    ForHour,
    UntilTomorrow,
}

/// What the user asked for.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Ask {
    Radio(usize, bool),
    Mute,
    Level(f32),
    Theme(usize),
    Settings,
    Media(media::Do),
    /// Opens the app a notification came from.
    Note(u32),
    /// Takes one away, or all of them.
    Drop(Option<u32>),
    /// Takes away all notifications belonging to the same app as this id.
    DropStack(u32),
    /// Turns to the page of all of them, or back.
    All(bool),
    /// Do not disturb toggle or timed quiet mode.
    Dnd(Quiet),
}

/// What plays, above the calendar, with the room below it.
const CARD: f32 = 92.0;
const CARD_LOW: f32 = 122.0;
const CARD_WIDE: f32 = 172.0;
/// From one dot to the next, for the players there are.
const DOTS: f32 = 14.0;
/// Notifications, below it: their heading, and each.
const HEAD: f32 = 34.0;
const NOTE: f32 = 62.0;
/// So many at most, until all are asked for: the panel stays one page.
const MOST: usize = 3;
/// The page of all of them: their first one is this far from its top.
const FIRST: f32 = 78.0;
/// What one says is read there up to this height.
const LONG: f32 = 160.0;
/// Above the panel, and the dock below it.
const AROUND: f32 = 110.0;

/// Where the parts of the panel lie, each from its top. None for what is not shown.
struct Layout {
    toggles: Option<f32>,
    sound: Option<f32>,
    light: Option<f32>,
    theme: Option<f32>,
    card: Option<f32>,
    notes: Option<f32>,
    month: Option<f32>,
    /// How high the panel is, and how high without what plays and what apps told.
    high: f32,
    bare: f32,
    day: f32,
    loud: f32,
    cal: f32,
}

impl Layout {
    /// One part below the other: what is not there takes no room. `list`: how high the notifications are.
    #[cfg(test)]
    fn of(shows: &[bool; 10], card_h: f32, list: f32) -> Self {
        Self::of_room(shows, card_h, list, false)
    }

    fn of_room(shows: &[bool; 10], card_h: f32, list: f32, tight: bool) -> Self {
        let (day, loud, cal, foot) = if tight { (60.0, 42.0, 252.0, 12.0) } else { (DAY, LOUD, CALENDAR, FOOT) };
        let (g_tog, g_snd, g_lgt, g_thm, g_more) = if tight { (10.0, 10.0, 8.0, 10.0, 10.0) } else { (12.0, 12.0, 10.0, 12.0, 12.0) };
        let mut end = day;
        let mut next = |there: bool, gap: f32, high: f32| {
            there.then(|| {
                let y = end + gap;
                end = y + high;
                y
            })
        };
        let (cell, between) = cells(tight);
        let rows = if shows[..2].contains(&true) { 2.0 } else { 1.0 };
        let toggles = next(shows[..ROUND].contains(&true), g_tog, (cell + between) * rows - between);
        let sound = next(shows[SOUND], g_snd, loud);
        let light = next(shows[LIGHT], if sound.is_some() { g_lgt } else { g_snd }, loud);
        let theme = next(shows[THEME], g_thm, THEMES);
        // What comes and goes stands here, and pushes the calendar down.
        let more = end + g_more;
        let card = if shows[PLAYS] { card_h } else { 0.0 };
        let notes = if list > 0.0 && shows[NOTES] { HEAD + list + 6.0 } else { 0.0 };
        let bare = more + 4.0 + if shows[MONTH] { cal + foot } else { 0.0 };
        Self {
            toggles,
            sound,
            light,
            theme,
            card: (card > 0.0).then_some(more),
            notes: (notes > 0.0).then_some(more + card),
            month: shows[MONTH].then_some(more + 4.0 + card + notes),
            high: bare + card + notes,
            bare,
            day,
            loud,
            cal,
        }
    }
}

/// How much of the colours of a cover the card of what plays has, and how much darker they get in the dark and lighter in
/// the light.
pub const WASH: [f32; 3] = [0.78, 0.3, 0.46];

/// The cover of what plays, and its colours as the ground of the card.
pub struct Cover {
    face: ID2D1Bitmap1,
    wash: ID2D1Bitmap1,
}

#[derive(Default)]
pub struct Now {
    /// Which of [`crate::config::PANEL`] the panel shows.
    pub shows: [bool; 10],
    pub plays: Option<media::Plays>,
    cover: Option<Cover>,
    /// The one before it, while that goes.
    before: Option<Cover>,
    /// The title that its card had last.
    told: String,
    /// The newest first.
    pub notes: Vec<Note>,
    /// Dismissed, for Windows to be told.
    pub gone: Vec<u32>,
    pub faces: HashMap<String, ID2D1Bitmap1>,
    /// How high the screen is.
    pub room: f32,
    pub month: crate::month::Month,
    /// The lists that the switches and the round buttons turn into.
    pub more: More,
    /// On the page of all notifications: how high they are together, how far they are scrolled, and
    /// where they stand.
    pub all: bool,
    tall: f32,
    scroll: f32,
    view: Rect,
    /// How high each is then.
    highs: HashMap<u32, f32>,
    /// Where a pull across what plays began.
    swipe_from: Option<f32>,
    /// App id (`note.from`) of the notification stack currently fanned open.
    pub expanded: Option<String>,
}

/// Which app it belongs to.
fn whose(n: &Note) -> &str {
    if n.from.is_empty() { &n.app } else { &n.from }
}

/// Groups note indices by app (`note.from`), preserving newest-first group order.
pub fn grouped(notes: &[Note]) -> Vec<(&str, Vec<usize>)> {
    let mut out: Vec<(&str, Vec<usize>)> = Vec::new();
    for (i, n) in notes.iter().enumerate() {
        let key = whose(n);
        match out.iter_mut().find(|(k, _)| *k == key) {
            Some((_, list)) => list.push(i),
            None => out.push((key, vec![i])),
        }
    }
    out
}

/// The cards of a closed stack look out below the top one: how many of them, how far each below the one before and
/// how much narrower on each side, and their corner. How much of each is there.
const LIPS: usize = 2;
const LIP: (f32, f32) = (14.0, 7.0);
const LIP_ROUND: f32 = 12.0;
const LIP_SEEN: [f32; LIPS] = [0.8, 0.5];
/// The corner of a notification, and how high the line over an open stack is.
const CARD_ROUND: f32 = 20.0;
const BAR: f32 = 30.0;
/// How the cards come out from under the top one, and go back.
const UNFOLD: (f32, f32) = (0.36, 0.8);

/// The room an open stack takes: its line, its cards, and a gap, so that the next app is not taken for one of them.
const AFTER: f32 = 10.0;
fn opened(count: usize) -> f32 {
    BAR + count as f32 * NOTE + AFTER
}

/// Extra peeking room under a collapsed stack of `count` notifications.
fn stack_extra(count: usize) -> f32 {
    count.saturating_sub(1).min(LIPS) as f32 * LIP.1
}

/// The card `k` of a stack that is open by `t`, its corner, and how much of its plate is there. `top`: the top one
/// while it is closed.
fn card(top: Rect, k: usize, t: f32) -> (Rect, f32, f32) {
    let (deep, some) = (k.min(LIPS) as f32, t.clamp(0.0, 1.0));
    let mix = |a: f32, b: f32, t: f32| a + (b - a) * t;
    let inset = mix(deep * LIP.0, 0.0, some);
    let y = mix(deep * LIP.1, BAR + k as f32 * NOTE, t);
    let (round, seen) = if k == 0 { (CARD_ROUND, 1.0) } else { (LIP_ROUND, LIP_SEEN.get(k - 1).copied().unwrap_or(0.0)) };
    (Rect::new(top.x + inset, top.y + y, top.w - 2.0 * inset, top.h), mix(round, CARD_ROUND, some), mix(seen, 1.0, some))
}

/// Where the day has a notification: its height there, how many it stands for (none: it is inside a closed
/// stack), and whether it is the first of an open one.
struct Place {
    note: usize,
    y: f32,
    count: usize,
    first: bool,
}

/// What of a card looks out from under the one before it. A card lets through what is behind it, so a whole one would
/// lie on its words.
fn under(ui: &Ui, (over, round): (Rect, f32), r: Rect, draw: impl FnOnce()) {
    if r.y >= over.bottom() { draw() } else { ui.paint.beneath(over, round, r.grown(8.0), draw) }
}

/// The cards behind the top one of a closed stack.
fn behind(ui: &Ui, top: Rect, count: usize, seen: f32) {
    for k in 1..count.min(LIPS + 1) {
        let ((over, before, _), (r, round, there)) = (card(top, k - 1, 0.0), card(top, k, 0.0));
        // As glass ends: its rim catches the light, or nothing would tell it from the card before it.
        let (rim, fill) = (white(if ui.dark() { 0.15 } else { 0.42 }), faded(ui.ink.fill, 1.7));
        under(ui, (over, before), r, || ui.paint.tile(r, round, faded(fill, seen * there), faded(rim, seen * there)));
    }
}

impl Now {
    pub fn height(&self) -> f32 {
        // The panel stays as high as it is, or grows: what it turns into rises inside of it.
        let day = self.layout().high;
        if self.all {
            return (FIRST + self.tall + 10.0).min(self.room - AROUND).max(day);
        }
        // A list that is higher than the panel has it grow.
        let list = self.more.open.map_or(0.0, |w| (self.more.high(w) + 20.0).min(self.room - AROUND));
        day.max(list)
    }

    /// Shows all of them, or only the newest.
    pub fn spread(&mut self, ui: &Ui, all: bool) {
        (self.all, self.scroll) = (all, 0.0);
        self.highs.clear();
        self.measure(ui);
    }

    /// Those that were read, from the first on.
    fn read(&self) -> impl Iterator<Item = usize> + '_ {
        (0..self.notes.len()).filter(|n| !self.notes[*n].title.is_empty())
    }

    fn measure(&mut self, ui: &Ui) {
        self.all &= !self.notes.is_empty();
        if !self.all {
            return;
        }
        for n in &self.notes {
            self.highs.entry(n.id).or_insert_with(|| {
                let body = ui.paint.high(if n.body.is_empty() { &n.app } else { &n.body }, 13.0, Weight::Regular, W - 2.0 * PAD - 100.0);
                (body.min(LONG) + 38.0).max(NOTE - 6.0)
            });
        }
        self.tall = self.read().map(|n| self.high(n) + 6.0).sum();
    }

    fn high(&self, n: usize) -> f32 {
        self.highs.get(&self.notes[n].id).copied().unwrap_or(NOTE - 6.0)
    }

    /// True when it was over the notifications, and there are more than are seen.
    pub fn wheel(&mut self, ui: &Ui, notches: f32) -> bool {
        let more = self.tall - self.view.h;
        let on = self.all && more > 0.5 && ui.over(self.view);
        if on {
            self.scroll = (self.scroll - notches * 90.0).clamp(0.0, more);
        }
        on
    }

    fn card_h(&self) -> f32 {
        match &self.plays {
            None => 0.0,
            Some(p) if p.end.is_none_or(|e| e <= 0.0) => CARD,
            Some(_) if self.tight() => CARD_LOW,
            Some(_) => CARD_WIDE,
        }
    }

    fn tight(&self) -> bool {
        self.room > 0.0 && self.room < 780.0
    }

    fn notes_height(&self) -> f32 {
        if !self.shows[NOTES] {
            return 0.0;
        }
        let groups = grouped(&self.notes);
        let expanded_open = self.expanded.as_deref().is_some_and(|key| groups.iter().any(|(k, ids)| *k == key && ids.len() >= 2));
        let max_h = if expanded_open {
            (self.room - AROUND - 220.0).max(0.0)
        } else {
            (self.room - AROUND - Layout::of_room(&self.shows, self.card_h(), 0.0, self.tight()).high - HEAD).max(0.0)
        };
        let mut h = 0.0;
        for (i, (key, ids)) in groups.into_iter().take(MOST).enumerate() {
            let need = if ids.len() >= 2 && self.expanded.as_deref() == Some(key) {
                opened(ids.len())
            } else {
                NOTE + stack_extra(ids.len())
            };
            if i > 0 && h + need > max_h {
                break;
            }
            h += need;
        }
        h.min(max_h)
    }

    fn layout(&self) -> Layout {
        let shows = if self.expanded.is_some() { { let mut s = self.shows; s[MONTH] = false; s } } else { self.shows };
        Layout::of_room(&shows, self.card_h(), self.notes_height(), self.tight())
    }

    /// As many notification groups as fit beside the rest.
    fn told(&self) -> usize {
        if !self.shows[NOTES] {
            return 0;
        }
        let groups = grouped(&self.notes);
        let expanded_open = self.expanded.as_deref().is_some_and(|key| groups.iter().any(|(k, ids)| *k == key && ids.len() >= 2));
        let max_h = if expanded_open {
            (self.room - AROUND - 220.0).max(0.0)
        } else {
            (self.room - AROUND - Layout::of_room(&self.shows, self.card_h(), 0.0, self.tight()).high - HEAD).max(0.0)
        };
        let (mut h, mut n) = (0.0, 0);
        for (key, ids) in groups.into_iter().take(MOST) {
            let need = if ids.len() >= 2 && self.expanded.as_deref() == Some(key) {
                opened(ids.len())
            } else {
                NOTE + stack_extra(ids.len())
            };
            if n > 0 && h + need > max_h {
                break;
            }
            h += need;
            n += 1;
        }
        n
    }

    pub fn draw(&mut self, ui: &Ui, r: Rect, day: (&str, &str), s: &State) -> Option<Ask> {
        self.measure(ui);
        // The one page turns into the other: its notifications rise from where they are, the rest goes.
        let turned = ui.spring(id("now page"), 0, if self.all { 1.0 } else { 0.0 }, 0.34, 1.0).clamp(0.0, 1.0);
        if turned < 0.002 {
            return self.today(ui, r, day, s, true);
        }
        let asleep = ui.asleep.get();
        let mut ask = None;
        if turned < 0.4 {
            ui.asleep.set(asleep || self.all);
            ui.paint.rounded(r, 0.0, 1.0 - turned / 0.4, || ask = self.today(ui, r, day, s, false));
        }
        ui.asleep.set(asleep || !self.all);
        ask = self.every(ui, r, turned).or(ask);
        ui.asleep.set(asleep);
        ask
    }

    /// The page of all notifications, `turned` so far.
    fn every(&mut self, ui: &Ui, r: Rect, turned: f32) -> Option<Ask> {
        let mix = |a: f32, b: f32| a + (b - a) * turned;
        let from = self.layout().notes.unwrap_or(FIRST);
        let (left, wide) = (r.x + PAD, r.w - 2.0 * PAD);
        let mut ask = None;
        let late = ((turned - 0.4) / 0.6).max(0.0);
        let back = Rect::around(point(left + 18.0, r.y + 38.0), 36.0, 36.0);
        let t = round(ui, id("notes back"), back, (Icon::Left, 17.0), ui.ink.fill, late);
        ui.hint(&t, "Back", back);
        if t.clicked {
            ask = Some(Ask::All(false));
        }
        // The heading grows into a title.
        let size = mix(13.0, 21.0);
        let title = Rect::new(mix(left + 4.0, left + 50.0), r.y + mix(from, 22.0), wide - 130.0, mix(HEAD - 6.0, 32.0));
        ui.paint.text(title, "Notifications", size, Weight::Bold, Side::Left, mixed(ui.ink.second, ui.ink.text, turned));
        let clear = Rect::new(left + wide - 60.0, r.y + mix(from + 1.0, 25.0), 60.0, 26.0);
        // What only the day has beside its heading, there before it is back.
        let early = 1.0 - (turned / 0.4).min(1.0);
        if early > 0.0 {
            let (more, all) = self.beside(ui, Rect::new(left, clear.y - 1.0, wide, HEAD));
            if let Some(words) = more {
                let on = ui.paint.width("Notifications", size, Weight::Bold);
                ui.paint.text(Rect::new(title.x + on, title.y, 80.0, title.h), &words, 13.0, Weight::Bold, Side::Left, faded(ui.ink.second, early));
            }
            if let Some(at) = all {
                let asleep = ui.asleep.replace(true);
                small(ui, id("notes all"), at, "Show all", early);
                ui.asleep.set(asleep);
            }
        }
        if small(ui, id("notes gone"), clear, "Clear", 1.0) {
            ask = Some(Ask::Drop(None));
        }
        self.view = Rect::new(left, r.y + mix(from + HEAD, FIRST), wide, 0.0);
        self.view.h = (r.bottom() - 4.0 - self.view.y).max(0.0);
        let more = (self.tall + 6.0 - self.view.h).max(0.0);
        self.scroll = self.scroll.clamp(0.0, more);
        let off = ui.length(id("notes scroll"), 0, self.scroll, 0.22, 1.0) * turned;
        let (day, mut end) = (self.places(), 0.0);
        // The day finds its heading and its notifications where they are, and does not let them come in anew.
        ui.put(id("notes head"), 0, 1.0);
        for p in day.iter().filter(|p| p.count > 0) {
            ui.put(id(("note", self.notes[p.note].id)), 0, 1.0);
        }
        for group in day.chunk_by(|a, b| whose(&self.notes[a.note]) == whose(&self.notes[b.note])) {
            let (of, p) = (id(("stack", whose(&self.notes[group[0].note]))), &group[0]);
            ui.put(of, 0, if p.first { p.y - BAR } else { p.y });
            ui.put(of, 1, if p.first { 1.0 } else { 0.0 });
        }
        ui.paint.dissolved(self.view, off, more - off, || {
            if early > 0.0
                && let Some(p) = day.iter().find(|p| p.first)
            {
                let asleep = ui.asleep.replace(true);
                self.open_bar(ui, Rect::new(left, self.view.y - off + p.y - BAR - HEAD, wide, 24.0), &self.notes[p.note], early);
                ui.asleep.set(asleep);
            }
            for (k, n) in self.read().enumerate() {
                let high = self.high(n);
                let y = ui.spring(id(("note", self.notes[n].id)), 3, end, 0.28, 1.0);
                let p = day.iter().find(|p| p.note == n);
                let from = p.map_or(NOTE * k as f32, |p| p.y - HEAD);
                let to = Rect { y: self.view.y - off + mix(from, y), h: mix(NOTE - 6.0, high), ..self.view };
                end += high + 6.0;
                if to.bottom() > self.view.y && to.y < self.view.bottom() {
                    // Those that were not told before come in, a stack's from under its top card.
                    let count = p.map_or(0, |p| p.count);
                    ask = self.note(ui, to, n, if count > 0 { 1.0 } else { late }, (count, if count > 1 { early } else { 0.0 }), count).or(ask);
                }
            }
        });
        ask
    }

    /// The page of the day. `notes`: with its notifications.
    fn today(&mut self, ui: &Ui, r: Rect, day: (&str, &str), s: &State, notes: bool) -> Option<Ask> {
        let row = |y: f32, h: f32| Rect::new(r.x + PAD, r.y + y, r.w - 2.0 * PAD, h);
        self.more.drawn_at(r.origin());
        let at = self.layout();
        if at.month.is_none() {
            // Nothing picked there, and nothing for the wheel to turn.
            self.month = Default::default();
        }
        // A day picked in the calendar is told of up here.
        let picked = self.month.told();
        let day = picked.as_ref().map_or(day, |(a, b)| (a.as_str(), b.as_str()));
        let (title_y, date_y) = if at.day < DAY { (14.0, 42.0) } else { (20.0, 51.0) };
        ui.paint.text(row(title_y, 32.0), day.0, 27.0, Weight::Bold, Side::Left, ui.ink.text);
        ui.paint.text(row(date_y, 21.0), day.1, 15.0, Weight::Medium, Side::Left, ui.ink.second);
        // Optional laptop battery and input language chips on the right of the date.
        let mut rx = r.right() - PAD;
        if let Some((pct, charging)) = s.battery {
            let txt = format!("{pct}%");
            let tw = ui.paint.width(&txt, 12.0, Weight::Medium);
            let pill = Rect::new(rx - tw - 30.0, r.y + 24.0, tw + 30.0, 24.0);
            tile(ui, pill, 12.0, ui.ink.fill, 1.0);
            let bat = Rect::new(pill.x + 8.0, pill.center().y - 5.0, 15.0, 10.0);
            let col = if charging { ui.ink.green } else if pct <= 15 { ui.ink.red } else { ui.ink.text };
            ui.paint.ring(bat, 2.5, 1.0, faded(ui.ink.text, 0.7));
            ui.paint.plate(Rect::new(bat.right() + 0.5, bat.center().y - 2.0, 2.0, 4.0), 1.0, faded(ui.ink.text, 0.7));
            ui.paint.plate(Rect::new(bat.x + 1.5, bat.y + 1.5, ((bat.w - 3.0) * pct as f32 / 100.0).max(1.5), bat.h - 3.0), 1.0, col);
            ui.paint.text(Rect::new(bat.right() + 5.0, pill.y, tw + 2.0, pill.h), &txt, 12.0, Weight::Medium, Side::Left, ui.ink.text);
            rx = pill.x - 6.0;
        }
        if let Some(code) = s.lang {
            let txt: String = code.into_iter().collect();
            let pill = Rect::new(rx - 30.0, r.y + 24.0, 30.0, 24.0);
            tile(ui, pill, 12.0, ui.ink.fill, 1.0);
            ui.paint.text(pill, &txt, 11.5, Weight::Bold, Side::Middle, ui.ink.text);
        }
        // What is under an open list does not answer.
        let asleep = ui.asleep.get();
        ui.asleep.set(asleep || self.more.open.is_some());
        let mut ask = at.toggles.and_then(|y| self.toggles(ui, row(y, 0.0), s));
        let (loud, muted) = s.sound.unwrap_or((0.0, true));
        let shown = if muted { 0.0 } else { loud };
        if let Some(y) = at.sound {
            let mut track = row(y, at.loud);
            if s.sound.is_some() {
                let button = Rect::new(track.right() - at.loud, track.y, at.loud, at.loud);
                track.w -= at.loud + 10.0;
                self.opener(ui, Which::Sound, button, Icon::Headphones, "Speakers and apps");
            }
            if let Some(v) = level(ui, id("sound"), track, Icon::loud(shown), ui.ink.accent, s.sound.map(|_| shown))
                && (v - shown).abs() > 0.002
            {
                ask = Some(Ask::Level(v));
            }
        }
        if let Some(y) = at.light {
            self.brightness(ui, row(y, at.loud));
        }
        // The card and the notifications grow out of the space they take.
        let grown = if notes { (r.h - at.bare).clamp(0.0, at.high - at.bare) } else { at.high - at.bare };
        let card_h = self.card_h();
        if let Some(y) = at.card
            && grown > card_h * 0.5
            && let Some(what) = self.card(ui, row(y, card_h - 12.0))
        {
            ask = Some(Ask::Media(what));
        }
        let (more, y) = (at.card.or(at.notes).unwrap_or_default(), at.notes.unwrap_or_default());
        let groups: Vec<(String, Vec<usize>)> = grouped(&self.notes).into_iter().map(|(k, v)| (k.to_string(), v)).collect();
        let shown_groups = if notes { self.told().min(groups.len()) } else { 0 };
        if shown_groups > 0 {
            let seen_h = ui.spring_from(id("notes head"), 0, 0.0, if more + grown >= y + HEAD { 1.0 } else { 0.0 }, 0.22, 1.0).clamp(0.0, 1.0);
            ask = self.heading(ui, row(y, HEAD), seen_h).or(ask);
        }
        let mut cur_y = HEAD;
        let mut expand_to: Option<Option<String>> = None;
        for (app_key, ids) in groups.into_iter().take(shown_groups) {
            let count = ids.len();
            let is_open = count >= 2 && self.expanded.as_deref() == Some(app_key.as_str());
            let of = id(("stack", &app_key));
            let yy = ui.spring(of, 0, cur_y, 0.28, 1.0);
            let t = ui.spring(of, 1, if is_open { 1.0 } else { 0.0 }, UNFOLD.0, UNFOLD.1);
            let top = row(y + yy, NOTE - 6.0);
            let asleep = ui.asleep.get();
            if t > 0.01 && count >= 2 {
                let first = &self.notes[ids[0]];
                ui.asleep.set(asleep || !is_open);
                let (less, clear) = self.open_bar(ui, row(y + yy, 24.0), first, ((t - 0.4) / 0.6).clamp(0.0, 1.0));
                if less {
                    expand_to = Some(None);
                }
                if clear {
                    ask = Some(Ask::DropStack(first.id));
                }
            }
            for (k, &n) in ids.iter().enumerate() {
                let (r, round, plate) = card(top, k, if count >= 2 { t } else { 0.0 });
                let key = id(("note", self.notes[n].id));
                let there = more + grown >= r.y - row(0.0, 0.0).y + (NOTE - 6.0) * 0.8;
                let seen = ui.spring_from(key, 0, 0.0, if there { 1.0 } else { 0.0 }, 0.22, 1.0).clamp(0.0, 1.0);
                if k == 0 {
                    let stack = if count >= 2 { 1.0 - t.clamp(0.0, 1.0) } else { 0.0 };
                    // At rest what looks out below it goes along when it is pressed.
                    let shut = if t.abs() < 0.001 { count } else { 1 };
                    if shut > 1 {
                        ids[1..].iter().for_each(|n| ui.put(id(("note", self.notes[*n].id)), 0, seen));
                    }
                    match self.note(ui, r, n, seen, (count, stack), shut) {
                        Some(Ask::Note(_)) if count >= 2 && !is_open => expand_to = Some(Some(app_key.clone())),
                        Some(Ask::Drop(Some(n))) if count >= 2 && !is_open => ask = Some(Ask::DropStack(n)),
                        other => ask = other.or(ask),
                    }
                } else if t.abs() >= 0.001 {
                    // It is a bare card under the top one, and has words once it is out.
                    let words = ((t - 0.3) / 0.6).clamp(0.0, 1.0);
                    let (over, before, _) = card(top, k - 1, t);
                    ui.asleep.set(asleep || !is_open || t < 0.8);
                    under(ui, (over, before), r, || {
                        tile(ui, r, round, ui.ink.fill, seen * plate * (1.0 - words));
                        ask = self.note(ui, r, n, seen * words, (1, 0.0), 1).or(ask.take());
                    });
                }
                ui.asleep.set(asleep);
            }
            cur_y += if is_open { opened(count) } else { NOTE + stack_extra(count) };
        }
        if let Some(next) = expand_to {
            self.expanded = next;
            ui.go_on(true);
        }
        // It comes back once the cards that lay there are in their stack again.
        let clear = ui.spring_from(id("now month"), 0, 1.0, if at.month.is_some() { 1.0 } else { 0.0 }, 0.4, 1.0);
        let seen = ((clear - 0.55) / 0.45).clamp(0.0, 1.0);
        if let Some(y) = at.month {
            let to = row(y - (at.high - at.bare) + grown, at.cal);
            if seen > 0.99 {
                self.month.draw(ui, to);
            } else if seen > 0.0 {
                ui.paint.rounded(r, 0.0, seen, || self.month.draw(ui, to));
            }
        }
        // Last: its thumb is glass in the hand, over all the rest.
        if let Some(y) = at.theme
            && let Some(i) = segmented(ui, id("theme"), row(y, THEMES), &["Light", "Dark", "System"], s.theme)
        {
            ask = Some(Ask::Theme(i));
        }
        ui.asleep.set(asleep);
        ask
    }

    /// The brightness of the screen the panel is on; with several, the list of them behind a button.
    fn brightness(&mut self, ui: &Ui, mut track: Rect) {
        let here = self.more.here();
        let h = track.h;
        if self.more.screens.len() > 1 {
            let button = Rect::new(track.right() - h, track.y, h, h);
            track.w -= h + 10.0;
            self.opener(ui, Which::Light, button, Icon::List, "All screens");
        }
        let value = here.map(|i| self.more.screens[i].level);
        if let (Some(v), Some(i)) = (level(ui, id("light"), track, Icon::Sun, SUN, value), here) {
            self.more.lit(i, v);
        }
    }

    /// How many more there are, in words, and where "Show all" stands, if there is more to see.
    fn beside(&self, ui: &Ui, r: Rect) -> (Option<String>, Option<Rect>) {
        let shown: usize = grouped(&self.notes).into_iter().take(self.told()).map(|(_, ids)| ids.len()).sum();
        let more = self.notes.len().saturating_sub(shown);
        let cut = |n: &Note| ui.paint.width(&n.body, 13.0, Weight::Regular) > r.w - 110.0;
        let all = more > 0 || self.notes.iter().take(shown).any(cut);
        ((more > 0).then(|| format!("  +{more}")), all.then(|| Rect::new(r.right() - 150.0, r.y + 1.0, 78.0, 26.0)))
    }

    fn heading(&self, ui: &Ui, r: Rect, seen: f32) -> Option<Ask> {
        let (more, all) = self.beside(ui, r);
        let words = format!("Notifications{}", more.unwrap_or_default());
        ui.paint.text(Rect::new(r.x + 4.0, r.y, r.w - 80.0, r.h - 6.0), &words, 13.0, Weight::Bold, Side::Left, faded(ui.ink.second, seen));
        let gone = small(ui, id("notes gone"), Rect::new(r.right() - 60.0, r.y + 1.0, 60.0, 26.0), "Clear", seen);
        if all.is_some_and(|at| small(ui, id("notes all"), at, "Show all", seen)) {
            return Some(Ask::All(true));
        }
        gone.then_some(Ask::Drop(None))
    }

    /// Where the day has the notifications it shows. Those inside a closed stack have no count.
    fn places(&self) -> Vec<Place> {
        let (mut out, mut y) = (Vec::new(), HEAD);
        for (key, ids) in grouped(&self.notes).into_iter().take(self.told()) {
            let stack = ids.len() >= 2;
            let open = stack && self.expanded.as_deref() == Some(key);
            if open {
                y += BAR;
            }
            for (k, note) in ids.iter().copied().enumerate() {
                let count = if open || !stack { 1 } else if k == 0 { ids.len() } else { 0 };
                out.push(Place { note, y, count, first: open && k == 0 });
                if open || !stack {
                    y += NOTE;
                }
            }
            if open {
                y += AFTER;
            }
            if stack && !open {
                y += NOTE + stack_extra(ids.len());
            }
        }
        out
    }

    /// The line over an open stack. Whether it was closed, and whether it was cleared.
    fn open_bar(&self, ui: &Ui, bar: Rect, of: &Note, seen: f32) -> (bool, bool) {
        let key = whose(of);
        // The name folds it, and says so by its arrow. The cross stands over those of the cards.
        let wide = ui.paint.width(&of.app, 12.5, Weight::Bold).min(bar.w - 90.0);
        let name = Rect::new(bar.x - 6.0, bar.y, wide + 38.0, bar.h);
        let less = ui.touch(id(("stack less", key)), name);
        let near = ui.spring(id(("stack less", key)), 5, if less.hover { 1.0 } else { 0.0 }, 0.16, 1.0).clamp(0.0, 1.0);
        ui.paint.plate(name, bar.h / 2.0, faded(ui.ink.hover, near * seen));
        ui.paint.text(Rect::new(bar.x + 4.0, bar.y, wide + 2.0, bar.h), &of.app, 12.5, Weight::Bold, Side::Left, faded(ui.ink.second, seen));
        ui.paint.icon(point(name.right() - 14.0, bar.center().y), Icon::Up, 10.0, faded(ui.ink.second, seen), 0.0);
        ui.hint(&less, "Show less", name);
        let at = Rect::around(point(bar.right() - 22.0, bar.center().y), 24.0, 24.0);
        let clear = round(ui, id(("stack clear", key)), at, (Icon::Close, 10.0), faded(ui.ink.fill, 0.0), seen);
        ui.hint(&clear, "Clear", at);
        (less.clicked, clear.clicked)
    }

    /// One of them. `stack`: how many it stands for, and how far it is the top of a stack: that has their
    /// number in place of its age. `shut`: how many of them it has under it.
    fn note(&self, ui: &Ui, r: Rect, n: usize, seen: f32, (count, stack): (usize, f32), shut: usize) -> Option<Ask> {
        let note = &self.notes[n];
        let key = id(("note", note.id));
        // What is scrolled away is not under the pointer.
        let on = !self.all || ui.over(self.view);
        let over = on && ui.over(r);
        let near = ui.spring(key, 2, if over { 1.0 } else { 0.0 }, 0.16, 1.0).clamp(0.0, 1.0);
        let whole = if on { ui.touch(key, Rect { w: r.w - 40.0, ..r }) } else { ui::Touch::default() };
        let r = ui.give(key, &whole, r);
        let line = r.y + (NOTE - 6.0) / 2.0;
        behind(ui, r, shut, seen * stack);
        tile(ui, r, CARD_ROUND, ui.ink.fill, seen);
        ui.paint.plate(r, CARD_ROUND, faded(ui.ink.hover, near * seen));
        let art = Rect::around(point(r.x + 28.0, line), 32.0, 32.0);
        match self.faces.get(&note.from) {
            Some(pic) => ui.paint.image(art, pic, seen),
            None => {
                ui.paint.plate(art, 9.0, faded(ui.ink.hover, seen));
                ui.paint.icon(art.center(), Icon::Dots, 16.0, faded(ui.ink.second, seen), 0.0);
            }
        }
        let words = Rect::new(art.right() + 12.0, r.y + 9.0, r.right() - art.right() - 12.0 - 66.0 - 16.0 * stack, 19.0);
        let body = if note.body.is_empty() { &note.app } else { &note.body };
        ui.paint.text(words, &note.title, 14.0, Weight::Bold, Side::Left, faded(ui.ink.text, seen));
        if r.h > NOTE - 5.0 {
            let room = Rect::new(words.x, words.y + 20.0, r.w - 100.0, r.bottom() - words.y - 26.0);
            ui.paint.lines(room, body, 13.0, Weight::Regular, faded(ui.ink.second, seen));
        } else {
            ui.paint.text(Rect { w: words.w + 20.0 + 10.0 * stack, ..words.shifted(0.0, 19.0) }, body, 13.0, Weight::Regular, Side::Left, faded(ui.ink.second, seen));
        }
        // The age makes way for the button.
        let age = Rect::new(r.right() - 70.0, words.y, 56.0, 19.0);
        ui.paint.text(age, &notes::ago(note.at, notes::now()), 12.0, Weight::Medium, Side::Right, faded(ui.ink.third, seen * (1.0 - near) * (1.0 - stack)));
        if stack > 0.0 {
            let badge = Rect::new(r.right() - 40.0, r.y + 11.0, 26.0, 19.0);
            ui.paint.plate(badge, 9.5, faded(ui.ink.pick, seen * (1.0 - near) * stack));
            ui.paint.text(badge, &count.to_string(), 11.5, Weight::Bold, Side::Middle, faded(ui.ink.text, seen * (1.0 - near) * stack));
        }
        let gone = Rect::around(point(r.right() - 22.0, line), 26.0, 26.0);
        if round(ui, id(("note gone", note.id)), gone, (Icon::Close, 11.0), ui.ink.fill, near * seen).clicked {
            Some(Ask::Drop(Some(note.id)))
        } else {
            whole.clicked.then_some(Ask::Note(note.id))
        }
    }

    pub fn covered(&mut self, ui: &Ui, cover: Option<&shelldata::Image>) {
        let picture = |i: &shelldata::Image| ui.paint.picture(i.width, i.height, &i.to_premultiplied_bgra()).ok();
        let new = cover.and_then(|i| Some(Cover { face: picture(i)?, wash: picture(&media::wash(i))? }));
        self.before = std::mem::replace(&mut self.cover, new);
        ui.put(id("media"), 9, 0.0);
    }

    /// What plays, and what can be done to it. Where the screen is low, or nothing tells how long it is, the buttons
    /// stand beside its name.
    fn card(&mut self, ui: &Ui, r: Rect) -> Option<media::Do> {
        let p = self.plays.as_ref()?.clone();
        let end = p.end.filter(|e| *e > 0.0);
        let wide = end.is_some() && !self.tight();
        // The new cover comes over the old one, and so do its colours.
        let come = ui.spring(id("media"), 9, 1.0, 0.55, 1.0).clamp(0.0, 1.0);
        if come > 0.995 {
            self.before = None;
        }
        // Where there is no new one the old one goes.
        let old = if self.cover.is_some() { 1.0 } else { 1.0 - come };
        let covers = [(&self.before, old), (&self.cover, come)].map(|(c, seen)| c.as_ref().map(|c| (c, seen)));
        let washed = covers.iter().flatten().fold(0.0f32, |most, c| most.max(c.1));
        ui.paint.plate(r, 26.0, faded(ui.ink.fill, 1.0 - washed));
        for (c, seen) in covers.iter().flatten() {
            ui.paint.pictured(r, 26.0, &c.wash, WASH[0] * seen);
        }
        ui.paint.plate(r, 26.0, faded(if ui.dark() { black(WASH[1]) } else { white(WASH[2]) }, washed));
        ui.paint.tile(r, 26.0, white(0.0), ui.ink.edge);
        // Another player's comes in from its side. Part 1: which is on show, counted from 1. 2: where it comes from.
        let key = id("media");
        let (was, is) = (ui.kept(key, 1), p.index as f32 + 1.0);
        if was != is {
            ui.put(key, 1, is);
            ui.put(key, 2, if was == 0.0 { 0.0 } else { (is - was).signum() });
            ui.put(key, 0, if was == 0.0 { 1.0 } else { 0.0 });
        }
        let seen = ui.spring(key, 0, 1.0, 0.3, 1.0).clamp(0.0, 1.0);
        let slide = 26.0 * ui.kept(key, 2) * (1.0 - seen);
        // The next track of the same player: its words come in anew.
        if self.told != p.title {
            if !self.told.is_empty() && was == is {
                ui.put(key, 10, 0.0);
            }
            self.told.clone_from(&p.title);
        }
        let told = ui.spring(key, 10, 1.0, 0.4, 1.0).clamp(0.0, 1.0);

        let size = if wide { 60.0 } else { 56.0 };
        let art = Rect::new(r.x + 12.0 + slide, r.y + 12.0, size, size);
        // It steps back while nothing plays.
        let face = art.grown(-3.5 * ui.spring(key, 3, if p.on { 0.0 } else { 1.0 }, 0.4, 0.8));
        if washed < 1.0 {
            ui.paint.plate(face, 14.0, faded(ui.ink.fill, seen * (1.0 - washed)));
            ui.paint.icon(face.center(), Icon::Music, 24.0, faded(ui.ink.second, seen * (1.0 - washed)), 0.0);
        }
        for (c, there) in covers.iter().flatten() {
            ui.paint.rounded(face, 14.0, seen * there, || ui.paint.image(face, &c.face, 1.0));
        }
        let keys = [
            (Icon::Prev, "Previous", media::Do::Prev),
            if p.on { (Icon::Pause, "Pause", media::Do::Toggle) } else { (Icon::Play, "Play", media::Do::Toggle) },
            (Icon::Next, "Next", media::Do::Next),
        ];
        // Where the middle button stands, how far the others are from it, and how large the three are.
        let (middle, step, sizes) = if wide {
            (point(r.center().x, r.bottom() - 34.0), 60.0, [40.0, 48.0, 40.0])
        } else {
            (point(r.right() - 66.0, art.center().y), 40.0, [36.0; 3])
        };
        let dots = ui::controls::dots(p.count, DOTS);
        let left = r.x + 12.0 + size + 14.0;
        let right = if wide { r.right() - 16.0 - if p.count > 1 { dots + 8.0 } else { 0.0 } } else { middle.x - step - 24.0 };
        let words = Rect::new(left + slide, art.center().y - 21.0, right - left, 22.0);
        for (n, (text, size, weight, ink)) in [(&p.title, 15.5, Weight::Bold, ui.ink.text), (&p.artist, 14.0, Weight::Regular, ui.ink.second)].into_iter().enumerate() {
            let line = words.shifted(14.0 * (1.0 - told), 21.0 * n as f32);
            let ink = faded(ink, seen * told);
            if !crate::menu::slide(ui, id(("plays", n, text)), line, text, size, weight, ink, ui.over(r)) {
                ui.paint.text(line, text, size, weight, Side::Left, ink);
            }
        }
        let mut did = None;
        for (n, ((icon, says, what), size)) in keys.into_iter().zip(sizes).enumerate() {
            let at = Rect::around(point(middle.x + step * (n as f32 - 1.0), middle.y), size, size);
            let touch = ui::controls::drop(ui, id(("media", n)), at, (icon, 0.5 * size), if wide && n == 1 { 1.0 } else { 0.0 });
            ui.hint(&touch, says, at);
            if touch.clicked {
                did = Some(what);
            }
        }
        if p.count > 1 {
            let at = if wide { point(r.right() - 14.0 - dots / 2.0, r.y + 24.0) } else { point(middle.x, r.y + 9.0) };
            let shown = ui.spring(key, 4, p.index as f32, 0.3, 1.0);
            if let Some(to) = ui::controls::pages(ui, id("media page"), at, p.count, DOTS, shown, "").filter(|to| *to != p.index) {
                did = Some(media::Do::Session(to as isize - p.index as isize));
            }
        }
        // Counted here while it plays: nobody is asked for it.
        let mut on_line = false;
        if let Some(end) = end {
            let long = ui.paint.width(&media::time_text(end), 12.0, Weight::Medium).ceil() + 2.0;
            let line = if wide {
                Rect::new(r.x + 16.0, art.bottom() + 8.0, r.w - 32.0, 22.0)
            } else {
                Rect::new(r.x + 24.0 + long, r.bottom() - 34.0, r.w - 48.0 - 2.0 * long, 22.0)
            };
            let now = p.elapsed().unwrap_or(0.0);
            let asleep = ui.asleep.get();
            ui.asleep.set(asleep || !p.can_seek);
            let slid = ui::controls::track(ui, id("media line"), line, (now / end).clamp(0.0, 1.0) as f32);
            ui.asleep.set(asleep);
            on_line = ui.over(line) || slid.held.is_some();
            if let Some(to) = slid.dropped.map(|to| f64::from(to) * end) {
                did = Some(media::Do::Seek(to));
                // It is there already until the player says so.
                if let Some(p) = &mut self.plays {
                    (p.pos, p.at) = (Some(to), Some(std::time::Instant::now()));
                }
            }
            let now = slid.held.or(slid.dropped).map_or(now, |at| f64::from(at) * end);
            let (y, out) = if wide { (line.bottom() - 2.0, 0.0) } else { (line.center().y - 9.0, long + 8.0) };
            for (x, side, time) in [(line.x - out, Side::Left, now), (line.right() + out - long, Side::Right, end)] {
                ui.paint.text(Rect::new(x, y, long, 18.0), &media::time_text(time), 12.0, Weight::Medium, side, ui.ink.second);
            }
        }
        // A pull across the card goes to the next player.
        if p.count > 1 && !on_line {
            if ui.pointer.pressed && ui.over(r) {
                self.swipe_from = ui.pointer.at.map(|a| a.x);
            } else if !ui.pointer.down
                && let Some(from) = self.swipe_from.take()
                && let Some(to) = ui.pointer.at.map(|a| a.x)
                && (to - from).abs() > 48.0
            {
                did = Some(media::Do::Session(if to < from { 1 } else { -1 }));
            }
        }
        did
    }

    /// The switches, each a piece of glass of its own: what has more behind it is a wide one, the others are round.
    fn toggles(&mut self, ui: &Ui, r: Rect, s: &State) -> Option<Ask> {
        let (high, between) = cells(self.tight());
        let mut ask = None;
        let radios: Vec<usize> = (0..2).filter(|i| self.shows[*i]).collect();
        let w = (r.w - between * radios.len().saturating_sub(1) as f32) / radios.len().max(1) as f32;
        for (n, &i) in radios.iter().enumerate() {
            let at = Rect::new(r.x + (w + between) * n as f32, r.y, w, high);
            let on = s.radios[i];
            let (icon, name, which, lists) = [(Icon::Wifi, "Wi-Fi", Which::Wifi, crate::wifi::there()), (Icon::Bluetooth, "Bluetooth", Which::Bluetooth, crate::bt::there())][i];
            let more = &self.more;
            let to = match i {
                0 if s.online && !s.wired => Some(more.nets.nets.iter().find(|n| n.used).map(|n| &n.name).or(more.used.as_ref()).cloned().unwrap_or_else(|| ui::say::say("Connected").to_string())),
                0 => None,
                _ => more.bt.devices.iter().find(|d| d.connected).map(|d| d.name.clone()),
            };
            let says = on.map(|on| to.filter(|_| on).unwrap_or_else(|| ui::say::say(if on { "On" } else { "Off" }).to_string()));
            // With nothing to choose from all of it is the switch.
            if self.wide(ui, at, (icon, name, says), on, ui.ink.accent, (which, lists && on == Some(true))) {
                ask = Some(Ask::Radio(i, on != Some(true)));
            }
        }
        let y = if radios.is_empty() { r.y } else { r.y + high + between };
        let small: Vec<_> = [(2, Icon::Mute, "Mute", s.sound.map(|v| v.1), Ask::Mute), (3, Icon::Gear, "Settings", Some(false), Ask::Settings)].into_iter().filter(|(i, ..)| self.shows[*i]).collect();
        let taken = (high + between) * small.len() as f32;
        let says = if s.dnd { crate::quiet::words() } else { Some(ui::say::say("Off").to_string()) };
        if self.wide(ui, Rect::new(r.x, y, r.w - taken, high), (Icon::Moon, "Focus", says), Some(s.dnd), INDIGO, (Which::Quiet, true)) {
            ask = Some(Ask::Dnd(Quiet::Toggle));
        }
        for (n, (i, icon, name, state, what)) in small.into_iter().enumerate() {
            let at = Rect::new(r.right() - taken + between + (high + between) * n as f32, y, high, high);
            let key = id(("toggle", i));
            let touch = if state.is_some() { ui.touch(key, at) } else { Default::default() };
            ui.hint(&touch, name, at);
            let on = self.disc(ui, key, &touch, at, state);
            let ink = if state.is_some() { mixed(ui.ink.text, ui.ink.red, on) } else { ui.ink.third };
            ui.paint.bold(beside(at, ui.give(key, &touch, at)).center(), icon, 0.42 * high, ink, touch.t);
            if touch.clicked {
                ask = Some(what);
            }
        }
        ask
    }

    /// A round switch: glass while it is off, white while it is on. Gives how far on it is.
    fn disc(&self, ui: &Ui, key: ui::Id, touch: &ui::Touch, at: Rect, state: Option<bool>) -> f32 {
        let on = ui.spring(key, 0, if state == Some(true) { 1.0 } else { 0.0 }, 0.34, 0.7);
        let at = beside(at, ui.give(key, touch, at));
        let round = at.shorter() / 2.0;
        tile(ui, at, round, ui.ink.fill, 1.0);
        // It fills from its middle, like a drop that spreads.
        ui.paint.disc(at.center(), round * on.max(0.0), white((on * 2.0).clamp(0.0, 1.0)));
        ui.paint.plate(at, round, faded(ui.ink.hover, touch.wash));
        ui.shine(key.with("shine"), if state.is_some() { at } else { Rect::default() }, round);
        on.clamp(0.0, 1.0)
    }

    /// A capsule: its round icon is the switch, and the rest of it turns into the list of what there is, where there is
    /// one. True when it is to be switched.
    fn wide(&mut self, ui: &Ui, r: Rect, (icon, name, says): (Icon, &str, Option<String>), state: Option<bool>, lit: Rgba, (which, lists): (Which, bool)) -> bool {
        self.more.button(which, r);
        let key = id(("wide", which as usize));
        let there = state.is_some();
        let inset = 0.13 * r.h;
        let size = r.h - 2.0 * inset;
        let knob = Rect::new(r.x + inset, r.y + inset, size, size);
        // The switch has its own say before the capsule that it lies in.
        let switch = if there && lists { ui.touch(key.with("switch"), knob.grown(0.5 * inset)) } else { Default::default() };
        let body = if there { ui.touch(key, r) } else { Default::default() };
        let now = beside(r, ui.give(key, &body, r));
        let round = now.shorter() / 2.0;
        tile(ui, now, round, ui.ink.fill, 1.0);
        ui.paint.plate(now, round, faded(ui.ink.hover, body.wash));
        ui.shine(key.with("shine"), if there { now } else { Rect::default() }, round);
        let on = ui.spring(key, 0, if state == Some(true) { 1.0 } else { 0.0 }, 0.34, 0.7);
        let some = on.clamp(0.0, 1.0);
        let k = now.h / r.h;
        let knob = Rect::around(point(now.x + r.h * k / 2.0, now.center().y), size * k, size * k);
        let knob = ui.give(key.with("switch"), &switch, knob);
        ui.paint.disc(knob.center(), knob.w / 2.0, faded(ui.ink.groove, 1.0 - some));
        ui.paint.disc(knob.center(), knob.w / 2.0 * on.max(0.0), faded(lit, on * 2.0));
        ui.paint.disc(knob.center(), knob.w / 2.0, faded(white(0.14), switch.wash));
        let t = if lists { switch.t } else { body.t };
        ui.paint.bold(knob.center(), icon, 0.54 * knob.w, if there { mixed(ui.ink.text, WHITE, some) } else { ui.ink.third }, t);
        let left = knob.right() + 10.0;
        let words = Rect::new(left, now.y, now.right() - left - if lists { 30.0 } else { 14.0 }, now.h);
        let ink = if there { ui.ink.text } else { ui.ink.third };
        match says {
            Some(says) => {
                let (top, low) = (now.center().y - 18.0, now.center().y);
                ui.paint.text(Rect { y: top, h: 19.0, ..words }, name, 14.5, Weight::Bold, Side::Left, ink);
                ui::list::label(ui, key.with("says"), Rect { y: low, h: 17.0, ..words }, &says, 12.5, ui.ink.second, body.hover);
            }
            None => ui.paint.text(words, name, 14.5, Weight::Bold, Side::Left, ink),
        }
        if lists {
            // That there is more: it parts a little under the pointer.
            let (x, by) = (now.right() - 18.0, 5.0 + 1.2 * body.wash);
            for (icon, y) in [(Icon::Up, -by), (Icon::Down, by)] {
                ui.paint.bold(point(x, now.center().y + y), icon, 9.0, ui.ink.second, 0.0);
            }
            if body.clicked || ui.pointer.menu && ui.over(r) {
                self.more.toggle(which);
            }
        }
        switch.clicked || !lists && body.clicked
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_part_lies_on_another() {
        let mixes: [[bool; 10]; 6] = [
            [true; 10],
            [false; 10],
            [true, false, false, true, false, false, true, true, true, false],
            [false, false, false, false, true, true, true, true, false, false],
            [false, false, false, false, false, false, false, false, true, true],
            [true, true, true, true, false, true, false, true, false, true],
        ];
        for shows in mixes {
            for (card, told) in [(0.0, 0), (CARD, 0), (0.0, 2), (CARD_LOW, 1), (CARD_WIDE, MOST)] {
                let at = Layout::of(&shows, card, NOTE * told as f32);
                let told = if shows[NOTES] { told } else { 0 };
                let rows = if shows[0] || shows[1] { 2.0 } else { 1.0 };
                let parts = [(at.toggles, 54.0 * rows + 10.0 * (rows - 1.0)), (at.sound, LOUD), (at.light, LOUD), (at.theme, THEMES), (at.card, card - 12.0), (at.notes, HEAD + NOTE * told as f32 - 6.0), (at.month, CALENDAR)];
                let mut end = DAY;
                for (y, high) in parts.into_iter().filter_map(|(y, h)| Some((y?, h))) {
                    assert!(y >= end + 10.0, "{shows:?} {card} {told}: {y} over {end}");
                    end = y + high;
                }
                assert!((end + 12.0..=end + 20.0).contains(&at.high), "{shows:?} {card} {told}: {end} in {}", at.high);
            }
        }
        // All of it stands where it always stood.
        let all = Layout::of(&[true; 10], 0.0, 0.0);
        assert_eq!((all.toggles, all.sound, all.light, all.theme, all.month, all.high), (Some(84.0), Some(214.0), Some(274.0), Some(336.0), Some(388.0), 688.0));
    }

    /// With everything on show, and music, the newest notification still has room on a screen of 1080 lines.
    #[test]
    fn a_notification_fits_beside_all_the_rest() {
        let all = Layout::of(&[true; 10], CARD_WIDE, 0.0).high;
        assert!(1080.0 - AROUND - all - HEAD >= NOTE + stack_extra(3), "{all}");
    }

    #[test]
    fn notes_group_by_app_newest_first() {
        let n = |id, from: &str| Note { id, app: from.into(), from: from.into(), title: "t".into(), body: "b".into(), at: 0 };
        let notes = [n(1, "Mail"), n(2, "Chat"), n(3, "Mail"), n(4, "Mail")];
        let g = grouped(&notes);
        assert_eq!(g, vec![("Mail", vec![0, 2, 3]), ("Chat", vec![1])]);
    }

    /// From all notifications back to the day: nothing of the heading or the cards may jump, neither on the
    /// way nor when the day takes over.
    #[test]
    fn the_day_comes_back_without_a_flash() {
        let mut ui = Ui::new(&render::Device::new().unwrap(), (420, 1000), 1.0, true).unwrap();
        // An hour and a half old: on a slow PC a minute goes by in here, and "now" would become "1 min".
        let old = notes::now() - 90 * 600_000_000;
        let note = |id, from: &str| Note { id, app: from.into(), from: from.into(), title: format!("Title {id}"), body: "Some words".into(), at: old };
        let state = State::default();
        for open in [None, Some("Chat".to_string())] {
            let mut now = Now { room: 1000.0, shows: [true; 10], notes: vec![note(1, "Mail"), note(2, "Chat"), note(3, "Chat"), note(4, "Chat")], expanded: open.clone(), ..Default::default() };
            let mut frame = |now: &mut Now| {
                ui.advance(1.0 / 120.0);
                ui.begin();
                now.draw(&ui, Rect::new(10.0, 10.0, W, 960.0), ("Thursday", "December 24"), &state);
                ui.end().unwrap();
                ui.board.read().unwrap()
            };
            let mut rest = |now: &mut Now| (0..300).map(|_| frame(now)).last().unwrap();
            let apart = |a: &[u8], b: &[u8]| a.iter().zip(b).map(|(a, b)| a.abs_diff(*b)).max().unwrap_or(0);
            let day = rest(&mut now);
            (now.all, now.scroll) = (true, 0.0);
            assert!(apart(&rest(&mut now), &day) > 40, "all of them look otherwise");
            now.all = false;
            let all: Vec<_> = (0..300).map(|_| frame(&mut now)).collect();
            // Past the quick part of the way each frame is close to the one before.
            // Words that move by a last pixel are no jump: what counts is how much there is around a place.
            let around = |p: &[u8]| -> Vec<f32> {
                let light = |x: usize, y: usize| p[(y * 420 + x) * 4..][..4].iter().map(|c| f32::from(*c)).sum::<f32>();
                (0..1000 / 14).flat_map(|b| (0..420 / 14).map(move |a| (a * 14, b * 14))).map(|(x, y)| (0..196).map(|i| light(x + i % 14, y + i / 14)).sum::<f32>() / 784.0).collect()
            };
            let seen: Vec<_> = all.iter().map(|p| around(p)).collect();
            let jumps: Vec<f32> = seen.windows(2).map(|w| w[0].iter().zip(&w[1]).map(|(a, b)| (a - b).abs()).fold(0.0, f32::max)).collect();
            println!("open {open:?}: {:.1?}", &jumps[20..70]);
            let most = jumps[45..].iter().copied().fold(0.0, f32::max);
            assert!(most <= 12.0, "a jump of {most}, open: {open:?}");
            assert_eq!(apart(all.last().unwrap(), &day), 0, "open: {open:?}");
        }
    }
}

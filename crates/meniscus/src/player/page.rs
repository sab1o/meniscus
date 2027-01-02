//! What the window of a film shows, and what the hand and the keys do to it. The film itself runs elsewhere: what is
//! wanted of it goes out as [`Do`], and comes back as calls.

use super::engine::{Ask, Facts};
use super::keys::{Key, key};
use super::kept::Loud;
use super::layout::{self, Bar, fit};
use super::subs::Subs;
use crate::media::time_text;
use crate::show::glass::{self, Note};
use crate::show::rest::{self, Holds};
use crate::show::{self, State, Win, inside, name};
use render::Device;
use render::film::Reel;
use render::glass::board::Pane;
use render::glass::recipe::Recipe;
use std::time::{Duration, Instant};
use ui::controls::{button, row, track};
use ui::ink::{Ink, WHITE, black, faded, white};
use ui::list::{List, act, choice};
use ui::popup::Popup;
use ui::{Icon, Point, Rect, Side, Ui, Weight, id, point};
use windows::Win32::Graphics::Direct2D::ID2D1Bitmap1;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows_core::Result;

pub const RATES: [f64; 7] = [0.5, 0.75, 1.0, 1.25, 1.5, 1.75, 2.0];
/// The line of the volume stays out so long after a key or the wheel.
const LOUD: Duration = Duration::from_millis(1300);
/// Films are seen in the dark, whatever the rest looks like: nothing bright lies beside them.
const DARK: bool = true;
/// Two clicks within this time are one.
const TWICE: Duration = Duration::from_millis(400);

pub enum Do {
    Win(Win),
    Ask(Ask),
    /// Shows this film, from there on if it says where.
    Open(String, Option<f64>),
    /// Remembers where this film is left, of how much.
    Keep(String, (f64, f64)),
    /// The picture at this time, for the line of the film.
    Peek(f64),
    With(Pick, String),
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Pick {
    Rates,
    Rate(u8),
    Sounds,
    Sound(u32),
    Words,
    Word(Option<u8>),
    Again,
    Full,
    Show,
    Path,
    With,
    About,
    Delete,
}

/// What is known of the film so far.
#[derive(Clone, Debug, Default, PartialEq)]
enum Is {
    #[default]
    Coming,
    Open(Facts),
    /// Windows cannot show it.
    Failed,
}

struct Shown {
    picture: ID2D1Bitmap1,
    size: (u32, u32),
    /// Of the film: it may be shown in another size for a moment.
    film: (u32, u32),
}

/// What is said now, as a picture: words with an outline are drawn many times over.
struct Said {
    of: (usize, usize),
    size: f32,
    room: f32,
    picture: ID2D1Bitmap1,
    wide: f32,
    high: f32,
}

pub struct Page {
    pub ui: Ui,
    win: State,
    files: Vec<String>,
    at: usize,
    is: Is,
    shown: Option<Shown>,
    /// The film before, which goes as this one comes.
    before: Option<Shown>,
    /// Another film was asked for, and has no picture yet.
    comes: bool,
    pub plays: bool,
    ended: bool,
    now: f64,
    /// How many jumps were asked for. Until all are done the film is where it will be, not where it says.
    jumps: u32,
    jumped: u32,
    pub loud: Loud,
    pub rate: f64,
    pub again: bool,
    subs: Vec<Subs>,
    words: Option<usize>,
    said: Option<Said>,
    /// The line is in the hand: where it was sent to last.
    scrub: Option<f64>,
    peek: Option<(ID2D1Bitmap1, (u32, u32))>,
    peeked: f64,
    louder: Option<Instant>,
    asked: (u32, u32),
    menu: Popup<Pick>,
    note: Option<Note>,
    moved: Option<Instant>,
    seen: f32,
    over: [Rect; 4],
    /// Where the picture was pressed, and when it was clicked last.
    press: Option<Point>,
    click: Option<Instant>,
    act: Vec<Do>,
}

impl Page {
    pub fn new(dev: &Device, size: (u32, u32), scale: f32, path: &str) -> Result<Self> {
        let mut ui = Ui::new(dev, size, scale, DARK)?;
        ui.turn_to(Ink::page(DARK));
        Ok(Self {
            ui,
            win: State::default(),
            files: vec![path.to_string()],
            at: 0,
            is: Is::Coming,
            shown: None,
            before: None,
            comes: false,
            plays: true,
            ended: false,
            now: 0.0,
            jumps: 0,
            jumped: 0,
            loud: Loud::default(),
            rate: 1.0,
            again: false,
            subs: Vec::new(),
            words: None,
            said: None,
            scrub: None,
            peek: None,
            peeked: -1.0,
            louder: None,
            asked: (0, 0),
            menu: Popup::default(),
            note: None,
            moved: Some(Instant::now()),
            seen: 1.0,
            over: [Rect::default(); 4],
            press: None,
            click: None,
            act: Vec::new(),
        })
    }

    pub fn path(&self) -> &str {
        &self.files[self.at]
    }

    fn facts(&self) -> Option<&Facts> {
        match &self.is {
            Is::Open(f) => Some(f),
            _ => None,
        }
    }

    fn long(&self) -> f64 {
        self.facts().map_or(0.0, |f| f.long)
    }

    /// How large the film is, once that is known.
    pub fn film_size(&self) -> Option<(u32, u32)> {
        self.facts().map(|f| f.size)
    }

    /// Where the film is, of how much.
    pub fn place(&self) -> (f64, f64) {
        (self.now, self.long())
    }

    pub fn alone(&self) -> bool {
        self.files.len() < 2
    }

    /// A picture instead of a film, for the pictures of the tests.
    pub fn pretend(&mut self, (w, h): (u32, u32), bgra: &[u8]) -> Result<()> {
        self.shown = Some(Shown { picture: self.ui.board.upload_solid(w, h, bgra)?, size: (w, h), film: (w, h) });
        Ok(())
    }

    // What comes from the film.

    /// It goes on where it was left.
    pub fn begins(&mut self, left: Option<f64>) {
        self.now = left.unwrap_or(0.0);
        if let Some(at) = left.filter(|at| *at >= 1.0) {
            Note::say(&mut self.note, &format!("Resumed at {}", time_text(at)), true);
        }
    }

    pub fn opened(&mut self, facts: Facts) {
        self.is = Is::Open(facts);
        self.ui.go_on(true);
    }

    /// Its pictures are written here from now on.
    pub fn film(&mut self, reel: &Reel) {
        let (Some(film), Ok(picture)) = (self.film_size(), self.ui.board.reel(reel)) else { return };
        let new = Shown { picture, size: reel.size, film };
        // The first picture of a film comes over the last one of another.
        if std::mem::take(&mut self.comes) {
            self.before = self.shown.take();
            self.ui.put(id("play-comes"), 0, 0.0);
        }
        self.shown = Some(new);
    }

    /// Where it says it is. True when something of that is seen.
    pub fn time(&mut self, now: f64) -> bool {
        if self.jumps != self.jumped || self.scrub.is_some() || self.ended {
            return false;
        }
        let was = std::mem::replace(&mut self.now, now);
        self.seen > 0.0 && was.floor() != now.floor() || self.cue() != self.said.as_ref().map(|s| s.of)
    }

    pub fn jumped(&mut self, n: u32) {
        self.jumped = n;
    }

    pub fn ended(&mut self) {
        self.now = self.long();
        self.ended = true;
        self.plays = false;
        self.stir_up();
    }

    pub fn failed(&mut self) {
        self.is = Is::Failed;
        self.plays = false;
        self.scrub = None;
        (self.shown, self.before, self.said) = (None, None, None);
        self.stir_up();
    }

    /// The films of the folder.
    pub fn listed(&mut self, files: Vec<String>) {
        let here = files.iter().position(|f| f.eq_ignore_ascii_case(self.path()));
        match here {
            Some(at) => {
                (self.files, self.at) = (files, at);
                // It was let go to be thrown away, and is there still.
                if self.is == Is::Coming && self.shown.is_none() {
                    let from = self.now;
                    self.show(Some(from));
                }
            }
            None if self.is == Is::Coming && self.shown.is_none() => {
                if files.is_empty() {
                    return self.act.push(Do::Win(Win::Close));
                }
                self.at = self.at.min(files.len() - 1);
                self.files = files;
                self.show(None);
            }
            None => {}
        }
    }

    pub fn subtitled(&mut self, subs: Vec<Subs>, on: bool) {
        if on && !subs.is_empty() {
            self.words = Some(self.subs.len());
        }
        self.subs.extend(subs);
        self.ui.go_on(true);
    }

    /// What is read of those in the film: the same ones each time, with more in them.
    pub fn said_inside(&mut self, subs: Vec<Subs>) {
        let mut subs = subs.into_iter();
        for had in self.subs.iter_mut().filter(|s| s.inside) {
            let Some(new) = subs.next() else { break };
            had.cues = new.cues;
        }
        self.subs.extend(subs);
        self.said = None;
        self.ui.go_on(true);
    }

    pub fn peeks(&mut self, size: (u32, u32), bgra: &[u8]) {
        if let Ok(p) = self.ui.board.upload_solid(size.0, size.1, bgra) {
            self.peek = Some((p, size));
        }
    }

    // What the hand and the keys do.

    fn stir_up(&mut self) {
        self.moved = Some(Instant::now());
    }

    fn ask(&mut self, what: Ask) {
        self.act.push(Do::Ask(what));
    }

    /// The film at `at` in place of the one that is shown.
    fn show(&mut self, from: Option<f64>) {
        let path = self.path().to_string();
        self.is = Is::Coming;
        (self.ended, self.scrub, self.peek, self.said) = (false, None, None, None);
        (self.jumps, self.jumped, self.asked) = (0, 0, (0, 0));
        (self.comes, self.peeked) = (true, -1.0);
        self.now = from.unwrap_or(0.0);
        (self.subs, self.words) = (Vec::new(), None);
        self.plays = true;
        self.act.push(Do::Open(path, from));
    }

    /// Another film, wherever it lies.
    pub fn swap(&mut self, path: String) {
        self.keep();
        (self.files, self.at) = (vec![path], 0);
        self.show(None);
    }

    fn keep(&mut self) {
        if self.facts().is_some() {
            let at = if self.ended { self.long() } else { self.now };
            self.act.push(Do::Keep(self.path().to_string(), (at, self.long())));
        }
    }

    pub fn play(&mut self, on: bool) {
        if on == self.plays || self.is == Is::Failed {
            return;
        }
        self.plays = on;
        if on && std::mem::take(&mut self.ended) {
            self.jump(0.0, true);
        }
        self.ask(if on { Ask::Play } else { Ask::Pause });
        if !on {
            self.keep();
        }
        self.stir_up();
    }

    fn jump(&mut self, to: f64, exact: bool) {
        if self.facts().is_none() {
            return;
        }
        self.now = to.clamp(0.0, (self.long() - 0.05).max(0.0));
        self.ended = false;
        self.jumps += 1;
        self.ask(Ask::Seek(self.now, exact));
    }

    pub fn go_to(&mut self, to: f64) {
        self.jump(to, true);
        self.stir_up();
    }

    fn louder(&mut self, by: f32) {
        // From where it was heard last: the first step up is no shock.
        self.loud = Loud { volume: ((self.loud.volume + by) * 100.0).round().clamp(0.0, 100.0) / 100.0, muted: false };
        self.loud.muted = self.loud.volume == 0.0;
        self.louder = Some(Instant::now());
        self.tell_loud();
    }

    fn tell_loud(&mut self) {
        // Ears hear steps, not amounts.
        let v = f64::from(self.loud.volume);
        self.ask(Ask::Volume(v * v, self.loud.muted));
    }

    fn mute(&mut self) {
        self.loud.muted = !self.loud.muted;
        if !self.loud.muted && self.loud.volume == 0.0 {
            self.loud.volume = 0.5;
        }
        self.louder = Some(Instant::now());
        self.tell_loud();
    }

    fn set_rate(&mut self, rate: f64) {
        self.rate = rate;
        self.ask(Ask::Rate(rate));
        Note::say(&mut self.note, &rate_name(rate), true);
    }

    pub fn does(&mut self, k: Key) {
        self.stir_up();
        match k {
            Key::Toggle => self.play(!self.plays),
            Key::By(s) => self.jump(self.now + s, true),
            Key::Step(on) => {
                self.play(false);
                if !(on && self.ended) {
                    self.ended = false;
                    self.ask(Ask::Step(on));
                }
            }
            Key::Louder(by) => self.louder(by),
            Key::Mute => self.mute(),
            Key::Full => self.act.push(Do::Win(Win::Full)),
            Key::Escape => self.act.push(Do::Win(if self.win.full { Win::Full } else { Win::Close })),
            Key::Faster(on) => {
                let at = RATES.iter().position(|r| *r >= self.rate - 0.01).unwrap_or(2);
                let to = if on { (at + 1).min(RATES.len() - 1) } else { at.saturating_sub(1) };
                self.set_rate(RATES[to]);
            }
            Key::First => self.jump(0.0, true),
            Key::Last => self.jump(self.long(), true),
            Key::Go(by) => show::Page::go(self, by),
            Key::Words => {
                let to = if self.words.is_some() || self.subs.is_empty() { None } else { Some(0) };
                self.pick(Pick::Word(to));
            }
            Key::Copy => self.pick(Pick::Path),
            Key::Delete => self.pick(Pick::Delete),
            Key::Close => self.act.push(Do::Win(Win::Close)),
        }
    }

    pub fn pick(&mut self, what: Pick) {
        match what {
            Pick::Rates | Pick::Sounds | Pick::Words => {}
            Pick::Rate(n) => self.set_rate(RATES[usize::from(n)]),
            Pick::Sound(at) => {
                if let Is::Open(f) = &mut self.is {
                    f.sounds.iter_mut().for_each(|s| s.on = s.at == at);
                }
                self.ask(Ask::Sound(at));
            }
            Pick::Word(n) => {
                self.words = n.map(usize::from);
                let words = match self.words.and_then(|n| self.subs.get(n)) {
                    Some(s) => s.name.clone(),
                    None if self.subs.is_empty() => "No subtitles for this film".into(),
                    None => "No subtitles".into(),
                };
                Note::say(&mut self.note, &words, self.words.is_some());
            }
            Pick::Again => {
                self.again = !self.again;
                self.ask(Ask::Loop(self.again));
                Note::say(&mut self.note, if self.again { "Plays again and again" } else { "Plays once" }, true);
            }
            Pick::Full => self.act.push(Do::Win(Win::Full)),
            Pick::Delete => {
                // The file is let go first. Whether it is gone the list of the folder tells.
                self.is = Is::Coming;
                self.plays = false;
                (self.shown, self.before, self.said, self.scrub) = (None, None, None, None);
                self.act.push(Do::With(what, self.path().to_string()));
            }
            Pick::Path => {
                Note::say(&mut self.note, "Path copied", true);
                self.act.push(Do::With(what, self.path().to_string()));
            }
            Pick::With => {
                self.play(false);
                self.act.push(Do::With(what, self.path().to_string()));
            }
            Pick::Show | Pick::About => self.act.push(Do::With(what, self.path().to_string())),
        }
        self.ui.go_on(true);
    }

    fn entries(&self) -> List<'static, Pick> {
        let open = self.facts().is_some();
        let full = if self.win.full { act(Icon::Exit, "Exit", Pick::Full) } else { act(Icon::Full, "Full", Pick::Full) };
        let mut film = vec![act(Icon::Recent, "Speed", Pick::Rates).more().on(open)];
        if self.facts().is_some_and(|f| f.sounds.len() > 1) {
            film.push(act(Icon::Music, "Sound track", Pick::Sounds).more());
        }
        if !self.subs.is_empty() {
            film.push(act(Icon::Letters, "Subtitles", Pick::Words).more());
        }
        List::new([act(Icon::Link, "Copy path", Pick::Path), act(Icon::Refresh, if self.again { "Once" } else { "Loop" }, Pick::Again).on(open), full])
            .and(film)
            .and([act(Icon::Reveal, "Show in folder", Pick::Show), act(Icon::Grid, "Open with\u{2026}", Pick::With)])
            .and([act(Icon::Gear, "Properties", Pick::About), act(Icon::Trash, "Delete", Pick::Delete).red(true).keys("Del")])
    }

    /// The rows behind those that have more.
    fn sides(&self) -> impl Fn(Pick) -> Option<List<'static, Pick>> + use<> {
        let (rate, words) = (self.rate, self.words);
        let sounds = self.facts().map(|f| f.sounds.clone()).unwrap_or_default();
        let subs: Vec<String> = self.subs.iter().map(|s| s.name.clone()).collect();
        move |of| match of {
            Pick::Rates => Some(List::default().and(RATES.iter().enumerate().map(|(n, r)| choice(rate_name(*r), (r - rate).abs() < 0.01, Pick::Rate(n as u8))))),
            Pick::Sounds => Some(List::default().and(sounds.iter().map(|s| choice(s.name.clone(), s.on, Pick::Sound(s.at))))),
            Pick::Words => {
                let all = subs.iter().take(12).enumerate().map(|(n, s)| choice(s.clone(), words == Some(n), Pick::Word(Some(n as u8))));
                Some(List::default().and([choice("Off", words.is_none(), Pick::Word(None))]).and(all))
            }
            _ => None,
        }
    }

    // What is seen.

    #[cfg(test)]
    pub fn pictured(&self) -> bool {
        self.shown.is_some()
    }

    #[cfg(test)]
    pub fn peeked_at(&self) -> bool {
        self.peek.is_some()
    }

    /// How large the film has to be written, when that changed.
    pub fn wants(&mut self) -> Option<(u32, u32)> {
        let (_, _, w, h) = fit(self.ui.board.size(), self.film_size()?);
        (std::mem::replace(&mut self.asked, (w, h)) != (w, h)).then_some((w, h))
    }

    /// Where the film is, in DIPs, on whole pixels.
    fn film_at(&self, film: (u32, u32)) -> Rect {
        let s = self.ui.board.scale;
        let (x, y, w, h) = fit(self.ui.board.size(), film);
        Rect::new(x as f32 / s, y as f32 / s, w as f32 / s, h as f32 / s)
    }

    fn pictures(&mut self) {
        let k = if self.before.is_some() { self.ui.spring(id("play-comes"), 0, 1.0, 0.24, 1.0).clamp(0.0, 1.0) } else { 1.0 };
        if k > 0.996 {
            self.before = None;
        }
        let draw = |s: &Shown, seen: f32| {
            let r = self.film_at(s.film);
            let px = |v: f32| (v * self.ui.board.scale).round() as u32;
            if seen >= 1.0 && s.size == (px(r.w), px(r.h)) {
                self.ui.paint.turned(r.center(), (r.w, r.h), 0.0, &s.picture, true);
            } else {
                self.ui.paint.image(r, &s.picture, seen);
            }
        };
        self.before.iter().for_each(|s| draw(s, 1.0));
        self.shown.iter().for_each(|s| draw(s, k));
    }

    /// Which subtitles, and what of them is said now.
    fn cue(&self) -> Option<(usize, usize)> {
        let n = self.words?;
        Some((n, self.subs.get(n)?.at(self.now)?))
    }

    /// Makes the picture of what is said, before the frame is drawn.
    fn speak(&mut self) {
        let Some(of) = self.cue().filter(|_| self.shown.is_some()) else {
            self.said = None;
            return;
        };
        let room = self.ui.board.bounds();
        let size = (room.h * 0.042).clamp(17.0, 46.0).round();
        if self.said.as_ref().is_some_and(|s| s.of == of && s.size == size && s.room == room.w) {
            return;
        }
        let lines = wrapped(&self.ui, &self.subs[of.0].cues[of.1].words, size, room.w * 0.84);
        let (step, edge) = ((size * 1.28).round(), 10.0);
        let wide = lines.iter().map(|l| self.ui.paint.width(l, size, Weight::Bold)).fold(0.0, f32::max).ceil() + 2.0 * edge + 4.0;
        let high = step * lines.len() as f32 + 2.0 * edge;
        let ui = &self.ui;
        let picture = ui.board.flat(wide, high, || {
            let put = |dx: f32, dy: f32, ink| {
                for (i, l) in lines.iter().enumerate() {
                    ui.paint.text(Rect::new(edge + dx - 2.0, edge + dy + step * i as f32, wide - 2.0 * edge + 4.0, step), l, size, Weight::Bold, Side::Middle, ink);
                }
            };
            // Soft and wide first, then close around the letters.
            for (far, n, ink) in [(size * 0.13, 16, black(0.05)), (size * 0.085, 16, black(0.09)), (size * 0.05, 12, black(0.3))] {
                for i in 0..n {
                    let (sin, cos) = (std::f32::consts::TAU * i as f32 / n as f32).sin_cos();
                    put(cos * far, sin * far + size * 0.015, ink);
                }
            }
            put(0.0, 0.0, WHITE);
        });
        self.said = picture.ok().map(|picture| Said { of, size, room: room.w, picture, wide, high });
    }

    fn words_said(&self, b: Rect) {
        let Some(s) = &self.said else { return };
        let film = self.shown.as_ref().map_or(b, |f| self.film_at(f.film));
        let low = film.bottom().min(b.bottom()) - b.h * 0.045;
        // They make room for the controls.
        let y = low + (low.min(b.bottom() - 18.0 - 50.0 - 8.0) - low) * self.seen + 10.0;
        let snap = |v: f32| (v * self.ui.board.scale).round() / self.ui.board.scale;
        self.ui.paint.image(Rect::new(snap(b.center().x - s.wide / 2.0), snap(y - s.high), s.wide, s.high), &s.picture, 1.0);
    }

    fn free(&self) -> bool {
        !self.menu.is_open() && !self.over_glass()
    }

    pub fn over_glass(&self) -> bool {
        self.ui.pointer.at.is_some_and(|p| self.over.iter().any(|r| inside(*r, p)))
    }

    /// The hand on the film itself: a click plays or stops it, two fill the screen.
    fn hands(&mut self) {
        let p = self.ui.pointer;
        if p.pressed && self.free() && self.is != Is::Failed {
            self.press = p.at;
        }
        if p.released
            && let (Some(from), Some(to)) = (self.press.take(), p.at)
            && (from.x - to.x).hypot(from.y - to.y) < 6.0
        {
            self.play(!self.plays);
            if self.click.take().is_some_and(|t| t.elapsed() < TWICE) {
                self.act.push(Do::Win(Win::Full));
            } else {
                self.click = Some(Instant::now());
            }
        }
        if let (true, Some(at)) = (p.menu, p.at) {
            self.menu.ask(&self.ui, at, self.entries(), 234.0);
        }
    }

    fn holds(&self) -> Holds {
        Holds {
            on: self.over_glass(),
            down: self.ui.pointer.down || self.win.gripped,
            menu: self.menu.is_open(),
            busy: !self.plays || self.scrub.is_some() || self.note.as_ref().is_some_and(Note::holds),
            ..Holds::default()
        }
    }

    fn controls(&mut self, b: Rect) {
        self.seen = glass::seen(&self.ui, id("play-glass"), show::Page::awake(self));
        glass::over(self, |p| &p.ui, self.seen, |p| p.glass(b));
    }

    fn glass(&mut self, b: Rect) {
        let mut place = if self.files.len() > 1 { format!("{} of {}", self.at + 1, self.files.len()) } else { String::new() };
        if let Some((w, h)) = self.film_size() {
            place += &format!("{}{w} \u{d7} {h}", if place.is_empty() { "" } else { "  \u{b7}  " });
        }
        let head = glass::head(&self.ui, name(self.path()), &place);
        let (win, clicked) = glass::window(&self.ui, &self.win);
        self.act.extend(clicked.map(Do::Win));
        self.over = [head, win, Rect::default(), Rect::default()];
        if self.is == Is::Failed {
            return self.sorry(b);
        }
        let ui = &self.ui;
        let long = self.long();
        // As wide as the longest there is, so that nothing moves as it runs.
        let time = ui.paint.width(&format!("-{}", time_text(long).replace(|c: char| c.is_ascii_digit(), "0")), 13.0, Weight::Medium).ceil() + 2.0;
        let line = id("play-volume");
        let near = |r: Rect| ui.pointer.at.is_some_and(|p| inside(r, p)) && !self.menu.is_open();
        let was = layout::bar((b.w, b.h), time, ui.spring_now(id("play-loud"), 0));
        let heard = Rect::new(was.left.right() - 48.0, was.left.y, 44.0, was.left.h);
        // Only its button opens it; once it is out, its line keeps it.
        let out = near(heard) || was.volume.w > 0.0 && near(was.volume.grown(11.0)) || ui.holds(line) || self.louder.is_some_and(|t| t.elapsed() < LOUD);
        let out = ui.spring_from(id("play-loud"), 0, 0.0, if out && self.scrub.is_none() { 1.0 } else { 0.0 }, if out { 0.3 } else { 0.36 }, if out { 0.86 } else { 1.0 }).clamp(0.0, 1.06);
        let at = layout::bar((b.w, b.h), time, out);
        self.over[2] = at.glass;
        let _ = ui.board.pane(&Pane::new(at.glass, 25.0, ui.tone()));
        let play = if self.plays { (Icon::Pause, "Pause") } else { (Icon::Play, "Play") };
        let sound = (Icon::loud(if self.loud.muted { 0.0 } else { self.loud.volume }), if self.loud.muted { "Sound on" } else { "Mute" });
        let full = if self.win.full { (Icon::Exit, "Leave full screen") } else { (Icon::Full, "Full screen") };
        let left = [play, (Icon::Back10, "Back 10 seconds"), (Icon::On10, "Forward 10 seconds"), sound];
        let short = [play, sound];
        let (_, first) = row(ui, "play-left", at.left, if at.skips { &left } else { &short });
        let (_, second) = row(ui, "play-right", at.right, &[full, (Icon::Dots, "More")]);
        let loud = self.volume(at.volume, line, out.min(1.0));
        self.line(b, &at, long);
        if let Some(v) = loud {
            self.loud = Loud { volume: v, muted: v == 0.0 };
            self.tell_loud();
        }
        for icon in first.into_iter().chain(second) {
            match icon {
                Icon::Play | Icon::Pause => self.play(!self.plays),
                Icon::Back10 => self.jump(self.now - 10.0, true),
                Icon::On10 => self.jump(self.now + 10.0, true),
                Icon::Sound | Icon::Soft | Icon::Mute => self.mute(),
                Icon::Dots => {
                    let from = Rect::around(point(at.right.right() - 26.0, at.right.center().y), 36.0, 36.0);
                    self.menu.open(&self.ui, from, self.entries(), 234.0);
                }
                _ => self.act.push(Do::Win(Win::Full)),
            }
            self.ui.go_on(true);
        }
    }

    fn volume(&self, r: Rect, line: ui::Id, out: f32) -> Option<f32> {
        let seen = ((out - 0.35) / 0.65).clamp(0.0, 1.0);
        if seen <= 0.0 {
            return None;
        }
        let ui = &self.ui;
        let v = if self.loud.muted { 0.0 } else { self.loud.volume };
        let mut held = None;
        // It is uncovered as the glass makes room for it.
        ui.paint.rounded(Rect { x: r.x - 14.0, w: r.w + 28.0, ..r }, 0.0, seen, || {
            let moved = track(ui, line, r, v);
            held = moved.held.or(moved.dropped);
        });
        held
    }

    /// The times, and the line between them.
    fn line(&mut self, b: Rect, at: &Bar, long: f64) {
        let share = |t: f64| if long > 0.0 { (t / long).clamp(0.0, 1.0) as f32 } else { 0.0 };
        let slid = if long > 0.0 && self.facts().is_some() { track(&self.ui, id("play-line"), at.line, share(self.now)) } else { Default::default() };
        if let Some(x) = slid.held.or(slid.dropped) {
            let to = f64::from(x) * long;
            if self.scrub.is_none() {
                self.scrub = Some(-1.0);
                if self.plays {
                    self.ask(Ask::Pause);
                }
            }
            if slid.dropped.is_some() {
                self.jump(to, true);
                self.scrub = None;
                if self.plays {
                    self.ask(Ask::Play);
                }
            } else if self.scrub.is_some_and(|s| (s - to).abs() > 0.02) {
                self.jump(to, false);
                self.now = to;
                self.scrub = Some(to);
            }
        } else if self.scrub.take().is_some() {
            // The hand was taken away without letting go of it.
            self.jump(self.now, true);
            if self.plays {
                self.ask(Ask::Play);
            }
        }
        let ui = &self.ui;
        ui.paint.text(at.time, &time_text(self.now), 13.0, Weight::Medium, Side::Right, ui.ink.text);
        let left = if long > 0.0 { format!("-{}", time_text((long - self.now).max(0.0).ceil())) } else { String::new() };
        ui.paint.text(at.rest, &left, 13.0, Weight::Medium, Side::Left, ui.ink.second);
        self.peep(b, at, slid.over.map(|x| (x, f64::from(x) * long)));
    }

    /// The time under the pointer, and once it is there the picture of it.
    fn peep(&mut self, b: Rect, at: &Bar, over: Option<(f32, f64)>) {
        let key = id("play-peep");
        if let Some((_, t)) = over {
            // A new one for each place on the line, not for each move.
            if (t - self.peeked).abs() > self.long() / f64::from(at.line.w.max(1.0)) {
                self.peeked = t;
                self.act.push(Do::Peek(t));
            }
            self.ui.put(key, 1, t as f32);
            self.ui.put(key, 2, at.line.x + at.line.w * over.map_or(0.0, |o| o.0));
        }
        let ui = &self.ui;
        let seen = ui.spring_from(key, 0, 0.0, if over.is_some() { 1.0 } else { 0.0 }, if over.is_some() { 0.18 } else { 0.26 }, 1.0).clamp(0.0, 1.0);
        let (t, x) = (ui.kept(key, 1), ui.kept(key, 2));
        if seen < 0.01 {
            self.peek = None;
            return;
        }
        let words = time_text(f64::from(t));
        let small = (ui.paint.width(&words, 13.0, Weight::Bold) + 26.0, 29.0);
        // It grows into a picture once there is one.
        let big = self.peek.as_ref().map(|(_, (w, h))| {
            let k = (184.0 / *w as f32).min(138.0 / *h as f32);
            ((*w as f32 * k).round(), (*h as f32 * k).round())
        });
        let grown = ui.spring_from(key, 3, 0.0, if big.is_some() { 1.0 } else { 0.0 }, 0.3, 0.9).clamp(0.0, 1.0);
        let (pw, ph) = big.unwrap_or(small);
        let (w, h) = (small.0 + ((pw + 8.0).max(small.0) - small.0) * grown, small.1 + (ph + 4.0) * grown);
        let x = x.clamp(at.glass.x + w / 2.0, at.glass.right() - w / 2.0).clamp(b.x + w / 2.0, b.right() - w / 2.0);
        let r = Rect::new(x - w / 2.0, at.glass.y - 8.0 - h + 5.0 * (1.0 - seen), w, h);
        let round = 14.5;
        let _ = ui.board.pane(&Pane { look: Recipe::hint(ui.tone()), opacity: seen, ..Pane::new(r, round, ui.tone()) });
        if let Some((p, _)) = &self.peek {
            let from = Rect::new(r.x + 4.0, r.y + 4.0, r.w - 8.0, (r.h - 4.0 - 29.0 + 4.0).max(0.0));
            if from.h > 2.0 {
                let whole = Rect::around(from.center(), pw, ph);
                ui.paint.rounded(from, 10.5, seen * grown, || ui.paint.image(whole, p, 1.0));
                ui.paint.ring(from, 10.5, 1.0, faded(white(0.12), seen * grown));
            }
        }
        ui.paint.text(Rect::new(r.x, r.bottom() - 28.5, r.w, 27.0), &words, 13.0, Weight::Bold, Side::Middle, faded(ui.ink.text, seen));
    }

    /// There is no codec for it, or it is no film.
    fn sorry(&mut self, b: Rect) {
        let r = Rect::around(point(b.center().x, b.center().y), 340.0_f32.min(b.w - 40.0), 172.0);
        self.over[3] = r;
        let ui = &self.ui;
        let _ = ui.board.pane(&Pane::new(r, 30.0, ui.tone()));
        ui.paint.icon(point(r.center().x, r.y + 40.0), Icon::Video, 30.0, ui.ink.second, 0.0);
        ui.paint.text(Rect::new(r.x + 16.0, r.y + 64.0, r.w - 32.0, 26.0), "Windows has no codec for this video.", 15.0, Weight::Bold, Side::Middle, ui.ink.text);
        if button(ui, id("play-with"), Rect::around(point(r.center().x, r.bottom() - 40.0), 150.0, 38.0), "Open with\u{2026}", true) {
            self.act.push(Do::With(Pick::With, self.path().to_string()));
        }
    }
}

fn rate_name(r: f64) -> String {
    if r == 1.0 { "Normal".into() } else { format!("{r}\u{d7}") }
}

/// The lines of what is said, none wider than the room for them.
fn wrapped(ui: &Ui, words: &str, size: f32, most: f32) -> Vec<String> {
    let mut out = Vec::new();
    for line in words.lines() {
        let mut now = String::new();
        for word in line.split_whitespace() {
            let next = if now.is_empty() { word.to_string() } else { format!("{now} {word}") };
            if !now.is_empty() && ui.paint.width(&next, size, Weight::Bold) > most {
                out.push(std::mem::replace(&mut now, word.to_string()));
            } else {
                now = next;
            }
        }
        out.push(now);
    }
    out.truncate(6);
    out
}

impl show::Page for Page {
    type Act = Do;

    fn ui(&self) -> &Ui {
        &self.ui
    }

    fn ui_mut(&mut self) -> &mut Ui {
        &mut self.ui
    }

    fn win(&mut self) -> &mut State {
        &mut self.win
    }

    fn ink(&self, _dark: bool) -> Ink {
        Ink::page(DARK)
    }

    fn title(&self) -> String {
        name(self.path()).to_string()
    }

    fn due(&self) -> Option<Duration> {
        let loud = self.louder.map(|t| LOUD.saturating_sub(t.elapsed())).filter(|d| !d.is_zero());
        [self.note.as_ref().and_then(Note::due), loud].into_iter().flatten().min()
    }

    fn goes_in(&self) -> Option<Duration> {
        rest::goes_in(self.moved.map(|t| t.elapsed()), self.holds())
    }

    fn dim(&self) -> bool {
        self.seen < 1.0
    }

    fn handle(&self, p: Point) -> bool {
        !self.win.full && !self.menu.is_open() && p.y < 64.0 && p.x < glass::buttons(self.ui.board.bounds().w).x - 16.0
    }

    fn stir(&mut self) {
        self.stir_up();
    }

    fn gone(&mut self) {
        self.moved = None;
    }

    fn left(&mut self) {
        self.menu.close();
    }

    /// The time under the pointer follows it.
    fn crosses(&self, to: Option<Point>) -> bool {
        let line = |p: Point| p.y >= self.over[2].y && inside(self.over[2], p);
        self.seen > 0.0 && to.is_some_and(line)
    }

    fn wheel(&mut self, by: f32, sideways: bool) {
        self.stir_up();
        if self.menu.wheel(by) || self.is == Is::Failed {
            return;
        }
        if sideways {
            self.jump(self.now - f64::from(by) * 5.0, true);
        } else {
            self.louder(by * 0.05);
        }
    }

    fn key(&mut self, k: VIRTUAL_KEY, ctrl: bool, shift: bool) {
        if matches!(k, VK_UP | VK_DOWN | VK_LEFT | VK_RIGHT | VK_RETURN | VK_ESCAPE) && self.menu.is_open() {
            let sides = self.sides();
            if self.menu.key(&self.ui, k, &sides) {
                return;
            }
        }
        if let Some(k) = key(k, ctrl, shift) {
            self.menu.close();
            self.does(k);
        }
    }

    fn go(&mut self, by: isize) {
        self.stir_up();
        let to = self.at as isize + by;
        if to < 0 || to as usize >= self.files.len() {
            return;
        }
        self.keep();
        self.at = to as usize;
        self.show(None);
    }

    fn frame(&mut self, dt: f32) -> Result<(bool, Vec<Do>)> {
        self.ui.advance(dt);
        if self.menu.is_open() {
            self.menu.set(self.entries());
        }
        let sides = self.sides();
        self.menu.step(&mut self.ui, &sides);
        self.speak();
        self.ui.begin();
        let b = self.ui.board.bounds();
        self.ui.paint.plate(b, 0.0, if self.is == Is::Failed && !self.win.full { self.ui.ink.page } else { black(1.0) });
        // A press where nothing is seen yet, as of a finger, only brings it back: no unseen button is pressed.
        if self.seen < 0.5 && self.over_glass() {
            self.ui.pointer.pressed = false;
        }
        self.hands();
        self.pictures();
        self.words_said(b);
        self.ui.covered.set(self.menu.is_open().then_some(b));
        self.controls(b);
        self.ui.covered.set(None);
        // Above, where it covers nothing that is said.
        self.note.take_if(|n| !n.draw(&self.ui, 88.0));
        if let Some(p) = self.menu.draw(&self.ui, &sides) {
            self.menu.close();
            self.pick(p);
        }
        self.ui.show_hint();
        if let Some((w, h)) = self.wants() {
            self.ask(Ask::Size(w, h));
        }
        Ok((self.ui.end()?, std::mem::take(&mut self.act)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::player::engine::Track;

    fn page() -> Page {
        let mut p = Page::new(&Device::new().unwrap(), (1000, 600), 1.0, r"C:\nowhere\b.mp4").unwrap();
        p.opened(Facts { size: (1920, 1080), long: 100.0, sounds: vec![Track { at: 1, name: "One".into(), on: true }], heard: true });
        p.pretend((64, 36), &[90; 64 * 36 * 4]).unwrap();
        p.time(20.0);
        p.moved = Some(late());
        frames(&mut p, 60);
        p
    }

    /// The controls go by the real clock: on a slow PC they would hide in the middle, even of one frame.
    fn late() -> Instant {
        Instant::now() + Duration::from_secs(60)
    }

    /// What so many frames ask for.
    fn frames(p: &mut Page, n: usize) -> Vec<Do> {
        let mut one = |_| {
            if show::Page::awake(p) {
                p.moved = Some(late());
            }
            show::Page::frame(p, 0.01).unwrap().1
        };
        (0..n).flat_map(&mut one).filter(|a| !matches!(a, Do::Peek(_) | Do::Keep(..))).collect()
    }

    fn hand(p: &mut Page, at: Point, down: bool) -> Vec<Do> {
        p.ui.pointer.at = Some(at);
        p.ui.pointer.down = down;
        if down { p.ui.pointer.pressed = true } else { p.ui.pointer.released = true }
        frames(p, 1)
    }

    fn click(p: &mut Page, at: Point) -> Vec<Do> {
        let mut all = hand(p, at, true);
        all.extend(hand(p, at, false));
        all
    }

    #[test]
    fn a_click_on_the_film_stops_it_and_two_fill_the_screen() {
        let mut p = page();
        let at = point(500.0, 250.0);
        assert!(matches!(click(&mut p, at)[..], [Do::Ask(Ask::Pause)]));
        assert!(!p.plays);
        // In time however long a frame takes: drawn by the processor, one can take longer than the two may lie apart.
        p.click = Some(Instant::now() + Duration::from_secs(60));
        assert!(matches!(click(&mut p, at)[..], [Do::Ask(Ask::Play), Do::Win(Win::Full)]), "and it plays on");
        // Dragged somewhere it is no click.
        hand(&mut p, at, true);
        assert!(hand(&mut p, point(560.0, 250.0), false).is_empty());
        // Nor is one on the glass one on the film.
        assert!(click(&mut p, point(500.0, 5.0 + 600.0 - 18.0 - 48.0)).iter().all(|a| !matches!(a, Do::Ask(Ask::Play | Ask::Pause)) || p.scrub.is_none()));
        assert!(p.plays);
    }

    #[test]
    fn volume_opens_to_the_right_without_moving_mute() {
        let mut p = page();
        let b = layout::bar((1000.0, 600.0), 50.0, 0.0);
        let speaker = point(b.left.right() - 26.0, b.left.center().y);
        p.ui.pointer.at = Some(speaker);
        frames(&mut p, 60);
        let open = layout::bar((1000.0, 600.0), 50.0, p.ui.spring_now(id("play-loud"), 0));
        assert!(open.volume.x > speaker.x && open.volume.w > 85.0);
        click(&mut p, speaker);
        assert!(p.loud.muted);
        click(&mut p, open.volume.center());
        assert!(!p.loud.muted && (p.loud.volume - 0.5).abs() < 0.02);
    }

    #[test]
    fn the_line_runs_ahead_while_it_is_held_and_is_exact_when_let_go() {
        let mut p = page();
        let line = layout::bar((1000.0, 600.0), 50.0, 0.0).line;
        let at = |x: f32| point(line.x + line.w * x, line.center().y);
        let asks = hand(&mut p, at(0.5), true);
        assert!(matches!(asks[..], [Do::Ask(Ask::Pause), Do::Ask(Ask::Seek(_, false))]));
        assert!(p.plays, "it is only held");
        let now = p.place().0;
        assert!((now - 50.0).abs() < 3.0, "{now}");
        p.time(3.0);
        assert_eq!(p.place().0, now, "the film says where it was, not where it is sent");
        p.ui.pointer.at = Some(at(0.8));
        assert!(matches!(frames(&mut p, 1)[..], [Do::Ask(Ask::Seek(_, false))]));
        assert!(frames(&mut p, 5).is_empty(), "nothing is asked for twice");
        let asks = hand(&mut p, at(0.8), false);
        assert!(matches!(asks[..], [Do::Ask(Ask::Seek(_, true)), Do::Ask(Ask::Play)]));
        let now = p.place().0;
        p.time(3.0);
        assert_eq!(p.place().0, now, "not before it is there");
        p.jumped(3);
        p.time(80.5);
        assert_eq!(p.place().0, 80.5);
    }

    #[test]
    fn nothing_is_drawn_for_a_film_that_only_plays() {
        let mut p = page();
        p.gone_now();
        assert!((0..200).any(|_| !show::Page::frame(&mut p, 0.01).unwrap().0), "it comes to rest");
        assert!(!show::Page::frame(&mut p, 0.01).unwrap().0);
        assert!(!p.time(21.0), "nobody sees the time");
        show::Page::stir(&mut p);
        frames(&mut p, 80);
        assert!(!p.time(21.4) && p.time(22.0), "the time is seen once a second");
    }

    #[test]
    fn the_controls_stay_while_it_does_not_play() {
        let mut p = page();
        p.gone_now();
        assert!(!show::Page::awake(&p));
        p.play(false);
        p.gone_now();
        assert!(show::Page::awake(&p));
        p.play(true);
        p.gone_now();
        assert!(!show::Page::awake(&p));
        p.ended();
        assert!(show::Page::awake(&p));
        // From its end it begins anew.
        p.play(true);
        assert!(matches!(frames(&mut p, 1)[..], [Do::Ask(Ask::Pause), Do::Ask(Ask::Play), Do::Ask(Ask::Seek(0.0, true)), Do::Ask(Ask::Play)]));
        p.failed();
        assert!(show::Page::awake(&p));
    }

    #[test]
    fn keys_reach_the_film() {
        let mut p = page();
        p.does(Key::By(-5.0));
        p.does(Key::By(-50.0));
        p.does(Key::Last);
        let asks = frames(&mut p, 1);
        assert!(matches!(asks[..], [Do::Ask(Ask::Seek(15.0, true)), Do::Ask(Ask::Seek(0.0, true)), Do::Ask(Ask::Seek(_, true))]));
        for _ in 0..30 {
            p.does(Key::Louder(-0.05));
        }
        assert_eq!(p.loud, Loud { volume: 0.0, muted: true });
        p.does(Key::Mute);
        assert_eq!(p.loud, Loud { volume: 0.5, muted: false });
        p.does(Key::Faster(true));
        assert_eq!(p.rate, 1.25);
        for _ in 0..9 {
            p.does(Key::Faster(false));
        }
        assert_eq!(p.rate, 0.5);
        frames(&mut p, 1);
        p.does(Key::Step(true));
        assert!(matches!(frames(&mut p, 1)[..], [Do::Ask(Ask::Pause), Do::Ask(Ask::Step(true))]));
    }

    #[test]
    fn the_next_film_of_the_folder_takes_its_place() {
        let of = |n: &str| format!(r"C:\nowhere\{n}.mp4");
        let mut p = page();
        p.listed(vec![of("a"), of("B"), of("c")]);
        p.does(Key::Go(1));
        assert!(matches!(&frames(&mut p, 1)[..], [Do::Open(f, None)] if *f == of("c")));
        p.does(Key::Go(1));
        assert!(frames(&mut p, 1).is_empty(), "the last one");
        // Thrown away: the one that took its place, and at the end the window goes.
        p.opened(Facts { size: (64, 36), long: 10.0, ..Facts::default() });
        p.pick(Pick::Delete);
        assert!(matches!(&frames(&mut p, 1)[..], [Do::With(Pick::Delete, f)] if *f == of("c")));
        p.listed(vec![of("a"), of("B")]);
        assert!(matches!(&frames(&mut p, 1)[..], [Do::Open(f, None)] if *f == of("B")));
        p.pick(Pick::Delete);
        frames(&mut p, 1);
        p.listed(vec![]);
        assert!(matches!(frames(&mut p, 1)[..], [Do::Win(Win::Close)]));
    }

    #[test]
    fn long_words_take_more_lines() {
        let p = page();
        let all = wrapped(&p.ui, "one two three four five six seven eight nine ten\nand more", 20.0, 200.0);
        assert!(all.len() > 3 && all.iter().all(|l| p.ui.paint.width(l, 20.0, Weight::Bold) <= 200.0), "{all:?}");
        assert_eq!(all.last().unwrap(), "and more");
    }

    impl Page {
        fn gone_now(&mut self) {
            self.ui.pointer.at = None;
            self.moved = None;
        }
    }
}

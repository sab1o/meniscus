//! What the window of pictures shows: the picture as large as the window, those beside it in the
//! folder, and glass over them that goes away while nobody needs it.

use super::layout;
use super::marks::{Burn, COLOURS, Map, Marks, Tool};
use super::photo::Photo;
use super::text::Live;
use crate::show::glass::{self, Note};
use crate::show::rest::{self, Holds};
use crate::show::{self, Page as _, State, Win, inside, name};
use render::Device;
use render::glass::board::Pane;
use render::glass::recipe::Recipe;
use std::collections::{HashMap, HashSet};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::time::{Duration, Instant};
use ui::alert::{Alert, Tone};
use ui::controls::{bar_of, button, orb};
use ui::ink::{Ink, faded, white};
use ui::list::{List, act};
use ui::popup::Popup;
use ui::{Icon, Point, Rect, Side, Ui, Weight, id, point};
use windows::Win32::Graphics::Direct2D::ID2D1Bitmap1;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows_core::Result;

/// Between two pictures while one goes and the other comes.
const GAP: f32 = 28.0;
const NEAREST: f32 = 32.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Pick {
    Edit,
    /// Answers: over the file, into a new one, nothing of it, or go on.
    Over,
    Beside,
    Drop,
    Stay,
    Copy,
    Words,
    Turn,
    Full,
    Fit,
    Real,
    Show,
    Path,
    With,
    Wall,
    About,
    Delete,
}

pub enum Do {
    Win(Win),
    /// Read this picture, no longer than so many pixels.
    Read(String, u32),
    /// The one on show may move: play it.
    Play(String),
    With(Pick, String),
    /// Read the words in it; put words on the clipboard.
    Words(String),
    Say(String),
    /// Write the picture with its marks into this file, or onto the clipboard.
    Burn(String, Burn, Option<String>),
}

struct Held {
    bitmap: ID2D1Bitmap1,
    /// Its longer side in pixels, as it is held and as it is on the disk.
    has: u32,
    whole: (u32, u32),
    clear: bool,
    plays: bool,
}

/// What the bar of writing shows: kept while it turns back into the other one.
#[derive(Clone, Copy)]
struct Pens {
    tool: Tool,
    colour: usize,
    can: (bool, bool),
}

pub struct Page {
    pub ui: Ui,
    win: State,
    /// The pictures of the folder in the order Files shows them, and the one on show.
    files: Vec<String>,
    at: usize,
    held: HashMap<String, Held>,
    asked: HashSet<(String, u32)>,
    bad: HashSet<String>,
    /// DIPs for each pixel of the file, and how far its middle is from that of the window: where it is,
    /// and where it goes.
    is: (f32, f32, f32),
    to: (f32, f32, f32),
    /// It is as large as fits, whatever the window does.
    fits: bool,
    /// Quarter turns to the right.
    turns: i32,
    /// How far the pictures are pushed to the side.
    push: f32,
    /// Where the hand took hold, and what was there: the push and the place.
    hand: Option<(Point, f32, (f32, f32), bool)>,
    pressed: Option<(Instant, Point)>,
    /// When the hand last did something; none once it left the window.
    moved: Option<Instant>,
    /// How much of what lies over the picture is there.
    seen: f32,
    /// Where the glass is.
    over: [Rect; 4],
    menu: Popup<Pick>,
    /// Said for a moment.
    note: Option<Note>,
    /// The words of the picture on show.
    live: Option<Live>,
    /// The line the pointer is on.
    hover: Option<usize>,
    /// The bubble of a selection and the button that shows the text, while they are there.
    bubble: Rect,
    words_button: Rect,
    /// The colours are out of their dot.
    palette: bool,
    /// How far a turn that is under way still is from its end, in quarters.
    turning: f32,
    /// It is written on.
    marks: Option<Marks>,
    pens: Pens,
    alert: Option<Alert<Pick>>,
    /// The window closes once it is saved.
    shuts: bool,
    /// How the marks that are being saved go on: they are done with then.
    saving: bool,
    /// The file just written, while it is read: the old picture and its marks stay until then.
    coming: Option<String>,
    /// It is opened to be written on.
    pub edits: bool,
    /// It starts being written on because it was opened for that.
    opened: bool,
    act: Vec<Do>,
}

/// How large it is shown so that all of it is seen: never larger than it is.
fn fit((w, h): (f32, f32), room: (f32, f32), one: f32) -> f32 {
    (room.0 / w.max(1.0)).min(room.1 / h.max(1.0)).min(one)
}

/// Keeps a picture from being dragged out of the window; one that is narrower stays in the middle.
fn within(off: f32, long: f32, room: f32) -> f32 {
    let free = ((long - room) / 2.0).max(0.0);
    off.clamp(-free, free)
}

/// A free name beside it, for one with marks.
fn copy_of(path: &str) -> String {
    let p = std::path::Path::new(path);
    let stem = p.file_stem().unwrap_or_default().to_string_lossy();
    let end = if matches!(crate::files::ending(path).as_str(), "jpg" | "jpeg") { "jpg" } else { "png" };
    std::iter::once(format!("{stem} (edited).{end}")).chain((2..999).map(|n| format!("{stem} (edited {n}).{end}"))).map(|n| p.with_file_name(n)).find(|p| !p.exists()).unwrap_or_default().to_string_lossy().into_owned()
}

impl Page {
    pub fn new(dev: &Device, size: (u32, u32), scale: f32, dark: bool, path: &str) -> Result<Self> {
        let mut ui = Ui::new(dev, size, scale, dark)?;
        ui.ink = Ink::page(dark);
        Ok(Self {
            ui,
            win: State::default(),
            files: vec![path.to_string()],
            at: 0,
            held: HashMap::new(),
            asked: HashSet::new(),
            bad: HashSet::new(),
            is: (0.0, 0.0, 0.0),
            to: (0.0, 0.0, 0.0),
            fits: true,
            turns: 0,
            push: 0.0,
            hand: None,
            pressed: None,
            moved: Some(Instant::now()),
            seen: 1.0,
            over: [Rect::default(); 4],
            menu: Popup::default(),
            note: None,
            live: None,
            hover: None,
            bubble: Rect::default(),
            words_button: Rect::default(),
            palette: false,
            turning: 0.0,
            marks: None,
            pens: Pens { tool: Tool::Pen, colour: 0, can: (false, false) },
            alert: None,
            shuts: false,
            saving: false,
            coming: None,
            edits: false,
            opened: false,
            act: Vec::new(),
        })
    }

    pub fn path(&self) -> &str {
        self.files.get(self.at).map_or("", String::as_str)
    }

    /// The pictures of its folder are known. The one on show stays, wherever it is among them.
    pub fn listed(&mut self, files: Vec<String>) {
        let now = self.path().to_string();
        if let Some(at) = files.iter().position(|f| f.eq_ignore_ascii_case(&now)) {
            (self.files, self.at) = (files, at);
            self.files[at] = now;
        } else if std::path::Path::new(&now).exists() {
            return;
        } else if files.is_empty() {
            self.act.push(Do::Win(Win::Close));
        } else {
            self.at = self.at.min(files.len() - 1);
            self.files = files;
            self.turns = 0;
            self.fits = true;
        }
    }

    pub fn loaded(&mut self, path: String, most: u32, got: Option<Photo>) {
        self.asked.remove(&(path.clone(), most));
        // The one just saved: whether it could be read or not, the writing on the old one is over.
        if let Some(file) = self.coming.clone().filter(|f| f.eq_ignore_ascii_case(&path)) {
            let pointed = self.path().to_string();
            self.arrived(&file);
            self.held.remove(&pointed);
        }
        let Some(p) = got else {
            self.bad.insert(path);
            return;
        };
        // A sharper one may have come first.
        let has = p.image.width.max(p.image.height);
        if self.held.get(&path).is_some_and(|h| h.has > has || h.plays) {
            return;
        }
        let edit = std::mem::take(&mut self.edits);
        self.opened = edit;
        if let Ok(bitmap) = self.ui.paint.picture(p.image.width, p.image.height, &p.image.bgra) {
            let first = !self.held.contains_key(&path);
            let mine = path == self.path();
            self.held.insert(path.clone(), Held { bitmap, has, whole: p.whole, clear: p.clear, plays: false });
            if first && mine {
                // It stays a while over one that has just come.
                self.stir();
                self.settle(true);
                if edit {
                    self.pick(Pick::Edit);
                }
                if path.to_lowercase().ends_with(".gif") {
                    self.act.push(Do::Play(path));
                }
            }
        }
    }

    /// The next picture of one that moves.
    pub fn frame_of(&mut self, path: &str, image: &shelldata::Image) {
        if path == self.path()
            && let Some(h) = self.held.get_mut(path)
            && let Ok(b) = self.ui.paint.picture(image.width, image.height, &image.bgra)
        {
            (h.bitmap, h.plays) = (b, true);
        }
    }

    /// How large the picture on show is, as it is turned.
    fn whole(&self) -> Option<(f32, f32)> {
        let (w, h) = self.held.get(self.path())?.whole;
        Some(if self.turns % 2 == 0 { (w as f32, h as f32) } else { (h as f32, w as f32) })
    }

    fn room(&self) -> (f32, f32) {
        let b = self.ui.board.bounds();
        (b.w, b.h)
    }

    /// One pixel of the picture for each of the screen.
    fn one(&self) -> f32 {
        1.0 / self.ui.board.scale
    }

    fn fitting(&self) -> f32 {
        self.whole().map_or(0.0, |w| fit(w, self.room(), self.one()))
    }

    /// Where the picture has to be. `now`: it is there at once.
    fn settle(&mut self, now: bool) {
        let Some((w, h)) = self.whole() else { return };
        if self.fits {
            self.to = (self.fitting(), 0.0, 0.0);
        }
        let (z, room) = (self.to.0, self.room());
        self.to = (z, within(self.to.1, w * z, room.0), within(self.to.2, h * z, room.1));
        if now {
            self.is = self.to;
        }
    }

    /// Larger or smaller around a point of the window.
    fn zoom(&mut self, by: f32, at: Option<Point>) {
        self.zoom_to(self.to.0 * by, at);
    }

    fn zoom_to(&mut self, z: f32, at: Option<Point>) {
        let (least, room) = (self.fitting(), self.room());
        if least <= 0.0 {
            return;
        }
        let new = z.clamp(least, (NEAREST * self.one()).max(least));
        self.fits = new <= least * 1.001;
        let p = at.map_or((0.0, 0.0), |p| (p.x - room.0 / 2.0, p.y - room.1 / 2.0));
        let k = new / self.to.0.max(1e-6);
        self.to = (new, p.0 - (p.0 - self.to.1) * k, p.1 - (p.1 - self.to.2) * k);
        self.settle(self.ui.still);
    }

    fn turn(&mut self, by: i32) {
        self.turns += by;
        self.settle(false);
    }

    fn pick(&mut self, p: Pick) {
        let path = self.path().to_string();
        match p {
            Pick::Edit => {
                // Of one that moves only one picture could be kept.
                if self.held.get(&path).is_some_and(|h| h.plays) {
                    return self.tell("A moving picture can\u{2019}t be edited");
                }
                if self.held.contains_key(&path) {
                    // Opened to be written on, as a screenshot is: its words can be taken at once.
                    let tool = if std::mem::take(&mut self.opened) { Tool::Text } else { Tool::Pen };
                    self.marks = Some(Marks::new(tool));
                    if tool == Tool::Text {
                        self.live = Some(Live::new(&path).at_once());
                    }
                    self.palette = false;
                }
            }
            Pick::Over => self.write(path),
            Pick::Beside => self.write(copy_of(&path)),
            Pick::Drop => {
                self.marks = None;
                if std::mem::take(&mut self.shuts) {
                    self.act.push(Do::Win(Win::Close));
                }
            }
            Pick::Stay => self.shuts = false,
            Pick::Turn => self.turn(1),
            Pick::Words => {
                let Some(words) = self.text().and_then(Live::copy) else { return };
                self.act.push(Do::Say(words));
                self.say("Copied");
                if let Some(l) = self.live_mut() {
                    l.done = true;
                }
            }
            Pick::Full => self.act.push(Do::Win(Win::Full)),
            Pick::Fit => self.zoom_to(0.0, None),
            Pick::Real => self.zoom_to(self.one(), None),
            Pick::Delete => {
                self.act.push(Do::With(p, path));
                self.files.remove(self.at);
                if self.files.is_empty() {
                    self.act.push(Do::Win(Win::Close));
                    self.files.push(String::new());
                    self.at = 0;
                    return;
                }
                // The next one comes from the right, or the last one from the left.
                let last = self.at == self.files.len();
                self.at -= usize::from(last);
                self.push = if self.ui.still { 0.0 } else { (self.room().0 + GAP) * if last { -1.0 } else { 1.0 } };
                self.turns = 0;
                self.fits = true;
                self.settle(true);
                self.say("Moved to the Recycle Bin");
            }
            _ => {
                match p {
                    Pick::Copy => self.say("Copied"),
                    Pick::Path => self.say("Path copied"),
                    Pick::Wall => self.say("Set as wallpaper"),
                    _ => {}
                }
                self.act.push(Do::With(p, path));
            }
        }
    }

    /// Says that something was done.
    fn say(&mut self, s: &str) {
        Note::say(&mut self.note, s, true);
    }

    /// Says why something was not.
    fn tell(&mut self, s: &str) {
        Note::say(&mut self.note, s, false);
    }

    /// The words of the picture on show, once they are looked for.
    fn text(&self) -> Option<&Live> {
        self.live.as_ref().filter(|l| l.path == self.path() && self.reads())
    }

    /// The hand takes words: it looks at the picture, or has the tool for it.
    fn reads(&self) -> bool {
        self.marks.as_ref().is_none_or(|m| m.tool == Tool::Text)
    }

    fn live_mut(&mut self) -> Option<&mut Live> {
        let reads = self.reads();
        let now = self.files.get(self.at)?;
        self.live.as_mut().filter(|l| l.path == *now && reads)
    }

    /// Lights all of the text, or no longer.
    fn show_text(&mut self) {
        if let Some(l) = self.live_mut().filter(|l| l.has_text()) {
            l.lit = !l.lit;
        }
    }

    /// Keeps the words to the picture that stands on screen, and has them read once it was looked at.
    fn look(&mut self) {
        let path = self.path();
        let stands = self.reads() && self.push == 0.0 && self.held.get(path).is_some_and(|h| !h.plays) && !path.to_lowercase().ends_with(".gif");
        // One that does not stand yet is not being looked at: its time starts anew.
        if self.live.as_ref().is_some_and(|l| l.path != path || !stands && l.due().is_some()) {
            self.live = None;
        }
        if stands {
            let live = self.live.get_or_insert_with(|| Live::new(&self.files[self.at]));
            if live.ask() {
                self.act.push(Do::Words(live.path.clone()));
            }
        }
    }

    /// The line of text at a point of the window.
    fn line_at(&self, at: Point) -> Option<(usize, Rect)> {
        let map = self.map(self.ui.board.bounds())?;
        self.text()?.line(map.back(at))
    }

    pub fn film_tool(&mut self, t: Tool) {
        self.tool(t);
    }

    fn tool(&mut self, t: Tool) {
        let Some(m) = &mut self.marks else { return };
        m.tool = t;
        self.palette = false;
    }

    pub fn words(&mut self, path: &str, read: crate::ocr::Read) {
        if let Some(l) = self.live.as_mut().filter(|l| l.path == path) {
            l.read = Some(read);
        }
    }

    /// Done with writing on it. What is not saved is asked about.
    fn leave(&mut self, shuts: bool) {
        if self.coming.is_some() {
            return;
        }
        let Some(m) = &self.marks else { return };
        self.shuts = shuts;
        if m.changed() || self.turns.rem_euclid(4) != 0 && m.can().0 {
            let from = self.ui.clicked.get();
            let picks = [("Keep editing", Tone::Cancel, Pick::Stay), ("Discard", Tone::Red, Pick::Drop)];
            self.alert = Some(Alert::new(&self.ui, from, "Discard your changes?", "What you drew on this picture is not saved.", picks));
        } else {
            self.pick(Pick::Drop);
        }
    }

    fn save(&mut self) {
        let path = self.path().to_string();
        let ending = crate::files::ending(&path);
        // A screenshot of ours is there to be written on; others are asked about.
        let shot = name(&path).starts_with("Screenshot ");
        let (png, jpg) = (ending == "png", matches!(ending.as_str(), "jpg" | "jpeg"));
        if shot && png {
            self.write(path);
        } else if png || jpg {
            let about = if jpg { "The original is gone then, with what the camera noted in it." } else { "The original is gone then." };
            let picks = [("Cancel", Tone::Cancel, Pick::Stay), ("Replace", Tone::Plain, Pick::Over), ("Save a copy", Tone::Main, Pick::Beside)];
            self.alert = Some(Alert::new(&self.ui, self.ui.clicked.get(), "Replace the original?", about, picks));
        } else {
            self.write(copy_of(&path));
        }
    }

    fn write(&mut self, to: String) {
        let path = self.path().to_string();
        if let Some(m) = &self.marks {
            self.act.push(Do::Burn(path, m.burn(self.turns), Some(to)));
            self.saving = true;
        }
    }

    fn copy_marked(&mut self) {
        let path = self.path().to_string();
        if let Some(m) = &self.marks {
            self.act.push(Do::Burn(path, m.burn(self.turns), None));
        }
    }

    /// `file`: where it was written to, empty for the clipboard, none where it could not be.
    pub fn saved(&mut self, file: Option<&str>) {
        let Some(file) = file else {
            self.saving = false;
            let picks = [("OK", Tone::Plain, Pick::Stay)];
            self.alert = Some(Alert::new(&self.ui, Rect::default(), "Could not save it", "The folder may be read-only, or another app has the file open.", picks));
            return;
        };
        if file.is_empty() {
            return self.say("Copied");
        }
        self.say("Saved");
        if std::mem::take(&mut self.shuts) {
            self.marks = None;
            self.act.push(Do::Win(Win::Close));
            return;
        }
        // Read anew: it is another picture now. Until it is here the old one stays, as it was written on.
        self.coming = Some(file.to_string());
        self.act.push(Do::Read(file.to_string(), self.most()));
    }

    /// The saved picture has been read: it takes the place of the old one and its marks at once.
    fn arrived(&mut self, file: &str) {
        self.coming = None;
        self.saving = false;
        self.marks = None;
        self.turns = 0;
        self.fits = true;
        if let Some(slot) = self.files.get_mut(self.at) {
            *slot = file.to_string();
        }
        self.held.remove(file);
        self.live = None;
        self.asked.retain(|a| a.0 != file);
    }

    /// Where the picture is, for what is written on it.
    fn map(&self, b: Rect) -> Option<Map> {
        let (w, h) = self.held.get(self.path())?.whole;
        Some(Map { mid: point(b.center().x + self.push + self.is.1, b.center().y + self.is.2), z: self.is.0, turns: self.turns, size: (w as f32, h as f32) })
    }

    fn holds(&self) -> Holds {
        Holds {
            on: self.over_glass(),
            down: self.ui.pointer.down || self.win.gripped,
            crop: self.marks.as_ref().is_some_and(|m| m.tool == Tool::Crop),
            palette: self.palette,
            menu: self.menu.is_open(),
            asks: self.alert.is_some(),
            words: self.text().is_some_and(|l| l.chosen() || l.selecting()),
            busy: self.saving || !self.held.contains_key(self.path()) || self.note.as_ref().is_some_and(Note::holds),
        }
    }

    fn over_glass(&self) -> bool {
        self.ui.pointer.at.is_some_and(|p| self.over.iter().chain([&self.bubble, &self.words_button]).any(|r| inside(*r, p)))
    }

    // ---- drawing

    /// What the hand does to the picture itself.
    fn hands(&mut self, b: Rect) {
        let p = self.ui.pointer;
        let Some(at) = p.at else { return };
        // Beside the open menu another right click asks for another one there.
        if p.menu && !self.menu.covers(at) && !self.over_glass() && self.marks.is_none() {
            self.menu.ask(&self.ui, at, self.entries(), 234.0);
            return;
        }
        if self.menu.is_open() {
            return;
        }
        if p.pressed && !self.over_glass() {
            let on = self.map(b).map(|m| m.back(at));
            if let (Some(on), true) = (on, self.line_at(at).is_some()) {
                if let Some(l) = self.live_mut() {
                    l.press(at, on, Instant::now());
                }
                self.pressed = None;
            }
        }
        if self.text().is_some_and(Live::selecting) {
            if let (Some(map), Some(l)) = (self.map(b), self.live_mut()) {
                l.drag(at, map.back(at));
                if !p.down {
                    l.release();
                }
            }
            return;
        }
        if p.pressed && !self.over_glass() {
            let twice = self.pressed.take().is_some_and(|(t, q)| t.elapsed().as_secs_f32() < 0.45 && (q.x - at.x).abs() < 6.0 && (q.y - at.y).abs() < 6.0);
            if twice {
                // In to its own size, or twice as large where that is no larger, and out again.
                if self.fits { self.zoom_to(self.one().max(self.to.0 * 2.0), Some(at)) } else { self.zoom_to(0.0, None) }
            } else {
                self.pressed = Some((Instant::now(), at));
                self.hand = Some((at, self.push, (self.to.1, self.to.2), self.fits));
            }
        }
        let Some((from, push, off, side)) = self.hand else { return };
        let (dx, dy) = (at.x - from.x, at.y - from.y);
        if p.down || p.released {
            if side {
                let end = (dx > 0.0 && self.at == 0) || (dx < 0.0 && self.at + 1 >= self.files.len());
                // While it is written on it stays the one on show.
                self.push = if self.marks.is_some() { 0.0 } else { push + if end { dx * 0.25 } else { dx } };
            } else if let Some((w, h)) = self.whole() {
                let z = self.to.0;
                self.to = (z, within(off.0 + dx, w * z, b.w), within(off.1 + dy, h * z, b.h));
                (self.is.1, self.is.2) = (self.to.1, self.to.2);
            }
        }
        if !p.down {
            self.hand = None;
            // A click beside the text lets go of it.
            if dx.abs() + dy.abs() < 4.0 && self.live_mut().is_some_and(Live::clear) {
                self.pressed = None;
            }
            if side && self.marks.is_none() && dx.abs() > (b.w * 0.14).min(140.0) {
                self.go(if dx < 0.0 { 1 } else { -1 });
            }
        }
    }

    fn move_on(&mut self, dt: f32) {
        let k = if self.ui.still { 1.0 } else { 1.0 - (-dt * 17.0).exp() };
        let near = |a: f32, b: f32, by: f32| (a - b).abs() < by;
        let long = self.whole().map_or(1.0, |w| w.0.max(w.1));
        // Sizes go by their ratio, so that near and far feel alike.
        if self.is.0 > 0.0 && self.to.0 > 0.0 {
            let (a, z) = (self.is, self.to);
            let to = a.0 * (z.0 / a.0).powf(k);
            self.is = (to, a.1 + (z.1 - a.1) * k, a.2 + (z.2 - a.2) * k);
            if near(to * long, z.0 * long, 0.2) && near(self.is.1, z.1, 0.1) && near(self.is.2, z.2, 0.1) {
                self.is = z;
            } else {
                self.ui.go_on(true);
            }
        } else {
            self.is = self.to;
        }
        if self.hand.is_none() && self.push != 0.0 {
            self.push *= if self.ui.still { 0.0 } else { (-dt * 13.0).exp() };
            if self.push.abs() < 0.3 {
                self.push = 0.0;
            }
            self.ui.go_on(true);
        }
    }

    fn pictures(&mut self, b: Rect) {
        let step = b.w + GAP;
        let turn = if self.ui.still { self.turns as f32 } else { self.ui.spring(id(("view-turn", self.path())), 0, self.turns as f32, 0.34, 0.86) };
        self.turning = (turn - self.turns as f32).abs();
        for side in [-1isize, 1, 0] {
            let x = self.push + step * side as f32;
            if x.abs() >= step - 0.5 && side != 0 {
                continue;
            }
            let Some(path) = self.at.checked_add_signed(side).and_then(|i| self.files.get(i)) else { continue };
            let mid = point(b.center().x + x, b.center().y);
            let Some(h) = self.held.get(path) else {
                if side == 0 {
                    if !self.bad.contains(path) {
                        continue;
                    }
                    self.ui.paint.icon(point(mid.x, mid.y - 28.0), Icon::Close, 32.0, self.ui.ink.third, 0.0);
                    self.ui.paint.text(Rect::around(mid, b.w - 40.0, 28.0), "This picture could not be opened", 18.0, Weight::Bold, Side::Middle, self.ui.ink.text);
                    self.ui.paint.text(Rect::around(point(mid.x, mid.y + 28.0), b.w - 40.0, 24.0), "The file may be damaged, missing, or in a format Meniscus can\u{2019}t read.", 14.0, Weight::Regular, Side::Middle, self.ui.ink.second);
                }
                continue;
            };
            let (w, t) = ((h.whole.0 as f32, h.whole.1 as f32), if side == 0 { turn } else { 0.0 });
            let (z, x, y) = if side == 0 { self.is } else { (fit(w, (b.w, b.h), self.one()), 0.0, 0.0) };
            let (at, size) = (point(mid.x + x, mid.y + y), (w.0 * z, w.1 * z));
            if h.clear && t.fract() == 0.0 {
                let (pw, ph) = if t as i32 % 2 == 0 { size } else { (size.1, size.0) };
                self.ui.paint.plate(Rect::around(at, pw, ph), 0.0, if self.ui.dark() { [0.2, 0.2, 0.21, 1.0] } else { [0.93, 0.93, 0.94, 1.0] });
            }
            self.ui.paint.turned(at, size, t * std::f32::consts::FRAC_PI_2, &h.bitmap, z * self.ui.board.scale >= 4.0);
        }
    }

    /// How large a picture is read for this window, in steps, so that one that grows does not read it at
    /// every size.
    fn most(&self) -> u32 {
        ((self.room().0.max(self.room().1) * self.ui.board.scale).ceil() as u32).div_ceil(640) * 640
    }

    /// The pictures that are needed next: this one, those beside it, and all of this one when it is
    /// looked at closely.
    fn want(&mut self) {
        let long = (self.room().0.max(self.room().1) * self.ui.board.scale).ceil() as u32;
        let most = self.most();
        let mut all = Vec::new();
        for side in [0isize, 1, -1] {
            let Some(path) = self.at.checked_add_signed(side).and_then(|i| self.files.get(i)).filter(|p| !p.is_empty() && !self.bad.contains(*p)) else { continue };
            let need = match self.held.get(path) {
                None => Some(most),
                Some(h) if h.plays => None,
                Some(h) => {
                    let whole = h.whole.0.max(h.whole.1).min(super::photo::MOST);
                    let shown = if side == 0 { self.to.0 * self.ui.board.scale * h.whole.0.max(h.whole.1) as f32 } else { 0.0 };
                    let close = side == 0 && !self.fits && h.has < whole && shown > h.has as f32 * 1.15;
                    let grown = h.has < whole && h.has < long.min(whole) && shown > h.has as f32 * 1.15;
                    if close { Some(super::photo::MOST) } else { grown.then_some(most) }
                }
            };
            all.extend(need.map(|n| (path.clone(), n)));
            // The one beside it waits until this one is there.
            if side == 0 && !self.held.contains_key(path) {
                break;
            }
        }
        for want in all {
            if self.asked.insert(want.clone()) {
                self.act.push(Do::Read(want.0, want.1));
            }
        }
        // What is further away goes, and large ones as soon as they are left.
        let (at, files) = (self.at, &self.files);
        let near: HashSet<&str> = (at.saturating_sub(1)..=at + 1).filter_map(|i| files.get(i)).map(String::as_str).collect();
        let now = files.get(at).map_or("", String::as_str);
        let still = self.push == 0.0;
        self.held.retain(|p, h| !still || p == now || (near.contains(p.as_str()) && h.has <= most));
    }

    /// What the picture looks like in this frame: another number where it is another picture, or elsewhere.
    fn seen_now(&self) -> u64 {
        let mut h = DefaultHasher::new();
        let b = self.ui.board.bounds();
        (self.path(), self.held.get(self.path()).map(|p| p.has), self.turns, self.win.full, self.marks.is_some()).hash(&mut h);
        [self.is.0, self.is.1, self.is.2, self.push, self.turning, b.w, b.h].map(f32::to_bits).hash(&mut h);
        h.finish()
    }

    /// What is drawn from now on stands on a pane at `r`, and goes by what of the picture is behind it: a strip of
    /// the page beside it does not count.
    fn stand(&mut self, who: &str, r: Rect) {
        let b = self.ui.board.bounds();
        let over = self.map(b).map(|m| {
            let (w, h) = if m.turns % 2 == 0 { m.size } else { (m.size.1, m.size.0) };
            let p = Rect::around(m.mid, w * m.z, h * m.z);
            let (x, y) = (r.x.max(p.x), r.y.max(p.y));
            Rect::new(x, y, r.right().min(p.right()) - x, r.bottom().min(p.bottom()) - y)
        });
        let most = over.filter(|o| o.w > 0.0 && o.h > 0.0 && o.w * o.h > r.w * r.h * 0.4);
        self.ui.stand(id(who), most.unwrap_or(r));
    }

    /// All that lies over the picture.
    fn controls(&mut self, b: Rect) {
        self.seen = glass::seen(&self.ui, id("view-glass"), show::Page::awake(self));
        glass::over(self, |p| &p.ui, self.seen, |p| {
            p.glass(b);
            p.stand("view-words", layout::text_button((b.w, b.h), layout::view_bar((b.w, b.h), 9)));
            p.words_glass(b);
        });
    }

    fn glass(&mut self, b: Rect) {
        // Name and place.
        let place = {
            let mut s = if self.files.len() > 1 { format!("{} of {}", self.at + 1, self.files.len()) } else { String::new() };
            if let Some(h) = self.held.get(self.path()) {
                let dot = if s.is_empty() { "" } else { "  \u{b7}  " };
                s += &format!("{dot}{} \u{d7} {}", h.whole.0, h.whole.1);
                if !self.fits {
                    s += &format!("  \u{b7}  {:.0} %", self.to.0 * self.ui.board.scale * 100.0);
                }
            }
            s
        };
        // Every pane goes by the part of the picture it lies on.
        self.stand("view-head", self.over[0]);
        let head = glass::head(&self.ui, name(self.path()), &place);
        self.stand("view-win", glass::buttons(b.w));
        let (win, clicked) = glass::window(&self.ui, &self.win);
        self.act.extend(clicked.map(Do::Win));
        let tools = [
            (Icon::Left, "Previous"),
            (Icon::Min, "Zoom out"),
            (Icon::Add, "Zoom in"),
            (Icon::Turn, "Rotate"),
            (Icon::Pen, "Edit"),
            if self.win.full { (Icon::Exit, "Leave full screen") } else { (Icon::Full, "Full screen") },
            (Icon::Trash, "Delete"),
            (Icon::Dots, "More"),
            (Icon::Right, "Next"),
        ];
        // 0: the bar of looking. 1: the bar of writing.
        let writing = self.marks.is_some();
        let t = self.ui.spring_from(id("view-edit"), 0, 0.0, if writing { 1.0 } else { 0.0 }, if writing { 0.36 } else { 0.28 }, if writing { 0.86 } else { 1.0 });
        let low = layout::view_bar((b.w, b.h), tools.len());
        self.stand("view-bar", low);
        // No names while it turns.
        if (t - f32::from(u8::from(writing))).abs() > 0.004 {
            self.ui.hush();
        }
        let icon = if writing || t > 0.002 {
            let (bar, back, icon) = self.tools(b, t, &tools);
            self.over = [head, win, bar, back];
            icon
        } else {
            self.over = [head, win, low, Rect::default()];
            bar_of(&self.ui, "view-tools", low, &tools)
        };
        if let Some(icon) = icon {
            match icon {
                Icon::Left => self.go(-1),
                Icon::Right => self.go(1),
                Icon::Min => self.zoom(1.0 / 1.35, None),
                Icon::Add => self.zoom(1.35, None),
                Icon::Turn => self.turn(1),
                Icon::Trash => self.pick(Pick::Delete),
                Icon::Pen => self.pick(Pick::Edit),
                Icon::Dots => {
                    let step = (low.w - 8.0) / tools.len() as f32;
                    let at = point(low.x + 4.0 + step * 7.5, low.center().y);
                    self.menu.open(&self.ui, Rect::around(at, 36.0, 36.0), self.entries(), 234.0);
                }
                _ => self.pick(Pick::Full),
            }
            self.ui.go_on(true);
        }
    }

    /// The bar at the bottom while it is one of writing, or on its way to or from that. `t`: how far.
    /// One glass flows from the one bar to the other: what is of looking goes, what is written with
    /// comes out of it, the pen of Edit runs to its place, and Back parts from it like a drop.
    fn tools(&mut self, b: Rect, t: f32, view: &[(Icon, &str)]) -> (Rect, Rect, Option<Icon>) {
        let writing = self.marks.is_some();
        if let Some(m) = &self.marks {
            self.pens = Pens { tool: m.tool, colour: m.colour(), can: m.can() };
        }
        let pens = self.pens;
        let ui = &self.ui;
        let all = [(Tool::Text, Icon::Letters, "Select text"), (Tool::Pen, Icon::Pen, "Pen"), (Tool::Marker, Icon::Marker, "Highlighter"), (Tool::Eraser, Icon::Eraser, "Eraser"), (Tool::Crop, Icon::Crop, "Crop")];
        let inks = writing && matches!(pens.tool, Tool::Pen | Tool::Marker);
        let shown = ui.spring_from(id("view-inks"), 0, 0.0, if inks { 1.0 } else { 0.0 }, 0.32, 0.88).clamp(0.0, 1.0);
        let e = layout::edit((b.w, b.h), shown);
        let look = layout::view_bar((b.w, b.h), view.len());
        let mix = |a: f32, z: f32| a + (z - a) * t;
        let between = |a: Rect, z: Rect| Rect::new(mix(a.x, z.x), mix(a.y, z.y), mix(a.w, z.w), mix(a.h, z.h));
        let r = between(look, e.bar);
        let cy = r.center().y;
        // A place in the bar of writing, and one in the bar of looking, on the glass as it is now.
        let at = |x: f32| r.x + (x - e.bar.x) / e.bar.w * r.w;
        let step = (look.w - 8.0) / view.len() as f32;
        let cell = |i: usize| Rect::new(look.x + 4.0 + step * i as f32, look.y, step, look.h);
        let seen_at = |i: usize| point(r.x + (cell(i).center().x - look.x) / look.w * r.w, cy);
        // What goes is all but gone before what comes is there: no icon lies on another.
        let (gone, come) = ((1.0 - t / 0.3).clamp(0.0, 1.0), ((t - 0.35) / 0.55).clamp(0.0, 1.0));
        let back = between(Rect::new(r.x, r.y, r.h, r.h), e.back);
        let k = t.clamp(0.0, 1.0);
        // Once it has parted from the bar, Back is a button like all the others.
        let parted = ((t - 0.6) / 0.4).clamp(0.0, 1.0);
        let drop = (parted == 0.0).then_some((back, back.h / 2.0));
        let _ = ui.board.pane(&Pane { other: drop, melt: 48.0 * k * (1.0 - k), ..Pane::new(r, r.h / 2.0, ui.tone()) });
        if parted > 0.0 {
            let _ = ui.board.pane(&Pane::new(back, back.h / 2.0, ui.tone()));
        }
        let mut picked = None;
        let mut looked = None;
        let pen = view.iter().position(|v| v.0 == Icon::Pen).unwrap_or(0);
        let mut touches: Vec<ui::Touch> = (0..view.len()).map(|i| if writing { Default::default() } else { ui.touch(id(("view-tools", i)), Rect { x: seen_at(i).x - step / 2.0, y: r.y, w: step, h: r.h }) }).collect();
        let drop = ui::controls::mark(ui, id("view-mark"), r, (r.w - 8.0) / view.len() as f32, &mut touches);
        for (i, ((icon, name), touch)) in view.iter().zip(&touches).enumerate() {
            ui.hint(touch, name, cell(i));
            if i != pen && gone > 0.0 {
                ui.paint.icon(seen_at(i), *icon, 19.0 * (0.7 + 0.3 * gone) + touch.flex() * 2.0, faded(ui.ink.text, gone), touch.t);
            }
            if touch.clicked {
                looked = Some(*icon);
            }
        }
        drop.draw(ui);
        // The one that is taken: the pen of Edit runs to where it stands among the tools.
        let on = all.iter().position(|t| t.0 == pens.tool).unwrap_or(0);
        let goal = e.tools[on].x - e.bar.x;
        let x = ui.spring_from(id("view-inks"), 2, goal, goal, 0.3, 0.82);
        let from = cell(pen).center();
        // It gets there before the others have come.
        let fly = |to: f32| point(from.x + (to - from.x) * (t * 1.4).clamp(0.0, 1.0), cy);
        ui.paint.disc(fly(e.bar.x + x + e.tools[on].w / 2.0), 21.0_f32.min(e.tools[on].w / 2.0 + 1.0), faded(ui.ink.thumb, k));
        for (i, (tool, icon, name)) in all.iter().enumerate() {
            let here = if i == on { fly(e.tools[i].center().x).x } else { at(e.tools[i].center().x) };
            let c = Rect::around(point(here, cy), e.tools[i].w, 44.0);
            let touch = if writing { ui.touch(id(("view-tool", i)), c) } else { Default::default() };
            ui.hint(&touch, name, c);
            let ink = ui.ink.text;
            let to = Rect::around(c.center(), 38.0_f32.min(c.w), 38.0_f32.min(c.w));
            let c = if i == on { ui.give(id(("view-tool", i)), &touch, to) } else { ui::controls::pressed(ui, id(("view-tool", i)), &touch, to, white(0.0), come) };
            let size = 19.0 * c.w / to.w.max(1.0);
            if i != on {
                if come > 0.0 {
                    ui.paint.icon(c.center(), *icon, size * (0.7 + 0.3 * come), faded(ink, come), touch.t);
                }
            } else if *tool == Tool::Pen {
                ui.paint.icon(c.center(), *icon, size, ink, touch.t);
            } else {
                ui.paint.icon(c.center(), Icon::Pen, size, faded(ui.ink.text, 1.0 - k), 0.0);
                ui.paint.icon(c.center(), *icon, size, faded(ink, k), touch.t);
            }
            if touch.clicked {
                picked = Some(*tool);
            }
        }
        // One colour: a dot with a rim, or the ring of the one that is taken.
        let ink = |at: Point, i: usize, k: f32, t: &ui::Touch, taken: f32| {
            let grown = 0.5 + 0.5 * k;
            ui.paint.disc(at, (8.5 + t.wash + 0.5 * taken) * grown, faded(COLOURS[i], k));
            ui.paint.ring(Rect::around(at, 17.0 * grown, 17.0 * grown), 8.5 * grown, 0.75, faded(ui.ink.text, 0.25 * k));
            if taken > 0.01 {
                ui.paint.ring(Rect::around(at, 24.0 * grown, 24.0 * grown), 12.0 * grown, 2.0, faded(ui.ink.text, 0.85 * k * taken));
            }
        };
        self.palette &= e.folded && inks;
        let dot = e.folded.then(|| e.inks[0]).map(|c| Rect::around(point(at(c.center().x), cy), c.w, c.h));
        if let Some(c) = dot {
            let k = ((shown - 0.5) * 2.0).clamp(0.0, 1.0);
            if k > 0.0 {
                let touch = if writing { ui.touch(id("view-dot"), c) } else { Default::default() };
                if !self.palette {
                    ui.hint(&touch, "Colour", c);
                }
                ink(c.center(), pens.colour, k, &touch, 1.0);
                if touch.clicked {
                    self.palette = !self.palette;
                }
            }
        } else {
            for (i, &c) in e.inks.iter().enumerate() {
                // One after another out of the glass as it makes room for them.
                let k = ((shown - 0.2 - 0.09 * i as f32) / 0.25).clamp(0.0, 1.0);
                if k <= 0.0 {
                    continue;
                }
                let c = Rect::around(point(at(c.center().x), cy), c.w, c.h);
                let touch = if writing { ui.touch(id(("view-ink", i)), c) } else { Default::default() };
                let taken = ui.spring(id(("view-ink", i)).with("on"), 0, if pens.colour == i { 1.0 } else { 0.0 }, 0.26, 0.8);
                ink(c.center(), i, k, &touch, taken);
                if touch.clicked
                    && let Some(m) = &mut self.marks
                {
                    m.set_colour(i);
                }
            }
        }
        if come > 0.0 {
            e.lines.into_iter().for_each(|x| ui.paint.plate(Rect::new(at(x), cy - 11.0, 1.0, 22.0), 0.0, faded(ui.ink.text, 0.16 * come)));
        }
        let mut undone = 0;
        for (i, (icon, name, can)) in [(Icon::Undo, "Undo", pens.can.0), (Icon::Redo, "Redo", pens.can.1)].into_iter().enumerate() {
            let c = Rect::around(point(at(e.steps[i].center().x), cy), e.steps[i].w, 44.0);
            let touch = if can && writing { ui.touch(id(("view-step", i)), c) } else { Default::default() };
            ui.hint(&touch, name, c);
            if come > 0.0 {
                let c = Rect::around(c.center(), 38.0_f32.min(c.w), 38.0_f32.min(c.w));
                ui::controls::knob(ui, id(("view-step", i)), &touch, c, (icon, 18.0 * (0.7 + 0.3 * come)), white(0.0), if can { come } else { 0.3 * come });
            }
            if touch.clicked {
                undone = i + 1;
            }
        }
        // Copy and Save turn out of the two buttons that stood beside the pen's side of the bar.
        let mut pressed = [false; 2];
        for (i, (name, to)) in [("view-copy", e.copy), ("view-save", e.save)].into_iter().enumerate() {
            let old = cell((pen + 2 + i).min(view.len() - 1));
            let c = between(Rect::new(old.x, old.y + 7.0, old.w, 36.0), to);
            let word = if i == 0 { "Copy" } else { "Save" };
            if come >= 1.0 && writing {
                pressed[i] = button(ui, id(name), c, word, i == 1);
            } else if come > 0.0 {
                ui.paint.rounded(c.grown(3.0), c.h / 2.0 + 3.0, come, || pressed[i] = button(ui, id(name), c, word, i == 1) && writing);
            }
        }
        if let Some(m) = &mut self.marks {
            match undone {
                1 => m.undo(),
                2 => m.redo(),
                _ => {}
            }
        }
        // The colours grow out of their dot, and go back into it.
        let open = ui.spring_from(id("view-palette"), 0, 0.0, if self.palette { 1.0 } else { 0.0 }, if self.palette { 0.3 } else { 0.18 }, if self.palette { 0.8 } else { 1.0 });
        let mut colours = Rect::default();
        if let Some(c) = dot.filter(|_| open > 0.02) {
            let full = layout::palette(c, e.bar, b.w);
            let mix = |a: f32, z: f32| a + (z - a) * open;
            let from = Rect::around(c.center(), 24.0, 24.0);
            colours = Rect::new(mix(from.x, full.x), mix(from.y, full.y), mix(from.w, full.w), mix(from.h, full.h));
            let seen = (open * 1.6).clamp(0.0, 1.0);
            let _ = ui.board.pane(&Pane { opacity: seen, ..Pane::new(colours, colours.h / 2.0, ui.tone()) });
            for i in 0..COLOURS.len() {
                let at = point(mix(c.center().x, full.x + 6.0 + 34.0 * (i as f32 + 0.5)), mix(c.center().y, full.center().y));
                let t = ui.touch(id(("view-ink", i)), Rect::around(at, 34.0, 44.0));
                ink(at, i, seen, &t, if pens.colour == i { 1.0 } else { 0.0 });
                if t.clicked && self.palette {
                    if let Some(m) = &mut self.marks {
                        m.set_colour(i);
                    }
                    self.palette = false;
                    ui.go_on(true);
                }
            }
            // A press elsewhere only puts them away.
            if ui.pointer.pressed && !ui.over(colours) && !ui.over(c) {
                self.palette = false;
                ui.go_on(true);
            }
        }
        // Done with it: the drop that parted from the bar.
        let shows = ((t - 0.5) * 2.0).clamp(0.0, 1.0);
        let touch = if writing { ui.touch(id("view-back"), back) } else { Default::default() };
        ui.hint(&touch, "Back to viewing", back);
        if shows > 0.0 {
            ui::controls::knob(ui, id("view-back"), &touch, back, (Icon::Left, 17.0 * (0.7 + 0.3 * shows)), white(0.0), shows);
        }
        if let Some(t) = picked {
            self.tool(t);
        }
        if pressed[0] {
            self.copy_marked();
        }
        if pressed[1] && !self.saving {
            self.save();
        }
        self.ui.go_on(picked.is_some() || undone > 0 || pressed[0] || pressed[1]);
        if touch.clicked {
            self.leave(false);
            self.ui.go_on(true);
        }
        self.bubble = colours;
        (r, back, looked)
    }

    /// The light on the text: the line under the pointer, all of it where asked, and what is taken.
    fn lights(&mut self, map: &Map) {
        let hover = self.ui.pointer.at.filter(|_| !self.over_glass() && !self.menu.is_open() && self.alert.is_none()).and_then(|p| self.line_at(p)).map(|l| l.0);
        self.hover = hover;
        let Some(l) = self.text().filter(|l| l.has_text()) else { return };
        let ui = &self.ui;
        // They wait for a turn to end.
        let there = (1.0 - self.turning * 4.0).clamp(0.0, 1.0);
        let key = id(("view-live", &l.path));
        let lit = ui.spring_from(key, 0, 0.0, if l.lit { 1.0 } else { 0.0 }, 0.3, 1.0).clamp(0.0, 1.0);
        let accent = ui.ink.accent;
        for (line, r) in l.read.iter().flat_map(|r| r.line_boxes()) {
            let goal = if hover == Some(line) && !l.selecting() { 1.0 } else { 0.0 };
            let on = ui.spring_from(key.with(line), 0, 0.0, goal, 0.24, 1.0).clamp(0.0, 1.0);
            let seen = on.max(lit) * there;
            if seen > 0.004 {
                let at = map.rect(r).grown(3.0);
                ui.paint.plate(at, 5.0, faded(accent, (0.16 * on + 0.2 * lit).min(0.28) * there));
                ui.paint.ring(at, 5.0, 1.0, faded(accent, 0.5 * lit * there));
            }
        }
        for r in l.marks() {
            ui.paint.plate(map.rect(r).grown(2.0), 4.0, faded(accent, 0.4 * there));
        }
    }

    /// The button that shows the text, and the bubble beside what is taken.
    fn words_glass(&mut self, b: Rect) {
        self.bubble = Rect::default();
        let map = self.map(b);
        let text = self.text();
        let (some, lit) = text.map_or((false, false), |l| (l.has_text() && self.marks.is_none(), l.lit));
        let all = text.is_some_and(Live::all_chosen);
        let taken = text.filter(|l| l.chosen() && !l.selecting() && !l.done).zip(map).and_then(|(l, m)| l.marks().into_iter().map(|r| m.rect(r)).reduce(|a, r| a.union(&r)));
        let ui = &self.ui;
        let k = ui.spring(id("view-words"), 0, if some { 1.0 } else { 0.0 }, 0.3, 0.95).clamp(0.0, 1.0);
        let mut shows = false;
        self.words_button = Rect::default();
        if k > 0.02 {
            let r = layout::text_button((b.w, b.h), layout::view_bar((b.w, b.h), 9));
            let r = Rect { y: r.y + (1.0 - k) * 84.0, ..r };
            self.words_button = r;
            let t = orb(ui, "view-text", r.center(), r.w, Icon::Letters);
            if lit {
                ui.paint.icon(r.center(), Icon::Letters, r.w * 0.42 + t.flex() * 2.0, ui.ink.accent, t.t);
            }
            ui.hint(&t, if lit { "Hide text" } else { "Show text" }, r);
            shows = t.clicked;
        }
        let on = taken.is_some();
        let out = ui.spring_from(id("view-bubble"), 0, 0.0, if on { 1.0 } else { 0.0 }, if on { 0.26 } else { 0.14 }, if on { 0.8 } else { 1.0 });
        // It draws in and out as there is all or only some of it left to take.
        let wide = ui.spring(id("view-bubble-wide"), 0, if all { 84.0 } else { 188.0 }, 0.26, 0.9);
        if let Some(taken) = taken {
            let at = layout::bubble(taken, (wide, 40.0), (b.w, b.h));
            // Where it was last, for while it goes.
            for (i, v) in [at.x, at.y, at.w].into_iter().enumerate() {
                ui.put(id("view-bubble-at"), i as u8, v);
            }
        }
        let mut pick = 0;
        if out > 0.02 {
            let at = id("view-bubble-at");
            let full = Rect::new(ui.kept(at, 0), ui.kept(at, 1), ui.kept(at, 2), 40.0);
            let grown = 0.8 + 0.2 * out;
            let r = Rect::around(full.center(), full.w * grown, full.h * grown);
            let seen = out.clamp(0.0, 1.0);
            let _ = ui.board.pane(&Pane { look: Recipe::hint(ui.tone()), opacity: seen, ..Pane::new(r, r.h / 2.0, ui.tone()) });
            // How far it is drawn out to hold both words.
            let more = ((full.w - 84.0) / 104.0).clamp(0.0, 1.0);
            let first = r.w * (84.0 - 8.0 * more) / full.w;
            let cells = [(Rect { w: first, ..r }, "Copy", 1.0), (Rect { x: r.x + first, w: r.w - first, ..r }, "Select all", ((more - 0.4) / 0.6).clamp(0.0, 1.0))];
            for (i, (c, word, there)) in cells.into_iter().enumerate() {
                if there <= 0.0 {
                    continue;
                }
                let t = ui.touch(id(("view-bubble", i)), c);
                ui.paint.plate(c.grown(-3.0), c.h / 2.0, faded(ui.ink.hover, t.wash * seen));
                ui.paint.text(c, word, 14.0, Weight::Bold, Side::Middle, faded(ui.ink.text, seen * there));
                if i > 0 {
                    ui.paint.plate(Rect::new(c.x, r.y + 11.0, 1.0, r.h - 22.0), 0.0, faded(ui.ink.text, 0.16 * seen * there));
                }
                if t.clicked && on {
                    pick = i + 1;
                }
            }
            if on {
                self.bubble = r;
            }
        }
        match pick {
            1 => self.pick(Pick::Words),
            2 => self.live_mut().into_iter().for_each(Live::select_all),
            _ => {}
        }
        if shows {
            self.show_text();
        }
        self.ui.go_on(pick > 0 || shows);
    }

    fn said(&mut self, b: Rect) {
        let y = b.bottom() - 18.0 - 54.0 - 36.0 - 60.0 * f32::from(u8::from(self.palette));
        self.ui.stand(id("view-said"), Rect::around(point(b.center().x, y), 160.0, 42.0));
        self.note.take_if(|n| !n.draw(&self.ui, y));
    }

    fn entries(&self) -> List<'static, Pick> {
        let words = self.live.as_ref().is_some_and(|l| self.marks.is_none() && l.chosen());
        List::new([act(Icon::Clipboard, "Copy", if words { Pick::Words } else { Pick::Copy }), act(Icon::Turn, "Rotate", Pick::Turn), if self.win.full { act(Icon::Exit, "Exit", Pick::Full) } else { act(Icon::Full, "Full", Pick::Full) }])
            .and([act(Icon::Pen, "Edit", Pick::Edit).keys("E")])
            .and([act(Icon::Marquee, "Actual size", Pick::Real).keys("1"), act(Icon::Restore, "Fit to window", Pick::Fit).keys("0").on(!self.fits)])
            .and([
                act(Icon::Reveal, "Show in folder", Pick::Show),
                act(Icon::Link, "Copy as path", Pick::Path).keys("Ctrl+Shift+C"),
                act(Icon::Grid, "Open with\u{2026}", Pick::With),
                act(Icon::Dock, "Set as wallpaper", Pick::Wall),
            ])
            .and([act(Icon::Gear, "Properties", Pick::About), act(Icon::Trash, "Delete", Pick::Delete).red(true).keys("Del")])
    }

    fn draw_menu(&mut self) {
        if let Some(r) = self.menu.place() {
            self.ui.stand(id("view-menu"), r);
        }
        if let Some(p) = self.menu.draw(&self.ui, &|_| None) {
            self.menu.close();
            self.pick(p);
            self.ui.go_on(true);
        }
    }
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

    fn resized(&mut self) {
        self.settle(true);
    }

    fn title(&self) -> String {
        name(self.path()).to_string()
    }

    fn due(&self) -> Option<Duration> {
        let said = self.note.as_ref().and_then(Note::due);
        [said, self.text().and_then(Live::due)].into_iter().flatten().min()
    }

    fn goes_in(&self) -> Option<Duration> {
        rest::goes_in(self.moved.map(|t| t.elapsed()), self.holds())
    }

    fn dim(&self) -> bool {
        self.seen < 1.0
    }

    fn handle(&self, p: Point) -> bool {
        !self.win.full && !self.menu.is_open() && self.alert.is_none() && p.y < 64.0 && p.x < layout::buttons(self.room().0).x - 16.0 && !inside(self.bubble, p) && self.line_at(p).is_none()
    }

    fn cursor(&self) -> Option<windows::Win32::UI::WindowsAndMessaging::HCURSOR> {
        use windows::Win32::UI::WindowsAndMessaging::{IDC_ARROW, IDC_IBEAM, LoadCursorW};
        // SAFETY: a cursor of Windows' own.
        let own = |which| unsafe { LoadCursorW(None, which).ok() };
        // Selecting, it stays one wherever the hand goes.
        if self.text().is_some_and(Live::selecting) {
            return own(IDC_IBEAM);
        }
        let free = !self.menu.is_open() && self.alert.is_none() && !self.over_glass();
        match &self.marks {
            Some(m) if free && m.tool != Tool::Text => crate::cross::hair(self.ui.board.scale),
            _ if free && self.ui.pointer.at.is_some_and(|p| self.line_at(p).is_some()) => own(IDC_IBEAM),
            _ => own(IDC_ARROW),
        }
    }

    fn stir(&mut self) {
        self.moved = Some(Instant::now());
    }

    fn gone(&mut self) {
        self.moved = None;
    }

    fn left(&mut self) {
        self.menu.close();
    }

    fn crosses(&self, to: Option<Point>) -> bool {
        self.reads() && to.and_then(|p| self.line_at(p)).map(|l| l.0) != self.hover
    }

    fn holds_on(&mut self) -> bool {
        let changed = self.marks.as_ref().is_some_and(Marks::changed) && !self.shuts;
        if changed {
            self.leave(true);
        }
        changed
    }

    fn wheel(&mut self, by: f32, sideways: bool) {
        self.stir();
        if self.alert.is_some() || self.menu.wheel(by) {
            return;
        }
        if sideways {
            self.go(if by < 0.0 { 1 } else { -1 });
        } else {
            self.zoom(1.22_f32.powf(by), self.ui.pointer.at);
        }
    }

    fn key(&mut self, k: VIRTUAL_KEY, ctrl: bool, shift: bool) {
        // Every key that does something brings the controls back.
        let rested = self.moved;
        self.stir();
        if let Some(alert) = self.alert.as_mut().filter(|a| a.is_open()) {
            let picked = match k {
                VK_ESCAPE => alert.escape(),
                VK_RETURN => alert.enter(),
                _ => None,
            };
            if let Some(p) = picked {
                self.pick(p);
            }
            return;
        }
        if matches!(k, VK_UP | VK_DOWN | VK_LEFT | VK_RIGHT | VK_RETURN | VK_ESCAPE) && self.menu.key(&self.ui, k, &|_| None) {
            return;
        }
        self.menu.close();
        if k == VK_ESCAPE && (std::mem::take(&mut self.palette) || self.live_mut().is_some_and(Live::clear)) {
            return;
        }
        let words = self.text().is_some_and(Live::chosen);
        if self.marks.is_some() && ctrl && (k == VK_C && words || k == VK_A) {
            return if k == VK_C { self.pick(Pick::Words) } else { self.live_mut().into_iter().for_each(Live::select_all) };
        }
        if let Some(m) = &mut self.marks {
            match k {
                VK_T => self.tool(Tool::Text),
                VK_ESCAPE => self.leave(false),
                VK_Z if ctrl && shift => m.redo(),
                VK_Z if ctrl => m.undo(),
                VK_Y if ctrl => m.redo(),
                VK_S if ctrl => self.save(),
                VK_C if ctrl => self.copy_marked(),
                VK_OEM_PLUS | VK_ADD => self.zoom(1.35, None),
                VK_OEM_MINUS | VK_SUBTRACT => self.zoom(1.0 / 1.35, None),
                VK_0 | VK_NUMPAD0 => self.zoom_to(0.0, None),
                VK_1 | VK_NUMPAD1 => self.zoom_to(self.one(), None),
                VK_P => self.tool(Tool::Pen),
                VK_H | VK_M => self.tool(Tool::Marker),
                VK_E => self.tool(Tool::Eraser),
                _ => self.moved = rested,
            }
            return;
        }
        match k {
            VK_E => self.pick(Pick::Edit),
            VK_T => self.show_text(),
            VK_A if ctrl => self.live_mut().into_iter().for_each(Live::select_all),
            VK_LEFT | VK_PRIOR | VK_BACK => self.go(-1),
            VK_RIGHT | VK_NEXT => self.go(1),
            VK_HOME => self.go(-(self.at as isize)),
            VK_END => self.go((self.files.len() - 1 - self.at) as isize),
            VK_OEM_PLUS | VK_ADD => self.zoom(1.35, None),
            VK_OEM_MINUS | VK_SUBTRACT => self.zoom(1.0 / 1.35, None),
            VK_0 | VK_NUMPAD0 => self.zoom_to(0.0, None),
            VK_1 | VK_NUMPAD1 => self.zoom_to(self.one(), None),
            VK_R => self.turn(if shift { -1 } else { 1 }),
            VK_F | VK_F11 | VK_RETURN => self.pick(Pick::Full),
            VK_ESCAPE | VK_SPACE if self.win.full => self.pick(Pick::Full),
            VK_ESCAPE | VK_SPACE => self.act.push(Do::Win(Win::Close)),
            VK_W if ctrl => self.act.push(Do::Win(Win::Close)),
            VK_C if ctrl && shift => self.pick(Pick::Path),
            VK_C if ctrl => self.pick(if self.text().is_some_and(Live::chosen) { Pick::Words } else { Pick::Copy }),
            VK_DELETE => self.pick(Pick::Delete),
            _ => self.moved = rested,
        }
    }

    fn go(&mut self, by: isize) {
        if self.marks.is_some() {
            return;
        }
        let to = self.at as isize + by;
        if to < 0 || to as usize >= self.files.len() {
            // The end gives a little and springs back.
            self.push -= by.signum() as f32 * 26.0;
            return;
        }
        self.at = to as usize;
        let step = self.room().0 + GAP;
        self.push = if self.ui.still || by.abs() > 1 { 0.0 } else { (self.push + step * by as f32).clamp(-step, step) };
        self.turns = 0;
        self.fits = true;
        self.hand = None;
        self.settle(true);
        if self.held.get(self.path()).is_none() {
            self.to = (0.0, 0.0, 0.0);
            self.is = self.to;
        } else if self.path().to_lowercase().ends_with(".gif") {
            let p = self.path().to_string();
            self.act.push(Do::Play(p));
        } else {
            self.act.push(Do::Play(String::new()));
        }
    }

    fn frame(&mut self, dt: f32) -> Result<(bool, Vec<Do>)> {
        self.ui.advance(dt);
        if self.menu.is_open() {
            self.menu.set(self.entries());
        }
        self.menu.step(&mut self.ui, &|_| None);
        self.ui.begin();
        let b = self.ui.board.bounds();
        let ground = if self.win.full { [0.0, 0.0, 0.0, 1.0] } else { self.ui.ink.page };
        self.ui.paint.plate(b, 0.0, ground);
        let asks = self.alert.as_ref().is_some_and(Alert::is_open);
        // A press where nothing is seen yet, as of a finger, only brings it back: no unseen button is pressed.
        if self.seen < 0.5 && self.over_glass() {
            self.ui.pointer.pressed = false;
        }
        if self.reads() && !asks {
            self.hands(b);
        }
        self.move_on(dt);
        self.look();
        self.pictures(b);
        if let Some(map) = self.map(b) {
            self.lights(&map);
            let free = !self.over_glass() && !self.palette;
            if let Some(m) = &mut self.marks {
                if !asks {
                    m.hand(&self.ui, &map, free);
                }
                m.draw(&self.ui, &map);
            }
        }
        let covered = asks || self.menu.is_open();
        self.ui.covered.set(covered.then_some(b));
        let page = self.ui.ink;
        self.ui.look_back(self.seen_now(), id("view-head"));
        self.controls(b);
        self.ui.covered.set(None);
        self.said(b);
        self.draw_menu();
        if let Some(alert) = &mut self.alert {
            self.ui.stand(id("view-alert"), Rect::around(b.center(), 300.0, 160.0));
            let mut done = false;
            let picked = alert.draw(&self.ui, &mut done);
            if done {
                self.alert = None;
            }
            if let Some(p) = picked {
                self.pick(p);
            }
        }
        self.ui.show_hint();
        self.ui.ink = page;
        self.want();
        Ok((self.ui.end()?, std::mem::take(&mut self.act)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_fits_and_stays_in_the_window() {
        assert_eq!(fit((4000.0, 2000.0), (1000.0, 1000.0), 1.0), 0.25);
        assert_eq!(fit((100.0, 50.0), (1000.0, 1000.0), 1.0), 1.0, "a small one is not blown up");
        assert_eq!(within(500.0, 800.0, 1000.0), 0.0, "a narrow one stays in the middle");
        assert_eq!(within(500.0, 1200.0, 1000.0), 100.0);
        assert_eq!(within(-500.0, 1200.0, 1000.0), -100.0);
        assert_eq!(name(r"C:\a\b c.png"), "b c.png");
    }

    /// A page with a picture on show, and one frame of it.
    fn shown() -> Page {
        let mut page = Page::new(&Device::new().unwrap(), (800, 600), 1.0, true, r"C:\nowhere\a.png").unwrap();
        let image = shelldata::Image { width: 400, height: 300, bgra: vec![128; 400 * 300 * 4] };
        page.loaded(page.path().to_string(), 640, Some(Photo { image, whole: (400, 300), clear: false }));
        page.frame(0.01).unwrap();
        page
    }

    /// Frames until nothing moves. Gives what they asked for, but for pictures.
    fn still(page: &mut Page) -> Vec<Do> {
        let mut all = Vec::new();
        for _ in 0..400 {
            let (moving, act) = page.frame(0.01).unwrap();
            all.extend(act.into_iter().filter(|a| !matches!(a, Do::Read(..))));
            if !moving {
                return all;
            }
        }
        panic!("never at rest");
    }

    #[test]
    fn what_holds_the_controls_is_seen_by_the_page() {
        let mut page = shown();
        page.gone();
        assert!(!page.awake());
        let held = |page: &mut Page, what: &str, set: &dyn Fn(&mut Page, bool)| {
            set(page, true);
            assert_eq!(page.goes_in(), None, "{what}");
            set(page, false);
            assert_eq!(page.goes_in(), Some(Duration::ZERO), "{what} over");
        };
        held(&mut page, "on a control", &|p, on| p.ui.pointer.at = on.then(|| layout::buttons(800.0).center()));
        held(&mut page, "a button down", &|p, on| p.ui.pointer.down = on);
        held(&mut page, "the window in the hand", &|p, on| p.win.gripped = on);
        held(&mut page, "the colours", &|p, on| p.palette = on);
        held(&mut page, "saving", &|p, on| p.saving = on);
        held(&mut page, "failed", &|p, on| if on { p.tell("No") } else { p.note = None });
        held(&mut page, "a question", &|p, on| p.alert = on.then(|| Alert::new(&p.ui, Rect::default(), "?", "", [("OK", Tone::Plain, Pick::Stay)])));
        held(&mut page, "selected words", &|p, on| {
            let mut live = Live::new(p.path());
            live.read = Some(crate::ocr::Read::of(vec![vec![("one".to_string(), Rect::new(10.0, 10.0, 40.0, 14.0))]]));
            if on {
                live.select_all();
            }
            p.live = Some(live);
        });
        held(&mut page, "cutting", &|p, on| p.marks = on.then(|| Marks::new(Tool::Crop)));
        held(&mut page, "a menu", &|p, on| if on { p.menu.open(&p.ui, Rect::new(400.0, 300.0, 1.0, 1.0), p.entries(), 234.0) } else { p.menu.close() });
        held(&mut page, "loading", &|p, on| p.files[0] = if on { r"C:\nowhere\b.png" } else { r"C:\nowhere\a.png" }.to_string());
        // Saying that something was done holds nothing.
        page.say("Copied");
        assert!(!page.awake());
    }

    #[test]
    fn a_hidden_button_is_not_pressed_and_all_is_at_rest() {
        let mut page = shown();
        still(&mut page);
        assert!(!page.dim());
        page.gone();
        still(&mut page);
        assert_eq!(page.seen, 0.0);
        // A finger comes down where the button that closes is: a move and a press before any frame.
        let close = layout::buttons(800.0);
        let at = point(close.right() - 20.0, close.center().y);
        let press = |page: &mut Page| {
            page.stir();
            (page.ui.pointer.at, page.ui.pointer.down, page.ui.pointer.pressed) = (Some(at), true, true);
            page.frame(0.01).unwrap();
            (page.ui.pointer.down, page.ui.pointer.released) = (false, true);
            still(page)
        };
        assert!(press(&mut page).is_empty(), "it only comes back");
        assert!(!page.dim());
        assert!(press(&mut page).iter().any(|a| matches!(a, Do::Win(Win::Close))), "seen, it works");
    }

    #[test]
    fn a_key_that_does_nothing_leaves_the_hand_resting() {
        let mut page = shown();
        page.gone();
        page.key(VK_CONTROL, true, false);
        assert!(!page.awake());
        page.key(VK_R, false, false);
        assert!(page.awake());
    }
}

//! What stands over the frozen screen: the bar, the frame that is drawn, the words that are marked,
//! and at the end the small picture that flies into the corner.

use crate::ocr::Read;
use render::glass::Canvas;
use render::glass::board::Pane;
use render::glass::recipe::Recipe;
use std::sync::Arc;
use std::time::{Duration, Instant};
use ui::ink::{WHITE, faded, white};
use ui::{Icon, Point, Rect, Side, Ui, Weight, id, point};
use windows::Win32::Graphics::Direct2D::ID2D1Bitmap1;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows_core::Result;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Mode {
    Area,
    Free,
    Window,
    Screen,
    Words,
}

pub const MODES: [(Mode, Icon, &str); 5] = [
    (Mode::Area, Icon::Marquee, "Rectangle"),
    (Mode::Free, Icon::Lasso, "Freeform"),
    (Mode::Window, Icon::Windowed, "Window"),
    (Mode::Screen, Icon::Full, "Full screen"),
    (Mode::Words, Icon::Letters, "Text"),
];
const CELL: f32 = 46.0;
const HIGH: f32 = 54.0;
/// How long the picture stays in the corner.
pub const STAYS: Duration = Duration::from_millis(6000);
/// How long it is said that words were copied.
const SAID: Duration = Duration::from_millis(1100);

pub enum Do {
    Close,
    /// This part of the screen, and the outline within it if it was drawn freely.
    Take(Rect, Vec<Point>),
    Words(String),
    /// The words will be wanted.
    Read,
    Open,
    Show,
    /// Taken by mistake: it goes to the Recycle Bin.
    Delete,
    Drag,
}

enum Phase {
    Choosing,
    /// The picture that was taken, and until when it stays.
    Taken(ID2D1Bitmap1, Instant),
    /// Words were copied.
    Said(String, Instant),
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Hand {
    Arrow,
    Cross,
    Beam,
}

pub struct Page {
    pub ui: Ui,
    /// The frozen screen, until something was chosen from it: as large as all screens together.
    screen: Option<ID2D1Bitmap1>,
    /// The same for the glass that stands over the live screen afterwards.
    under: Option<Canvas>,
    /// Each screen, and the part of it that windows may fill.
    screens: Vec<(Rect, Rect)>,
    windows: Vec<Rect>,
    /// The one the bar is on.
    home: usize,
    pub mode: Mode,
    from: Option<Point>,
    path: Vec<Point>,
    hole: Rect,
    read: Option<Arc<Read>>,
    asked: bool,
    chosen: Vec<usize>,
    pressed: Option<(Instant, Point)>,
    bar: Rect,
    copy: Rect,
    card: Rect,
    grabbed: Option<Point>,
    phase: Phase,
    leaving: bool,
    pub gone: bool,
    act: Vec<Do>,
}

fn inside(r: Rect, p: Point) -> bool {
    p.x >= r.x && p.x < r.right() && p.y >= r.y && p.y < r.bottom()
}

fn between(a: Point, b: Point) -> Rect {
    Rect::new(a.x.min(b.x), a.y.min(b.y), (a.x - b.x).abs(), (a.y - b.y).abs())
}

fn cut(r: Rect, to: Rect) -> Rect {
    let (x, y) = (r.x.max(to.x), r.y.max(to.y));
    Rect::new(x, y, (r.right().min(to.right()) - x).max(0.0), (r.bottom().min(to.bottom()) - y).max(0.0))
}

/// As large as fits into the corner.
fn small(r: Rect) -> (f32, f32) {
    let k = (250.0 / r.w.max(1.0)).min(170.0 / r.h.max(1.0)).min(1.0);
    ((r.w * k).max(124.0), (r.h * k).max(64.0))
}

impl Page {
    pub fn new(ui: Ui, screen: ID2D1Bitmap1, screens: Vec<(Rect, Rect)>, windows: Vec<Rect>, home: usize, mode: Mode) -> Self {
        Self {
            ui,
            screen: Some(screen),
            under: None,
            screens,
            windows,
            home,
            mode,
            from: None,
            path: Vec::new(),
            hole: Rect::default(),
            read: None,
            asked: false,
            chosen: Vec::new(),
            pressed: None,
            bar: Rect::default(),
            copy: Rect::default(),
            card: Rect::default(),
            grabbed: None,
            phase: Phase::Choosing,
            leaving: false,
            gone: false,
            act: Vec::new(),
        }
    }

    /// A box of the frozen screen, in its pixels: left, top, width, height.
    pub fn pixels(&self, part: (u32, u32, u32, u32)) -> Option<Vec<u8>> {
        self.ui.board.fetch_solid(self.screen.as_ref()?, part).ok()
    }

    pub fn choosing(&self) -> bool {
        matches!(self.phase, Phase::Choosing)
    }

    /// Where the picture stands in the end: the rest of the screen is free again.
    pub fn stands(&self) -> Rect {
        self.card.grown(26.0)
    }

    pub fn leave(&mut self) {
        self.leaving = !self.choosing();
    }

    pub fn landed(&self) -> bool {
        matches!(&self.phase, Phase::Taken(..)) && [0, 1, 2, 3].iter().zip([self.card.x, self.card.y, self.card.w, self.card.h]).all(|(i, v)| (self.ui.spring_now(id("card"), *i) - v).abs() < 1.0)
    }

    pub fn words(&mut self, read: Read) {
        self.read = Some(Arc::new(read));
    }

    /// The part of the screen was taken: it flies to where it can be picked up.
    pub fn taken(&mut self, picture: ID2D1Bitmap1, from: Rect) {
        self.put_under();
        let (_, room) = self.screens.iter().find(|s| inside(s.0, from.center())).copied().unwrap_or(self.screens[self.home]);
        let (w, h) = small(from);
        self.card = Rect::new(room.right() - 22.0 - w, room.bottom() - 22.0 - h, w, h);
        let key = id("card");
        for (part, v) in [from.x, from.y, from.w, from.h].into_iter().enumerate() {
            self.ui.put(key, part as u8, v);
        }
        self.phase = Phase::Taken(picture, Instant::now() + STAYS);
    }

    pub fn said(&mut self, words: String) {
        self.put_under();
        self.phase = Phase::Said(words, Instant::now() + SAID);
    }

    fn put_under(&mut self) {
        // The glass has it from here on, and nothing else asks for it any more.
        let Some(screen) = self.screen.take() else { return };
        let b = self.ui.board.bounds();
        let (ui, screen) = (&self.ui, &screen);
        self.under = ui.board.canvas(b.w, b.h, || ui.paint.turned(b.center(), (b.w, b.h), 0.0, screen, true)).ok();
    }

    /// When it has to be looked at again though nothing moves.
    pub fn due(&self) -> Option<Duration> {
        match &self.phase {
            Phase::Taken(_, t) | Phase::Said(_, t) if !self.leaving => Some(t.saturating_duration_since(Instant::now())),
            _ => None,
        }
    }

    pub fn hand(&self) -> Hand {
        let Some(p) = self.ui.pointer.at.filter(|_| self.choosing()) else { return Hand::Arrow };
        if self.from.is_none() && (inside(self.bar, p) || inside(self.copy, p)) {
            Hand::Arrow
        } else if self.mode == Mode::Words {
            let over = self.read.as_ref().is_some_and(|r| r.over(p).is_some());
            if over || self.from.is_some() { Hand::Beam } else { Hand::Arrow }
        } else if matches!(self.mode, Mode::Area | Mode::Free) {
            Hand::Cross
        } else {
            Hand::Arrow
        }
    }

    fn choose(&mut self, mode: Mode) {
        self.mode = mode;
        self.from = None;
        self.path.clear();
        self.chosen.clear();
        // With one screen there is nothing to choose any more.
        if mode == Mode::Screen && self.screens.len() == 1 {
            self.act.push(Do::Take(self.screens[0].0, Vec::new()));
        }
    }

    pub fn key(&mut self, k: VIRTUAL_KEY, ctrl: bool) {
        if !self.choosing() {
            return;
        }
        match k {
            VK_ESCAPE if self.from.is_some() || !self.chosen.is_empty() => {
                self.from = None;
                self.path.clear();
                self.chosen.clear();
            }
            VK_ESCAPE => self.act.push(Do::Close),
            VK_C if ctrl => self.copy_words(),
            VK_A if ctrl => {
                if let Some(r) = self.read.as_ref().filter(|_| self.mode == Mode::Words) {
                    self.chosen = (0..r.words.len()).collect();
                }
            }
            VK_TAB => {
                let i = MODES.iter().position(|m| m.0 == self.mode).unwrap_or(0);
                // Not on to one that takes its picture at once.
                let next = (1..MODES.len()).map(|n| MODES[(i + n) % MODES.len()].0).find(|m| *m != Mode::Screen || self.screens.len() > 1);
                self.choose(next.unwrap_or(Mode::Area));
            }
            _ => {}
        }
    }

    fn copy_words(&mut self) {
        let Some(read) = &self.read else { return };
        let text = read.text(self.chosen.iter().copied());
        if !text.is_empty() {
            self.act.push(Do::Words(text));
        }
    }

    pub fn frame(&mut self, dt: f32) -> Result<(bool, Vec<Do>)> {
        self.ui.advance(dt);
        self.ui.begin();
        if self.choosing() {
            self.draw_screen();
            self.draw_bar();
            self.draw_copy();
            self.ui.show_hint();
        } else {
            self.draw_rest();
        }
        self.ui.pointer.menu = false;
        Ok((self.ui.end()?, std::mem::take(&mut self.act)))
    }

    /// What will be taken where the pointer is.
    fn aim(&self) -> Option<Rect> {
        let p = self.ui.pointer.at?;
        let screen = self.screens.iter().find(|s| inside(s.0, p))?.0;
        match self.mode {
            Mode::Window => Some(self.windows.iter().find(|w| inside(**w, p)).map_or(screen, |w| cut(*w, self.ui.board.bounds()))),
            Mode::Screen => Some(screen),
            _ => None,
        }
    }

    /// The screen as it was, over all of the window.
    fn frozen(&self, b: Rect) {
        if let Some(screen) = &self.screen {
            self.ui.paint.turned(b.center(), (b.w, b.h), 0.0, screen, true);
        }
    }

    fn draw_screen(&mut self) {
        let b = self.ui.board.bounds();
        self.frozen(b);
        let p = self.ui.pointer;
        let free = p.at.filter(|at| self.from.is_some() || !inside(self.bar, *at) && !inside(self.copy, *at));
        let dark = self.ui.spring_from(id("dim"), 0, 0.0, 1.0, 0.16, 1.0).clamp(0.0, 1.0);
        let mut hole = None;
        match self.mode {
            Mode::Area | Mode::Free => {
                if let Some(at) = free {
                    if p.pressed {
                        self.from = Some(at);
                        self.path = vec![at];
                    } else if self.from.is_some() && self.path.last().is_some_and(|l| (l.x - at.x).abs() + (l.y - at.y).abs() > 1.5) {
                        self.path.push(at);
                    }
                    if let Some(from) = self.from {
                        let on_px = |v: f32| (v * self.ui.board.scale).round() / self.ui.board.scale;
                        let (a, z) = (point(on_px(from.x), on_px(from.y)), point(on_px(at.x), on_px(at.y)));
                        let r = if self.mode == Mode::Area {
                            between(a, z)
                        } else {
                            self.path.iter().fold(between(a, a), |r, p| {
                                let (x, y) = (r.x.min(p.x), r.y.min(p.y));
                                Rect::new(x, y, r.right().max(p.x) - x, r.bottom().max(p.y) - y)
                            })
                        };
                        let r = cut(r, b);
                        hole = Some(r);
                        if p.released {
                            self.from = None;
                            let path = std::mem::take(&mut self.path);
                            if r.w > 3.0 && r.h > 3.0 {
                                self.act.push(Do::Take(r, if self.mode == Mode::Free { path } else { Vec::new() }));
                            }
                        }
                    }
                }
            }
            Mode::Window | Mode::Screen => {
                let aim = self.aim().filter(|_| free.is_some());
                if let Some(r) = aim {
                    self.hole = r;
                }
                let key = id("aim");
                let seen = self.ui.spring_from(key, 9, 0.0, if aim.is_some() { 1.0 } else { 0.0 }, 0.2, 1.0);
                let h = self.hole;
                // It glides from one window to the next.
                let mut to = [h.x, h.y, h.w, h.h];
                for (i, v) in to.iter_mut().enumerate() {
                    if seen < 0.02 {
                        self.ui.put(key, i as u8, *v);
                    }
                    *v = self.ui.spring(key, i as u8, *v, 0.2, 1.0);
                }
                if aim.is_some() && h.w > 0.0 {
                    hole = Some(Rect::new(to[0], to[1], to[2], to[3]));
                    if p.pressed {
                        self.act.push(Do::Take(h, Vec::new()));
                    }
                }
            }
            Mode::Words => self.mark(free, dark),
        }
        let ui = &self.ui;
        if self.mode == Mode::Words {
            return;
        }
        let shade = [0.0, 0.0, 0.0, 0.36 * dark];
        let Some(r) = hole else { return ui.paint.plate(b, 0.0, shade) };
        let sides = [
            Rect::new(0.0, 0.0, b.w, r.y),
            Rect::new(0.0, r.bottom(), b.w, b.h - r.bottom()),
            Rect::new(0.0, r.y, r.x, r.h),
            Rect::new(r.right(), r.y, b.w - r.right(), r.h),
        ];
        if self.mode != Mode::Free {
            sides.iter().for_each(|side| ui.paint.plate(*side, 0.0, shade));
        }
        if self.mode == Mode::Free {
            // All but what lies within the outline.
            let mut points = vec![point(0.0, 0.0), point(b.w, 0.0), point(b.w, b.h), point(0.0, b.h), point(0.0, 0.0)];
            points.extend(&self.path);
            points.extend(self.path.first());
            ui.paint.shape(&points, shade);
            ui.paint.stroke(&self.path, 4.0, [0.0, 0.0, 0.0, 0.35]);
            ui.paint.stroke(&self.path, 2.0, WHITE);
        } else {
            ui.paint.ring(r.grown(1.5), 0.0, 3.0, [0.0, 0.0, 0.0, 0.3]);
            ui.paint.ring(r.grown(0.75), 0.0, 1.5, WHITE);
        }
        // How large it is, beside the hand.
        if self.from.is_some() && r.w + r.h > 24.0 {
            let s = ui.board.scale;
            let text = format!("{} \u{d7} {}", (r.w * s).round(), (r.h * s).round());
            let w = ui.paint.width(&text, 13.0, Weight::Bold) + 24.0;
            let below = r.bottom() + 42.0 < b.h;
            let y = if below { r.bottom() + 24.0 } else { (r.bottom() - 24.0).max(20.0) };
            let at = Rect::around(point((r.right() - w / 2.0).clamp(w / 2.0 + 6.0, b.w - w / 2.0 - 6.0), y), w, 28.0);
            let k = ui.spring_from(id("size"), 0, 0.0, 1.0, 0.25, 0.92);
            let (at, seen) = (Rect::around(at.center(), at.w * (0.2 + 0.8 * k), at.h * (0.2 + 0.8 * k)), k.clamp(0.0, 1.0).powi(3));
            let _ = ui.board.pane(&Pane { look: Recipe::hint(ui.tone()), opacity: seen, ..Pane::new(at, at.h / 2.0, ui.tone()) });
            ui.paint.text(at, &text, 13.0, Weight::Bold, Side::Middle, faded(ui.ink.text, seen));
        }
    }

    /// Words can be taken by hand as in any text. All the rest is dimmed.
    fn mark(&mut self, free: Option<Point>, dark: f32) {
        let b = self.ui.board.bounds();
        let Some(read) = self.read.clone() else {
            self.ui.paint.plate(b, 0.0, [0.0, 0.0, 0.0, 0.36 * dark]);
            if !std::mem::replace(&mut self.asked, true) {
                self.act.push(Do::Read);
            }
            return;
        };
        let s = self.ui.board.scale;
        let px = |p: Point| point(p.x * s, p.y * s);
        let p = self.ui.pointer;
        if let Some(at) = free {
            if p.pressed {
                let near = |q: Point| (q.x - at.x).abs() + (q.y - at.y).abs() < 5.0;
                let twice = self.pressed.take().is_some_and(|(t, q)| near(q) && t.elapsed() < Duration::from_millis(450));
                self.from = Some(at);
                self.pressed = Some((Instant::now(), at));
                self.chosen = match read.over(px(at)) {
                    // Twice takes the line.
                    Some(i) if twice => read.line(i),
                    Some(i) => vec![i],
                    None => Vec::new(),
                };
            } else if let Some(from) = self.from
                && (from.x - at.x).abs() + (from.y - at.y).abs() > 4.0
            {
                self.chosen = read.taken(px(from), px(at));
            }
        }
        if p.released {
            self.from = None;
        }
        let ui = &self.ui;
        let lit = ui.spring_from(id("lit"), 0, 0.0, 1.0, 0.25, 1.0).clamp(0.0, 1.0);
        ui.paint.plate(b, 0.0, [0.0, 0.0, 0.0, 0.36 * dark]);
        let dips = |r: Rect| Rect::new(r.x / s, r.y / s, r.w / s, r.h / s);
        for r in read.marks(&(0..read.words.len()).collect::<Vec<_>>()) {
            let to = dips(r).grown(3.0);
            ui.paint.rounded(to, 5.0, lit, || self.frozen(b));
        }
        for r in read.marks(&self.chosen) {
            ui.paint.plate(dips(r).grown(3.0), 5.0, faded(ui.ink.accent, 0.42));
        }
    }

    /// The bar drops out of the edge of the screen and pours out to its width; the cross parts from its end, and in
    /// between comes what there is to do with words. While something is drawn, all of it runs together into one
    /// small drop, out of the way of the hand.
    fn draw_bar(&mut self) {
        const TOOLS: f32 = 16.0 + CELL * 5.0;
        const WORDS: f32 = 138.0;
        const GAP: f32 = 8.0;
        let ui = &self.ui;
        let mix = |a: f32, b: f32, t: f32| a + (b - a) * t;
        let screen = self.screens[self.home].0;
        let on = |i: u8, goal: bool, law: (f32, f32)| ui.spring_from(id("bar"), i, 0.0, if goal { 1.0 } else { 0.0 }, law.0, law.1);
        let (come, grown, apart) = (on(0, true, (0.34, 0.8)), on(1, true, (0.42, 0.78)), on(2, true, (0.5, 0.88)));
        let drawn = self.from.zip(ui.pointer.at).is_some_and(|(a, b)| (a - b).length() > 6.0);
        let away = on(3, drawn, if drawn { (0.38, 0.78) } else { (0.34, 0.7) });
        let words = on(4, self.mode == Mode::Words, (0.35, 0.75));
        // Where everything is while nothing is drawn.
        let tools = mix(HIGH, TOOLS, grown);
        let all = tools + (WORDS + GAP) * words + (HIGH + GAP) * apart;
        let y = screen.y + 18.0 + HIGH / 2.0 - (HIGH + 30.0) * (1.0 - come);
        let main = Rect::new(screen.center().x - all / 2.0, y - HIGH / 2.0, tools, HIGH);
        let size = mix(HIGH * 0.6, HIGH, apart);
        let cross = Rect::around(point(mix(main.right() - HIGH / 2.0, main.right() + (WORDS + GAP) * words + GAP + HIGH / 2.0, apart), y), size, size);
        let says = Rect::new(mix(main.right() - HIGH, main.right() + GAP, words), y - HIGH / 2.0, mix(HIGH * 0.6, WORDS, words), HIGH);
        self.bar = main.union(&cross);
        // And while something is.
        let spot = Rect::around(point(screen.center().x, screen.y + 12.0), 72.0, 10.0);
        let gather = |r: Rect| Rect::around(r.center().lerp(spot.center(), away), mix(r.w, spot.w, away).max(1.0), mix(r.h, spot.h, away).max(1.0));
        let seen = (1.0 - 2.0 * away).clamp(0.0, 1.0);
        let glass = |r: Rect, other: Option<Rect>, part: f32| {
            let drop = |r: Rect| (gather(r), gather(r).shorter() / 2.0);
            let (rect, radius) = drop(r);
            // Both hang together for as long as they part.
            let melt = 14.0 * ((1.0 - part) / 0.4).clamp(0.0, 1.0);
            let _ = ui.board.pane(&Pane { other: other.map(drop), melt, ..Pane::new(rect, radius, ui.tone()) });
        };
        let talks = words > 0.01;
        glass(main, Some(if talks { says } else { cross }), if talks { words } else { apart });
        if talks && away < 0.6 {
            glass(cross, None, 1.0);
        }

        let shown = seen * ((grown - 0.4) / 0.6).clamp(0.0, 1.0);
        let cell = |i: usize| Rect::new(main.x + main.w * (8.0 + CELL * i as f32) / TOOLS, main.y + 4.0, main.w * CELL / TOOLS, HIGH - 8.0);
        let goal = MODES.iter().position(|m| m.0 == self.mode).unwrap_or(0) as f32;
        // Its front runs ahead and its back follows.
        let ends = [(5, 0.2, 0.84), (6, 0.34, 0.9)].map(|(i, response, damping)| cell(0).center().x + cell(0).w * ui.spring_from(id("bar"), i, goal, goal, response, damping));
        let (left, right) = (ends[0].min(ends[1]), ends[0].max(ends[1]));
        let thin = (right - left).min(CELL) * 0.14;
        ui.paint.plate(Rect::around(point((left + right) / 2.0, y), right - left + cell(0).w, HIGH - 10.0 - thin), HIGH / 2.0, faded(ui.ink.fill, shown));
        let mut picked = None;
        let mut near = false;
        for (i, (mode, icon, name)) in MODES.iter().enumerate() {
            let c = cell(i);
            let t = ui.touch(id(("mode", i)), c);
            near |= t.hover;
            ui.hint(&t, name, c);
            let ink = if *mode == self.mode { ui.ink.accent } else { ui.ink.text };
            let at = ui::controls::pressed(ui, id(("mode", i)), &t, Rect::around(c.center(), HIGH - 10.0, HIGH - 10.0), white(0.0), shown);
            ui.paint.icon(at.center(), *icon, (20.0 + t.flex() * 2.0) * mix(0.8, 1.0, shown), faded(ink, shown), t.t);
            if t.clicked {
                picked = Some(*mode);
            }
        }
        if words > 0.3 {
            let k = ((words - 0.3) / 0.7).clamp(0.0, 1.0) * seen;
            let c = says.grown(-8.0);
            if self.read.is_none() {
                let wait = ui::controls::wait_seen(ui, id("snip-wait"));
                if wait > 0.01 {
                    ui.paint.plate(Rect::around(c.center(), 72.0, 10.0), 5.0, faded(ui.ink.hover, wait * k));
                }
            } else {
                let some = self.read.as_ref().is_some_and(|r| !r.words.is_empty());
                let name = if some { "Copy all text" } else { "No text here" };
                // Other words come in; they do not swap.
                let k = k * ui.spring_from(id(("bar-words", name)), 0, 0.0, 1.0, 0.24, 1.0).clamp(0.0, 1.0);
                if some {
                    let t = ui.touch(id("all"), says);
                    ui.paint.plate(says.grown(-5.0), HIGH / 2.0, faded(ui.ink.hover, t.wash * k));
                    if t.clicked {
                        self.act.push(Do::Words(self.read.as_ref().map_or(String::new(), |r| r.all())));
                    }
                }
                ui.paint.text(c, name, 15.0, Weight::Bold, Side::Middle, faded(if some { ui.ink.text } else { ui.ink.second }, k));
            }
        }
        let t = ui.touch(id("bar-close"), cross);
        ui.hint(&t, "Close", cross);
        let k = seen * ((apart - 0.27) / 0.5).clamp(0.0, 1.0);
        let round = Rect::around(cross.center(), HIGH - 10.0, HIGH - 10.0);
        ui::controls::knob(ui, id("bar-close"), &t, round, (Icon::Close, 16.0 * mix(0.6, 1.0, k)), white(0.0), k);
        if t.clicked || ui.pointer.menu {
            self.act.push(Do::Close);
        }
        // They are read by the time they are asked for.
        if near && !std::mem::replace(&mut self.asked, true) {
            self.act.push(Do::Read);
        }
        if let Some(mode) = picked {
            self.choose(mode);
            self.ui.go_on(true);
        }
    }

    /// Beside the marked words: takes them along.
    fn draw_copy(&mut self) {
        let ui = &self.ui;
        let on = self.mode == Mode::Words && self.from.is_none() && !self.chosen.is_empty();
        let k = ui.spring(id("copy"), 0, if on { 1.0 } else { 0.0 }, if on { 0.25 } else { 0.26 }, if on { 0.92 } else { 0.86 });
        if on && let Some(first) = self.read.as_ref().and_then(|r| r.marks(&self.chosen).first().copied()) {
            let (s, b) = (ui.board.scale, ui.board.bounds());
            let at = point((first.center().x / s).clamp(60.0, b.w - 60.0), first.y / s - 32.0);
            // Under them where there is no room, or the bar.
            let at = if at.y < 24.0 || inside(self.bar.grown(24.0), at) { point(at.x, first.bottom() / s + 32.0) } else { at };
            self.copy = Rect::around(at, 92.0, 40.0);
        }
        if k < 0.02 {
            self.copy = Rect::default();
            return;
        }
        let r = Rect::around(self.copy.center(), 92.0 * (0.2 + 0.8 * k), 40.0 * (0.2 + 0.8 * k));
        let seen = k.clamp(0.0, 1.0).powi(3);
        let _ = ui.board.pane(&Pane { look: Recipe::hint(ui.tone()), opacity: seen, ..Pane::new(r, r.h / 2.0, ui.tone()) });
        let t = ui.touch(id("copy-words"), r);
        ui.paint.plate(r, r.h / 2.0, faded(ui.ink.hover, t.wash * seen));
        ui.paint.text(r, "Copy", 15.0, Weight::Bold, Side::Middle, faded(ui.ink.text, seen));
        if t.clicked && on {
            self.copy_words();
        }
    }

    fn draw_rest(&mut self) {
        let now = Instant::now();
        // On its way it does not mind the hand it flies out from.
        if !self.landed() && matches!(self.phase, Phase::Taken(..)) {
            self.ui.pointer = Default::default();
        }
        let over = self.ui.pointer.at.is_some_and(|p| inside(self.card, p));
        let shut = match &mut self.phase {
            Phase::Taken(_, until) => {
                // Looked at, it waits.
                if over || self.grabbed.is_some() {
                    *until = (*until).max(now + Duration::from_millis(2500));
                }
                now >= *until
            }
            Phase::Said(_, until) => now >= *until,
            Phase::Choosing => false,
        };
        self.leaving |= shut;
        let ui = &self.ui;
        let out = ui.spring_from(id("card"), 8, 0.0, if self.leaving { 1.0 } else { 0.0 }, 0.3, 1.0).clamp(0.0, 1.0);
        self.gone = self.leaving && out > 0.985;
        let seen = 1.0 - out;
        match &self.phase {
            Phase::Taken(picture, _) => {
                let c = self.card;
                let mut now = [c.x, c.y, c.w, c.h];
                for (i, v) in now.iter_mut().enumerate() {
                    *v = ui.spring(id("card"), i as u8, *v, 0.42, 0.86);
                }
                let r = Rect::new(now[0] + 60.0 * out * out, now[1], now[2].max(1.0), now[3].max(1.0));
                let round = 14.0;
                // In fine steps: wider ones show as rings on a light page.
                for i in 0..19 {
                    let g = 2.0 + i as f32;
                    ui.paint.plate(Rect::new(r.x - g, r.y - g + 5.0, r.w + 2.0 * g, r.h + 2.0 * g), round + g, [0.0, 0.0, 0.0, 0.017 * seen]);
                }
                // The small buttons on it come first: a press on them is not one on the picture.
                let spots = [point(r.x + 21.0, r.y + 21.0), point(r.right() - 57.0, r.y + 21.0), point(r.right() - 21.0, r.y + 21.0)].map(|at| Rect::around(at, 30.0, 30.0));
                let small = [ui.touch(id("card-close"), spots[0]), ui.touch(id("card-bin"), spots[1]), ui.touch(id("card-show"), spots[2])];
                let t = ui.touch(id("card-open"), r);
                let size = {
                    // SAFETY: a plain query.
                    let s = unsafe { picture.GetSize() };
                    (s.width, s.height)
                };
                // All of the card is filled, the middle of a picture that is longer.
                let k = (r.w / size.0.max(1.0)).max(r.h / size.1.max(1.0));
                ui.paint.rounded(r, round, seen, || {
                    ui.paint.plate(r, 0.0, if ui.dark() { [0.12, 0.12, 0.13, 1.0] } else { WHITE });
                    ui.paint.turned(r.center(), (size.0 * k, size.1 * k), 0.0, picture, false);
                    ui.paint.plate(r, 0.0, [0.0, 0.0, 0.0, 0.32 * t.wash]);
                    // Darker towards the foot: the words there are read on a white page too.
                    for i in 0..22 {
                        let high = 44.0 - 2.0 * i as f32;
                        ui.paint.plate(Rect::new(r.x, r.bottom() - high, r.w, high), 0.0, [0.0, 0.0, 0.0, 0.022 * t.wash]);
                    }
                });
                ui.paint.ring(r.grown(-0.75), round, 1.5, [1.0, 1.0, 1.0, 0.75 * seen]);
                if t.wash > 0.02 && !self.leaving {
                    let k = t.wash;
                    for (i, (icon, says)) in [(Icon::Close, "Close"), (Icon::Trash, "Delete"), (Icon::Folder, "Show in folder")].into_iter().enumerate() {
                        ui::controls::bead(ui, &small[i], spots[i], icon, k);
                        ui.hint(&small[i], says, spots[i]);
                    }
                    let [shut, bin, show] = small.map(|t| t.clicked);
                    ui.paint.text(Rect::new(r.x, r.bottom() - 34.0, r.w, 28.0), "Click to edit", 13.5, Weight::Bold, Side::Middle, faded(WHITE, k));
                    if shut {
                        self.leaving = true;
                    } else if bin {
                        self.act.push(Do::Delete);
                        self.leaving = true;
                    } else if show {
                        self.act.push(Do::Show);
                        self.leaving = true;
                    } else if t.clicked {
                        self.act.push(Do::Open);
                        self.leaving = true;
                    }
                    ui.go_on(self.leaving);
                }
                // Dragged away, it lands as a file.
                let p = ui.pointer;
                if p.pressed && over && !small.iter().any(|t| t.hover) {
                    self.grabbed = p.at;
                }
                if !p.down {
                    self.grabbed = None;
                }
                if let (Some(from), Some(at)) = (self.grabbed, p.at)
                    && (from.x - at.x).abs() + (from.y - at.y).abs() > 8.0
                {
                    self.grabbed = None;
                    self.act.push(Do::Drag);
                }
                ui.show_hint_over(self.under.as_ref());
            }
            Phase::Said(words, _) => {
                let w = ui.paint.width(words, 15.0, Weight::Bold) + 72.0;
                let goal = self.bar.w.max(1.0);
                let w = ui.spring_from(id("said"), 0, goal, w, 0.36, 0.84);
                let r = Rect::around(point(self.bar.center().x, self.bar.center().y - 26.0 * out), w, HIGH - 6.0);
                let pane = Pane { look: Recipe::hint(ui.tone()), opacity: seen, ..Pane::new(r, r.h / 2.0, ui.tone()) };
                if let Some(under) = &self.under {
                    let _ = ui.board.pane(&pane.over(under));
                }
                ui.paint.icon(point(r.x + 27.0, r.center().y), Icon::Check, 17.0, faded(ui.ink.lit, seen), 0.0);
                ui.paint.text(Rect::new(r.x + 44.0, r.y, r.w - 56.0, r.h), words, 15.0, Weight::Bold, Side::Left, faded(ui.ink.text, seen));
            }
            Phase::Choosing => {}
        }
    }

    /// Given away by hand: it is where it should be.
    pub fn dropped(&mut self) {
        self.leaving = true;
        self.ui.pointer = Default::default();
    }

    /// Made-up steps for a picture of it.
    pub fn film_to(&mut self, at: Point, down: Option<bool>) {
        let p = &mut self.ui.pointer;
        p.at = Some(at);
        if let Some(d) = down {
            p.down = d;
            if d { p.pressed = true } else { p.released = true }
        }
    }

    pub fn film_mode(&mut self, mode: Mode) {
        self.choose(mode);
    }
}

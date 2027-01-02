//! The pointer, the springs behind every control, and the board they are drawn on.

use crate::ink::Ink;
use crate::mood::Moods;
use crate::paint::{Paint, Side, Weight};
use crate::pen;
use render::Device;
use render::glass::Canvas;
use render::glass::board::{Board, Light, Pane};
use render::glass::geometry::{Point, Rect, point};
use render::glass::recipe::{Recipe, Tone};
use render::glass::spring::{FINE, LENGTH, Spring, elasticity};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::rc::Rc;
use windows::Win32::Graphics::Direct2D::ID2D1Bitmap1;
use windows::Win32::UI::Input::KeyboardAndMouse::{VIRTUAL_KEY, VK_LEFT, VK_RIGHT};
use windows_core::Result;

/// A control's name, the same from one frame to the next.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct Id(u64);

pub fn id(name: impl Hash) -> Id {
    let mut h = DefaultHasher::new();
    name.hash(&mut h);
    Id(h.finish())
}

impl Id {
    pub fn with(self, part: impl Hash) -> Self {
        id((self.0, part))
    }
}

struct Kept {
    spring: Spring,
    /// The last frame that asked for it, and the last that moved it.
    seen: u64,
    /// Put somewhere in the frame it was last seen in: it has yet to set off from there.
    put: bool,
}

/// What the pointer does, as the window hears of it.
#[derive(Clone, Copy, Debug, Default)]
pub struct Pointer {
    pub at: Option<Point>,
    pub down: bool,
    /// Pressed or let go since the last frame.
    pub pressed: bool,
    pub released: bool,
    /// The other button, let go since the last frame: it asks for a menu.
    pub menu: bool,
}

/// What the pointer does to one control.
#[derive(Clone, Copy, Debug, Default)]
pub struct Touch {
    pub hover: bool,
    pub held: bool,
    pub clicked: bool,
    /// See [`Touch::flex`], and whether that is on its way.
    flex: f32,
    gives: bool,
    /// How much of its hover wash shows.
    pub wash: f32,
    /// Its icon's hover animation, 0 to 1.
    pub t: f32,
}

thread_local!(static GIVES: Cell<bool> = const { Cell::new(false) });

impl Touch {
    /// The pointer is on it, and that is all.
    pub fn over() -> Self {
        Self { hover: true, ..Default::default() }
    }

    /// How far it gives under the press: 0 at rest, about 1 held, and it springs back past 0.
    /// Only who asks for it gets frames until it is still: most rows only light up.
    pub fn flex(&self) -> f32 {
        if self.gives {
            GIVES.set(true);
        }
        self.flex
    }
}

/// A button that is a menu now, or was clicked to become one: see [`Ui::turns`].
struct Source {
    id: Id,
    at: Rect,
    look: Option<Recipe>,
    face: Rc<dyn Fn(&Ui, Rect)>,
    seen: u64,
    visible: bool,
}

pub struct Ui {
    pub board: Board,
    pub paint: Paint,
    pub ink: Ink,
    /// The shell's own look, dark or light: see [`Ui::stand`].
    night: bool,
    moods: Moods,
    pub pointer: Pointer,
    /// Changes at once instead of moving: the user's own "Reduce motion".
    pub still: bool,
    /// What an upper layer covers: the controls drawn now do not feel the pointer there.
    pub covered: Cell<Option<Rect>>,
    /// All that asked whether the pointer is on it in this frame.
    asked: RefCell<Vec<Rect>>,
    /// The glass with a light in it that follows the pointer.
    lit: RefCell<Vec<Rect>>,
    /// Drawing into a picture: controls show themselves at rest and feel nothing.
    pub asleep: Cell<bool>,
    /// Drawing into the picture a moving pane carries: controls work, but hold no glass of their own.
    pub flat: Cell<bool>,
    kept: RefCell<HashMap<(Id, u8), Kept>>,
    held: Cell<Option<Id>>,
    /// Where the control is that was clicked last: what it opens grows out of there.
    pub clicked: Cell<Rect>,
    /// A menu was opened: whoever has the window takes this after the frame and has the others close theirs.
    pub menued: Cell<bool>,
    /// The buttons that are menus in this frame, and what is known of them.
    gone: RefCell<Vec<(Option<Id>, Rect)>>,
    sources: RefCell<Vec<Source>>,
    /// The name of what the pointer is on, and the one shown last.
    hints: RefCell<[Option<(String, Rect)>; 2]>,
    hint_rect: Cell<Option<Rect>>,
    /// A column at the side of the screen, from its left to its right edge: what is in it is named beside it.
    pub beside: Cell<Option<(f32, f32)>>,
    /// Where the pointer was while what lies under it turned: no names until it moves from there.
    hushed: Cell<Option<Option<Point>>>,
    frame: u64,
    /// See [`Ui::hold`].
    held_on: Cell<bool>,
    /// The values asked for since [`Ui::noted`] began.
    notes: RefCell<Option<Vec<(Id, u8)>>>,
    /// Rows of a menu whose words are on their way with the pane that came out of them: those of the last frame, and of
    /// this one.
    lent: RefCell<[Vec<Rect>; 2]>,
    /// What the sidebar stands on, where that is not the page.
    pub ground: RefCell<Option<ID2D1Bitmap1>>,
    dt: f32,
    moving: Cell<bool>,
    /// The hover animation of some control is on its way. It takes frames only where an icon is drawn with it.
    acting: Cell<bool>,
}

/// The values that move a part of the frame: see [`Ui::noted`].
#[derive(Default)]
pub struct Moves(Box<[(Id, u8)]>);

/// How near a hover or a press counts as there: a wash is no further off than one of the 255 steps of a
/// colour, and what gives under a press, 10 DIPs at the most, no further than [`LENGTH`].
const NEAR: f32 = 0.0025;

/// A press lights the glass for so many seconds at least.
const FLARE: f32 = 0.1;
/// A press makes the longer side of a button larger by so much, and that of a card; one smaller than a button less.
const SWELL: [f32; 2] = [16.0, 4.0];
const BUTTON: f32 = 44.0;
/// A pull lengthens glass at this rate, and by this share at most. Its middle goes along by so much of that, and more on
/// glass that swells more.
const STRETCH: [f32; 2] = [0.0012, 0.14];
const LEAN: [f32; 2] = [0.9, 3.0];

/// 0 up to `from`, 1 from `to` on.
fn ramp(v: f32, from: f32, to: f32) -> f32 {
    ((v - from) / (to - from)).clamp(0.0, 1.0)
}

/// How much a press makes glass of this size grow, as a share of it.
fn swell(r: Rect) -> f32 {
    let long = r.w.max(r.h).max(1.0);
    (SWELL[0] + (SWELL[1] - SWELL[0]) * ramp(r.shorter(), 80.0, 140.0)) * (long / BUTTON).min(1.0) / long
}

/// Whether a menu that came out of `a` belongs to the button in `b`, which may give a little under the press, and gets
/// wider or narrower to one side with what was picked.
fn same_place(a: Rect, b: Rect) -> bool {
    let line = (a.center().y - b.center().y).abs() < 4.0 && (a.h - b.h).abs() < 4.0;
    (a.center() - b.center()).length() < 4.0 || line && (a.right() - b.right()).abs().min((a.x - b.x).abs()) < 1.0
}

fn same_source(id: Option<Id>, r: Rect, s: &Source) -> bool {
    id.map_or_else(|| same_place(r, s.at), |id| id == s.id)
}

/// The longest step of one frame, in seconds: after a stall things go on from where they were.
const LONGEST: f32 = 0.034;

impl Ui {
    pub fn new(dev: &Device, size: (u32, u32), scale: f32, dark: bool) -> Result<Self> {
        let board = Board::new(dev, size, scale)?;
        let paint = Paint::new(&board.ctx)?;
        Ok(Self {
            board,
            paint,
            ink: Ink::of(dark),
            night: dark,
            moods: Moods::default(),
            pointer: Pointer::default(),
            still: false,
            covered: Cell::new(None),
            asked: RefCell::default(),
            lit: RefCell::default(),
            asleep: Cell::new(false),
            flat: Cell::new(false),
            kept: RefCell::default(),
            held: Cell::new(None),
            clicked: Cell::new(Rect::default()),
            menued: Cell::new(false),
            gone: RefCell::default(),
            sources: RefCell::default(),
            hints: RefCell::default(),
            hint_rect: Cell::new(None),
            beside: Cell::new(None),
            hushed: Cell::new(None),
            frame: 0,
            held_on: Cell::new(false),
            notes: RefCell::new(None),
            lent: RefCell::default(),
            ground: RefCell::default(),
            dt: 0.0,
            moving: Cell::new(false),
            acting: Cell::new(false),
        })
    }

    /// Starts a frame `dt` seconds after the last one. What a moving pane carries is drawn after
    /// this and before [`Ui::begin`].
    pub fn advance(&mut self, dt: f32) {
        self.frame += 1;
        // The tests do not go by what is set on this PC.
        let pace = if cfg!(test) { 1.0 } else { render::style::pace() };
        self.dt = (dt * pace).clamp(0.0, LONGEST);
        self.moving.set(false);
        self.acting.set(false);
        self.covered.set(None);
        self.gone.get_mut().clear();
        let frame = self.frame;
        self.sources.get_mut().retain(|s| s.seen + 2 >= frame);
        self.asked.get_mut().clear();
        let [last, now] = self.lent.get_mut();
        std::mem::swap(last, now);
        now.clear();
        self.lit.get_mut().clear();
        self.paint.turn();
    }

    /// What is on the left stands on the right from the next frame on. Everything is still laid out from the left: only
    /// where the pointer is has to be turned, with [`Ui::across`]. Not between `begin` and `end`.
    pub fn mirror(&self, on: bool) {
        self.board.mirror(on);
        self.paint.mirror(on);
    }

    /// A place across the window as it is laid out, from where it is seen, and back.
    pub fn across(&self, x: f32) -> f32 {
        if self.board.mirrored() { self.board.bounds().w - x } else { x }
    }

    /// The arrow key as the window is laid out: in a mirrored one the left one goes on.
    pub fn arrow(&self, k: VIRTUAL_KEY) -> VIRTUAL_KEY {
        match k {
            VK_LEFT if self.board.mirrored() => VK_RIGHT,
            VK_RIGHT if self.board.mirrored() => VK_LEFT,
            k => k,
        }
    }

    /// Starts drawing the frame.
    pub fn begin(&self) {
        self.board.begin();
    }

    /// Ends it. True when another frame is needed.
    pub fn end(&mut self) -> Result<bool> {
        self.board.end()?;
        if self.pointer.released {
            self.held.set(None);
        }
        (self.pointer.pressed, self.pointer.released, self.pointer.menu) = (false, false, false);
        let frame = self.frame;
        if self.held_on.replace(false) {
            for k in self.kept.get_mut().values_mut().filter(|k| k.seen + 1 == frame) {
                k.seen = frame;
            }
        }
        self.kept.get_mut().retain(|_, k| k.seen + 240 > frame);
        Ok(self.moved())
    }

    /// Something is shown as a picture of an earlier frame. What was drawn then is not new when it is drawn
    /// again, so it does not come in once more.
    pub fn hold(&self) {
        self.held_on.set(true);
    }

    /// Runs `draw`, and tells which values move what it drew: with [`Ui::keep_up`] a picture of it stands for it.
    pub fn noted<R>(&self, draw: impl FnOnce() -> R) -> (R, Moves) {
        let outer = self.notes.replace(Some(Vec::new()));
        let r = draw();
        let mine = self.notes.replace(outer).unwrap_or_default();
        self.notes.borrow_mut().iter_mut().for_each(|o| o.extend(&mine));
        (r, Moves(mine.into()))
    }

    /// The picture of what these values move is shown in this frame. They stay where they are, so that it goes on
    /// from there when it is drawn again, as an icon that rises under a pointer that has just come.
    pub fn keep_up(&self, moves: &Moves) {
        let mut kept = self.kept.borrow_mut();
        for key in &moves.0 {
            if let Some(k) = kept.get_mut(key) {
                k.seen = self.frame;
            }
        }
        self.notes.borrow_mut().iter_mut().for_each(|o| o.extend(&moves.0));
    }

    fn note(&self, key: (Id, u8)) {
        if let Some(all) = &mut *self.notes.borrow_mut() {
            all.push(key);
        }
    }

    /// Takes these colours, all of them from the next frame on. True when that has to be drawn.
    pub fn turn_to(&mut self, ink: Ink) -> bool {
        std::mem::replace(&mut self.ink, ink) != ink
    }

    /// As [`Ui::turn_to`], for a surface whose panes go by what is behind them: see [`Ui::stand`].
    pub fn set_night(&mut self, dark: bool) -> bool {
        self.night = dark;
        self.turn_to(Ink::of(dark))
    }

    /// Looks at what is behind the panes of this frame, where `state` says that it has changed. `new`: panes that
    /// are only just coming, which wait for the answer. Before [`Ui::begin`].
    pub fn look(&mut self, under: &Canvas, state: u64, new: impl IntoIterator<Item = Id>) {
        self.ink = Ink::of(self.night);
        if self.night {
            return;
        }
        self.moods.round();
        let now = new.into_iter().any(|who| !self.moods.knows(who));
        if self.moods.gauge.get_mut().look(self.board.device(), under, state, now) {
            self.moving.set(true);
        }
    }

    /// As [`Ui::look`], at what this frame has drawn so far: for panes over a picture in a window of its own.
    pub fn look_back(&mut self, state: u64, new: Id) {
        self.night = self.ink.dark;
        if self.night {
            return;
        }
        self.moods.round();
        let now = !self.moods.knows(new);
        if self.board.look(self.moods.gauge.get_mut(), state, now) {
            self.moving.set(true);
        }
    }

    /// What is drawn from now on stands on `who`, a pane at `r`: in the light its glass and its words go by what is
    /// behind it, as [`Ui::look`] saw it.
    pub fn stand(&mut self, who: Id, r: Rect) {
        if self.night {
            return;
        }
        let s = self.board.scale;
        let px = Rect::new(r.x * s, r.y * s, r.w * s, r.h * s);
        let (ink, moving) = self.moods.ink(who, px, self.dt, self.still);
        self.ink = ink;
        self.go_on(moving);
    }

    /// How bright it is behind `r`, from 0 to 1, where [`Ui::look`] saw it.
    pub fn behind(&self, r: Rect) -> Option<f32> {
        let s = self.board.scale;
        self.moods.gauge.borrow().over(Rect::new(r.x * s, r.y * s, r.w * s, r.h * s))
    }

    /// The same at once, for a pane alone over a picture that stays as it is.
    pub fn stand_on(&mut self, under: &Canvas, r: Rect) {
        self.moods = Moods::default();
        self.look(under, 0, [id(0)]);
        self.stand(id(0), r);
    }

    /// What is drawn from now on lies on no pane.
    pub fn stand_free(&mut self) {
        self.ink = Ink::of(self.night);
    }

    /// The words of the row at `r` are drawn by the pane that came out of it: in the next frame the row has none.
    pub fn lend(&self, r: Rect) {
        self.lent.borrow_mut()[1].push(r);
    }

    pub fn lent(&self, r: Rect) -> bool {
        self.lent.borrow()[0].iter().any(|l| (l.x - r.x).abs() < 2.0 && (l.y - r.y).abs() < 2.0)
    }

    pub fn dt(&self) -> f32 {
        self.dt
    }

    pub fn dark(&self) -> bool {
        self.ink.dark
    }

    /// What our glass is like here.
    pub fn tone(&self) -> Tone {
        self.ink.tone
    }

    /// Whether words are white here: always on glass.
    pub fn white(&self) -> bool {
        self.ink.tone.shade() > 0.4
    }

    /// Whether anything moved so far, and forgets it: see [`Ui::rests`].
    pub fn moved(&self) -> bool {
        // Most controls have no icon that plays: a row of a list only lights up.
        let plays = self.paint.played() && self.acting.get();
        let gives = GIVES.replace(false);
        self.moving.replace(false) || plays || gives
    }

    /// Runs `draw`, and tells whether everything it drew was at rest.
    pub fn rests<R>(&self, draw: impl FnOnce() -> R) -> (R, bool) {
        let before = self.moved();
        let r = draw();
        let moved = self.moved();
        self.go_on(before || moved);
        (r, !moved)
    }

    /// Something else moves too: draw another frame.
    pub fn go_on(&self, moving: bool) {
        self.moving.set(self.moving.get() || moving);
    }

    /// Nothing moves for a moment: gives back what only drawing needs. The next frame makes it again.
    pub fn rest(&self) {
        self.moods.gauge.borrow_mut().rest();
        self.paint.rest();
        self.board.rest();
        self.board.device().trim();
    }

    /// The button was held when the pointer was taken away, as when the window was hidden under it:
    /// nothing stays held and nothing is clicked. Where the pointer is stays.
    pub fn let_go(&mut self) {
        self.pointer = Pointer { at: self.pointer.at, ..Default::default() };
        self.held.set(None);
    }

    /// A value on its way to `goal`, there already when it is new.
    pub fn spring(&self, id: Id, part: u8, goal: f32, response: f32, damping: f32) -> f32 {
        self.spring_from(id, part, goal, goal, response, damping)
    }

    /// As [`Ui::spring`], starting at `start` when it is new or was not shown a moment ago.
    pub fn spring_from(&self, id: Id, part: u8, start: f32, goal: f32, response: f32, damping: f32) -> f32 {
        self.spring_within(FINE, id, part, (start, goal), response, damping)
    }

    /// As [`Ui::spring`] for a place or a size in DIPs: there once nobody sees the rest of its way.
    pub fn length(&self, id: Id, part: u8, goal: f32, response: f32, damping: f32) -> f32 {
        self.spring_within(LENGTH, id, part, (goal, goal), response, damping)
    }

    fn spring_within(&self, slack: f32, id: Id, part: u8, ends: (f32, f32), response: f32, damping: f32) -> f32 {
        let (x, moving) = self.pull(slack, id, part, ends, response, damping);
        self.go_on(moving);
        x
    }

    /// Where a value is now, and whether it is still on its way.
    fn pull(&self, slack: f32, id: Id, part: u8, (start, goal): (f32, f32), response: f32, damping: f32) -> (f32, bool) {
        self.note((id, part));
        let mut kept = self.kept.borrow_mut();
        let k = kept.entry((id, part)).or_insert(Kept { spring: Spring::at(start), seen: 0, put: false });
        let mut moving = false;
        if self.still {
            k.spring = Spring::at(goal);
        } else if k.seen != self.frame && !self.asleep.get() {
            if k.seen + 1 < self.frame {
                k.spring = Spring::at(start);
            }
            moving = k.spring.step_within(slack, goal, response, damping, self.dt);
            k.put = false;
        } else if k.put && !self.asleep.get() {
            moving = k.spring.x != goal;
        }
        k.seen = self.frame;
        (k.spring.x, moving)
    }

    /// A value that stays where [`Ui::put`] left it, for as long as it is asked for.
    pub fn kept(&self, id: Id, part: u8) -> f32 {
        self.note((id, part));
        let mut kept = self.kept.borrow_mut();
        let k = kept.entry((id, part)).or_insert(Kept { spring: Spring::default(), seen: 0, put: false });
        k.seen = self.frame;
        k.spring.x
    }

    /// Where a value is now, 0 when nothing asked for it yet.
    pub fn spring_now(&self, id: Id, part: u8) -> f32 {
        self.kept.borrow().get(&(id, part)).map_or(0.0, |k| k.spring.x)
    }

    /// Moves a value by so much at once, whatever it is on its way to: what it belongs to moved.
    pub fn shift(&self, id: Id, part: u8, by: f32) {
        if let Some(k) = self.kept.borrow_mut().get_mut(&(id, part)) {
            k.spring.x += by;
        }
    }

    /// How fast a value moves, in its own measure a second.
    pub fn speed(&self, id: Id, part: u8) -> f32 {
        self.kept.borrow().get(&(id, part)).map_or(0.0, |k| k.spring.v)
    }

    /// Puts a value somewhere, from where the next frames move it.
    pub fn put(&self, id: Id, part: u8, x: f32) {
        self.kept.borrow_mut().insert((id, part), Kept { spring: Spring::at(x), seen: self.frame, put: true });
    }

    fn feels(&self, at: Point, area: Rect) -> bool {
        let inside = |r: Rect| at.x >= r.x && at.x < r.right() && at.y >= r.y && at.y < r.bottom();
        inside(area) && !self.covered.get().is_some_and(inside)
    }

    /// Whether a move of the pointer changes anything that was drawn: it came onto something or
    /// left it, or moves on glass whose light follows it.
    pub fn stirs(&self, to: Option<Point>) -> bool {
        let from = self.pointer.at;
        let on = |p: Option<Point>, r: &Rect| p.is_some_and(|p| p.x >= r.x && p.x < r.right() && p.y >= r.y && p.y < r.bottom());
        self.pointer.down || self.asked.borrow().iter().any(|r| on(from, r) != on(to, r)) || from != to && self.lit.borrow().iter().any(|r| on(to, r))
    }

    /// Whether the pointer is on `area` and on nothing above it.
    pub fn over(&self, area: Rect) -> bool {
        self.asked.borrow_mut().push(area);
        !self.asleep.get() && self.pointer.at.is_some_and(|p| self.feels(p, area))
    }

    /// The light in the glass `area` under the pointer: it comes up where the pointer comes in, follows it, and goes
    /// out behind it. Under a press it flares. A small control gleams brighter than a large sheet.
    /// For the [`Pane::light`](render::glass::board::Pane) of a pane at rest.
    pub fn light(&self, id: Id, area: Rect) -> Option<Light> {
        if self.still || self.asleep.get() || self.flat.get() || !cfg!(test) && !render::style::icons_act() {
            return None;
        }
        let on = self.over(area);
        self.lit.borrow_mut().push(area);
        // Part 241: for how long it flares yet at least. 242: whether it was pressed here. A button that was a panel
        // since does not go on with that when it is back.
        if self.kept.borrow().get(&(id, 245)).is_none_or(|k| k.seen + 1 < self.frame) {
            self.put(id, 241, 0.0);
            self.put(id, 242, 0.0);
        }
        if self.pointer.pressed {
            self.put(id, 242, if on { 1.0 } else { 0.0 });
            if on {
                self.put(id, 241, FLARE);
            }
        }
        let (left, here) = (self.kept(id, 241), self.kept(id, 242) > 0.5);
        self.put(id, 241, (left - self.dt).max(0.0));
        self.go_on(left > 0.0);
        let held = here && (self.pointer.down || left > 0.0);
        // Told from the corner of its glass, which may move.
        if let Some(at) = self.pointer.at.filter(|_| on || held) {
            let goal = [at.x - area.x, at.y - area.y];
            let new = self.spring_now(id, 245) < 0.02 && self.spring_now(id, 243) < 0.02;
            for (part, goal, long) in [(248, goal[0], area.w), (249, goal[1], area.h)] {
                let goal = goal.max(0.0).min(long);
                self.put(id, part, goal);
                if new {
                    self.put(id, part - 2, goal);
                }
            }
        }
        let goes = |part: u8, on: bool, [up, down]: [f32; 2]| self.spring_within(NEAR, id, part, (0.0, if on { 1.0 } else { 0.0 }), if on { up } else { down }, 1.0);
        let (near, flare) = (goes(245, on, [0.3, 0.55]), goes(243, held, [0.1, 0.5]));
        let [x, y] = [246, 247].map(|part| self.spring_within(0.25, id, part, (0.0, self.kept(id, part + 2)), 0.14, 1.0));
        let small = 0.42 - 0.25 * ramp(area.w.max(area.h), 80.0, 120.0);
        let gain = small + (0.08 - small) * ramp(area.shorter(), 80.0, 160.0);
        let at = Point { x: area.x + x, y: area.y + y };
        // What stands on a large sheet catches it too.
        if area.shorter() > 160.0 && self.white() {
            self.paint.lamp.set((near > NEAR).then_some((at, near)));
        }
        (near.max(flare) > NEAR).then(|| Light { at, reach: (1.1 * area.shorter()).clamp(30.0, 80.0), glow: gain * flare.max(0.35 * near) })
    }

    pub fn holds(&self, id: Id) -> bool {
        self.held.get() == Some(id)
    }

    /// The pointer on one control that fills `area`.
    pub fn touch(&self, id: Id, area: Rect) -> Touch {
        let over = self.over(area);
        if over && self.pointer.pressed && self.held.get().is_none() {
            self.held.set(Some(id));
        }
        let mine = self.holds(id);
        let hover = over && (mine || self.held.get().is_none());
        let held = mine && !self.pointer.released;
        // The more it swelled, the more it bounces.
        let (response, damping) = if held { (0.255, 0.61) } else { (0.37, 0.6 - 0.22 * ramp(swell(area), 0.08, 0.19)) };
        let (pressed, lit) = (if held && over { 1.0 } else { 0.0 }, if hover { 1.0 } else { 0.0 });
        let (flex, gives) = self.pull(NEAR, id, 250, (pressed, pressed), response, damping);
        let wash = self.spring_within(NEAR, id, 251, (lit, lit), 0.2, 1.0);
        let clicked = mine && over && self.pointer.released;
        if clicked {
            self.clicked.set(area);
        }
        Touch { hover, held, clicked, flex, gives, wash, t: self.act(id, hover, self.pointer.at.is_some_and(|at| at.x >= area.x && at.x < area.right() && at.y >= area.y && at.y < area.bottom())) }
    }

    /// The box of a glass button under the pointer: it rises to it, swells in the hand, stretches along the way of a
    /// pointer that moves away with it as much as it narrows across that, and leans after it.
    pub fn give(&self, id: Id, touch: &Touch, r: Rect) -> Rect {
        // Parts 239 and 240: where it was taken hold of. 253 and 254: how far the pointer went from there.
        let drawn = [0, 1].map(|n: u8| {
            let at = self.pointer.at.map(|p| if n == 0 { p.x } else { p.y }).filter(|_| touch.held && !self.still);
            if let Some(at) = at {
                if self.pointer.pressed {
                    self.put(id, 239 + n, at);
                }
            }
            let (goal, pace) = at.map_or((0.0, (0.37, 0.5)), |at| (at - self.kept(id, 239 + n), (0.25, 0.65)));
            let (far, moving) = self.pull(LENGTH, id, 253 + n, (0.0, goal), pace.0, pace.1);
            GIVES.set(GIVES.get() || moving);
            far
        });
        let give = elasticity();
        let swell = give * swell(r);
        let size = 1.0 + 1.5 * touch.wash / r.w.max(r.h).max(1.0) + swell * touch.flex();
        let far = drawn[0].hypot(drawn[1]);
        if give == 0.0 || far < 0.01 {
            return Rect::around(r.center(), r.w * size, r.h * size);
        }
        let way = drawn.map(|d| d / far);
        let reach = (way[0].abs() * r.w + way[1].abs() * r.h) / 2.0;
        let limit = STRETCH[1] * give.min(1.3);
        let stretch = limit * (STRETCH[0] * swell * far * far / (limit * (far + reach).max(1.0))).tanh();
        // All of it where it is pulled along an axis, none along the diagonal.
        let longer = stretch * (way[0] * way[0] - way[1] * way[1]);
        let lean = stretch * (1.0 + swell) * (LEAN[0] + LEAN[1] * swell);
        Rect::around(r.center() + point(lean * way[0] * r.w, lean * way[1] * r.h), r.w * size * (1.0 + longer), r.h * size * (1.0 - longer))
    }

    /// The light under the pointer in a button that is painted on glass, `r` with this corner.
    pub fn shine(&self, id: Id, r: Rect, radius: f32) {
        if let Some(l) = self.light(id, r) {
            self.paint.glow_in(r, radius, l.at, 2.6 * l.reach, crate::ink::white(if self.white() { 0.5 } else { 0.9 } * l.glow));
        }
    }

    /// The hover animation of one icon among several on the same control: it plays when the pointer comes to its own
    /// `area`, not to the control.
    pub fn act_in(&self, id: Id, of: &Touch, area: Rect) -> f32 {
        // Asked, so that a move from one icon to the next is worth a frame.
        self.asked.borrow_mut().push(area);
        let on = self.pointer.at.is_some_and(|at| at.x >= area.x && at.x < area.right() && at.y >= area.y && at.y < area.bottom());
        self.act(id, of.hover && on, on)
    }

    /// Names a control that has no words of its own: the name comes up when the pointer rests on it.
    pub fn hint(&self, touch: &Touch, name: &str, area: Rect) {
        if self.hushed.get().is_some_and(|at| at != self.pointer.at) {
            self.hushed.set(None);
        }
        if touch.hover && self.hushed.get().is_none() && !self.flat.get() && !self.asleep.get() && !self.pointer.down {
            self.hints.borrow_mut()[0] = Some((name.to_string(), area));
        }
    }

    /// What lies under the pointer is changing: it is not named, then or after, until the pointer moves.
    /// Call it before the controls are drawn, in every frame it lasts.
    pub fn hush(&self) {
        self.hushed.set(Some(self.pointer.at));
        self.hints.borrow_mut()[0] = None;
    }

    /// The rect of the hint drawn in the last frame, if visible.
    pub fn hint_rect(&self) -> Option<Rect> {
        self.hint_rect.get()
    }

    /// Shows the name on a small pane of glass over everything else. Call it last in a frame.
    pub fn show_hint(&self) {
        self.show_hint_over(None);
    }

    /// Where a hint is shown, or will be.
    pub fn hinted(&self) -> Option<Rect> {
        self.hint_rect.get().or_else(|| self.hints.borrow()[0].as_ref().map(|h| h.1))
    }

    /// Same as [`Self::show_hint`], bending `under` when drawing on a transparent surface.
    pub fn show_hint_over(&self, under: Option<&render::glass::Canvas>) {
        let key = id("hint");
        let mut hints = self.hints.borrow_mut();
        let new = hints[0].take();
        let waited = self.kept(key, 0);
        let was = self.spring_now(key, 1);
        // At once when another one is still there.
        let ready = new.is_some() && (waited >= 0.42 || was > 0.3);
        self.put(key, 0, if new.is_some() { (waited + self.dt).min(1.0) } else { 0.0 });
        self.go_on(new.is_some() && !ready);
        if ready {
            hints[1] = new;
        }
        let seen = self.spring_from(key, 1, 0.0, if ready { 1.0 } else { 0.0 }, 0.16, 1.0).clamp(0.0, 1.0);
        let Some((name, area)) = hints[1].as_ref().filter(|_| seen > 0.004) else {
            self.hint_rect.set(None);
            return;
        };
        let room = self.board.bounds();
        let w = self.paint.width(name, 13.0, Weight::Medium) + 26.0;
        // Above it, or under it where there is no room. What stands in a column at the side of the screen has others there:
        // it is named beside that.
        let above = area.y - 38.0 > 4.0;
        let column = self.beside.get().filter(|(from, to)| area.x >= from - 1.0 && area.right() <= to + 1.0);
        let out = 10.0 + w / 2.0 - 5.0 * (1.0 - seen);
        let goal = match column {
            Some((from, to)) => if from + to < room.w { to + out } else { from - out },
            None => area.center().x.clamp(w / 2.0 + 6.0, (room.w - w / 2.0 - 6.0).max(w / 2.0 + 6.0)),
        };
        if was < 0.02 {
            self.put(key, 2, goal);
        }
        let x = self.spring(key, 2, goal, 0.26, 0.86);
        let y = if column.is_some() { self.spring(key, 3, area.center().y, if was < 0.02 { 0.001 } else { 0.26 }, 0.86) } else if above { area.y - 21.0 + 5.0 * (1.0 - seen) } else { area.bottom() + 21.0 - 5.0 * (1.0 - seen) };
        let r = Rect::around(point(x, y), w, 29.0);
        self.hint_rect.set(Some(r));
        let pane = Pane { look: Recipe::hint(self.tone()), opacity: seen, ..Pane::new(r, 14.5, self.tone()) };
        let _ = self.board.pane(&if let Some(under) = under { pane.over(under) } else { pane });
        self.paint.text(r, name, 13.0, Weight::Medium, Side::Middle, crate::ink::faded(self.ink.text, seen));
    }

    /// The button `id` in `r` opens a menu, and turns into it: `look` is its glass, if it is made of some, and `face`
    /// draws what is on it. True while it is that menu: it is not to be drawn then.
    pub fn turns(&self, id: Id, r: Rect, clicked: bool, look: Option<Recipe>, face: impl Fn(&Self, Rect) + 'static) -> bool {
        let gone = self.gone.borrow().iter().any(|&(gid, gr)| gid.map_or_else(|| same_place(gr, r), |gid| gid == id));
        if !gone && !clicked {
            return false;
        }
        let b = self.board.bounds();
        let inside = |a: Rect, p: Point| p.x >= a.x && p.x < a.right() && p.y >= a.y && p.y < a.bottom();
        // A partial cover (such as a scrolled page's header) hides a button that moved under it; a full-window cover
        // only blocks the pointer behind an open menu.
        let covered = self.covered.get().is_some_and(|c| c != b && inside(c, r.center()));
        let visible = inside(b, r.center()) && !covered;
        let mut all = self.sources.borrow_mut();
        let known = all.iter().position(|s| s.id == id);
        if let Some(i) = known {
            all.swap_remove(i);
        }
        all.push(Source { id, at: r, look, face: Rc::new(face), seen: self.frame, visible });
        gone && visible && known.is_some()
    }

    /// The button that stands at `r`, if it has told us of itself.
    pub fn source_id(&self, r: Rect) -> Option<Id> {
        self.sources.borrow().iter().find(|s| same_place(s.at, r)).map(|s| s.id)
    }

    /// Said in every frame by the menu that the button `id` (or the one in `r`) has become. Whether that button is known.
    pub fn is_menu(&self, id: Option<Id>, r: Rect) -> bool {
        self.gone.borrow_mut().push((id, r));
        self.sources.borrow().iter().any(|s| same_source(id, r, s))
    }

    /// Where that button is now (or was on the previous frame, before controls draw in this one).
    pub fn stands(&self, id: Option<Id>, r: Rect) -> Option<Rect> {
        self.sources.borrow().iter().find(|s| same_source(id, r, s)).map(|s| s.at)
    }

    /// Where that button stood in this frame, and whether it is visible there. None if it was not drawn.
    pub fn stands_now(&self, id: Option<Id>, r: Rect) -> Option<(Rect, bool)> {
        self.sources.borrow().iter().find(|s| s.seen == self.frame && same_source(id, r, s)).map(|s| (s.at, s.visible))
    }

    /// The glass of that button, and what draws its face.
    #[allow(clippy::type_complexity)]
    pub fn source(&self, id: Option<Id>, r: Rect) -> Option<(Option<Recipe>, Rc<dyn Fn(&Self, Rect)>)> {
        self.sources.borrow().iter().find(|s| same_source(id, r, s)).map(|s| (s.look, s.face.clone()))
    }

    /// This control has gone into the panel it opened. Coming back under a pointer that stayed there it does not play
    /// again, and lights up softly. To be said in every frame it is away.
    pub fn away(&self, id: Id) {
        let mut kept = self.kept.borrow_mut();
        for (part, spring) in [(250, Spring::at(0.0)), (251, Spring::at(0.0)), (252, Spring { x: 0.0, v: 1.0 })] {
            self.note((id, part));
            kept.insert((id, part), Kept { spring, seen: self.frame, put: false });
        }
    }

    /// The hover animation of an icon: played once each time the pointer arrives. `on`: it is there, even if something
    /// lies between, as a menu that is about to close.
    fn act(&self, id: Id, hover: bool, on: bool) -> f32 {
        if self.still || self.asleep.get() || !cfg!(test) && !render::style::icons_act() {
            return 0.0;
        }
        let mut kept = self.kept.borrow_mut();
        self.note((id, 252));
        // `x`: seconds played, negative while it waits for the pointer to leave. `v`: the pointer was there.
        let k = kept.entry((id, 252)).or_insert(Kept { spring: Spring::default(), seen: 0, put: false });
        k.seen = self.frame;
        let s = &mut k.spring;
        if hover && s.v == 0.0 && s.x <= 0.0 {
            s.x = f32::MIN_POSITIVE;
        }
        s.v = if on { 1.0 } else { 0.0 };
        if s.x <= 0.0 {
            return 0.0;
        }
        s.x += self.dt;
        if s.x >= pen::CYCLE {
            s.x = 0.0;
            return 0.0;
        }
        self.acting.set(true);
        s.x / pen::CYCLE
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Two icons on one button: only the one under the pointer moves, and going from it to the other starts that one.
    #[test]
    fn icons_on_one_button_move_one_at_a_time() {
        let mut ui = Ui::new(&Device::new().unwrap(), (64, 64), 1.0, true).unwrap();
        let (whole, one, two) = (Rect::new(0.0, 0.0, 60.0, 20.0), Rect::new(0.0, 0.0, 20.0, 20.0), Rect::new(20.0, 0.0, 20.0, 20.0));
        let mut at = |x: f32| {
            ui.pointer.at = Some(point(x, 5.0));
            ui.advance(0.01);
            let t = ui.touch(id("button"), whole);
            let acts = (ui.act_in(id("one"), &t, one) > 0.0, ui.act_in(id("two"), &t, two) > 0.0);
            (acts, ui.stirs(Some(point(30.0, 5.0))))
        };
        assert_eq!(at(50.0).0, (false, false), "on the button beside them");
        assert_eq!(at(10.0), ((true, false), true));
        for _ in 0..400 {
            at(10.0);
        }
        assert_eq!(at(10.0).0, (false, false), "once each time");
        assert_eq!(at(30.0).0, (false, true));
    }

    /// The light comes up where the pointer comes in, not from where it was last, asks for frames only while something
    /// moves, and goes out behind the pointer.
    #[test]
    fn the_light_in_the_glass_follows_and_goes_out() {
        let mut ui = Ui::new(&Device::new().unwrap(), (64, 64), 1.0, true).unwrap();
        let glass = Rect::new(10.0, 10.0, 40.0, 40.0);
        let run = |ui: &mut Ui, at: Option<Point>, frames: usize| {
            ui.pointer.at = at;
            let mut last = None;
            for _ in 0..frames {
                ui.advance(0.01);
                last = ui.light(id("glass"), glass);
            }
            (last, ui.moved())
        };
        let dark = |(light, moves): (Option<Light>, bool)| light.is_none() && !moves;
        assert!(dark(run(&mut ui, None, 1)));
        assert!(!ui.stirs(Some(point(5.0, 5.0))));
        let (first, moves) = run(&mut ui, Some(point(12.0, 14.0)), 1);
        let first = first.unwrap();
        assert!(first.glow > 0.0 && first.glow < 0.15 && moves && (first.at.x, first.at.y) == (12.0, 14.0), "{first:?}");
        let (there, moves) = run(&mut ui, Some(point(12.0, 14.0)), 200);
        let there = there.unwrap();
        assert!((there.glow - 0.35 * 0.42).abs() < 0.001 && !moves);
        // Pressed it flares, and is as before after.
        (ui.pointer.pressed, ui.pointer.down) = (true, true);
        run(&mut ui, there.at.into(), 1);
        ui.pointer.pressed = false;
        let held = run(&mut ui, there.at.into(), 100).0.unwrap();
        assert!((held.glow - 0.42).abs() < 0.001 && held.reach == there.reach, "{held:?}");
        ui.pointer.down = false;
        let after = run(&mut ui, there.at.into(), 12).0.unwrap();
        assert!(after.glow < 0.34 && after.glow > there.glow, "{after:?}");
        let (after, moves) = run(&mut ui, there.at.into(), 300);
        assert!(!moves && after.is_some_and(|l| l.glow == there.glow && l.reach == there.reach), "{after:?}");
        assert!(ui.stirs(Some(point(30.0, 30.0))) && !ui.stirs(Some(point(12.0, 14.0))));
        let at = run(&mut ui, Some(point(40.0, 14.0)), 3).0.unwrap().at;
        assert!(at.x > 12.0 && at.x < 40.0);
        assert!(run(&mut ui, None, 5).0.is_some());
        assert!(dark(run(&mut ui, None, 200)));
        assert!(run(&mut ui, Some(point(45.0, 45.0)), 1).0.unwrap().at.x == 45.0);
        ui.still = true;
        assert!(run(&mut ui, Some(point(45.0, 45.0)), 1).0.is_none());
    }

    /// A press whose release never came would keep every other control from lighting up.
    #[test]
    fn what_was_held_when_the_window_went_lights_nothing_out() {
        let mut ui = Ui::new(&Device::new().unwrap(), (64, 64), 1.0, true).unwrap();
        let (one, two) = (Rect::new(0.0, 0.0, 10.0, 10.0), Rect::new(20.0, 0.0, 10.0, 10.0));
        ui.pointer = Pointer { at: Some(point(5.0, 5.0)), down: true, pressed: true, ..Default::default() };
        ui.advance(0.01);
        ui.touch(id("one"), one);
        ui.pointer.pressed = false;
        ui.pointer.at = Some(point(25.0, 5.0));
        assert!(!ui.touch(id("two"), two).hover);
        ui.let_go();
        assert!(!ui.pointer.down);
        assert!(ui.touch(id("two"), two).hover);
    }

    /// How many frames follow at 100 a second once the pointer is on a control.
    fn frames(draw: impl Fn(&Ui, &Touch)) -> usize {
        let mut ui = Ui::new(&Device::new().unwrap(), (64, 64), 1.0, true).unwrap();
        let r = Rect::new(0.0, 0.0, 40.0, 40.0);
        let mut frame = |at| {
            ui.pointer.at = at;
            ui.advance(0.01);
            ui.begin();
            let t = ui.touch(id("one"), r);
            draw(&ui, &t);
            ui.end().unwrap()
        };
        assert!(!frame(None));
        let on = Some(point(5.0, 5.0));
        1 + (0..400).take_while(|_| frame(on)).count()
    }

    /// A dock shown from its picture for a while: an icon that a quick pointer lands on rises, and is not up at once.
    #[test]
    fn what_a_picture_stood_for_goes_on_from_where_it_was() {
        let mut ui = Ui::new(&Device::new().unwrap(), (64, 64), 1.0, true).unwrap();
        let r = Rect::new(0.0, 0.0, 40.0, 40.0);
        let draw = |ui: &Ui| ui.noted(|| ui.noted(|| ui.touch(id("app"), r).wash).0);
        let mut frame = |at, of: Option<&Moves>| {
            ui.pointer.at = at;
            ui.advance(0.01);
            ui.begin();
            let got = match of { Some(m) => { ui.keep_up(m); (0.0, Moves::default()) } None => draw(&ui) };
            ui.end().unwrap();
            got
        };
        let moves = frame(None, None).1;
        assert!(!moves.0.is_empty(), "those of a part within count too");
        for _ in 0..5 {
            frame(None, Some(&moves));
        }
        let on = Some(point(5.0, 5.0));
        let first = frame(on, None).0;
        assert!(first > 0.0 && first < 0.5, "{first}");
        assert!((0..60).map(|_| frame(on, None).0).last().unwrap() > 0.99);
    }

    #[test]
    fn a_row_asks_for_no_frames_of_an_icon_it_does_not_have() {
        let row = frames(|_, _| {});
        let icon = frames(|ui, t| ui.paint.icon(point(20.0, 20.0), pen::Icon::Gear, 16.0, ui.ink.text, t.t));
        // Lit up after some 0.3 s; the icon plays for all of its 0.62 s.
        assert!((20..=34).contains(&row), "{row}");
        assert!((60..=64).contains(&icon), "{icon}");
    }

    /// However far the pointer goes with it, a button in the hand stays about where and as large as it is.
    #[test]
    fn a_button_is_drawn_only_so_far() {
        for r in [Rect::new(300.0, 300.0, 36.0, 36.0), Rect::new(300.0, 300.0, 170.0, 60.0), Rect::new(300.0, 300.0, 26.0, 26.0)] {
            let mut ui = Ui::new(&Device::new().unwrap(), (64, 64), 1.0, true).unwrap();
            let me = id("pulled");
            // Held where it was taken, it swells already.
            let (mut now, mut held) = (r, r);
            for (n, at) in [r.center(), point(4000.0, r.center().y), point(-4000.0, 4000.0), point(r.center().x, -4000.0)].into_iter().enumerate() {
                (ui.pointer.at, ui.pointer.down, ui.pointer.pressed) = (Some(at), true, n == 0);
                for _ in 0..40 {
                    ui.advance(0.01);
                    ui.begin();
                    let t = ui.touch(me, r);
                    now = ui.give(me, &t, r);
                    ui.end().unwrap();
                    ui.pointer.pressed = false;
                    let away = (now.center() - r.center()).length();
                    assert!(n == 0 || away < 0.2 * r.w.max(70.0) && now.w < 1.16 * held.w && now.h < 1.16 * held.h, "{n}: {held:?} {now:?}");
                }
                held = if n == 0 { now } else { held };
            }
            assert!(now.center().y < r.center().y - 3.0, "{r:?} {now:?}");
        }
    }

    /// A click on a row that does not give under the press asks for no frames of that; on a button that does, it does.
    #[test]
    fn a_press_moves_only_what_gives() {
        let click = |gives: bool| {
            let mut ui = Ui::new(&Device::new().unwrap(), (64, 64), 1.0, true).unwrap();
            let mut frame = |n: usize| {
                ui.pointer.at = Some(point(5.0, 5.0));
                (ui.pointer.pressed, ui.pointer.down, ui.pointer.released) = (n == 60, (60..70).contains(&n), n == 70);
                ui.advance(0.01);
                ui.begin();
                let t = ui.touch(id("one"), Rect::new(0.0, 0.0, 40.0, 40.0));
                if gives {
                    assert!(t.flex() < 1.2);
                }
                ui.end().unwrap()
            };
            (0..400).filter(|n| frame(*n) && *n >= 60).count()
        };
        assert_eq!(click(false), 0, "lit up already");
        assert!(click(true) > 40);
    }

    /// The Start button, back from the panel it became, under a pointer that never left: its icon has settled and stays so.
    #[test]
    fn a_button_that_comes_back_does_not_play_again() {
        for covered in [false, true] {
            let mut ui = Ui::new(&Device::new().unwrap(), (64, 64), 1.0, true).unwrap();
            let r = Rect::new(0.0, 0.0, 40.0, 40.0);
            let mut frame = |at: Option<Point>, away: bool| {
                ui.pointer.at = at;
                ui.advance(0.01);
                ui.begin();
                ui.covered.set((covered && away).then_some(r));
                let t = if away && !covered { ui.away(id("start")); Touch::default() } else { ui.touch(id("start"), r) };
                ui.end().unwrap();
                (t.t, t.wash)
            };
            let on = Some(point(5.0, 5.0));
            frame(None, false);
            // Pressed while its icon still played.
            assert!((0..10).map(|_| frame(on, false).0).last().unwrap() > 0.0);
            (0..if covered { 80 } else { 300 }).for_each(|_| _ = frame(on, true));
            let back: Vec<_> = (0..80).map(|_| frame(on, false)).collect();
            assert!(back.iter().all(|t| t.0 == 0.0), "{covered}: plays again");
            assert!(back[0].1 < 0.5 && back[79].1 > 0.99, "{covered}: lights up softly, {:?}", back[0]);
            // It plays when the pointer really comes.
            frame(None, false);
            assert!(frame(on, false).0 > 0.0);
        }
    }

    #[test]
    fn what_plays_is_at_rest_for_a_part_that_does_not_draw_it() {
        let mut ui = Ui::new(&Device::new().unwrap(), (64, 64), 1.0, true).unwrap();
        ui.pointer.at = Some(point(5.0, 5.0));
        ui.advance(0.01);
        ui.begin();
        let t = ui.touch(id("one"), Rect::new(0.0, 0.0, 40.0, 40.0));
        assert!(ui.rests(|| {}).1);
        assert!(!ui.rests(|| ui.paint.icon(point(20.0, 20.0), pen::Icon::Gear, 16.0, ui.ink.text, t.t)).1);
        assert!(ui.rests(|| {}).1);
        // What came before is not forgotten.
        assert!(ui.end().unwrap());
    }

    /// In a mirror a plate changes sides, words and pictures change sides and stay readable, glass goes along, and what
    /// was kept of a frame or drawn into a picture comes out where it was.
    #[test]
    fn a_mirrored_window_is_turned_but_can_be_read() {
        const W: usize = 400;
        let mut ui = Ui::new(&Device::new().unwrap(), (W as u32, 80), 1.0, true).unwrap();
        let red: Vec<u8> = (0..32 * 32).flat_map(|i| if i % 32 < 16 { [0, 0, 255, 255] } else { [255, 0, 0, 255] }).collect();
        let picture = ui.paint.picture(32, 32, &red).unwrap();
        let mut shot = |on: bool, draw: &dyn Fn(&Ui)| {
            ui.mirror(on);
            ui.advance(0.01);
            ui.begin();
            draw(&ui);
            ui.end().unwrap();
            ui.board.read().unwrap()
        };
        let sum = |px: &[u8], x: usize, y: usize| px[(y * W + x) * 4..][..4].to_vec();
        let turned = |a: &[u8], b: &[u8]| {
            let off = (0..80).flat_map(|y| (0..W).map(move |x| (x, y))).map(|(x, y)| sum(a, x, y).iter().zip(sum(b, W - 1 - x, y)).map(|(a, b)| a.abs_diff(b)).max().unwrap()).max().unwrap();
            println!("off by {off}");
            off <= 2
        };
        let plate = |ui: &Ui| ui.paint.plate(Rect::new(20.0, 10.0, 90.0, 40.0), 0.0, [1.0, 0.4, 0.2, 1.0]);
        assert!(turned(&shot(false, &plate), &shot(true, &plate)));
        // Words in a room of 100 at the left are at the right end of the window, letter for letter.
        let words = |x: f32, side: Side| move |ui: &Ui| ui.paint.own(Rect::new(x, 10.0, 100.0, 30.0), "Files 27", 14.0, Weight::Medium, side, [1.0; 4]);
        assert!(shot(true, &words(20.0, Side::Left)) == shot(false, &words(280.0, Side::Right)));
        let image = |x: f32| {
            let picture = picture.clone();
            move |ui: &Ui| ui.paint.image(Rect::new(x, 10.0, 32.0, 32.0), &picture, 1.0)
        };
        assert!(shot(true, &image(20.0)) == shot(false, &image(348.0)));
        let kept = |ui: &Ui| {
            plate(ui);
            let print = ui.board.keep(Rect::new(10.0, 0.0, 110.0, 60.0)).unwrap();
            ui.paint.plate(ui.board.bounds(), 0.0, [0.0, 0.0, 0.0, 1.0]);
            ui.board.again(&print);
        };
        assert!(turned(&shot(false, &kept), &shot(true, &kept)));
        ui.mirror(true);
        assert_eq!((ui.across(20.0), ui.across(ui.across(20.0))), (380.0, 20.0));
        ui.mirror(false);
        assert_eq!(ui.across(20.0), 20.0);
    }
}

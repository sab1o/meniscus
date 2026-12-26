//! The pointer, the springs behind every control, and the board they are drawn on.

use crate::ink::Ink;
use crate::paint::{Paint, Side, Weight};
use crate::pen;
use render::Device;
use render::glass::board::{Board, Pane};
use render::glass::geometry::{Point, Rect, point};
use render::glass::recipe::{Recipe, Tone};
use render::glass::spring::{FINE, LENGTH, Spring};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};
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

pub struct Ui {
    pub board: Board,
    pub paint: Paint,
    pub ink: Ink,
    pub pointer: Pointer,
    /// Changes at once instead of moving: the user's own "Reduce motion".
    pub still: bool,
    /// What an upper layer covers: the controls drawn now do not feel the pointer there.
    pub covered: Cell<Option<Rect>>,
    /// All that asked whether the pointer is on it in this frame.
    asked: RefCell<Vec<Rect>>,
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
    /// The name of what the pointer is on, and the one shown last.
    hints: RefCell<[Option<(String, Rect)>; 2]>,
    hint_rect: Cell<Option<Rect>>,
    /// Where the pointer was while what lies under it turned: no names until it moves from there.
    hushed: Cell<Option<Option<Point>>>,
    frame: u64,
    /// See [`Ui::hold`].
    held_on: Cell<bool>,
    /// The values asked for since [`Ui::noted`] began.
    notes: RefCell<Option<Vec<(Id, u8)>>>,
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
            pointer: Pointer::default(),
            still: false,
            covered: Cell::new(None),
            asked: RefCell::default(),
            asleep: Cell::new(false),
            flat: Cell::new(false),
            kept: RefCell::default(),
            held: Cell::new(None),
            clicked: Cell::new(Rect::default()),
            menued: Cell::new(false),
            hints: RefCell::default(),
            hint_rect: Cell::new(None),
            hushed: Cell::new(None),
            frame: 0,
            held_on: Cell::new(false),
            notes: RefCell::new(None),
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
        self.asked.get_mut().clear();
        self.paint.turn();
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
        self.ink.tone != Tone::Page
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

    /// Puts a value somewhere, from where the next frames move it.
    pub fn put(&self, id: Id, part: u8, x: f32) {
        self.kept.borrow_mut().insert((id, part), Kept { spring: Spring::at(x), seen: self.frame, put: true });
    }

    fn feels(&self, at: Point, area: Rect) -> bool {
        let inside = |r: Rect| at.x >= r.x && at.x < r.right() && at.y >= r.y && at.y < r.bottom();
        inside(area) && !self.covered.get().is_some_and(inside)
    }

    /// Whether a move of the pointer changes anything that was drawn: it came onto something or
    /// left it. Nothing is, while no button is held, that follows it any other way.
    pub fn stirs(&self, to: Option<Point>) -> bool {
        let from = self.pointer.at;
        let on = |p: Option<Point>, r: &Rect| p.is_some_and(|p| p.x >= r.x && p.x < r.right() && p.y >= r.y && p.y < r.bottom());
        self.pointer.down || self.asked.borrow().iter().any(|r| on(from, r) != on(to, r))
    }

    /// Whether the pointer is on `area` and on nothing above it.
    pub fn over(&self, area: Rect) -> bool {
        self.asked.borrow_mut().push(area);
        !self.asleep.get() && self.pointer.at.is_some_and(|p| self.feels(p, area))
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
        let (response, damping) = if held { (0.24, 0.8) } else { (0.42, 0.5) };
        let (pressed, lit) = (if held && over { 1.0 } else { 0.0 }, if hover { 1.0 } else { 0.0 });
        let (flex, gives) = self.pull(NEAR, id, 250, (pressed, pressed), response, damping);
        let wash = self.spring_within(NEAR, id, 251, (lit, lit), 0.2, 1.0);
        let clicked = mine && over && self.pointer.released;
        if clicked {
            self.clicked.set(area);
        }
        Touch { hover, held, clicked, flex, gives, wash, t: self.act(id, hover, self.pointer.at.is_some_and(|at| at.x >= area.x && at.x < area.right() && at.y >= area.y && at.y < area.bottom())) }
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
        // Above it, or under it where there is no room.
        let above = area.y - 38.0 > 4.0;
        let goal = area.center().x.clamp(w / 2.0 + 6.0, (room.w - w / 2.0 - 6.0).max(w / 2.0 + 6.0));
        if was < 0.02 {
            self.put(key, 2, goal);
        }
        let x = self.spring(key, 2, goal, 0.26, 0.86);
        let y = if above { area.y - 21.0 + 5.0 * (1.0 - seen) } else { area.bottom() + 21.0 - 5.0 * (1.0 - seen) };
        let r = Rect::around(point(x, y), w, 29.0);
        self.hint_rect.set(Some(r));
        let pane = Pane { look: Recipe::hint(self.tone()), opacity: seen, ..Pane::new(r, 14.5, self.tone()) };
        let _ = self.board.pane(&if let Some(under) = under { pane.over(under) } else { pane });
        self.paint.text(r, name, 13.0, Weight::Medium, Side::Middle, crate::ink::faded(self.ink.text, seen));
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
}

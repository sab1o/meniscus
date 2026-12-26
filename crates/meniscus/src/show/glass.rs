//! The glass both windows have: the name at the top left, the buttons of the window, a few words that come and go,
//! and how all of it fades.

use super::{State, Win};
use render::glass::board::Pane;
use render::glass::recipe::Recipe;
use std::time::{Duration, Instant};
use ui::controls::bar;
use ui::ink::faded;
use ui::{Icon, Id, Rect, Side, Ui, Weight, id, point};

/// How long a few words stay, such as "Copied".
const SAID: f32 = 1.4;

/// The window's buttons, at the top right.
pub fn buttons(room: f32) -> Rect {
    Rect::new(room - 14.0 - 126.0, 9.0, 126.0, 40.0)
}

/// The widest the name may be beside them.
pub fn title_most(room: f32) -> f32 {
    buttons(room).x - 14.0 - 14.0
}

/// The name, and in small what there is to say of it. Gives where it is.
pub fn head(ui: &Ui, title: &str, place: &str) -> Rect {
    if title.is_empty() && place.is_empty() {
        return Rect::default();
    }
    let most = title_most(ui.board.bounds().w);
    let wide = (ui.paint.width(title, 15.0, Weight::Bold).max(ui.paint.width(place, 12.5, Weight::Medium)) + 38.0).min(most);
    let wide = ui.spring(id("view-title"), 0, wide, 0.3, 0.9);
    let head = Rect::new(14.0, 9.0, wide, 48.0);
    let _ = ui.board.pane(&Pane { look: Recipe::bright(48.0, ui.tone(), true), ..Pane::new(head, 24.0, ui.tone()) });
    ui.paint.text(Rect::new(head.x + 19.0, head.y + 6.0, head.w - 36.0, 20.0), title, 15.0, Weight::Bold, Side::Left, ui.ink.text);
    ui.paint.text(Rect::new(head.x + 19.0, head.y + 25.0, head.w - 36.0, 17.0), place, 12.5, Weight::Medium, Side::Left, ui.ink.second);
    head
}

/// The buttons of the window. Gives where they are, and the one that was clicked.
pub fn window(ui: &Ui, win: &State) -> (Rect, Option<Win>) {
    let r = buttons(ui.board.bounds().w);
    let icons = [Icon::Min, if win.maximized { Icon::Restore } else { Icon::Max }, Icon::Close];
    let clicked = bar(ui, "window", r, &icons, Some(Icon::Close)).map(|i| match i {
        Icon::Min => Win::Min,
        Icon::Close => Win::Close,
        _ => Win::Max,
    });
    (r, clicked)
}

/// How much of the glass is there: it comes quickly and goes gently.
pub fn seen(ui: &Ui, key: Id, awake: bool) -> f32 {
    let goal = if awake { 1.0 } else { 0.0 };
    ui.spring_from(key, 0, 1.0, goal, if awake { 0.15 } else { 0.36 }, 1.0).clamp(0.0, 1.0)
}

/// Draws all that lies over a picture, `seen` so far. It fades as one: the picture alone is laid back over it, as far
/// as it is gone. Nothing moves, and no glass is left behind.
pub fn over<T>(page: &mut T, ui: impl Fn(&T) -> &Ui, seen: f32, draw: impl FnOnce(&mut T)) {
    if seen == 0.0 {
        // As if it were drawn, so that nothing comes in anew when it is back.
        return ui(page).hold();
    }
    let bare = if seen < 1.0 { ui(page).board.keep(ui(page).board.bounds()).ok() } else { None };
    draw(page);
    if let Some(bare) = bare {
        ui(page).board.again_at(&bare, 1.0 - seen);
    }
}

/// A few words for a moment.
pub struct Note {
    words: String,
    since: Instant,
    /// It says that something was done, not why something was not.
    done: bool,
    /// What stood there when this came, and how many came before without a pause.
    was: Option<(String, bool)>,
    nth: u32,
}

impl Note {
    pub fn new(words: &str, done: bool) -> Self {
        Self { words: words.into(), since: Instant::now(), done, was: None, nth: 0 }
    }

    /// Says it in place of what `on` says, which turns into it.
    pub fn say(on: &mut Option<Self>, words: &str, done: bool) {
        let mut new = Self::new(words, done);
        if let Some(old) = on.take() {
            // The same once more only stays longer.
            let same = old.words == words && old.done == done;
            (new.nth, new.was) = if same { (old.nth, old.was) } else { (old.nth + 1, Some((old.words, old.done))) };
        }
        *on = Some(new);
    }

    fn on(&self) -> bool {
        self.since.elapsed().as_secs_f32() < SAID
    }

    /// It says why something was not done, which has to be read.
    pub fn holds(&self) -> bool {
        !self.done && self.on()
    }

    pub fn due(&self) -> Option<Duration> {
        Some(Duration::from_secs_f32(SAID).saturating_sub(self.since.elapsed())).filter(|d| !d.is_zero())
    }

    /// On glass around the height `y`. False once it is gone.
    pub fn draw(&self, ui: &Ui, y: f32) -> bool {
        let on = self.on();
        let k = ui.spring_from(id("view-said"), 0, 0.0, if on { 1.0 } else { 0.0 }, if on { 0.28 } else { 0.34 }, 1.0).clamp(0.0, 1.0);
        if !on && k < 0.02 {
            return false;
        }
        let wide = |words: &str, done: bool| ui.paint.width(words, 15.0, Weight::Bold) + if done { 28.0 } else { 0.0 } + 40.0;
        let own = wide(&self.words, self.done);
        let (w, turned) = if self.was.is_some() {
            (ui.spring(id("view-said"), 1, own, 0.3, 0.9), ui.spring_from(id(("view-said", self.nth)), 0, 0.0, 1.0, 0.26, 1.0).clamp(0.0, 1.0))
        } else {
            ui.put(id("view-said"), 1, own);
            (own, 1.0)
        };
        let r = Rect::around(point(ui.board.bounds().center().x, y + 8.0 * (1.0 - k)), w, 42.0);
        let _ = ui.board.pane(&Pane { look: Recipe::pill(r.h, ui.tone()), opacity: k, ..Pane::new(r, r.h / 2.0, ui.tone()) });
        // The old words are gone before the new ones are there: two never lie over each other in full.
        let (come, go) = (((turned - 0.35) / 0.65).clamp(0.0, 1.0), 1.0 - (turned / 0.55).min(1.0));
        let put = |words: &str, done: bool, seen: f32| {
            let tick = if done { 28.0 } else { 0.0 };
            ui.paint.text(Rect::new(r.x + 20.0 + tick, r.y, wide(words, done) - 36.0 - tick, r.h), words, 15.0, Weight::Bold, Side::Left, faded(ui.ink.text, k * seen));
        };
        let ticked = |done: bool| if done { 1.0 } else { 0.0 };
        let before = self.was.as_ref().map_or(self.done, |w| w.1);
        // The tick of both is one and stays.
        let tick = ticked(before) + (ticked(self.done) - ticked(before)) * turned;
        if tick > 0.0 {
            ui.paint.icon(point(r.x + 27.0, r.center().y), Icon::Check, 16.0, faded(ui.ink.accent, k * tick), 0.0);
        }
        // The glass is on its way to its new width: nothing stands out of it meanwhile.
        ui.paint.clipped(Rect { x: r.x + 10.0, w: r.w - 20.0, ..r }, || {
            if let Some((words, done)) = self.was.as_ref().filter(|_| go > 0.0) {
                put(words, *done, go);
            }
            put(&self.words, self.done, come);
        });
        true
    }
}

//! The windows of an app, shown above its place in the dock while the pointer rests there. They are
//! photographed again every little while, for as long as they are looked at.

use crate::media::{self, Do, Keys};
use crate::photos::{self, Mail, Ready};
use crate::scene::Entry;
use crate::switcher::{Win, layout, photo};
use render::glass::board::Pane;
use render::glass::morph::Layer;
use render::glass::Canvas;
use shelldata::apps;
use std::cell::Cell;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};
use switcher::activate;
use ui::ink::faded;
use ui::{Icon, Rect, Side, Ui, Weight, id, point};
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::Graphics::Dwm::{DWMWA_CLOAKED, DwmGetWindowAttribute};
use windows::Win32::UI::WindowsAndMessaging::{GetWindowTextW, IsWindowVisible, PostMessageW, WM_CLOSE};
use windows_core::Result;

const HIGH: f32 = 128.0;
const FOOT: f32 = 34.0;
const RIM: f32 = 10.0;
const ROUND: f32 = 34.0;
/// The line with what can be done to what the app plays, and how far its buttons are from each other.
const LINE: f32 = 32.0;
const STEP: f32 = 46.0;
/// So long after a button was pressed a player may still tell what was before.
const LATE: Duration = Duration::from_millis(500);
/// How long the pointer rests on an app before its windows show, and how long they wait for it to
/// come back.
const WAIT: f32 = 0.22;
const GRACE: f32 = 0.16;
/// How long a window that was told to close is watched in each frame. One that asks first may take longer.
const WATCHED: Duration = Duration::from_secs(3);

pub struct Peek {
    /// The window that gets the photos, and the message they come with.
    to: isize,
    msg: u32,
    app: Option<usize>,
    /// Shown, or on its way out.
    wins: Vec<Win>,
    send: Sender<Mail>,
    get: Receiver<Mail>,
    turn: u64,
    /// Seconds the pointer has been on another app than the one shown, or on none.
    waited: f32,
    /// Told to close, and when. They stay until they are gone.
    shutting: Vec<(isize, Instant)>,
    /// Closed, and where on the screen their cards fade.
    going: Vec<(Win, Rect)>,
    /// Where the middle of the pane stays while windows are closed from it: the next one's cross comes to lie
    /// under the pointer.
    hold: Option<f32>,
    room: f32,
    size: (f32, f32),
    /// How high the windows are, without the line under them.
    high: f32,
    path: String,
    keys: Option<Keys>,
    pressed: Option<Instant>,
    place: Rect,
    carried: Option<(Canvas, Layer)>,
    seen: f32,
    swell: f32,
    /// It hangs below a dock at the top of the screen.
    hangs: bool,
    act: Cell<Option<Act>>,
    /// The app under the pointer, and the one that was clicked: that one shows none until the
    /// pointer has been elsewhere.
    on: Option<usize>,
    clicked: Option<usize>,
}

#[derive(Clone, Copy)]
enum Act {
    Show(isize),
    Close(isize),
    Play(Do),
}

impl Peek {
    pub fn new(to: isize, msg: u32) -> Self {
        let (send, get) = channel();
        Self {
            to,
            msg,
            app: None,
            wins: Vec::new(),
            send,
            get,
            turn: 0,
            waited: 0.0,
            shutting: Vec::new(),
            going: Vec::new(),
            hold: None,
            room: 0.0,
            size: (0.0, 0.0),
            high: 0.0,
            path: String::new(),
            keys: None,
            pressed: None,
            place: Rect::new(0.0, 0.0, 0.0, 0.0),
            carried: None,
            seen: 0.0,
            swell: 0.0,
            hangs: false,
            act: Cell::new(None),
            on: None,
            clicked: None,
        }
    }

    pub fn shown(&self) -> bool {
        self.app.is_some() || self.seen > 0.004
    }

    pub fn place(&self) -> Rect {
        self.place
    }

    /// Gone at once: the dock it stood over is off the screen.
    pub fn gone(&mut self) {
        self.hide();
        self.seen = 0.0;
    }

    /// Gone, for a click or another panel.
    pub fn hide(&mut self) {
        (self.app, self.waited, self.clicked) = (None, 0.0, self.on);
    }

    pub fn ready(&mut self, ui: &Ui) {
        while let Ok((turn, ready)) = self.get.try_recv() {
            if let Ready::Shot(hwnd, i) = ready
                && turn == self.turn
                && let Some(w) = self.wins.iter_mut().find(|w| w.hwnd == hwnd)
            {
                w.shot = ui.paint.picture(i.width, i.height, &i.bgra).ok();
            }
        }
        if let Some(keys) = media::keys_of(self.turn)
            && self.pressed.is_none_or(|at| at.elapsed() > LATE)
        {
            self.plays(keys);
        }
    }

    /// What the app plays can be told this.
    pub fn plays(&mut self, keys: Option<Keys>) {
        self.keys = keys;
        self.size.1 = self.high + if keys.is_some() { LINE } else { 0.0 };
    }

    /// Takes the photos again, and asks what plays. False while nothing is shown.
    pub fn again(&mut self) -> bool {
        if self.app.is_some() {
            if self.to != 0 {
                self.sweep();
            }
            for w in &mut self.wins {
                // A player has the name of the song there.
                if let Some(title) = title(w.hwnd) {
                    w.title = title;
                }
                photos::shoot(w.hwnd, self.turn, self.send.clone(), self.to, self.msg);
            }
            // Only a real window can be told.
            if self.to != 0 {
                media::of(media::Whose { wins: self.wins.iter().map(|w| w.hwnd).collect(), path: self.path.clone(), to: self.to, msg: self.msg, turn: self.turn });
            }
        }
        self.app.is_some()
    }

    /// This many made-up windows, for the shots.
    pub fn film(&mut self, many: isize) {
        self.wins = (1..=many).map(|n| Win { hwnd: -n, title: format!("Window {n}"), key: String::new(), aspect: 1.2 + 0.2 * n as f32, shot: None }).collect();
        self.size = self.cards().1;
        self.high = self.size.1;
    }

    /// Where the cross of the window `i` is, for the shots.
    pub fn cross(&self, i: usize) -> ui::Point {
        let (cards, (w, _)) = self.cards();
        let card = cards[i].shifted(self.place.center().x - w / 2.0, self.place.y);
        point(card.right() - RIM - 13.0, card.y + RIM + 13.0)
    }

    /// Takes out the windows that are not there anymore.
    fn sweep(&mut self) {
        while let Some(i) = self.wins.iter().position(|w| !there(w.hwnd)) {
            if !self.closed(i) {
                return;
            }
        }
    }

    /// The window `i` is gone: its card fades and the others close up. False once none is left.
    pub fn closed(&mut self, i: usize) -> bool {
        if self.wins.len() < 2 {
            self.hide();
            return false;
        }
        let middle = self.place.center().x;
        let (cards, (w, _)) = self.cards();
        let was = cards[i].shifted(middle - w / 2.0, self.place.y);
        let win = self.wins.remove(i);
        self.size = self.cards().1;
        self.high = self.size.1;
        let (cards, (w, _)) = self.cards();
        self.hold = Some(was.right() - cards[i.min(cards.len() - 1)].right() + w / 2.0);
        self.going.push((win, was));
        true
    }

    fn cards(&self) -> (Vec<Rect>, (f32, f32)) {
        let aspects: Vec<f32> = self.wins.iter().map(|w| w.aspect).collect();
        layout(&aspects, (self.room, 700.0), HIGH, FOOT)
    }

    fn read(&mut self, app: &Entry, room: f32) {
        self.turn += 1;
        self.shutting.clear();
        self.going.clear();
        (self.hold, self.room) = (None, room);
        self.wins = apps::windows_of(&apps::open_windows(), &app.path)
            .map(|h| Win { hwnd: h, title: title(h).unwrap_or_else(|| app.name.clone()), key: String::new(), aspect: photos::aspect(HWND(h as _)), shot: None })
            .collect();
        self.size = self.cards().1;
        (self.high, self.keys, self.pressed) = (self.size.1, None, None);
        self.path.clone_from(&app.path);
        self.again();
    }

    /// Before anything of the frame is drawn. `on`: the app under the pointer and the middle of its
    /// place; `floor`: where the pane ends.
    pub fn step(&mut self, ui: &mut Ui, apps: &[Entry], on: Option<(usize, f32)>, floor: f32, quiet: bool, dock: &crate::dock::Dock) -> Result<()> {
        self.on = on.map(|o| o.0);
        if self.on != self.clicked {
            self.clicked = None;
        }
        // An app that is not pinned leaves the dock with its last window.
        if let Some(i) = self.app.filter(|i| apps.get(*i).is_none_or(|a| a.path != self.path)) {
            self.app = apps.iter().position(|a| a.path == self.path);
            if self.app != Some(i) {
                self.waited = 0.0;
            }
        }
        if !self.shutting.is_empty() {
            self.shutting.retain(|s| s.1.elapsed() < WATCHED && there(s.0));
            self.sweep();
            ui.go_on(true);
        }
        let quiet = quiet || self.clicked.is_some();
        let bounds = ui.board.bounds();
        let open = |i: usize| apps.get(i).is_some_and(|a| a.running);
        // The way from the icon up to the pane belongs to both.
        let way = match dock.edge {
            1 => Rect::new(self.place.x - 20.0, self.place.y, self.place.w + 20.0, self.place.h),
            2 => Rect::new(self.place.x, self.place.y, self.place.w + 20.0, self.place.h),
            crate::dock::TOP => Rect::new(self.place.x, self.place.y - 40.0, self.place.w, self.place.h + 40.0),
            _ => Rect::new(self.place.x, self.place.y, self.place.w, self.place.h + 40.0),
        };
        let near = self.app.is_some() && ui.over(way);
        let want = if quiet { None } else { on.map(|o| o.0).filter(|i| open(*i)).or(self.app.filter(|_| on.is_none() && near)) };
        if quiet {
            self.app = None;
        }
        if want == self.app {
            self.waited = 0.0;
        } else {
            self.waited += ui.dt();
            ui.go_on(true);
            let due = match (self.app, want) {
                (Some(_), Some(_)) => 0.05,
                (_, None) => GRACE,
                _ => WAIT,
            };
            if self.waited >= due {
                (self.app, self.waited) = (want, 0.0);
                if let Some(app) = want.and_then(|i| apps.get(i)) {
                    self.read(app, if crate::dock::lies(dock.edge) { bounds.w * 0.9 } else { (bounds.w - dock.apps.w - 48.0).max(180.0) });
                    if self.wins.is_empty() {
                        // Nothing to show: it is not asked for again until the pointer has left.
                        (self.app, self.clicked) = (None, self.on);
                    }
                }
            }
        }
        let goal = if self.app.is_some() { 1.0 } else { 0.0 };
        let key = id("peek");
        if goal == 0.0 && self.seen < 0.004 {
            self.seen = 0.0;
            self.carried = None;
            self.wins.clear();
            self.going.clear();
            self.shutting.clear();
            return Ok(());
        }
        let fresh = self.seen == 0.0;
        self.seen = ui.spring_from(key, 0, 0.0, goal, if goal > 0.0 { 0.18 } else { 0.2 }, 1.0).clamp(0.0, 1.0);
        self.swell = ui.spring_from(key, 1, 0.0, goal, if goal > 0.0 { 0.36 } else { 0.3 }, if goal > 0.0 { 0.74 } else { 1.0 });
        let on = on.filter(|o| Some(o.0) == self.app);
        if on.is_some() {
            self.hold = None;
        }
        let x = on.map(|o| o.1).or(self.hold).unwrap_or(ui.spring_now(key, 2));
        let x = x.clamp(12.0 + self.size.0 / 2.0, (bounds.w - 12.0 - self.size.0 / 2.0).max(12.0 + self.size.0 / 2.0));
        if fresh {
            ui.put(key, 2, x);
            ui.put(key, 3, self.size.0);
            ui.put(key, 4, self.size.1);
        }
        let x = ui.spring(key, 2, x, 0.34, 0.8);
        let (w, h) = (ui.spring(key, 3, self.size.0, 0.34, 0.8), ui.spring(key, 4, self.size.1, 0.34, 0.8));
        self.hangs = dock.edge == crate::dock::TOP;
        self.place = if !crate::dock::lies(dock.edge) {
            let x = if dock.edge == 1 { dock.apps.right() + 14.0 } else { dock.apps.x - w - 14.0 };
            let cy = self.app.map_or(self.place.center().y, |i| dock.cell(i).center().y);
            Rect::new(x, (cy - h / 2.0).clamp(12.0, (bounds.h - h - 12.0).max(12.0)), w, h)
        } else { Rect::new(x - w / 2.0, if self.hangs { floor } else { floor - h }, w, h) };

        let rest = goal == 1.0 && (self.seen - 1.0).abs() < 0.004 && (self.swell - 1.0).abs() < 0.002 && (w - self.size.0).abs() + (h - self.size.1).abs() < 0.1;
        self.carried = None;
        if rest {
            return Ok(());
        }
        let r = self.box_now();
        let k = r.w / self.place.w;
        let at = ui.pointer.at;
        ui.pointer.at = at.map(|p| point((p.x - r.x) / k, (p.y - r.y) / k));
        ui.flat.set(true);
        ui.asleep.set(self.app.is_none());
        let (dev, ctx, s) = (ui.board.device().clone(), ui.board.ctx.clone(), ui.board.scale);
        let px = |v: f32| (v * s).ceil().max(1.0) as u32;
        let canvas = Canvas::draw(&dev, &ctx, px(w), px(h), |_| {
            self.contents(ui, Rect::new(0.0, 0.0, w, h));
            Ok(())
        });
        ui.flat.set(false);
        ui.asleep.set(false);
        ui.pointer.at = at;
        self.carried = Some((canvas?, Layer { origin: point(r.x, r.y), scale: point(k, k), opacity: 1.0, blur: 7.0 * (1.0 - self.seen) }));
        Ok(())
    }

    /// It grows up out of the dock.
    fn box_now(&self) -> Rect {
        let k = 0.84 + 0.16 * self.swell;
        let (w, h) = (self.place.w * k, self.place.h * k);
        Rect::new(self.place.center().x - w / 2.0, if self.hangs { self.place.y } else { self.place.bottom() - h }, w, h)
    }

    pub fn draw(&mut self, ui: &Ui, wall: &Canvas) -> Result<()> {
        if !self.shown() || self.wins.is_empty() {
            return Ok(());
        }
        let r = self.box_now();
        let mut pane = Pane { opacity: self.seen, ..Pane::new(r, ROUND * r.w / self.place.w.max(1.0), ui.tone()) };
        pane.faces[1] = self.carried.as_ref().map(|(c, l)| (c, *l));
        ui.board.pane(&pane.over(wall))?;
        if self.carried.is_none() {
            self.contents(ui, self.place);
        }
        match self.act.take() {
            Some(Act::Show(h)) => {
                activate::activate(HWND(h as _));
                self.hide();
            }
            Some(Act::Close(h)) => {
                // SAFETY: a post to a window that may be gone. It closes as with its own button.
                let _ = unsafe { PostMessageW(Some(HWND(h as _)), WM_CLOSE, WPARAM(0), LPARAM(0)) };
                self.shutting.push((h, Instant::now()));
                ui.go_on(true);
            }
            Some(Act::Play(what)) => {
                media::act_on(self.turn, what);
                self.pressed = Some(Instant::now());
                // At once, whenever the player says so itself.
                if let (Do::Toggle, Some(k)) = (what, &mut self.keys) {
                    k.on = !k.on;
                }
                ui.go_on(true);
            }
            None => {}
        }
        Ok(())
    }

    fn contents(&self, ui: &Ui, r: Rect) {
        let (cards, size) = self.cards();
        let shift = r.center().x - self.place.center().x;
        ui.paint.clipped(r, || {
            for (win, card) in &self.going {
                let key = id(("peek-win", win.hwnd));
                let seen = ui.spring_from(key, 7, 1.0, 0.0, 0.2, 1.0).clamp(0.0, 1.0);
                if seen > 0.01 {
                    let card = card.shifted(shift, r.y - self.place.y).grown(-10.0 * (1.0 - seen));
                    ui.paint.rounded(card, 22.0, seen, || photo(ui, win.shot.as_ref(), None, Rect { h: card.h - 2.0 * RIM - FOOT + 4.0, ..card.grown(-RIM) }, key));
                }
            }
            for (win, card) in self.wins.iter().zip(cards) {
                let key = id(("peek-win", win.hwnd));
                // From the middle of the pane, which is on its way as well.
                let x = ui.spring(id(("peek-at", win.hwnd, self.turn)), 0, card.x - size.0 / 2.0, 0.34, 0.8);
                let card = Rect { x: r.center().x + x, y: r.y + card.y, ..card };
                let touch = ui.touch(key, card);
                ui.paint.plate(card, 22.0, faded(ui.ink.pick, touch.wash));
                let picture = Rect::new(card.x + RIM, card.y + RIM, card.w - 2.0 * RIM, card.h - 2.0 * RIM - FOOT + 4.0);
                photo(ui, win.shot.as_ref(), None, picture.grown(-2.0 * touch.flex()), key);
                let words = Rect::new(card.x + RIM + 3.0, card.bottom() - RIM - FOOT + 9.0, card.w - 2.0 * RIM - 6.0, FOOT - 6.0);
                ui.paint.own(words, &win.title, 13.0, Weight::Medium, Side::Middle, ui.ink.text);
                let shut = point(card.right() - RIM - 13.0, card.y + RIM + 13.0);
                let over = ui.over(Rect::around(shut, 26.0, 26.0));
                if over {
                    ui.hint(&touch, "Close window", Rect::around(shut, 26.0, 26.0));
                }
                ui::controls::cross(ui, key, shut, 24.0, over, touch.wash);
                if touch.clicked {
                    self.act.set(Some(if over { Act::Close(win.hwnd) } else { Act::Show(win.hwnd) }));
                }
            }
            let there = ui.spring(id(("peek-keys", self.turn)), 0, if self.keys.is_some() { 1.0 } else { 0.0 }, 0.22, 1.0).clamp(0.0, 1.0);
            let Some(keys) = self.keys else { return };
            let all = [
                (Icon::Prev, "Previous", Do::Prev, keys.prev),
                if keys.on { (Icon::Pause, "Pause", Do::Toggle, true) } else { (Icon::Play, "Play", Do::Toggle, true) },
                (Icon::Next, "Next", Do::Next, keys.next),
            ];
            for (n, (icon, says, what, can)) in all.into_iter().enumerate() {
                let at = Rect::around(point(r.center().x + STEP * (n as f32 - 1.0), r.y + self.high + 1.0), 36.0, 36.0);
                let asleep = ui.asleep.replace(ui.asleep.get() || !can);
                let touch = ui::controls::round(ui, id(("peek-key", n)), at, (icon, 18.0), faded(ui.ink.fill, 0.0), there * if can { 1.0 } else { 0.35 });
                ui.asleep.set(asleep);
                ui.hint(&touch, says, at);
                if touch.clicked && can {
                    self.act.set(Some(Act::Play(what)));
                }
            }
        });
    }
}

/// Whether a window can still be seen. Some apps only put theirs away when it is closed.
fn there(hwnd: isize) -> bool {
    let (h, mut cloaked) = (HWND(hwnd as _), 0u32);
    // SAFETY: plain queries; the window may be gone.
    unsafe {
        let _ = DwmGetWindowAttribute(h, DWMWA_CLOAKED, (&raw mut cloaked).cast(), 4);
        IsWindowVisible(h).as_bool() && cloaked & 1 == 0
    }
}

/// What stands in a window's title bar.
fn title(hwnd: isize) -> Option<String> {
    let mut words = [0u16; 200];
    // SAFETY: a query into a sized buffer.
    let n = unsafe { GetWindowTextW(HWND(hwnd as _), &mut words) }.max(0) as usize;
    (n > 0).then(|| String::from_utf16_lossy(&words[..n]))
}

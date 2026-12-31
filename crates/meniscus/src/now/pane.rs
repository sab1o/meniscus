//! What a round button of the panel turns into: a list over the panel, in the manner of the menus.

use super::{Ask, Now, Quiet};
use crate::field::Field;
use crate::{bright, bt, sound, wifi};
use windows::Win32::UI::Input::KeyboardAndMouse::{VIRTUAL_KEY, VK_RETURN};
use std::collections::HashMap;
use ui::controls::slider;
use ui::ink::{faded, mixed, white};
use ui::list::{self, Grown, List, Look, ROW, act, choice, grow, head, named};
use ui::panel::Panel;
use ui::{Icon, Point, Rect, Side, Ui, Weight, apart, id, point};
use windows::Win32::Graphics::Direct2D::ID2D1Bitmap1;

/// Around what stands in the pane.
const PAD: f32 = 8.0;
/// An app with its slider.
const APP: f32 = 56.0;
/// From a row's left edge to its words, as in a menu.
const WORDS: f32 = 44.0;
/// A list keeps at least this far from the edge of its panel, also while that is still small: its glass
/// bends what the panel shows, and beside the panel there may be nothing.
const EDGE: f32 = 4.0;

/// Which list: its place among [`More::from`].
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Which {
    #[default]
    Sound,
    Light,
    Wifi,
    Bluetooth,
    /// Do not disturb: for how long.
    Quiet,
}

const ALL: [Which; 5] = [Which::Sound, Which::Light, Which::Wifi, Which::Bluetooth, Which::Quiet];
/// The password below its network.
const ASK: f32 = 48.0;
/// Two small lines that say why.
const SAY: f32 = 44.0;

/// What was picked in the Wi-Fi list that is not done there.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Wish {
    /// To read the networks nearby, from now on.
    Nearby,
    /// The page of Windows' settings on who may know where the PC is.
    Location,
}

#[derive(Default)]
pub struct More {
    pub open: Option<Which>,
    /// Where each button stands in the panel, as last drawn.
    from: [Rect; 5],
    /// The top of what each list lies over, in the panel: its button, also where it comes out of the arrow on that.
    over: [f32; 5],
    /// Where the corner of the panel is as its contents are drawn: on the screen, or in a picture of them.
    corner: Point,
    scroll: f32,
    pub sounds: sound::Sounds,
    pub faces: HashMap<String, ID2D1Bitmap1>,
    /// What was asked of the speakers since the last time.
    pub said: Vec<sound::Do>,
    /// The screens, from left to right, and where the one of this panel starts.
    pub screens: Vec<bright::Screen>,
    pub at: [i32; 2],
    /// How bright they are to be, since the last time.
    pub light: Vec<([i32; 4], f32)>,
    pub nets: wifi::Read,
    /// They may be read: that was asked for once. Before, the name of the one in use is all there is.
    pub nearby: bool,
    pub used: Option<String>,
    pub wish: Option<Wish>,
    /// What was asked of the Wi-Fi since the last time.
    pub join: Vec<wifi::Do>,
    pub bt: bt::Read,
    /// What is to be connected or disconnected, since the last time.
    pub link: Vec<bt::Do>,
    /// What was picked for how long to be quiet.
    pub quiet: Option<Quiet>,
    /// The network whose password is being typed, and what is typed.
    password: Option<(Vec<u8>, Field)>,
    /// The pointer was over the panel since a list opened.
    visited: bool,
}

/// For how long nothing is to disturb.
fn spans() -> List<'static, Quiet> {
    let on = crate::quiet::on();
    let ends = crate::quiet::left().is_some();
    List::default()
        .and([choice("Until I turn it off", on && !ends, Quiet::On), choice("For 1 hour", false, Quiet::ForHour), choice("Until tomorrow morning", false, Quiet::UntilTomorrow)])
        .and(on.then(|| act(Icon::Close, "Turn off", Quiet::Off)))
}

impl More {
    /// Nothing open and nothing read, as when the panel opens. A list still on its way back finds its button.
    pub fn renew(&mut self) {
        *self = Self { from: self.from, over: self.over, ..Default::default() };
    }

    /// The contents are drawn with their corner at `at`.
    pub(super) fn drawn_at(&mut self, at: Point) {
        self.corner = at;
    }

    /// Where `at` lies in the panel, as the contents are drawn.
    pub(super) fn in_panel(&self, at: Rect) -> Rect {
        at.shifted(-self.corner.x, -self.corner.y)
    }

    /// The button of a list stands at `at`, as the contents are drawn.
    pub(super) fn button(&mut self, which: Which, at: Rect) {
        self.from[which as usize] = self.in_panel(at);
        self.over[which as usize] = self.from[which as usize].y;
    }

    /// The arrow at `at` on the button at `on`: the list comes out of the arrow and covers the button whole.
    pub(super) fn beside(&mut self, which: Which, at: Rect, on: Rect) {
        self.from[which as usize] = self.in_panel(at);
        self.over[which as usize] = self.in_panel(on).y;
    }

    pub fn toggle(&mut self, which: Which) {
        self.open = (self.open != Some(which)).then_some(which);
        self.scroll = 0.0;
    }

    /// Whether the networks nearby are to be read now. Newer Windows takes them for the location and asks:
    /// so never because a list opened, only once they were wanted.
    pub fn reads_nets(&self, wanted: bool) -> bool {
        wanted && self.open == Some(Which::Wifi)
    }

    /// Closes what is open, a password that is being typed first. True when something was.
    pub fn back(&mut self) -> bool {
        self.password.take().is_some() || self.open.take().is_some()
    }

    /// A letter for the password, if one is being typed.
    pub fn typed(&mut self, c: char) -> bool {
        let field = self.password.as_mut().filter(|_| self.open == Some(Which::Wifi));
        field.map(|f| f.1.typed(c)).is_some()
    }

    /// A key that is no letter, likewise; Enter joins.
    pub fn key(&mut self, k: VIRTUAL_KEY, ctrl: bool, shift: bool) -> bool {
        if self.open != Some(Which::Wifi) || self.password.is_none() {
            return false;
        }
        if k == VK_RETURN {
            self.enter();
            return true;
        }
        self.password.as_mut().is_some_and(|f| f.1.key(k, ctrl, shift))
    }

    fn enter(&mut self) {
        if self.password.as_ref().is_some_and(|p| wifi::fits(&p.1.words()))
            && let Some((ssid, field)) = self.password.take()
        {
            self.nets.joining = Some(ssid.clone());
            self.join.push(wifi::Do::Join(ssid, Some(field.words())));
        }
    }

    /// How high the rows of a list are, all of them.
    fn rows(&self, which: Which) -> f32 {
        match which {
            Which::Sound => ROW * self.sounds.outputs.len() as f32 + list::LINE + (APP * self.sounds.apps.len() as f32).max(ROW),
            Which::Light => APP * (self.screens.len() + 1) as f32,
            Which::Wifi if !self.nearby => ROW * (1 + usize::from(self.used.is_some())) as f32 + SAY,
            Which::Wifi if self.nets.nets.is_empty() && self.nets.barred => 2.0 * ROW + SAY,
            Which::Wifi => ROW * self.nets.nets.len().max(1) as f32 + if self.password.is_some() { ASK } else { 0.0 },
            Which::Bluetooth => ROW * self.bt.devices.len().max(1) as f32,
            Which::Quiet => spans().height(),
        }
    }

    /// How high the pane is with all of it: its name, a line, the rows.
    pub fn high(&self, which: Which) -> f32 {
        2.0 * PAD + ROW + list::LINE + self.rows(which)
    }

    pub fn wheel(&mut self, notches: f32) -> bool {
        let on = self.open.is_some();
        if on {
            // Held within bounds where it is drawn.
            self.scroll -= notches * 60.0;
        }
        on
    }
}

impl Now {
    /// The lists that are open or on their way, over their panel. They are a layer of their own, never part of
    /// the picture that a moving panel carries: that has no room for glass. All their places are kept as places
    /// in the panel, so it does not matter whether it moves or where it stands. Gives what was picked.
    pub fn lists<W: Copy>(&mut self, ui: &Ui, panel: &Panel<W>) -> Option<Ask> {
        self.arrows(ui, panel);
        let (cover, corner) = panel.outline();
        self.left(ui, cover);
        let size = panel.place();
        for which in ALL {
            let from = self.more.from[which as usize];
            let open = panel.is_open() && self.more.open == Some(which);
            let to = self.pane_in((size.w, size.h), which);
            // A list opened before its button was drawn comes out from its own middle, not (0, 0).
            let from = if from.w > 0.0 { from } else { to.grown(-14.0) };
            let high = to.h;
            let Some(g) = grow(ui, id(("more", which as usize)), from, to, open) else { continue };
            let g = laid(g, panel);
            if g.r.shorter() < 2.0 {
                continue;
            }
            Grown { k: g.k * panel.seen(), ..g }.veil(ui, cover, corner);
            g.pane(ui, None);
            // The rows stand where they will be; the pane opens over them.
            g.hold(ui, || {
                let near = PAD * g.k.min(1.0);
                let top = Rect::new(g.r.x + near, g.r.y + near, g.r.w - 2.0 * near, ROW);
                let (icon, name) = match which {
                    Which::Sound => (Icon::Headphones, "Sound"),
                    Which::Light => (Icon::Sun, "Screens"),
                    Which::Wifi => (Icon::Wifi, "Wi-Fi"),
                    Which::Bluetooth => (Icon::Bluetooth, "Bluetooth"),
                    Which::Quiet => (Icon::Moon, "Do not disturb"),
                };
                if head(ui, id(("more head", which as usize)), top, Some(icon), None, name, None, g.k, open).clicked {
                    self.more.open = None;
                }
                list::line(ui, top, top.bottom() + list::LINE / 2.0, g.k);
                // Its rows are as wide as they will be, so that no name is cut on the way.
                let area = Rect::new(top.x, top.bottom() + list::LINE, to.w - 2.0 * PAD, (g.r.bottom() - top.bottom() - list::LINE - PAD).max(0.0));
                let most = (self.more.rows(which) - (high - 2.0 * PAD - ROW - list::LINE)).max(0.0);
                self.more.scroll = self.more.scroll.clamp(0.0, most);
                let off = ui.spring(id("more scroll"), 0, self.more.scroll, 0.18, 1.0);
                let asleep = ui.asleep.get();
                ui.asleep.set(asleep || !open);
                g.rows(ui, || ui.paint.dissolved(area.within(&g.r), off, most - off, || match which {
                    Which::Sound => self.more.speakers(ui, area, area.y - off),
                    Which::Light => self.more.lights(ui, area, area.y - off),
                    Which::Wifi => self.more.networks(ui, area, area.y - off),
                    Which::Bluetooth => self.more.bluetooth(ui, area, area.y - off),
                    Which::Quiet => {
                        let picked = spans().draw(ui, id("quiet"), Rect { y: area.y - off, h: spans().height(), ..area }, &Look::default()).clicked;
                        if picked.is_some() {
                            (self.more.quiet, self.more.open) = (picked, None);
                        }
                    }
                }));
                ui.asleep.set(asleep);
            });
        }
        // A click beside the list puts it away; its own rows had the first say.
        if self.more.open.is_some() {
            let touch = ui.touch(id("more beside"), cover);
            let inside = self.more.open.is_some_and(|w| ui.over(panel.outward(self.pane_in((size.w, size.h), w))));
            if touch.clicked && !inside {
                self.more.open = None;
            }
        }
        self.more.quiet.take().map(Ask::Dnd)
    }

    /// The pointer went off the panel, as to another screen: after a moment the open list goes back into its
    /// button. Not while a password is typed, nor while something is held.
    fn left(&mut self, ui: &Ui, cover: Rect) {
        let here = ui.over(cover) || ui.pointer.down;
        self.more.visited = self.more.open.is_some() && (self.more.visited || here);
        let away = self.more.visited && !here && self.more.password.is_none();
        if !away {
            ui.put(id("more left"), 0, 0.0);
        } else if ui.spring(id("more left"), 0, 1.0, 0.4, 1.0) > 0.9 {
            (self.more.open, self.more.visited) = (None, false);
        }
    }

    /// Where an open list lies in a panel of this size.
    fn pane_in(&self, (w, h): (f32, f32), which: Which) -> Rect {
        let high = self.more.high(which).min(h - 2.0 * PAD);
        let y = (self.more.over[which as usize] - PAD).min(h - PAD - high).max(PAD);
        Rect::new(PAD + 4.0, y, w - 2.0 * PAD - 8.0, high)
    }

    /// Where the middle of the open list's `n`th row is, in a panel at `r`: for the test pictures.
    pub fn row_of(&self, n: usize, r: Rect) -> Point {
        let pane = self.pane_in((r.w, r.h), self.more.open.unwrap_or_default()).shifted(r.x, r.y);
        point(pane.center().x, pane.y + PAD + ROW + list::LINE + ROW * (n as f32 + 0.5))
    }

    /// The round button that turns into a list.
    pub(super) fn opener(&mut self, ui: &Ui, which: Which, at: Rect, icon: Icon, hint: &str) {
        self.more.button(which, at);
        let touch = ui::controls::round(ui, id(("opener", which as usize)), at, (icon, 20.0), ui.ink.fill, 1.0);
        ui.hint(&touch, hint, at);
        if touch.clicked {
            self.more.toggle(which);
        }
    }
}

/// A list on its panel as that is in this frame: where its contents are, and never beside its glass, which is
/// much rounder than the list while it pours out.
fn laid<W: Copy>(g: Grown, panel: &Panel<W>) -> Grown {
    let g = Grown { r: panel.outward(g.r), seen: g.seen * panel.seen(), ..g };
    let (cover, corner) = panel.outline();
    let edge = EDGE.max(0.3 * (corner - g.round()));
    Grown { r: g.r.within(&cover.grown(-edge)), ..g }
}

/// Where the password is typed; the button stands beside it. Gives the next row's place.
fn ask(ui: &Ui, field: &mut Field, area: Rect, y: f32) -> f32 {
    let well = Rect::new(area.x + 4.0, y + 6.0, area.w - 84.0, 34.0);
    ui.paint.plate(well, 17.0, ui.ink.groove);
    let words = Rect::new(well.x + 14.0, well.y, well.w - 28.0, well.h);
    field.mouse(ui, well, words, 15.0, Side::Left);
    field.draw(ui, words, 15.0, Side::Left, "Password");
    y + ASK
}

/// A slider within the list: what is scrolled out of sight does not answer.
fn track(ui: &Ui, key: ui::Id, r: Rect, area: Rect, value: f32) -> Option<f32> {
    let asleep = ui.asleep.get();
    ui.asleep.set(asleep || !(ui.over(area) || ui.holds(key)));
    let moved = slider(ui, key, r, value, None);
    ui.asleep.set(asleep);
    moved
}

/// A row that can be clicked, lit under the pointer.
fn row(ui: &Ui, key: ui::Id, r: Rect, area: Rect) -> ui::Touch {
    let t = if ui.over(area) { ui.touch(key, r) } else { Default::default() };
    ui.paint.plate(apart(r), ROW / 2.0 - 2.0, faded(ui.ink.hover, t.wash));
    t
}

/// A row that does one thing. True when it was clicked.
fn does(ui: &Ui, key: &str, r: Rect, area: Rect, icon: Icon, name: &str) -> bool {
    let key = id(key);
    let t = row(ui, key, r, area);
    ui.paint.icon(point(r.x + 22.0, r.center().y), icon, 17.5, ui.ink.text, t.t);
    named(ui, key, Rect::new(r.x + WORDS, r.y, r.w - WORDS - 12.0, r.h), name, ui.ink.text, t.hover);
    t.clicked
}

/// Two small lines below a row.
fn say(ui: &Ui, area: Rect, y: f32, words: &str) {
    ui.paint.lines(Rect::new(area.x + 14.0, y + 2.0, area.w - 28.0, SAY - 6.0), words, 12.5, Weight::Regular, ui.ink.second);
}

impl More {
    /// The screen this panel is on, among them.
    pub fn here(&self) -> Option<usize> {
        self.screens.iter().position(|s| [s.at[0], s.at[1]] == self.at).or((!self.screens.is_empty()).then_some(0))
    }

    /// The slider of one screen was moved.
    pub fn lit(&mut self, i: usize, v: f32) {
        let s = &mut self.screens[i];
        if (v - s.level).abs() > 0.004 || v != s.level && (v == 0.0 || v == 1.0) {
            s.level = v;
            self.light.push((s.at, v));
        }
    }

    fn lights(&mut self, ui: &Ui, area: Rect, mut y: f32) {
        let (n, here) = (self.screens.len(), self.here());
        let all = self.screens.iter().map(|s| s.level).sum::<f32>() / n.max(1) as f32;
        for row in 0..=n {
            let one = row.checked_sub(1);
            let name = match one {
                None => "All screens".to_string(),
                Some(i) if here == Some(i) => format!("Screen {row}  \u{b7}  this one"),
                Some(_) => format!("Screen {row}"),
            };
            ui.paint.icon(point(area.x + 22.0, y + APP / 2.0), Icon::Sun, 20.0, ui.ink.text, 0.0);
            ui.paint.text(Rect::new(area.x + WORDS, y + 4.0, area.w - WORDS - 12.0, 19.0), &name, 14.0, Weight::Medium, Side::Left, ui.ink.text);
            let level = one.map_or(all, |i| self.screens[i].level);
            if let Some(v) = track(ui, id(("screen level", row)), Rect::new(area.x + WORDS, y + 25.0, area.w - WORDS - 8.0, 26.0), area, level) {
                match one {
                    Some(i) => self.lit(i, v),
                    None => (0..n).for_each(|i| self.lit(i, v)),
                }
            }
            y += APP;
        }
    }

    /// Before the networks nearby were wanted: the one in use, and the row that asks for the rest.
    fn unasked(&mut self, ui: &Ui, area: Rect, mut y: f32) {
        if let Some(name) = &self.used {
            let at = Rect::new(area.x, y, area.w, ROW);
            let key = id("net used");
            let t = row(ui, key, at, area);
            ui.paint.icon(point(at.x + 22.0, at.center().y), Icon::Wifi, 18.0, ui.ink.text, t.t);
            ui.paint.icon(point(at.right() - 20.0, at.center().y), Icon::Check, 16.0, ui.ink.lit, 0.0);
            named(ui, key, Rect::new(at.x + WORDS, at.y, at.w - WORDS - 38.0, at.h), name, ui.ink.text, t.hover);
            y += ROW;
        }
        if does(ui, "net nearby", Rect::new(area.x, y, area.w, ROW), area, Icon::Search, "Show networks nearby") {
            (self.nearby, self.wish) = (true, Some(Wish::Nearby));
            self.nets = wifi::Read { looking: true, ..Default::default() };
        }
        say(ui, area, y + ROW, "Windows may ask for your location first: the networks around you can tell where you are.");
    }

    fn networks(&mut self, ui: &Ui, area: Rect, mut y: f32) {
        if !self.nearby {
            return self.unasked(ui, area, y);
        }
        if self.nets.nets.is_empty() {
            if self.nets.barred {
                ui.paint.text(Rect::new(area.x + 14.0, y, area.w - 28.0, ROW), "No access to networks nearby", 15.0, Weight::Medium, Side::Left, ui.ink.text);
                say(ui, area, y + ROW, "Location was refused or is turned off. Windows lists the networks around you only with it.");
                if does(ui, "net location", Rect::new(area.x, y + ROW + SAY, area.w, ROW), area, Icon::Gear, "Open location settings") {
                    self.wish = Some(Wish::Location);
                }
            } else if self.nets.looking {
                let seen = ui::controls::wait_seen(ui, id("wifi-wait"));
                if seen > 0.01 {
                    for i in 0..3 {
                        let w = [0.62, 0.48, 0.56][i];
                        ui.paint.plate(Rect::new(area.x + 14.0, y + i as f32 * ROW + 12.0, area.w * w, 12.0), 6.0, faded(ui.ink.hover, 0.65 * seen));
                    }
                }
            } else {
                ui.paint.text(Rect::new(area.x, y, area.w, ROW), "No network in reach", 14.0, Weight::Regular, Side::Middle, ui.ink.second);
            }
        }
        let (mut picked, mut joins) = (None, false);
        for n in &self.nets.nets {
            let at = Rect::new(area.x, y, area.w, ROW);
            let key = id(("net", &n.ssid));
            let t = row(ui, key, at, area);
            let can = n.join() != wifi::Join::No;
            let ink = if can { ui.ink.text } else { ui.ink.third };
            // Its signal, as three bars.
            for bar in 0..3u32 {
                let high = 5.0 + 4.0 * bar as f32;
                let dim = if bar < n.bars() { ink } else { faded(ink, 0.25) };
                ui.paint.plate(Rect::new(at.x + 14.0 + 5.5 * bar as f32, at.center().y + 7.0 - high, 3.5, high), 1.5, dim);
            }
            let same = |s: &Option<Vec<u8>>| s.as_ref() == Some(&n.ssid);
            let state = if same(&self.nets.joining) {
                "Joining\u{2026}"
            } else if same(&self.nets.failed) {
                "Could not join"
            } else if !can {
                "Needs sign-in"
            } else {
                ""
            };
            let mut right = at.right() - 12.0;
            if n.used {
                ui.paint.icon(point(right - 8.0, at.center().y), Icon::Check, 16.0, ui.ink.lit, 0.0);
                right -= 26.0;
            }
            if n.auth != wifi::Auth::Open {
                ui.paint.icon(point(right - 7.0, at.center().y), Icon::Lock, 14.0, ui.ink.second, 0.0);
                right -= 24.0;
            }
            if !state.is_empty() {
                let wide = ui.paint.width(state, 12.5, Weight::Regular) + 4.0;
                let tone = if same(&self.nets.failed) { ui.ink.warn } else { ui.ink.second };
                ui.paint.text(Rect::new(right - wide, at.y, wide, at.h), state, 12.5, Weight::Regular, Side::Right, tone);
                right -= wide + 8.0;
            }
            let room = right - at.x - WORDS;
            named(ui, key, Rect::new(at.x + WORDS, at.y, room, at.h), &n.name, ink, t.hover);
            if ui.paint.width(&n.name, 15.0, Weight::Regular) > room {
                ui.hint(&t, &n.name, at);
            }
            if t.clicked && can {
                picked = Some((n.ssid.clone(), n.join()));
            }
            y += ROW;
            if let Some((_, field)) = self.password.as_mut().filter(|p| p.0 == n.ssid) {
                let seen = ui.spring(id("wifi-ask"), 0, 1.0, 0.24, 1.0).clamp(0.0, 1.0);
                let ask_area = Rect::new(area.x, y, area.w, ASK);
                let mut next = y;
                ui.paint.rounded(ask_area, 0.0, seen, || {
                    next = ask(ui, field, area, y);
                    let ready = wifi::fits(&field.words());
                    let button = Rect::new(area.right() - 72.0, next - ASK + 6.0, 68.0, 34.0);
                    let asleep = ui.asleep.get();
                    ui.asleep.set(asleep || !ui.over(area));
                    if ui::controls::button(ui, id("join"), button, "Join", ready) {
                        joins = true;
                    }
                    ui.asleep.set(asleep);
                });
                y = next;
            }
        }
        if joins {
            self.enter();
        }
        let Some((ssid, how)) = picked else { return };
        match how {
            wifi::Join::Now => {
                self.password = None;
                self.nets.joining = Some(ssid.clone());
                self.join.push(wifi::Do::Join(ssid, None));
            }
            wifi::Join::Password => {
                let mut field = Field::default();
                field.secret = true;
                self.password = Some((ssid, field));
                ui.put(id("wifi-ask"), 0, 0.0);
            }
            wifi::Join::Here | wifi::Join::No => {}
        }
    }

    fn bluetooth(&mut self, ui: &Ui, area: Rect, mut y: f32) {
        if self.bt.devices.is_empty() {
            let words = if self.bt.unavailable {
                "Bluetooth is unavailable"
            } else if self.bt.looking {
                "Looking for devices\u{2026}"
            } else {
                "No paired devices"
            };
            ui.paint.text(Rect::new(area.x, y, area.w, ROW), words, 14.0, Weight::Regular, Side::Middle, ui.ink.second);
            return;
        }
        let mut picked = None;
        for dev in &self.bt.devices {
            let at = Rect::new(area.x, y, area.w, ROW);
            let key = id(("bt", dev.addr));
            let t = row(ui, key, at, area);
            let icon = match dev.kind {
                bt::Kind::Audio => Icon::Headphones,
                bt::Kind::Keyboard => Icon::Keyboard,
                _ => Icon::Bluetooth,
            };
            let c = point(at.x + 22.0, at.center().y);
            // Connected devices use full primary ink for strong readability on glass (matching Wi-Fi).
            let icon_ink = if dev.connected { ui.ink.text } else { ui.ink.second };
            ui.paint.icon(c, icon, 18.0, icon_ink, t.t);
            let mut right = at.right() - 12.0;
            if dev.connected {
                ui.paint.icon(point(right - 8.0, at.center().y), Icon::Check, 16.0, ui.ink.text, 0.0);
                right -= 24.0;
            }
            let step = self.bt.step(dev.addr);
            let (state, does) = bt::link::words(dev, step);
            let failed = step.is_some_and(|s| !s.works());
            let tone = if failed { ui.ink.warn } else if dev.connected { ui.ink.text } else { ui.ink.second };
            let weight = if dev.connected { Weight::Medium } else { Weight::Regular };
            let wide = |words: &str, weight| ui.paint.width(words, 12.5, weight) + 4.0;
            // Under the pointer, how it is makes way for what a click does.
            let over = if does.is_some() { t.wash.clamp(0.0, 1.0) } else { 0.0 };
            let mut sw = wide(state, weight);
            ui.paint.text(Rect::new(right - sw, at.y, sw, at.h), state, 12.5, weight, Side::Right, faded(tone, 1.0 - over));
            if let Some(does) = does {
                let dw = wide(does, Weight::Medium);
                ui.paint.text(Rect::new(right - dw, at.y, dw, at.h), does, 12.5, Weight::Medium, Side::Right, faded(ui.ink.text, over));
                sw += (dw - sw) * over;
            }
            right -= sw + 8.0;
            if let Some(pct) = dev.battery {
                let bat = bt::format_battery(pct);
                let bw = ui.paint.width(&bat, 12.0, Weight::Medium) + 12.0;
                let chip = Rect::new(right - bw, at.center().y - 10.0, bw, 20.0);
                ui.paint.plate(chip, 10.0, ui.ink.groove);
                let b_ink = if pct <= 20 { ui.ink.warn } else { ui.ink.text };
                ui.paint.text(chip, &bat, 12.0, Weight::Medium, Side::Middle, b_ink);
                right -= bw + 8.0;
            }
            let room = (right - at.x - WORDS).max(20.0);
            named(ui, key, Rect::new(at.x + WORDS, at.y, room, at.h), &dev.name, ui.ink.text, t.hover);
            if ui.paint.width(&dev.name, 15.0, Weight::Regular) > room {
                ui.hint(&t, &dev.name, at);
            }
            if t.clicked && let Some(on) = bt::link::click(dev, step) {
                picked = Some(bt::Do { addr: dev.addr, on });
            }
            y += ROW;
        }
        if let Some(what) = picked {
            self.bt.begin(what.addr, what.on);
            self.link.push(what);
        }
    }

    fn speakers(&mut self, ui: &Ui, area: Rect, mut y: f32) {
        let mut chosen = None;
        for o in &self.sounds.outputs {
            let at = Rect::new(area.x, y, area.w, ROW);
            let key = id(("output", &o.id));
            let t = row(ui, key, at, area);
            let c = point(at.x + 22.0, at.center().y);
            if o.used {
                ui.paint.icon(c, Icon::Check, 16.0, ui.ink.lit, 0.0);
            } else {
                ui.paint.icon(c, if o.phones { Icon::Headphones } else { Icon::Sound }, 17.5, ui.ink.second, t.t);
            }
            let room = at.w - WORDS - 12.0;
            named(ui, key, Rect::new(at.x + WORDS, at.y, room, at.h), &o.name, ui.ink.text, t.hover);
            if ui.paint.width(&o.name, 15.0, Weight::Regular) > room {
                ui.hint(&t, &o.name, at);
            }
            if t.clicked && !o.used {
                chosen = Some(o.id.clone());
            }
            y += ROW;
        }
        if let Some(id) = chosen {
            self.sounds.outputs.iter_mut().for_each(|o| o.used = o.id == id);
            self.said.push(sound::Do::Use(id));
        }
        list::line(ui, area, y + list::LINE / 2.0, 1.0);
        y += list::LINE;
        if self.sounds.apps.is_empty() {
            ui.paint.text(Rect::new(area.x, y, area.w, ROW), "No app is playing", 14.0, Weight::Regular, Side::Middle, ui.ink.second);
        }
        for app in &mut self.sounds.apps {
            let at = Rect::new(area.x, y, area.w, APP);
            let art = Rect::around(point(at.x + 22.0, at.center().y), 36.0, 36.0);
            let key = id(("app mute", &app.exe));
            let t = if ui.over(area) { ui.touch(key, art) } else { Default::default() };
            ui::controls::pressed(ui, key, &t, art, white(0.0), 1.0);
            let seen = if app.muted { 0.35 } else { 1.0 };
            let face = Rect::around(art.center(), 22.0, 22.0);
            match self.faces.get(&app.exe) {
                Some(picture) => ui.paint.image(face, picture, seen),
                None => ui.paint.icon(art.center(), Icon::Music, 20.0, faded(ui.ink.text, seen), 0.0),
            }
            if app.muted {
                ui.paint.icon(point(art.right() - 8.0, art.bottom() - 8.0), Icon::Mute, 15.0, ui.ink.warn, 0.0);
            }
            ui.hint(&t, if app.muted { "Unmute" } else { "Mute" }, art);
            if t.clicked {
                app.muted = !app.muted;
                self.said.push(sound::Do::Mute(app.exe.clone(), app.muted));
            }
            let pct = format!("{:.0}%", app.level * 100.0);
            ui.paint.text(Rect::new(at.right() - 65.0, at.y + 4.0, 53.0, 19.0), &pct, 13.0, Weight::Medium, Side::Right, ui.ink.second);
            ui.paint.text(Rect::new(at.x + WORDS, at.y + 4.0, at.w - WORDS - 68.0, 19.0), &app.name, 14.0, Weight::Medium, Side::Left, mixed(ui.ink.second, ui.ink.text, seen));
            let bar = Rect::new(at.x + WORDS, at.y + 25.0, at.w - WORDS - 8.0, 26.0);
            if let Some(v) = track(ui, id(("app level", &app.exe)), bar, area, app.level)
                && (v - app.level).abs() > 0.002
            {
                (app.level, app.muted) = (v, app.muted && v == 0.0);
                self.said.push(sound::Do::Level(app.exe.clone(), v));
            }
            y += APP;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HOME: Rect = Rect::new(1700.0, 1020.0, 180.0, 48.0);
    const PLACE: Rect = Rect::new(1500.0, 300.0, 392.0, 688.0);
    /// The round button right of the brightness, in the panel.
    const BUTTON: Rect = Rect::new(320.0, 250.0, 50.0, 50.0);

    fn screens(n: i32) -> Now {
        let mut now = Now::default();
        now.more.screens = (0..n).map(|i| bright::Screen { at: [i * 1920, 0, (i + 1) * 1920, 1080], level: 0.5, how: bright::How::Ddc }).collect();
        now
    }

    /// Points around a box with round corners.
    fn outline(r: Rect, round: f32) -> Vec<Point> {
        let c = r.center();
        let turns = (0..32).map(|n| (n as f32 * std::f32::consts::TAU / 32.0).sin_cos());
        turns.map(|(sin, cos)| point(c.x + (r.w / 2.0 - round).copysign(cos) + round * cos, c.y + (r.h / 2.0 - round).copysign(sin) + round * sin)).collect()
    }

    /// The first time, neither the list nor a pointer that rests on its button has the networks read: only the
    /// row does, and from then on the list itself.
    #[test]
    fn networks_nearby_are_read_only_once_they_were_wanted() {
        let mut more = More::default();
        assert!(!more.reads_nets(false) && !more.reads_nets(true));
        more.toggle(Which::Wifi);
        assert!(!more.reads_nets(false));
        assert!(more.reads_nets(true));
        more.toggle(Which::Bluetooth);
        assert!(!more.reads_nets(true));
        // There is room for all that is said.
        more.nearby = false;
        assert_eq!(more.rows(Which::Wifi), ROW + SAY);
        more.used = Some("Home".into());
        assert_eq!(more.rows(Which::Wifi), 2.0 * ROW + SAY);
        (more.nearby, more.nets.barred) = (true, true);
        assert_eq!(more.rows(Which::Wifi), 2.0 * ROW + SAY);
        more.nets.barred = false;
        assert_eq!(more.rows(Which::Wifi), ROW);
    }

    /// Its list comes out of an arrow, yet lies over all of the button under it: never across its middle.
    #[test]
    fn a_list_of_an_arrow_covers_the_button_whole() {
        let mut now = screens(2);
        let on = Rect::new(20.0, 90.0, 56.0, 56.0);
        now.more.beside(Which::Quiet, super::super::Arrow::place(on.center()), on);
        let pane = now.pane_in((PLACE.w, PLACE.h), Which::Quiet);
        assert!(pane.y <= on.y && pane.bottom() >= on.bottom(), "{pane:?}");
    }

    /// A button is kept as a place in the panel, wherever that is drawn: on the screen or in a picture.
    #[test]
    fn a_list_has_one_place_in_its_panel() {
        let mut now = screens(2);
        let mut last = None;
        for at in [point(0.0, 0.0), point(1500.0, 300.0), point(-420.0, 12.0)] {
            now.more.drawn_at(at);
            now.more.button(Which::Light, BUTTON.shifted(at.x, at.y));
            assert_eq!(now.more.from[Which::Light as usize], BUTTON);
            let pane = now.pane_in((PLACE.w, PLACE.h), Which::Light);
            assert!(last.replace(pane).is_none_or(|l| l == pane));
        }
        // However many rows it has, it stays within its panel, and scrolls.
        for n in 0..30 {
            let mut now = screens(n);
            now.more.button(Which::Light, BUTTON);
            for h in [300.0, PLACE.h, 900.0] {
                let pane = now.pane_in((PLACE.w, h), Which::Light);
                assert!(pane.x >= EDGE && pane.right() <= PLACE.w - EDGE && pane.y >= PAD && pane.bottom() <= h - PAD + 0.01, "{n} {h}: {pane:?}");
            }
        }
    }

    #[test]
    fn a_list_closes_once_the_pointer_has_left() {
        let mut ui = Ui::new(&render::Device::new().unwrap(), (64, 64), 1.0, true).unwrap();
        let mut now = screens(2);
        let mut run = |now: &mut Now, at: Option<Point>, frames: usize| {
            for _ in 0..frames {
                ui.pointer.at = at;
                ui.advance(1.0 / 120.0);
                ui.begin();
                now.left(&ui, PLACE);
                ui.end().unwrap();
            }
            now.more.open
        };
        let on = Some(PLACE.center());
        // Opened by a key, with the pointer elsewhere: it stays.
        now.more.open = Some(Which::Quiet);
        assert_eq!(run(&mut now, None, 240), Some(Which::Quiet));
        // A slip over the edge does not close it, being away does.
        assert_eq!(run(&mut now, on, 5), Some(Which::Quiet));
        assert_eq!(run(&mut now, None, 10), Some(Which::Quiet));
        assert_eq!(run(&mut now, on, 240), Some(Which::Quiet));
        assert_eq!(run(&mut now, None, 90), None);
        // Not from under a password.
        (now.more.open, now.more.password) = (Some(Which::Wifi), Some((Vec::new(), Field::default())));
        run(&mut now, on, 5);
        assert_eq!(run(&mut now, None, 240), Some(Which::Wifi));
    }

    /// Opened while its panel is still on its way or long after, and with the panel growing meanwhile: the
    /// list comes out of its button, never leaves the glass it lies on, and never jumps.
    #[test]
    fn a_list_grows_out_of_its_button_whether_its_panel_moves_or_not() {
        let mut ui = Ui::new(&render::Device::new().unwrap(), (64, 64), 1.0, true).unwrap();
        let tall = Rect::new(PLACE.x, PLACE.y - 180.0, PLACE.w, PLACE.h + 180.0);
        for (n, (wait, grows)) in [(14, false), (18, true), (48, false), (240, false), (240, true)].into_iter().enumerate() {
            let mut now = screens(2);
            now.more.button(Which::Light, BUTTON);
            let mut panel = Panel::new((), HOME, PLACE);
            // Where it was, and its button: the glass under it moves by itself.
            let mut was: Option<(Rect, Point)> = None;
            for frame in 0..wait + 240 {
                ui.advance(1.0 / 120.0);
                panel.step(1.0 / 120.0, false);
                let open = frame >= wait;
                if grows && frame == wait + 5 {
                    panel.retarget(tall);
                }
                let to = now.pane_in((panel.place().w, panel.place().h), Which::Light);
                let Some(g) = grow(&ui, id(("test list", n)), BUTTON, to, open) else { continue };
                let g = laid(g, &panel);
                let (on, round) = panel.outline();
                // Its corners may take up all of it.
                let round = round.min(on.shorter() / 2.0 - 0.01);
                for p in outline(g.r, g.round()) {
                    let near = point(p.x.clamp(on.x + round, on.right() - round), p.y.clamp(on.y + round, on.bottom() - round));
                    assert!((p - near).length() <= round, "{n} {frame}: {p:?} of {:?} is off {on:?} with its corner of {round}", g.r);
                }
                // In the drop the contents are larger than on the panel, and reach past its round side: then it is as near
                // to its button as there is room.
                let button = panel.outward(BUTTON).within(&on.grown(-0.25 * round)).center();
                match was {
                    None => assert!((g.r.center() - button).length() < 20.0, "{n}: {:?} is not at its button", g.r),
                    Some((w, before)) => assert!((g.r.center() - w.center() - (button - before)).length() < 24.0, "{n} {frame}: from {w:?} to {:?}", g.r),
                }
                was = Some((g.r, button));
            }
            assert!(!panel.moving());
            let to = now.pane_in((panel.place().w, panel.place().h), Which::Light).shifted(panel.place().x, panel.place().y);
            assert!((was.unwrap().0.center() - to.center()).length() < 0.5);
        }
    }
}

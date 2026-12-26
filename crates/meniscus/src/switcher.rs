//! Alt+Tab: every open window as it looks, and a clear lens that glides over the one to come. The
//! windows are photographed on threads of their own, so the pane is there at once.

use crate::config::Config;
use crate::desks::{self, Cmd as DeskCmd, DeskInfo, StripAct};
use crate::field::Field;
use crate::float::{self, Act, View, WM_READY};
use crate::photos::{self, Mail, Ready};
use render::glass::board::Pane;
use render::glass::recipe::Recipe;
use std::cell::Cell;
use std::collections::HashMap;
use std::sync::mpsc::{Receiver, Sender, channel};
use switcher::{activate, windows_list};
use ui::ink::{WHITE, black, faded, white};
use ui::{Icon, Point, Rect, Side, Ui, Weight, id, point};
use windows::Win32::Graphics::Gdi::{MONITOR_DEFAULTTONEAREST, MonitorFromPoint, MonitorFromWindow};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Direct2D::ID2D1Bitmap1;
use windows::Win32::UI::Input::KeyboardAndMouse::{VIRTUAL_KEY, VK_ESCAPE, VK_RETURN};
use windows::Win32::UI::WindowsAndMessaging::*;

const PAD: f32 = 22.0;
const GAP: f32 = 10.0;
/// From a card's edge to its picture.
const RIM: f32 = 10.0;
const FOOT: f32 = 40.0;

pub struct Win {
    pub hwnd: isize,
    pub title: String,
    pub key: String,
    pub aspect: f32,
    pub shot: Option<ID2D1Bitmap1>,
}

/// A window card being dragged toward the virtual desktop strip.
#[derive(Clone, Copy)]
struct Drag {
    win: usize,
    from: Point,
    moved: bool,
}

pub struct Switcher {
    me: isize,
    wins: Vec<Win>,
    chosen: usize,
    icons: HashMap<String, ID2D1Bitmap1>,
    send: Sender<Mail>,
    get: Receiver<Mail>,
    turn: u64,
    /// Between the first Tab and the pick.
    live: bool,
    /// Where the pointer was in the last frame.
    rested: Cell<Option<Point>>,
    size: (f32, f32),
    /// The windows, the one used last first. Windows' own order lags behind a fast hand.
    used: Vec<isize>,
    /// It stays without a key held (Win+Tab).
    stays: bool,
    /// What to bring forward: one thread does it, so a program that hangs holds up nobody.
    go: Sender<isize>,
    /// Cached shots across rapid Alt+Tab bursts so cards never flash blank.
    shots: HashMap<isize, ID2D1Bitmap1>,
    /// Virtual desktops shown at the top of Win+Tab.
    desks: Vec<DeskInfo>,
    desk_wall: Option<ID2D1Bitmap1>,
    /// Which of the wallpapers there were, see [`crate::window::WALLS`].
    desk_wall_loaded: Option<u64>,
    desk_send: Sender<(DeskCmd, Vec<(String, String)>)>,
    desk_get: Receiver<Vec<DeskInfo>>,
    desk_drag: Option<Drag>,
    renaming: Option<(usize, Field)>,
    desk_film: bool,
}

/// Rows of cards for pictures of these shapes, `high` tall: each card, from the pane's corner, and
/// the pane's size. The pictures shrink until all of it fits in `room`.
pub fn layout(aspects: &[f32], room: (f32, f32), high: f32, foot: f32) -> (Vec<Rect>, (f32, f32)) {
    let mut high = high;
    loop {
        let card = |a: f32| (high * a.clamp(0.56, 1.9)).max(118.0).round() + 2.0 * RIM;
        let tall = high + 2.0 * RIM + foot;
        let most = room.0 - 2.0 * PAD;
        let mut rows: Vec<(Vec<f32>, f32)> = Vec::new();
        for w in aspects.iter().map(|a| card(*a)) {
            match rows.last_mut() {
                Some((row, sum)) if *sum + GAP + w <= most => {
                    row.push(w);
                    *sum += GAP + w;
                }
                _ => rows.push((vec![w], w)),
            }
        }
        let h = 2.0 * PAD + tall * rows.len() as f32 + GAP * rows.len().saturating_sub(1) as f32;
        if h > room.1 && high > 56.0 {
            high *= 0.92;
            continue;
        }
        let w = rows.iter().map(|r| r.1).fold(0.0, f32::max) + 2.0 * PAD;
        let mut out = Vec::with_capacity(aspects.len());
        for (i, (row, sum)) in rows.iter().enumerate() {
            let mut x = (w - sum) / 2.0;
            for cw in row {
                out.push(Rect::new(x, PAD + (tall + GAP) * i as f32, *cw, tall));
                x += cw + GAP;
            }
        }
        return (out, (w, h));
    }
}

/// The card above or below `from`, the nearest one in the next row.
fn vertical(cards: &[Rect], from: usize, down: bool) -> usize {
    let Some(at) = cards.get(from) else { return from };
    let beyond = |r: &Rect| if down { r.y - at.y } else { at.y - r.y };
    let rank = |r: &Rect| beyond(r) * 100.0 + (r.center().x - at.center().x).abs();
    let next = cards.iter().enumerate().filter(|(_, r)| beyond(r) > 1.0).min_by(|a, b| rank(a.1).total_cmp(&rank(b.1)));
    next.map_or(from, |(i, _)| i)
}

/// The wallpaper as large as the card of a desktop needs it: all of it would stay on the graphics card, and be made
/// this small there for each card of each frame. Each new pixel is the mean of the block it stands for.
fn card(i: shelldata::Image) -> shelldata::Image {
    const LONGEST: u32 = 512;
    let k = (i.width.max(i.height) / LONGEST).max(1);
    if k == 1 {
        return i;
    }
    let (w, h) = (i.width / k, i.height / k);
    let mut bgra = Vec::with_capacity((w * h * 4) as usize);
    for y in 0..h {
        for x in 0..w {
            let mut sum = [0u32; 4];
            for v in 0..k {
                let at = (((y * k + v) * i.width + x * k) * 4) as usize;
                i.bgra[at..at + (k * 4) as usize].chunks_exact(4).for_each(|p| (0..4).for_each(|c| sum[c] += u32::from(p[c])));
            }
            bgra.extend(sum.map(|s| (s / (k * k)) as u8));
        }
    }
    shelldata::Image { width: w, height: h, bgra }
}

impl Switcher {
    pub fn new(me: HWND) -> Self {
        let (send, get) = channel();
        let (desk_send, desk_get) = desk_worker(me.0 as isize);
        Self {
            me: me.0 as isize,
            wins: Vec::new(),
            chosen: 0,
            icons: HashMap::new(),
            send,
            get,
            turn: 0,
            live: false,
            rested: Cell::new(None),
            size: (0.0, 0.0),
            used: Vec::new(),
            stays: false,
            go: going(),
            shots: HashMap::new(),
            desks: Vec::new(),
            desk_wall: None,
            desk_wall_loaded: None,
            desk_send,
            desk_get,
            desk_drag: None,
            renaming: None,
            desk_film: false,
        }
    }

    /// Toggles `WS_EX_NOACTIVATE` so inline desktop rename can receive keyboard input.
    fn focusable(&self, on: bool) {
        if self.desk_film {
            return;
        }
        let h = HWND(self.me as _);
        // SAFETY: updates the extended style of our own float window.
        unsafe {
            let ex = GetWindowLongPtrW(h, GWL_EXSTYLE) as u32;
            let next = if on { ex & !WS_EX_NOACTIVATE.0 } else { ex | WS_EX_NOACTIVATE.0 };
            if next != ex {
                let _ = SetWindowLongPtrW(h, GWL_EXSTYLE, next as isize);
            }
            if on {
                crate::window::front_us(h);
            }
        }
    }

    /// The height reserved at the top of the pane for the desktop strip in Win+Tab.
    fn strip_height(&self) -> f32 {
        if !self.stays {
            return 0.0;
        }
        if self.desks.len() > 1 {
            desks::STRIP_FULL
        } else if desks::supported() || self.desk_film {
            desks::STRIP_COMPACT
        } else {
            0.0
        }
    }

    /// Forwards a key to the inline desktop rename field when active.
    pub fn key(&mut self, k: VIRTUAL_KEY, c: &mut Config) -> bool {
        let Some((idx, field)) = self.renaming.as_mut() else { return false };
        let (ctrl, shift) = (crate::field::ctrl(), crate::field::held(windows::Win32::UI::Input::KeyboardAndMouse::VK_SHIFT));
        if k == VK_RETURN {
            let name = field.words().trim().to_string();
            let idx = *idx;
            self.renaming = None;
            self.focusable(false);
            if !name.is_empty() {
                self.commit_rename(idx, name, c);
            }
            return true;
        }
        if k == VK_ESCAPE {
            self.renaming = None;
            self.focusable(false);
            return true;
        }
        field.key(k, ctrl, shift)
    }

    pub fn typed(&mut self, ch: char) -> bool {
        let Some((_, field)) = self.renaming.as_mut() else { return false };
        field.typed(ch);
        true
    }

    fn commit_rename(&mut self, idx: usize, name: String, c: &mut Config) {
        let Some(d) = self.desks.get_mut(idx) else { return };
        d.name = name.clone();
        let id = d.id.clone();
        c.desktop_names.retain(|(k, _)| !k.eq_ignore_ascii_case(&id));
        c.desktop_names.push((id.clone(), name.clone()));
        if !self.desk_film {
            Config::change(|cfg| {
                cfg.desktop_names.retain(|(k, _)| !k.eq_ignore_ascii_case(&id));
                cfg.desktop_names.push((id, name));
            });
        }
    }

    fn ensure_wall(&mut self, ui: &Ui) {
        let now = crate::window::WALLS.load(std::sync::atomic::Ordering::Relaxed);
        if self.desk_wall_loaded == Some(now) {
            return;
        }
        self.desk_wall_loaded = Some(now);
        if let Some(img) = shelldata::wallpaper::now().map(card) {
            self.desk_wall = ui.paint.picture(img.width, img.height, &img.to_premultiplied_bgra()).ok();
        }
    }

    /// Reads the open windows, the front one first.
    fn read(&mut self, c: &Config) {
        self.turn += 1;
        let old: HashMap<isize, ID2D1Bitmap1> = self.wins.drain(..).filter_map(|w| Some((w.hwnd, w.shot?))).collect();
        self.shots.extend(old);
        self.used.retain(|h| crate::photos::alive(*h));
        let mut wins = windows_list::snapshot(HWND(self.me as _));
        // SAFETY: plain queries of windows that may be gone.
        unsafe {
            let mut at = POINT::default();
            let _ = GetCursorPos(&mut at);
            let screen = MonitorFromPoint(at, MONITOR_DEFAULTTONEAREST);
            wins.retain(|w| (!c.here || MonitorFromWindow(w.hwnd, MONITOR_DEFAULTTONEAREST) == screen) && (c.minimized || !IsIconic(w.hwnd).as_bool()));
        }
        // Those never used here keep Windows' order, behind the others.
        wins.sort_by_key(|e| self.used.iter().position(|h| *h == e.hwnd.0 as isize).unwrap_or(usize::MAX));
        self.wins = wins
            .into_iter()
            .map(|mut e| {
                if let Some(own) = photos::own(e.hwnd) {
                    e.key = own;
                }
                self.fetch_icon(&e);
                let hwnd = e.hwnd.0 as isize;
                let shot = self.shots.get(&hwnd).cloned();
                Win { hwnd, title: e.title, key: e.key, aspect: photos::aspect(e.hwnd), shot }
            })
            .collect();
        self.shots.retain(|h, _| self.wins.iter().any(|w| w.hwnd == *h));
        self.chosen = 0;
        self.rested.set(None);
    }

    fn shoot(&self) {
        for w in &self.wins {
            photos::shoot(w.hwnd, self.turn, self.send.clone(), self.me, WM_READY);
        }
    }

    /// A window was used now.
    fn used(&mut self, h: isize) {
        self.used.retain(|u| *u != h);
        self.used.insert(0, h);
    }

    fn fetch_icon(&self, e: &windows_list::Entry) {
        if !self.icons.contains_key(&e.key) {
            photos::icon(e, self.send.clone(), self.me, WM_READY);
        }
    }

    /// Takes in what the threads read.
    pub fn ready(&mut self, ui: &Ui) {
        while let Ok(desks) = self.desk_get.try_recv() {
            if !self.desk_film {
                self.desks = desks;
            }
        }
        while let Ok((turn, ready)) = self.get.try_recv() {
            match ready {
                Ready::Icon(key, i) => {
                    if let Ok(icon) = ui.paint.picture(i.width, i.height, &i.to_premultiplied_bgra()) {
                        self.icons.insert(key, icon);
                    }
                }
                Ready::Shot(hwnd, i) if turn == self.turn => {
                    if let Some(w) = self.wins.iter_mut().find(|w| w.hwnd == hwnd)
                        && let Ok(pic) = ui.paint.picture(i.width, i.height, &i.bgra)
                    {
                        self.shots.insert(hwnd, pic.clone());
                        w.shot = Some(pic);
                    }
                }
                Ready::Shot(..) => {}
            }
        }
    }

    fn cards(&self, room: (f32, f32), c: &Config) -> (Vec<Rect>, (f32, f32)) {
        let strip = self.strip_height();
        let aspects: Vec<f32> = self.wins.iter().map(|w| w.aspect).collect();
        let foot = if c.titles { FOOT } else { 0.0 };
        let high = if self.stays { 248.0 } else { [112.0, 154.0, 204.0][c.previews.min(2)] };
        let inner = (room.0, (room.1 - strip).max(120.0));
        let (cards, (w, h)) = layout(&aspects, inner, high, foot);
        let cards: Vec<Rect> = cards.into_iter().map(|k| k.shifted(0.0, strip)).collect();
        let min_w = if strip > 0.0 && self.desks.len() > 1 { (self.desks.len() as f32 * 138.0 + 96.0).min(room.0).max(w) } else { w };
        let dx = (min_w - w) / 2.0;
        let cards = cards.into_iter().map(|k| k.shifted(dx, 0.0)).collect();
        (cards, (min_w, h + strip))
    }

    pub fn draw(&mut self, ui: &Ui, r: Rect, c: &Config) -> Act {
        let mut act = Act::None;
        let mut shutting = None;
        let strip_h = self.strip_height();
        let mut drag_over = None;
        let mut dragging = false;
        let mut drop_move: Option<(usize, usize)> = None;
        let mut strip_act = None;

        if strip_h > 0.0 {
            self.ensure_wall(ui);
            let strip_room = Rect::new(r.x + PAD, r.y + 8.0, (r.w - 2.0 * PAD).max(60.0), strip_h);
            let lay = desks::layout_strip(strip_room, self.desks.len());
            if let Some(d) = self.desk_drag {
                if let Some(p) = ui.pointer.at {
                    dragging = d.moved || (p.x - d.from.x).hypot(p.y - d.from.y) > 8.0;
                    if dragging {
                        drag_over = desks::hit_card(&lay.cards, p);
                    }
                }
            }
            strip_act = desks::draw_strip(
                ui,
                &lay,
                &self.desks,
                self.desk_wall.as_ref(),
                dragging,
                drag_over,
                self.renaming.as_mut(),
            );
        }

        let cards: Vec<Rect> = self.cards((r.w + 0.5, r.h + 0.5), c).0.into_iter().map(|k| k.shifted(r.x, r.y)).collect();
        // A pointer that rests leaves the choice to the keys.
        if !dragging && ui.pointer.at != self.rested.replace(ui.pointer.at)
            && let Some(i) = cards.iter().position(|k| ui.over(*k))
        {
            self.chosen = i;
        }
        let Some(goal) = cards.get(self.chosen).copied() else {
            ui.paint.text(Rect::new(r.x, r.y + strip_h, r.w, (r.h - strip_h).max(20.0)), "No open windows", 16.0, Weight::Medium, Side::Middle, ui.ink.second);
            return self.apply_strip(ui, strip_act, c, act);
        };
        // The lens runs from card to card and stretches on the way.
        let lens = id("lens");
        let x = ui.spring(lens, 0, goal.center().x - r.x, 0.32, 0.78) + r.x;
        let y = ui.spring(lens, 1, goal.center().y - r.y, 0.32, 0.78) + r.y;
        let w = ui.spring(lens, 2, goal.w, 0.34, 0.8);
        let h = ui.spring(lens, 3, goal.h, 0.34, 0.8);
        let away = ((x - goal.center().x).hypot(y - goal.center().y) / 60.0).min(1.0);
        let spot = Rect::around(point(x, y), w + 10.0 * away, h - 8.0 * away);
        ui.paint.plate(spot, 24.0, if ui.white() { white(0.17) } else { black(0.12) });

        // Refract the glass beneath the cards. Titles, previews and controls stay sharp.
        if away > 0.004 && !ui.flat.get() {
            let look = Recipe { refraction: [-26.0 * away, 18.0, 0.0, 0.5 * away], ..Recipe::clear(away) };
            let _ = ui.board.pane(&Pane { look, opacity: ui::controls::landing(away), ..Pane::new(spot, 24.0, ui.tone()) });
        }

        for (i, (win, card)) in self.wins.iter().zip(&cards).enumerate() {
            let key = id(("win", win.hwnd));
            let shut = point(card.right() - RIM - 13.0, card.y + RIM + 13.0);
            let over_shut = ui.over(Rect::around(shut, 26.0, 26.0));
            let touch = ui.touch(key, *card);
            let dragged_me = dragging && self.desk_drag.is_some_and(|d| d.win == i);
            let photo = Rect::new(card.x + RIM, card.y + RIM, card.w - 2.0 * RIM, card.h - 2.0 * RIM - if c.titles { FOOT } else { 0.0 });
            let photo = photo.grown(-2.0 * touch.flex());
            if dragged_me {
                ui.paint.plate(photo, 14.0, faded(white(0.08), 0.7));
            }
            self::photo(ui, win.shot.as_ref(), self.icons.get(&win.key), photo, key);
            if c.titles {
                let foot = Rect::new(card.x + RIM, card.bottom() - RIM - FOOT + 8.0, card.w - 2.0 * RIM, FOOT - 4.0);
                let mut x = foot.x + 2.0;
                if let Some(icon) = self.icons.get(&win.key) {
                    ui.paint.image(Rect::around(point(x + 11.0, foot.center().y), 22.0, 22.0), icon, if dragged_me { 0.45 } else { 1.0 });
                    x += 30.0;
                }
                let weight = if i == self.chosen { Weight::Bold } else { Weight::Medium };
                ui.paint.text(Rect::new(x, foot.y, foot.right() - x, foot.h), &win.title, 13.5, weight, Side::Left, faded(ui.ink.text, if dragged_me { 0.45 } else { 1.0 }));
            }
            // Start dragging a card onto a desktop in Win+Tab.
            if self.stays && self.desks.len() > 1 && ui.pointer.pressed && ui.over(*card) && !over_shut && let Some(p) = ui.pointer.at {
                self.desk_drag = Some(Drag { win: i, from: p, moved: false });
            }
            // Its own close button comes with the pointer.
            let near = ui.spring(key, 9, if touch.hover && !dragging { 1.0 } else { 0.0 }, 0.2, 1.0);
            if over_shut && !dragging {
                ui.hint(&touch, "Close window", Rect::around(shut, 26.0, 26.0));
            }
            if near > 0.01 {
                ui.paint.disc(shut, 13.0 * (0.7 + 0.3 * near), faded(if over_shut { ui.ink.red } else { black(0.55) }, near));
                ui.paint.icon(shut, Icon::Close, 11.0, faded(WHITE, near), 0.0);
            }
            if touch.clicked && over_shut && !dragging {
                // SAFETY: a post to a window that may be gone. It closes as with its own button.
                let _ = unsafe { PostMessageW(Some(HWND(win.hwnd as _)), WM_CLOSE, WPARAM(0), LPARAM(0)) };
                shutting = Some(i);
            } else if touch.clicked && !dragging && self.renaming.is_none() {
                self.chosen = i;
                let _ = self.go.send(win.hwnd);
                act = Act::Close;
            }
        }
        // Handle ongoing / finished drag onto the desktop strip.
        if let Some(d) = self.desk_drag.as_mut() {
            if let Some(p) = ui.pointer.at {
                d.moved |= (p.x - d.from.x).hypot(p.y - d.from.y) > 8.0;
                if d.moved && !ui.pointer.released {
                    let ghost = Rect::around(p, 96.0, 60.0);
                    ui.paint.plate(ghost, 12.0, if ui.dark() { black(0.45) } else { white(0.65) });
                    ui.paint.ring(ghost, 12.0, 1.5, ui.ink.accent);
                    if let Some(w) = self.wins.get(d.win)
                        && let Some(icon) = self.icons.get(&w.key)
                    {
                        ui.paint.image(Rect::around(p, 30.0, 30.0), icon, 0.92);
                    }
                    ui.go_on(true);
                }
            }
            if ui.pointer.released {
                let done = self.desk_drag.take();
                if let (Some(d), Some(di)) = (done.filter(|d| d.moved), drag_over) {
                    drop_move = Some((d.win, di));
                }
            }
        }
        if let Some((wi, di)) = drop_move
            && let Some(win) = self.wins.get(wi)
        {
            if self.desk_film {
                if let Some(d) = self.desks.get_mut(di) {
                    d.windows.push([0.12, 0.14, 0.45, 0.55]);
                }
            } else {
                let _ = self.desk_send.send((DeskCmd::Move(win.hwnd, di), c.desktop_names.clone()));
            }
            if !self.desks.get(di).is_some_and(|d| d.current) {
                self.wins.remove(wi);
                self.chosen = self.chosen.min(self.wins.len().saturating_sub(1));
                ui.go_on(true);
            }
        }
        // The others close up; the pane stays for the next one.
        if let Some(i) = shutting {
            self.wins.remove(i);
            self.chosen = self.chosen.min(self.wins.len().saturating_sub(1));
            if self.wins.is_empty() {
                act = Act::Close;
            } else {
                ui.go_on(true);
            }
        }
        act = self.apply_strip(ui, strip_act, c, act);
        if matches!(act, Act::Close) {
            if self.renaming.take().is_some() {
                self.focusable(false);
            }
            self.live = false;
            self.desk_drag = None;
            crate::keys::clear_switching();
        }
        act
    }

    fn apply_strip(&mut self, ui: &Ui, strip_act: Option<StripAct>, c: &Config, act: Act) -> Act {
        let Some(what) = strip_act else { return act };
        match what {
            StripAct::Switch(i) => {
                if self.desk_film {
                    for (k, d) in self.desks.iter_mut().enumerate() {
                        d.current = k == i;
                    }
                } else {
                    let _ = self.desk_send.send((DeskCmd::Switch(i), c.desktop_names.clone()));
                }
                ui.go_on(true);
            }
            StripAct::Create => {
                if self.desk_film {
                    let n = self.desks.len() + 1;
                    self.desks.push(DeskInfo { id: format!("film-{n}"), name: format!("Desktop {n}"), current: false, windows: Vec::new() });
                } else {
                    let _ = self.desk_send.send((DeskCmd::Create, c.desktop_names.clone()));
                }
                ui.go_on(true);
            }
            StripAct::Close(i) => {
                if self.desks.len() > 1 {
                    if self.desk_film {
                        let cur = self.desks.get(i).is_some_and(|d| d.current);
                        self.desks.remove(i);
                        if cur && let Some(first) = self.desks.first_mut() {
                            first.current = true;
                        }
                    } else {
                        let _ = self.desk_send.send((DeskCmd::Close(i), c.desktop_names.clone()));
                    }
                    ui.go_on(true);
                }
            }
            StripAct::StartRename(i) => {
                if let Some(d) = self.desks.get(i) {
                    let field = Field::new(&d.name, d.name.chars().count());
                    self.renaming = Some((i, field));
                    self.focusable(true);
                    ui.go_on(true);
                }
            }
        }
        act
    }

    /// For the shots: Win+Tab with made-up desktops and windows (never switches real desktops).
    pub fn film_desks(&mut self, room: (f32, f32), c: &Config, desks: Vec<DeskInfo>, wins: Vec<Win>, wall: Option<ID2D1Bitmap1>) -> (f32, f32) {
        self.stays = true;
        self.live = true;
        self.desk_film = true;
        self.desks = desks;
        self.wins = wins;
        self.desk_wall = wall;
        self.desk_wall_loaded = Some(crate::window::WALLS.load(std::sync::atomic::Ordering::Relaxed));
        self.chosen = 0;
        self.cards(room, c).1
    }

    /// For the shots: windows of the PC, photographed before going on.
    pub fn film(&mut self, ui: &Ui, room: (f32, f32), c: &Config) -> (f32, f32) {
        self.read(c);
        self.shoot();
        std::thread::sleep(std::time::Duration::from_millis(900));
        self.ready(ui);
        self.chosen = 1.min(self.wins.len().saturating_sub(1));
        self.cards(room, c).1
    }

    pub fn choose(&mut self, i: usize) {
        self.chosen = i.min(self.wins.len().saturating_sub(1));
    }
}

/// A window's picture in `r`; its icon until the picture is there.
pub fn photo(ui: &Ui, shot: Option<&ID2D1Bitmap1>, icon: Option<&ID2D1Bitmap1>, r: Rect, key: ui::Id) {
    let seen = ui.spring_from(key, 8, 0.0, if shot.is_some() { 1.0 } else { 0.0 }, 0.22, 1.0).clamp(0.0, 1.0);
    ui.paint.plate(r, 14.0, if ui.white() { black(0.26) } else { black(0.06 + 0.2 * (1.0 - seen)) });
    if seen < 1.0
        && let Some(icon) = icon
    {
        ui.paint.image(Rect::around(r.center(), 48.0, 48.0), icon, 1.0 - seen);
    }
    if let Some(shot) = shot {
        // SAFETY: a plain query of our own bitmap.
        let size = unsafe { shot.GetPixelSize() };
        // Whole, in the middle; a window of another shape than its card gets the card's ground.
        let (w, h) = (size.width.max(1) as f32, size.height.max(1) as f32);
        let k = (r.w / w).min(r.h / h);
        let fits = (r.w - w * k).max(r.h - h * k) < 3.0;
        let at = if fits { r } else { Rect::around(r.center(), w * k, h * k) };
        ui.paint.rounded(at, 14.0_f32.min(at.shorter() / 4.0), seen, || ui.paint.image(at, shot, 1.0));
        ui.paint.ring(at, 14.0_f32.min(at.shorter() / 4.0), 1.0, faded(white(0.16), seen));
    }
}

/// One background thread for virtual desktop calls so COM failures never block or crash the UI.
fn desk_worker(to: isize) -> (Sender<(DeskCmd, Vec<(String, String)>)>, Receiver<Vec<DeskInfo>>) {
    let (tx, rx) = channel::<(DeskCmd, Vec<(String, String)>)>();
    let (out_tx, out_rx) = channel::<Vec<DeskInfo>>();
    let _ = std::thread::Builder::new().name("vdesk".into()).spawn(move || {
        while let Ok((cmd, custom)) = rx.recv() {
            if let Some(list) = desks::run_cmd(cmd, &custom, to) {
                let _ = out_tx.send(list);
                // SAFETY: a post without pointers to our float window.
                let _ = unsafe { PostMessageW(Some(HWND(to as _)), WM_READY, WPARAM(0), LPARAM(0)) };
            }
        }
    });
    (tx, out_rx)
}

/// The thread that brings windows forward. Of several asked for at once only the last one counts.
fn going() -> Sender<isize> {
    let (send, get) = channel::<isize>();
    let _ = std::thread::Builder::new().name("activate".into()).spawn(move || {
        while let Ok(mut h) = get.recv() {
            while let Ok(later) = get.try_recv() {
                h = later;
            }
            // SAFETY: a plain query.
            if unsafe { GetForegroundWindow() }.0 as isize != h {
                activate::activate(HWND(h as _));
            }
        }
    });
    send
}

/// A key of the switcher, from the hook.
pub fn key(float: HWND, what: usize) {
    use crate::keys::*;
    float::with(float, |f| {
        if matches!(what, NEXT | PREV | ALL) && matches!(&f.view, View::Switcher(s) if !s.live) {
            f.config = Config::load();
        }
        let (m, scale) = f.stands_on();
        let room = ((m.right - m.left) as f32 / scale * 0.88, (m.bottom - m.top) as f32 / scale * 0.82);
        let (open, config) = (f.is_open(), f.config.clone());
        let View::Switcher(s) = &mut f.view else { return };
        let mut show = None;
        match what {
            NEXT | PREV | ALL => {
                if !s.live {
                    (s.live, s.stays) = (true, what == ALL);
                    s.read(&config);
                    if what == ALL && desks::supported() {
                        let _ = s.desk_send.send((DeskCmd::Refresh, config.desktop_names.clone()));
                    }
                    s.size = s.cards(room, &config).1;
                    show = Some(s.size).filter(|_| !s.wins.is_empty() && (what == ALL || crate::keys::alt_down()));
                    // SAFETY: a plain query.
                    let front = unsafe { GetForegroundWindow() }.0 as isize;
                    // From one window to the one before it; from the bare desktop to the last one.
                    let on = s.used.first().or(s.wins.first().map(|w| &w.hwnd)).copied();
                    let in_one = s.wins.first().is_some_and(|w| Some(w.hwnd) == on && (w.hwnd == front || s.used.first() == Some(&w.hwnd) && s.busy(front)));
                    s.chosen = match what {
                        PREV => s.wins.len().saturating_sub(1),
                        NEXT if in_one => 1 % s.wins.len().max(1),
                        _ => 0,
                    };
                } else if what == ALL {
                    s.live = false;
                    f.close();
                    return;
                } else {
                    let n = s.wins.len().max(1);
                    s.chosen = (s.chosen + if what == NEXT { 1 } else { n - 1 }) % n;
                }
            }
            UP | DOWN if s.live => s.chosen = vertical(&s.cards(room, &config).0, s.chosen, what == DOWN),
            DONE | CANCEL => {
                if what == DONE && s.live && s.stays && crate::keys::alt_down() {
                    return;
                }
                if what == DONE && s.live {
                    if let Some(h) = s.wins.get(s.chosen).map(|w| w.hwnd) {
                        s.used(h);
                        let _ = s.go.send(h);
                    }
                }
                s.live = false;
                if open {
                    f.close();
                } else {
                    s.wins.clear();
                }
            }
            _ => {}
        }
        if let Some(size) = show {
            let _ = f.show(size, 0.5);
            if let View::Switcher(s) = &mut f.view {
                s.shoot();
            }
        }
        f.again();
    });
}

/// Another window came to the front.
pub fn front(float: HWND, fg: HWND) {
    let fg = fg.0 as isize;
    let off = float::with(float, |f| {
        let View::Switcher(s) = &mut f.view else { return false };
        if s.live {
            // What was asked for just now arrives late; anything else ends the choice.
            return !s.used.iter().take(3).any(|h| *h == fg) && !s.wins.iter().any(|w| w.hwnd == fg);
        }
        if windows_list::entry(HWND(fg as _), HWND(s.me as _)).is_some() {
            s.used(fg);
        }
        false
    });
    if off == Some(true) {
        cancel(float);
    }
}

/// Something else was clicked, or came to the front by itself: the choice is off.
pub fn cancel(float: HWND) {
    key(float, crate::keys::CANCEL);
}

/// The pane is gone: the next Alt+Tab starts anew.
impl Switcher {
    /// Whether the front window is one of the shell's own passing ones, not the bare desktop.
    fn busy(&self, front: isize) -> bool {
        !crate::photos::desktop(front)
    }

    pub fn rest(&mut self) {
        if !self.live {
            self.wins.clear();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_wallpaper_of_a_card_is_small() {
        let i = card(shelldata::Image { width: 3840, height: 2160, bgra: [10, 20, 30, 255].repeat(3840 * 2160) });
        assert_eq!((i.width, i.height, i.bgra.len()), (548, 308, 548 * 308 * 4));
        assert!(i.bgra.chunks(4).all(|p| p == [10, 20, 30, 255]));
        assert_eq!(card(shelldata::Image { width: 300, height: 200, bgra: vec![1; 240_000] }).width, 300);
    }

    #[test]
    fn every_window_fits_on_the_pane_and_on_the_screen() {
        for n in [1, 2, 5, 9, 24, 60] {
            let aspects: Vec<f32> = (0..n).map(|i| [1.78, 0.6, 1.2, 3.4][i % 4]).collect();
            let (cards, size) = layout(&aspects, (1600.0, 860.0), 154.0, FOOT);
            assert_eq!(cards.len(), n);
            assert!(size.0 <= 1600.5 && (size.1 <= 860.5 || n == 60), "{n}: {size:?}");
            for c in &cards {
                assert!(c.x >= PAD - 0.5 && c.right() <= size.0 - PAD + 0.5 && c.bottom() <= size.1 - PAD + 0.5);
            }
        }
    }

    #[test]
    fn up_and_down_reach_the_nearest_card_of_the_next_row() {
        let (cards, _) = layout(&[1.6; 8], (1000.0, 900.0), 154.0, FOOT);
        let below = vertical(&cards, 0, true);
        assert!(cards[below].y > cards[0].y && cards[below].x <= cards[0].x + 1.0);
        assert_eq!(vertical(&cards, below, false), 0);
        assert_eq!(vertical(&cards, 0, false), 0);
    }
}

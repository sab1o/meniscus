//! The dock as it is set, small, over the user's own wallpaper: drawn by what draws the dock itself.

use crate::config::Config;
use crate::dock::{self, Clock, Dock};
use crate::now::State;
use crate::scene::{self, Entry};
use render::glass::board::Pane;
use render::glass::recipe::Recipe;
use shelldata::Image;
use std::cell::{Cell, RefCell};
use std::sync::mpsc::{Receiver, channel};
use ui::ink::white;
use ui::{Rect, Ui, id};
use windows::Win32::Graphics::Direct2D::ID2D1Bitmap1;

/// How high it is, with the dock along the foot of the screen and at its side, and how large at most against the dock on
/// the screen.
const TALL: [f32; 2] = [176.0, 320.0];
const LARGEST: f32 = 0.84;
/// Pixels across the wallpaper that is kept for it.
const WIDE: u32 = 1600;

/// What it shows, read beside the window once its page is looked at.
#[derive(Default)]
pub struct Small {
    comes: RefCell<Option<Receiver<(Option<Image>, Vec<crate::art::App>)>>>,
    wall: RefCell<Option<(ID2D1Bitmap1, f32)>>,
    apps: RefCell<Vec<Entry>>,
    state: Cell<State>,
    there: Cell<bool>,
    /// What it showed last: its box, how large, and where the dock was to be.
    last: RefCell<Option<(Config, Rect, f32, Dock)>>,
}

/// How high the preview is now.
pub fn tall(ui: &Ui, c: &Config) -> f32 {
    ui.length(id("small dock"), 2, TALL[usize::from(!dock::lies(c.edge))], 0.34, 0.9)
}

impl Small {
    /// `waits`: for pictures, which show it whole.
    fn read(&self, ui: &Ui, c: &Config, waits: bool) {
        let mut comes = self.comes.borrow_mut();
        let from = comes.get_or_insert_with(|| {
            let (online, wired, _) = crate::boot::seen().unwrap_or((true, false, false));
            self.state.set(State { sound: Some((0.7, false)), online, wired, battery: crate::window::battery(), ..Default::default() });
            let (to, from) = channel();
            let _ = std::thread::Builder::new().name("small dock".into()).spawn(move || {
                // SAFETY: COM for this thread, for as long as it lives.
                let _ = unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_APARTMENTTHREADED) };
                let _ = to.send((shelldata::wallpaper::small(WIDE), crate::boot::dock()));
            });
            from
        });
        let got = if waits { from.recv().map_err(|_| std::sync::mpsc::TryRecvError::Disconnected) } else { from.try_recv() };
        match got {
            Ok((wall, apps)) => {
                *self.wall.borrow_mut() = wall.and_then(|w| Some((ui.board.upload_solid(w.width, w.height, &w.bgra).ok()?, w.width as f32 / w.height as f32)));
                let mut apps: Vec<Entry> = apps.into_iter().filter_map(|a| scene::entry(ui, a).ok()).collect();
                scene::by_hand(&mut apps, &c.order, |_| true);
                *self.apps.borrow_mut() = apps;
                self.there.set(true);
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => ui.go_on(true),
            Err(_) => {}
        }
    }

    pub fn draw(&self, ui: &Ui, r: Rect, c: &Config, waits: bool) {
        self.read(ui, c, waits);
        let there = self.there.get();
        let seen = ui.spring(id("small dock"), 1, if there { 1.0 } else { 0.0 }, 0.3, 1.0).clamp(0.0, 1.0);
        let mut state = self.state.get();
        state.battery = state.battery.filter(|_| c.corner[crate::config::BATTERY]);
        let all = self.apps.borrow();
        // As many of the apps as a small screen has room for. The bin is the last.
        let (bin, apps): (Vec<&Entry>, Vec<&Entry>) = all.iter().partition(|a| a.path == crate::art::BIN);
        let most = if dock::lies(c.edge) { 12 } else { 5 };
        let apps: Vec<&Entry> = apps.into_iter().take(most).chain(bin.into_iter().filter(|_| c.dock_bin)).collect();

        ui.paint.rounded(r, 26.0, 1.0, || {
            ui.paint.plate(r, 0.0, if ui.dark() { [0.07, 0.2, 0.33, 1.0] } else { [0.55, 0.77, 0.93, 1.0] });
            let wall = self.wall.borrow();
            if let Some((picture, wide)) = &*wall {
                // The foot of it or its top, where the dock is; beside the dock its middle.
                let h = (r.w * 9.0 / 16.0).max(r.w / wide).max(r.h);
                let over = (r.h - h) * (1.0 - 0.5 * ui.spring(id("small dock"), 3, match c.edge { 0 => 0.0, dock::TOP => 2.0, _ => 1.0 }, 0.34, 1.0));
                let w = h * wide;
                ui.paint.image(Rect::new(r.x + (r.w - w) / 2.0, r.y + over, w, h), picture, seen);
            }
        });
        // It is there at once where it belongs, and glides only when something is set.
        if !there {
            return;
        }

        // As large as there is room for, along the foot of the screen or along its side: as long as it is, and some more.
        let k = dock::scale(c);
        let need = Dock::long(apps.len(), c, &state) + if dock::lies(c.edge) { 60.0 * k } else { 24.0 };
        let key = id("small dock");
        // The same as it was, in a box of another size: that is one picture, which goes along with the box.
        let mut last = self.last.borrow_mut();
        let goal = |r: Rect| {
            let z = ((if dock::lies(c.edge) { r.w } else { r.h }) / need).min(LARGEST);
            (z, Dock::place(Rect::new(0.0, 0.0, r.w / z, r.h / z), apps.len(), c, &state))
        };
        let (to, dock) = goal(r);
        if let Some((was, on, z, old)) = &*last
            && *was == *c
            && (on.w, on.h) != (r.w, r.h)
        {
            ui.shift(key, 0, to - z);
            dock.carry(ui, old);
        }
        // At another edge it comes up there, without leaving the picture.
        if last.as_ref().is_some_and(|l| l.0.edge != c.edge) {
            ui.put(key, 0, to);
            ui.put(key, 4, 0.0);
        }
        let seen = seen * ui.spring_from(key, 4, 1.0, 1.0, 0.4, 1.0).clamp(0.0, 1.0);
        let z = ui.spring(key, 0, to, 0.3, 1.0).max(0.05);
        let d = Dock::gliding(ui, &dock, 0.3, 5.0).small(r, z);
        *last = Some((c.clone(), r, to, dock));

        let tone = ui.tone();
        let glass = |r: Rect, by: f32| {
            let seen = seen * by;
            if r.w > 1.0 && r.h > 1.0 && seen > 0.01 {
                let _ = ui.board.pane(&Pane { opacity: seen, look: Recipe::sized(tone, r.shorter() / z), ..Pane::new(r, r.shorter() / 2.0, tone) });
            }
        };
        glass(d.launcher, 1.0 - d.joined);
        glass(d.apps, 1.0);
        glass(d.now, 1.0);
        ui.paint.rounded(r, 26.0, seen, || {
            dock::launcher_face(ui, d.launcher, Default::default());
            for (i, app) in apps.iter().enumerate() {
                let at = d.icon(i, 0.0);
                dock::app_face(ui, at, app);
                if app.running {
                    ui.paint.disc(d.foot(d.axis(at.center())), 2.0 * d.k, white(0.8));
                }
            }
            let [time, date, ..] = scene::clock();
            let time = if c.seconds && dock::lies(c.edge) { shelldata::clock::exact() } else { time };
            let clock = Clock { long: "", time: &time, counts: c.seconds, tall: !dock::lies(c.edge), tray: false, date: if c.date { &date } else { "" }, state: &state };
            if d.cornered() {
                dock::now_face(ui, d.now, &d.parts, &clock, [0.0; 5]);
            }
        });
    }
}

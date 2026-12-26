//! Notification area shared by the shell host and the standalone desktop preview.
pub mod host;
pub mod preview;
pub mod sharp;
pub mod theirs;
use ui::{Icon, Rect, Side, Ui, Weight, id, point};
use windows::Win32::Graphics::Direct2D::ID2D1Bitmap1;

pub const WIDTH: f32 = 304.0;
const STEP: f32 = 52.0;
const COLS: usize = 5;

#[derive(Clone, Debug)]
pub enum Target {
    Hosted(taskbar::tray::Icon),
    Preview(preview::Target),
}

impl Target {
    /// Whether the tray stays open over a click on it: over a right one, for the app's menu.
    pub fn stays(&self, right: bool) -> bool {
        right && matches!(self, Self::Hosted(_))
    }

    pub fn activate(self, hwnd: windows::Win32::Foundation::HWND, right: bool) {
        match self {
            Self::Preview(t) => preview::request(hwnd, Some((t, right))),
            Self::Hosted(icon) => {
                use taskbar::tray::Event::*;
                let mut at = windows::Win32::Foundation::POINT::default();
                // SAFETY: the pointer is local, only the coordinates are forwarded.
                let _ = unsafe { windows::Win32::UI::WindowsAndMessaging::GetCursorPos(&mut at) };
                for event in if right { [RightDown, RightUp] } else { [LeftDown, LeftUp] } {
                    taskbar::forward_tray(&icon, event, at.x, at.y);
                }
            }
        }
    }
}

/// What an icon says of itself, else its program.
fn called(i: &taskbar::tray::Icon) -> String {
    let tip = i.tip.lines().next().unwrap_or("").trim();
    if !tip.is_empty() {
        return tip.into();
    }
    let mut pid = 0;
    // SAFETY: reads the owner of a window that may be gone.
    unsafe { windows::Win32::UI::WindowsAndMessaging::GetWindowThreadProcessId(windows::Win32::Foundation::HWND(i.hwnd as _), Some(&mut pid)) };
    let exe = (pid != 0).then(|| shelldata::items::process_path(pid)).flatten();
    exe.and_then(|e| Some(std::path::Path::new(&e).file_stem()?.to_string_lossy().into_owned())).unwrap_or_else(|| "Tray app".into())
}

/// How large a tray icon stands, in DIPs.
const ICON: f32 = 26.0;

/// An icon made for this screen's pixels, and the one it takes the place of.
struct Picture {
    bitmap: ID2D1Bitmap1,
    was: Option<ID2D1Bitmap1>,
    /// Its pixels, to tell whether it changed.
    seen: u64,
    /// Found in large, or large enough from the start.
    sharp: bool,
}

/// The colour of the mark beside our own drawing: Windows Security's word about how things are, and an update that waits.
fn state(name: &str) -> Option<[f32; 4]> {
    let name = name.to_lowercase();
    if drawn(&name) == Some(Icon::Refresh) {
        Some([0.98, 0.69, 0.1, 1.0])
    } else if !name.starts_with("windows security") {
        None
    } else if name.contains("no actions needed") {
        Some([0.2, 0.72, 0.35, 1.0])
    } else {
        (name.contains("action") || name.contains("threat")).then_some([0.98, 0.69, 0.1, 1.0])
    }
}

/// Our own drawing for Windows' icons of which no large picture was found.
fn drawn(name: &str) -> Option<Icon> {
    let name = name.to_lowercase();
    if name.starts_with("windows security") {
        Some(Icon::Shield)
    } else if name.starts_with("bluetooth") {
        Some(Icon::Bluetooth)
    } else if name.starts_with("safely remove") {
        Some(Icon::Eject)
    } else if name.contains("update") || name.contains("restart") {
        Some(Icon::Refresh)
    } else if name.starts_with("speakers") || name.starts_with("headphones") {
        Some(if name.contains("muted") { Icon::Mute } else { Icon::Sound })
    } else {
        None
    }
}

#[derive(Default)]
pub struct Tray {
    icons: Vec<(Target, String, Option<Picture>)>,
    pub hosted: bool,
    loaded: bool,
    page: usize,
}
impl Tray {
    /// Feed on add, modify or delete from the shell's notification host.
    pub fn hosted(&mut self, ui: &Ui, host: &taskbar::tray::Tray) {
        self.hosted = true;
        self.update(
            ui,
            host.icons.iter().filter(|i| !i.hidden).map(|i| {
                (Target::Hosted(i.clone()), called(i), sharp::hosted(i.hicon, i.hwnd))
            }),
        );
    }

    pub fn ready(&mut self, ui: &Ui) {
        if self.hosted {
            return;
        }
        if let Some(list) = preview::RESULT.lock().ok().and_then(|mut l| l.take()) {
            self.update(ui, list.into_iter().map(|(t, name, image)| (Target::Preview(t), name, image)));
        }
    }

    fn update(&mut self, ui: &Ui, list: impl Iterator<Item = (Target, String, Option<shelldata::Image>)>) {
        let target = (ICON * ui.board.scale).round() as u32;
        let mut before = std::mem::take(&mut self.icons);
        self.icons = list
            .enumerate()
            .map(|(i, (t, name, image))| {
                let picture = image.and_then(|p| {
                    use std::hash::{Hash, Hasher};
                    let mut h = std::hash::DefaultHasher::new();
                    p.bgra.hash(&mut h);
                    let fitted = sharp::fit(&p, target);
                    let bitmap = ui.paint.picture(fitted.width, fitted.height, &fitted.to_premultiplied_bgra()).ok()?;
                    let old = before.iter_mut().find(|o| o.1 == name).and_then(|o| o.2.take());
                    // Another picture than before comes softly over it.
                    let was = old.filter(|o| o.seen != h.finish()).map(|o| o.bitmap);
                    if was.is_some() {
                        ui.put(id(("tray-new", &name, i % 20)), 0, 0.0);
                    }
                    Some(Picture { bitmap, was, seen: h.finish(), sharp: p.width >= target })
                });
                (t, name, picture)
            })
            .collect();
        self.loaded = true;
        self.page = self.page.min(self.pages() - 1);
    }
    fn pages(&self) -> usize {
        self.icons.len().div_ceil(20).max(1)
    }
    pub fn height(&self) -> f32 {
        let rows = if self.loaded { self.icons.len().div_ceil(COLS).clamp(1, 4) } else { 3 };
        90.0 + rows as f32 * STEP
    }
    pub fn draw(&mut self, ui: &Ui, r: Rect) -> Option<(Target, bool)> {
        let title = Rect::new(r.x + 26.0, r.y + 15.0, r.w - 52.0, 30.0);
        ui.paint.text(title, "System tray", 17.0, Weight::Bold, Side::Left, ui.ink.text);
        if self.pages() > 1 {
            for i in 0..2 {
                let at = point(title.right() - 44.0 + 32.0 * i as f32, title.center().y);
                let t = ui.touch(id(("tray-page", i)), Rect::around(at, 32.0, 32.0));
                ui.paint.icon(at, if i == 0 { Icon::Left } else { Icon::Right }, 16.0, ui.ink.text, t.t);
                if t.clicked {
                    self.page = (self.page + if i == 0 { self.pages() - 1 } else { 1 }) % self.pages();
                }
            }
        }
        let (mut caption, mut picked) = (None, None);
        // Read at last, or another page of them: they come up.
        let come = ui.spring_from(id(("tray-in", self.loaded, self.page)), 0, 0.0, 1.0, 0.24, 1.0).clamp(0.0, 1.0);
        for (i, (target, name, picture)) in self.icons.iter().skip(self.page * 20).take(20).enumerate() {
            let p = point(r.x + 48.0 + (i % COLS) as f32 * STEP, r.y + 76.0 + (i / COLS) as f32 * STEP);
            let a = Rect::around(p, 48.0, 48.0);
            let t = ui.touch(id(("tray-icon", name, i)), a);
            ui.paint.plate(a, 16.0, ui::ink::faded(ui.ink.hover, (0.35 + t.wash) * come));
            let own = drawn(name).filter(|_| picture.as_ref().is_none_or(|p| !p.sharp));
            if let Some(own) = own {
                ui.paint.icon(p, own, 22.0, ui::ink::faded(ui.ink.text, come), t.t);
                if let Some(mark) = state(name) {
                    ui.paint.plate(Rect::around(point(p.x + 8.0, p.y + 8.0), 9.0, 9.0), 4.5, ui::ink::faded(mark, come));
                }
            } else if let Some(picture) = picture {
                // On whole pixels and at its own size, or it blurs.
                let new = ui.spring_from(id(("tray-new", name, i)), 0, 1.0, 1.0, 0.3, 1.0).clamp(0.0, 1.0);
                let draw = |bitmap: &ID2D1Bitmap1, opacity| {
                    let scale = ui.board.scale;
                    // SAFETY: a bitmap tells its own size.
                    let px = unsafe { bitmap.GetPixelSize() }.width as f32;
                    let size = (px - t.flex() * 2.0) / scale;
                    let snap = |v: f32| ((v - size / 2.0) * scale).round() / scale;
                    ui.paint.image(Rect::new(snap(p.x), snap(p.y), size, size), bitmap, opacity);
                };
                if let Some(was) = picture.was.as_ref().filter(|_| new < 0.99) {
                    draw(was, (1.0 - new) * come);
                }
                draw(&picture.bitmap, new * come);
            } else if name == "Tray app" {
                ui.paint.icon(p, Icon::Grid, 20.0, ui.ink.text, t.t);
            } else {
                let initial = name.chars().next().unwrap_or('?').to_uppercase().to_string();
                ui.paint.text(a, &initial, 17.0, Weight::Bold, Side::Middle, ui.ink.text);
            }
            if t.hover {
                caption = Some(name.as_str());
            }
            if t.clicked || (t.hover && ui.pointer.menu) {
                // The others are drawn nevertheless: the tray may stay.
                picked = Some((target.clone(), ui.pointer.menu));
            }
        }
        if !self.loaded {
            let seen = ui::controls::wait_seen(ui, id("tray-wait"));
            if seen > 0.01 {
                for i in 0..5 {
                    let p = point(r.x + 48.0 + (i % COLS) as f32 * STEP, r.y + 76.0 + (i / COLS) as f32 * STEP);
                    ui.paint.plate(Rect::around(p, 48.0, 48.0), 16.0, ui::ink::faded(ui.ink.hover, 0.45 * seen));
                }
            }
            return None;
        }
        let status = if self.icons.is_empty() { "No tray icons available" } else { "Background apps" };
        let box_rect = if self.icons.is_empty() && caption.is_none() {
            Rect::new(r.x + 20.0, r.y + 42.0, r.w - 40.0, (r.h - 54.0).max(22.0))
        } else {
            Rect::new(r.x + 20.0, r.bottom() - 38.0, r.w - 40.0, 22.0)
        };
        ui.paint.text(
            box_rect,
            caption.unwrap_or(status),
            13.0,
            Weight::Medium,
            Side::Middle,
            ui.ink.second,
        );
        picked
    }
}

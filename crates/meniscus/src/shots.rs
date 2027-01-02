//! Moments of the desktop as picture files, drawn without a window: to look at the design, and to
//! compare two versions of it.

mod kinds;
mod lists;
mod press;
mod shown;
mod video;

use crate::art;
use crate::config::Config;
use crate::scene::{Open, Scene};
use crate::show::Page as _;
use std::path::Path;
use ui::{Point, point};
use windows::Win32::Foundation::GENERIC_WRITE;
use windows::Win32::Graphics::Imaging::*;
use windows::Win32::System::Com::*;
use windows_core::{HSTRING, Result};

const SIZE: (u32, u32) = (1920, 1080);
const FRAME: f32 = 1.0 / 120.0;

struct Film<'a> {
    scene: Scene,
    folder: &'a Path,
}

impl Film<'_> {
    fn run(&mut self, seconds: f32) -> Result<()> {
        for _ in 0..(seconds / FRAME).round() as usize {
            self.scene.frame(FRAME)?;
        }
        Ok(())
    }

    /// The scene stops asking for frames once everything arrived.
    fn rests(&mut self) -> Result<()> {
        for n in 0..600 {
            if !self.scene.frame(FRAME)? {
                println!("at rest after {:.2} s", n as f32 * FRAME);
                return Ok(());
            }
        }
        println!("NEVER AT REST");
        Ok(())
    }

    /// What lies in `r` of the picture must not change from here on, apart from fading.
    fn settles(&mut self, what: Open) -> Result<()> {
        self.scene.toggle(Some(what));
        while self.scene.landing() {
            self.scene.frame(FRAME)?;
        }
        self.scene.frame(FRAME)?;
        let before = self.scene.ui.board.read()?;
        self.run(0.6)?;
        let after = self.scene.ui.board.read()?;
        let off = before.iter().zip(&after).filter(|(a, b)| a.abs_diff(**b) > 40).count();
        println!("{what:?}: {off} values moved after it landed");
        Ok(())
    }

    fn closing(&mut self, name: &str) -> Result<()> {
        self.scene.ui.pointer.at = None;
        self.scene.toggle(None);
        for i in 0..8 {
            self.run([0.05, 0.05, 0.06, 0.06, 0.08, 0.1, 0.15, 0.25][i])?;
            self.save(&format!("{name}-{i}"))?;
        }
        self.rests()
    }

    fn point(&mut self, at: Point) {
        self.scene.ui.pointer.at = Some(at);
    }

    fn press(&mut self, down: bool) {
        let p = &mut self.scene.ui.pointer;
        (p.down, p.pressed, p.released) = (down, down, !down);
    }

    fn save(&mut self, name: &str) -> Result<()> {
        write(&self.folder.join(format!("{name}.png")), self.scene.ui.board.size(), &self.scene.ui.board.read()?)
    }
}

/// Optional screen size (`MENISCUS_SCREEN=1366x768`) and scale (`MENISCUS_SCALE=1.5`) for shots.
fn target_env() -> ((u32, u32), f32) {
    let size = std::env::var("MENISCUS_SCREEN")
        .ok()
        .and_then(|s| s.split_once('x').and_then(|(w, h)| Some((w.trim().parse().ok()?, h.trim().parse().ok()?))))
        .filter(|&(w, h)| w >= 640 && h >= 480)
        .unwrap_or(SIZE);
    let scale = std::env::var("MENISCUS_SCALE")
        .ok()
        .and_then(|s| s.trim().parse::<f32>().ok())
        .filter(|s| (0.75..=3.0).contains(s))
        .unwrap_or(1.0);
    (size, scale)
}

pub fn run(folder: &Path, dark: bool) -> Result<()> {
    // SAFETY: COM for this thread, for as long as the program runs.
    unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()? };
    let _ = std::fs::create_dir_all(folder);
    let wall = std::env::var_os("MENISCUS_WALL").and_then(|p| crate::viewer::picture(&p.to_string_lossy()));
    if let Some(wall) = wall.or_else(shelldata::wallpaper::now) {
        crate::ground::give(&wall);
    }
    if folder.ends_with("tasks") {
        let dev = render::Device::new()?;
        return crate::tasks::film(&dev, dark, &|name, size, pixels| write(&folder.join(format!("{name}.png")), size, pixels));
    }
    if folder.ends_with("tongue") {
        return tongue(dark, folder);
    }
    if folder.ends_with("settings") {
        return settings(dark, folder);
    }
    if folder.ends_with("side") {
        return sides(dark, folder);
    }
    if folder.ends_with("press") {
        return press::film(dark, folder);
    }
    if folder.ends_with("shown") {
        return shown::run(folder, dark);
    }
    if folder.ends_with("acts") {
        return acts(dark, folder);
    }
    if folder.ends_with("turns") {
        return turns(dark, folder);
    }
    if folder.ends_with("start") {
        return crate::starting::run(folder, dark);
    }
    if folder.ends_with("arrive") {
        let dev = render::Device::new()?;
        return crate::starting::arrive(&dev, dark, &|name, ui| write(&folder.join(format!("{name}.png")), ui.board.size(), &ui.board.read()?));
    }
    if folder.ends_with("cpu") {
        return crate::cpu::run(dark);
    }
    if folder.ends_with("rest") {
        return crate::heaps::rest(dark);
    }
    if folder.ends_with("peak") {
        return crate::heaps::peak(dark);
    }
    if folder.ends_with("many") {
        return crate::heaps::many(dark);
    }
    if folder.ends_with("mem") {
        return crate::heaps::mem(dark);
    }
    if folder.ends_with("touch") {
        return crate::heaps::touch(dark);
    }
    if folder.ends_with("wear") {
        return crate::heaps::wear(dark);
    }
    if folder.ends_with("page") {
        return crate::heaps::page(dark);
    }
    let (size, scale) = target_env();
    crate::heaps::report("start");
    let mut scene = Scene::new(&render::Device::new()?, size, scale, dark)?;
    crate::heaps::report("scene");
    scene.config = Config { nearby: true, ..Config::default() };
    let dev = scene.ui.board.device().clone();
    let mut read = art::read();
    // Glass over a picture of one's own choice.
    if let Some(p) = std::env::var_os("MENISCUS_WALL") {
        read.wallpaper = crate::viewer::picture(&p.to_string_lossy());
    }
    crate::heaps::report("read");
    let all = scene.entries(std::mem::take(&mut read.all));
    let stock = scene.stock(read)?;
    scene.furnish(stock);
    scene.apps(std::rc::Rc::new(all));
    crate::heaps::report("stock");
    let mut film = Film { scene, folder };
    film.run(0.1)?;
    dev.trim();
    crate::heaps::report("dock, trimmed");
    if crate::heaps::reports() {
        return Ok(());
    }
    film.save("0-desktop")?;
    if folder.ends_with("corners") {
        film.scene.config.apart = true;
        gone_corner(&mut film)?;
        corners(&mut film)?;
        return all_corners(&mut film);
    }
    if folder.ends_with("pages") {
        calendar(&mut film)?;
        film.scene.config.apart = true;
        corners(&mut film)?;
        panels(&mut film)?;
        return pages(&mut film);
    }
    if folder.ends_with("more") {
        return more_shots(&mut film);
    }
    if folder.ends_with("snip") {
        film.run(2.0)?;
        let screen = (film.scene.ui.board.read()?, SIZE.0, SIZE.1);
        let to = film.folder;
        return crate::snip::film(&film.scene.ui.board.device().clone(), film.scene.ui.dark(), screen, &|name, ui| write(&to.join(format!("s-{name}.png")), ui.board.size(), &ui.board.read()?));
    }
    if folder.ends_with("toasts") {
        film.run(2.0)?;
        let all = film.scene.ui.board.read()?;
        let (w, h) = ((crate::toast::ROOM) as u32, 620u32);
        let px: Vec<u8> = (SIZE.1 - h - 90..SIZE.1 - 90).flat_map(|y| all[((y * SIZE.0 + SIZE.0 - w) * 4) as usize..((y * SIZE.0 + SIZE.0) * 4) as usize].to_vec()).collect();
        let to = film.folder;
        let dev = film.scene.ui.board.device().clone();
        crate::busy::film(&dev, film.scene.ui.dark(), &px, (w, h), &|name, ui| write(&to.join(format!("{name}.png")), ui.board.size(), &ui.board.read()?))?;
        return crate::toast::film(&film.scene.ui.board.device().clone(), film.scene.ui.dark(), &px, (w, h), &|name, ui| write(&to.join(format!("{name}.png")), ui.board.size(), &ui.board.read()?));
    }
    if folder.ends_with("lifts") {
        return lifts(&film);
    }
    if folder.ends_with("viewer") {
        return viewer(&mut film);
    }
    if folder.ends_with("player") {
        return player(&film);
    }
    if folder.ends_with("menus") {
        dock_follows_the_glass(&mut film)?;
        return menus(&mut film);
    }
    if folder.ends_with("kinds") {
        let dev = film.scene.ui.board.device().clone();
        return kinds::film(&dev, dark, folder);
    }
    if folder.ends_with("middle") {
        return middle(&mut film);
    }
    if folder.ends_with("pours") {
        return pours(&mut film);
    }
    if folder.ends_with("shut") {
        return shut(&mut film);
    }
    if folder.ends_with("edges") {
        return edges(&mut film);
    }
    if folder.ends_with("merge") {
        return merge(&mut film);
    }
    if folder.ends_with("floats") {
        return floats(&mut film);
    }
    if folder.ends_with("motion") {
        return motion(&mut film);
    }
    if folder.ends_with("video") {
        return video::film(&mut film);
    }
    if folder.ends_with("swap") {
        return swap(&mut film);
    }
    if folder.ends_with("launch") {
        return launch(&mut film);
    }
    if folder.ends_with("glass") {
        return glass(&mut film);
    }
    if folder.ends_with("joined") {
        return joined(&mut film);
    }
    if folder.ends_with("hill") {
        return hill(&mut film);
    }
    if folder.ends_with("handy") {
        return handy(&mut film);
    }
    if folder.ends_with("run") {
        return run_box(&mut film);
    }
    if folder.ends_with("boxes") {
        return box_shots(&mut film);
    }
    if folder.ends_with("emoji") {
        return emoji_shots(&mut film);
    }
    if folder.ends_with("now") {
        return now_extra_shots(&mut film);
    }
    if folder.ends_with("glow") {
        return video::glow(&mut film);
    }
    if folder.ends_with("lights") {
        return lights(&mut film);
    }
    if folder.ends_with("plays") {
        return plays(&mut film);
    }
    if folder.ends_with("arrow") {
        film.scene.config.corner = [true; crate::config::CORNER.len()];
        film.run(1.0)?;
        film.save("a-shut")?;
        film.scene.toggle(Some(Open::Tray));
        for i in 0..4 {
            film.run(0.05)?;
            film.save(&format!("a-opens{i}"))?;
        }
        film.run(1.0)?;
        film.save("a-open")?;
        film.scene.toggle(Some(Open::Tray));
        film.run(1.0)?;
        return film.save("a-shut-again");
    }
    if folder.ends_with("arrows") {
        return lists::arrows(&mut film);
    }
    if folder.ends_with("lists") {
        return lists::film(&mut film);
    }
    if folder.ends_with("rows") {
        return lists::rows(&mut film);
    }
    if folder.ends_with("scales") {
        film.scene.now.room = film.scene.ui.board.bounds().h;
        film.run(1.0)?;
        film.save("s-dock")?;
        film.scene.toggle(Some(Open::Launcher));
        film.run(1.0)?;
        film.save("s-launcher")?;
        film.scene.toggle(Some(Open::Now));
        film.run(1.0)?;
        film.save("s-now")?;
        film.scene.toggle(Some(Open::Run));
        film.run(1.0)?;
        film.save("s-run")?;
        film.scene.toggle(Some(Open::Tools));
        film.run(1.0)?;
        return film.save("s-tools");
    }
    if folder.ends_with("words") {
        use crate::wifi::{Auth, Net, Read};
        let names = [
            "Donaudampfschifffahrtsgesellschaftskapitänsmützenabzeichenhersteller",
            "Epäjärjestelmällistyttämättömyydelläänsäkäänköhän",
            "مرحبا بالعالم من نظام مينيسكوس الجديد",
            "שלום עולם מהמערכת החדשה של מניסקוס",
            "这是一个非常长的中文应用名称用来测试截断和省略号显示效果",
            "👨‍👩‍👧‍👦 Café résumé naïve 🚀🎉🔥",
        ];
        film.scene.state.radios = [Some(true), Some(false)];
        film.scene.now.room = film.scene.ui.board.bounds().h;
        film.scene.toggle(Some(Open::Now));
        film.scene.now.more.nets = Read {
            nets: names.iter().map(|n| Net { ssid: (*n).into(), name: (*n).into(), quality: 80, auth: Auth::Wpa2, ..Default::default() }).collect(),
            ..Default::default()
        };
        film.scene.now.more.toggle(crate::now::Which::Wifi);
        film.scene.now_fits();
        film.run(1.2)?;
        return film.save("w-wifi");
    }
    if folder.ends_with("find") {
        return find(&mut film);
    }
    if folder.ends_with("big") {
        return big(&mut film);
    }
    names(&mut film)?;
    if folder.ends_with("names") {
        return Ok(());
    }
    let dock = film.scene.dock();

    film.point(dock.cell(3).center());
    film.run(1.0)?;
    film.rests()?;
    film.save("1-hover")?;
    film.point(dock.cell(4).center());
    film.run(0.07)?;
    film.save("1-hover-between")?;

    film.point(point(600.0, 300.0));
    film.run(0.6)?;
    film.scene.toggle(Some(Open::Launcher));
    for (i, step) in [0.06, 0.05, 0.06, 0.08].into_iter().enumerate() {
        film.run(step)?;
        film.save(&format!("2-pour-{i}"))?;
    }
    film.run(1.0)?;
    film.rests()?;
    film.save("3-launcher")?;

    film.scene.toggle(Some(Open::Now));
    film.run(0.12)?;
    film.save("4-between")?;
    film.run(1.2)?;
    film.rests()?;
    film.save("5-now")?;
    // The thumb of the theme, picked up and carried.
    let theme = film.scene.ends(&dock, Open::Now).1;
    let y = theme.y + 335.0;
    film.point(point(theme.right() - 80.0, y));
    film.run(0.1)?;
    film.press(true);
    film.run(0.2)?;
    film.point(point(theme.center().x + 45.0, y));
    film.run(0.5)?;
    film.save("6-now-held")?;
    film.press(false);
    film.rests()?;

    film.scene.toggle(Some(Open::Menu(3)));
    film.point(dock.cell(3).center());
    film.run(1.2)?;
    film.rests()?;
    film.save("7-menu")?;

    // Every panel on its way home, and the pointer on a row before the menu has settled.
    film.closing("a-menu")?;
    film.point(dock.cell(3).center());
    film.run(0.6)?;
    film.scene.toggle(Some(Open::Menu(3)));
    let menu = film.scene.ends(&dock, Open::Menu(3)).1;
    film.point(point(menu.center().x, menu.bottom() - 70.0));
    film.run(0.22)?;
    film.save("a-menu-early")?;
    film.scene.toggle(None);
    film.run(1.5)?;
    film.scene.toggle(Some(Open::Launcher));
    film.run(1.5)?;
    film.closing("b-launcher")?;
    film.scene.toggle(Some(Open::Now));
    film.run(1.5)?;
    film.closing("c-now")?;
    for what in [Open::Now, Open::Launcher, Open::Menu(1), Open::Now] {
        film.settles(what)?;
    }
    film.scene.toggle(None);
    film.run(1.5)?;
    film.scene.desk.pretend();
    home(&mut film)?;
    desk(&mut film)?;
    // Exercise the real host model without installing a taskbar or forwarding any clicks.
    {
        use taskbar::tray::{NIF_TIP, NIM_ADD, NIM_DELETE, Notify, Tray};
        let mut host = Tray::default();
        for uid in 1..=7 {
            host.apply(&Notify { uid, msg: NIM_ADD, tip: format!("App {uid}"), flags: NIF_TIP, ..Default::default() }, false);
        }
        film.scene.tray_ready(Some(&host));
        film.scene.toggle(Some(Open::Tray));
        film.run(1.2)?;
        let before = film.scene.cover().unwrap();
        for uid in 6..=7 {
            host.apply(&Notify { uid, msg: NIM_DELETE, ..Default::default() }, false);
        }
        film.scene.tray_ready(Some(&host));
        film.run(0.5)?;
        assert!(film.scene.cover().unwrap().h < before.h);
        film.scene.toggle(None);
        film.run(1.0)?;
    }
    fades(&mut film)?;
    layouts(&mut film)?;
    icons(&mut film)?;
    floats(&mut film)
}

/// Lets go of things and watches every frame until all is still: the most any pixel changes from one
/// frame to the next. What fades out ends in small steps; what is just taken away ends in a large one.
fn fades(film: &mut Film) -> Result<()> {
    let watch = |name: &str, next: &mut dyn FnMut() -> Result<Vec<u8>>| -> Result<()> {
        let mut before = next()?;
        let mut steps = Vec::new();
        let mut worst = (0, String::new());
        for _ in 0..130 {
            let now = next()?;
            let most = before.iter().zip(&now).map(|(a, b)| a.abs_diff(*b)).max().unwrap_or(0);
            let jump = most.saturating_sub(steps.last().copied().unwrap_or(255));
            if steps.len() > 6 && jump > worst.0 {
                let w = if now.len() == 980 * 720 * 4 { 980 } else { SIZE.0 as usize };
                let far = before.iter().zip(&now).enumerate().filter(|(_, (a, b))| a.abs_diff(**b) > most / 2);
                let (mut n, mut lo, mut hi) = (0, (9999, 9999), (0, 0));
                for (i, _) in far {
                    let (x, y) = (i / 4 % w, i / 4 / w);
                    (n, lo, hi) = (n + 1, (lo.0.min(x), lo.1.min(y)), (hi.0.max(x), hi.1.max(y)));
                }
                worst = (jump, format!("frame {} at {lo:?}-{hi:?}, {n} values", steps.len()));
            }
            steps.push(most);
            before = now;
        }
        let end = steps.iter().rposition(|s| *s > 1).map_or(0, |i| i + 1);
        let last = &steps[end.saturating_sub(8)..end];
        let jump = steps.windows(2).skip(6).map(|w| w[1].saturating_sub(w[0])).max().unwrap_or(0);
        println!("{name}: last steps {last:?}, largest jump {jump}{}", if jump > 12 { format!("  <-- {}", worst.1) } else { String::new() });
        Ok(())
    };
    use crate::settings::{Settings, Tab};
    let dark = film.scene.ui.dark();
    let dev = film.scene.ui.board.device().clone();
    let mut s = Settings::new(&dev, (980, 720), 1.0, dark, true)?;
    s.tab = Tab::Dock;
    for (name, at) in [("switch", point(904.0, 414.0)), ("choice", point(798.0, 362.0)), ("window buttons", point(898.0, 40.0))] {
        s.ui.pointer = Default::default();
        for _ in 0..150 {
            s.frame(FRAME)?;
        }
        s.ui.pointer = ui::touch::Pointer { at: Some(at), down: true, pressed: true, ..Default::default() };
        for _ in 0..80 {
            s.frame(FRAME)?;
        }
        s.ui.pointer.at = Some(point(500.0, 420.0));
        s.ui.pointer.down = false;
        s.ui.pointer.released = true;
        watch(name, &mut || {
            s.frame(FRAME)?;
            s.ui.board.read()
        })?;
    }
    film.scene.ui.pointer = Default::default();
    let icon = film.scene.dock().icon(2, 0.0).center();
    film.scene.ui.pointer.at = Some(icon);
    film.run(1.5)?;
    film.scene.ui.pointer.at = None;
    watch("dock", &mut || {
        film.scene.frame(FRAME)?;
        film.scene.ui.board.read()
    })?;
    for what in [Open::Launcher, Open::Now, Open::Menu(1)] {
        film.scene.toggle(Some(what));
        film.run(1.5)?;
        film.scene.toggle(None);
        watch(&format!("{what:?}"), &mut || {
            film.scene.frame(FRAME)?;
            film.scene.ui.board.read()
        })?;
    }
    Ok(())
}

/// The home of the launcher, an app in the hand and on the desktop, its menu, a name coming up.
fn home(film: &mut Film) -> Result<()> {
    film.scene.config.recent = film.scene.config.pins.iter().flatten().rev().take(4).cloned().collect();
    film.scene.ui.pointer = Default::default();
    film.scene.toggle(Some(Open::Launcher));
    film.run(1.5)?;
    film.save("h-home")?;
    let r = film.scene.cover().unwrap_or(ui::Rect::new(0.0, 0.0, 9.0, 9.0));
    film.scene.ui.pointer.at = Some(point(r.right() - 47.0, r.bottom() - 47.0));
    film.run(1.0)?;
    film.save("h-hint")?;
    let tile = point(r.x + 80.0, r.y + 170.0);
    film.scene.ui.pointer = ui::touch::Pointer { at: Some(tile), menu: true, ..Default::default() };
    film.run(1.0)?;
    film.save("h-menu")?;
    film.scene.ui.pointer = ui::touch::Pointer { at: Some(point(r.center().x, r.y + 40.0)), pressed: true, down: true, ..Default::default() };
    film.run(0.1)?;
    (film.scene.ui.pointer.released, film.scene.ui.pointer.down) = (true, false);
    film.run(0.6)?;
    film.scene.ui.pointer = ui::touch::Pointer { at: Some(tile), pressed: true, down: true, ..Default::default() };
    film.run(0.1)?;
    film.scene.ui.pointer.at = Some(point(r.x + 420.0, r.y + 260.0));
    film.run(0.6)?;
    film.save("h-carried")?;
    film.scene.ui.pointer.at = Some(point(300.0, 330.0));
    film.run(0.1)?;
    (film.scene.ui.pointer.released, film.scene.ui.pointer.down) = (true, false);
    film.run(1.5)?;
    film.scene.config.placed.push(crate::config::Placed { key: film.scene.config.pins.iter().flatten().nth(1).cloned().unwrap_or_default(), app: true, col: 0, row: 0 });
    // A box over both.
    film.scene.ui.pointer = ui::touch::Pointer { at: Some(point(560.0, 560.0)), pressed: true, down: true, ..Default::default() };
    film.run(0.1)?;
    film.scene.ui.pointer.at = Some(point(30.0, 30.0));
    film.run(0.6)?;
    film.save("h-placed")?;
    (film.scene.ui.pointer.released, film.scene.ui.pointer.down) = (true, false);
    film.run(1.0)?;
    println!("on the desktop: {}, chosen: {}", film.scene.config.placed.len(), film.scene.icons.chosen.len());
    let at = film.scene.first_icon();
    film.scene.ui.pointer = ui::touch::Pointer { at, menu: true, ..Default::default() };
    film.run(1.4)?;
    film.save("h-item")?;
    // An app opened from the launcher: the dock grows while the panel goes back to its button.
    film.scene.toggle(Some(Open::Launcher));
    film.run(1.2)?;
    let before = film.scene.docked.clone();
    film.scene.toggle(None);
    film.run(0.1)?;
    let more = crate::scene::Entry { path: "new".into(), kept: false, ..before[0].clone() };
    crate::dock::comes(&film.scene.ui, &more.path, &more.name);
    film.scene.docked.push(more);
    for i in 0..6 {
        film.run(0.07)?;
        film.save(&format!("g-grow-{i}"))?;
    }
    film.scene.docked = before;
    film.run(1.0)?;
    film.scene.toggle(None);
    for i in 0..5 {
        film.run(0.08)?;
        film.save(&format!("h-return-{i}"))?;
    }
    film.run(1.5)?;
    // A menu left on its second page, then a new one elsewhere: that one starts on the first.
    film.scene.ui.pointer = ui::touch::Pointer { at: Some(point(500.0, 200.0)), menu: true, ..Default::default() };
    film.run(1.0)?;
    film.scene.ui.pointer.at = Some(point(600.0, 335.0));
    film.run(0.1)?;
    for i in 0..5 {
        film.run(0.045)?;
        film.save(&format!("h-pour-{i}"))?;
    }
    film.run(0.7)?;
    film.save("h-side")?;
    // Another row: one melts back, the other pours out.
    film.scene.ui.pointer.at = Some(point(600.0, 298.0));
    film.run(0.27)?;
    for i in 0..3 {
        film.run(0.06)?;
        film.save(&format!("h-swap-{i}"))?;
    }
    film.run(1.0)?;
    film.save("h-swapped")?;
    println!("beside, on hover: {}", film.scene.desk.shows(film.scene.menus()));
    film.run(1.0)?;
    film.scene.ui.pointer = ui::touch::Pointer { at: Some(point(1200.0, 250.0)), menu: true, ..Default::default() };
    film.run(0.09)?;
    film.save("h-again-0")?;
    // View held its pane open, which lies over the row: the plate stays behind it. The new menu has none yet.
    let plate = |n: u32| film.scene.ui.spring_now(ui::id(("desk-row", n, 0u8)).with("plate"), 3);
    let n = film.scene.menus();
    assert!(plate(n - 1) > 0.9 && plate(n) == 0.0, "{} {}", plate(n - 1), plate(n));
    film.run(0.1)?;
    film.save("h-again-1")?;
    film.run(1.2)?;
    film.save("h-again-2")?;
    println!("beside a new one: {}", film.scene.desk.shows(film.scene.menus()));
    // Right in the middle of a drag, and while the box fades.
    for held in [true, false] {
        film.scene.toggle(None);
        film.run(1.5)?;
        film.scene.ui.pointer = ui::touch::Pointer { at: Some(point(700.0, 300.0)), down: true, pressed: true, ..Default::default() };
        film.run(0.03)?;
        film.scene.ui.pointer.at = Some(point(1000.0, 500.0));
        film.run(0.3)?;
        if !held {
            (film.scene.ui.pointer.released, film.scene.ui.pointer.down) = (true, false);
            film.run(0.02)?;
        }
        film.scene.ui.pointer.menu = true;
        film.run(0.02)?;
        println!("right-click with the box held {held}: {:?}", film.scene.opened().is_some());
        (film.scene.ui.pointer.released, film.scene.ui.pointer.down) = (held, false);
        film.run(0.5)?;
    }
    film.scene.toggle(None);
    film.run(1.5)?;
    film.scene.config.placed.clear();
    film.scene.asked.clear();
    film.scene.ui.pointer = Default::default();
    film.run(0.5)
}

/// The bare desktop: its menu,
/// The bare desktop: its menu, its box, and the windows of an app above the dock.
/// Something new on a desktop that is made up: it asks for its name, takes one, and so does a
/// shortcut whose ending is not shown. Nothing on the disk is touched.
fn names(film: &mut Film) -> Result<()> {
    use crate::scene::Asked;
    use windows::Win32::UI::Input::KeyboardAndMouse::{VK_ESCAPE, VK_F2, VK_LEFT, VK_RETURN};
    let s = &mut film.scene;
    s.desktop_icons = true;
    let Some(one) = s.any() else { return Ok(()) };
    let made = |name: &str, path: &str| crate::scene::Entry { name: name.into(), start: crate::open::Start::Path(path.into()), path: path.into(), ..one.clone() };
    let link = made("Game", r"C:\nowhere\Game.lnk");
    s.file(vec![link.clone()]);
    s.expect(Some(point(700.0, 420.0)));
    s.asked.clear();
    s.file(vec![link.clone(), made("New folder", r"C:\nowhere\New folder")]);
    let asks: Vec<String> = s.asked.drain(..).filter_map(|a| if let Asked::Rename(k) = a { Some(k) } else { None }).collect();
    println!("asks for the name of {asks:?}");
    s.name(&asks[0]);
    film.run(0.4)?;
    film.save("n-new")?;
    let told = |s: &mut Scene, what: &str| {
        for a in s.asked.drain(..) {
            if let Asked::File(f, k) = a {
                println!("{what}: {f:?} {k:?}");
            }
        }
    };
    "Trip: 2027".chars().for_each(|c| film.scene.typed(c));
    film.run(0.2)?;
    film.save("n-typed")?;
    film.scene.desk_key(VK_RETURN);
    told(&mut film.scene, "new");
    film.run(0.4)?;
    film.save("n-done")?;
    println!("kept its place: {:?}", film.scene.config.placed.last());
    // From its menu: the field waits for the icon that comes back.
    film.point(point(1100.0, 700.0));
    let own = film.scene.desk_items().iter().position(|k| k.ends_with("Trip 2027")).unwrap_or(0);
    film.scene.toggle(Some(Open::Item(own)));
    film.run(1.0)?;
    film.save("m-menu")?;
    // The ways to pack it, out of their row.
    let r = film.scene.cover().unwrap_or(ui::Rect::new(0.0, 0.0, 9.0, 9.0));
    film.scene.ui.clicked.set(ui::Rect::new(r.x + 10.0, r.y + 260.0, r.w - 20.0, 38.0));
    film.scene.zips(true);
    film.run(1.0)?;
    film.save("m-zips")?;
    film.scene.toggle(None);
    film.run(1.0)?;
    film.scene.file(vec![made("New folder", r"C:\nowhere\Trip 2027"), made("Recycle Bin", crate::art::BIN)]);
    film.run(0.5)?;
    // The bin asks in its own menu. Nothing here carries out what is picked.
    if let Some(bin) = film.scene.desk_items().iter().position(|k| k == crate::art::BIN) {
        film.scene.toggle(Some(Open::Item(bin)));
        film.run(1.0)?;
        film.save("b-0-menu")?;
        film.scene.ask_empty(Open::Item(bin));
        for i in 1..4 {
            film.run(0.06)?;
            film.save(&format!("b-{i}"))?;
        }
        film.run(1.0)?;
        film.save("b-9-asks")?;
        film.scene.asked.clear();
        film.scene.toggle(None);
        film.run(1.0)?;
    } else {
        println!("no bin on the desktop");
    }
    // Enter on it would open it for real.
    film.scene.file(vec![link.clone(), made("New folder", r"C:\nowhere\Trip 2027")]);
    film.run(0.2)?;
    film.scene.name(r"C:\nowhere\Trip 2027");
    for i in 0..10 {
        film.run(0.05)?;
        film.save(&format!("m-{i}"))?;
    }
    film.scene.end_name(false);
    film.scene.asked.clear();
    // With the keys: to the shortcut, F2, a name.
    film.scene.desk_key(VK_LEFT);
    film.scene.desk_key(VK_F2);
    let next = film.scene.asked.drain(..).find_map(|a| if let Asked::Rename(k) = a { Some(k) } else { None });
    println!("F2 on {next:?}");
    film.scene.name(&next.unwrap_or_default());
    "Chess".chars().for_each(|c| film.scene.typed(c));
    film.scene.desk_key(VK_RETURN);
    told(&mut film.scene, "shortcut");
    film.scene.name(r"C:\nowhere\Chess.lnk");
    film.scene.typed('x');
    film.scene.desk_key(VK_ESCAPE);
    told(&mut film.scene, "escape (should say nothing)");
    film.scene.file(Vec::new());
    film.scene.config = Config::default();
    film.scene.desktop_icons = false;
    film.scene.asked.clear();
    Ok(())
}

fn desk(film: &mut Film) -> Result<()> {
    use crate::deskmenu::Page;
    film.scene.desk.pretend();
    film.scene.ui.pointer = ui::touch::Pointer { at: Some(point(420.0, 300.0)), menu: true, ..Default::default() };
    film.scene.frame(FRAME)?;
    film.run(0.07)?;
    film.save("e-desk-early")?;
    film.run(1.2)?;
    film.save("e-desk")?;
    film.scene.desk.turn(Page::View);
    film.run(0.1)?;
    film.save("e-desk-turning")?;
    film.run(1.0)?;
    film.save("e-desk-view")?;
    film.scene.toggle(None);
    film.run(1.5)?;
    film.scene.ui.pointer = ui::touch::Pointer { at: Some(point(300.0, 250.0)), down: true, pressed: true, ..Default::default() };
    film.scene.frame(FRAME)?;
    film.scene.ui.pointer.at = Some(point(760.0, 640.0));
    film.run(0.6)?;
    film.save("f-box")?;
    film.scene.ui.pointer.released = true;
    film.scene.ui.pointer.down = false;
    film.run(1.0)?;
    film.save("f-box-gone")?;
    if let Some(i) = film.scene.running() {
        let at = film.scene.dock().icon(i, 0.0).center();
        film.scene.ui.pointer = ui::touch::Pointer { at: Some(at), ..Default::default() };
        film.run(0.3)?;
        film.save("g-peek-early")?;
        std::thread::sleep(std::time::Duration::from_millis(700));
        film.scene.peek.ready(&film.scene.ui);
        film.run(1.0)?;
        film.save("g-peek")?;
        film.scene.peek.plays(Some(crate::media::Keys { on: true, prev: true, next: true }));
        film.run(0.12)?;
        film.save("g-peek-plays-early")?;
        film.run(1.0)?;
        film.save("g-peek-plays")?;
        film.scene.peek.plays(None);
        film.run(0.6)?;
        film.scene.ui.pointer.at = None;
        film.run(1.5)?;
        film.save("g-peek-gone")?;
    }
    Ok(())
}

/// What the search understands, over files that are made up.
fn find(film: &mut Film) -> Result<()> {
    let like = |name: &str| {
        let at = film.folder.join(format!("like.{}", name.rsplit('.').next().unwrap_or_default()));
        // Windows reads no other slash.
        let at = std::path::PathBuf::from(at.to_string_lossy().replace('/', "\\"));
        let _ = std::fs::write(&at, "x");
        at
    };
    let now = seek::Clock::now().now;
    let file = |path: &str, days: u32, size: Option<u64>| (seek::Hit { path: format!(r"C:\Users\me\{path}"), dir: false, time: now - days * 86_400, size }, like(path));
    let cases = [
        ("pdf-week", "pdf last week", vec![file(r"Downloads\invoice 2026.pdf", 7, None), file(r"Documents\MTH228\final exam.pdf", 8, None)]),
        ("big", "big videos", vec![file(r"Videos\holiday.mp4", 40, Some(3_400_000_000)), file(r"Downloads\lecture 3.mp4", 2, Some(910_000_000))]),
        ("words", "final exam mth228", vec![file(r"Documents\MTH228\final exam.docx", 90, None)]),
        ("alone", "zzqx report", vec![file(r"Desktop\zzqx report.txt", 0, None)]),
        ("typo", "calcualtor", Vec::new()),
        ("initials", "fe", Vec::new()),
        ("setting", "screen brightness", Vec::new()),
    ];
    for (name, query, files) in cases {
        film.scene.toggle(None);
        film.run(1.2)?;
        film.scene.ui.pointer = Default::default();
        film.scene.toggle(Some(Open::Launcher));
        film.run(1.0)?;
        query.chars().for_each(|c| film.scene.typed(c));
        film.run(0.1)?;
        if !files.is_empty() {
            film.scene.find.pretend(&film.scene.ui, files);
        }
        film.run(1.0)?;
        film.save(name)?;
    }
    // Another kind of things is picked: the thumb goes there, and what was found makes room.
    let r = film.scene.launcher.place().unwrap_or_default();
    film.point(point(r.x + 24.0 + (r.w - 48.0) * 0.9, r.y + 24.0 + 52.0 + 22.0));
    film.run(0.2)?;
    film.press(true);
    film.scene.frame(FRAME)?;
    film.scene.ui.pointer.pressed = false;
    film.run(0.05)?;
    film.press(false);
    for i in 0..12 {
        film.scene.frame(FRAME)?;
        film.scene.ui.pointer.released = false;
        film.run(0.03)?;
        film.save(&format!("scope-{i:02}"))?;
    }
    film.run(1.0)?;
    film.save("scope-end")
}

/// The launcher: what its search answers and offers, and its measures at their ends.
/// The launcher's button goes onto the glass of the apps, is pointed at, opens the launcher, comes back and leaves again.
fn joined(film: &mut Film) -> Result<()> {
    const PART: (usize, usize) = (640, 90);
    let mut sheet = vec![0u8; PART.0 * 3 * PART.1 * 6 * 4];
    for step in 0..6 {
        film.scene.ui.pointer.at = None;
        match step {
            0 => film.scene.config.joined = true,
            1 => film.scene.ui.pointer.at = Some(film.scene.dock().launcher.center()),
            2 => film.scene.toggle(Some(Open::Launcher)),
            3 => film.scene.toggle(None),
            4 => film.scene.ui.pointer.at = Some(film.scene.dock().cell(1).center()),
            _ => film.scene.config.joined = false,
        }
        for n in 0..3 {
            film.run([0.08, 0.12, 0.8][n])?;
            let all = film.scene.ui.board.read()?;
            for row in 0..PART.1 {
                let from = ((SIZE.1 as usize - PART.1 + row) * SIZE.0 as usize + (SIZE.0 as usize - PART.0) / 2) * 4;
                let to = ((step * PART.1 + row) * PART.0 * 3 + n * PART.0) * 4;
                sheet[to..to + PART.0 * 4].copy_from_slice(&all[from..from + PART.0 * 4]);
            }
        }
        if step == 2 {
            film.save("open")?;
        }
    }
    write(&film.folder.join("joined.png"), (PART.0 as u32 * 3, PART.1 as u32 * 6), &sheet)
}

/// The launcher and the control center on every kind of glass.
fn glass(film: &mut Film) -> Result<()> {
    use render::glass::recipe;
    let was = recipe::chosen();
    for (name, what) in [("home", Open::Launcher), ("now", Open::Now)] {
        film.scene.toggle(Some(what));
        for variant in recipe::Variant::ALL {
            recipe::choose(recipe::Glass::of(variant));
            film.run(1.2)?;
            film.save(&format!("{name}-{}", variant.name()))?;
        }
        film.scene.toggle(None);
        film.run(1.2)?;
    }
    recipe::choose(was);
    Ok(())
}

fn launch(film: &mut Film) -> Result<()> {
    let open = |film: &mut Film, c: Config, query: &str, enter: bool, name: &str| -> Result<()> {
        film.scene.toggle(None);
        film.run(1.2)?;
        let pins = film.scene.config.pins.clone();
        let recent = pins.iter().flatten().rev().take(7).cloned().collect();
        film.scene.config = Config { pins, recent, ..c };
        film.scene.ui.pointer = Default::default();
        film.scene.toggle(Some(Open::Launcher));
        film.run(1.0)?;
        query.chars().for_each(|c| film.scene.typed(c));
        film.run(0.1)?;
        if enter {
            film.scene.enter();
        }
        film.run(0.5)?;
        film.save(name)
    };
    let d = Config::default;
    open(film, d(), "", false, "home")?;
    // An app of the home: its menu, then in the hand.
    let r = film.scene.cover().unwrap_or(ui::Rect::new(0.0, 0.0, 9.0, 9.0));
    let tile = point(r.x + 80.0, r.y + 170.0);
    film.scene.ui.pointer = ui::touch::Pointer { at: Some(tile), menu: true, ..Default::default() };
    film.run(1.0)?;
    film.save("menu")?;
    open(film, d(), "", false, "home")?;
    film.scene.ui.pointer = ui::touch::Pointer { at: Some(tile), pressed: true, down: true, ..Default::default() };
    film.run(0.1)?;
    film.scene.ui.pointer.at = Some(point(r.x + 420.0, r.y + 260.0));
    film.run(0.6)?;
    film.save("carried")?;
    // Let go of, or nothing after it is under the pointer.
    film.scene.ui.pointer = ui::touch::Pointer { released: true, ..Default::default() };
    film.run(FRAME)?;
    for (name, q) in [("security", "security"), ("sum", "12% of 1137"), ("long", "123456789*987654321.5"), ("units", "5 ft 11 in cm"), ("temp", "70 f in c"), ("wifi", "wifi"), ("dark", "dark mode"), ("app", "no"), ("vpn", "connect vpn"), ("none", "qqzzxx")] {
        open(film, d(), q, false, name)?;
    }
    open(film, d(), "(12/100)*1137", true, "copied")?;
    open(film, d(), "restart", true, "restart")?;
    open(film, d(), "empty bin", true, "bin")?;
    // The menus of what was found: a page of the settings, and files. Made up, nothing of it is there.
    for (name, act) in [("page", None), ("exe", Some(r"C:\nowhere\Setup.exe")), ("zip", Some(r"C:\nowhere\Letters.zip")), ("text", Some(r"C:\nowhere\Notes.txt"))] {
        open(film, d(), "wifi", false, "wifi")?;
        if let Some(path) = act {
            film.scene.find.rows.iter_mut().for_each(|r| {
                r.name = path.rsplit('\\').next().unwrap_or_default().into();
                r.ending = path.rsplit('.').next().map(Into::into);
                r.act = crate::find::Act::File(path.into());
            });
        }
        film.scene.ui.pointer = ui::touch::Pointer { at: Some(point(r.x + 220.0, r.y + 124.0)), ..Default::default() };
        film.run(0.1)?;
        film.scene.ui.pointer.menu = true;
        film.run(1.0)?;
        if act.is_some() {
            // Onto the row that packs.
            film.scene.ui.pointer.at = Some(point(r.x + 320.0, r.y + 366.0));
            film.run(1.0)?;
        }
        film.save(&format!("row-{name}"))?;
    }
    let small = Config { extent: 0, app_icons: 2, columns: 5, pin_rows: 2, ..d() };
    open(film, small.clone(), "", false, "compact-home")?;
    open(film, small.clone(), "1 mile to km", false, "compact-units")?;
    open(film, Config { start_all: true, ..small.clone() }, "", false, "compact-all")?;
    open(film, small.clone(), "shut down", true, "compact-shutdown")?;
    let bare = Config { app_names: false, app_icons: 0, pin_rows: 4, foot: [false; 4], person: false, ..d() };
    open(film, bare.clone(), "", false, "bare-home")?;
    open(film, bare, "restart", true, "bare-restart")?;
    let large = Config { extent: 2, app_icons: 2, columns: 7, pin_rows: 4, ..d() };
    open(film, large.clone(), "", false, "large-home")?;
    open(film, Config { start_all: true, most_used: true, app_icons: 0, ..large }, "", false, "large-all")?;
    use crate::settings::{Settings, Tab};
    let dev = film.scene.ui.board.device().clone();
    let size = (980, 1900);
    let mut s = Settings::new(&dev, size, 1.0, film.scene.ui.dark(), true)?;
    s.tab = Tab::Launcher;
    for _ in 0..100 {
        s.frame(FRAME)?;
    }
    write(&film.folder.join("settings.png"), size, &s.ui.board.read()?)
}

/// The dock in its other places.
fn layouts(film: &mut Film) -> Result<()> {
    film.scene.config = Config { left: true, apart: true, size: 0, ..Config::default() };
    film.run(1.5)?;
    film.save("d-left-small")?;
    film.scene.config = Config { apart: true, size: 2, seconds: true, corner: [true; crate::config::CORNER.len()], ..Config::default() };
    film.run(1.5)?;
    film.save("d-seconds")?;
    film.scene.toggle(Some(Open::Now));
    film.run(1.5)?;
    film.save("d-apart-large")?;
    film.scene.toggle(None);
    film.scene.config = Config::default();
    film.run(1.5)
}

/// Alt+Tab, the clipboard and the settings.
fn floats(film: &mut Film) -> Result<()> {
    use crate::clips::{self, Clips};
    use crate::float::{self, ROOM, View};
    use crate::switcher::Switcher;
    use panels::clip::{Body, Entry};
    use windows::Win32::Foundation::HWND;
    let dark = film.scene.ui.dark();
    let dev = film.scene.ui.board.device().clone();
    let wall = |film: &Film, size: (f32, f32)| -> Result<render::glass::Canvas> {
        let ui = &film.scene.ui;
        let (w, h) = (size.0 + 2.0 * ROOM, size.1 + 2.0 * ROOM);
        ui.board.canvas(w, h, || {
            if let Some(sharp) = film.scene.sharp() {
                ui.paint.part(ui::Rect::new(0.0, 0.0, w, h), sharp, ui::Rect::new((SIZE.0 as f32 - w) / 2.0, (SIZE.1 as f32 - h) / 2.0, w, h));
            }
        })
    };
    let shoot = |film: &mut Film, hwnd: HWND, size: (f32, f32), steps: &[(&str, f32, usize)]| -> Result<()> {
        let under = wall(film, size)?;
        let folder = film.folder;
        float::with(hwnd, |f| -> Result<()> {
            f.film(size, under)?;
            for (name, time, pick) in steps {
                if let View::Switcher(s) = &mut f.view {
                    s.choose(*pick);
                }
                for _ in 0..(time / FRAME) as usize {
                    f.frame(FRAME)?;
                }
                let px = f.pixels();
                write(&folder.join(format!("{name}.png")), px, &f.ui().board.read()?)?;
            }
            Ok(())
        })
        .unwrap_or(Ok(()))
    };
    let hwnd = float::make(&dev, true, |h| View::Switcher(Switcher::new(h)))?;
    let size = float::with(hwnd, |f| {
        f.ui().set_night(dark);
        f.gather((1690.0, 880.0))
    });
    shoot(film, hwnd, size.unwrap_or((400.0, 300.0)), &[("s-early", 0.06, 1), ("s-switcher", 1.0, 1), ("s-gliding", 0.06, 3), ("s-there", 1.0, 3)])?;
    let hwnd = float::make(&dev, false, |h| View::Clips(Clips::new(h)))?;
    float::with(hwnd, |f| {
        f.ui().set_night(dark);
        let sky: Vec<u8> = (0..150u32).flat_map(|y| (0..320u32).flat_map(move |x| [255 - y as u8, 120 + (x / 4) as u8, 90 + y as u8 / 2, 255])).collect();
        let all = vec![
            Entry::text("a".into(), "Meet at the north entrance at 7, bring the tickets"),
            Entry { id: "b".into(), body: Body::Image { width: 320, height: 150, pixels: sky } },
            Entry::text("c".into(), "https://example.com/an/address/that/is/long/enough/to/need/a/second/line"),
            Entry::text("d".into(), "Example text"),
            Entry::text("e".into(), "Three lines of something longer, so that the card grows with what is in it and then stops, because the rest of it is not needed to know which one it is and nobody reads that much here"),
            Entry::text("f".into(), "#0091FF"),
            Entry::text("g".into(), "One more"),
        ];
        f.fill(all);
    });
    let opens: Vec<_> = (0..12).map(|n| (format!("t-open-{n:02}"), 0.03, 0)).collect();
    let opens: Vec<_> = opens.iter().map(|(s, t, n)| (s.as_str(), *t, *n)).chain([("t-clips", 1.5, 0)]).collect();
    shoot(film, hwnd, (clips::W, clips::H), &opens)?;
    float::with(hwnd, |f| if let View::Clips(v) = &mut f.view { v.film_clear() });
    shoot(film, hwnd, (clips::W, clips::H), &[("t-clear-0", 0.08, 0), ("t-clear-1", 0.08, 0), ("t-clear-2", 0.1, 0), ("t-clear-3", 0.12, 0), ("t-clear-4", 0.12, 0), ("t-clear-5", 1.0, 0)])?;
    float::with(hwnd, float::Float::close);
    float::with(hwnd, |f| -> Result<()> {
        for n in 0..6 {
            for _ in 0..(0.04 / FRAME) as usize {
                f.frame(FRAME)?;
            }
            write(&film.folder.join(format!("t-shut-{n}.png")), f.pixels(), &f.ui().board.read()?)?;
        }
        Ok(())
    })
    .unwrap_or(Ok(()))?;
    float::forget_all();
    use crate::settings::{Settings, Tab};
    let mut s = Settings::new(&dev, (980, 720), 1.0, dark, true)?;
    for tab in [Tab::General, Tab::Look, Tab::Dock, Tab::Controls, Tab::Launcher, Tab::Windows, Tab::Desktop, Tab::Toasts, Tab::Clipboard, Tab::Snip, Tab::Replay, Tab::Files, Tab::Notepad, Tab::Tasks, Tab::Tidy, Tab::About] {
        s.tab = tab;
        for _ in 0..100 {
            s.frame(FRAME)?;
        }
        write(&film.folder.join(format!("u-{tab:?}.png")), (980, 720), &s.ui.board.read()?)?;
    }
    // A switch in the hand.
    s.tab = Tab::Dock;
    s.ui.pointer = ui::touch::Pointer { at: Some(point(900.0, 336.0)), down: true, pressed: true, ..Default::default() };
    for _ in 0..40 {
        s.frame(FRAME)?;
    }
    write(&film.folder.join("u-held.png"), (980, 720), &s.ui.board.read()?)?;
    // The thumb of a choice, picked up and on its way to the next place.
    s.ui.pointer = ui::touch::Pointer { released: true, ..Default::default() };
    s.frame(FRAME)?;
    s.ui.pointer = Default::default();
    s.tab = Tab::Look;
    for _ in 0..100 {
        s.frame(FRAME)?;
    }
    for n in 0..60 {
        let at = Some(point(889.0 - 0.8 * n as f32, 148.0));
        s.ui.pointer = ui::touch::Pointer { at, down: true, pressed: n == 0, ..Default::default() };
        s.frame(FRAME)?;
    }
    write(&film.folder.join("u-carried.png"), (980, 720), &s.ui.board.read()?)
}

/// Every page of the settings in full, down to its last row.
/// The list of languages as it opens, what is sought in it, and how it goes. And the field of the sidebar.
fn tongue(dark: bool, folder: &Path) -> Result<()> {
    use crate::settings::{Settings, Tab};
    let size = (980, 720);
    let mut s = Settings::new(&render::Device::new()?, size, 1.0, dark, true)?;
    s.tab = Tab::General;
    let run = |s: &mut Settings, frames: usize, name: &str| -> Result<()> {
        for _ in 0..frames {
            s.frame(FRAME)?;
        }
        write(&folder.join(format!("{name}.png")), size, &s.ui.board.read()?)
    };
    run(&mut s, 90, "0-page")?;
    let click = |s: &mut Settings, at: Point| -> Result<()> {
        s.ui.pointer = ui::touch::Pointer { at: Some(at), down: true, pressed: true, ..Default::default() };
        s.frame(FRAME)?;
        s.ui.pointer = ui::touch::Pointer { at: Some(at), released: true, ..Default::default() };
        s.frame(FRAME)?;
        s.ui.pointer = ui::touch::Pointer { at: Some(at), ..Default::default() };
        Ok(())
    };
    click(&mut s, point(845.0, 148.0))?;
    for n in 0..8 {
        run(&mut s, 6, &format!("1-open-{n}"))?;
    }
    run(&mut s, 90, "2-open")?;
    s.wheel(-3.0);
    run(&mut s, 60, "3-scrolled")?;
    for (n, c) in "ger".chars().enumerate() {
        s.typed(c);
        run(&mut s, 12, &format!("4-typed-{n}"))?;
    }
    run(&mut s, 60, "4-typed")?;
    s.typed('x');
    run(&mut s, 60, "5-none")?;
    click(&mut s, point(340.0, 650.0))?;
    for n in 0..6 {
        run(&mut s, 6, &format!("6-shut-{n}"))?;
    }
    run(&mut s, 60, "7-shut")?;
    click(&mut s, point(120.0, NAV_FIELD))?;
    for n in 0..20 {
        run(&mut s, 4, &format!("8-field-{n}"))?;
    }
    Ok(())
}

/// The middle of the field in the sidebar of the settings.
const NAV_FIELD: f32 = 90.0;

fn settings(dark: bool, folder: &Path) -> Result<()> {
    use crate::settings::{Settings, Tab};
    let size = (980, 2600);
    let mut s = Settings::new(&render::Device::new()?, size, 1.0, dark, true)?;
    for tab in [Tab::General, Tab::Look, Tab::Dock, Tab::Controls, Tab::Launcher, Tab::Windows, Tab::Desktop, Tab::Toasts, Tab::Clipboard, Tab::Snip, Tab::Replay, Tab::Files, Tab::Notepad, Tab::Tasks, Tab::Tidy, Tab::About] {
        s.tab = tab;
        for _ in 0..60 {
            s.frame(FRAME)?;
        }
        write(&folder.join(format!("w-{tab:?}.png")), size, &s.ui.board.read()?)?;
    }
    // What a look for updates can come to.
    s.tab = Tab::About;
    use crate::update::{Found, Wrong};
    let news = Found::made_up("0.4.0", "Files opens folders faster, and the dock remembers its place on a second screen.");
    for (name, found, waits) in [("asks", Found::Unknown, true), ("newest", Found::Newest, false), ("news", news, false), ("offline", Found::Wrong(Wrong::Offline), false)] {
        s.shows_update(found, waits);
        for _ in 0..60 {
            s.frame(FRAME)?;
        }
        write(&folder.join(format!("w-About-{name}.png")), size, &s.ui.board.read()?)?;
    }
    s.shows_update(Found::Unknown, false);
    for (name, on, alone) in [("off", false, true), ("by-hand", true, false)] {
        s.shows(|c| (c.updates, c.updates_alone) = (on, alone));
        for _ in 0..60 {
            s.frame(FRAME)?;
        }
        write(&folder.join(format!("w-About-{name}.png")), size, &s.ui.board.read()?)?;
    }
    s.tab = Tab::Replay;
    s.shows(|c| (c.replay, c.replay_seconds, c.replay_bits) = (true, 90, 24));
    for _ in 0..60 {
        s.frame(FRAME)?;
    }
    write(&folder.join("w-Replay-on.png"), size, &s.ui.board.read()?)?;
    s.shows(|c| (c.replay_lines, c.replay_rate, c.replay_seconds, c.replay_bits) = (0, 1, 30, 12));
    for i in 0..60 {
        s.frame(FRAME)?;
        if i == 8 {
            write(&folder.join("w-Replay-less-soon.png"), size, &s.ui.board.read()?)?;
        }
    }
    write(&folder.join("w-Replay-less.png"), size, &s.ui.board.read()?)?;
    s.shows(|c| (c.replay_lines, c.replay_seconds, c.replay_bits) = (3, 90, 24));
    // A shortcut being picked: nothing yet, two held, one that is refused, and one that is taken.
    use crate::chord::{ALT, CTRL, SHIFT};
    for (name, chord, whole, frames) in [("0-waits", 0, false, 40), ("1-held-soon", CTRL | SHIFT, false, 4), ("2-held", CTRL | SHIFT, false, 40), ("3-refused-soon", CTRL | 0x43, true, 5), ("4-refused", CTRL, false, 0), ("5-taken-soon", CTRL | ALT | 0x4D, true, 5), ("6-taken", 0, false, 0)] {
        if frames > 0 {
            s.picks(chord, whole);
        }
        for _ in 0..if frames == 0 { 60 } else { frames } {
            s.frame(FRAME)?;
        }
        write(&folder.join(format!("k-{name}.png")), size, &s.ui.board.read()?)?;
    }
    // With a microphone, which Windows keeps from us, and the list of them open.
    s.shows(|c| (c.replay_mic, c.replay_ear) = (true, "Desk Microphone (USB Audio)".into()));
    s.hears(&["Desk Microphone (USB Audio)", "Headset (Wireless Headphones Hands-Free)"], true);
    for _ in 0..60 {
        s.frame(FRAME)?;
    }
    write(&folder.join("w-Replay-mic.png"), size, &s.ui.board.read()?)?;
    s.ui.pointer.at = Some(point(880.0, 992.0));
    for (down, frames) in [(true, 2), (false, 60)] {
        (s.ui.pointer.down, s.ui.pointer.pressed, s.ui.pointer.released) = (down, down, !down);
        for _ in 0..frames {
            s.frame(FRAME)?;
            (s.ui.pointer.pressed, s.ui.pointer.released) = (false, false);
        }
    }
    write(&folder.join("w-Replay-mics.png"), size, &s.ui.board.read()?)?;
    s.ui.pointer.at = None;
    // The sections under the tab that is open, in a window as large as it comes: at rest, on the way to one and there.
    let size = (980, 720);
    let mut s = Settings::new(&render::Device::new()?, size, 1.0, dark, true)?;
    s.unfolded = true;
    // What a switch takes away, on its way.
    s.tab = Tab::Tasks;
    // The pointer on a row of a choice.
    s.ui.pointer.at = Some(point(620.0, 600.0));
    for _ in 0..60 {
        s.frame(FRAME)?;
    }
    write(&folder.join("p-hover.png"), size, &s.ui.board.read()?)?;
    s.ui.pointer.at = None;
    for (name, frames) in [("on", 60), ("off-1", 3), ("off-2", 3), ("off-3", 4), ("off", 60)] {
        if name == "off-1" {
            s.shows(|c| c.tasks = false);
        }
        for _ in 0..frames {
            s.frame(FRAME)?;
        }
        write(&folder.join(format!("f-{name}.png")), size, &s.ui.board.read()?)?;
    }
    s.tab = Tab::Dock;
    let run = |s: &mut Settings, name: &str, frames: usize| -> Result<()> {
        for _ in 0..frames {
            s.frame(FRAME)?;
            (s.ui.pointer.pressed, s.ui.pointer.released) = (false, false);
        }
        write(&folder.join(format!("s-{name}.png")), size, &s.ui.board.read()?)
    };
    run(&mut s, "0", 60)?;
    for (name, x, y) in [("panel", 120.0, 302.0), ("files", 120.0, 698.0)] {
        s.ui.pointer.at = Some(point(x, y));
        (s.ui.pointer.down, s.ui.pointer.pressed) = (true, true);
        run(&mut s, name, 2)?;
        (s.ui.pointer.down, s.ui.pointer.released) = (false, true);
        for i in 1..=6 {
            run(&mut s, &format!("{name}{i}"), if i < 6 { 10 } else { 200 })?;
        }
    }
    Ok(())
}

/// The icons of the dock's corner through every frame of their animation at 120 Hz, fifteen in a row, large
/// and as they stand there. The first picture and the last are the icon at rest.
fn acts(dark: bool, folder: &Path) -> Result<()> {
    use ui::Icon;
    const ROW: usize = 15;
    let last = (ui::pen::CYCLE * 120.0).ceil() as usize;
    let (dev, scale) = (render::Device::new()?, target_env().1);
    for (size, cell) in [(96.0, 128.0), (21.0, 28.0)] {
        for (name, icon) in [("globe", Icon::Globe), ("cable", Icon::Cable), ("sound", Icon::Sound), ("mute", Icon::Mute), ("wifi", Icon::Wifi)] {
            let px = |n: usize| (n as f32 * cell * scale) as u32;
            let mut ui = ui::Ui::new(&dev, (px(ROW), px(last / ROW + 1)), scale, dark)?;
            ui.ink = ui::ink::Ink::page(dark);
            ui.advance(0.0);
            ui.begin();
            ui.paint.plate(ui.board.bounds(), 0.0, ui.ink.page);
            for i in 0..=last {
                let at = point(cell * ((i % ROW) as f32 + 0.5), cell * ((i / ROW) as f32 + 0.5));
                ui.paint.icon(at, icon, size, ui.ink.text, if i < last { i as f32 / last as f32 } else { 0.0 });
            }
            ui.end()?;
            write(&folder.join(format!("{name}-{size}.png")), ui.board.size(), &ui.board.read()?)?;
        }
    }
    Ok(())
}

/// The sidebar going into its button and coming out again, over tiles and over a list, and a page under its edges.
fn sides(dark: bool, folder: &Path) -> Result<()> {
    let made = std::env::temp_dir().join("meniscus-sides");
    for n in 0..64 {
        let names = ["Music", "Letters", "Garden", "Boats", "Maps", "Recipes", "Harbour", "Lanterns"];
        std::fs::create_dir_all(made.join(format!("{} {}", names[n % names.len()], n / names.len() + 1)))?;
    }
    let (dev, size) = (render::Device::new()?, (1000u32, 640u32));
    for (kind, grid) in [("tiles", true), ("list", false)] {
        let mut files = crate::files::film_of(&dev, size, dark, &made.to_string_lossy())?;
        files.show_as(crate::files::views::View { list: !grid, by: 0, down: false });
        for _ in 0..120 {
            files.ready();
            files.frame(FRAME)?;
            std::thread::sleep(std::time::Duration::from_millis(3));
        }
        files.ui.pointer.at = Some(point(600.0, 400.0));
        files.wheel(-1.3);
        for _ in 0..60 {
            files.frame(FRAME)?;
        }
        write(&folder.join(format!("{kind}-scrolled.png")), size, &files.ui.board.read()?)?;
        for name in ["shut", "open"] {
            ui::side::fold(&files.ui, name == "shut", false);
            for n in 0..6 {
                for _ in 0..4 {
                    files.frame(FRAME)?;
                }
                write(&folder.join(format!("{kind}-{name}-{n}.png")), size, &files.ui.board.read()?)?;
            }
            for _ in 0..90 {
                files.frame(FRAME)?;
            }
            write(&folder.join(format!("{kind}-{name}-end.png")), size, &files.ui.board.read()?)?;
        }
    }
    let _ = std::fs::remove_dir_all(&made);
    Ok(())
}

/// The button with the three dots of a folder's window turning into its menu, and back: twelve frames of each.
fn turns(dark: bool, folder: &Path) -> Result<()> {
    const PART: (usize, usize) = (330, 330);
    let made = std::env::temp_dir().join("meniscus-turns");
    ["Music", "Letters", "Garden", "Boats", "Maps", "Recipes"].iter().try_for_each(|n| std::fs::create_dir_all(made.join(n)))?;
    let (dev, size) = (render::Device::new()?, (1080u32, 680u32));
    let mut files = crate::files::film_of(&dev, size, dark, &made.to_string_lossy())?;
    for _ in 0..120 {
        files.ready();
        files.frame(FRAME)?;
        std::thread::sleep(std::time::Duration::from_millis(4));
    }
    write(&folder.join("before.png"), size, &files.ui.board.read()?)?;
    let button = point(size.0 as f32 - 36.0, 76.0);
    for (name, away) in [("open", point(button.x, button.y)), ("close", point(200.0, 600.0))] {
        files.ui.pointer.at = Some(away);
        for down in [true, false] {
            let p = &mut files.ui.pointer;
            (p.down, p.pressed, p.released) = (down, down, !down);
            files.frame(FRAME)?;
        }
        files.ui.pointer.released = false;
        let mut sheet = vec![0u8; PART.0 * 6 * PART.1 * 4 * 4];
        for n in 0..24 {
            files.frame(FRAME * 2.0)?;
            let all = files.ui.board.read()?;
            for y in 0..PART.1 {
                let from = (y * size.0 as usize + size.0 as usize - PART.0) * 4;
                let to = ((n / 6 * PART.1 + y) * PART.0 * 6 + n % 6 * PART.0) * 4;
                sheet[to..to + PART.0 * 4].copy_from_slice(&all[from..from + PART.0 * 4]);
            }
        }
        write(&folder.join(format!("{name}.png")), (PART.0 as u32 * 6, PART.1 as u32 * 4), &sheet)?;
    }
    // The field of the search: its drop parts from it with the first letter, and runs back into it.
    const FIELD: (usize, usize) = (290, 110);
    let wide = (980u32, 720u32);
    let mut settings = crate::settings::Settings::new(&dev, wide, 1.0, dark, true)?;
    for _ in 0..60 {
        settings.frame(FRAME)?;
    }
    let mut sheet = vec![0u8; FIELD.0 * 4 * FIELD.1 * 8 * 4];
    for n in 0..32 {
        match n {
            0 => settings.typed('d'),
            16 => settings.typed('\u{8}'),
            _ => {}
        }
        // The pointer on it: its light lies on all that is one.
        settings.ui.pointer.at = Some(ui::point(120.0, 62.0));
        (0..3).try_for_each(|_| settings.frame(FRAME).map(drop))?;
        let all = settings.ui.board.read()?;
        for y in 0..FIELD.1 {
            let (from, to) = (y * wide.0 as usize * 4, ((n / 4 * FIELD.1 + y) * FIELD.0 * 4 + n % 4 * FIELD.0) * 4);
            sheet[to..to + FIELD.0 * 4].copy_from_slice(&all[from..from + FIELD.0 * 4]);
        }
    }
    write(&folder.join("field.png"), (FIELD.0 as u32 * 4, FIELD.1 as u32 * 8), &sheet)?;
    // The buttons of the window: under the pointer, in the hand from one to the next, and too far away.
    let (left, mid, right) = (size.0 as f32 - 116.0, size.0 as f32 - 77.0, size.0 as f32 - 38.0);
    let ways = [(left, 29.0, false), (mid, 29.0, false), (right, 29.0, false), (right, 29.0, true), (mid, 29.0, true), (left, 29.0, true), (left, 160.0, true)];
    const CORNER: (usize, usize) = (160, 70);
    let mut sheet = vec![0u8; CORNER.0 * 8 * CORNER.1 * ways.len() * 4];
    let mut was = false;
    for (row, (x, y, down)) in ways.into_iter().enumerate() {
        for n in 0..8 {
            let p = &mut files.ui.pointer;
            (p.at, p.down, p.pressed) = (Some(point(x, y)), down, down && !was);
            was = down;
            files.frame(FRAME * if y > 100.0 { 1.0 } else { 3.0 })?;
            let all = files.ui.board.read()?;
            for y in 0..CORNER.1 {
                let from = (y * size.0 as usize + size.0 as usize - CORNER.0) * 4;
                let to = ((row * CORNER.1 + y) * CORNER.0 * 8 + n * CORNER.0) * 4;
                sheet[to..to + CORNER.0 * 4].copy_from_slice(&all[from..from + CORNER.0 * 4]);
            }
        }
    }
    write(&folder.join("window.png"), (CORNER.0 as u32 * 8, (CORNER.1 * ways.len()) as u32), &sheet)?;
    // The path makes room for the search, and has it back.
    let deep = made.join("Projects").join("Summer in the mountains").join("Pictures of the lake");
    std::fs::create_dir_all(&deep)?;
    let mut files = crate::files::film_of(&dev, size, dark, &deep.to_string_lossy())?;
    for _ in 0..60 {
        files.ready();
        files.frame(FRAME)?;
    }
    const BAR: (usize, usize) = (820, 60);
    let mut sheet = vec![0u8; BAR.0 * BAR.1 * 24 * 4];
    for n in 0..24 {
        if n == 0 || n == 12 {
            files.ui.pointer.at = Some(point(if n == 0 { size.0 as f32 - 198.0 } else { size.0 as f32 - 220.0 }, 76.0));
            for down in [true, false] {
                let p = &mut files.ui.pointer;
                (p.down, p.pressed, p.released) = (down, down, !down);
                files.frame(FRAME)?;
            }
            files.ui.pointer.released = false;
        }
        files.frame(FRAME * 3.0)?;
        let all = files.ui.board.read()?;
        for y in 0..BAR.1 {
            let from = ((y + 48) * size.0 as usize + size.0 as usize - BAR.0) * 4;
            let to = (n * BAR.1 + y) * BAR.0 * 4;
            sheet[to..to + BAR.0 * 4].copy_from_slice(&all[from..from + BAR.0 * 4]);
        }
    }
    // The path is typed in, and left by a click above it.
    let mut typed = vec![0u8; BAR.0 * BAR.1 * 24 * 4];
    for n in 0..24 {
        if n == 0 {
            files.ui.pointer.at = Some(point(size.0 as f32 - 270.0, 76.0));
            for down in [true, false] {
                let p = &mut files.ui.pointer;
                (p.down, p.pressed, p.released) = (down, down, !down);
                files.frame(FRAME)?;
            }
            files.ui.pointer.released = false;
        } else if n == 12 {
            files.unfocus();
        }
        files.frame(FRAME * 3.0)?;
        let all = files.ui.board.read()?;
        for y in 0..BAR.1 {
            let from = ((y + 48) * size.0 as usize + size.0 as usize - BAR.0) * 4;
            let to = (n * BAR.1 + y) * BAR.0 * 4;
            typed[to..to + BAR.0 * 4].copy_from_slice(&all[from..from + BAR.0 * 4]);
        }
    }
    write(&folder.join("typed.png"), (BAR.0 as u32, BAR.1 as u32 * 24), &typed)?;
    write(&folder.join("search.png"), (BAR.0 as u32, BAR.1 as u32 * 24), &sheet)?;
    std::fs::remove_dir_all(made)?;
    Ok(())
}

/// Every icon through its animation.
fn icons(film: &mut Film) -> Result<()> {
    let ui = &mut film.scene.ui;
    ui.advance(0.0);
    ui.begin();
    ui.paint.plate(ui.board.bounds(), 0.0, if ui.dark() { [0.09, 0.09, 0.1, 1.0] } else { [0.95, 0.95, 0.97, 1.0] });
    for (i, icon) in ui::pen::ALL.into_iter().enumerate() {
        for step in 0..8 {
            let x = 50.0 + 640.0 * (i / 15) as f32 + 72.0 * step as f32;
            ui.paint.icon(point(x, 46.0 + 68.0 * (i % 15) as f32), icon, 40.0, ui.ink.text, step as f32 / 8.0);
        }
    }
    ui.end()?;
    film.save("9-icons")
}

/// A picture of a page with words on it, and the words where they stand, as if they were read.
fn words_on(film: &Film, path: &Path, (w, h): (u32, u32), lines: &[&str]) -> Result<crate::ocr::Read> {
    let mut ui = ui::Ui::new(film.scene.ui.board.device(), (w, h), 1.0, false)?;
    ui.advance(0.0);
    ui.begin();
    ui.paint.plate(ui.board.bounds(), 0.0, [0.96, 0.95, 0.92, 1.0]);
    let mut ink = [0.1, 0.1, 0.12, 1.0];
    // A dark window below a bright sky, whose edge runs behind what stands over the first line.
    if path.ends_with("Edge.png") {
        ui.paint.plate(ui::Rect::new(0.0, 60.0, w as f32, h as f32), 0.0, [0.0, 0.0, 0.0, 1.0]);
        ui.paint.plate(ui::Rect::new(0.0, 0.0, w as f32, 60.0), 0.0, [0.68, 0.81, 0.86, 1.0]);
        ink = [0.95, 0.95, 0.95, 1.0];
    }
    let size = if w > 600 { 30.0 } else { 20.0 };
    let mut read = Vec::new();
    for (i, line) in lines.iter().enumerate() {
        let (mut x, y) = (size * 1.6, size * 3.0 + size * 1.7 * i as f32);
        let mut words = Vec::new();
        for word in line.split_whitespace() {
            let wide = ui.paint.width(word, size, ui::Weight::Medium);
            let r = ui::Rect::new(x, y, wide, size * 1.3);
            ui.paint.text(ui::Rect { w: wide + 8.0, ..r }, word, size, ui::Weight::Medium, ui::Side::Left, ink);
            words.push((word.to_string(), r));
            x += wide + size * 0.3;
        }
        read.push(words);
    }
    ui.end()?;
    write(path, (w, h), &ui.board.read()?)?;
    Ok(crate::ocr::Read::of(read))
}

/// A film for the README: the last words of the photo MENISCUS_WORDS, read by Windows, are selected and copied, then all are lit.
/// Every picture of it, 60 a second, one after the other in `lifts.bgra`.
fn lifts(film: &Film) -> Result<()> {
    use std::io::Write;
    use windows::Win32::UI::Input::KeyboardAndMouse::*;
    const ROOM: (u32, u32) = (1200, 800);
    const BEAT: f32 = 1.0 / 60.0;
    let path = std::env::var("MENISCUS_WORDS").unwrap_or_default();
    let read = crate::viewer::words_of(&path);
    let Some(last) = read.words.last() else { return Ok(()) };
    println!("{}", read.all());
    let mut v = crate::viewer::Film::new(film.scene.ui.board.device(), ROOM, film.scene.ui.dark(), &path)?;
    v.run(0.3, BEAT)?;
    v.page.words(&v.page.path().to_string(), read.clone());
    v.run(1.7, BEAT)?;
    let whole = crate::viewer::read_whole(&path).map_or(1.0, |p| p.1 as f32);
    let k = (ROOM.0 as f32 / whole).min(1.0);
    let (from, to) = (last.at.x * k + 2.0, last.at.right() * k - 2.0);
    let y = last.at.center().y * k;
    let mut out = std::fs::File::create(film.folder.join("lifts.bgra")).map_err(|_| windows_core::Error::empty())?;
    let mut roll = |v: &mut crate::viewer::Film, seconds: f32, hand: &dyn Fn(f32) -> Option<f32>| -> Result<()> {
        let n = (seconds / BEAT) as usize;
        for i in 0..n {
            if let Some(x) = hand(i as f32 / n as f32) {
                v.page.ui.pointer.at = Some(point(x, y));
            }
            v.run(BEAT, BEAT)?;
            let _ = out.write_all(&v.page.ui.board.read()?);
        }
        Ok(())
    };
    roll(&mut v, 0.7, &|_| None)?;
    roll(&mut v, 0.5, &|_| Some(from))?;
    (v.page.ui.pointer.down, v.page.ui.pointer.pressed) = (true, true);
    roll(&mut v, 0.6, &|t| Some(from + (to - from) * t * t * (3.0 - 2.0 * t)))?;
    roll(&mut v, 0.05, &|_| Some(to))?;
    (v.page.ui.pointer.down, v.page.ui.pointer.released) = (false, true);
    roll(&mut v, 0.9, &|_| Some(to))?;
    v.page.key(VK_C, true, false);
    roll(&mut v, 1.5, &|_| Some(to))?;
    v.page.key(VK_ESCAPE, false, false);
    v.page.key(VK_T, false, false);
    roll(&mut v, 1.6, &|_| Some(4.0))?;
    v.page.key(VK_T, false, false);
    roll(&mut v, 0.8, &|_| Some(4.0))
}

/// The words of a picture under the hand, and the window at its smallest.
fn live_text(film: &mut Film) -> Result<()> {
    use windows::Win32::UI::Input::KeyboardAndMouse::*;
    const PAGE: [&str; 5] = ["Meeting notes for Friday", "The train leaves at nine in the morning.", "Bring the printed tickets and your pass.", "Room 14 is on the second floor,", "next to the small library."];
    let at = film.folder.join("pictures");
    let _ = std::fs::create_dir_all(&at);
    let (wide, narrow, edge) = (at.join("Notes.png"), at.join("Receipt.png"), at.join("Edge.png"));
    let words = words_on(film, &wide, (900, 600), &PAGE)?;
    let slip = words_on(film, &narrow, (359, 780), &["Corner Bakery", "2 rolls 1.80", "1 coffee 2.40", "Total 4.20", "Thank you!"])?;
    let dev = film.scene.ui.board.device().clone();
    let dark = film.scene.ui.dark();
    let open = |size: (u32, u32), path: &Path, read: &crate::ocr::Read| -> Result<crate::viewer::Film> {
        let mut v = crate::viewer::Film::new(&dev, size, dark, &path.to_string_lossy())?;
        v.run(0.3, FRAME)?;
        v.page.words(&v.page.path().to_string(), read.clone());
        v.run(0.6, FRAME)?;
        Ok(v)
    };
    let keep = |v: &crate::viewer::Film, size: (u32, u32), name: &str| write(&film.folder.join(format!("t-{name}.png")), size, &v.page.ui.board.read()?);
    let put = |v: &mut crate::viewer::Film, (x, y): (f32, f32), down: Option<bool>| -> Result<()> {
        let p = &mut v.page.ui.pointer;
        p.at = Some(point(x, y));
        if let Some(down) = down {
            p.down = down;
            if down { p.pressed = true } else { p.released = true }
        }
        v.page.stir();
        v.run(FRAME, FRAME)
    };
    const ROOM: (u32, u32) = (1100, 720);
    let mut v = open(ROOM, &wide, &words)?;
    keep(&v, ROOM, "0-open")?;
    // The picture stands 100 to the right and 60 down.
    let on = |i: usize| {
        let r = words.words[i].at;
        (r.center().x + 100.0, r.center().y + 60.0)
    };
    put(&mut v, on(6), None)?;
    v.run(0.5, FRAME)?;
    keep(&v, ROOM, "1-hover")?;
    put(&mut v, on(6), Some(true))?;
    put(&mut v, on(14), None)?;
    put(&mut v, on(14), Some(false))?;
    v.run(0.7, FRAME)?;
    keep(&v, ROOM, "2-selected")?;
    v.page.key(VK_C, true, false);
    v.run(0.45, FRAME)?;
    keep(&v, ROOM, "3-copied")?;
    v.page.wheel(2.0, false);
    v.page.key(VK_R, false, false);
    v.run(1.2, FRAME)?;
    keep(&v, ROOM, "4-turned")?;
    v.page.key(VK_ESCAPE, false, false);
    v.page.key(VK_R, false, true);
    v.page.key(VK_0, false, false);
    v.page.key(VK_T, false, false);
    v.run(1.0, FRAME)?;
    keep(&v, ROOM, "5-all-lit")?;
    for (size, name) in [(440, 360), (500, 640)].map(|s| (s, format!("{}", s.0))) {
        let mut v = open(size, &narrow, &slip)?;
        v.page.key(VK_A, true, false);
        v.run(0.6, FRAME)?;
        keep(&v, size, &format!("6-view-{name}"))?;
        v.page.key(VK_E, false, false);
        v.run(0.8, FRAME)?;
        keep(&v, size, &format!("7-edit-{name}"))?;
        // The dot of the colours, in the middle of the folded bar.
        let dot = if size.0 < 500 { (186.0, 315.0) } else { (214.0, 595.0) };
        put(&mut v, dot, Some(true))?;
        put(&mut v, dot, Some(false))?;
        v.run(0.6, FRAME)?;
        keep(&v, size, &format!("8-colours-{name}"))?;
    }
    let read = words_on(film, &edge, (900, 600), &["Dock"])?;
    let mut v = open(ROOM, &edge, &read)?;
    v.page.key(VK_A, true, false);
    v.run(0.7, FRAME)?;
    keep(&v, ROOM, "9-edge")?;
    Ok(())
}

/// The window of pictures with the ones of MENISCUS_WALL's folder.
/// The window of a film: every state of it, over a picture drawn here.
fn player(film: &Film) -> Result<()> {
    use crate::player::{Choice, Key};
    const ROOM: (u32, u32) = (1120, 630);
    let dev = film.scene.ui.board.device().clone();
    // Evening: a bright sky with a sun, dark hills, and the sea with its glitter.
    let sea = |w: u32, h: u32| -> Vec<u8> {
        let mut px = Vec::with_capacity((w * h * 4) as usize);
        for y in 0..h {
            for x in 0..w {
                let (u, v) = (x as f32 / w as f32, y as f32 / h as f32);
                let hill = 0.5 - 0.09 * (u * 7.0).sin().abs() - 0.05 * (u * 17.0 + 1.0).sin().abs();
                let sun = ((u - 0.68).hypot((v - 0.3) * 0.56) * 9.0).min(1.0);
                let glow = (1.0 - ((u - 0.68).hypot((v - 0.3) * 0.56) * 1.7).min(1.0)).powi(2);
                let c = if v < hill {
                    if sun < 0.42 { [225.0, 246.0, 255.0] } else { [150.0 - 70.0 * v + 40.0 * glow, 120.0 + 50.0 * v + 90.0 * glow, 170.0 + 70.0 * v + 90.0 * glow] }
                } else if v < 0.56 {
                    [66.0, 48.0, 44.0]
                } else {
                    let wave = ((v * 240.0 + (u * 23.0).sin() * 2.0).sin() * (u * 90.0 + v * 60.0).sin()).max(0.0);
                    let on = wave * (1.0 - ((u - 0.68).abs() * 5.0).min(1.0));
                    [110.0 - 60.0 * v + 120.0 * on, 80.0 - 30.0 * v + 150.0 * on, 70.0 - 40.0 * v + 170.0 * on]
                };
                px.extend(c.map(|c: f32| c.clamp(0.0, 255.0) as u8));
                px.push(255);
            }
        }
        px
    };
    let bright = |w: u32, h: u32| vec![246u8; (w * h * 4) as usize];
    let new = |room, scale| crate::player::Film::new(&dev, room, scale, (1280, 720), &sea(1280, 720));
    let keep = |v: &crate::player::Film, name: &str| write(&film.folder.join(format!("p-{name}.png")), v.page.ui.board.size(), &v.page.ui.board.read()?);
    let at = |v: &mut crate::player::Film, x: f32, y: f32| v.page.ui.pointer.at = Some(point(x, y));
    let mut v = new(ROOM, 1.0)?;
    v.run(0.8, FRAME)?;
    keep(&v, "1-plays")?;
    at(&mut v, 200.0, 587.0);
    v.run(1.0, FRAME)?;
    keep(&v, "2-button")?;
    // On the line: the time, then the picture of it, then in the hand.
    at(&mut v, 640.0, 587.0);
    v.run(0.5, FRAME)?;
    keep(&v, "3-line")?;
    v.page.peeks((384, 216), &sea(384, 216));
    v.run(0.09, FRAME)?;
    keep(&v, "3-line-picture-comes")?;
    v.run(0.5, FRAME)?;
    keep(&v, "3-line-picture")?;
    (v.page.ui.pointer.down, v.page.ui.pointer.pressed) = (true, true);
    v.run(0.3, FRAME)?;
    at(&mut v, 560.0, 587.0);
    v.run(0.3, FRAME)?;
    keep(&v, "3-line-held")?;
    (v.page.ui.pointer.down, v.page.ui.pointer.released) = (false, true);
    v.run(0.1, FRAME)?;
    // Out of the sound its line.
    let speaker = (ROOM.0 as f32 - 880.0) / 2.0 + 158.0;
    at(&mut v, speaker, 587.0);
    v.run(0.1, FRAME)?;
    keep(&v, "4-volume-comes")?;
    v.run(0.8, FRAME)?;
    keep(&v, "4-volume")?;
    at(&mut v, speaker + 72.0, 587.0);
    v.run(0.4, FRAME)?;
    keep(&v, "4-volume-line")?;
    at(&mut v, 500.0, 300.0);
    v.page.does(Key::Mute);
    v.run(0.3, FRAME)?;
    keep(&v, "4-volume-mute")?;
    v.page.does(Key::Mute);
    std::thread::sleep(std::time::Duration::from_millis(1400));
    v.run(0.6, FRAME)?;
    // The menu, and what is behind one of its rows.
    v.page.ui.pointer.menu = true;
    v.run(0.8, FRAME)?;
    keep(&v, "5-menu")?;
    at(&mut v, 575.0, 111.0);
    v.run(0.9, FRAME)?;
    keep(&v, "5-menu-speed")?;
    at(&mut v, 900.0, 100.0);
    (v.page.ui.pointer.down, v.page.ui.pointer.pressed) = (true, true);
    v.run(0.1, FRAME)?;
    (v.page.ui.pointer.down, v.page.ui.pointer.released) = (false, true);
    v.run(0.6, FRAME)?;
    v.page.pick(Choice::Word(Some(0)));
    v.run(0.4, FRAME)?;
    keep(&v, "6-words-said")?;
    for n in 0..5 {
        if n == 0 {
            v.page.pick(Choice::Again);
        }
        v.run(0.04, FRAME)?;
        keep(&v, &format!("6-turns-{n}"))?;
    }
    v.page.pick(Choice::Rate(4));
    std::thread::sleep(std::time::Duration::from_millis(1500));
    v.run(0.6, FRAME)?;
    keep(&v, "6-words")?;
    // The hand is away.
    v.page.ui.pointer.at = None;
    v.page.gone();
    v.run(0.1, FRAME)?;
    keep(&v, "7-goes")?;
    v.run(0.9, FRAME)?;
    keep(&v, "7-gone")?;
    v.page.does(Key::Toggle);
    v.page.gone();
    v.run(0.8, FRAME)?;
    keep(&v, "8-paused")?;
    v.page.failed();
    v.run(0.8, FRAME)?;
    keep(&v, "9-no-codec")?;
    // Over white, where glass is hardest to see; the smallest there is; a high film in a wide window; large letters.
    for (name, room, scale, of) in [("white", ROOM, 1.0, (1280, 720)), ("least", (480, 360), 1.0, (1280, 720)), ("high", (900, 600), 1.0, (360, 640)), ("sharp", (1680, 945), 1.5, (1280, 720))] {
        let px = if name == "white" { bright(of.0, of.1) } else { sea(of.0, of.1) };
        let mut e = crate::player::Film::new(&dev, room, scale, of, &px)?;
        e.page.pick(Choice::Word(Some(0)));
        e.page.does(Key::Louder(-0.3));
        e.run(0.6, FRAME)?;
        keep(&e, &format!("x-{name}"))?;
    }
    Ok(())
}

fn viewer(film: &mut Film) -> Result<()> {
    use windows::Win32::UI::Input::KeyboardAndMouse::*;
    const ROOM: (u32, u32) = (1100, 720);
    live_text(film)?;
    let dev = film.scene.ui.board.device().clone();
    let first = std::env::var("MENISCUS_WALL").unwrap_or_default();
    let mut v = crate::viewer::Film::new(&dev, ROOM, film.scene.ui.dark(), &first)?;
    let keep = |v: &crate::viewer::Film, name: &str| write(&film.folder.join(format!("v-{name}.png")), ROOM, &v.page.ui.board.read()?);
    v.run(1.5, FRAME)?;
    keep(&v, "first")?;
    // Opened to be written on, as a screenshot is: its words are taken at once.
    for (name, size) in [("shot", ROOM), ("shot-small", (520, 700))] {
        let mut e = crate::viewer::Film::new(&dev, size, film.scene.ui.dark(), &std::env::var("MENISCUS_WORDS").unwrap_or_else(|_| first.clone()))?;
        e.page.edits = true;
        e.run(1.2, FRAME)?;
        write(&film.folder.join(format!("v-{name}.png")), size, &e.page.ui.board.read()?)?;
        e.page.key(VK_A, true, false);
        e.run(0.6, FRAME)?;
        write(&film.folder.join(format!("v-{name}-all.png")), size, &e.page.ui.board.read()?)?;
    }
    v.page.ui.pointer.at = Some(point(500.0, 670.0));
    v.run(0.7, FRAME)?;
    keep(&v, "tools")?;
    // The hand leaves: all that lies over the picture half gone and gone, and it comes back.
    let rests = |v: &mut crate::viewer::Film, what: &str| -> Result<()> {
        v.page.ui.pointer.at = None;
        v.page.gone();
        v.idle(0.1, FRAME)?;
        keep(v, &format!("rest-{what}-1-half"))?;
        v.idle(0.9, FRAME)?;
        keep(v, &format!("rest-{what}-2-gone"))?;
        v.page.stir();
        v.idle(0.04, FRAME)?;
        keep(v, &format!("rest-{what}-3-coming"))?;
        v.run(0.5, FRAME)?;
        keep(v, &format!("rest-{what}-4-back"))
    };
    rests(&mut v, "look")?;
    // The bar of looking flows into the one of writing and back: its foot at moments one below the other.
    const FOOT: u32 = 170;
    let strip = |v: &crate::viewer::Film| -> Result<Vec<u8>> { Ok(v.page.ui.board.read()?[((ROOM.1 - FOOT) * ROOM.0 * 4) as usize..].to_vec()) };
    for (name, key) in [("opening", VK_E), ("closing", VK_ESCAPE)] {
        let mut sheet = strip(&v)?;
        v.page.key(key, false, false);
        for step in [0.03, 0.05, 0.07, 0.1, 0.25, 0.6] {
            v.run(step, FRAME)?;
            sheet.extend(strip(&v)?);
        }
        write(&film.folder.join(format!("v-edit-{name}.png")), (ROOM.0, 7 * FOOT), &sheet)?;
    }
    v.page.key(VK_RIGHT, false, false);
    v.run(0.07, FRAME)?;
    keep(&v, "next-0")?;
    v.run(0.8, FRAME)?;
    keep(&v, "next-1")?;
    v.page.key(VK_LEFT, false, false);
    v.run(0.8, FRAME)?;
    v.page.key(VK_R, false, false);
    v.run(0.08, FRAME)?;
    keep(&v, "turn-0")?;
    v.run(0.8, FRAME)?;
    keep(&v, "turn-1")?;
    v.page.key(VK_R, false, true);
    v.run(0.8, FRAME)?;
    v.page.wheel(7.0, false);
    v.run(1.5, FRAME)?;
    keep(&v, "near")?;
    v.page.key(VK_0, false, false);
    v.page.ui.pointer = ui::touch::Pointer { at: Some(point(620.0, 180.0)), menu: true, ..Default::default() };
    v.run(1.0, FRAME)?;
    keep(&v, "menu")?;
    v.page.key(VK_ESCAPE, false, false);
    v.run(0.5, FRAME)?;
    let hand = |v: &mut crate::viewer::Film, path: &[(f32, f32)]| -> Result<()> {
        for (i, (x, y)) in path.iter().enumerate() {
            v.page.ui.pointer.at = Some(point(*x, *y));
            if i == 0 {
                (v.page.ui.pointer.down, v.page.ui.pointer.pressed) = (true, true);
            }
            v.run(FRAME, FRAME)?;
        }
        (v.page.ui.pointer.down, v.page.ui.pointer.released) = (false, true);
        v.run(0.4, FRAME)
    };
    let wave = |x: f32, y: f32, w: f32, h: f32| (0..60).map(|i| (x + w * i as f32 / 60.0, y + h * (i as f32 * 0.32).sin())).collect::<Vec<_>>();
    v.page.key(VK_E, false, false);
    v.run(0.6, FRAME)?;
    hand(&mut v, &wave(300.0, 220.0, 420.0, 40.0))?;
    v.page.key(VK_H, false, false);
    v.run(0.3, FRAME)?;
    hand(&mut v, &wave(300.0, 340.0, 420.0, 6.0))?;
    keep(&v, "edit-pen")?;
    rests(&mut v, "edit")?;
    v.page.film_tool(crate::viewer::Tool::Crop);
    v.run(0.5, FRAME)?;
    hand(&mut v, &[(240.0, 150.0), (500.0, 300.0), (860.0, 460.0)])?;
    keep(&v, "edit-crop")?;
    v.page.key(VK_ESCAPE, false, false);
    v.run(0.8, FRAME)?;
    keep(&v, "edit-leave")
}

/// The row of apps closing up while the launcher's button is a panel, and making room for it again:
/// the foot of the screen at moments one below the other, for each way the dock stands.
fn middle(film: &mut Film) -> Result<()> {
    const FOOT: u32 = 230;
    let strip = |film: &mut Film| -> Result<Vec<u8>> { Ok(film.scene.ui.board.read()?[((SIZE.1 - FOOT) * SIZE.0 * 4) as usize..].to_vec()) };
    for (name, left, apart, what) in [("middle", false, false, Open::Launcher), ("apart", false, true, Open::Launcher), ("left", true, false, Open::Launcher), ("tools", false, false, Open::Tools)] {
        (film.scene.config.left, film.scene.config.apart) = (left, apart);
        film.scene.ui.pointer.at = None;
        film.run(1.5)?;
        for (side, open) in [("opening", Some(what)), ("closing", None)] {
            let mut sheet = strip(film)?;
            film.scene.toggle(open);
            for step in [0.04, 0.05, 0.06, 0.08, 0.12] {
                film.run(step)?;
                sheet.extend(strip(film)?);
            }
            film.run(1.0)?;
            film.rests()?;
            sheet.extend(strip(film)?);
            write(&film.folder.join(format!("{name}-{side}.png")), (SIZE.0, 7 * FOOT), &sheet)?;
            if open.is_some() {
                film.save(&format!("{name}-open"))?;
            }
        }
    }
    Ok(())
}

/// One panel opened while another is there: the lower half of the screen at moments one below the other.
fn swap(film: &mut Film) -> Result<()> {
    const FOOT: u32 = 620;
    let strip = |film: &mut Film| -> Result<Vec<u8>> { Ok(film.scene.ui.board.read()?[((SIZE.1 - FOOT) * SIZE.0 * 4) as usize..].to_vec()) };
    let c = &mut film.scene.config;
    (c.left, c.apart, c.size, c.lift, c.columns, c.extent, c.pin_rows) = (false, true, 0, true, 7, 2, 3);
    for (name, first, then) in [("now-start", Open::Now, Some(Open::Launcher)), ("start-now", Open::Launcher, Some(Open::Now)), ("start-close", Open::Launcher, None), ("tray-start", Open::Tray, Some(Open::Launcher)), ("menu-start", Open::Menu(2), Some(Open::Launcher))] {
        film.scene.ui.pointer.at = None;
        film.scene.toggle(None);
        film.run(1.5)?;
        film.scene.toggle(Some(first));
        film.run(1.2)?;
        film.scene.toggle(then);
        let mut sheet = Vec::new();
        for step in [0.03, 0.04, 0.05, 0.06, 0.08, 0.12, 1.0] {
            film.run(step)?;
            sheet.extend(strip(film)?);
        }
        write(&film.folder.join(format!("{name}.png")), (SIZE.0, 7 * FOOT), &sheet)?;
    }
    Ok(())
}

/// Panels on their way out of their buttons, two rows, and back, two more: every second frame, a third as large.
fn motion(film: &mut Film) -> Result<()> {
    const W: usize = 320;
    const H: usize = 230;
    film.scene.config.apart = true;
    for (name, what) in [("launcher", Open::Launcher), ("now", Open::Now), ("tray", Open::Tray), ("tools", Open::Tools), ("desk", Open::Desk(900, 500, 7))] {
        let mut sheet = vec![0u8; W * 8 * H * 4 * 4];
        for (row, open) in [(0, true), (2, false)] {
            film.scene.ui.pointer.at = None;
            film.scene.toggle(open.then_some(what));
            for n in 0..16 {
                film.run(FRAME * 2.0)?;
                let all = film.scene.ui.board.read()?;
                let middle = film.scene.panels.first().map_or(960.0, |p| p.place().center().x) as usize;
                let left = middle.saturating_sub(W * 3 / 2).min(SIZE.0 as usize - W * 3);
                let top = if name == "desk" { 380 } else { SIZE.1 as usize - H * 3 };
                for y in 0..H {
                    for x in 0..W {
                        let from = ((top + y * 3 + 1) * SIZE.0 as usize + left + x * 3 + 1) * 4;
                        let to = (((row + n / 8) * H + y) * W * 8 + n % 8 * W + x) * 4;
                        sheet[to..to + 4].copy_from_slice(&all[from..from + 4]);
                    }
                }
            }
            film.run(1.0)?;
        }
        write(&film.folder.join(format!("{name}.png")), (W as u32 * 8, H as u32 * 4), &sheet)?;
    }
    Ok(())
}

/// The dock at either side of the screen, and its small picture in the settings.
fn edges(film: &mut Film) -> Result<()> {
    use crate::settings::{Settings, Tab};
    for edge in [1, 2, 3] {
        let c = &mut film.scene.config;
        (c.edge, c.seconds, c.date, c.size) = (edge, true, true, 0);
        c.corner = std::array::from_fn(|_| true);
        film.scene.ui.pointer.at = None;
        film.scene.toggle(None);
        film.run(1.0)?;
        film.save(&format!("{edge}-rest"))?;
        let d = film.scene.dock();
        film.scene.ui.pointer.at = Some(d.cell(1).center());
        film.run(1.0)?;
        film.save(&format!("{edge}-app"))?;
        film.scene.ui.pointer.at = Some(d.sound().center());
        film.run(1.0)?;
        film.save(&format!("{edge}-sound"))?;
        film.scene.ui.pointer.at = None;
        for (name, what) in [("now", Open::Now), ("start", Open::Launcher), ("tray", Open::Tray)] {
            film.scene.toggle(Some(what));
            film.run(0.08)?;
            film.save(&format!("{edge}-{name}-comes"))?;
            film.run(1.0)?;
            film.save(&format!("{edge}-{name}"))?;
            film.scene.toggle(None);
            film.run(1.0)?;
        }
    }
    // The dock as its page shows it, and that while the sidebar goes: the two move as one.
    let (dev, size) = (film.scene.ui.board.device().clone(), (980u32, 720u32));
    let mut s = Settings::new(&dev, size, 1.0, film.scene.ui.dark(), true)?;
    s.tab = Tab::Dock;
    for edge in [0, 1, 2, 3] {
        s.shows(|c| (c.edge, c.date) = (edge, true));
        for n in 0..3 {
            (0..4).try_for_each(|_| s.frame(FRAME).map(drop))?;
            write(&film.folder.join(format!("page-{edge}-{n}.png")), size, &s.ui.board.read()?)?;
        }
        (0..60).try_for_each(|_| s.frame(FRAME).map(drop))?;
        write(&film.folder.join(format!("page-{edge}.png")), size, &s.ui.board.read()?)?;
        for away in [true, false] {
            ui::side::fold(&s.ui, away, false);
            for n in 0..4 {
                (0..4).try_for_each(|_| s.frame(FRAME).map(drop))?;
                write(&film.folder.join(format!("page-{edge}-{}-{n}.png", if away { "folds" } else { "opens" })), size, &s.ui.board.read()?)?;
            }
            (0..60).try_for_each(|_| s.frame(FRAME).map(drop))?;
        }
    }
    Ok(())
}

/// Start going back into its button, every frame of the end of it, close up.
fn merge(film: &mut Film) -> Result<()> {
    const PART: (usize, usize) = (260, 200);
    let c = &mut film.scene.config;
    (c.left, c.apart, c.size, c.lift, c.columns, c.extent, c.pin_rows) = (false, true, 0, true, 7, 2, 3);
    // None is put anywhere once it stands still.
    for what in [Open::Launcher, Open::Tools, Open::Run, Open::Now, Open::Tray, Open::Menu(2)] {
        film.scene.ui.pointer.at = None;
        film.scene.toggle(None);
        film.run(1.5)?;
        film.scene.toggle(Some(what));
        let cover = |film: &Film| film.scene.panels.iter().find(|p| p.what == what).map(|p| (p.cover(), p.moving()));
        let (mut was, mut most) = (None::<(render::glass::geometry::Rect, bool)>, 0.0f32);
        for _ in 0..240 {
            film.run(FRAME)?;
            let now = cover(film);
            if let (Some((a, true)), Some((b, false))) = (was, now) {
                most = most.max((a.x - b.x).abs()).max((a.y - b.y).abs()).max((a.w - b.w).abs()).max((a.h - b.h).abs());
            }
            was = now;
        }
        println!("comes to rest {:?} within {most:.2}", cover(film));
        assert!(most < 0.5 && was.is_some_and(|w| !w.1), "snaps");
    }
    for (name, what, opening, on) in [
        ("in", Open::Launcher, false, false), ("out", Open::Launcher, true, false), ("in-on", Open::Launcher, false, true),
        ("app-in", Open::Menu(2), false, false), ("app-out", Open::Menu(2), true, false), ("app-in-on", Open::Menu(2), false, true),
    ] {
        film.scene.ui.pointer.at = None;
        film.scene.toggle(None);
        film.run(1.5)?;
        film.scene.toggle(Some(what));
        film.run(1.5)?;
        let home = film.scene.panels.iter().find(|p| p.what == what).map(ui::panel::Panel::home).unwrap_or_default();
        // The pointer that closed it stays on its button: the icon settles and does not play again.
        film.scene.ui.pointer.at = on.then(|| home.center());
        film.scene.toggle(None);
        if opening {
            film.run(1.5)?;
            film.scene.toggle(Some(what));
        }
        let (x, y) = ((home.center().x as usize).saturating_sub(PART.0 / 2), SIZE.1 as usize - PART.1);
        let mut sheet = vec![0u8; PART.0 * 8 * PART.1 * 8 * 4];
        // All of the screen too, a third as large, every other frame.
        let small = (SIZE.0 as usize / 3, SIZE.1 as usize / 3);
        let mut whole = vec![0u8; small.0 * 4 * small.1 * 4 * 4];
        for n in 0..64 {
            film.run(FRAME)?;
            if let Some(p) = film.scene.panels.iter().find(|p| p.what == what) {
                println!("{name} {n}: {}", p.told());
            }
            let all = film.scene.ui.board.read()?;
            if n % 2 == 0 && n < 32 {
                for row in 0..small.1 * small.0 {
                    let (px, py) = (row % small.0, row / small.0);
                    let from = (py * 3 * SIZE.0 as usize + px * 3) * 4;
                    let to = ((n / 8 * small.1 + py) * small.0 * 4 + n / 2 % 4 * small.0 + px) * 4;
                    whole[to..to + 4].copy_from_slice(&all[from..from + 4]);
                }
            }
            for row in 0..PART.1 {
                let from = ((y + row) * SIZE.0 as usize + x) * 4;
                let to = ((n / 8 * PART.1 + row) * PART.0 * 8 + n % 8 * PART.0) * 4;
                sheet[to..to + PART.0 * 4].copy_from_slice(&all[from..from + PART.0 * 4]);
            }
        }
        write(&film.folder.join(format!("{name}.png")), (PART.0 as u32 * 8, PART.1 as u32 * 8), &sheet)?;
        write(&film.folder.join(format!("{name}-all.png")), (small.0 as u32 * 4, small.1 as u32 * 4), &whole)?;
    }
    Ok(())
}

/// The corner while all of it is turned off, while it comes back, and its panel out of the bare place and back:
/// a frame of each eight, three rows of eight.
fn gone_corner(film: &mut Film) -> Result<()> {
    const PART: (usize, usize) = (420, 330);
    let was = film.scene.config.corner;
    film.scene.ui.pointer.at = None;
    let mut sheet = vec![0u8; PART.0 * 8 * PART.1 * 4 * 4];
    for step in 0..4 {
        match step {
            0 => film.scene.config.corner = [false; crate::config::CORNER.len()],
            3 => film.scene.config.corner = was,
            1 => film.scene.toggle(Some(Open::Now)),
            _ => film.scene.toggle(None),
        }
        for n in 0..8 {
            film.run(FRAME * 5.0)?;
            let all = film.scene.ui.board.read()?;
            for row in 0..PART.1 {
                let from = ((SIZE.1 as usize - PART.1 + row) * SIZE.0 as usize + SIZE.0 as usize - PART.0) * 4;
                let to = ((step * PART.1 + row) * PART.0 * 8 + n * PART.0) * 4;
                sheet[to..to + PART.0 * 4].copy_from_slice(&all[from..from + PART.0 * 4]);
            }
        }
        film.run(1.0)?;
    }
    write(&film.folder.join("gone.png"), (PART.0 as u32 * 8, PART.1 as u32 * 4), &sheet)
}

/// The dock keeps a picture of itself while it rests. Glass of another kind must show.
fn dock_follows_the_glass(film: &mut Film) -> Result<()> {
    use render::glass::recipe;
    let (was, only) = (recipe::chosen(), std::mem::replace(&mut film.scene.dock_only, true));
    let mut seen = Vec::new();
    for variant in recipe::Variant::ALL {
        recipe::choose(recipe::Glass::of(variant));
        film.run(1.0)?;
        film.save(&format!("0-glass-{}", variant.name()))?;
        seen.push(film.scene.ui.board.read()?);
    }
    recipe::choose(was);
    film.scene.dock_only = only;
    film.run(1.0)?;
    assert!(seen[0] != seen[1] && seen[1] != seen[2], "the dock follows the glass");
    Ok(())
}

fn write(path: &Path, (w, h): (u32, u32), bgra: &[u8]) -> Result<()> {
    // SAFETY: WIC calls on objects made here, with a buffer of the picture's size.
    unsafe {
        let wic: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
        let stream = wic.CreateStream()?;
        stream.InitializeFromFilename(&HSTRING::from(path), GENERIC_WRITE.0)?;
        let encoder = wic.CreateEncoder(&GUID_ContainerFormatPng, std::ptr::null())?;
        encoder.Initialize(&stream, WICBitmapEncoderNoCache)?;
        let mut frame = None;
        encoder.CreateNewFrame(&mut frame, std::ptr::null_mut())?;
        let Some(frame) = frame else { return Ok(()) };
        frame.Initialize(None)?;
        frame.SetSize(w, h)?;
        let mut format = GUID_WICPixelFormat32bppBGRA;
        frame.SetPixelFormat(&mut format)?;
        frame.WritePixels(h, w * 4, bgra)?;
        frame.Commit()?;
        encoder.Commit()
    }
}

/// The corner of the dock with all of it and with less, one below the other, and the hidden icons
/// growing out of a corner that has no arrow for them.
fn all_corners(film: &mut Film) -> Result<()> {
    let s = &mut film.scene;
    s.ui.still = true;
    let (w, h) = s.ui.board.size();
    let (cw, ch) = (440usize, 100usize);
    for apart in [false, true] {
        s.config.apart = apart;
        for chips in 0..8 {
            s.state.dnd = chips & 1 != 0;
            s.state.battery = (chips & 2 != 0).then_some((82, true));
            s.state.lang = (chips & 4 != 0).then_some(['E', 'N']);
            let mut out = vec![0u8; 32 * cw * ch * 4];
            for mask in 0..32usize {
                s.config.corner = std::array::from_fn(|i| i >= 5 || mask & (1 << i) != 0);
                s.frame(FRAME)?;
                let pixels = s.ui.board.read()?;
                let x = (s.dock().now.right().ceil() as usize + 6).min(w as usize) - cw;
                for row in 0..ch {
                    let a = ((h as usize - ch + row) * w as usize + x) * 4;
                    let b = ((mask / 4 * ch + row) * 4 + mask % 4) * cw * 4;
                    out[b..b + cw * 4].copy_from_slice(&pixels[a..a + cw * 4]);
                }
            }
            write(&film.folder.join(format!("corner-{apart}-{chips}.png")), ((cw * 4) as u32, (ch * 8) as u32), &out)?;
        }
    }
    Ok(())
}

fn corners(film: &mut Film) -> Result<()> {
    const STRIP: (usize, usize) = (760, 110);
    let (all, state) = (film.scene.config.corner, film.scene.state);
    let mut strips = Vec::new();
    film.scene.ui.pointer = Default::default();
    let most = crate::now::State { dnd: true, battery: Some((82, true)), lang: Some(['E', 'N']), ..state };
    let hidden = [true, true, true, true, false, true, true, false];
    for (shown, state) in [
        ([true; crate::config::CORNER.len()], state),
        ([false, false, true, true, true, false, false, false], state),
        ([false, false, false, false, true, false, false, false], state),
        ([false, false, false, true, false, false, false, false], state),
        ([true, true, false, false, false, false, false, false], state),
        ([false; crate::config::CORNER.len()], state),
        // Without the clock, and with all that a laptop with two languages has.
        (hidden, state),
        ([true; crate::config::CORNER.len()], most),
        (hidden, most),
        ([false, false, false, false, false, true, true, false], most),
    ] {
        film.scene.state = state;
        film.scene.config.corner = shown;
        film.run(1.2)?;
        let whole = film.scene.ui.board.read()?;
        let (wide, high) = (SIZE.0 as usize, SIZE.1 as usize);
        for y in high - STRIP.1..high {
            strips.extend_from_slice(&whole[(y * wide + wide - STRIP.0) * 4..(y + 1) * wide * 4]);
        }
    }
    let size = (STRIP.0 as u32, (strips.len() / (STRIP.0 * 4)) as u32);
    write(&film.folder.join("p-corner.png"), size, &strips)?;
    film.scene.toggle(Some(Open::Tray));
    film.run(1.5)?;
    film.save("p-corner-tray")?;
    film.scene.toggle(None);
    (film.scene.config.corner, film.scene.state) = (all, state);
    film.run(1.5)
}

/// The panel behind the clock with all of it and with less, side by side.
fn panels(film: &mut Film) -> Result<()> {
    const WIDE: usize = 416;
    const HIGH: usize = 1000;
    let mixes: [([bool; 10], bool); 6] = [
        ([true; 10], true),
        ([true; 10], false),
        ([false; 10], true),
        ([true, false, false, true, false, false, true, true, false, false], true),
        ([false, false, false, false, true, false, false, false, true, true], false),
        ([false, true, false, false, false, true, false, true, true, true], true),
    ];
    let mut shots = Vec::new();
    for (shows, full) in mixes {
        film.scene.config.panel = shows;
        film.scene.now.room = SIZE.1 as f32;
        film.scene.now.plays = full.then(|| crate::media::Plays { title: "A song".into(), artist: "Somebody".into(), on: true, pos: Some(74.0), end: Some(218.0), can_seek: true, count: 2, index: 0, ..Default::default() });
        let note = |id, title: &str| crate::notes::Note { id, app: "Mail".into(), from: String::new(), title: title.into(), body: "Some words".into(), at: crate::notes::now() };
        film.scene.now.notes = if full { vec![note(1, "A letter"), note(2, "Another")] } else { Vec::new() };
        film.run(0.1)?;
        film.scene.toggle(Some(Open::Now));
        film.run(1.8)?;
        shots.push(film.scene.ui.board.read()?);
        film.scene.toggle(None);
        film.run(1.5)?;
    }
    let (wide, high) = (SIZE.0 as usize, SIZE.1 as usize);
    let mut all = Vec::new();
    for y in high - HIGH..high {
        for shot in &shots {
            all.extend_from_slice(&shot[(y * wide + wide - WIDE) * 4..(y + 1) * wide * 4]);
        }
    }
    write(&film.folder.join("p-panel.png"), ((WIDE * shots.len()) as u32, HIGH as u32), &all)?;
    film.scene.config.panel = [true; 10];
    // All notifications, whole: a few beside the rest, many in the calendar's place.
    let words = "The train leaves at eight, so be at the station a little before that, and bring something to read and to eat along: it takes most of the day to get there, and there is nothing on board.";
    for (m, many) in [2, 14].into_iter().enumerate() {
        film.scene.now.notes = (0..many).map(|n| crate::notes::Note { id: 50 + n, app: "Mail".into(), from: String::new(), title: format!("Letter {n}"), body: if n % 3 == 0 { words.into() } else { "Some words".into() }, at: crate::notes::now() }).collect();
        film.scene.toggle(Some(Open::Now));
        film.run(1.8)?;
        write(&film.folder.join(format!("p-notes{m}-0.png")), SIZE, &film.scene.ui.board.read()?)?;
        film.scene.now.spread(&film.scene.ui, true);
        film.scene.now_fits();
        for k in 1..6 {
            film.run(if k < 5 { 0.05 } else { 1.5 })?;
            write(&film.folder.join(format!("p-notes{m}-{k}.png")), SIZE, &film.scene.ui.board.read()?)?;
        }
        // And back: the day is there once, and nothing of it comes in a second time.
        film.scene.now.spread(&film.scene.ui, false);
        film.scene.now_fits();
        for k in 0..12 {
            film.run(0.1)?;
            write(&film.folder.join(format!("p-back{m}-{k:02}.png")), SIZE, &film.scene.ui.board.read()?)?;
        }
        film.scene.toggle(None);
        film.run(1.5)?;
    }
    (film.scene.now.plays, film.scene.now.notes) = (None, Vec::new());
    film.run(0.5)
}

fn more_shots(film: &mut Film) -> Result<()> {
    let dark = film.scene.ui.dark();
    let dev = film.scene.ui.board.device().clone();
    let size = (1080, 690);
    let base = std::env::temp_dir().join("meniscus-more-shots");
    let left_dir = base.join("Photos");
    let right_dir = base.join("Archive");
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(&left_dir).ok();
    std::fs::create_dir_all(&right_dir).ok();
    let _ = std::fs::write(left_dir.join("notes.txt"), "hello world");
    let _ = std::fs::write(left_dir.join("todo.txt"), "buy milk");
    let _ = std::fs::write(right_dir.join("report.txt"), "summary");
    let _ = std::fs::write(right_dir.join("budget.csv"), "a,b\n1,2");
    let px: Vec<u8> = (0..128 * 96).flat_map(|i| { let x = (i % 128) as u8; let y = (i / 128) as u8; [x * 2, y * 2, 180, 255] }).collect();
    let _ = write(&left_dir.join("beach.png"), (128, 96), &px);
    let _ = write(&left_dir.join("sunset.png"), (128, 96), &px);

    let load = |f: &mut crate::files::Page| -> Result<()> {
        for _ in 0..80 {
            f.ready();
            f.frame(FRAME)?;
            std::thread::sleep(std::time::Duration::from_millis(4));
        }
        Ok(())
    };

    // Split view settled (wait for thumbnails in both panes)
    let mut f = crate::files::film_of(&dev, size, dark, &left_dir.to_string_lossy())?;
    f.ui.still = false;
    load(&mut f)?;
    f.split_film(&right_dir.to_string_lossy(), 0.5);
    for _ in 0..120 {
        f.ready();
        f.frame(FRAME)?;
        std::thread::sleep(std::time::Duration::from_millis(6));
    }
    write(&film.folder.join("m-split.png"), size, &f.ui.board.read()?)?;
    // Also show more-menu with Split view ticked on
    f.bar_more_film();
    load(&mut f)?;
    write(&film.folder.join("m-more-menu-split.png"), size, &f.ui.board.read()?)?;

    // Letters typed with nothing to take them: the search opens with them.
    let mut f = crate::files::film_of(&dev, size, dark, &left_dir.to_string_lossy())?;
    f.ui.still = false;
    load(&mut f)?;
    for (n, c) in "sun".chars().enumerate() {
        f.typed(c);
        for _ in 0..4 {
            f.ready();
            f.frame(FRAME)?;
        }
        if n == 0 {
            write(&film.folder.join("m-typed-first.png"), size, &f.ui.board.read()?)?;
        }
    }
    load(&mut f)?;
    write(&film.folder.join("m-typed.png"), size, &f.ui.board.read()?)?;

    // Split view opening & closing moment strips
    let mut f = crate::files::film_of(&dev, size, dark, &left_dir.to_string_lossy())?;
    f.ui.still = false;
    load(&mut f)?;
    f.split_toggle_film(Some(&right_dir.to_string_lossy()));
    for step in 0..4 {
        for _ in 0..4 {
            f.ready();
            f.frame(FRAME)?;
        }
        write(&film.folder.join(format!("m-split-open-{step}.png")), size, &f.ui.board.read()?)?;
    }
    load(&mut f)?;
    f.split_toggle_film(None);
    for step in 0..4 {
        for _ in 0..4 {
            f.ready();
            f.frame(FRAME)?;
        }
        write(&film.folder.join(format!("m-split-close-{step}.png")), size, &f.ui.board.read()?)?;
    }

    // Header "More" menu
    let mut f = crate::files::film_of(&dev, size, dark, &left_dir.to_string_lossy())?;
    f.ui.still = false;
    load(&mut f)?;
    f.bar_more_film();
    load(&mut f)?;
    write(&film.folder.join("m-more-menu.png"), size, &f.ui.board.read()?)?;

    // Batch rename sheet
    let mut f = crate::files::film_of(&dev, size, dark, &left_dir.to_string_lossy())?;
    f.ui.still = false;
    load(&mut f)?;
    f.batch_film();
    load(&mut f)?;
    write(&film.folder.join("m-batch.png"), size, &f.ui.board.read()?)?;

    // Picture submenu
    let mut f = crate::files::film_of(&dev, size, dark, &left_dir.to_string_lossy())?;
    f.ui.still = false;
    load(&mut f)?;
    f.pic_menu_film("beach.png");
    load(&mut f)?;
    write(&film.folder.join("m-pic-menu.png"), size, &f.ui.board.read()?)?;

    // Notepad Go to line + selection char/word count
    let np = crate::notepad::film_more(&dev, (900, 560), dark)?;
    write(&film.folder.join("m-note-goto.png"), (900, 560), &np)?;

    // Empty and wrong places in Files
    let empty_dir = base.join("Empty");
    std::fs::create_dir_all(&empty_dir)?;
    for (name, path, query, trouble) in [
        ("m-empty-folder.png", None, "", None),
        ("m-empty-search.png", None, "zzzznotfound", None),
        ("m-empty-bin.png", Some(crate::art::BIN), "", None),
        ("m-err-denied.png", None, "", Some("You don\u{2019}t have permission to open this folder.")),
        ("m-err-gone.png", None, "", Some("This folder isn\u{2019}t there anymore.")),
        ("m-err-drive.png", None, "", Some("This drive is asleep or has no disc. Wait a moment or reconnect it, then try again.")),
        ("m-err-net.png", None, "", Some("Could not reach this computer. Check your network and try again.")),
    ] {
        let mut f = crate::files::film_of(&dev, size, dark, &empty_dir.to_string_lossy())?;
        f.ui.still = false;
        load(&mut f)?;
        f.state_film(path, query, trouble);
        load(&mut f)?;
        write(&film.folder.join(name), size, &f.ui.board.read()?)?;
    }

    let _ = std::fs::remove_dir_all(&base);
    Ok(())
}

/// Only the pages of the settings, whole, and the window of files.
/// Windows closed one after the other from their previews, the pointer at rest on the cross; and the place of
/// the files opened last with nothing in it.
/// The large sheets as they come and go, sixty pictures a second.
fn pours(film: &mut Film) -> Result<()> {
    for (name, what) in [("start", Open::Launcher), ("now", Open::Now)] {
        for (way, open) in [("a", Some(what)), ("b", None)] {
            film.scene.toggle(open);
            for n in 0..30 {
                film.run(1.0 / 60.0)?;
                film.save(&format!("{name}-{way}-{n:02}"))?;
            }
            film.run(0.6)?;
        }
    }
    Ok(())
}

fn shut(film: &mut Film) -> Result<()> {
    let Some(i) = film.scene.running() else { return Ok(()) };
    film.scene.ui.pointer = ui::touch::Pointer { at: Some(film.scene.dock().icon(i, 0.0).center()), ..Default::default() };
    film.run(0.3)?;
    film.scene.peek.film(4);
    film.run(1.0)?;
    film.scene.ui.pointer.at = Some(film.scene.peek.cross(0));
    film.run(0.3)?;
    film.save("a-0")?;
    for round in 0..3 {
        film.scene.peek.closed(0);
        for n in 1..8 {
            film.run(0.05)?;
            film.save(&format!("a-{round}-{n}"))?;
        }
        film.run(0.8)?;
        film.save(&format!("a-{round}-8"))?;
    }
    film.scene.peek.closed(0);
    for n in 0..5 {
        film.run(0.05)?;
        film.save(&format!("b-{n}"))?;
    }
    let dev = film.scene.ui.board.device().clone();
    let size = (1080, 690);
    let mut files = crate::files::film_of(&dev, size, film.scene.ui.dark(), "recent:")?;
    for _ in 0..120 {
        files.frame(FRAME)?;
    }
    write(&film.folder.join("recent.png"), size, &files.ui.board.read()?)
}

fn pages(film: &mut Film) -> Result<()> {
    use crate::settings::{Settings, Tab};
    let dark = film.scene.ui.dark();
    let dev = film.scene.ui.board.device().clone();
    let size = (980, 2450);
    // The page of Files is the longest by far.
    let mut long = Settings::new(&dev, (980, 2500), 1.0, dark, true)?;
    long.tab = Tab::Files;
    for _ in 0..100 {
        long.frame(FRAME)?;
    }
    write(&film.folder.join("p-Files.png"), (980, 2500), &long.ui.board.read()?)?;
    let mut s = Settings::new(&dev, size, 1.0, dark, true)?;
    for tab in [Tab::General, Tab::Look, Tab::Dock, Tab::Controls, Tab::Launcher, Tab::Windows, Tab::Desktop, Tab::Toasts, Tab::Clipboard, Tab::Snip, Tab::Replay, Tab::Files, Tab::Notepad, Tab::Tasks, Tab::Tidy, Tab::About] {
        s.tab = tab;
        for _ in 0..100 {
            s.frame(FRAME)?;
        }
        write(&film.folder.join(format!("p-{tab:?}.png")), size, &s.ui.board.read()?)?;
    }
    // The dock set to hide, then its page asked to be reset.
    let mut hiding = Settings::new(&dev, size, 1.0, dark, true)?;
    for (name, at) in [("p-Dock-hides", point(904.0, 462.0)), ("p-Dock-sure", point(896.0, 2197.0))] {
        for down in [true, false] {
            hiding.ui.pointer = ui::touch::Pointer { at: Some(at), down, pressed: down, released: !down, ..Default::default() };
            hiding.frame(FRAME)?;
        }
        hiding.ui.pointer = Default::default();
        // On the way: the cards make room.
        for step in 0..3 {
            for _ in 0..4 {
                hiding.frame(FRAME)?;
            }
            write(&film.folder.join(format!("{name}-{step}.png")), size, &hiding.ui.board.read()?)?;
        }
        for _ in 0..100 {
            hiding.frame(FRAME)?;
        }
        write(&film.folder.join(format!("{name}.png")), size, &hiding.ui.board.read()?)?;
    }
    // Found by other words, and gone to.
    for (name, words) in [("p-find", "autohide taskbar"), ("p-find-size", "size"), ("p-find-none", "xqzzt"), ("p-goal", "")] {
        if name == "p-goal" {
            s.typed('\u{1}');
            "wsl".chars().for_each(|c| s.typed(c));
            s.enter();
        } else {
            s.typed('\u{1}');
            words.chars().for_each(|c| s.typed(c));
        }
        for _ in 0..if words.is_empty() { 40 } else { 100 } {
            s.frame(FRAME)?;
        }
        write(&film.folder.join(format!("{name}.png")), size, &s.ui.board.read()?)?;
    }
    let mut files = crate::files::film(&dev, (1080, 690), dark)?;
    files.ui.pointer.at = Some(point(100.0, 126.0));
    for _ in 0..90 {
        files.ready();
        files.frame(FRAME)?;
        std::thread::sleep(std::time::Duration::from_millis(4));
    }
    write(&film.folder.join("p-window.png"), (1080, 690), &files.ui.board.read()?)?;
    // The other view dissolves over this one.
    for down in [true, false] {
        files.ui.pointer = ui::touch::Pointer { at: Some(point(936.0, 78.0)), down, pressed: down, released: !down, ..Default::default() };
        files.frame(FRAME)?;
    }
    for n in 0..3 {
        for _ in 0..4 {
            files.frame(FRAME)?;
        }
        write(&film.folder.join(format!("p-view{n}.png")), (1080, 690), &files.ui.board.read()?)?;
    }
    for down in [true, false] {
        files.ui.pointer = ui::touch::Pointer { at: Some(point(936.0, 78.0)), down, pressed: down, released: !down, ..Default::default() };
        files.frame(FRAME)?;
    }
    files.ui.pointer = Default::default();
    for _ in 0..60 {
        files.frame(FRAME)?;
    }
    // Words inside files, of a made-up folder.
    let held = std::env::temp_dir().join("meniscus-within-shots");
    let _ = std::fs::create_dir_all(held.join("Recipes"));
    for (name, text) in [("Shopping.txt", "bread\nmilk and green tea\n"), ("Recipes\\Iced tea.md", "# Summer\nBrew the green tea, then let it cool over ice with a slice of lemon.\n"), ("notes.rs", "// Caf\u{e9}: order more GREEN TEA on Monday\nfn main() {}\n"), ("other.txt", "nothing here")] {
        std::fs::write(held.join(name), text).map_err(|_| windows::Win32::Foundation::E_FAIL)?;
    }
    let mut found = crate::files::film_of(&dev, (1080, 690), dark, &held.to_string_lossy())?;
    found.within_film("green tea");
    for _ in 0..90 {
        found.ready();
        found.frame(FRAME)?;
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    write(&film.folder.join("p-within.png"), (1080, 690), &found.ui.board.read()?)?;
    let _ = std::fs::remove_dir_all(held);
    // The pane beside the files, about files of our own.
    let at = std::env::temp_dir().join("meniscus-pane");
    let _ = std::fs::create_dir_all(at.join("A folder"));
    let _ = std::fs::write(at.join("Some words.txt"), "The first line\nand another one\n\nfn main() {\n    println!(\"hello\");\n}\n");
    write(&at.join("A picture with a rather long name of its own.png"), (980, 720), &s.ui.board.read()?[..980 * 720 * 4])?;
    files.pane_film(&at.to_string_lossy());
    for n in 0..5 {
        if n > 0 {
            files.key(windows::Win32::UI::Input::KeyboardAndMouse::VK_RIGHT.0, false);
        }
        // The files make room for it.
        for m in 0..if n == 1 { 3 } else { 0 } {
            for _ in 0..5 {
                files.frame(FRAME)?;
            }
            write(&film.folder.join(format!("p-pane-came{m}.png")), (1080, 690), &files.ui.board.read()?)?;
        }
        for _ in 0..70 {
            files.ready();
            files.frame(FRAME)?;
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        write(&film.folder.join(format!("p-pane{n}.png")), (1080, 690), &files.ui.board.read()?)?;
    }
    // The same files in an archive show their pictures too.
    if let Ok(zip) = crate::files::zip::pack(&[at.join("Some words.txt"), at.join("A picture with a rather long name of its own.png")].map(|p| p.to_string_lossy().into_owned())) {
        files.pane_film(&zip.to_string_lossy());
        for n in 0..3 {
            if n > 0 {
                files.key(windows::Win32::UI::Input::KeyboardAndMouse::VK_RIGHT.0, false);
            }
            for _ in 0..90 {
                files.ready();
                files.frame(FRAME)?;
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
            write(&film.folder.join(format!("p-zip{n}.png")), (1080, 690), &files.ui.board.read()?)?;
        }
        // One with a long name in a folder with a long name: both are in the path.
        let deep = at.join("A-rather-long-performance-build");
        let long = deep.join("A-long-performance-handoff.zip");
        std::fs::create_dir_all(&deep).and_then(|()| std::fs::copy(&zip, &long)).map_err(|_| windows_core::Error::from_thread())?;
        for (n, wide) in [900, 1080, 1500].into_iter().enumerate() {
            let mut files = crate::files::film_of(&dev, (wide, 690), dark, &long.to_string_lossy())?;
            for _ in 0..90 {
                files.ready();
                files.frame(FRAME)?;
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
            write(&film.folder.join(format!("p-long{n}.png")), (wide, 690), &files.ui.board.read()?)?;
        }
        // Made here, a moment ago.
        let _ = std::fs::remove_file(zip);
        files.pane_film(&at.to_string_lossy());
        for _ in 0..70 {
            files.ready();
            files.frame(FRAME)?;
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
    }
    // As another program's window to pick files in: to open one, to save one that is there, a folder.
    let ask = |lines: &[&str]| crate::files::Ask::read(lines.iter().map(|l| l.to_string()));
    let kinds = ["type\tPictures (*.png, *.jpg)\t*.png;*.jpg", "type\tAll files\t*.*"];
    for (n, lines) in [vec!["kind\topen", "many", kinds[0], kinds[1], "at\t2"], vec!["kind\tsave", "title\tExport the drawing", "ok\t&Export", "name\tSome words.txt", "replaces", kinds[1]], vec!["kind\tfolders"]].into_iter().enumerate() {
        let mut pick = crate::files::film_of(&dev, (980, 640), dark, &at.to_string_lossy())?;
        pick.ui.still = false;
        pick.wishes(ask(&lines));
        for step in 0..3 {
            if step == 1 && n == 0 {
                for _ in 0..2 {
                    pick.key(windows::Win32::UI::Input::KeyboardAndMouse::VK_RIGHT.0, false);
                    pick.key(windows::Win32::UI::Input::KeyboardAndMouse::VK_DOWN.0, false);
                }
            }
            if step == 1 && n == 1 {
                pick.accept();
            }
            if step == 2 && n == 0 {
                pick.kinds_film();
            }
            for _ in 0..70 {
                pick.ready();
                pick.frame(FRAME)?;
                std::thread::sleep(std::time::Duration::from_millis(3));
            }
            write(&film.folder.join(format!("p-pick{n}-{step}.png")), (980, 640), &pick.ui.board.read()?)?;
            if step == 2 - n {
                break;
            }
        }
    }
    // With controls the program added of its own: the arrow's menu, a combo box reached by Tab, and in a
    // window that is narrow.
    let added = [
        "kind\topen", "type\tAll files\t*.*", "type\tPictures (*.png, *.jpg)\t*.png;*.jpg",
        "control\tdrop\t1\t1\t\t", "item\t10\t1\tOpen", "item\t11\t1\tOpen as read only", "item\t12\t0\tOpen as a copy",
        "control\ttext\t2\t1\tEncoding:\t", "control\tcombo\t3\t1\t\t31", "item\t30\t1\tANSI", "item\t31\t1\tUTF-8", "item\t32\t1\tUTF-16 LE",
        "control\tcheck\t4\t1\tAdd to recent\t1", "control\tline\t7\t1\t\t", "control\ttext\t8\t1\tNote:\t", "control\tedit\t5\t1\t\tfirst draft",
        "control\tcheck\t6\t0\tRead only\t0",
    ];
    for (name, size) in [("p-added", (980, 640)), ("p-added-narrow", (720, 460))] {
        let mut pick = crate::files::film_of(&dev, size, dark, &at.to_string_lossy())?;
        pick.wishes(ask(&added));
        for step in ["", "-tab", "-menu", "-arrow"] {
            match step {
                // From the name on to the button, and on to its arrow and round to the first control.
                "-tab" => (0..5).for_each(|_| pick.key(windows::Win32::UI::Input::KeyboardAndMouse::VK_TAB.0, false)),
                "-menu" => pick.typed(' '),
                // Back round to the arrow, and what is behind it.
                "-arrow" => {
                    pick.key(windows::Win32::UI::Input::KeyboardAndMouse::VK_ESCAPE.0, false);
                    pick.held.shift = true;
                    pick.key(windows::Win32::UI::Input::KeyboardAndMouse::VK_TAB.0, false);
                    pick.held.shift = false;
                    pick.typed(' ');
                }
                _ => {}
            }
            for _ in 0..70 {
                pick.ready();
                pick.frame(FRAME)?;
                std::thread::sleep(std::time::Duration::from_millis(3));
            }
            write(&film.folder.join(format!("{name}{step}.png")), size, &pick.ui.board.read()?)?;
        }
    }
    // Windows' long menu, gone back from and opened again.
    let more = files.more_film(FRAME, |files, n| write(&film.folder.join(format!("p-more{n}.png")), (1080, 690), &files.ui.board.read()?))?;
    assert_eq!(more.0, more.1, "the long menu has all its rows the second time");
    files.bin_film(FRAME, |files, name| write(&film.folder.join(format!("p-bin-{name}.png")), (1080, 690), &files.ui.board.read()?))?;
    files.ask_film(FRAME, |files, name| write(&film.folder.join(format!("p-ask-{name}.png")), (1080, 690), &files.ui.board.read()?))?;
    // A look inside each of them, out of a row of the list.
    files.look_film();
    for n in 0..3 {
        files.key(if n == 0 { windows::Win32::UI::Input::KeyboardAndMouse::VK_HOME } else { windows::Win32::UI::Input::KeyboardAndMouse::VK_DOWN }.0, false);
        files.typed(' ');
        for (step, frames) in [1, 3, 4, 60].into_iter().enumerate() {
            for _ in 0..frames {
                files.ready();
                files.frame(FRAME)?;
                std::thread::sleep(std::time::Duration::from_millis(4));
            }
            let px = files.ui.board.read()?;
            let clear = px.chunks_exact(4).filter(|p| p[3] < 250).count();
            if clear > 0 {
                println!("look {n} {step}: {clear} pixels show what is under the window");
            }
            write(&film.folder.join(format!("p-look{n}{step}.png")), (1080, 690), &px)?;
        }
        files.typed(' ');
        for _ in 0..60 {
            files.frame(FRAME)?;
        }
    }
    // The drop on the window's buttons: it comes up, runs along, turns red, and goes.
    for (n, (x, steps)) in [(962.0, 3), (962.0, 30), (1041.0, 2), (1041.0, 3), (1041.0, 4), (1041.0, 90), (700.0, 6)].into_iter().enumerate() {
        files.ui.pointer.at = Some(point(x, 40.0));
        for _ in 0..steps {
            files.frame(FRAME)?;
        }
        write(&film.folder.join(format!("p-button{n}.png")), (1080, 690), &files.ui.board.read()?)?;
    }
    let pictures = crate::files::known(&windows::Win32::UI::Shell::FOLDERID_Pictures).unwrap_or_default();
    for (name, path, new) in [("home", "home:", None), ("list", r"C:\Windows", None), ("other", &pictures, None), ("days", r"C:\Users", Some(true)), ("tiles", r"C:\Windows", Some(false)), ("dates", r"C:\Windows", Some(true))] {
        for (n, all) in crate::files::both(&dev, path, new, (1080, 690), dark)?.iter().enumerate() {
            write(&film.folder.join(format!("q-{name}{n}.png")), (1080, 690), all)?;
        }
    }
    Ok(())
}

/// What Windows would put in a long menu, made up.
fn made_up() -> Vec<::menu::model::Entry> {
    use ::menu::model::{Entry, Kind};
    let e = |id, label: &str, verb: &str| Entry { id, label: label.into(), verb: verb.into(), enabled: true, ..Default::default() };
    let line = || Entry { kind: Kind::Separator, ..Default::default() };
    vec![e(1, "Open", "open"), e(2, "Open file location", ""), e(3, "Run as administrator", "runas"), line(), Entry { kind: Kind::Submenu, submenu: 7, ..e(0, "Send to", "sendto") }, e(4, "Copy as path", "copyaspath"), line(), e(5, "Uninstall", ""), e(6, "Properties", "properties")]
}

/// Every menu, and what grows out of its rows.
fn menus(film: &mut Film) -> Result<()> {
    use crate::scene::Asked;
    let click = |film: &mut Film, at: ui::Point| -> Result<()> {
        film.point(at);
        film.run(0.1)?;
        film.press(true);
        film.run(0.03)?;
        film.press(false);
        film.run(0.012)
    };
    film.scene.desk.pretend();
    film.scene.desk.state.paste = true;
    film.scene.ui.pointer = ui::touch::Pointer { at: Some(point(560.0, 300.0)), menu: true, ..Default::default() };
    film.run(1.2)?;
    film.save("1-desk")?;
    let r = film.scene.cover().unwrap();
    film.point(point(r.x + 120.0, r.y + 9.0 + 60.0 + 11.0 + 55.0));
    film.run(0.2)?;
    for i in 0..5 {
        film.run(0.05)?;
        film.save(&format!("1-sort-{i}"))?;
    }
    film.run(1.0)?;
    film.save("1-sort")?;
    // Off it, onto the menu below: back into its row.
    film.point(point(r.x + 120.0, r.y + 30.0));
    film.run(0.16)?;
    for i in 0..4 {
        film.run(0.045)?;
        film.save(&format!("1-back-{i}"))?;
    }
    film.run(1.0)?;
    film.save("1-back")?;
    // Everything, from the last row; then a level below that.
    film.scene.asked.clear();
    click(film, point(r.x + 120.0, r.bottom() - 26.0))?;
    println!("asked {}", film.scene.asked.drain(..).filter(|a| matches!(a, Asked::Desk(crate::deskmenu::Pick::More, _))).count());
    let gn = film.scene.expand(None);
    film.run(0.05)?;
    film.scene.actions(gn, made_up());
    for i in 0..4 {
        film.save(&format!("2-more-{i}"))?;
        film.run(0.07)?;
    }
    film.run(1.0)?;
    let l = film.scene.extra.rects()[0];
    film.point(point(l.x + 100.0, l.y + 10.0 + 48.0 + 3.0 * 37.0 + 11.0 + 18.0));
    film.run(0.3)?;
    let sub = film.scene.asked.drain(..).find_map(|a| if let Asked::Sub(_, _, _, s) = a { Some(s) } else { None });
    println!("a level below: {sub:?}");
    film.save("2-lit")?;
    let below = made_up().into_iter().take(4).collect();
    film.scene.extra.sub(&film.scene.ui, gn, sub.unwrap_or(0), below);
    film.run(1.0)?;
    film.save("2-two")?;
    film.scene.toggle(None);
    film.run(1.5)?;
    // An app of the launcher: the launcher stays.
    film.scene.ui.pointer = Default::default();
    film.scene.toggle(Some(Open::Launcher));
    film.run(1.5)?;
    let r = film.scene.cover().unwrap();
    film.scene.ui.pointer = ui::touch::Pointer { at: Some(point(r.x + 190.0, r.y + 170.0)), menu: true, ..Default::default() };
    film.run(1.0)?;
    film.save("3-app")?;
    let m = film.scene.asks().unwrap();
    click(film, point(m.x + 90.0, m.bottom() - 26.0))?;
    println!("launcher still open: {:?}", film.scene.opened());
    let gn = film.scene.expand(None);
    film.scene.actions(gn, made_up());
    for i in 0..3 {
        film.run(0.06)?;
        film.save(&format!("3-more-{i}"))?;
    }
    film.run(1.0)?;
    film.save("3-more")?;
    // A click on the launcher: only the menu goes.
    click(film, point(r.x + 60.0, r.bottom() - 60.0))?;
    film.run(1.0)?;
    println!("after a click beside: {:?}, menu {}", film.scene.opened(), film.scene.extra.is_open());
    film.save("3-after")?;
    film.scene.toggle(None);
    film.run(1.5)?;
    for (name, what) in [("4-tools", Open::Tools), ("4-dock", Open::Menu(3))] {
        film.scene.toggle(Some(what));
        film.run(1.3)?;
        film.save(name)?;
    }
    film.scene.toggle(None);
    film.run(1.0)?;
    let dark = film.scene.ui.dark();
    let dev = film.scene.ui.board.device().clone();
    let size = (1080, 690);
    let mut files = crate::files::film(&dev, size, dark)?;
    let run = |files: &mut crate::files::Page, n: usize| -> Result<()> {
        for _ in 0..n {
            files.ready();
            files.frame(FRAME)?;
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        Ok(())
    };
    run(&mut files, 90)?;
    for (name, at) in [("5-file", point(420.0, 190.0)), ("5-page", point(700.0, 640.0))] {
        files.ui.pointer = ui::touch::Pointer { at: Some(at), menu: true, ..Default::default() };
        run(&mut files, 80)?;
        write(&film.folder.join(format!("{name}.png")), size, &files.ui.board.read()?)?;
    }
    Ok(())
}

/// The hints of the clock and the loudspeaker, and the calendar: a day picked, several, months, years.
fn calendar(film: &mut Film) -> Result<()> {
    let dock = film.scene.dock();
    for (name, at) in [("c1-clock", point(dock.now.right() - 50.0, dock.now.center().y)), ("c2-sound", dock.sound().center()), ("c3-net", dock.net().center())] {
        film.point(at);
        film.run(1.2)?;
        film.save(name)?;
    }
    film.scene.toggle(Some(Open::Now));
    film.run(1.2)?;
    let r = film.scene.ends(&dock, Open::Now).1;
    let page = ui::Rect::new(r.x + 22.0, r.bottom() - 312.0, r.w - 44.0, 296.0);
    let step = (page.w - 28.0) / 7.0;
    let cell = |c: usize, l: usize| point(page.x + 14.0 + step * (c as f32 + 0.5), page.y + 50.0 + 34.0 * (l as f32 + 1.5));
    let press = |film: &mut Film, from: ui::Point, to: ui::Point, name: &str| -> Result<()> {
        let p = &mut film.scene.ui.pointer;
        (p.at, p.down, p.pressed) = (Some(from), true, true);
        film.run(0.05)?;
        film.scene.ui.pointer.at = Some(to);
        film.run(0.05)?;
        let p = &mut film.scene.ui.pointer;
        (p.down, p.released) = (false, true);
        film.run(0.8)?;
        film.save(name)
    };
    press(film, cell(4, 3), cell(4, 3), "c4-day")?;
    press(film, cell(1, 1), cell(3, 2), "c5-days")?;
    press(film, point(page.x + 40.0, page.y + 27.0), point(page.x + 40.0, page.y + 27.0), "c6-months")?;
    press(film, point(page.x + 40.0, page.y + 27.0), point(page.x + 40.0, page.y + 27.0), "c7-years")?;
    film.scene.wheel(-1.0);
    film.run(0.8)?;
    film.save("c8-wheel")?;
    film.scene.toggle(None);
    film.run(0.6)
}

/// Six moments after something happened, of one part of the screen, three across.
fn moments(film: &mut Film, r: ui::Rect, name: &str) -> Result<()> {
    let (w, high) = (r.w as usize, r.h as usize);
    let mut sheet = vec![255u8; w * 3 * high * 2 * 4];
    let mut ran = 0.0;
    for (n, at) in [1, 3, 6, 10, 18, 48].into_iter().enumerate() {
        let at = at as f32 / 120.0;
        film.run(at - ran)?;
        ran = at;
        let shot = film.scene.ui.board.read()?;
        for y in 0..high {
            let from = ((r.y as usize + y) * SIZE.0 as usize + r.x as usize) * 4;
            let to = (((n / 3) * high + y) * w * 3 + (n % 3) * w) * 4;
            sheet[to..to + w * 4].copy_from_slice(&shot[from..from + w * 4]);
        }
    }
    write(&film.folder.join(format!("{name}.png")), (w as u32 * 3, high as u32 * 2), &sheet)
}

/// The lists behind the panel's round buttons, with made-up speakers and apps.
/// The hill of the last app of the dock, when a panel takes the pointer from it: at rest, and on its way there.
fn hill(film: &mut Film) -> Result<()> {
    film.run(1.0)?;
    let dock = film.scene.dock();
    let last = dock.cell(film.scene.docked.len() - 1);
    let end = ui::Rect::new(last.x - 60.0, last.y - 40.0, last.w + 110.0, (last.h + 50.0).min(SIZE.1 as f32 - last.y + 40.0));
    for (name, from, waits) in [("rests", last, 0.8), ("glides", dock.cell(0), 0.08), ("comes", last, 0.05)] {
        film.scene.ui.pointer.at = Some(from.center());
        film.run(0.5)?;
        if name == "comes" {
            film.scene.ui.pointer.at = None;
            film.run(1.0)?;
        }
        film.scene.ui.pointer.at = Some(point(last.right() - 1.0, last.center().y));
        film.run(waits)?;
        film.save(&format!("{name}-before"))?;
        film.scene.toggle(Some(Open::Launcher));
        moments(film, end, &format!("m-{name}"))?;
        film.scene.toggle(None);
        film.scene.ui.pointer.at = None;
        film.run(1.5)?;
    }
    Ok(())
}

fn handy(film: &mut Film) -> Result<()> {
    use crate::now::Which;
    use crate::sound::{App, Output, Sounds};
    film.run(1.0)?;
    let output = |id: &str, name: &str, phones, used| Output { id: id.into(), name: name.into(), phones, used };
    let app = |name: &str, level, muted| App { exe: name.into(), name: name.into(), level, muted };
    film.scene.state.sound = Some((0.6, false));
    film.scene.now.room = SIZE.1 as f32;
    film.scene.toggle(Some(Open::Now));
    film.scene.now.more.sounds = Sounds {
        outputs: vec![output("a", "Speakers (Realtek High Definition Audio)", false, true), output("b", "Headset Earphone", true, false)],
        apps: vec![app("Spotify", 0.8, false), app("Google Chrome", 0.45, false), app("A game with quite a long name", 1.0, true)],
    };
    film.run(1.2)?;
    film.save("h1-panel")?;
    let r = film.scene.ends(&film.scene.dock(), Open::Now).1;
    let panel = ui::Rect::new(r.x - 10.0, r.y, r.w + 20.0, r.h + 20.0);
    film.scene.now.more.toggle(Which::Sound);
    film.scene.now_fits();
    moments(film, panel, "m-sound-opens")?;
    film.run(1.2)?;
    film.save("h3-sound")?;
    film.scene.now.more.sounds.apps.clear();
    film.run(1.2)?;
    film.save("h4-sound-quiet")?;
    film.scene.now.more.back();
    moments(film, panel, "m-sound-shuts")?;
    // Two screens, the right one the one of this panel.
    let screen = |x: i32, level| crate::bright::Screen { at: [x, 0, x + 1920, 1080], level, how: crate::bright::How::Ddc };
    film.scene.now.more.screens = vec![screen(-1920, 0.35), screen(0, 0.8)];
    film.run(1.2)?;
    film.save("h7-screens-panel")?;
    // Another button's list while one is open, and then none.
    film.scene.now.more.toggle(Which::Sound);
    film.run(1.0)?;
    film.scene.now.more.toggle(Which::Light);
    moments(film, panel, "m-list-to-list")?;
    film.scene.now.more.back();
    film.run(1.0)?;
    film.save("h6-closed")?;
    film.scene.now.more.toggle(Which::Light);
    film.scene.now_fits();
    film.run(1.2)?;
    film.save("h8-screens")?;
    // The networks, one of them asking for its password.
    use crate::wifi::{Auth, Net, Read};
    let net = |name: &str, quality, auth, known: bool, used| Net { ssid: name.into(), name: name.into(), quality, auth, profile: known.then(|| name.into()), used, ..Default::default() };
    film.scene.state.radios = [Some(true), Some(false)];
    film.scene.now.more.toggle(Which::Light);
    film.run(1.0)?;
    film.save("h9-wifi-arrow")?;
    film.scene.now.more.toggle(Which::Wifi);
    let nets = vec![net("Home", 90, Auth::Wpa2, true, true), net("Cafe", 60, Auth::Open, false, false), net("Neighbours with a long name", 40, Auth::Wpa3, false, false), net("Office", 20, Auth::Other, false, false)];
    film.scene.now.more.nets = Read { nets, ..Default::default() };
    film.scene.now_fits();
    moments(film, panel, "m-wifi-opens")?;
    film.run(1.2)?;
    film.save("h10-wifi")?;
    // A click on the one with the password.
    let r = film.scene.ends(&film.scene.dock(), Open::Now).1;
    let at = film.scene.now.row_of(2, r);
    film.scene.ui.pointer = ui::touch::Pointer { at: Some(at), down: true, pressed: true, ..Default::default() };
    film.run(0.05)?;
    film.scene.ui.pointer = ui::touch::Pointer { at: Some(at), released: true, ..Default::default() };
    film.run(0.02)?;
    film.scene.now_fits();
    moments(film, panel, "m-wifi-password")?;
    "secret99".chars().for_each(|c| film.scene.typed(c));
    film.scene.now_fits();
    film.run(1.2)?;
    film.save("h11-password")?;
    film.scene.toggle(None);
    film.run(0.6)?;
    // The bin at the end of the dock, its menu and its question.
    let mut apps: Vec<_> = crate::art::docked().into_iter().filter(|a| a.path != crate::art::BIN).collect();
    let icon = crate::icons_kept::icon(crate::art::BIN, "").ok_or_else(windows_core::Error::empty)?;
    apps.push(crate::art::App { path: crate::art::BIN.into(), kept: true, ..crate::art::app("Recycle Bin".into(), crate::open::Start::Path(crate::art::BIN.into()), icon) });
    let apps = apps.into_iter().map(|a| film.scene.entry(a)).collect::<Result<Vec<_>>>()?;
    film.scene.config.dock_bin = true;
    film.scene.restock(apps);
    film.run(1.0)?;
    let dock = film.scene.dock();
    let cell = dock.cell(film.scene.apps_docked() - 1);
    film.point(cell.center());
    film.run(1.2)?;
    film.save("h12-bin")?;
    film.scene.ui.pointer.menu = true;
    film.run(0.05)?;
    film.scene.ui.pointer.menu = false;
    film.run(1.2)?;
    film.save("h13-bin-menu")?;
    // The launcher: a program to end, asked about once, and a command.
    film.scene.toggle(None);
    film.run(1.0)?;
    film.scene.toggle(Some(Open::Launcher));
    let proc = |pid, name: &str, mb: u64| crate::ending::Proc { pid, path: format!(r"C:\Apps\{name}.exe"), name: name.into(), bytes: mb << 20 };
    film.scene.find.pretend_procs(vec![proc(1, "Helium", 610), proc(2, "Helium", 280), proc(3, "Helium Updater", 12)]);
    "end helium".chars().for_each(|c| film.scene.typed(c));
    film.run(1.2)?;
    film.save("h14-end")?;
    film.scene.enter();
    film.run(0.6)?;
    film.save("h15-end-asks")?;
    film.scene.toggle(None);
    film.run(1.0)?;
    film.scene.toggle(Some(Open::Launcher));
    "> ipconfig /all".chars().for_each(|c| film.scene.typed(c));
    film.run(1.2)?;
    film.save("h16-terminal")?;
    // A drive that can be taken out, and its menu.
    crate::files::eject::PRETEND.store(true, std::sync::atomic::Ordering::Relaxed);
    let size = (1080, 690);
    let mut files = crate::files::film(film.scene.ui.board.device(), size, film.scene.ui.dark())?;
    for (name, at) in [("h17-files", None), ("h18-drive-menu", Some(point(105.0, 388.0))), ("h19-tile-menu", Some(point(317.0, 310.0)))] {
        files.ui.pointer = ui::touch::Pointer { at, menu: at.is_some(), ..Default::default() };
        for _ in 0..90 {
            files.ready();
            files.frame(FRAME)?;
            std::thread::sleep(std::time::Duration::from_millis(3));
        }
        write(&film.folder.join(format!("{name}.png")), size, &files.ui.board.read()?)?;
    }
    crate::files::eject::PRETEND.store(false, std::sync::atomic::Ordering::Relaxed);
    Ok(())
}

/// The Run box of Windows + R with made-up history and hints (never reads the user's).
fn run_box(film: &mut Film) -> Result<()> {
    use crate::runline::{History, Hint, Kind};
    let icon = |path: &str| shelldata::icons::icon_for_path(path, 48).map(|i| (path.to_string(), i));
    film.run(0.6)?;
    // Out of the menu of the button it comes from the menu itself.
    film.scene.toggle(Some(Open::Tools));
    film.run(1.0)?;
    film.save("r0-tools")?;
    film.scene.toggle(Some(Open::Run));
    for i in 0..6 {
        film.run(0.033)?;
        film.save(&format!("r0-turn-{i}"))?;
    }
    film.run(1.0)?;
    film.save("r0-turned")?;
    for what in [Open::Now, Open::Launcher, Open::Tools] {
        film.scene.toggle(Some(what));
        as_picture(film)?;
    }
    film.scene.toggle(Some(Open::Run));
    film.run(1.0)?;
    film.scene.toggle(None);
    film.run(1.5)?;
    film.scene.toggle(Some(Open::Run));
    film.scene.runbox.fill(History { lines: vec!["notepad".into(), "cmd /k echo hello".into(), r"C:\Windows".into()] });
    film.run(0.08)?;
    film.save("r1-opening")?;
    film.run(1.0)?;
    film.rests()?;
    film.save("r2-field")?;

    // Typing replaces the selected last line; five suggestions with real icons appear below.
    film.scene.typed('w');
    film.scene.typed('i');
    let hints = vec![
        Hint { line: "winver".into(), kind: Kind::Before, file: Some(r"C:\Windows\System32\winver.exe".into()) },
        Hint { line: "winget".into(), kind: Kind::Program, file: Some(r"C:\Windows\System32\cmd.exe".into()) },
        Hint { line: r"C:\Windows\".into(), kind: Kind::Folder, file: Some(r"C:\Windows".into()) },
        Hint { line: r"C:\Windows\win.ini".into(), kind: Kind::File, file: Some(r"C:\Windows\win.ini".into()) },
        Hint { line: "ms-settings:windowsupdate".into(), kind: Kind::Link, file: None },
    ];
    let icons: Vec<_> = hints.iter().filter_map(|h| h.file.as_deref()).filter_map(icon).collect();
    film.scene.runbox.offered(&film.scene.ui, "wi", hints, icons);
    film.scene.run_fits();
    film.run(1.0)?;
    film.save("r3-suggestions")?;

    // Hovering the shield button shows the administrator hint on the right of the header.
    let to = film.scene.ends(&film.scene.dock(), Open::Run).1;
    let shield = point(to.right() - 14.0 - 24.0 - 36.0, to.y + 14.0 + 26.0 + 23.0);
    film.point(shield);
    film.run(0.3)?;
    film.save("r4-admin")?;

    // A wrong line stays open, shakes softly and explains what was not found.
    film.point(point(600.0, 300.0));
    film.scene.runbox.picked(Some("nope.exe".into()));
    film.scene.run_got(crate::runbox::Got::Started("nope.exe".into(), Err("Could not find \u{201c}nope.exe\u{201d}".into())));
    film.run(0.05)?;
    film.save("r5-wrong-shake")?;
    film.run(1.0)?;
    film.save("r6-wrong")?;

    // Morphing back into the Start button.
    film.scene.toggle(None);
    film.run(0.10)?;
    film.save("r7-closing")?;
    film.rests()
}

/// The questions of other programs, in glass, with made-up words.
fn box_shots(film: &mut Film) -> Result<()> {
    use crate::boxes::{Asks, Boxed, Choice, own_icon};
    use crate::float::{self, ROOM, View};
    let dark = film.scene.ui.dark();
    let dev = film.scene.ui.board.device().clone();
    let c = |name: &str, note: &str, id| Choice { name: name.into(), note: note.into(), id };
    let icon = |n| own_icon(n, 76).map(|p| (76, p));
    let save = Asks { title: "Paint".into(), text: "Do you want to save the changes to Untitled?".into(), buttons: vec![c("&Save", "", 6), c("Do&n\u{2019}t save", "", 7), c("Cancel", "", 2)], first: 6, picture: icon(0), ..Default::default() };
    let wrong = Asks { title: "Error".into(), text: "The file could not be opened.\n\nIt may be in use by another program, or it was moved to another folder in the meantime.".into(), buttons: vec![c("OK", "", 2)], first: 2, picture: icon(2), ..Default::default() };
    let task = Asks {
        task: true,
        title: "Setup".into(),
        head: "The program did not start correctly".into(),
        text: "Some files are missing or damaged.".into(),
        links: vec![c("Repair the installation", "Keeps your settings.", 100), c("Install again", "Deletes the settings and starts from nothing.", 101)],
        radios: vec![c("Download from the internet", "", 200), c("Use the installation disc", "", 201)],
        radio: Some(200),
        check: Some(("Send a report about the problem".into(), true)),
        foot: "You must be an administrator to repair it.".into(),
        buttons: vec![c("Close", "", 8)],
        first: 8,
        picture: icon(4),
        ..Default::default()
    };
    let long = Asks { title: "Backup".into(), text: "Keep both?".into(), buttons: vec![c("Replace all of the files in the folder", "", 1), c("Keep both and rename the new ones", "", 3), c("Cancel", "", 2)], first: 1, ..Default::default() };
    for (name, asks) in [("1-save", save), ("2-error", wrong), ("3-task", task), ("4-long", long)] {
        let hwnd = float::make(&dev, false, |_| View::Box(Boxed::new(asks)))?;
        let size = float::with(hwnd, |f| {
            f.ui().set_night(dark);
            let View::Box(b) = &f.view else { return (0.0, 0.0) };
            b.size(f.ui_ref())
        })
        .unwrap_or_default();
        let (w, h) = (size.0 + 2.0 * ROOM, size.1 + 2.0 * ROOM);
        let under = film.scene.ui.board.canvas(w, h, || {
            if let Some(sharp) = film.scene.sharp() {
                film.scene.ui.paint.part(ui::Rect::new(0.0, 0.0, w, h), sharp, ui::Rect::new((SIZE.0 as f32 - w) / 2.0, (SIZE.1 as f32 - h) / 2.0, w, h));
            }
        })?;
        float::with(hwnd, |f| -> Result<()> {
            f.film(size, under)?;
            for _ in 0..80 {
                f.frame(FRAME)?;
            }
            let px = f.pixels();
            write(&film.folder.join(format!("{name}.png")), px, &f.ui().board.read()?)
        })
        .unwrap_or(Ok(()))?;
        float::forget(hwnd);
    }
    Ok(())
}

/// The Emoji & symbols panel with made-up recents (never reads `emoji.txt`).
fn emoji_shots(film: &mut Film) -> Result<()> {
    use crate::emoji::{self, Emoji};
    use crate::float::{self, ROOM, View};
    let dark = film.scene.ui.dark();
    let dev = film.scene.ui.board.device().clone();
    let (w, h) = (emoji::W + 2.0 * ROOM, emoji::H + 2.0 * ROOM);
    let under = film.scene.ui.board.canvas(w, h, || {
        if let Some(sharp) = film.scene.sharp() {
            film.scene.ui.paint.part(ui::Rect::new(0.0, 0.0, w, h), sharp, ui::Rect::new((SIZE.0 as f32 - w) / 2.0, (SIZE.1 as f32 - h) / 2.0, w, h));
        }
    })?;
    let hwnd = float::make(&dev, false, |_| View::Emoji(Emoji::new()))?;
    let shoot = |name: &str, f: &mut dyn FnMut(&mut Emoji)| -> Result<()> {
        float::with(hwnd, |fl| -> Result<()> {
            fl.ui().set_night(dark);
            fl.film((emoji::W, emoji::H), under.clone())?;
            if let View::Emoji(v) = &mut fl.view {
                f(v);
            }
            for _ in 0..80 {
                fl.frame(FRAME)?;
            }
            let px = fl.pixels();
            write(&film.folder.join(format!("{name}.png")), px, &fl.ui().board.read()?)
        })
        .unwrap_or(Ok(()))
    };
    shoot("e1-emoji", &mut |v| {
        v.pretend(vec!["😀".into(), "❤️".into(), "🔥".into(), "👍".into(), "🎉".into(), "✨".into()]);
        v.set_tab(1);
    })?;
    shoot("e2-recent", &mut |v| v.set_tab(0))?;
    shoot("e3-search-heart", &mut |v| {
        for c in "heart".chars() {
            v.typed(c);
        }
    })?;
    shoot("e4-symbols", &mut |v| {
        v.pretend(Vec::new());
        v.clear_query();
        v.set_tab(2);
    })?;
    shoot("e5-kaomoji", &mut |v| {
        v.pretend(Vec::new());
        v.clear_query();
        v.set_tab(3);
    })?;
    shoot("e6-tone", &mut |v| {
        v.pretend(vec!["😀".into(), "❤️".into(), "🔥".into(), "👍".into(), "🎉".into(), "✨".into()]);
        v.clear_query();
        v.set_tab(0);
        // Open skin tone picker for 👍 (row 0, col 3 inside float content area starting at ROOM).
        v.show_tone_of("👍", ui::Rect::new(ROOM + 18.0 + 3.0 * 47.0, ROOM + 172.0, 47.0, 47.0));
    })?;
    float::forget_all();
    Ok(())
}

/// With the page behind it scrolled, what is open is laid down as a picture, and drawn again once something in it
/// changes: nobody can tell either.
fn as_picture(film: &mut Film) -> Result<()> {
    film.point(point(5.0, 5.0));
    film.run(1.5)?;
    film.rests()?;
    let drawn = film.scene.ui.board.read()?;
    let off = |film: &Film| -> Result<_> {
        let now = film.scene.ui.board.read()?;
        Ok((drawn.iter().zip(&now).map(|(a, b)| a.abs_diff(*b)).max().unwrap_or(0), drawn.iter().zip(&now).filter(|(a, b)| a != b).count()))
    };
    for _ in 0..8 {
        film.scene.only_behind = true;
        film.scene.frame(FRAME)?;
    }
    let (kept, laid) = (film.scene.keeps(), off(film)?);
    film.scene.only_behind = false;
    film.scene.frame(FRAME)?;
    println!("as a picture: {kept}, off by {laid:?}; drawn again: off by {:?}", off(film)?);
    Ok(())
}

/// What plays, in the panel: under the pointer, in the hand, paused, from another player, and where the screen is low.
/// A cover of made-up bands of colour.
pub(super) fn cover(from: [f32; 3], to: [f32; 3]) -> shelldata::Image {
    const N: usize = 144;
    let px = |i: usize| {
        let (x, y) = ((i % N) as f32 / N as f32, (i / N) as f32 / N as f32);
        let t = (0.5 + 0.5 * ((x * 1.4 + y * 2.2) * 2.6).sin()) * (1.0 - 0.25 * (((x - 0.66).hypot(y - 0.34) < 0.17) as u8 as f32));
        let of = |c: usize| (255.0 * if (x - 0.66).hypot(y - 0.34) < 0.17 { 0.55 + 0.45 * to[c] } else { from[c] + (to[c] - from[c]) * t }) as u8;
        [of(2), of(1), of(0), 255]
    };
    shelldata::Image { width: N as u32, height: N as u32, bgra: (0..N * N).flat_map(px).collect() }
}

/// The light of the pointer on the glass of a panel, one track after the other, and how loud it is.
fn lights(film: &mut Film) -> Result<()> {
    use crate::media::Plays;
    let song = |title: &str, artist: &str| Some(Plays { title: title.into(), artist: artist.into(), on: true, pos: Some(82.0), end: Some(243.0), can_seek: true, at: None, count: 1, index: 0 });
    film.scene.state.radios = [Some(true), Some(true)];
    film.scene.state.sound = Some((0.62, false));
    film.scene.now.room = film.scene.ui.board.bounds().h;
    film.scene.now.covered(&film.scene.ui, Some(&cover([0.93, 0.35, 0.2], [0.35, 0.12, 0.5])));
    film.scene.now.plays = song("Paper Boats", "The Lanterns");
    film.scene.toggle(Some(Open::Now));
    film.scene.now_fits();
    film.run(1.2)?;
    film.save("0-warm")?;
    let r = film.scene.cover().unwrap_or_default();
    for (i, (x, y)) in [(0.28, 0.27), (0.62, 0.24), (0.5, 0.5), (0.9, 0.72)].into_iter().enumerate() {
        film.point(point(r.x + r.w * x, r.y + r.h * y));
        film.run(0.5)?;
        film.save(&format!("1-light-{i}"))?;
    }
    film.scene.ui.pointer = ui::touch::Pointer::default();
    for (n, (colours, title, artist)) in [(([0.1, 0.5, 0.9], [0.1, 0.9, 0.75]), "Low Tide", "Harbor Radio"), (([0.98, 0.95, 0.9], [0.95, 0.85, 0.5]), "White Linen", "June & the Ferries"), (([0.03, 0.03, 0.04], [0.12, 0.12, 0.14]), "No Moon", "Night Shift")].into_iter().enumerate() {
        film.scene.now.covered(&film.scene.ui, Some(&cover(colours.0, colours.1)));
        film.scene.now.plays = song(title, artist);
        for i in 0..3 {
            film.run(0.1)?;
            film.save(&format!("2-next-{n}-{i}"))?;
        }
        film.run(1.0)?;
        film.save(&format!("2-next-{n}-there"))?;
    }
    film.scene.toggle(None);
    film.run(1.0)?;
    for (i, loud) in [0.08, 0.5, 0.93, 1.0].into_iter().enumerate() {
        film.scene.state.sound = Some((loud, false));
        film.scene.loud = true;
        film.run(0.8)?;
        film.save(&format!("3-loud-{i}"))?;
    }
    film.scene.state.sound = Some((0.5, true));
    film.run(0.8)?;
    film.save("3-loud-off")
}

fn plays(film: &mut Film) -> Result<()> {
    use crate::media::Plays;
    let song = |on, index: usize| Plays { title: ["Paper Boats", "A Long Walk Along the Coast at Night"][index].into(), artist: ["The Lanterns", "Harbor Radio"][index].into(), on, pos: Some(82.0), end: Some(243.0), can_seek: true, at: None, count: 2, index };
    let px: Vec<u8> = (0..144 * 144).flat_map(|i| [(90 + i / 144) as u8, (40 + i % 144) as u8, 220 - (i / 288) as u8, 255]).collect();
    let (sound, room) = (film.scene.state.sound, film.scene.now.room);
    film.scene.state.sound = Some((0.2, false));
    film.scene.now.covered(&film.scene.ui, Some(&shelldata::Image { width: 144, height: 144, bgra: px }));
    (film.scene.now.plays, film.scene.now.notes) = (Some(song(true, 0)), Vec::new());
    film.scene.toggle(Some(Open::Now));
    film.scene.now_fits();
    film.run(1.2)?;
    film.save("p0")?;
    let r = film.scene.panels.first().map(|p| p.place()).unwrap_or_default();
    // The card stands right below the choice of light and dark.
    let card = ui::Rect::new(r.x + 22.0, r.y + 384.0, r.w - 44.0, 160.0);
    film.point(point(card.center().x, card.bottom() - 34.0));
    film.run(0.4)?;
    film.save("p1-over-play")?;
    film.press(true);
    film.run(0.02)?;
    film.scene.ui.pointer.pressed = false;
    film.run(0.14)?;
    film.save("p2-held")?;
    film.press(false);
    film.scene.now.plays = Some(song(false, 0));
    film.run(0.02)?;
    film.scene.ui.pointer.released = false;
    for i in 0..4 {
        film.run(0.06)?;
        film.save(&format!("p3-pauses-{i}"))?;
    }
    film.point(point(card.x + 120.0, card.y + 91.0));
    film.run(0.3)?;
    film.save("p4-over-line")?;
    film.press(true);
    film.run(0.02)?;
    film.scene.ui.pointer.pressed = false;
    film.point(point(card.x + 200.0, card.y + 91.0));
    film.run(0.3)?;
    film.save("p5-line-held")?;
    film.press(false);
    film.run(0.02)?;
    film.scene.ui.pointer.released = false;
    film.scene.ui.pointer.at = None;
    film.scene.now.plays = Some(song(true, 1));
    for i in 0..4 {
        film.run(0.06)?;
        film.save(&format!("p6-next-{i}"))?;
    }
    // The loudness, drawn past its end.
    film.point(point(r.x + 60.0, r.y + 215.0));
    film.press(true);
    film.run(0.02)?;
    film.scene.ui.pointer.pressed = false;
    film.point(point(r.x - 60.0, r.y + 215.0));
    film.run(0.4)?;
    film.save("p7-loud-past")?;
    film.press(false);
    film.run(0.02)?;
    film.scene.ui.pointer.released = false;
    // Days, picked in the calendar.
    let day = |x: f32, y: f32| point(r.x + 36.0 + 48.0 * x, r.bottom() - 190.0 + 40.0 * y);
    film.point(day(2.0, 1.0));
    film.press(true);
    film.run(0.02)?;
    film.scene.ui.pointer.pressed = false;
    film.run(0.3)?;
    film.save("p8-day")?;
    film.point(day(4.0, 2.0));
    film.run(0.4)?;
    film.save("p9-days")?;
    film.press(false);
    film.run(0.02)?;
    film.scene.ui.pointer = Default::default();
    film.scene.now.room = 720.0;
    film.scene.now_fits();
    film.run(1.0)?;
    film.save("pa-low")?;
    (film.scene.now.room, film.scene.state.sound) = (room, sound);
    Ok(())
}

/// Now panel extras: Now Playing seek+multi-session, Do not disturb moon, and stacked notifications.
fn now_extra_shots(film: &mut Film) -> Result<()> {
    use crate::media::Plays;
    use crate::notes::{self, Note};
    let t = notes::now();
    film.scene.state.sound = Some((0.65, false));
    film.scene.state.dnd = true;
    film.scene.state.battery = Some((82, true));
    film.scene.state.lang = Some(['E', 'N']);
    film.scene.config.corner = [true; crate::config::CORNER.len()];
    film.scene.now.room = SIZE.1 as f32;
    film.scene.now.plays = Some(Plays {
        title: "Midnight City".into(),
        artist: "M83".into(),
        on: false,
        pos: Some(82.0),
        end: Some(243.0),
        can_seek: true,
        at: None,
        count: 2,
        index: 0,
    });
    film.scene.now.notes = vec![
        Note { id: 101, app: "Mail".into(), from: "mail".into(), title: "Design review".into(), body: "Looks good, ship it.".into(), at: t - 600_000_000 * 2 },
        Note { id: 102, app: "Chat".into(), from: "chat".into(), title: "Alex".into(), body: "Are we meeting at 5?".into(), at: t - 600_000_000 * 5 },
        Note { id: 103, app: "Mail".into(), from: "mail".into(), title: "Build finished".into(), body: "All checks green.".into(), at: t - 600_000_000 * 12 },
        Note { id: 104, app: "Mail".into(), from: "mail".into(), title: "Calendar".into(), body: "Standup in 10 min.".into(), at: t - 600_000_000 * 25 },
    ];
    film.run(0.8)?;
    film.save("n0-dock-moon")?;
    film.scene.focus_dock_apps();
    film.run(0.1)?;
    film.save("n5-focus-app")?;
    film.scene.focus_dock_corner();
    film.run(0.1)?;
    film.save("n6-focus-corner")?;
    film.scene.dock_focus = None;
    film.scene.toggle(Some(Open::Now));
    film.scene.now_fits();
    film.run(1.0)?;
    film.save("n1-stacked")?;
    as_picture(film)?;
    crate::quiet::film(Some(3600));
    film.scene.now.more.toggle(crate::now::Which::Quiet);
    film.run(0.1)?;
    film.save("n1-quiet-opens")?;
    film.run(1.0)?;
    film.save("n1-quiet")?;
    film.scene.now.more.toggle(crate::now::Which::Quiet);
    film.run(0.6)?;
    film.save("n1-quiet-on")?;
    crate::quiet::film(None);
    for (name, open) in [("n2-unfolds", true), ("n2-folds", false), ("n3", true)] {
        film.scene.now.expanded = open.then(|| "mail".into());
        film.scene.now_fits();
        for i in 0..if name == "n3" { 0 } else { 8 } {
            film.run(0.036)?;
            film.save(&format!("{name}-{i}"))?;
        }
        film.run(1.0)?;
    }
    film.save("n3-expanded")?;
    film.scene.toggle(None);
    film.rests()?;
    // USB drive ready card rendered through toast::Page with made-up drive text.
    let (w, h) = (crate::toast::ROOM as u32, 220u32);
    let all = film.scene.ui.board.read()?;
    let px: Vec<u8> = (SIZE.1 - h - 90..SIZE.1 - 90).flat_map(|y| all[((y * SIZE.0 + SIZE.0 - w) * 4) as usize..((y * SIZE.0 + SIZE.0) * 4) as usize].to_vec()).collect();
    let dev = film.scene.ui.board.device().clone();
    let mut t_ui = ui::Ui::new(&dev, (w, h), 1.0, film.scene.ui.dark())?;
    t_ui.still = true;
    let mut t_page = crate::toast::test_usb_page(t_ui, &dev, &px, (w, h));
    for _ in 0..40 {
        let _ = t_page.frame(FRAME)?;
    }
    write(&film.folder.join("n4-usb-card.png"), (w, h), &t_page.ui.board.read()?)
}

/// Made-up shots for the three big parts: virtual desktops strip, switch pill, Bluetooth, folders.
fn big(film: &mut Film) -> Result<()> {
    use crate::bt::{Device as BtDev, Kind as BtKind, Read as BtRead};
    use crate::desks::{self, DeskInfo};
    use crate::float::{self, View};
    use crate::now::Which;
    use crate::switcher::{Switcher, Win};
    use render::glass::Canvas;
    let dark = film.scene.ui.dark();
    let dev = film.scene.ui.board.device().clone();
    // 1. Desktop switch pill above the dock.
    film.scene.desk_pill = Some("Work".into());
    film.run(1.0)?;
    film.save("v-pill")?;
    film.scene.desk_pill = None;
    film.run(0.6)?;

    // 2. Win+Tab with three desktops, plus moment films for drag, close X, and rename.
    let bg = film.scene.ui.board.read()?;
    let make_float = |desks: Vec<DeskInfo>, action: Option<&str>, name: &str| -> Result<()> {
        let h = float::make(&dev, true, |h| View::Switcher(Switcher::new(h)))?;
        let mut size = (960.0, 480.0);
        let wall_bmp = film.scene.sharp().cloned();
        let win = |hwnd: isize, title: &str, aspect: f32| Win { hwnd, title: title.into(), key: String::new(), aspect, shot: None };
        let wins = vec![win(1, "Notes - Meniscus", 1.6), win(2, "Files - Downloads", 1.5), win(3, "Terminal", 1.45), win(4, "Browser", 1.7)];
        let desks_for_pos = desks.clone();
        float::with(h, |f| {
            let room = (1400.0, 820.0);
            if let View::Switcher(s) = &mut f.view {
                size = s.film_desks(room, &f.config, desks, wins, wall_bmp.clone());
            }
        });
        let full = (size.0 + 2.0 * float::ROOM, size.1 + 2.0 * float::ROOM);
        let x0 = ((SIZE.0 as f32 - full.0) / 2.0).max(0.0) as u32;
        let y0 = ((SIZE.1 as f32 - full.1) / 2.0).max(0.0) as u32;
        let (cw, ch) = ((full.0 as u32).min(SIZE.0 - x0), (full.1 as u32).min(SIZE.1 - y0));
        let mut patch = Vec::with_capacity((cw * ch * 4) as usize);
        for y in y0..y0 + ch {
            let row = ((y * SIZE.0 + x0) * 4) as usize;
            patch.extend_from_slice(&bg[row..row + (cw * 4) as usize]);
        }
        let under = Canvas::of_pixels(&dev, cw, ch, &patch)?;
        let out_px = float::with(h, |f| -> Result<(u32, u32, Vec<u8>)> {
            f.ui().set_night(dark);
            f.film(size, under)?;
            for _ in 0..80 {
                f.frame(FRAME)?;
            }
            let r = f.ui().board.bounds().grown(-float::ROOM);
            let strip_room = ui::Rect::new(r.x + 22.0, r.y + 8.0, (r.w - 44.0).max(60.0), desks::STRIP_FULL);
            let lay = desks::layout_strip(strip_room, desks_for_pos.len());
            if let Some(act) = action {
                match act {
                    "close" if lay.cards.len() > 1 => {
                        let card = lay.cards[1];
                        f.ui().pointer.at = Some(desks::close_rect(card).center());
                        for _ in 0..30 {
                            f.frame(FRAME)?;
                        }
                    }
                    "rename" if !lay.cards.is_empty() => {
                        let nr = desks::name_rect(lay.cards[0]);
                        f.ui().pointer = ui::touch::Pointer { at: Some(nr.center()), down: true, pressed: true, ..Default::default() };
                        f.frame(FRAME)?;
                        f.ui().pointer = ui::touch::Pointer { at: Some(nr.center()), released: true, ..Default::default() };
                        f.frame(FRAME)?;
                        for ch in "Code".chars() {
                            if let View::Switcher(s) = &mut f.view {
                                s.typed(ch);
                            }
                        }
                        for _ in 0..20 {
                            f.frame(FRAME)?;
                        }
                    }
                    "drag" if lay.cards.len() > 1 => {
                        // Start dragging first window card onto Desktop 2.
                        let card_from = point(r.x + 140.0, r.y + desks::STRIP_FULL + 140.0);
                        f.ui().pointer = ui::touch::Pointer { at: Some(card_from), down: true, pressed: true, ..Default::default() };
                        f.frame(FRAME)?;
                        let to = lay.cards[1].center();
                        f.ui().pointer = ui::touch::Pointer { at: Some(to), down: true, ..Default::default() };
                        for _ in 0..25 {
                            f.frame(FRAME)?;
                        }
                    }
                    _ => {}
                }
            }
            let (pw, ph) = f.pixels();
            Ok((pw, ph, f.ui().board.read()?))
        });
        float::forget_all();
        if let Some(Ok((pw, ph, px))) = out_px {
            write(&film.folder.join(format!("{name}.png")), (pw, ph), &px)?;
        }
        Ok(())
    };
    let desks = vec![
        DeskInfo { id: "d1".into(), name: "Work".into(), current: true, windows: vec![[0.05, 0.08, 0.45, 0.80], [0.53, 0.14, 0.42, 0.68]] },
        DeskInfo { id: "d2".into(), name: "Chat".into(), current: false, windows: vec![[0.18, 0.10, 0.64, 0.78]] },
        DeskInfo { id: "d3".into(), name: "Music".into(), current: false, windows: vec![[0.10, 0.18, 0.36, 0.56]] },
    ];
    make_float(desks.clone(), None, "v-strip-multi")?;
    make_float(desks.clone(), Some("close"), "v-strip-close")?;
    make_float(desks.clone(), Some("rename"), "v-strip-rename")?;
    make_float(desks, Some("drag"), "v-strip-drag")?;
    let one = vec![DeskInfo { id: "d1".into(), name: "Desktop 1".into(), current: true, windows: vec![[0.08, 0.1, 0.8, 0.75]] }];
    make_float(one, None, "v-strip-one")?;

    // 3. Bluetooth devices list: let Now draw first so the morph originates from the Bluetooth button.
    film.scene.state.sound = Some((0.65, false));
    film.scene.state.radios = [Some(true), Some(true)];
    film.scene.now.room = SIZE.1 as f32;
    film.scene.toggle(Some(Open::Now));
    film.run(1.0)?;
    let r = film.scene.ends(&film.scene.dock(), Open::Now).1;
    let panel = ui::Rect::new(r.x - 10.0, r.y, r.w + 20.0, r.h + 20.0);
    film.scene.now.more.bt = BtRead {
        devices: vec![
            BtDev { addr: 1, name: "AirPods Pro".into(), kind: BtKind::Audio, connected: true, battery: Some(84) },
            BtDev { addr: 2, name: "Keychron K3".into(), kind: BtKind::Keyboard, connected: true, battery: Some(18) },
            BtDev { addr: 3, name: "Studio Headphones".into(), kind: BtKind::Audio, connected: false, battery: Some(62) },
            BtDev { addr: 4, name: "MX Master 3S".into(), kind: BtKind::Mouse, connected: false, battery: None },
        ],
        ..Default::default()
    };
    film.scene.now.more.toggle(Which::Bluetooth);
    film.scene.now_fits();
    moments(film, panel, "m-bt-opens")?;
    film.run(1.2)?;
    film.save("b-bluetooth")?;
    film.scene.toggle(None);
    film.run(0.6)?;

    // 4. Launcher with a pinned app folder tile, clear-glass morph films, and a long scrollable folder.
    let base_pins: Vec<String> = film.scene.config.pins.clone().unwrap_or_default();
    if base_pins.len() >= 5 {
        let mut pins = vec![crate::config::folder_key("f1")];
        pins.extend(base_pins.iter().skip(4).cloned());
        film.scene.config.pins = Some(pins);
        film.scene.config.pin_folders = vec![crate::config::PinFolder {
            id: "f1".into(),
            name: "Tools".into(),
            apps: base_pins[..4].to_vec(),
        }];
        film.scene.toggle(Some(Open::Launcher));
        film.run(1.0)?;
        let lr = film.scene.ends(&film.scene.dock(), Open::Launcher).1;
        let lbox = ui::Rect::new(lr.x - 10.0, lr.y - 10.0, lr.w + 20.0, lr.h + 20.0);
        film.save("l-folder-tile")?;
        film.scene.open_folder("f1");
        moments(film, lbox, "m-folder-opens")?;
        film.run(1.0)?;
        film.save("l-folder-open")?;
        assert!(film.scene.key(windows::Win32::UI::Input::KeyboardAndMouse::VK_ESCAPE));
        moments(film, lbox, "m-folder-closes")?;
        assert_eq!(film.scene.opened(), Some(Open::Launcher));
        film.run(0.6)?;
        film.scene.open_folder("f1");
        film.run(0.8)?;
        let mid = lr.center();
        let beside = point(lr.x + 40.0, mid.y);
        let app = point(mid.x - 58.0, mid.y - 36.0);
        film.scene.ui.pointer = ui::touch::Pointer { at: Some(app), menu: true, ..Default::default() };
        film.run(0.8)?;
        film.save("l-folder-menu")?;
        assert!(film.scene.asks().is_some());
        film.point(beside);
        film.press(true);
        film.run(0.04)?;
        film.press(false);
        film.run(0.8)?;
        assert!(film.scene.asks().is_none());
        film.point(app);
        film.press(true);
        film.run(0.1)?;
        film.point(beside);
        film.run(0.12)?;
        film.press(false);
        film.run(0.8)?;
        assert_eq!(film.scene.config.pin_folders[0].apps.len(), 3);
        film.save("l-folder-removed")?;
        film.point(point(mid.x, mid.y - 112.0));
        film.press(true);
        film.run(0.04)?;
        film.press(false);
        film.run(0.1)?;
        film.scene.typed('X');
        film.scene.enter();
        film.run(0.4)?;
        assert!(film.scene.config.pin_folders[0].name.contains('X'));
        film.point(beside);
        film.press(true);
        film.run(0.025)?;
        film.press(false);
        moments(film, lbox, "m-folder-beside")?;
        assert_eq!(film.scene.opened(), Some(Open::Launcher));
        film.scene.toggle(None);
        film.run(0.6)?;
    }
    if base_pins.len() >= 8 {
        film.scene.config.pins = Some(vec![crate::config::folder_key("f_long")]);
        film.scene.config.pin_folders = vec![crate::config::PinFolder {
            id: "f_long".into(),
            name: "Everything".into(),
            apps: base_pins.iter().take(12).cloned().collect(),
        }];
        film.scene.toggle(Some(Open::Launcher));
        film.run(1.0)?;
        film.scene.open_folder("f_long");
        film.run(1.0)?;
        film.save("l-folder-long")?;
        film.scene.close_folder();
        film.scene.toggle(None);
        film.run(0.6)?;
    }
    Ok(())
}

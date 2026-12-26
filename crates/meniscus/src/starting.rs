//! How long the dock takes to its first frame, step by step: `--shots .../start`. The same work as
//! `window::stand`, in windows nobody sees. Times are since the process was made.

use crate::art::{self, Art};
use crate::scene::Scene;
use crate::float::{self, View};
use crate::switcher::Switcher;
use crate::boot::age;
use crate::clips::Clips;
use render::{Device, Surface};
use std::io::Write;
use windows::Win32::Foundation::HWND;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;

use windows::Win32::UI::WindowsAndMessaging::*;
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx};
use windows_core::{Result, w};


pub fn run(folder: &std::path::Path, dark: bool) -> Result<()> {
    let mut log = std::fs::File::create(folder.join("times.txt")).expect("a file for the times");
    let mut step = |what: &str| {
        let _ = writeln!(log, "{:8.1} {what}", age());
        crate::heaps::report(what);
    };
    step("main");
    if let Some(which) = std::env::var_os("MENISCUS_PAGE") {
        // The second time, as the one that waits makes it: with the card's driver and the fonts there.
        page(&which.to_string_lossy(), dark, &mut step)?;
        return page(&which.to_string_lossy(), dark, &mut step);
    }
    if let Some(path) = std::env::var_os("MENISCUS_STANDBY") {
        return crate::files::standby::timed(&path.to_string_lossy(), &mut |line| step(&line));
    }
    if let Some(path) = std::env::var_os("MENISCUS_FOLDER") {
        return crate::files::timed(&path.to_string_lossy(), &mut step);
    }
    let reading = std::thread::spawn(|| {
        // SAFETY: COM of this thread.
        let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
        let wallpaper = shelldata::wallpaper::now();
        let read = age();
        let mut docked = crate::boot::dock();
        if docked.is_empty() {
            crate::icons_kept::ahead();
            docked = art::docked();
        }
        (Art { wallpaper, docked, all: Vec::new() }, read, age())
    });
    let dev = Device::new()?;
    step("device");
    float::make(&dev, true, |h| View::Switcher(Switcher::new(h)))?;
    float::make(&dev, false, |h| View::Clips(Clips::new(h)))?;
    step("floats");
    // SAFETY: a hidden window of this thread.
    let hwnd: HWND = unsafe { CreateWindowExW(WS_EX_NOREDIRECTIONBITMAP, w!("STATIC"), w!(""), WS_POPUP, 0, 0, 1920, 1080, None, None, Some(GetModuleHandleW(None)?.into()), None)? };
    let surface = Surface::on(&dev, hwnd, 1920, 1080, 2)?;
    let mut scene = Scene::new(&dev, (1920, 1080), 1.0, dark)?;
    scene.dock_only = true;
    step("scene");
    let (art, read, icons) = reading.join().expect("the thread that reads");
    step(&format!("art (wallpaper at {read:.0}, icons at {icons:.0})"));
    let stock = scene.stock(art)?;
    scene.furnish(stock);
    step("stock");
    scene.frame(1.0 / 120.0)?;
    scene.ui.board.show(&surface)?;
    step("first frame");
    dev.landed();
    step("on the card");
    crate::icons_kept::ahead();
    let real = art::docked();
    step("the apps as they are");
    if std::env::var_os("MENISCUS_KEPT").is_some() {
        crate::boot::keep(&real);
        step("kept for the next start");
    }
    // SAFETY: COM of this thread.
    let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
    let _watch = taskbar::status::Watch::new(hwnd, 0, 0);
    step("volume and network asked (after the first frame now)");
    let all = art::all();
    step("all apps");
    let all = scene.entries(all);
    scene.apps(std::rc::Rc::new(all));
    step("catalog on the card");
    scene.frame(1.0 / 120.0)?;
    scene.ui.board.show(&surface)?;
    dev.trim();
    step("trimmed");
    Ok(())
}

/// What `--shots .../start` with MENISCUS_PAGE tells: from the card's driver being there to the first frame of
/// Settings, Notepad, or (the path of a picture) the viewer.
fn page(which: &str, dark: bool, step: &mut dyn FnMut(&str)) -> Result<()> {
    let dev = Device::new()?;
    // SAFETY: a hidden window of this thread.
    let hwnd: HWND = unsafe { CreateWindowExW(WS_EX_NOREDIRECTIONBITMAP, w!("STATIC"), w!(""), WS_POPUP, 0, 0, 980, 720, None, None, Some(GetModuleHandleW(None)?.into()), None)? };
    let surface = Surface::on(&dev, hwnd, 980, 720, 2)?;
    step("device");
    match which {
        "settings" => {
            let mut s = crate::settings::Settings::new(&dev, (980, 720), 1.0, dark, false)?;
            step("page");
            s.frame(1.0 / 60.0)?;
            s.ui.board.show(&surface)?;
        }
        "note" => crate::notepad::timed(&dev, &surface, dark, step)?,
        "tasks" => crate::tasks::first_frame(&dev, &surface, dark, step)?,
        picture => {
            let mut film = crate::viewer::Film::new(&dev, (980, 720), dark, picture)?;
            step("page");
            film.run(1.0 / 60.0, 1.0 / 60.0)?;
            film.page.ui.board.show(&surface)?;
        }
    }
    step("first frame");
    Ok(())
}

/// What `--shots .../arrive` tells: the start with made-up apps. The kept dock, then the apps as they are:
/// first the same ones with their lights, then one more. `save` writes the pictures of the frames.
pub fn arrive(dev: &Device, dark: bool, save: &dyn Fn(&str, &ui::Ui) -> Result<()>) -> Result<()> {
    const SIZE: (u32, u32) = (1280, 720);
    let plain = |width: u32, height: u32, colour: fn(u32, u32) -> [u8; 3]| {
        let bgra = (0..height).flat_map(|y| (0..width).map(move |x| (x, y))).flat_map(|(x, y)| {
            let [b, g, r] = colour(x, y);
            [b, g, r, 255]
        });
        shelldata::Image { width, height, bgra: bgra.collect() }
    };
    let app = |n: usize, running: bool, active: bool, kept: bool| {
        let icon = [|_, _| [60, 90, 230], |_, _| [80, 190, 90], |_, _| [220, 140, 60], |_, _| [200, 80, 170], |_, _| [70, 200, 220]][n];
        art::App { name: format!("App {n}"), start: crate::open::Start::Id(format!("made-up-{n}")), path: format!("made-up:{n}"), icon: plain(128, 128, icon), light: [0.6, 0.6, 0.6, 1.0], running, active, kept, far: None }
    };
    let mut scene = Scene::new(dev, SIZE, 1.0, dark)?;
    (scene.config, scene.dock_only) = (crate::config::Config::default(), true);
    let wallpaper = Some(plain(SIZE.0, SIZE.1, |x, y| [(x / 8) as u8, (y / 4) as u8, 120]));
    let stock = scene.stock(Art { wallpaper, docked: (0..4).map(|n| app(n, false, false, true)).collect(), all: Vec::new() })?;
    scene.furnish(stock);
    let mut last: Vec<u8> = Vec::new();
    let mut film = |scene: &mut Scene, name: &str, after: &[f32]| -> Result<()> {
        let mut moving = true;
        for (i, seconds) in after.iter().enumerate() {
            for _ in 0..(seconds * 120.0) as usize {
                moving = scene.frame(1.0 / 120.0)?;
            }
            scene.frame(1.0 / 120.0)?;
            let now = scene.ui.board.read()?;
            // Where it differs from the picture before: left, top, right, bottom.
            let mut changed = [u32::MAX, u32::MAX, 0, 0];
            for (p, (a, b)) in last.chunks_exact(4).zip(now.chunks_exact(4)).enumerate() {
                if a.iter().zip(b).any(|(a, b)| a.abs_diff(*b) > 6) {
                    let (x, y) = (p as u32 % SIZE.0, p as u32 / SIZE.0);
                    changed = [changed[0].min(x), changed[1].min(y), changed[2].max(x), changed[3].max(y)];
                }
            }
            println!("{name}-{i}: {}", if changed[0] == u32::MAX { "nothing changed".to_string() } else { format!("changed in {changed:?}") });
            save(&format!("{name}-{i}"), &scene.ui)?;
            last = now;
        }
        println!("{name}: {}", if moving { "still moving" } else { "at rest" });
        Ok(())
    };
    film(&mut scene, "a-kept", &[0.0, 0.5])?;
    // The same apps, read again.
    let same = scene.entries((0..4).map(|n| app(n, n < 2, n == 1, true)).collect());
    scene.restock(same);
    film(&mut scene, "b-lights", &[0.0, 0.08, 0.2, 1.0])?;
    let more = scene.entries((0..5).map(|n| app(n, n < 2 || n == 4, n == 1, n < 4)).collect());
    scene.restock(more);
    film(&mut scene, "c-one-more", &[0.0, 0.08, 0.2, 1.0])
}

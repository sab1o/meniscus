//! What a drawn frame costs the processor, by part: `--shots .../cpu`. A dock with made-up apps in a window
//! nobody sees, a pretend pointer, and the same calls a real frame makes. Cycles are counted, not time.

use crate::art::{App, Art};
use crate::open::Start;
use crate::scene::{Open, Scene};
use render::{Device, Surface, meter};
use shelldata::Image;
use ui::{Point, point};
use windows::Win32::Foundation::{FILETIME, HWND};
use windows::Win32::System::Threading::{GetCurrentProcess, GetProcessTimes};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows_core::{Result, w};

const SIZE: (u32, u32) = (1920, 1080);
/// The main screen's.
const FRAME: f32 = 1.0 / 165.0;

/// Offscreen, including a GPU fence per frame. No desktop capture or display pacing.
#[test]
#[ignore = "local GPU and working set measurement"]
fn launcher_turns() -> Result<()> {
    use std::time::Instant;
    let dev = Device::new()?;
    let mut s = Scene::new(&dev, SIZE, 1.0, true)?;
    s.dock_only = true;
    s.ui.still = false;
    s.config = crate::config::Config {
        joined: true, apart: true, size: 0, columns: 7, extent: 2, pin_rows: 3,
        app_icons: 1, app_names: true, start_all: false, most_used: false, ..Default::default()
    };
    let app = |n| App {
        name: format!("Example application {n}"), start: Start::Id(format!("app{n}")), path: format!("{n}.exe"),
        icon: icon(n), light: [0.4, 0.6, 1.0, 1.0], running: n == 4, active: n == 4, kept: true, far: None,
    };
    let mut all: Vec<_> = (0..280).map(app).collect();
    crate::art::far(&mut all);
    assert!(all[0].far.is_some());
    let stock = s.stock(Art { wallpaper: None, docked: (0..5).map(app).collect(), all })?;
    s.furnish(stock);
    s.behind((0, 0), SIZE, &ground(SIZE));
    let frame = |s: &mut Scene| -> Result<f32> {
        let t = Instant::now();
        s.frame(1.0 / 240.0)?;
        dev.landed();
        Ok(t.elapsed().as_secs_f32() * 1000.0)
    };
    let report = |stage: &str| println!("{stage}: {:.2} MiB private WS, {:.2} MiB commit, {:.2} MiB GPU",
        crate::lean::holds() as f64 / 1048576., crate::lean::commits() as f64 / 1048576., dev.holds().0 as f64 / 1048576.);
    for _ in 0..30 { frame(&mut s)?; }
    report("dock");
    s.toggle(Some(Open::Launcher));
    for _ in 0..240 { frame(&mut s)?; }
    report("home");
    for step in [-1., 1.] {
        let mut ms = Vec::new();
        for _ in 0..8 {
            s.wheel(step);
            for _ in 0..70 { ms.push(frame(&mut s)?); }
        }
        ms.sort_by(f32::total_cmp);
        println!("{step} p50 {:.3}, p95 {:.3}, p99 {:.3}, max {:.3} ms, {} over 4.17 ms / {}",
            ms[280], ms[532], ms[554], ms[559], ms.iter().filter(|&&x| x > 1000. / 240.).count(), ms.len());
        report("paged");
    }
    Ok(())
}

/// How long whole frames take, graphics card and all, while the panels open and close. Nothing waits for a screen.
#[test]
#[ignore = "a measurement: wants the graphics card for itself"]
fn panels_open() -> Result<()> {
    use std::time::Instant;
    let dev = Device::new()?;
    let mut s = Scene::new(&dev, SIZE, 1.0, true)?;
    (s.dock_only, s.ui.still) = (true, false);
    s.config = crate::config::Config::default();
    let app = |n| App { name: format!("Example application {n}"), start: Start::Id(format!("app{n}")), path: format!("{n}.exe"), icon: icon(n), light: [0.4, 0.6, 1.0, 1.0], running: n == 4, active: n == 4, kept: true, far: None };
    let stock = s.stock(Art { wallpaper: None, docked: (0..9).map(app).collect(), all: (0..120).map(app).collect() })?;
    s.furnish(stock);
    s.behind((0, 0), SIZE, &ground(SIZE));
    let px: Vec<u8> = (0..144 * 144).flat_map(|i| [(90 + i / 144) as u8, (40 + i % 144) as u8, 220 - (i / 288) as u8, 255]).collect();
    s.now.covered(&s.ui, Some(&Image { width: 144, height: 144, bgra: px }));
    s.now.plays = Some(crate::media::Plays { title: "Paper Boats".into(), artist: "The Lanterns".into(), on: true, pos: Some(82.0), end: Some(243.0), can_seek: true, at: None, count: 2, index: 0 });
    s.state.radios = [Some(true), Some(true)];
    s.state.sound = Some((0.6, false));
    s.now.room = s.ui.board.bounds().h;
    for (name, what) in [("control center", Open::Now), ("start menu", Open::Launcher), ("menu", Open::Menu(3))] {
        let mut ms = Vec::new();
        for round in 0..14 {
            for open in [true, false] {
                s.toggle(open.then_some(what));
                for i in 0..90 {
                    // The hand wanders over what is open.
                    s.ui.pointer.at = (open && i > 40).then(|| s.cover()).flatten().map(|r| point(r.x + r.w * (0.2 + 0.012 * (i - 40) as f32), r.y + r.h * (0.1 + 0.015 * (i - 40) as f32)));
                    let t = Instant::now();
                    s.frame(1.0 / 165.0)?;
                    dev.landed();
                    if round > 1 {
                        ms.push(t.elapsed().as_secs_f32() * 1000.0);
                    }
                }
            }
        }
        ms.sort_by(f32::total_cmp);
        let at = |p: f32| ms[((ms.len() - 1) as f32 * p) as usize];
        println!("{name}: p50 {:.2}, p95 {:.2}, p99 {:.2}, longest {:.2} ms, {} of {} over 6.06 ms", at(0.5), at(0.95), at(0.99), at(1.0), ms.iter().filter(|v| **v > 6.06).count(), ms.len());
    }
    Ok(())
}

/// The same of windows with a sidebar, on the page's own colour and on the wallpaper's.
#[test]
#[ignore = "a measurement: wants the graphics card for itself"]
fn windows_draw() -> Result<()> {
    use std::time::Instant;
    let dev = Device::new()?;
    let mut tasks = crate::tasks::demo(&dev, SIZE_OF_A_WINDOW)?;
    let mut settings = crate::settings::Settings::new(&dev, SIZE_OF_A_WINDOW, 1.0, true, true)?;
    crate::ground::give(&icon(3));
    for with in [false, true, false, true] {
        let mut ms = [Vec::new(), Vec::new()];
        for ui in [&tasks.ui, &settings.ui] {
            if with { crate::ground::lay(ui) } else { drop(ui.ground.take()) }
        }
        for i in 0..1500 {
            for (n, ms) in ms.iter_mut().enumerate() {
                let t = Instant::now();
                let _ = if n == 0 { tasks.frame(1.0 / 165.0)?.0 } else { settings.frame(1.0 / 165.0)?.0 };
                dev.landed();
                if i > 100 {
                    ms.push(t.elapsed().as_secs_f32() * 1000.0);
                }
            }
        }
        for (name, mut ms) in ["charts", "settings"].into_iter().zip(ms) {
            ms.sort_by(f32::total_cmp);
            let at = |p: f32| ms[((ms.len() - 1) as f32 * p) as usize];
            println!("{name}, {}: p50 {:.2}, p95 {:.2}, p99 {:.2} ms", if with { "colours" } else { "plain" }, at(0.5), at(0.95), at(0.99));
        }
    }
    Ok(())
}

#[cfg(test)]
const SIZE_OF_A_WINDOW: (u32, u32) = (960, 700);

/// A round picture with rings of colour: something a filter has work with.
fn icon(n: usize) -> Image {
    const S: usize = 128;
    let mut bgra = vec![0u8; S * S * 4];
    for (i, p) in bgra.chunks_exact_mut(4).enumerate() {
        let (x, y) = ((i % S) as f32 - 63.5, (i / S) as f32 - 63.5);
        let far = x.hypot(y);
        if far < 60.0 {
            let c = ((far / 6.0) as usize + n) % 3;
            p.copy_from_slice(&[if c == 0 { 230 } else { 40 }, if c == 1 { 200 } else { 60 }, if c == 2 { 220 } else { 80 }, 255]);
        }
    }
    Image { width: S as u32, height: S as u32, bgra }
}

fn ground((w, h): (u32, u32)) -> Vec<u8> {
    (0..w * h).flat_map(|i| { let (x, y) = (i % w, i / w); [(x / 8) as u8, (y / 5) as u8, (((x ^ y) & 32) * 3) as u8, 255] }).collect()
}

struct Bench {
    scene: Scene,
    on: Surface,
    window: HWND,
    region: Vec<(i32, i32, i32, i32)>,
}

impl Bench {
    /// One frame, as [`crate::window`] makes it. True while something moves.
    fn frame(&mut self) -> Result<bool> {
        let moving = {
            let _part = meter::part("layout and logic");
            self.scene.frame(FRAME)?
        };
        {
            let _part = meter::part("region");
            let rects = crate::window::region(&self.scene.hit_rects(), 1.0, (SIZE.0 as i32, SIZE.1 as i32));
            if rects != self.region && crate::window::set_region(self.window, &rects) {
                self.region = rects;
            }
        }
        self.scene.ui.board.show(&self.on)?;
        Ok(moving)
    }

    fn settle(&mut self) -> Result<()> {
        for _ in 0..600 {
            if !self.frame()? {
                break;
            }
        }
        Ok(())
    }
}

/// The processor time of all threads of this process, in seconds.
fn all_threads() -> f64 {
    let mut t = [FILETIME::default(); 4];
    let [a, b, c, d] = &mut t;
    // SAFETY: a query of this process into locals.
    let _ = unsafe { GetProcessTimes(GetCurrentProcess(), a, b, c, d) };
    let of = |f: FILETIME| (u64::from(f.dwHighDateTime) << 32 | u64::from(f.dwLowDateTime)) as f64 * 1e-7;
    of(t[2]) + of(t[3])
}

/// Cycles in a millisecond of running.
fn rate() -> f64 {
    let (t, c) = (std::time::Instant::now(), meter::cycles());
    while t.elapsed().as_millis() < 200 {
        std::hint::spin_loop();
    }
    (meter::cycles() - c) as f64 / (t.elapsed().as_secs_f64() * 1000.0)
}

/// Runs `work`, which tells how many frames it drew, and prints what each cost.
fn measured(what: &str, rate: f64, work: impl FnOnce() -> Result<usize>) -> Result<()> {
    let (process, cycles) = (all_threads(), meter::cycles());
    meter::start();
    let frames = work()?;
    let mut parts = meter::take();
    let cycles = meter::cycles() - cycles;
    let process = all_threads() - process;
    let ms = |c: u64| c as f64 / rate / frames as f64;
    println!("== {what}: {frames} frames, {:.3} ms a frame on this thread, {:.3} ms in all threads", ms(cycles), process * 1000.0 / frames as f64);
    parts.sort_by_key(|p| std::cmp::Reverse(p.1));
    for (name, c, calls) in parts {
        println!("{:>8.3} ms {:>6.1} calls  {name}", ms(c), f64::from(calls) / frames as f64);
    }
    Ok(())
}

pub fn run(dark: bool) -> Result<()> {
    let dev = Device::new()?;
    let mut scene = Scene::new(&dev, SIZE, 1.0, dark)?;
    scene.config = crate::config::Config::default();
    scene.dock_only = true;
    let docked = (0..11).map(|n| App { name: format!("Application {n}"), start: Start::Path(format!("c:\\made\\{n}.exe")), path: format!("c:\\made\\{n}.exe"), icon: icon(n), light: [0.4, 0.6, 1.0, 1.0], running: n % 2 == 0, active: n == 2, kept: true, far: None }).collect();
    let wallpaper = Some(Image { width: SIZE.0, height: SIZE.1, bgra: ground(SIZE) });
    let stock = scene.stock(Art { wallpaper, docked, all: Vec::new() })?;
    scene.furnish(stock);
    // SAFETY: a window of this thread that is never shown.
    let window = unsafe { CreateWindowExW(WS_EX_NOREDIRECTIONBITMAP, w!("STATIC"), w!(""), WS_POPUP, 0, 0, SIZE.0 as i32, SIZE.1 as i32, None, None, None, None) }?;
    let on = Surface::on(&dev, window, SIZE.0, SIZE.1, 2)?;
    let mut b = Bench { scene, on, window, region: Vec::new() };
    b.scene.behind((0, 0), SIZE, &ground(SIZE));
    b.settle()?;
    let rate = rate();
    let dock = b.scene.dock();
    let (from, to) = (dock.launcher.center(), point(dock.now.right() - 20.0, dock.now.center().y));
    // There and back in two seconds.
    let sweep = |i: usize| {
        let t = (i % 330) as f32 / 165.0;
        let t = if t > 1.0 { 2.0 - t } else { t };
        point(from.x + (to.x - from.x) * t, from.y + (to.y - from.y) * t)
    };
    let pointed = |b: &mut Bench, at: Option<Point>| b.scene.ui.pointer.at = at;
    for i in 0..330 {
        pointed(&mut b, Some(sweep(i)));
        b.frame()?;
    }
    measured("pointer sweeping along the dock", rate, || {
        for i in 0..3300 {
            pointed(&mut b, Some(sweep(i)));
            b.frame()?;
        }
        Ok(3300)
    })?;
    pointed(&mut b, None);
    b.settle()?;

    // And along the apps alone, where the launcher and the time come to rest.
    let (first, last) = (dock.cell(0).center(), dock.cell(10).center());
    let along = |i: usize| point(first.x + (last.x - first.x) * (sweep(i).x - from.x) / (to.x - from.x), first.y);
    for i in 0..660 {
        pointed(&mut b, Some(along(i)));
        b.frame()?;
    }
    measured("pointer sweeping along the apps", rate, || {
        for i in 0..1650 {
            pointed(&mut b, Some(along(i)));
            b.frame()?;
        }
        Ok(1650)
    })?;
    pointed(&mut b, None);
    b.settle()?;
    // Opened and closed twice a second: a quarter of a second each way, or until it rests.
    let cycle = |b: &mut Bench| -> Result<usize> {
        let mut frames = 0;
        for open in [true, false] {
            let at = dock.cell(3).center();
            pointed(b, Some(at));
            b.scene.toggle(open.then_some(Open::Menu(3)));
            for _ in 0..41 {
                frames += 1;
                if !b.frame()? {
                    break;
                }
            }
        }
        Ok(frames)
    };
    for _ in 0..3 {
        cycle(&mut b)?;
    }
    measured("a menu opening and closing", rate, || {
        let mut frames = 0;
        for _ in 0..30 {
            frames += cycle(&mut b)?;
        }
        println!("{} frames in each opening and closing", frames / 30);
        Ok(frames)
    })?;
    // What is behind, photographed anew: all of the screen when a panel opens, the foot under the pointer.
    let whole = [ground(SIZE), vec![90; (SIZE.0 * SIZE.1 * 4) as usize]];
    measured("a new photo of the whole screen", rate, || {
        for i in 0..40 {
            let _part = meter::part("photo upload");
            b.scene.behind((0, 0), SIZE, &whole[i % 2]);
        }
        Ok(40)
    })
}

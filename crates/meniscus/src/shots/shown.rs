//! What the page on GitHub shows: `--shots .../shown`. Every app, name, song and wallpaper is made up; nothing of the
//! PC it runs on is in it, apart from the time. The numbered frames become moving pictures (`dev/media.sh`).

use super::{FRAME, Film, write};
use crate::art::{App, Art};
use crate::config::Config;
use crate::scene::{Open, Scene};
use shelldata::Image;
use std::path::Path;
use ui::{Icon, point};
use windows_core::Result;

const SIZE: (u32, u32) = (1440, 1080);
/// Frames of the scene for one of the moving picture.
const EVERY: usize = 4;

const APPS: [(&str, Icon, u32); 24] = [
    ("Files", Icon::Folder, 0x2f8cff), ("Lantern", Icon::Globe, 0xff8a3c), ("Atlas Mail", Icon::Letters, 0x35b6f2), ("Tempo", Icon::Music, 0xfa4a6b),
    ("Paper Notes", Icon::Pen, 0xf5b52e), ("Studio", Icon::Crop, 0x9a5cf5), ("Terminal", Icon::Keyboard, 0x3c4250), ("Reel", Icon::Video, 0x22b8a5),
    ("Backup", Icon::Cloud, 0x5aa9ff), ("Calls", Icon::Headphones, 0x34c759), ("Cards", Icon::Grid, 0xe0529c), ("Contacts", Icon::Person, 0x8e8e98),
    ("Drafts", Icon::Marker, 0xff9f0a), ("Flights", Icon::Plane, 0x3478f6), ("Garden", Icon::Leaf, 0x30a14e), ("Health", Icon::Heart, 0xff375f),
    ("Keyring", Icon::Lock, 0x64708a), ("Night Sky", Icon::Moon, 0x4b45c9), ("Packer", Icon::Zip, 0xb07a45), ("Remote", Icon::Screen, 0x2a9fd6),
    ("Sensors", Icon::Chip, 0x4f9d8c), ("Share Drop", Icon::Share, 0x5e5ce6), ("Weather", Icon::Sun, 0x46a6ff), ("Workshop", Icon::Gear, 0x7a7f8c),
];

fn wallpaper(dark: bool) -> Image {
    // From the sky down: each hill is where it begins, how it swings, and its colour above and below.
    type Hill = (f32, [f32; 3], [f32; 3], [f32; 3]);
    let (sky, hills): ([[f32; 3]; 2], [Hill; 4]) = if dark {
        ([[20., 20., 38.], [112., 62., 104.]], [
            (0.50, [0.07, 3.1, 0.6], [168., 132., 92.], [120., 74., 66.]),
            (0.62, [0.08, 4.4, 2.4], [154., 76., 64.], [96., 44., 58.]),
            (0.75, [0.06, 5.0, 4.4], [40., 104., 94.], [24., 62., 66.]),
            (0.88, [0.05, 6.2, 1.2], [26., 58., 64.], [12., 28., 36.]),
        ])
    } else {
        ([[142., 196., 238.], [250., 222., 206.]], [
            (0.50, [0.07, 3.1, 0.6], [250., 208., 150.], [240., 164., 128.]),
            (0.62, [0.08, 4.4, 2.4], [240., 146., 118.], [214., 104., 112.]),
            (0.75, [0.06, 5.0, 4.4], [104., 186., 170.], [58., 138., 142.]),
            (0.88, [0.05, 6.2, 1.2], [56., 122., 134.], [30., 78., 98.]),
        ])
    };
    let mix = |a: [f32; 3], b: [f32; 3], t: f32| std::array::from_fn::<f32, 3, _>(|i| a[i] + (b[i] - a[i]) * t.clamp(0.0, 1.0));
    let (w, h) = SIZE;
    let mut bgra = Vec::with_capacity((w * h * 4) as usize);
    for y in 0..h {
        for x in 0..w {
            let (u, v) = (x as f32 / w as f32, y as f32 / h as f32);
            let mut c = mix(sky[0], sky[1], v / 0.6);
            for (at, [high, often, off], above, below) in hills {
                let edge = at + high * (u * often + off).sin() + 0.3 * high * (u * often * 2.3 + off * 2.0).sin();
                let there = ((v - edge) * h as f32 + 0.5).clamp(0.0, 1.0);
                c = mix(c, mix(above, below, (v - edge) / 0.3), there);
            }
            bgra.extend([c[2] as u8, c[1] as u8, c[0] as u8, 255]);
        }
    }
    Image { width: w, height: h, bgra }
}

/// A white sign on a coloured tile.
fn tile(dev: &render::Device, icon: Icon, colour: u32) -> Result<Image> {
    const N: u32 = 128;
    let mut ui = ui::Ui::new(dev, (N, N), 1.0, true)?;
    ui.advance(0.0);
    ui.begin();
    ui.paint.plate(ui.board.bounds(), 0.0, [0.0, 0.0, 0.0, 1.0]);
    ui.paint.icon(point(64.0, 64.0), icon, 66.0, [1.0; 4], 0.0);
    ui.end()?;
    let sign = ui.board.read()?;
    let rgb = [(colour >> 16) as f32, (colour >> 8 & 255) as f32, (colour & 255) as f32];
    let mut bgra = Vec::with_capacity(sign.len());
    for y in 0..N {
        for x in 0..N {
            let out = |v: u32| ((v as f32 - 63.5).abs() - (60.0 - 27.0)).max(0.0);
            let there = (27.0 - out(x).hypot(out(y)) + 0.5).clamp(0.0, 1.0);
            let (white, lift) = (sign[((y * N + x) * 4) as usize] as f32 / 255.0, 1.16 - 0.34 * y as f32 / N as f32);
            bgra.extend([2, 1, 0].map(|i| ((rgb[i] * lift).min(255.0) * (1.0 - white) + 255.0 * white) as u8));
            bgra.push((there * 255.0) as u8);
        }
    }
    Ok(Image { width: N, height: N, bgra })
}

/// Its frames, numbered.
struct Reel<'a, 'b> {
    film: &'a mut Film<'b>,
    name: &'static str,
    n: usize,
}

impl Reel<'_, '_> {
    fn run(&mut self, seconds: f32) -> Result<()> {
        for i in 0..(seconds / FRAME).round() as usize {
            self.film.scene.frame(FRAME)?;
            if i % EVERY == 0 {
                self.film.save(&format!("{}-{:03}", self.name, self.n))?;
                self.n += 1;
            }
        }
        Ok(())
    }
}

pub fn run(folder: &Path, dark: bool) -> Result<()> {
    let dev = render::Device::new()?;
    let app = |n: usize| -> Result<App> {
        let (name, icon, colour) = APPS[n];
        Ok(App {
            name: name.into(),
            start: crate::open::Start::Id(format!("made-up-{n}")),
            path: format!("made-up:{n}"),
            icon: tile(&dev, icon, colour)?,
            light: [(colour >> 16) as f32 / 255.0, (colour >> 8 & 255) as f32 / 255.0, (colour & 255) as f32 / 255.0, 1.0],
            running: n < 3,
            active: n == 1,
            kept: true,
            far: None,
        })
    };
    let mut scene = Scene::new(&dev, SIZE, 1.0, dark)?;
    scene.config = Config { person: false, recents: false, find_files: false, pins: Some((0..18).map(|n| format!("made-up-{n}")).collect()), ..Config::default() };
    (scene.state.sound, scene.state.online, scene.state.theme) = (Some((0.65, false)), true, usize::from(dark));
    scene.state.radios = [Some(true), Some(true)];
    let all = scene.entries((0..APPS.len()).map(&app).collect::<Result<_>>()?);
    let stock = scene.stock(Art { wallpaper: Some(wallpaper(dark)), docked: (0..8).map(&app).collect::<Result<_>>()?, all: Vec::new() })?;
    scene.furnish(stock);
    scene.apps(std::rc::Rc::new(all));
    let mut film = Film { scene, folder };
    film.scene.now.room = SIZE.1 as f32;
    film.scene.now.plays = Some(crate::media::Plays { title: "Paper Boats".into(), artist: "The Lanterns".into(), on: true, pos: Some(82.0), end: Some(243.0), can_seek: true, at: None, count: 1, index: 0 });
    let t = crate::notes::now();
    let note = |id, title: &str, body: &str, ago: i64| crate::notes::Note { id, app: "Atlas Mail".into(), from: format!("mail{id}"), title: title.into(), body: body.into(), at: t - 600_000_000 * ago };
    film.scene.now.notes = vec![note(1, "Design review", "Looks good, ship it.", 2), note(2, "Trip to Lisbon", "Tickets are booked!", 12)];
    film.run(3.0)?;
    film.save("desktop")?;

    // The pointer along the dock.
    let dock = film.scene.dock();
    let mut reel = Reel { film: &mut film, name: "start", n: 0 };
    reel.run(0.3)?;
    for i in 0..=36 {
        let (a, b) = (dock.cell(6).center(), dock.cell(1).center());
        reel.film.point(point(a.x + (b.x - a.x) * i as f32 / 36.0, a.y));
        reel.run(FRAME * EVERY as f32)?;
    }
    reel.film.scene.ui.pointer.at = None;
    reel.run(0.3)?;
    reel.film.scene.toggle(Some(Open::Launcher));
    reel.run(1.6)?;
    reel.film.save("launcher")?;
    for c in "5 ft 11 in cm".chars() {
        reel.film.scene.typed(c);
        reel.run(0.08)?;
    }
    reel.run(1.5)?;
    reel.film.scene.toggle(None);
    reel.run(0.9)?;

    let mut reel = Reel { film: &mut film, name: "now", n: 0 };
    reel.run(0.3)?;
    reel.film.scene.toggle(Some(Open::Now));
    reel.film.scene.now_fits();
    reel.run(1.8)?;
    reel.film.save("now")?;
    reel.film.scene.toggle(None);
    reel.run(0.9)?;

    // The windows, over folders that were made for it.
    let at = std::env::var("MENISCUS_FOLDER").unwrap_or_default();
    if !at.is_empty() {
        let mut files = crate::files::film_of(&dev, (1080, 680), dark, &at)?;
        for _ in 0..240 {
            files.ready();
            files.frame(FRAME)?;
            std::thread::sleep(std::time::Duration::from_millis(4));
        }
        write(&folder.join("files.png"), (1080, 680), &files.ui.board.read()?)?;
    }
    Ok(())
}

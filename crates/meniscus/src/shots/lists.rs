//! The lists over the panel of now, opened while it still moves and once it rests, with made-up contents.

use super::{FRAME, Film, write};
use crate::now::Which;
use crate::scene::Open;
use crate::{bright, bt, sound, wifi};
use windows_core::Result;

const ALL: [(Which, &str); 5] = [(Which::Sound, "sound"), (Which::Light, "screens"), (Which::Wifi, "wifi"), (Which::Bluetooth, "bluetooth"), (Which::Quiet, "focus")];
/// So long after the panel opened, in seconds: on its way, almost there, at rest.
const AFTER: [(f32, &str); 3] = [(0.15, "early"), (0.4, "late"), (REST, "rest")];
const REST: f32 = 9.0;

pub fn film(film: &mut Film) -> Result<()> {
    let state = &mut film.scene.state;
    (state.sound, state.radios) = (Some((0.6, false)), [Some(true), Some(true)]);
    film.scene.now.room = film.scene.ui.board.bounds().h;
    for (which, name) in ALL {
        for (after, when) in AFTER {
            opened(film, after)?;
            toggle(film, which);
            strip(film, &format!("{name}-{when}"))?;
            closed(film)?;
        }
    }
    // Opened, closed and opened again before it got anywhere.
    for (after, when) in AFTER {
        opened(film, after)?;
        for wait in [0.12, 0.07] {
            toggle(film, Which::Light);
            film.run(wait)?;
        }
        toggle(film, Which::Light);
        strip(film, &format!("again-{when}"))?;
        closed(film)?;
    }
    // So many networks come in that the panel grows under the open list, and shrinks when it closes.
    opened(film, 1.6)?;
    film.scene.now.more.nets = Default::default();
    toggle(film, Which::Wifi);
    film.run(0.1)?;
    film.scene.now.more.nets.nets = (0..22).map(|n| net(&format!("Network {n}"), 90 - 3 * n, n == 0)).collect();
    film.scene.now_fits();
    strip(film, "grows")?;
    skip(film, REST)?;
    toggle(film, Which::Wifi);
    strip(film, "shrinks")?;
    // The panel closes with a list open, and opens again at once.
    toggle(film, Which::Light);
    skip(film, REST)?;
    film.scene.toggle(None);
    strip(film, "panel-closes")?;
    closed(film)?;
    opened(film, REST)?;
    toggle(film, Which::Light);
    skip(film, REST)?;
    film.scene.toggle(None);
    film.run(0.1)?;
    opened(film, 0.0)?;
    strip(film, "panel-again")?;
    closed(film)?;
    // A window of the dock alone: beside the panel there is nothing for the glass to bend.
    film.scene.dock_only = true;
    for (after, when) in AFTER {
        opened(film, after)?;
        toggle(film, Which::Light);
        strip(film, &format!("dock-{when}"))?;
        closed(film)?;
    }
    Ok(())
}

/// What the rows of the Bluetooth list say: at rest, under the pointer, and while something is done.
pub fn rows(film: &mut Film) -> Result<()> {
    use bt::link::Step;
    film.scene.state.radios = [Some(true), Some(true)];
    film.scene.now.room = film.scene.ui.board.bounds().h;
    opened(film, REST)?;
    toggle(film, Which::Bluetooth);
    skip(film, REST)?;
    let panel = film.scene.ends(&film.scene.dock(), Open::Now).1;
    let mut all = Vec::new();
    for (n, steps) in [(None, vec![]), (Some(0), vec![]), (Some(1), vec![]), (Some(2), vec![]), (Some(2), vec![(1, Step::Disconnecting), (3, Step::Connecting)]), (None, vec![(1, Step::Failed(false)), (3, Step::Failed(true))])] {
        film.scene.now.more.bt.steps = steps;
        film.scene.ui.pointer.at = n.map(|n| film.scene.now.row_of(n, panel));
        film.scene.frame(FRAME)?;
        skip(film, REST)?;
        all.push(film.scene.ui.board.read()?);
    }
    film.scene.ui.pointer.at = None;
    beside(film, "bluetooth", &all)?;
    // Wi-Fi before anybody asked for the networks nearby, and after Windows said no.
    let mut all = Vec::new();
    toggle(film, Which::Wifi);
    for (nearby, used, n) in [(false, None, None), (false, Some("Home".to_string()), Some(1)), (true, None, None)] {
        film.scene.config.nearby = nearby;
        let more = &mut film.scene.now.more;
        (more.nearby, more.used, more.nets) = (nearby, used, wifi::Read { barred: true, ..Default::default() });
        film.scene.now_fits();
        film.scene.ui.pointer.at = n.map(|n| film.scene.now.row_of(n, panel));
        film.scene.frame(FRAME)?;
        skip(film, REST)?;
        all.push(film.scene.ui.board.read()?);
    }
    film.scene.ui.pointer.at = None;
    beside(film, "wifi", &all)
}

/// The round buttons with their arrows: at rest, the pointer on an arrow, pressed there, one button off, and
/// the panel on its way.
pub fn arrows(film: &mut Film) -> Result<()> {
    film.scene.now.room = film.scene.ui.board.bounds().h;
    let mut all = Vec::new();
    film.scene.state.radios = [Some(true), Some(true)];
    opened(film, REST)?;
    let panel = film.scene.ends(&film.scene.dock(), Open::Now).1;
    all.push(film.scene.ui.board.read()?);
    film.point(film.scene.now.arrow_at(0, panel));
    film.run(0.5)?;
    all.push(film.scene.ui.board.read()?);
    film.press(true);
    film.run(0.12)?;
    all.push(film.scene.ui.board.read()?);
    film.scene.ui.pointer = Default::default();
    film.scene.state.radios = [Some(false), Some(true)];
    skip(film, REST)?;
    all.push(film.scene.ui.board.read()?);
    beside(film, "buttons", &all)?;
    film.scene.state.radios = [Some(true), Some(true)];
    closed(film)?;
    film.scene.toggle(Some(Open::Now));
    strip(film, "opens")?;
    skip(film, REST)?;
    film.scene.toggle(None);
    strip(film, "closes")
}

fn toggle(film: &mut Film, which: Which) {
    film.scene.now.more.toggle(which);
    film.scene.now_fits();
}

/// The panel, so long after it was opened.
fn opened(film: &mut Film, after: f32) -> Result<()> {
    film.scene.toggle(Some(Open::Now));
    fill(film);
    skip(film, after)
}

fn closed(film: &mut Film) -> Result<()> {
    film.scene.toggle(None);
    skip(film, REST)
}

/// Time goes by where nobody looks: in long steps, or at once until all is at rest.
fn skip(film: &mut Film, seconds: f32) -> Result<()> {
    film.scene.ui.still = seconds >= REST;
    let steps = if film.scene.ui.still { 2 } else { (seconds * 30.0).round() as usize };
    let done = (0..steps).try_for_each(|_| film.scene.frame(1.0 / 30.0).map(drop));
    film.scene.ui.still = false;
    done
}

/// Six moments of the panel from now on, side by side.
fn strip(film: &mut Film, name: &str) -> Result<()> {
    let mut all = Vec::new();
    for (frames, dt) in [(1, FRAME), (2, FRAME), (3, FRAME), (5, FRAME), (8, FRAME), (12, 1.0 / 30.0)] {
        (0..frames).try_for_each(|_| film.scene.frame(dt).map(drop))?;
        all.push(film.scene.ui.board.read()?);
    }
    beside(film, name, &all)
}

/// The panel in each of these pictures of the screen, side by side in one.
fn beside(film: &Film, name: &str, all: &[Vec<u8>]) -> Result<()> {
    let r = film.scene.ends(&film.scene.dock(), Open::Now).1;
    let (width, bottom) = (film.scene.ui.board.size().0 as usize, film.scene.ui.board.bounds().h);
    let (x, w, h) = (r.x as usize - 10, r.w as usize + 20, (r.bottom() + 20.0).min(bottom) as usize);
    let mut sheet = vec![255u8; w * all.len() * h * 4];
    for (n, shot) in all.iter().enumerate() {
        for y in 0..h {
            let (from, to) = ((y * width + x) * 4, (y * w * all.len() + n * w) * 4);
            sheet[to..to + w * 4].copy_from_slice(&shot[from..from + w * 4]);
        }
    }
    write(&film.folder.join(format!("{name}.png")), ((w * all.len()) as u32, h as u32), &sheet)
}

/// What the lists show.
fn fill(film: &mut Film) {
    let output = |id: &str, name: &str, phones, used| sound::Output { id: id.into(), name: name.into(), phones, used };
    let app = |name: &str, level, muted| sound::App { exe: name.into(), name: name.into(), level, muted };
    let screen = |x: i32, level| bright::Screen { at: [x, 0, x + 1920, 1080], level, how: bright::How::Ddc };
    let device = |addr, name: &str, kind, connected, battery| bt::Device { addr, name: name.into(), kind, connected, battery };
    let more = &mut film.scene.now.more;
    more.sounds = sound::Sounds {
        outputs: vec![output("a", "Speakers (Realtek High Definition Audio)", false, true), output("b", "Headset Earphone", true, false)],
        apps: vec![app("Spotify", 0.8, false), app("Google Chrome", 0.45, false)],
    };
    more.screens = vec![screen(-1920, 0.35), screen(0, 0.8)];
    more.nets = wifi::Read { nets: vec![net("Home", 90, true), net("Cafe", 60, false), net("Neighbours with a long name", 40, false)], ..Default::default() };
    more.bt = bt::Read { devices: vec![device(1, "AirPods Pro", bt::Kind::Audio, true, Some(84)), device(2, "Keychron K3", bt::Kind::Keyboard, true, Some(18)), device(3, "Studio Headphones", bt::Kind::Audio, false, None)], ..Default::default() };
}

pub fn net(name: &str, quality: u32, used: bool) -> wifi::Net {
    wifi::Net { ssid: name.into(), name: name.into(), quality, auth: wifi::Auth::Wpa2, used, ..Default::default() }
}

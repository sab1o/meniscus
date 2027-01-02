//! The panels, menus and lists on their way out and back as a film: every picture as it is, one after the other, to
//! standard output, 60 a second, for a program that makes a video of them. In the dark the last part of it is four
//! times slower.

use super::{FRAME, Film, lists, made_up};
use crate::now::Which;
use crate::scene::Open;
use std::io::Write;
use ui::point;
use ui::touch::Pointer;
use windows_core::Result;

/// How much of a second passes in a step, and how many steps there are to a picture.
const LIVE: (f32, usize) = (FRAME, 2);
const SLOW: (f32, usize) = (FRAME / 2.0, 1);

fn roll(film: &mut Film, seconds: f32, (step, steps): (f32, usize)) -> Result<()> {
    let mut out = std::io::stdout().lock();
    for _ in 0..(seconds / step).round() as usize / steps {
        for _ in 0..steps {
            film.scene.frame(step)?;
        }
        out.write_all(&film.scene.ui.board.read()?)?;
    }
    Ok(())
}

/// Opens it with the pointer on its button, looks at it for a while, and closes it.
fn show(film: &mut Film, what: Open, (open, shut): (f32, f32), pace: (f32, usize)) -> Result<()> {
    let button = film.scene.ends(&film.scene.dock(), what).0;
    film.point(button.center());
    roll(film, 0.25, LIVE)?;
    film.scene.toggle(Some(what));
    roll(film, open, pace)?;
    film.scene.toggle(None);
    roll(film, shut, pace)?;
    film.scene.ui.pointer = Pointer::default();
    roll(film, 0.3, LIVE)
}

fn desk(film: &mut Film) {
    film.scene.ui.pointer = Pointer { at: Some(point(480.0, 150.0)), menu: true, ..Default::default() };
}

pub fn film(film: &mut Film) -> Result<()> {
    film.scene.config.apart = true;
    film.scene.desk.pretend();
    film.scene.desk.state.paste = true;
    film.scene.now.room = film.scene.ui.board.bounds().h;
    film.scene.state.radios = [Some(true), Some(true)];
    film.scene.state.sound = Some((0.6, false));
    film.run(1.5)?;
    roll(film, 0.5, LIVE)?;
    show(film, Open::Launcher, (1.4, 0.8), LIVE)?;

    // The menu of the desktop, one of its lists, and everything Windows has to say.
    desk(film);
    roll(film, 1.0, LIVE)?;
    let r = film.scene.cover().unwrap_or_default();
    film.point(point(r.x + 120.0, r.y + 135.0));
    roll(film, 1.4, LIVE)?;
    film.point(point(r.x + 120.0, r.y + 30.0));
    roll(film, 0.8, LIVE)?;
    film.point(point(r.x + 120.0, r.bottom() - 26.0));
    roll(film, 0.2, LIVE)?;
    film.press(true);
    roll(film, 0.05, LIVE)?;
    film.press(false);
    roll(film, 2.0 * FRAME, LIVE)?;
    let n = film.scene.expand(None);
    film.scene.actions(n, made_up());
    roll(film, 1.3, LIVE)?;
    film.scene.toggle(None);
    roll(film, 0.9, LIVE)?;

    film.scene.ui.pointer = Pointer::default();
    film.scene.toggle(Some(Open::Now));
    roll(film, 1.3, LIVE)?;
    for wait in [1.3, 0.8] {
        film.scene.now.more.toggle(Which::Wifi);
        film.scene.now.more.nets.nets = ["Home", "Upstairs", "Garden", "Guests", "Workshop", "Next door"].iter().enumerate().map(|(n, name)| lists::net(name, 90 - 14 * n as u32, n == 0)).collect();
        film.scene.now_fits();
        roll(film, wait, LIVE)?;
    }
    film.scene.toggle(None);
    roll(film, 0.9, LIVE)?;
    show(film, Open::Tools, (1.2, 0.8), LIVE)?;

    if film.scene.ui.dark() {
        show(film, Open::Tools, (0.8, 0.6), SLOW)?;
        show(film, Open::Launcher, (0.8, 0.6), SLOW)?;
        desk(film);
        roll(film, 0.7, SLOW)?;
        film.scene.toggle(None);
        roll(film, 0.5, SLOW)?;
    }
    Ok(())
}

/// The panel of the time alone: it opens, the light goes along its glass with the pointer, one track comes after the
/// other, and the loudness is turned up.
pub fn glow(film: &mut Film) -> Result<()> {
    use crate::media::Plays;
    let song = |title: &str, artist: &str| Some(Plays { title: title.into(), artist: artist.into(), on: true, pos: Some(82.0), end: Some(243.0), can_seek: true, at: None, count: 1, index: 0 });
    film.scene.state.radios = [Some(true), Some(true)];
    film.scene.state.sound = Some((0.35, false));
    film.scene.now.notes = Vec::new();
    film.scene.now.room = film.scene.ui.board.bounds().h;
    film.scene.now.covered(&film.scene.ui, Some(&super::cover([0.93, 0.35, 0.2], [0.35, 0.12, 0.5])));
    film.scene.now.plays = song("Paper Boats", "The Lanterns");
    film.run(1.5)?;
    roll(film, 0.3, LIVE)?;
    film.scene.toggle(Some(Open::Now));
    film.scene.now_fits();
    roll(film, 1.3, LIVE)?;
    let r = film.scene.panels.first().map(|p| p.place()).unwrap_or_default();
    // Once around its upper half, as a hand goes: slowly off, slowly there.
    let steps = 150;
    for i in 0..steps {
        let t = i as f32 / steps as f32;
        let turn = std::f32::consts::TAU * (t * t * (3.0 - 2.0 * t));
        film.point(point(r.center().x + 0.4 * r.w * (turn - 1.9).cos(), r.y + 0.3 * r.h + 0.17 * r.h * (turn - 1.9).sin()));
        roll(film, 1.0 / 60.0, LIVE)?;
    }
    film.scene.ui.pointer = Pointer::default();
    roll(film, 0.4, LIVE)?;
    for (from, to, title, artist) in [([0.1, 0.5, 0.9], [0.1, 0.9, 0.75], "Low Tide", "Harbor Radio"), ([0.95, 0.3, 0.55], [1.0, 0.75, 0.25], "Neon Orchard", "June & the Ferries")] {
        film.scene.now.covered(&film.scene.ui, Some(&super::cover(from, to)));
        film.scene.now.plays = song(title, artist);
        roll(film, 1.3, LIVE)?;
    }
    film.scene.toggle(None);
    roll(film, 0.7, LIVE)?;
    film.scene.loud = true;
    for loud in [0.35, 0.5, 0.7, 0.85, 1.0, 0.6] {
        film.scene.state.sound = Some((loud, false));
        roll(film, 0.3, LIVE)?;
    }
    roll(film, 0.5, LIVE)?;
    film.scene.loud = false;
    roll(film, 0.5, LIVE)
}

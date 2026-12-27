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

//! Where the controls of a film stand, at any size the window may have.

use ui::Rect;

/// One button of the bar, and what is free at the ends of a row of them.
const CELL: f32 = 44.0;
const ENDS: f32 = 8.0;
/// How far the line of the volume grows out of its button: with room for it, and without.
const VOLUME: [f32; 2] = [104.0, 64.0];

#[derive(Clone, Copy, Debug)]
pub struct Bar {
    pub glass: Rect,
    /// Play, optional back and forward, then sound.
    pub left: Rect,
    pub skips: bool,
    pub time: Rect,
    /// Where the film can be taken hold of; its line runs from one end to the other.
    pub line: Rect,
    pub rest: Rect,
    /// The line of the volume, as far as it is out.
    pub volume: Rect,
    /// Full screen, more.
    pub right: Rect,
}

/// `time`: how wide a time is written. `out`: how much of the volume is seen, 0 to 1.
pub fn bar((w, h): (f32, f32), time: f32, out: f32) -> Bar {
    let glass = {
        let wide = (w - 28.0).min(880.0);
        Rect::new((w - wide) / 2.0, h - 18.0 - 50.0, wide, 50.0)
    };
    let skips = glass.w >= 560.0;
    let row = |n: f32| n * CELL + ENDS;
    // Keep mute under the pointer throughout the animation. The timeline gives up space on its left.
    let left = Rect { w: row(if skips { 4.0 } else { 2.0 }), ..glass };
    let right = Rect { x: glass.right() - row(2.0), w: row(2.0), ..glass };
    let far = VOLUME[usize::from(!skips)].min(((right.x - left.right() - 34.0 - 2.0 * time - 40.0) / 1.06).max(14.0));
    let volume = Rect { x: left.right() + 5.0 * out, w: (far - 14.0) * out, ..glass };
    let clock = Rect { x: left.right() + 2.0 + far * out, w: time, ..glass };
    let rest = Rect { x: right.x - 8.0 - time, w: time, ..glass };
    let line = Rect { x: clock.right() + 12.0, w: rest.x - 12.0 - clock.right() - 12.0, ..glass };
    Bar { glass, left, skips, time: clock, line, rest, volume, right }
}

/// The film in the window, as large as it fits, in whole pixels.
pub fn fit((w, h): (u32, u32), film: (u32, u32)) -> (u32, u32, u32, u32) {
    let k = (f64::from(w) / f64::from(film.0.max(1))).min(f64::from(h) / f64::from(film.1.max(1)));
    // A line that is left at an edge only by rounding is filled.
    let near = |v: f64, all: u32| if (v - f64::from(all)).abs() < 1.5 { all } else { (v.round() as u32).clamp(1, all.max(1)) };
    let (fw, fh) = (near(f64::from(film.0) * k, w), near(f64::from(film.1) * k, h));
    ((w - fw) / 2, (h - fh) / 2, fw, fh)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nothing_collides_at_any_size() {
        for w in [crate::show::LEAST.0, 560.0, 588.0, 620.0, 900.0, 2560.0] {
            for time in [40.0, 48.0, 62.0] {
                for out in [0.0, 0.5, 1.0, 1.06] {
                    let b = bar((w, 400.0), time, out);
                    let all = [b.left, b.volume, b.time, b.line, b.rest, b.right];
                    for two in all.windows(2) {
                        assert!(two[0].right() <= two[1].x + 2.01, "{w} {time} {out}: {two:?}");
                    }
                    assert!(b.line.w >= 40.0, "{w} {time} {out}: {}", b.line.w);
                    assert!(b.glass.x >= 14.0 && b.right.right() <= b.glass.right() + 0.01);
                }
            }
        }
    }

    #[test]
    fn a_film_fits_its_window() {
        assert_eq!(fit((1920, 1080), (1920, 1080)), (0, 0, 1920, 1080));
        assert_eq!(fit((1000, 1000), (1920, 1080)), (0, 218, 1000, 563));
        assert_eq!(fit((1366, 768), (1920, 1080)), (0, 0, 1366, 768), "no thin line left");
        assert_eq!(fit((1920, 1080), (360, 640)), (656, 0, 608, 1080));
        assert_eq!(fit((100, 100), (10000, 10)).3, 1);
    }
}

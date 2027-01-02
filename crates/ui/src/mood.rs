//! Which words a pane wears in the light: black ones on light glass over what is bright, white ones on clear glass over
//! what is dark. Every pane decides by itself, by what lies behind it, and turns softly when that changes.

use crate::ink::Ink;
use crate::touch::Id;
use render::glass::geometry::Rect;
use render::glass::{Gauge, recipe};
use std::cell::RefCell;

/// It turns dark below the first and light again above the second: nothing flickers in between.
const TURNS: [f32; 2] = [0.36, 0.43];
/// How long it takes to turn, in seconds.
const LASTS: f32 = 0.28;

#[derive(Clone, Copy)]
struct Mood {
    who: Id,
    over: bool,
    /// From light, 0, to dark, 1.
    t: f32,
    seen: u32,
}

#[derive(Default)]
pub struct Moods {
    pub(crate) gauge: RefCell<Gauge>,
    known: Vec<Mood>,
    round: u32,
}

/// How bright it comes through the glass that was chosen.
fn dyed(light: f32) -> f32 {
    let glass = recipe::chosen();
    let [r, g, b] = glass.tint.map(|c| f32::from(c) / 255.0);
    light + (0.2126 * r + 0.7152 * g + 0.0722 * b - light) * f32::from(glass.amount) / 100.0
}

fn turned(was: bool, light: f32) -> bool {
    light < TURNS[usize::from(was)]
}

impl Moods {
    /// A new frame: who was not drawn in the last ones is forgotten.
    pub(crate) fn round(&mut self) {
        self.round = self.round.wrapping_add(1);
        let now = self.round;
        self.known.retain(|m| now.wrapping_sub(m.seen) < 4);
    }

    pub(crate) fn knows(&self, who: Id) -> bool {
        self.known.iter().any(|m| m.who == who)
    }

    /// The ink of `who` at `r`, in pixels, and whether it still turns.
    pub(crate) fn ink(&mut self, who: Id, r: Rect, dt: f32, still: bool) -> (Ink, bool) {
        let light = self.gauge.borrow().over(r).map(dyed);
        let now = self.round;
        let m = match self.known.iter_mut().position(|m| m.who == who) {
            Some(i) => &mut self.known[i],
            None => {
                let over = light.is_some_and(|l| l < (TURNS[0] + TURNS[1]) / 2.0);
                self.known.push(Mood { who, over, t: f32::from(over), seen: now });
                self.known.last_mut().expect("it was just put there")
            }
        };
        if let Some(l) = light {
            m.over = turned(m.over, l);
        }
        let to = f32::from(m.over);
        // Several parts of one pane may ask in one frame: it moves on once.
        if std::mem::replace(&mut m.seen, now) != now {
            let step = if still { 1.0 } else { dt / LASTS };
            m.t += (to - m.t).clamp(-step, step);
        }
        (Ink::between(m.t * m.t * (3.0 - 2.0 * m.t)), m.t != to)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_does_not_flicker() {
        assert!(turned(false, 0.3) && !turned(false, 0.4) && turned(true, 0.4) && !turned(true, 0.6));
    }

    #[test]
    fn a_pane_turns_softly_and_once_a_frame() {
        let mut m = Moods::default();
        m.round();
        let r = Rect::new(0.0, 0.0, 10.0, 10.0);
        let (ink, moving) = m.ink(crate::touch::id(1), r, 0.01, false);
        assert!(ink == Ink::of(false) && !moving);
        m.known[0].over = true;
        m.round();
        let (_, moving) = m.ink(crate::touch::id(1), r, 0.1, false);
        let t = m.known[0].t;
        m.ink(crate::touch::id(1), r, 0.1, false);
        assert!(moving && t > 0.0 && t < 1.0 && m.known[0].t == t);
        m.round();
        assert!(!m.ink(crate::touch::id(1), r, 0.1, true).1);
        (0..5).for_each(|_| m.round());
        assert!(!m.knows(crate::touch::id(1)));
    }
}

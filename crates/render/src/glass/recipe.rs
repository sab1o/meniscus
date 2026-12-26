//! What the glass is made of. The numbers follow UiUi's regular glass (MIT,
//! https://github.com/ktiays/UiUi), as Fluent Player uses them.

use std::sync::atomic::{AtomicU32, Ordering};

/// How clear the user wants the glass, in hundredths: 0 is frosted, 50 as it is made, 100 all but bare.
static CLARITY: AtomicU32 = AtomicU32::new(50);

pub fn set_clarity(percent: u32) {
    CLARITY.store(percent.min(100), Ordering::Relaxed);
}

/// What it was set to: a picture of glass that is kept is good for this only.
pub fn percent() -> u32 {
    CLARITY.load(Ordering::Relaxed)
}

/// From -1, frosted, over 0 to 1, clear.
fn clarity() -> f32 {
    percent() as f32 / 50.0 - 1.0
}

/// What stands on the glass, and with it how bright the glass may be.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
    /// White words, in the dark.
    Dark,
    /// White words, in the light: bright and full of the colours behind it.
    Light,
    /// Black words, over a white page.
    Page,
}

impl From<bool> for Tone {
    fn from(dark: bool) -> Self {
        if dark { Self::Dark } else { Self::Page }
    }
}

/// What light glass is over white, where it has no colour to take: silver, a touch cool. The colours come from
/// behind it.
const SKY: [f32; 3] = [0.46, 0.54, 0.65];

const fn sky(a: f32) -> [f32; 4] {
    [SKY[0], SKY[1], SKY[2], a]
}

/// Lengths are in DIPs.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Recipe {
    /// How far the rim bends what is behind (negative: toward the middle), the bevel's height, the
    /// blur's radius, the rim's light.
    pub refraction: [f32; 4],
    /// Black point, white point, saturation, brightest luminance let through.
    ///
    /// Light glass lifts the black point high so that black words read on anything. That squeezes the
    /// colours by as much, so its saturation is high to give them back: lifted, not greyed.
    pub face: [f32; 4],
    /// Straight colour laid over the face.
    pub fill: [f32; 4],
    /// The shadow's opacity, radius and drop.
    pub shadow: [f32; 3],
}

fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

impl Recipe {
    /// Regular glass for a pane whose shorter side is `shorter`: a small control is clearer than a
    /// large sheet, which carries text.
    pub fn regular(shorter: f32, tone: impl Into<Tone>) -> Self {
        Self::made(shorter, tone.into()).misted(clarity())
    }

    /// The same glass with more or less mist in it.
    fn misted(self, k: f32) -> Self {
        let by = |v: f32, frosted: f32, clear: f32| if k < 0.0 { v * (1.0 + (frosted - 1.0) * -k) } else { v * (1.0 + (clear - 1.0) * k) };
        let (mut to, [r, g, b, a]) = (self, self.fill);
        to.refraction[2] = by(self.refraction[2], 1.9, 0.25);
        to.fill = [r, g, b, by(a, 2.4, 0.4).min(0.85)];
        to
    }

    fn made(shorter: f32, tone: Tone) -> Self {
        let dark = tone == Tone::Dark;
        let m = shorter.max(0.0);
        let t = ((m - 64.0) / 96.0).clamp(0.0, 1.0);
        Self {
            refraction: [-(m / 2.0).min(60.0), (m / 4.0).min(20.0), lerp(5.0, 16.0, t), 0.3],
            face: match tone {
                Tone::Dark => [0.125, 1.125, 1.3, (0.6 * (1.0 - t)).max(0.35)],
                Tone::Light => [0.16, 1.05, 1.32, 0.57],
                Tone::Page => [0.63, 1.03, 2.6, 2.0],
            },
            fill: match tone {
                Tone::Dark => [0.11, 0.11, 0.12, 0.18 + 0.2 * t],
                Tone::Light => sky(0.16 + 0.12 * t),
                Tone::Page => [1.0, 1.0, 1.0, 0.2 + 0.3 * t],
            },
            shadow: [lerp(0.10, if dark { 0.5 } else { 0.22 }, t), lerp(6.0, 24.0, t), lerp(2.0, 8.0, t)],
        }
    }

    /// Glass that carries icons, as the dock does: a touch lighter than what is behind it, whose
    /// colours come through. `words`: text stands on it too, so bright places are held down more.
    pub fn bright(shorter: f32, tone: impl Into<Tone>, words: bool) -> Self {
        Self::button(shorter, tone.into(), words, clarity())
    }

    fn button(shorter: f32, tone: Tone, words: bool, k: f32) -> Self {
        let made = Self::made(shorter, tone);
        let of = |blur: f32, face: [f32; 4], fill: [f32; 4]| {
            let [bend, high, soft, rim] = made.refraction;
            Self { refraction: [bend, high, soft * blur, if tone == Tone::Page { rim } else { 0.36 }], face, fill, ..made }
        };
        // As much light as leaves the words on it readable.
        let most = |v: f32| if words { v.min(0.56) } else { v };
        let [frosted, own, clear] = match tone {
            Tone::Dark => [of(3.0, [0.07, 1.0, 1.35, 0.42], [0.1, 0.1, 0.12, 0.5]), of(1.0, [0.04, 1.06, 1.35, most(0.66)], [1.0, 1.0, 1.0, 0.05]), of(0.1, [0.01, 1.0, 1.1, most(0.85)], [1.0, 1.0, 1.0, 0.0])],
            Tone::Light => [of(3.0, [0.2, 1.0, 2.0, most(0.7)], sky(0.42)), of(1.0, [0.17, 1.12, 1.36, most(0.8)], sky(0.1)), of(0.1, [0.09, 1.08, 1.3, most(0.88)], sky(0.03))],
            Tone::Page => [of(3.0, [0.76, 0.98, 5.0, 2.0], [1.0, 1.0, 1.0, 0.4]), of(1.0, [0.63, 0.98, 2.8, 2.0], [1.0, 1.0, 1.0, 0.1]), of(0.1, [0.52, 0.99, 2.0, 2.0], [1.0, 1.0, 1.0, 0.03])],
        };
        own.toward(if k < 0.0 { frosted } else { clear }, k.abs())
    }

    /// A small pane with a name on it, over anything: light enough to stand out on black.
    pub fn hint(tone: impl Into<Tone>) -> Self {
        let tone = tone.into();
        let (face, fill) = match tone {
            Tone::Dark => ([0.12, 1.05, 1.6, 0.4], [1.0, 1.0, 1.0, 0.1]),
            Tone::Light => ([0.16, 1.05, 1.6, 0.56], sky(0.2)),
            Tone::Page => ([0.6, 1.0, 2.8, 2.0], [1.0, 1.0, 1.0, 0.25]),
        };
        Self {
            refraction: [-14.0, 9.0, 7.0, 0.38],
            face,
            fill,
            shadow: [if tone == Tone::Dark { 0.24 } else { 0.14 }, 12.0, 3.0],
        }
        .misted(clarity().min(0.0))
    }

    /// A small round button that lies on another one: as clear as the drop of a row of buttons, with a bright
    /// rim, and dark enough in its middle for a white sign on anything.
    pub fn bead(shorter: f32, tone: impl Into<Tone>) -> Self {
        let (face, fill, shade) = match tone.into() {
            Tone::Dark => ([0.1, 1.05, 1.35, 0.54], [1.0, 1.0, 1.0, 0.08], 0.34),
            Tone::Light => ([0.16, 1.0, 1.4, 0.56], sky(0.14), 0.22),
            Tone::Page => ([0.6, 1.0, 2.8, 2.0], [1.0, 1.0, 1.0, 0.2], 0.16),
        };
        Self { refraction: [shorter * -0.28, shorter * 0.28, 0.4, 0.56], face, fill, shadow: [shade, 6.0, 2.0] }
    }

    /// The drop that follows the pointer along a row of buttons, with a tint of its own.
    pub fn drop(shorter: f32, tint: [f32; 4]) -> Self {
        Self { refraction: [shorter * -0.3, shorter * 0.26, 0.0, 0.34], face: [0.0, 1.05, 1.2, 9.0], fill: tint, shadow: [0.16, 5.0, 1.5] }
    }

    /// Glass for a large panel of our own surfaces: what is behind stays easy to make out in its
    /// colours, and the rim bends it widely. Bright places are held down so that text reads on it.
    pub fn panel(tone: impl Into<Tone>) -> Self {
        Self::sheet(tone.into(), clarity())
    }

    /// The glass of a panel for a small pill with a word or two on it, over anything. The wide bend of a panel would
    /// fold all of a pill over itself, and leave a dark smear across it where light and dark meet below.
    pub fn pill(shorter: f32, tone: impl Into<Tone>) -> Self {
        let tone = tone.into();
        let own = Self::hint(tone);
        let bend = (shorter * 0.3).min(16.0);
        Self { refraction: [-bend, (shorter * 0.24).min(12.0), 9.0, own.refraction[3]], shadow: [if tone == Tone::Dark { 0.26 } else { 0.14 }, 10.0, 3.0], ..own }
    }

    fn sheet(tone: Tone, k: f32) -> Self {
        let of = |blur: f32, face: [f32; 4], fill: [f32; 4]| Self { refraction: [-64.0, 30.0, blur, 0.42], face, fill, shadow: [if tone == Tone::Dark { 0.36 } else { 0.2 }, 26.0, 9.0] };
        let [frosted, own, clear] = match tone {
            Tone::Dark => [of(22.0, [0.07, 1.0, 1.4, 0.38], [0.08, 0.09, 0.11, 0.5]), of(8.0, [0.04, 1.0, 1.25, 0.445], [0.5, 0.5, 0.55, 0.06]), of(1.5, [0.02, 1.0, 1.15, 0.53], [1.0, 1.0, 1.0, 0.0])],
            Tone::Light => [of(22.0, [0.2, 1.0, 1.9, 0.56], sky(0.46)), of(8.0, [0.15, 1.05, 1.3, 0.57], sky(0.16)), of(1.5, [0.08, 1.03, 1.2, 0.6], sky(0.05))],
            Tone::Page => [of(22.0, [0.76, 0.97, 5.0, 2.0], [1.0, 1.0, 1.0, 0.4]), of(8.0, [0.65, 0.95, 3.0, 2.0], [1.0, 1.0, 1.0, 0.12]), of(1.5, [0.55, 0.96, 2.3, 2.0], [1.0, 1.0, 1.0, 0.06])],
        };
        own.toward(if k < 0.0 { frosted } else { clear }, k.abs())
    }

    /// What a solid thumb turns into in the hand: clear, and bending strongly at its edge. `shorter` is
    /// its shorter side, `lift` how far it left the ground.
    pub fn lens(shorter: f32, tone: impl Into<Tone>, lift: f32) -> Self {
        let dark = tone.into() == Tone::Dark;
        Self {
            refraction: [(shorter * -0.32).max(-60.0) * lift, (shorter * 0.24).min(20.0), 0.0, 0.5 * lift],
            face: [0.02 * lift, 1.0 + 0.1 * lift, 1.0 + 0.15 * lift, 1.0],
            fill: [0.0; 4],
            shadow: [lift * if dark { 0.34 } else { 0.18 }, 7.0, 2.5],
        }
    }

    /// The clear lens a selection becomes: what lies beneath looks a little further away.
    pub fn clear(lift: f32) -> Self {
        Self { refraction: [4.5 * lift, -14.0, 0.0, 0.075 * lift], face: [0.0, 1.0, 1.0, 9.0], fill: [0.0; 4], shadow: [0.2 * lift, 3.0, 0.5] }
    }

    /// No glass at all: what a bare picture turns out of, and back into.
    pub const NONE: Self = Self { refraction: [0.0, 1.0, 0.0, 0.0], face: [0.0, 1.0, 1.0, 9.0], fill: [0.0; 4], shadow: [0.0, 1.0, 0.0] };

    /// The recipe part way to another one.
    pub fn toward(self, to: Self, t: f32) -> Self {
        fn mix<const N: usize>(a: [f32; N], b: [f32; N], t: f32) -> [f32; N] {
            std::array::from_fn(|i| lerp(a[i], b[i], t))
        }
        Self {
            refraction: mix(self.refraction, to.refraction, t),
            face: mix(self.face, to.face, t),
            fill: mix(self.fill, to.fill, t),
            shadow: mix(self.shadow, to.shadow, t),
        }
    }

    /// How far outside its outline the glass draws.
    pub fn reach(&self) -> f32 {
        self.shadow[1] * 1.8 + self.shadow[2]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The darkest and the brightest a neutral backdrop can come out of the face, as `glass.hlsl`
    /// computes it.
    fn through(r: &Recipe, behind: f32) -> f32 {
        let v = (r.face[0] + behind * (r.face[1] - r.face[0])).clamp(0.0, 1.0);
        let knee = r.face[3] * 0.72;
        let v = if v > knee { knee + (r.face[3] - knee) * (1.0 - (-(v - knee) / (r.face[3] - knee)).exp()) } else { v };
        let fill = 0.2126 * r.fill[0] + 0.7152 * r.fill[1] + 0.0722 * r.fill[2];
        v + (fill - v) * r.fill[3]
    }

    fn contrast(a: f32, b: f32) -> f32 {
        let linear = |c: f32| if c <= 0.040_45 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) };
        let (a, b) = (linear(a) + 0.05, linear(b) + 0.05);
        a.max(b) / a.min(b)
    }

    #[test]
    fn a_menu_stays_readable_over_black_and_over_white() {
        for behind in [0.0, 0.25, 0.5, 0.75, 1.0] {
            for glass in [|t: Tone| Recipe::regular(260.0, t), |t| Recipe::panel(t), |t| Recipe::hint(t)] {
                let dark = contrast(1.0, through(&glass(Tone::Dark), behind));
                assert!(dark >= 4.5, "white text over {behind}: {dark:.1}");
                let page = contrast(0.0, through(&glass(Tone::Page), behind));
                assert!(page >= 4.5, "black text over {behind}: {page:.1}");
                // As Apple has it: bright glass takes large or bold white words.
                let light = contrast(1.0, through(&glass(Tone::Light), behind));
                assert!(light >= if behind > 0.4 { 3.2 } else { 4.5 }, "white text in the light over {behind}: {light:.1}");
            }
        }
    }

    /// The sign on a small round button reads whatever the button lies on.
    #[test]
    fn a_sign_on_a_bead_reads_over_anything() {
        for behind in [0.0, 0.25, 0.5, 0.75, 1.0] {
            for (tone, ink) in [(Tone::Dark, 1.0), (Tone::Light, 1.0), (Tone::Page, 0.0)] {
                let seen = contrast(ink, through(&Recipe::bead(24.0, tone), behind));
                assert!(seen >= 3.0, "{tone:?} over {behind}: {seen:.1}");
            }
        }
    }

    /// Light glass is bright over anything, and what is behind keeps its colour on the way through.
    #[test]
    fn light_glass_lifts_and_keeps_colour() {
        for r in [Recipe::panel(Tone::Page), Recipe::bright(48.0, Tone::Page, true), Recipe::regular(40.0, Tone::Page), Recipe::hint(Tone::Page)] {
            assert!(through(&r, 0.0) >= 0.6, "over black: {}", through(&r, 0.0));
            // How much of the difference between two channels is left, short of clipping.
            let left = r.face[2] * (r.face[1] - r.face[0]) * (1.0 - r.fill[3]);
            assert!(left >= 0.65, "colour left: {left:.2}");
        }
    }

    /// In the light it is the brighter one over anything, and more colourful.
    #[test]
    fn light_glass_is_brighter_than_dark_glass() {
        for behind in [0.0, 0.25, 0.5, 0.75, 1.0] {
            for glass in [|t: Tone| Recipe::regular(260.0, t), |t| Recipe::panel(t), |t| Recipe::bright(56.0, t, false)] {
                let (light, dark) = (glass(Tone::Light), glass(Tone::Dark));
                assert!(light.face[2] > dark.face[2]);
                let (light, dark) = (through(&light, behind), through(&dark, behind));
                assert!(light > dark + 0.03, "over {behind}: {light:.2} {dark:.2}");
            }
        }
    }

    /// At the clear end large and bold words still read; elsewhere all do.
    #[test]
    fn words_stay_readable_on_glass_of_any_clarity() {
        for k in [-1.0, -0.5, 0.0, 0.5, 1.0] {
            for behind in [0.0, 0.25, 0.5, 0.75, 1.0] {
                let least = if k > 0.0 { 3.4 } else { 4.5 };
                let (dark, light) = (contrast(1.0, through(&Recipe::sheet(Tone::Dark, k), behind)), contrast(0.0, through(&Recipe::sheet(Tone::Page, k), behind)));
                assert!(dark >= least && light >= least, "clarity {k} over {behind}: {dark:.1} {light:.1}");
                // The clock stands on such a pane.
                let (dark, light) = (contrast(1.0, through(&Recipe::button(40.0, Tone::Dark, true, k), behind)), contrast(0.0, through(&Recipe::button(40.0, Tone::Page, true, k), behind)));
                assert!(dark >= 2.9 && light >= 2.9, "a button, clarity {k} over {behind}: {dark:.1} {light:.1}");
                for glass in [Recipe::sheet(Tone::Light, k), Recipe::button(40.0, Tone::Light, true, k)] {
                    let white = contrast(1.0, through(&glass, behind));
                    assert!(white >= 2.9, "in the light, clarity {k} over {behind}: {white:.1}");
                }
            }
        }
    }

    #[test]
    fn a_recipe_turns_into_another_one() {
        let (a, b) = (Recipe::regular(300.0, true), Recipe::regular(40.0, true));
        assert_eq!(a.toward(b, 0.0), a);
        assert!((a.toward(b, 1.0).refraction[2] - b.refraction[2]).abs() < 1e-4);
    }
}

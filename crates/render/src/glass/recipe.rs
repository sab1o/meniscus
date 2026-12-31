//! What the glass is made of.

use std::sync::atomic::{AtomicU32, Ordering};

/// How clear the user wants the glass, in hundredths: 0 is frosted, 50 as it is made, 100 clear.
static CLARITY: AtomicU32 = AtomicU32::new(50);

/// All that the user can change about the glass, to tell whether a picture of it is still right.
pub fn appearance() -> (u32, u32, u32) {
    (percent(), BLUR.load(Ordering::Relaxed), BEND.load(Ordering::Relaxed))
}

/// How soft and how bent what is behind it shows, in hundredths: 50 as it is made.
static BLUR: AtomicU32 = AtomicU32::new(50);
static BEND: AtomicU32 = AtomicU32::new(50);

pub fn optics(blur: u32, bend: u32) {
    BLUR.store(blur.min(100), Ordering::Relaxed);
    BEND.store(bend.min(100), Ordering::Relaxed);
}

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
    /// Black words, in the light.
    Page,
}

impl From<bool> for Tone {
    fn from(dark: bool) -> Self {
        if dark { Self::Dark } else { Self::Page }
    }
}

/// Lengths are in DIPs.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Recipe {
    /// How strongly the rim bends what is behind it, and how high its bevel is at most.
    pub refraction: f32,
    pub depth: f32,
    /// How soft what is behind it gets.
    pub frost: f32,
    /// How much it holds what is behind it down, or up, for the words on it.
    pub veil: f32,
    /// From light glass, 0, to dark, 1.
    pub shade: f32,
    /// How much of it is an even colour.
    pub solid: f32,
    /// The light on its rim.
    pub shine: f32,
    pub shadow: f32,
    /// A clear lens in place of glass, and how far it is lifted; then its height decides over the bend.
    pub lens: f32,
    pub thumb: Thumb,
    /// A colour in the lens.
    pub tint: [f32; 4],
}

/// What it is that turns into a lens in the hand.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Thumb {
    Switch,
    Slider,
    /// The mark behind one of several words or buttons.
    #[default]
    Mark,
}

fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

impl Recipe {
    /// `veil`: 0 is clear, 1 regular glass. `solid`: 1 is no glass any more.
    fn made(tone: Tone, veil: f32, solid: f32, frost: f32) -> Self {
        Self {
            refraction: BEND.load(Ordering::Relaxed) as f32 / 50.0,
            depth: 20.0,
            frost: (frost * BLUR.load(Ordering::Relaxed) as f32 / 50.0).min(32.0),
            veil,
            shade: f32::from(tone == Tone::Dark),
            solid,
            shine: 1.0,
            shadow: 0.5,
            lens: 0.0,
            thumb: Thumb::Mark,
            tint: [0.0; 4],
        }
    }

    /// How soft frosted, regular and clear glass are.
    const SOFT: [f32; 3] = [20.0, 5.5, 1.0];
    /// How much of frosted glass is an even colour: enough to calm it, and what is behind still shows.
    const MILK: f32 = 0.3;
    /// How much clear glass still holds what is behind it down: large words read on it.
    const BARE: f32 = 0.8;

    /// The same as clear as the user wants it: `k` from -1 to 1. What words need on a small pane stays.
    fn cleared(tone: Tone, solid: f32, k: f32) -> Self {
        let [frosted, regular, clear] = Self::SOFT;
        if k < 0.0 { Self::made(tone, 1.0, lerp(solid, solid.max(Self::MILK), -k), lerp(regular, frosted, -k)) } else { Self::made(tone, lerp(1.0, Self::BARE, k), solid, lerp(regular, clear, k)) }
    }

    /// Glass of a panel, a menu, a bar, a window: the larger it is, the calmer.
    pub fn panel(tone: impl Into<Tone>) -> Self {
        Self::cleared(tone.into(), 0.0, clarity())
    }

    /// How even a small pane is for small words on it.
    const WORDS: f32 = 0.13;

    /// A small pane with a name on it, over anything.
    pub fn hint(tone: impl Into<Tone>) -> Self {
        let tone = tone.into();
        Self::cleared(tone, Self::WORDS, clarity().min(0.0))
    }

    /// A round button: clearer than what it lies on, but good for a white sign on anything.
    pub fn control(tone: impl Into<Tone>) -> Self {
        let tone = tone.into();
        Self::made(tone, 0.75, 0.0, 3.5)
    }

    /// What a solid thumb turns into in the hand: clear, and bending strongly at its edge. `lift`: how far it left
    /// the ground.
    pub fn lens(tone: impl Into<Tone>, thumb: Thumb, lift: f32) -> Self {
        // The ground is soft in it at first.
        let frost = if thumb == Thumb::Mark { 0.0 } else { 6.0 * (1.0 - lift).max(0.0) };
        Self { lens: lift, thumb, ..Self::made(tone.into(), 0.0, 0.0, frost) }
    }

    /// How far outside itself a thumb takes in what it shows at its rim.
    pub fn around(&self) -> f32 {
        match self.thumb {
            Thumb::Switch => 50.0 - 41.0 * self.lens,
            Thumb::Slider => 0.0,
            Thumb::Mark => 9.0 * self.lens,
        }
    }

    /// No glass at all: what a bare picture turns out of, and back into.
    pub const NONE: Self = Self { refraction: 0.0, shine: 0.0, shadow: 0.0, depth: 20.0, frost: 0.0, veil: 0.0, shade: 1.0, solid: 0.0, lens: 0.0, thumb: Thumb::Mark, tint: [0.0; 4] };

    /// The recipe part way to another one.
    pub fn toward(self, to: Self, t: f32) -> Self {
        let of = |part: fn(&Self) -> f32| lerp(part(&self), part(&to), t);
        Self {
            refraction: of(|r| r.refraction),
            depth: of(|r| r.depth),
            frost: of(|r| r.frost),
            veil: of(|r| r.veil),
            shade: of(|r| r.shade),
            solid: of(|r| r.solid),
            shine: of(|r| r.shine),
            shadow: of(|r| r.shadow),
            lens: of(|r| r.lens),
            thumb: to.thumb,
            tint: std::array::from_fn(|i| lerp(self.tint[i], to.tint[i], t)),
        }
    }

    /// The bevel of a pane whose shorter side is `short`, and how far it bends.
    pub fn bevel(&self, short: f32) -> [f32; 2] {
        if self.lens > 0.0 {
            let [bevel, bend] = if self.thumb == Thumb::Mark { [0.1, 0.15] } else { [0.18, 0.3] };
            return [bevel * short * self.lens, bend * short * self.refraction * self.lens];
        }
        [(short * lerp(0.36, 0.25, self.veil)).min(self.depth).max(0.5), self.refraction * (short * lerp(0.65, 0.5, self.veil)).min(self.depth * 3.0)]
    }

    /// How far outside its outline the glass draws.
    pub fn reach(&self, short: f32) -> f32 {
        if self.shadow <= 0.0 { 3.0 } else { lerp(17.0, 54.0, bulk(short)) }
    }
}

/// From a small control, 0, to a large sheet, 1.
fn bulk(short: f32) -> f32 {
    ((short - 64.0) / 96.0).clamp(0.0, 1.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What a neutral backdrop comes out as in the middle of a pane, as `glass.hlsl` computes it.
    fn through(r: &Recipe, short: f32, behind: f32) -> f32 {
        let (bulk, veil, shade) = (bulk(short), r.veil, r.shade);
        let slope = lerp(0.955, lerp(0.504, 1.0 - 0.73 * behind, shade), veil);
        let v = 0.125 + 0.395 * (1.0 - shade) * veil + behind * slope;
        let v = v + bulk * veil * lerp(0.03 - 0.032 * behind, -0.009, shade);
        lerp(v, lerp(1.0, 0.096, shade), r.solid).clamp(0.0, 1.0)
    }

    fn contrast(a: f32, b: f32) -> f32 {
        let linear = |c: f32| if c <= 0.040_45 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) };
        let (a, b) = (linear(a) + 0.05, linear(b) + 0.05);
        a.max(b) / a.min(b)
    }

    #[test]
    fn a_menu_stays_readable_over_black_and_over_white() {
        for behind in [0.0, 0.25, 0.5, 0.75, 1.0] {
            for (glass, short) in [((|t: Tone| Recipe::panel(t)) as fn(Tone) -> Recipe, 260.0), (|t| Recipe::hint(t), 30.0)] {
                let dark = contrast(1.0, through(&glass(Tone::Dark), short, behind));
                assert!(dark >= 4.5, "white text over {behind}: {dark:.1}");
                let page = contrast(0.0, through(&glass(Tone::Page), short, behind));
                assert!(page >= 4.5, "black text over {behind}: {page:.1}");
            }
        }
    }

    /// The sign on a small round button reads whatever the button lies on.
    #[test]
    fn a_sign_on_a_button_reads_over_anything() {
        for behind in [0.0, 0.25, 0.5, 0.75, 1.0] {
            for (tone, ink) in [(Tone::Dark, 1.0), (Tone::Page, 0.0)] {
                let seen = contrast(ink, through(&Recipe::control(tone), 24.0, behind));
                assert!(seen >= 3.0, "{tone:?} over {behind}: {seen:.1}");
            }
        }
    }

    /// Light glass is bright over anything, and what is behind keeps its colour on the way through.
    #[test]
    fn light_glass_lifts_and_keeps_colour() {
        for (r, short) in [(Recipe::panel(Tone::Page), 260.0), (Recipe::panel(Tone::Page), 48.0), (Recipe::hint(Tone::Page), 30.0)] {
            assert!(through(&r, short, 0.0) >= 0.5, "over black: {}", through(&r, short, 0.0));
            // How much of the difference between two channels is left, short of clipping.
            let left = 0.96 * (1.0 - r.solid);
            assert!(left >= 0.65, "colour left: {left:.2}");
        }
    }

    /// At the clear end large and bold words still read; elsewhere all do.
    #[test]
    fn words_stay_readable_on_glass_of_any_clarity() {
        for k in [-1.0, -0.5, 0.0, 0.5, 1.0] {
            for behind in [0.0, 0.25, 0.5, 0.75, 1.0] {
                let least = if k > 0.0 { 3.4 } else { 4.5 };
                let (dark, light) = (contrast(1.0, through(&Recipe::cleared(Tone::Dark, 0.0, k), 260.0, behind)), contrast(0.0, through(&Recipe::cleared(Tone::Page, 0.0, k), 260.0, behind)));
                assert!(dark >= least && light >= least, "clarity {k} over {behind}: {dark:.1} {light:.1}");
                // The clock stands on such a pane.
                let (dark, light) = (contrast(1.0, through(&Recipe::cleared(Tone::Dark, 0.0, k), 40.0, behind)), contrast(0.0, through(&Recipe::cleared(Tone::Page, 0.0, k), 40.0, behind)));
                assert!(dark >= 2.9 && light >= 2.9, "a button, clarity {k} over {behind}: {dark:.1} {light:.1}");
            }
        }
    }

    #[test]
    fn a_recipe_turns_into_another_one() {
        let (a, b) = (Recipe::panel(true), Recipe::control(true));
        assert_eq!(a.toward(b, 0.0), a);
        assert!((a.toward(b, 1.0).veil - b.veil).abs() < 1e-4);
    }
}

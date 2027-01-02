//! What the glass is made of. The material and its numbers are those of sklo, MIT, (c) 2026 Pavlo Nekrasov:
//! https://github.com/pavlonekrasov/sklo.

use std::sync::atomic::{AtomicU64, Ordering};

/// The kinds of glass there are to choose from.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Variant {
    #[default]
    Regular,
    Clear,
    Tinted,
}

impl Variant {
    /// In the order they are offered in.
    pub const ALL: [Self; 3] = [Self::Regular, Self::Clear, Self::Tinted];

    pub fn name(self) -> &'static str {
        ["regular", "clear", "tinted"][self as usize]
    }
}

/// All that the user can choose about the glass, in the steps of its sliders.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Glass {
    pub variant: Variant,
    /// How soft what is behind it gets, in half DIPs: 0 to 80.
    pub frost: u8,
    /// How strongly its rim bends that, in fiftieths: 0 to 65.
    pub refraction: u8,
    /// How far a thumb in the hand splits colours at its lip, in fiftieths: 0 to 50.
    pub dispersion: u8,
    /// How wide the curved rim is: 8 to 24, of which 16 is as it is made.
    pub bezel: u8,
    pub tint: [u8; 3],
    /// How much of the tint there is, in hundredths: 0 to 75.
    pub amount: u8,
}

impl Default for Glass {
    fn default() -> Self {
        Self::of(Variant::Regular)
    }
}

impl Glass {
    /// The ends of its sliders: frost, refraction, dispersion, bezel, amount of the tint.
    pub const ENDS: [(u8, u8); 5] = [(0, 80), (0, 65), (0, 50), (8, 24), (0, 75)];

    /// A kind of glass as it comes.
    pub const fn of(variant: Variant) -> Self {
        let (frost, dispersion, tint, amount) = match variant {
            Variant::Regular => (5, 31, [14, 18, 28], 0),
            Variant::Clear => (1, 31, [14, 18, 28], 0),
            Variant::Tinted => (19, 23, [248, 250, 255], 28),
        };
        Self { variant, frost, refraction: 50, dispersion, bezel: 16, tint, amount }
    }

    /// The same of another kind: what a kind decides is as it comes, the rest stays.
    pub fn turned(self, variant: Variant) -> Self {
        Self { refraction: self.refraction, bezel: self.bezel, ..Self::of(variant) }
    }

    fn amounts(&mut self) -> [&mut u8; 5] {
        [&mut self.frost, &mut self.refraction, &mut self.dispersion, &mut self.bezel, &mut self.amount]
    }

    /// Every amount between the ends of its slider.
    pub fn kept_in(mut self) -> Self {
        for (v, (least, most)) in self.amounts().into_iter().zip(Self::ENDS) {
            *v = (*v).clamp(least, most);
        }
        self
    }

    /// All of it in one number, for a message or a static.
    pub const fn packed(self) -> u64 {
        let [r, g, b] = self.tint;
        u64::from_le_bytes([self.frost, self.refraction, self.dispersion, self.bezel | (self.variant as u8) << 5, r, g, b, self.amount])
    }

    pub fn unpacked(v: u64) -> Self {
        let [frost, refraction, dispersion, bezel, r, g, b, amount] = v.to_le_bytes();
        Self { variant: Variant::ALL[(bezel >> 5).min(2) as usize], frost, refraction, dispersion, bezel: bezel & 31, tint: [r, g, b], amount }.kept_in()
    }
}

static CHOSEN: AtomicU64 = AtomicU64::new(Glass::of(Variant::Regular).packed());

pub fn choose(glass: Glass) {
    CHOSEN.store(glass.kept_in().packed(), Ordering::Relaxed);
}

/// What was chosen: a picture of glass that is kept is good for this only.
pub fn chosen() -> Glass {
    Glass::unpacked(CHOSEN.load(Ordering::Relaxed))
}

/// What stands on the glass, and with it how bright the glass may be.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Tone {
    /// White words, in the dark.
    Dark,
    /// Black words, in the light.
    Page,
    /// On the way from black words to white ones in the light, over something dark: how dark the glass is, in 255ths.
    Over(u8),
}

impl Tone {
    /// White words in the light: on glass that keeps some of its light.
    pub const OVER: u8 = 200;

    /// From light glass, 0, to dark, 1.
    pub fn shade(self) -> f32 {
        match self {
            Self::Dark => 1.0,
            Self::Page => 0.0,
            Self::Over(s) => f32::from(s) / 255.0,
        }
    }
}

impl From<bool> for Tone {
    fn from(dark: bool) -> Self {
        if dark { Self::Dark } else { Self::Page }
    }
}

/// Lengths are in DIPs.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Recipe {
    /// How strongly the rim bends what is behind it, and how wide it is for its size: 1 as it is made.
    pub refraction: f32,
    pub bezel: f32,
    /// How soft what is behind it gets.
    pub frost: f32,
    /// How far a thumb splits colours: 1 as it is made.
    pub fringe: f32,
    /// From clear glass, 0, to regular glass, which holds what is behind it down, or up, for the words on it.
    pub regular: f32,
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
    /// A colour in it.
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

/// The gaussian of a blur so many DIPs wide.
fn sigma(blur: f32) -> f32 {
    if blur > 0.0 { 0.57735 * blur + 0.5 } else { 0.0 }
}

impl Recipe {
    fn made(tone: Tone, glass: Glass) -> Self {
        let [r, g, b] = glass.tint.map(|c| f32::from(c) / 255.0);
        Self {
            refraction: f32::from(glass.refraction) / 50.0,
            bezel: f32::from(glass.bezel) / 16.0,
            frost: f32::from(glass.frost) / 2.0,
            fringe: f32::from(glass.dispersion) / 31.0,
            regular: if glass.variant == Variant::Clear { 0.0 } else { 1.0 },
            shade: tone.shade(),
            solid: 0.0,
            shine: 1.0,
            shadow: 1.0,
            lens: 0.0,
            thumb: Thumb::Mark,
            tint: [r, g, b, f32::from(glass.amount) / 100.0],
        }
    }

    /// Glass of a panel, a menu, a bar, a button.
    pub fn panel(tone: impl Into<Tone>) -> Self {
        Self::made(tone.into(), chosen())
    }

    /// The same for a pane whose shorter side is this long: the more there is to read on it, the softer is what lies
    /// behind. A bar stays as clear as it was chosen, no word shines through a menu, and behind a panel there is only
    /// light and colour.
    pub fn sized(tone: impl Into<Tone>, short: f32) -> Self {
        let all = Self::panel(tone);
        let past = |from: f32, to: f32| {
            let t = ((short - from) / (to - from)).clamp(0.0, 1.0);
            t * t * (3.0 - 2.0 * t)
        };
        let more = 12.0 * past(110.0, 190.0) + 6.0 * past(280.0, 360.0);
        Self { frost: all.frost + more * if all.regular > 0.0 { 1.0 } else { 0.4 }, ..all }
    }

    /// The same behind much to read, as a sidebar or a page of its own: at least so soft that nothing behind it can
    /// be read.
    pub fn sheet(tone: impl Into<Tone>) -> Self {
        let all = Self::panel(tone);
        Self { frost: all.frost.max(20.0), solid: 0.4, ..all }
    }

    /// How even a small pane is for small words on it.
    const WORDS: f32 = 0.13;

    /// A small pane with a name on it, over anything.
    pub fn hint(tone: impl Into<Tone>) -> Self {
        Self { solid: Self::WORDS, ..Self::panel(tone) }
    }

    /// What a solid thumb turns into in the hand: clear, and bending strongly at its edge. `lift`: how far it left
    /// the ground.
    pub fn lens(tone: impl Into<Tone>, thumb: Thumb, lift: f32) -> Self {
        // The ground is soft in it at first.
        let frost = if thumb == Thumb::Mark { 0.0 } else { 6.0 * (1.0 - lift).max(0.0) };
        let all = Self::panel(tone);
        Self { lens: lift, thumb, frost, bezel: 1.0, refraction: 1.0, regular: 0.0, tint: [0.0; 4], ..all }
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
    pub const NONE: Self = Self { refraction: 0.0, bezel: 1.0, shine: 0.0, shadow: 0.0, fringe: 0.0, frost: 0.0, regular: 0.0, shade: 1.0, solid: 0.0, lens: 0.0, thumb: Thumb::Mark, tint: [0.0; 4] };

    /// The recipe part way to another one.
    pub fn toward(self, to: Self, t: f32) -> Self {
        let of = |part: fn(&Self) -> f32| lerp(part(&self), part(&to), t);
        Self {
            refraction: of(|r| r.refraction),
            bezel: of(|r| r.bezel),
            frost: of(|r| r.frost),
            fringe: of(|r| r.fringe),
            regular: of(|r| r.regular),
            shade: of(|r| r.shade),
            solid: of(|r| r.solid),
            shine: of(|r| r.shine),
            shadow: of(|r| r.shadow),
            lens: of(|r| r.lens),
            thumb: to.thumb,
            tint: std::array::from_fn(|i| lerp(self.tint[i], to.tint[i], t)),
        }
    }

    /// How wide the curved rim of a pane is whose shorter side is `short`, and how far that pulls the view in: no
    /// further than where the view would fold over itself.
    pub fn bevel(&self, short: f32) -> [f32; 2] {
        if self.lens > 0.0 {
            let [bevel, bend] = if self.thumb == Thumb::Mark { [0.16, 0.2] } else { [0.28, 0.5] };
            return [bevel * short * self.lens, bend * short * self.lens];
        }
        let wide = ((short * 0.34).min(19.0) * self.bezel).min(short * 0.5);
        [wide.max(0.5), ((10.0 + 0.54 * short).min(66.0) * lerp(1.0, 0.64, self.regular) * self.refraction).min(1.638 * wide)]
    }

    /// The blur of the view as it shows in detail and of the frosted one, how much of it is that, and how calm it is: then
    /// nothing glints through it under the words, however small it is.
    pub fn blurs(&self) -> [f32; 4] {
        let share = (self.frost / 4.0 - 1.0).clamp(0.0, 1.0);
        let calm = ((self.frost - 8.0) / 6.0).clamp(0.0, 1.0);
        let (soft, wide) = (sigma(self.frost.min(4.0)), sigma(self.frost));
        [lerp(soft, lerp(soft, lerp(3.0, wide, calm), self.regular), share), wide, share, calm]
    }

    /// How far outside its outline the glass draws.
    pub fn reach(&self, short: f32) -> f32 {
        if self.shadow <= 0.0 { 3.0 } else { lerp(3.0, 54.0, large(short)) }
    }
}

/// From a small control, 0, to a large sheet, 1.
fn large(short: f32) -> f32 {
    ((short - 56.0) / 60.0).clamp(0.0, 1.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What a neutral backdrop comes out as in the middle of a pane, as `glass.hlsl` computes it.
    fn through(r: &Recipe, behind: f32) -> f32 {
        let tint = (0.2126 * r.tint[0] + 0.7152 * r.tint[1] + 0.0722 * r.tint[2], r.tint[3]);
        let veiled = lerp(0.1255 + 0.953 * behind, lerp(0.5216 + 0.484 * behind, 0.1255 + behind * (0.961 - 0.361 * behind), r.shade), r.regular);
        let dyed = lerp(tint.0 * (0.62 + 0.38 * behind), lerp(tint.0 * (0.79 + 0.21 * behind), lerp(tint.0, 0.97, 0.127 * behind), r.shade), r.regular);
        let v = lerp(veiled, dyed, tint.1);
        let scrim = lerp(((0.52 - v) / (0.98 - v).max(0.01)).max(0.0), ((v - 0.44) / (v - 0.06).max(0.01)).max(0.0), r.shade);
        let v = lerp(v, lerp(0.98, 0.062, r.shade), scrim);
        lerp(v, lerp(1.0, 0.096, r.shade), r.solid).clamp(0.0, 1.0)
    }

    fn contrast(a: f32, b: f32) -> f32 {
        let linear = |c: f32| if c <= 0.040_45 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) };
        let (a, b) = (linear(a) + 0.05, linear(b) + 0.05);
        a.max(b) / a.min(b)
    }

    /// Words and signs read on every kind of glass, whatever lies behind it, and so do they on a tint of any strength
    /// that goes with them.
    #[test]
    fn all_glass_stays_readable_over_black_and_over_white() {
        for variant in Variant::ALL {
            for amount in [Glass::of(variant).amount, 40, 75] {
                for (tone, ink, tint) in [(Tone::Dark, 1.0, [14, 18, 28]), (Tone::Page, 0.0, [248, 250, 255])] {
                    let r = Recipe::made(tone, Glass { amount, tint, ..Glass::of(variant) });
                    for behind in [0.0, 0.25, 0.5, 0.75, 1.0] {
                        for r in [r, Recipe { solid: Recipe::WORDS, ..r }] {
                            let seen = contrast(ink, through(&r, behind));
                            assert!(seen >= 4.5, "{variant:?} {amount} {tone:?} over {behind}: {seen:.1}");
                        }
                    }
                }
            }
        }
        // White words in the light, over all that is dark enough for them.
        for variant in Variant::ALL {
            for behind in [0.0, 0.1, 0.25, 0.43] {
                let glass = Glass { tint: [14, 18, 28], ..Glass::of(variant) };
                let seen = contrast(1.0, through(&Recipe::made(Tone::Over(Tone::OVER), glass), behind));
                assert!(seen >= 4.0, "{variant:?} over {behind}: {seen:.1}");
            }
        }
        // The light tint that tinted glass comes with, in the dark.
        for behind in [0.0, 0.5, 1.0] {
            let seen = contrast(1.0, through(&Recipe::made(Tone::Dark, Glass::of(Variant::Tinted)), behind));
            assert!(seen >= 4.5, "{seen:.1}");
        }
    }

    #[test]
    fn a_choice_comes_back_out_of_its_number() {
        for variant in Variant::ALL {
            for glass in [Glass::of(variant), Glass { frost: 80, refraction: 65, dispersion: 50, bezel: 24, tint: [255, 0, 7], amount: 75, variant }] {
                assert_eq!(Glass::unpacked(glass.packed()), glass);
                assert_eq!(glass.kept_in(), glass);
            }
        }
        assert_eq!(Glass::unpacked(u64::MAX).variant, Variant::Tinted);
        let turned = Glass { bezel: 20, frost: 40, ..Glass::default() }.turned(Variant::Clear);
        assert_eq!((turned.bezel, turned.frost), (20, 1));
    }

    /// The view is pulled in at the rim, and never over itself, at any size and with any rim.
    #[test]
    fn the_view_does_not_fold() {
        for bezel in [8, 16, 24] {
            for short in [20.0, 44.0, 60.0, 120.0, 400.0] {
                let [wide, pull] = Recipe::made(Tone::Dark, Glass { bezel, refraction: 65, ..Glass::default() }).bevel(short);
                assert!(wide <= short / 2.0 && pull > 0.0 && pull <= 1.64 * wide, "{short}: {wide} {pull}");
            }
        }
    }

    #[test]
    fn a_recipe_turns_into_another_one() {
        let (a, b) = (Recipe::panel(true), Recipe::panel(false));
        assert_eq!(a.toward(b, 0.0), a);
        assert!((a.toward(b, 1.0).shade - b.shade).abs() < 1e-4);
    }
}

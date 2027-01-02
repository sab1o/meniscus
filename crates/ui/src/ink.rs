//! The colours of our own surfaces, in the dark and in the light: Fluent Player's.

use render::glass::recipe::Tone;
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};

/// Straight red, green, blue and opacity, 0 to 1.
pub type Rgba = [f32; 4];

pub const fn rgb(r: u8, g: u8, b: u8) -> Rgba {
    rgba(r, g, b, 1.0)
}

pub const fn rgba(r: u8, g: u8, b: u8, a: f32) -> Rgba {
    [r as f32 / 255.0, g as f32 / 255.0, b as f32 / 255.0, a]
}

pub const WHITE: Rgba = [1.0; 4];

pub const fn white(a: f32) -> Rgba {
    [1.0, 1.0, 1.0, a]
}

pub const fn black(a: f32) -> Rgba {
    [0.0, 0.0, 0.0, a]
}

/// `c` at a share of its opacity.
pub fn faded(c: Rgba, by: f32) -> Rgba {
    [c[0], c[1], c[2], c[3] * by.clamp(0.0, 1.0)]
}

pub fn mixed(a: Rgba, b: Rgba, t: f32) -> Rgba {
    std::array::from_fn(|i| a[i] + (b[i] - a[i]) * t.clamp(0.0, 1.0))
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ink {
    pub dark: bool,
    /// The glass these colours stand on.
    pub tone: Tone,
    pub text: Rgba,
    pub second: Rgba,
    pub third: Rgba,
    /// The hairline between two rows.
    pub line: Rgba,
    /// A card on glass, and a control's well.
    pub card: Rgba,
    pub fill: Rgba,
    /// The track a level or a choice runs in: a shade into the glass, where a fill stands on it.
    pub groove: Rgba,
    /// The light that a piece of glass on glass catches at its rim.
    pub edge: Rgba,
    /// What is chosen, and what the pointer is on.
    pub pick: Rgba,
    pub hover: Rgba,
    /// The plate behind the row of a list that the pointer is on.
    pub plate: Rgba,
    /// What is chosen of a few, in the track of them all.
    pub thumb: Rgba,
    pub accent: Rgba,
    /// The accent for small words: deeper in the light, where the bright one does not read.
    pub link: Rgba,
    pub green: Rgba,
    pub red: Rgba,
    /// What is on, and what stands on it.
    pub lit: Rgba,
    pub on_lit: Rgba,
    /// Red words, and the wash under them.
    pub warn: Rgba,
    pub warm: Rgba,
    pub yellow: Rgba,
    pub pink: Rgba,
    /// A solid page, its sidebar, a card on it, and the well of a switch.
    pub page: Rgba,
    pub side: Rgba,
    pub well: Rgba,
    pub track: Rgba,
}

/// The colours to choose from for what is active, the first by default: in the dark and in the light.
pub const ACCENTS: [(&str, Rgba, Rgba); 7] = [
    ("Blue", rgb(0, 145, 255), rgb(0, 136, 255)),
    ("Purple", rgb(191, 90, 242), rgb(175, 82, 222)),
    ("Pink", rgb(255, 55, 95), rgb(255, 45, 85)),
    ("Orange", rgb(255, 146, 48), rgb(255, 141, 40)),
    ("Green", rgb(48, 209, 88), rgb(52, 199, 89)),
    ("Teal", rgb(0, 210, 224), rgb(0, 195, 208)),
    ("Graphite", rgb(152, 152, 157), rgb(142, 142, 147)),
];
static ACCENT: AtomicUsize = AtomicUsize::new(0);

/// Chooses one of [`ACCENTS`] for every [`Ink`] made from now on.
pub fn tint(n: usize) {
    ACCENT.store(n.min(ACCENTS.len() - 1), Relaxed);
}

/// The same colour, dark enough for small words on light glass.
fn deepened([r, g, b, a]: Rgba) -> Rgba {
    let linear = |c: f32| ((c + 0.055) / 1.055).powf(2.4);
    let light = |k: f32| 0.2126 * linear(r * k) + 0.7152 * linear(g * k) + 0.0722 * linear(b * k);
    let k = (0..18).map(|n| 1.0 - 0.04 * n as f32).find(|k| light(*k) <= 0.055).unwrap_or(0.32);
    [r * k, g * k, b * k, a]
}

impl Ink {
    pub fn of(dark: bool) -> Self {
        Self::plain(dark).tinted()
    }

    /// The colours on a plain page instead of glass: UIKit's grouped greys.
    pub fn page(dark: bool) -> Self {
        Self::grouped(dark).tinted()
    }

    /// In the light, on glass over something dark: white words, and what is on is white.
    fn over() -> Self {
        let dark = Self::of(true);
        Self { tone: Tone::Over(Tone::OVER), card: white(0.14), fill: white(0.2), groove: black(0.16), edge: white(0.55), lit: WHITE, on_lit: Self::of(false).accent, second: white(0.74), third: white(0.5), ..dark }
    }

    /// The colours in the light from over something bright, 0, to over something dark, 1.
    pub(crate) fn between(t: f32) -> Self {
        if t <= 0.0 {
            return Self::of(false);
        }
        let (a, b) = (Self::of(false), Self::over());
        if t >= 1.0 {
            return b;
        }
        Self {
            dark: t > 0.5,
            tone: Tone::Over((f32::from(Tone::OVER) * t) as u8),
            text: mixed(a.text, b.text, t),
            second: mixed(a.second, b.second, t),
            third: mixed(a.third, b.third, t),
            line: mixed(a.line, b.line, t),
            card: mixed(a.card, b.card, t),
            fill: mixed(a.fill, b.fill, t),
            groove: mixed(a.groove, b.groove, t),
            edge: mixed(a.edge, b.edge, t),
            pick: mixed(a.pick, b.pick, t),
            hover: mixed(a.hover, b.hover, t),
            plate: mixed(a.plate, b.plate, t),
            thumb: mixed(a.thumb, b.thumb, t),
            accent: mixed(a.accent, b.accent, t),
            link: mixed(a.link, b.link, t),
            green: mixed(a.green, b.green, t),
            red: mixed(a.red, b.red, t),
            lit: mixed(a.lit, b.lit, t),
            on_lit: mixed(a.on_lit, b.on_lit, t),
            warn: mixed(a.warn, b.warn, t),
            warm: mixed(a.warm, b.warm, t),
            yellow: mixed(a.yellow, b.yellow, t),
            pink: mixed(a.pink, b.pink, t),
            page: mixed(a.page, b.page, t),
            side: mixed(a.side, b.side, t),
            well: mixed(a.well, b.well, t),
            track: mixed(a.track, b.track, t),
        }
    }

    fn tinted(self) -> Self {
        let (_, dark, light) = ACCENTS[ACCENT.load(Relaxed)];
        let accent = if self.dark { dark } else { light };
        let link = match self.tone {
            Tone::Dark | Tone::Over(_) => accent,
            Tone::Page => deepened(accent),
        };
        let (warn, warm) = match self.tone {
            Tone::Dark | Tone::Over(_) => (mixed(self.red, WHITE, 0.4), faded(self.red, 0.16)),
            // Apple's red for small words on white.
            Tone::Page => (rgb(215, 0, 21), faded(self.red, 0.16)),
        };
        Self { accent, link, lit: accent, on_lit: WHITE, warn, warm, ..self }
    }

    const fn plain(dark: bool) -> Self {
        if dark {
            Self {
                dark,
                tone: Tone::Dark,
                text: WHITE,
                second: rgba(235, 235, 245, 0.68),
                third: rgba(235, 235, 245, 0.4),
                line: white(0.15),
                card: white(0.09),
                fill: white(0.14),
                groove: white(0.1),
                edge: white(0.36),
                pick: white(0.16),
                hover: white(0.07),
                plate: white(0.1),
                thumb: white(0.15),
                accent: rgb(0, 145, 255),
                link: rgb(0, 145, 255),
                green: rgb(48, 209, 88),
                red: rgb(255, 66, 69),
                warn: WHITE,
                warm: WHITE,
                lit: WHITE,
                on_lit: WHITE,
                yellow: rgb(255, 214, 0),
                pink: rgb(255, 55, 95),
                page: rgb(0, 0, 0),
                side: rgb(28, 28, 30),
                well: rgba(235, 235, 245, 0.22),
                track: white(0.2),
            }
        } else {
            Self {
                dark,
                tone: Tone::Page,
                text: rgb(0, 0, 0),
                second: rgba(30, 30, 36, 0.8),
                third: rgba(40, 40, 46, 0.56),
                line: black(0.15),
                card: white(0.36),
                fill: white(0.42),
                groove: black(0.09),
                edge: white(0.95),
                pick: black(0.09),
                hover: black(0.07),
                plate: black(0.105),
                // Glass is never as light as a page: white stands out from it, a shade of grey is lost in what is behind.
                thumb: white(0.72),
                accent: rgb(0, 136, 255),
                link: rgb(0, 136, 255),
                green: rgb(52, 199, 89),
                red: rgb(255, 56, 60),
                warn: WHITE,
                warm: WHITE,
                lit: WHITE,
                on_lit: WHITE,
                yellow: rgb(255, 204, 0),
                pink: rgb(255, 45, 85),
                page: rgb(242, 242, 247),
                side: rgb(251, 251, 253),
                well: black(0.16),
                track: black(0.12),
            }
        }
    }

    const fn grouped(dark: bool) -> Self {
        let on_glass = Self::plain(dark);
        if dark {
            Self {
                second: rgba(235, 235, 245, 0.6),
                third: rgba(235, 235, 245, 0.3),
                line: rgba(84, 84, 88, 0.5),
                card: rgb(28, 28, 30),
                fill: rgba(118, 118, 128, 0.24),
                groove: rgba(118, 118, 128, 0.24),
                pick: rgba(118, 118, 128, 0.22),
                hover: white(0.055),
                thumb: white(0.17),
                edge: white(0.16),
                track: white(0.15),
                ..on_glass
            }
        } else {
            Self {
                well: rgba(60, 60, 67, 0.26),
                second: rgba(60, 60, 67, 0.65),
                third: rgba(60, 60, 67, 0.3),
                line: rgba(60, 60, 67, 0.18),
                card: WHITE,
                fill: rgba(118, 118, 128, 0.12),
                groove: rgba(118, 118, 128, 0.12),
                edge: white(0.0),
                pick: rgba(116, 116, 128, 0.12),
                hover: black(0.035),
                plate: rgba(10, 12, 18, 0.07),
                thumb: black(0.1),
                track: black(0.1),
                ..on_glass
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_warning_reads_on_a_plain_page() {
        let linear = |c: f32| ((c + 0.055) / 1.055).powf(2.4);
        let light = |[r, g, b, _]: Rgba| 0.2126 * linear(r) + 0.7152 * linear(g) + 0.0722 * linear(b);
        for dark in [false, true] {
            let ink = Ink::page(dark);
            let (words, page) = (light(ink.warn) + 0.05, light(ink.page) + 0.05);
            assert!(words.max(page) / words.min(page) >= 4.5, "{dark}");
        }
    }

    /// Small words in the accent read on light glass even where it is darkest, over black.
    #[test]
    fn a_link_reads_in_every_accent() {
        let linear = |c: f32| ((c + 0.055) / 1.055).powf(2.4);
        for (name, _, light) in ACCENTS {
            let [r, g, b, _] = deepened(light);
            let words = 0.2126 * linear(r) + 0.7152 * linear(g) + 0.0722 * linear(b);
            let contrast = (linear(0.69) + 0.05) / (words + 0.05);
            assert!(contrast >= 4.4, "{name}: {contrast:.1}");
        }
    }
}

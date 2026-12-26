//! Where each film was left, and how loud the last one was.

use std::path::PathBuf;

/// The ones left last are kept.
const MOST: usize = 200;
/// A short clip begins at its beginning.
const LONG: f64 = 120.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Loud {
    /// From nothing to one.
    pub volume: f32,
    pub muted: bool,
}

impl Default for Loud {
    fn default() -> Self {
        Self { volume: 1.0, muted: false }
    }
}

fn place() -> Option<PathBuf> {
    Some(crate::boot::home()?.join("films.txt"))
}

/// Where to go on in a film left at `at`. None where its beginning is better: it is short, hardly began, or was over.
pub fn worth(at: f64, long: f64) -> Option<f64> {
    let end = (long * 0.04).clamp(10.0, 240.0);
    (long >= LONG && at >= 10.0 && at < long - end).then_some(at)
}

/// `volume 0.80 heard`
fn loud_in(text: &str) -> Option<Loud> {
    let mut parts = text.lines().next()?.strip_prefix("volume ")?.split(' ');
    let volume = parts.next()?.parse::<f32>().ok().filter(|v| (0.0..=1.0).contains(v))?;
    Some(Loud { volume, muted: parts.next()? == "muted" })
}

/// `754.2 C:\Films\One.mkv`
fn parse(line: &str) -> Option<(f64, &str)> {
    let (at, path) = line.split_once(' ')?;
    Some((at.parse().ok().filter(|a: &f64| a.is_finite() && *a >= 0.0)?, path))
}

fn find(text: &str, film: &str) -> Option<f64> {
    text.lines().filter_map(parse).find(|(_, p)| p.eq_ignore_ascii_case(film)).map(|f| f.0)
}

/// The text with this film first, or without it.
fn with(text: &str, film: &str, at: Option<f64>, loud: Loud) -> String {
    let head = format!("volume {:.2} {}", loud.volume, if loud.muted { "muted" } else { "heard" });
    let first = at.map(|a| format!("{a:.1} {film}"));
    let rest = text.lines().filter(|l| parse(l).is_some_and(|(_, p)| !p.eq_ignore_ascii_case(film)));
    std::iter::once(head.as_str()).chain(first.as_deref().into_iter().chain(rest).take(MOST)).fold(String::new(), |all, l| all + l + "\n")
}

fn text() -> String {
    place().and_then(|p| std::fs::read_to_string(p).ok()).unwrap_or_default()
}

/// Where the film was left, if anywhere, and how loud it is to be.
pub fn of(film: &str) -> (Option<f64>, Loud) {
    let text = text();
    (find(&text, film), loud_in(&text).unwrap_or_default())
}

/// `at`: where it is left, of how much.
pub fn keep(film: &str, (at, long): (f64, f64), loud: Loud) {
    let was = text();
    let now = with(&was, film, worth(at, long), loud);
    if was != now
        && let Some(to) = place()
    {
        let _ = crate::config::write_atomic(&to, now.as_bytes());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_long_film_left_in_its_middle_goes_on() {
        assert_eq!(worth(60.0, 119.0), None, "a clip");
        assert_eq!(worth(5.0, 7200.0), None, "hardly began");
        assert_eq!(worth(3600.0, 7200.0), Some(3600.0));
        assert_eq!(worth(7000.0, 7200.0), None, "the names at the end");
        assert_eq!(worth(100.0, 121.0), Some(100.0));
        assert_eq!(worth(115.0, 121.0), None);
        assert_eq!(worth(f64::NAN, 7200.0), None);
    }

    #[test]
    fn the_ones_left_last_are_kept() {
        let loud = Loud { volume: 0.5, muted: true };
        let mut text = String::new();
        for n in 0..MOST + 20 {
            text = with(&text, &format!(r"C:\Films\{n} a film.mkv"), Some(n as f64 + 0.25), loud);
        }
        assert_eq!(text.lines().count(), MOST + 1);
        assert_eq!(loud_in(&text), Some(loud));
        assert_eq!(find(&text, r"c:\films\219 A FILM.mkv"), Some(219.2));
        assert_eq!(find(&text, r"C:\Films\3 a film.mkv"), None);
        let text = with(&text, r"C:\Films\219 a film.mkv", None, Loud::default());
        assert_eq!(find(&text, r"C:\Films\219 a film.mkv"), None, "seen to its end");
        assert_eq!((text.lines().count(), loud_in(&text)), (MOST, Some(Loud::default())));
    }

    #[test]
    fn nonsense_is_left_out() {
        assert_eq!(loud_in("volume 7 heard"), None);
        assert_eq!(loud_in(""), None);
        assert_eq!(find("volume 1 heard\nnan x\n-1 x\nx\n4 x", "x"), Some(4.0));
    }
}

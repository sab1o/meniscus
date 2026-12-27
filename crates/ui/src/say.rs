//! What Meniscus says, in the language of the user. The code speaks English; [`crate::paint::Paint`] looks every text up
//! here as it lays it out, by the English itself or by the form it was made from, such as `{0} min ago`. What is not known
//! stays as it is. While the language is English nothing is looked up, and no other is ever unpacked.

use crate::paint::Side;
use render::style::{self, LANGUAGES};
use std::borrow::Cow;
use std::collections::HashMap;
use std::io::Read;
use std::sync::OnceLock;
use windows::Win32::Graphics::DirectWrite::*;
use windows_core::Result;

static PACKED: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/languages.bin"));

/// Between a text and what tells it from another one that is written alike.
const WHERE: char = '\u{4}';
/// Between the parts of a line that says several things.
const DOT: &str = "  \u{b7}  ";

/// A text with places for others.
struct Form {
    /// What stands between the places, one more than there are of those.
    parts: Vec<&'static str>,
    holes: Vec<usize>,
    /// Too little of it is its own to know it by, unless there are numbers in its places.
    numbers: bool,
    /// It names a thing of the user's.
    quotes: bool,
    /// Enough of it is its own that a place may be empty.
    long: bool,
    to: &'static str,
}

struct Book {
    whole: HashMap<&'static str, &'static str>,
    forms: Vec<Form>,
}

/// The place in [`LANGUAGES`] of the one in use. 0: English.
pub fn now() -> usize {
    style::language()
}

pub fn code() -> &'static str {
    LANGUAGES[now()].0
}

/// Tells what was laid out in one language from the same in another.
pub(crate) fn mark(tongue: usize) -> u64 {
    (tongue as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15)
}

/// A text in the language in use.
pub fn say(s: &str) -> Cow<'_, str> {
    in_tongue(s, now())
}

/// A text that means one thing here and another one elsewhere.
pub fn with(s: &'static str, means: &str) -> Cow<'static, str> {
    let Some(book) = book(now()) else { return s.into() };
    book.whole.get(format!("{s}{WHERE}{means}").as_str()).or_else(|| book.whole.get(s)).copied().unwrap_or(s).into()
}

pub(crate) fn in_tongue(s: &str, tongue: usize) -> Cow<'_, str> {
    match book(tongue) {
        Some(book) if s.bytes().any(|b| b.is_ascii_alphabetic()) => book.say(s).map_or(Cow::Borrowed(s), Cow::Owned),
        _ => Cow::Borrowed(s),
    }
}

/// Whether the language in use runs from the right. Its windows are mirrored: see [`crate::Ui::mirror`].
pub fn from_the_right() -> bool {
    matches!(code(), "ar" | "fa" | "he" | "ur")
}

/// A letter of one of their scripts.
pub fn runs_from_the_right(c: char) -> bool {
    matches!(c, '\u{590}'..='\u{8ff}' | '\u{fb1d}'..='\u{fdff}' | '\u{fe70}'..='\u{feff}')
}

/// Words that run from the right are laid out so, and stand where the others would.
pub(crate) fn direct(line: &IDWriteTextLayout, s: &str, side: Side) -> Result<()> {
    if !from_the_right() || !s.chars().any(runs_from_the_right) {
        return Ok(());
    }
    // SAFETY: a layout that nobody has drawn yet.
    unsafe {
        line.SetReadingDirection(DWRITE_READING_DIRECTION_RIGHT_TO_LEFT)?;
        line.SetTextAlignment(match side {
            Side::Left => DWRITE_TEXT_ALIGNMENT_TRAILING,
            Side::Middle => DWRITE_TEXT_ALIGNMENT_CENTER,
            Side::Right => DWRITE_TEXT_ALIGNMENT_LEADING,
        })
    }
}

/// Unpacked once, when it is first spoken.
fn book(tongue: usize) -> Option<&'static Book> {
    static BOOKS: [OnceLock<Book>; LANGUAGES.len()] = [const { OnceLock::new() }; LANGUAGES.len()];
    (tongue != 0).then(|| BOOKS[tongue].get_or_init(|| Book::of(tongue)))
}

/// The keys are at 0, where English would be.
fn unpacked(n: usize) -> &'static str {
    let long = |i: usize| u32::from_le_bytes(PACKED[i * 4..i * 4 + 4].try_into().unwrap()) as usize;
    let from = LANGUAGES.len() * 4 + (0..n).map(long).sum::<usize>();
    let mut text = String::new();
    flate2::read::DeflateDecoder::new(&PACKED[from..from + long(n)]).read_to_string(&mut text).expect("packed with the program");
    text.leak()
}

fn letters(s: &str) -> usize {
    s.chars().filter(|c| c.is_alphabetic()).count()
}

fn digits(s: &str) -> bool {
    s.bytes().any(|b| b.is_ascii_digit())
}

/// What stands around the places of a text, and their numbers.
fn cut(s: &str) -> (Vec<&str>, Vec<usize>) {
    let (mut parts, mut holes, mut rest) = (Vec::new(), Vec::new(), s);
    let mut from = 0;
    while let Some(at) = rest[from..].find('{').map(|i| i + from) {
        let hole = rest[at + 1..].find('}').and_then(|n| Some((rest[at + 1..at + 1 + n].parse().ok()?, at + n + 2)));
        let Some((hole, end)) = hole else {
            from = at + 1;
            continue;
        };
        parts.push(&rest[..at]);
        holes.push(hole);
        (rest, from) = (&rest[end..], 0);
    }
    parts.push(rest);
    (parts, holes)
}

impl Book {
    fn of(tongue: usize) -> Self {
        let mut whole: HashMap<_, _> = unpacked(0).split('\0').zip(unpacked(tongue).split('\0')).collect();
        // The lines of a text are also drawn one by one.
        let lines: Vec<_> = whole.iter().filter(|w| w.0.lines().count() == w.1.lines().count()).flat_map(|w| w.0.lines().zip(w.1.lines())).collect();
        for (from, to) in lines {
            whole.entry(from).or_insert(to);
        }
        let mut forms: Vec<Form> = whole
            .iter()
            .filter_map(|(from, to)| {
                let (parts, holes) = cut(from);
                let own: usize = parts.iter().map(|p| letters(p)).sum();
                let quotes = from.contains('\u{201c}');
                let numbers = !quotes && !from.contains('(') && if parts[0].is_empty() { own < 9 } else { own < 5 && !parts[0].starts_with(char::is_uppercase) };
                (!holes.is_empty()).then_some(Form { parts, holes, numbers, quotes, long: own > 40, to })
            })
            .collect();
        // What says the most of its own comes first.
        forms.sort_by_key(|f| (std::cmp::Reverse(f.parts.iter().map(|p| p.len()).sum::<usize>()), f.to));
        Self { whole, forms }
    }

    fn say(&self, s: &str) -> Option<String> {
        if let Some(to) = self.whole.get(s) {
            return Some(to.to_string());
        }
        for f in &self.forms {
            let Some(held) = f.held(s) else { continue };
            let radio = f.parts[0] == "Turn ";
            let (between, holes) = cut(f.to);
            let mut out = String::from(between[0]);
            for (n, after) in holes.iter().zip(&between[1..]) {
                let Some(i) = f.holes.iter().position(|h| h == n) else { continue };
                let has = held[i];
                let said = if f.quotes {
                    None
                } else if radio && i == 1 {
                    self.whole.get(format!("{has}{WHERE}in Turn Wi-Fi {has}").as_str()).map(|s| s.to_string())
                } else if has.contains(DOT) || digits(has) {
                    self.say(has)
                } else {
                    // In the middle of a sentence it begins with a small letter.
                    let large = || has.get(..1).map(|c| c.to_ascii_uppercase() + &has[1..]);
                    self.whole.get(has).or_else(|| self.whole.get(large()?.as_str())).map(|s| s.to_string())
                };
                out += said.as_deref().unwrap_or(has);
                out += after;
            }
            return Some(out);
        }
        // How many there are, as after the name of a group.
        if let Some((name, count)) = s.strip_suffix(')').and_then(|s| s.rsplit_once(" (")).filter(|c| !c.1.is_empty() && c.1.bytes().all(|b| b.is_ascii_digit())) {
            return self.whole.get(name).map(|to| format!("{to} ({count})"));
        }
        let several = |by: &str| {
            if !s.contains(by) {
                return None;
            }
            let said: Vec<_> = s.split(by).map(|p| (p, self.say(p))).collect();
            said.iter().any(|p| p.1.is_some()).then(|| said.into_iter().map(|(p, to)| to.unwrap_or(p.into())).collect::<Vec<_>>().join(by))
        };
        several(DOT).or_else(|| several("\n")).or_else(|| self.date(s))
    }

    /// Days, months and numbers, and nothing else, such as `30 December – 2 January 2027`.
    fn date(&self, s: &str) -> Option<String> {
        const NAMES: [&str; 31] = [
            "January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December", "Jan", "Feb", "Mar", "Apr", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
            "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday", "Sunday", "Today",
        ];
        let mut named = false;
        let words: Option<Vec<&str>> = s
            .split(' ')
            .map(|w| {
                if NAMES.contains(&w) {
                    named = true;
                    return Some(self.whole.get(w).copied().unwrap_or(w));
                }
                w.chars().all(|c| !c.is_alphabetic()).then_some(w)
            })
            .collect();
        words.filter(|_| named).map(|w| w.join(" "))
    }
}

impl Form {
    /// What stands in its places, if `s` was made from it.
    fn held<'a>(&self, s: &'a str) -> Option<Vec<&'a str>> {
        let (first, last) = (self.parts[0], *self.parts.last()?);
        let mut rest = s.strip_prefix(first)?;
        if rest.len() < last.len() || !rest.ends_with(last) {
            return None;
        }
        let n = self.holes.len();
        let mut held = Vec::with_capacity(n);
        for (i, after) in self.parts[1..].iter().enumerate() {
            let end = if i + 1 == n { rest.len().checked_sub(last.len())? } else { rest.find(after)? };
            let has = &rest[..end];
            let joined = after.is_empty() && i + 1 < n;
            if has.is_empty() && !joined && !self.long || self.numbers && !digits(has) {
                return None;
            }
            held.push(has);
            rest = &rest[end + after.len()..];
        }
        Some(held)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tongue(code: &str) -> usize {
        LANGUAGES.iter().position(|l| l.0 == code).unwrap()
    }

    #[test]
    fn whole_texts_and_those_with_places_are_said() {
        let de = tongue("de");
        let say = |s: &str| in_tongue(s, de).into_owned();
        let of = |k: &str| book(de).unwrap().whole[k].to_string();
        assert_eq!(say("Settings"), of("Settings"));
        assert_eq!(say("Turn Wi-Fi on"), "Wi-Fi einschalten");
        assert_eq!(say("12 min ago"), of("{0} min ago").replace("{0}", "12"));
        assert_eq!(say("Apps (5)"), format!("{} (5)", of("Apps")));
        assert_eq!(say("Kingston (E:) is ready"), of("{0} ({1}:) is ready").replace("{0}", "Kingston").replace("{1}", "E"));
        assert_eq!(say("Connect Office"), "Office verbinden");
        // The part that is known, and the one that is somebody's name.
        assert_eq!(say("Settings  \u{b7}  Alien"), format!("{}  \u{b7}  Alien", of("Settings")));
        assert_eq!(say("30 December \u{2013} 2 January 2027"), format!("30 {} \u{2013} 2 {} 2027", of("December"), of("January")));
    }

    #[test]
    fn what_is_not_known_stays_as_it_is() {
        for s in ["Lord of the Rings", "My files", "4711", "", "{0}", "report.pdf", "Weekend in Rome"] {
            assert_eq!(in_tongue(s, tongue("de")), s);
        }
        assert_eq!(in_tongue("Settings", 0), "Settings");
    }

    /// Each form of each language, filled, comes back with all that was put into it.
    #[test]
    fn every_language_unpacks_and_keeps_what_is_put_in() {
        for n in 1..LANGUAGES.len() {
            let book = book(n).unwrap();
            assert!(book.whole.len() > 1400, "{}", LANGUAGES[n].0);
            for (from, _) in book.whole.iter().filter(|w| w.0.contains("{0}")) {
                let (parts, holes) = cut(from);
                let mut s = parts[0].to_string();
                for (i, p) in parts[1..].iter().enumerate() {
                    s += &format!("{}", 7001 + holes[i]);
                    s += p;
                }
                let said = in_tongue(&s, n);
                for h in &holes {
                    assert!(said.contains(&format!("{}", 7001 + h)) || parts.windows(3).any(|p| p[1].is_empty()), "{}: {s} -> {said}", LANGUAGES[n].0);
                }
            }
        }
    }
}

//! What the setup says, in the language chosen in Meniscus, or else that of Windows. The code and the log speak English;
//! what is shown is looked up by the English, out of the texts of `lang/` that are the setup's.

use crate::spoken::{LANGUAGES, like, windows_languages};
use std::path::Path;

include!(concat!(env!("OUT_DIR"), "/says.rs"));

/// The place in [`LANGUAGES`] of the one to speak. `home`: where Meniscus keeps its settings.
pub fn tongue(home: Option<&Path>) -> usize {
    let kept = home.and_then(|h| std::fs::read_to_string(h.join("style.json")).ok()).unwrap_or_default();
    chosen(&kept).or_else(|| windows_languages().iter().find_map(|w| like(w))).unwrap_or(0)
}

fn chosen(kept: &str) -> Option<usize> {
    let code = kept.split_once("\"language\"")?.1.trim_start().strip_prefix(':')?.trim_start().strip_prefix('"')?.split('"').next()?;
    LANGUAGES.iter().position(|l| l.0 == code)
}

/// Whether its words run from the right.
pub fn from_the_right(tongue: usize) -> bool {
    matches!(LANGUAGES[tongue].0, "ar" | "fa" | "he" | "ur")
}

/// Each line by itself. What is not known stays as it is.
pub fn say(s: &str, tongue: usize) -> String {
    let Some(book) = tongue.checked_sub(1).and_then(|n| SAYS.get(n)) else { return s.into() };
    s.lines().map(|l| line(l, book)).collect::<Vec<_>>().join("\n")
}

fn line(s: &str, book: &[&str]) -> String {
    if let Some(n) = ENGLISH.iter().position(|e| *e == s) {
        return book[n].into();
    }
    // One that ends in words of its own first: the others would take those for a part of what they name.
    for open in [false, true] {
        for (from, to) in ENGLISH.iter().zip(book).filter(|(e, _)| e.contains("{0}") && e.ends_with('}') == open) {
            if let Some(all) = holes(s, from) {
                return all.iter().enumerate().fold(to.to_string(), |t, (n, what)| t.replace(&format!("{{{n}}}"), &line(what, book)));
            }
        }
    }
    s.into()
}

/// What stands in the places of a text made from `form`.
fn holes<'a>(s: &'a str, form: &str) -> Option<Vec<&'a str>> {
    let (before, rest) = form.split_once("{0}")?;
    let s = s.strip_prefix(before)?;
    match rest.split_once("{1}") {
        None => Some(vec![s.strip_suffix(rest)?]),
        Some((between, after)) => s.strip_suffix(after)?.split_once(between).map(|(a, b)| vec![a, b]),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn of(code: &str) -> usize {
        LANGUAGES.iter().position(|l| l.0 == code).unwrap()
    }

    #[test]
    fn everything_is_said_in_every_language() {
        assert_eq!(SAYS.len(), LANGUAGES.len() - 1);
        for n in 1..LANGUAGES.len() {
            for s in ENGLISH {
                let full = s.replace("{0}", r"C:\x").replace("{1}", "5");
                let said = say(&full, n);
                assert!(said != full && !said.contains('{'), "{} {full} -> {said}", LANGUAGES[n].0);
                assert!(!s.contains("{0}") || said.contains(r"C:\x"), "{said}");
            }
        }
        assert_eq!(say("Meniscus was not removed", 0), "Meniscus was not removed");
    }

    #[test]
    fn a_text_in_a_text_is_said_too() {
        let de = of("de");
        let why = say("The new Meniscus did not start.", de);
        let both = say("The new Meniscus did not start. The one you had is back.", de);
        assert!(both.contains(&why) && !both.contains("The one"), "{both}");
        let file = say(r"C:\a could not be written: Access is denied. (os error 5) The one you had is back.", de);
        assert!(file.contains("Access is denied. (os error 5)") && !file.contains("The one"), "{file}");
        assert_eq!(say("The new Meniscus did not start.\nodd", de), format!("{why}\nodd"));
    }

    #[test]
    fn the_language_that_was_chosen_comes_first() {
        assert_eq!(chosen(r#"{"version": 3, "language": "he"}"#), Some(of("he")));
        assert_eq!(chosen(r#"{"language":"xx"}"#), None);
        assert_eq!(chosen("{}"), None);
        assert!(from_the_right(of("he")) && !from_the_right(of("de")));
    }
}

//! What was copied, as the panel shows it. It may be a password: nothing here can be printed.

use crate::table::fold;

/// Characters of an entry that are looked at: somebody copies whole files.
pub(crate) const LOOK: usize = 20_000;
/// Characters of a row.
const ROW: usize = 240;

/// No `Debug`, on purpose, so that none gets into a log by accident.
#[derive(Clone, PartialEq)]
pub enum Body {
    /// What a row shows, and what a filter looks through.
    Text { preview: String, folded: String },
    /// BGRA with alpha multiplied in, top row first.
    Image { width: u32, height: u32, pixels: Vec<u8> },
}

#[derive(Clone, PartialEq)]
pub struct Entry {
    /// Windows' name for it.
    pub id: String,
    pub body: Body,
}

impl Entry {
    pub fn text(id: String, text: &str) -> Self {
        let text = text.char_indices().nth(LOOK).map_or(text, |(end, _)| &text[..end]);
        Self { id, body: Body::Text { preview: line(text), folded: fold(text) } }
    }
}

/// The beginning of a text on one line.
fn line(text: &str) -> String {
    let mut out = String::new();
    let (mut n, mut gap) = (0, false);
    for c in text.chars() {
        if c.is_whitespace() || c.is_control() {
            gap = n > 0;
            continue;
        }
        let more = 1 + gap as usize;
        if n + more > ROW {
            break;
        }
        if std::mem::take(&mut gap) {
            out.push(' ');
        }
        out.push(c);
        n += more;
    }
    out
}

/// The places of the entries a query finds, in their order. A picture is found by none.
pub fn filter(entries: &[Entry], query: &str) -> Vec<usize> {
    let query = fold(query.trim());
    let found = |e: &Entry| query.is_empty() || matches!(&e.body, Body::Text { folded, .. } if folded.contains(&query));
    (0..entries.len()).filter(|&i| found(&entries[i])).collect()
}

/// The size of a picture that has to fit into `room`: never larger than it is.
pub(crate) fn fit(size: (u32, u32), room: (u32, u32)) -> (u32, u32) {
    let (w, h) = (size.0.max(1) as f64, size.1.max(1) as f64);
    let scale = (room.0 as f64 / w).min(room.1 as f64 / h).min(1.0);
    let side = |n: f64| ((n * scale).round() as u32).max(1);
    (side(w), side(h))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn preview(text: &str) -> String {
        match Entry::text(String::new(), text).body {
            Body::Text { preview, .. } => preview,
            Body::Image { .. } => unreachable!(),
        }
    }

    #[test]
    fn a_text_is_shown_on_one_line() {
        assert_eq!(preview("\tMilk,\r\n\r\n  bread  and\tsalt \n"), "Milk, bread and salt");
        assert_eq!(preview("a\u{0}b\u{7}\u{1b} c"), "a b c");
        assert_eq!(preview(" \n "), "");
        assert_eq!(preview(&"é".repeat(5000)), "é".repeat(240));
        assert_eq!(preview(&"ab ".repeat(5000)).chars().count(), 239);
    }

    #[test]
    fn only_the_beginning_of_a_long_text_is_looked_at() {
        let long = Entry::text("a".into(), &("é".repeat(LOOK) + "needle"));
        let Body::Text { folded, .. } = &long.body else { unreachable!() };
        assert_eq!(folded.len(), LOOK);
        assert!(filter(&[long], "needle").is_empty());
    }

    #[test]
    fn a_query_finds_texts_without_regard_to_accents() {
        let picture = Entry { id: "b".into(), body: Body::Image { width: 1, height: 1, pixels: vec![0; 4] } };
        let all = [Entry::text("a".into(), "Déjà vu"), picture, Entry::text("c".into(), "other")];
        for (query, want) in [("", vec![0, 1, 2]), ("  ", vec![0, 1, 2]), ("deja", vec![0]), ("JÀ V", vec![0]), (" other ", vec![2]), ("nothing", vec![])] {
            assert_eq!(filter(&all, query), want, "{query:?}");
        }
    }

    #[test]
    fn a_picture_fits_its_room() {
        assert_eq!(fit((4000, 1000), (400, 200)), (400, 100));
        assert_eq!(fit((50, 20), (400, 200)), (50, 20));
        assert_eq!(fit((10_000, 1), (100, 100)), (100, 1));
        assert_eq!(fit((0, 0), (100, 100)), (1, 1));
    }
}

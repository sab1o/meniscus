//! Words written a little wrong: one letter wrong, missing, doubled or swapped with the next in a word of
//! four or more, two in one of eight or more.

use std::ops::Range;

/// The longest word that is looked at so.
const LONG: usize = 24;

/// How many letters of a word may be wrong.
pub fn most(word: &str) -> usize {
    match word.len() {
        0..=3 => 0,
        4..=7 => 1,
        n if n <= LONG => 2,
        _ => 0,
    }
}

fn starts_word(text: &[u8], i: usize) -> bool {
    i == 0 || !text[i - 1].is_ascii_alphanumeric()
}

/// Whether some word of `text` begins as `word` does, but for that many mistakes. Only there, so that
/// the insides of long names make no noise.
pub fn close(text: &[u8], word: &[u8], most: usize) -> bool {
    if most == 0 || word.len() > LONG {
        return false;
    }
    (0..text.len()).filter(|&i| starts_word(text, i)).any(|i| from(&text[i..], word, most))
}

/// Whether the word is at the start of `text` with so many mistakes at most.
fn from(text: &[u8], word: &[u8], most: usize) -> bool {
    // One of the first two letters of both is where it belongs, or next to it.
    if text.first() != word.first() && text.get(1) != word.first() && text.first() != word.get(1) && text.get(1) != word.get(1) {
        return false;
    }
    let n = word.len();
    // Three rows of the distances of the beginnings of both.
    let (mut before, mut last, mut now) = ([0usize; LONG + 1], [0usize; LONG + 1], [0usize; LONG + 1]);
    for (j, l) in last.iter_mut().enumerate().take(n + 1) {
        *l = j;
    }
    for i in 1..=(n + most).min(text.len()) {
        now[0] = i;
        let mut least = i;
        for j in 1..=n {
            let same = usize::from(text[i - 1] != word[j - 1]);
            let mut d = (last[j] + 1).min(now[j - 1] + 1).min(last[j - 1] + same);
            if i > 1 && j > 1 && text[i - 1] == word[j - 2] && text[i - 2] == word[j - 1] {
                d = d.min(before[j - 2] + 1);
            }
            now[j] = d;
            least = least.min(d);
        }
        if now[n] <= most {
            return true;
        }
        if least > most {
            return false;
        }
        (before, last) = (last, now);
    }
    false
}

/// Pieces of a word of which one stands unharmed in every text that is close to it, each with where in the
/// word it begins: what to look for before looking closely.
pub fn pieces(word: &str) -> Vec<(Vec<u8>, usize)> {
    let w = word.as_bytes();
    let k = most(word);
    let part = |i: usize| -> Range<usize> { i * w.len() / (k + 1)..(i + 1) * w.len() / (k + 1) };
    let mut out: Vec<(Vec<u8>, usize)> = (0..=k).map(|i| (w[part(i)].to_vec(), part(i).start)).collect();
    // Two letters swapped across the middle harm both pieces.
    for i in 1..=k {
        let at = part(i).start;
        let mut swapped = w.to_vec();
        swapped.swap(at - 1, at);
        out.push((swapped[part(i)].to_vec(), at));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_mistake_in_a_word_two_in_a_long_one() {
        let is = |name: &str, word: &str| close(name.as_bytes(), word.as_bytes(), most(word));
        for (name, word) in [("spotify", "spotfy"), ("calculator", "calcualtor"), ("settings", "setings"), ("discord", "dicsord"), ("spotify", "spottify"), ("chrome", "xhrome"), ("visual studio", "studoi"), ("calculator", "clacualtor"), ("presentation", "presnetaton")] {
            assert!(is(name, word), "{name} {word}");
        }
        for (name, word) in [("spot", "sot"), ("cat", "cot"), ("notepad", "network"), ("discord", "record"), ("calculator", "cxlxxlator"), ("unfriendly", "frend")] {
            assert!(!is(name, word), "{name} {word}");
        }
        // Every close text has a piece in it.
        for word in ["spotfy", "calcualtor", "dicsord", "setings", "ocnfig"] {
            let text = ["spotify", "calculator", "discord", "settings", "config"].into_iter().find(|n| is(n, word)).unwrap();
            assert!(has_piece(text.as_bytes(), word), "{word}");
        }
    }

    fn has_piece(text: &[u8], word: &str) -> bool {
        pieces(word).iter().any(|p| memchr::memmem::find(text, &p.0).is_some())
    }

    /// Words with mistakes made in every way: what is close is never missed for want of a piece.
    #[test]
    fn no_close_name_lacks_a_piece() {
        let mut seed = 7u32;
        let mut any = |n: usize| {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (seed >> 16) as usize % n
        };
        let mut met = 0;
        for _ in 0..200_000 {
            let word: String = (0..4 + any(9)).map(|_| char::from(b'a' + any(4) as u8)).collect();
            let mut text = word.clone().into_bytes();
            for _ in 0..any(3) {
                let i = any(text.len() - 1);
                match any(4) {
                    0 => text[i] = b'a' + any(4) as u8,
                    1 => drop(text.remove(i)),
                    2 => text.insert(i, b'a' + any(4) as u8),
                    _ => text.swap(i, i + 1),
                }
            }
            if close(&text, word.as_bytes(), most(&word)) {
                met += 1;
                assert!(has_piece(&text, &word), "{} {word}", String::from_utf8_lossy(&text));
            }
        }
        assert!(met > 50_000, "{met}");
    }
}

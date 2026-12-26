//! Emojis, symbols and kaomoji: their names, their tones, and the search among them.

/// Between tabs: the character, its tones, the English and the French name, words to search by.
const EMOJI: &str = include_str!("../data/emoji.txt");
/// The same.
const SYMBOLS: &str = include_str!("../data/symbols.txt");
/// Between tabs: the kaomoji and words to search by.
const KAOMOJI: &str = include_str!("../data/kaomoji.txt");

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Group {
    Smileys,
    People,
    Animals,
    Food,
    Travel,
    Activities,
    Objects,
    Signs,
    Flags,
    Symbols,
    Kaomoji,
}

impl Group {
    /// The groups of the emoji file by their heading. A keycap begins with the same sign.
    fn heading(line: &str) -> Option<Self> {
        Some(match line.strip_prefix('#')? {
            "smileys" => Self::Smileys,
            "people" => Self::People,
            "animals" => Self::Animals,
            "food" => Self::Food,
            "travel" => Self::Travel,
            "activities" => Self::Activities,
            "objects" => Self::Objects,
            "signs" => Self::Signs,
            "flags" => Self::Flags,
            _ => return None,
        })
    }
}

/// Which skin tones an emoji takes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tones {
    None,
    One,
    /// Two people, each with one. Both get the same here.
    Two,
}

#[derive(Clone, Copy, Debug)]
pub struct Entry {
    pub text: &'static str,
    pub group: Group,
    pub tones: Tones,
    english: &'static str,
    french: &'static str,
    /// Folded already.
    words: &'static str,
}

impl Entry {
    fn read(line: &'static str, group: Group) -> Option<Self> {
        let mut parts = line.split('\t');
        let mut part = || parts.next();
        let text = part().filter(|t| !t.is_empty())?;
        if group == Group::Kaomoji {
            return Some(Self { text, group, tones: Tones::None, english: "", french: "", words: part()? });
        }
        let tones = match part()? {
            "0" => Tones::None,
            "1" => Tones::One,
            "2" => Tones::Two,
            _ => return None,
        };
        Some(Self { text, group, tones, english: part()?, french: part()?, words: part()? })
    }

    pub fn name(&self, french: bool) -> &'static str {
        if french { self.french } else { self.english }
    }

    /// Without a tone, then with each from light to dark.
    pub fn toned(&self) -> Vec<String> {
        let mut all = vec![self.text.to_string()];
        let mut rest = self.text.chars();
        if self.tones != Tones::None
            && let Some(first) = rest.next()
        {
            // The tone takes the place of "draw in colour".
            let rest = rest.as_str().trim_start_matches('\u{FE0F}');
            for tone in '\u{1F3FB}'..='\u{1F3FF}' {
                let mut t = format!("{first}{tone}{rest}");
                if self.tones == Tones::Two {
                    t.push(tone);
                }
                all.push(t);
            }
        }
        all
    }
}

/// Every entry, in the order of the files. They point into the program: only the list takes memory.
pub fn all() -> Vec<Entry> {
    let mut out = Vec::with_capacity(2400);
    let mut group = Group::Smileys;
    for line in EMOJI.lines() {
        match Group::heading(line) {
            Some(g) => group = g,
            None => out.extend(Entry::read(line, group)),
        }
    }
    out.extend(SYMBOLS.lines().filter_map(|l| Entry::read(l, Group::Symbols)));
    out.extend(KAOMOJI.lines().filter_map(|l| Entry::read(l, Group::Kaomoji)));
    out
}

/// Small letters without accents, to compare by.
pub fn fold(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    fold_into(&mut out, text);
    out
}

fn fold_into(out: &mut String, text: &str) {
    for c in text.chars() {
        if c.is_ascii() {
            out.push(c.to_ascii_lowercase());
            continue;
        }
        for c in c.to_lowercase() {
            let plain = match c {
                'à'..='å' => 'a',
                'ç' => 'c',
                'è'..='ë' => 'e',
                'ì'..='ï' => 'i',
                'ñ' => 'n',
                'ò'..='ö' => 'o',
                'ù'..='ü' => 'u',
                'ý' | 'ÿ' => 'y',
                '’' => '\'',
                'œ' => {
                    out.push('o');
                    'e'
                }
                'æ' => {
                    out.push('a');
                    'e'
                }
                '\u{300}'..='\u{36F}' => continue,
                _ => c,
            };
            out.push(plain);
        }
    }
}

fn words(text: &str) -> impl Iterator<Item = &str> {
    let mut rest = text;
    std::iter::from_fn(move || {
        rest = rest.trim_start_matches(|c: char| !c.is_alphanumeric());
        let end = rest.find(|c: char| !c.is_alphanumeric()).unwrap_or(rest.len());
        let (word, after) = rest.split_at(end);
        rest = after;
        (!word.is_empty()).then_some(word)
    })
}

/// The places of the entries a query finds, the best first: by the character itself, by the beginning of a
/// name, by words of a name, by other words.
pub fn search(entries: &[Entry], query: &str) -> Vec<usize> {
    let typed = query.trim();
    if typed.is_empty() {
        return Vec::new();
    }
    let query = fold(typed);
    let asked: Vec<&str> = words(&query).collect();
    let mut found: [Vec<usize>; 4] = Default::default();
    // One buffer for all: this runs on each key press.
    let mut names = String::new();
    for (i, e) in entries.iter().enumerate() {
        if e.text == typed || asked.is_empty() && e.text.starts_with(typed) {
            found[0].push(i);
            continue;
        }
        if asked.is_empty() {
            continue;
        }
        names.clear();
        fold_into(&mut names, e.english);
        let (at, _) = (names.len(), names.push('\n'));
        fold_into(&mut names, e.french);
        if names.starts_with(&query) || names[at + 1..].starts_with(&query) {
            found[1].push(i);
            continue;
        }
        let begins = |text: &str, word: &str| words(text).any(|w| w.starts_with(word));
        // The words in no name decide, and mostly there are some.
        let mut elsewhere = asked.iter().filter(|w| !begins(&names, w)).peekable();
        if elsewhere.peek().is_none() {
            found[2].push(i);
        } else if elsewhere.all(|w| begins(e.words, w)) {
            found[3].push(i);
        }
    }
    found.concat()
}

#[cfg(test)]
mod tests {
    use super::*;

    static ALL: std::sync::LazyLock<Vec<Entry>> = std::sync::LazyLock::new(all);

    fn found(query: &str) -> Vec<&'static str> {
        search(&ALL, query).into_iter().map(|i| ALL[i].text).collect()
    }

    #[test]
    fn every_line_is_an_entry() {
        let lines = |text: &str| text.lines().filter(|l| Group::heading(l).is_none()).count();
        let of = |g: Group| ALL.iter().filter(|e| e.group == g).count();
        assert_eq!(lines(EMOJI), 1914);
        assert_eq!(ALL.len(), lines(EMOJI) + lines(SYMBOLS) + lines(KAOMOJI));
        use Group::*;
        for g in [Smileys, People, Animals, Food, Travel, Activities, Objects, Signs, Flags, Symbols, Kaomoji] {
            assert!(of(g) >= 50, "{g:?}: {}", of(g));
        }
        for e in ALL.iter() {
            match e.group {
                Kaomoji => assert!(e.name(false).is_empty() && !e.words.is_empty(), "{}", e.text),
                Symbols => assert!(!e.name(false).is_empty(), "{}", e.text),
                _ => assert!(!e.name(false).is_empty() && !e.name(true).is_empty(), "{}", e.text),
            }
            assert_eq!(e.words, fold(e.words), "{}", e.text);
        }
    }

    #[test]
    fn none_of_our_own_is_there_twice() {
        let mut own: Vec<&str> = ALL.iter().filter(|e| matches!(e.group, Group::Symbols | Group::Kaomoji)).map(|e| e.text).collect();
        own.sort_unstable();
        let twice: Vec<_> = own.windows(2).filter(|w| w[0] == w[1]).collect();
        assert!(twice.is_empty(), "{twice:?}");
    }

    #[test]
    fn incomplete_lines_are_left_out() {
        for line in ["", "\t", "x", "x\t0", "x\t0\tname", "x\t0\tname\tnom", "x\t7\tname\tnom\t"] {
            assert!(Entry::read(line, Group::Objects).is_none(), "{line:?}");
        }
        assert!(Entry::read("x", Group::Kaomoji).is_none());
        assert!(Group::heading("#️⃣\t0\tkeycap: #").is_none());
    }

    #[test]
    fn names_are_found_in_both_languages() {
        assert_eq!(found("pizza")[0], "🍕");
        for q in ["cœur rouge", "coeur rouge", "CŒUR ROUGE", "red heart"] {
            assert_eq!(found(q)[0], "❤️", "{q}");
        }
        for (q, want) in [("fete", "🎉"), ("fête", "🎉"), ("france", "🇫🇷"), ("cat", "🐈"), ("chat", "🐈"), ("coche", "✓"), ("hausser", r"¯\_(ツ)_/¯")] {
            assert!(found(q).contains(&want), "{q}");
        }
        let both = found("chat rire");
        assert!(both.contains(&"😹") && !both.contains(&"🐈"));
    }

    #[test]
    fn signs_find_what_begins_with_them() {
        assert_eq!(found(":-)")[0], ":-)");
        assert!(found(":-").len() > 1);
        assert_eq!(found("🍕"), ["🍕"]);
        for q in ["zzzzqq", "   ", ""] {
            assert!(found(q).is_empty(), "{q:?}");
        }
    }

    #[test]
    fn folded_texts_have_no_accents() {
        for (text, want) in [("Éà ÑŒ", "ea noe"), ("L’été", "l'ete"), ("e\u{301}", "e"), ("Straße", "straße"), ("lächeln", "lacheln"), ("Æÿ Жя", "aey жя"), ("ø÷×", "ø÷×")] {
            assert_eq!(fold(text), want);
        }
    }

    #[test]
    fn a_tone_goes_after_the_first_character() {
        let toned = |text| {
            let e = ALL.iter().find(|e| e.text == text).unwrap();
            e.toned()
        };
        for (text, light, dark) in [("👍", "👍🏻", "👍🏿"), ("🏋️‍♀️", "🏋🏻‍♀️", "🏋🏿‍♀️"), ("👨‍❤️‍👨", "👨🏻‍❤️‍👨🏻", "👨🏿‍❤️‍👨🏿")] {
            let all = toned(text);
            assert_eq!((all.len(), all[0].as_str(), all[1].as_str(), all[5].as_str()), (6, text, light, dark));
        }
        assert_eq!(toned("🚲").len(), 1);
    }

    #[test]
    #[ignore = "a measurement"]
    fn how_long_it_takes() {
        let begin = std::time::Instant::now();
        let n = all().len();
        println!("{n} entries, {:?}", begin.elapsed());
        for q in ["c", "red heart", "zzz"] {
            let begin = std::time::Instant::now();
            let n = search(&ALL, q).len();
            println!("{q}: {n}, {:?}", begin.elapsed());
        }
    }
}

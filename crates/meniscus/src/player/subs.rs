//! Subtitles from a file beside the film: .srt and .vtt, which differ in little more than a comma.

use std::path::{Path, PathBuf};

/// No subtitles are this large; a film with a wrong ending is.
const MOST: u64 = 8 << 20;

#[derive(Clone, Debug, PartialEq)]
pub struct Cue {
    pub from: f64,
    pub to: f64,
    pub words: String,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Subs {
    pub name: String,
    /// In the order they come.
    pub cues: Vec<Cue>,
    /// It lies in the film, not beside it.
    pub inside: bool,
}

impl Subs {
    /// What is said at this time: the one that began last, of those that are not over.
    pub fn at(&self, now: f64) -> Option<usize> {
        let next = self.cues.partition_point(|c| c.from <= now);
        // Some lie over a longer one that goes on after them.
        (next.saturating_sub(8)..next).rev().find(|i| now < self.cues[*i].to)
    }
}

/// `01:02:03,400`, `02:03.400`, with a point or a comma.
fn time(s: &str) -> Option<f64> {
    let (clock, part) = s.trim().split_once([',', '.'])?;
    let mut secs = 0.0;
    let mut n = 0;
    for p in clock.split(':') {
        secs = secs * 60.0 + f64::from(p.trim().parse::<u32>().ok()?);
        n += 1;
    }
    let digits = part.len();
    (n <= 3 && (1..=3).contains(&digits)).then_some(())?;
    Some(secs + f64::from(part.parse::<u32>().ok()?) / 10f64.powi(digits as i32))
}

/// `00:01,000 --> 00:02,000 line:90%`
fn times(line: &str) -> Option<(f64, f64)> {
    let (from, rest) = line.split_once("-->")?;
    Some((time(from)?, time(rest.split_whitespace().next()?)?))
}

/// The words without `<i>`, `{\an8}` and the few marks of HTML that are met.
pub fn plain(line: &str) -> String {
    let (mut out, mut rest) = (String::new(), line);
    while let Some(i) = rest.find(['<', '{', '&']) {
        out += &rest[..i];
        rest = &rest[i..];
        let mark = [("&amp;", "&"), ("&lt;", "<"), ("&gt;", ">"), ("&nbsp;", " "), ("&lrm;", ""), ("&rlm;", "")].into_iter().find(|m| rest.starts_with(m.0));
        // "a < b" is no mark, nor is "{" alone.
        let end = if rest.starts_with('<') && rest[1..].starts_with(|c: char| c.is_ascii_alphabetic() || c == '/' || c.is_ascii_digit()) {
            rest.find('>')
        } else if rest.starts_with("{\\") {
            rest.find('}')
        } else {
            None
        };
        if let Some((from, to)) = mark {
            out += to;
            rest = &rest[from.len()..];
        } else if let Some(end) = end {
            rest = &rest[end + 1..];
        } else {
            out += &rest[..1];
            rest = &rest[1..];
        }
    }
    out + rest
}

pub fn parse(text: &str) -> Vec<Cue> {
    let mut cues: Vec<Cue> = Vec::new();
    let mut lines = text.trim_start_matches('\u{feff}').lines().peekable();
    while let Some(line) = lines.next() {
        let Some((from, to)) = times(line) else { continue };
        let mut words = Vec::new();
        while let Some(l) = lines.next_if(|l| !l.trim().is_empty() && !l.contains("-->")) {
            // The number of the next one, where the empty line between them is missing.
            if lines.peek().is_some_and(|n| times(n).is_some()) && l.trim().parse::<u32>().is_ok() {
                break;
            }
            words.push(plain(l.trim()));
        }
        let words = words.join("\n").trim().to_string();
        if to > from && !words.is_empty() {
            cues.push(Cue { from, to, words });
        }
    }
    cues.sort_by(|a, b| a.from.total_cmp(&b.from));
    cues
}

/// UTF-8, UTF-16 with its mark, or else what Windows writes in Western Europe.
fn decode(bytes: &[u8]) -> String {
    let wide = |of: fn([u8; 2]) -> u16| String::from_utf16_lossy(&bytes[2..].chunks_exact(2).map(|c| of([c[0], c[1]])).collect::<Vec<_>>());
    match bytes {
        [0xff, 0xfe, ..] => wide(u16::from_le_bytes),
        [0xfe, 0xff, ..] => wide(u16::from_be_bytes),
        _ => String::from_utf8(bytes.to_vec()).unwrap_or_else(|_| latin(bytes)),
    }
}

fn latin(bytes: &[u8]) -> String {
    const HIGH: &str = "€\u{81}‚ƒ„…†‡ˆ‰Š‹Œ\u{8d}Ž\u{8f}\u{90}‘’“”•–—˜™š›œ\u{9d}žŸ";
    let high: Vec<char> = HIGH.chars().collect();
    bytes.iter().map(|b| if (0x80..0xa0).contains(b) { high[usize::from(b - 0x80)] } else { char::from(*b) }).collect()
}

pub fn known(kind: &str) -> bool {
    matches!(kind, "srt" | "vtt")
}

/// What the ending between the name and `.srt` says: "en", "eng.forced".
fn called(film: &str, file: &str) -> Option<String> {
    let (stem, kind) = file.rsplit_once('.')?;
    let film = film.rsplit_once('.').map_or(film, |f| f.0);
    if !known(&kind.to_lowercase()) {
        return None;
    }
    let (lower, of) = (stem.to_lowercase(), film.to_lowercase());
    let tail = lower.strip_prefix(&of)?;
    if tail.is_empty() {
        return Some("Subtitles".into());
    }
    let tail = tail.strip_prefix('.')?;
    // "Film.srt" does not belong to "Film.2.mkv", nor the other way round.
    let mut parts = tail.split(['.', '-', '_']);
    let first = parts.next()?;
    let name = super::words::language(first).unwrap_or_else(|| first.to_string());
    let more: Vec<_> = parts.filter(|p| !p.is_empty()).filter(|p| p.len() > 2).collect();
    (first.chars().all(char::is_alphabetic)).then(|| if more.is_empty() { name } else { format!("{name}, {}", more.join(" ")) })
}

/// The ones beside a film, by name.
pub fn beside(film: &str) -> Vec<Subs> {
    let film = Path::new(film);
    let (Some(folder), Some(name)) = (film.parent(), film.file_name().map(|n| n.to_string_lossy().into_owned())) else { return Vec::new() };
    let mut all: Vec<(String, PathBuf)> = std::fs::read_dir(folder)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| Some((called(&name, &e.file_name().to_string_lossy())?, e.path())))
        .collect();
    all.sort();
    all.into_iter().filter_map(|(name, path)| read(&path).map(|s| Subs { name, ..s })).collect()
}

pub fn read(path: &Path) -> Option<Subs> {
    (std::fs::metadata(path).ok()?.len() <= MOST).then_some(())?;
    let cues = parse(&decode(&std::fs::read(path).ok()?));
    let name = path.file_stem()?.to_string_lossy().into_owned();
    (!cues.is_empty()).then_some(Subs { name, cues, inside: false })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cue(from: f64, to: f64, words: &str) -> Cue {
        Cue { from, to, words: words.into() }
    }

    #[test]
    fn srt_is_read() {
        let text = "\u{feff}1\r\n00:00:01,000 --> 00:00:02,500\r\n<i>Hello</i>, you\r\nthere\r\n\r\n2\r\n01:02:03,040 --> 01:02:04,000 X1:10 Y1:20\r\n{\\an8}5 < 6 &amp; 7\r\n";
        assert_eq!(parse(text), [cue(1.0, 2.5, "Hello, you\nthere"), cue(3723.04, 3724.0, "5 < 6 & 7")]);
    }

    #[test]
    fn vtt_is_read() {
        let text = "WEBVTT - a title\n\nNOTE nothing\nof this\n\nSTYLE\n::cue { color: red }\n\nintro\n00:01.000 --> 00:02.000 line:0 align:start\n<v Anna>Hi</v> <00:01.500><c.loud>all</c>\n\n00:00:00.500 --> 00:00:00.900\nFirst";
        assert_eq!(parse(text), [cue(0.5, 0.9, "First"), cue(1.0, 2.0, "Hi all")]);
    }

    #[test]
    fn broken_ones_do_no_harm() {
        assert_eq!(parse(""), []);
        assert_eq!(parse("1\n00:00:02,000 --> 00:00:01,000\nback in time\n\n00:xx --> 1\nno\n\n-->"), []);
        // No empty line between two of them.
        assert_eq!(parse("1\n00:00:01,000 --> 00:00:02,000\nOne\n2\n00:00:03,000 --> 00:00:04,000\nTwo"), [cue(1.0, 2.0, "One"), cue(3.0, 4.0, "Two")]);
        // A number that is said is no such number.
        assert_eq!(parse("1\n00:00:01,000 --> 00:00:02,000\n42\n"), [cue(1.0, 2.0, "42")]);
        assert_eq!(plain("a <b ü"), "a <b ü");
        assert_eq!(plain("{x} é < 3"), "{x} é < 3");
    }

    #[test]
    fn the_right_one_is_shown() {
        let s = Subs { cues: vec![cue(1.0, 10.0, "long"), cue(2.0, 3.0, "short"), cue(12.0, 13.0, "last")], ..Subs::default() };
        let said = |t| s.at(t).map(|i| s.cues[i].words.as_str());
        assert_eq!([said(0.5), said(1.0), said(2.5), said(3.0), said(11.0), said(12.5), said(99.0)], [None, Some("long"), Some("short"), Some("long"), None, Some("last"), None]);
    }

    #[test]
    fn letters_of_any_kind_are_read() {
        assert_eq!(decode("Größe".as_bytes()), "Größe");
        assert_eq!(decode(&[0xff, 0xfe, 0xfc, 0x00]), "ü");
        assert_eq!(decode(&[0xfe, 0xff, 0x00, 0xfc]), "ü");
        assert_eq!(decode(b"Gr\xf6\xdfe \x84ja\x93 \x85"), "Größe „ja“ …");
    }

    #[test]
    fn only_those_of_the_film_belong_to_it() {
        assert_eq!(called("Film.mkv", "Film.srt").as_deref(), Some("Subtitles"));
        assert_eq!(called("Film.mkv", "film.EN.srt").as_deref(), Some("English"));
        assert_eq!(called("Film.mkv", "Film.de.forced.vtt").as_deref(), Some("German, forced"));
        assert_eq!(called("Film.mkv", "Film 2.srt"), None);
        assert_eq!(called("Film.mkv", "Film.2.srt"), None);
        assert_eq!(called("Film.mkv", "Film.txt"), None);
    }
}

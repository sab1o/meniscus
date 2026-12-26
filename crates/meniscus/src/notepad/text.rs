//! The text of one file: its lines, the caret, what can be undone, and how it lies on the disk.

use windows::Win32::Globalization::*;

/// A line and a byte in it.
pub type Pos = (usize, usize);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Code {
    Utf8,
    /// With the three bytes some programs put before it.
    Utf8Mark,
    Utf16,
    Utf16Big,
    /// The letters of this PC's older programs.
    Ansi,
}

impl Code {
    pub fn name(self) -> &'static str {
        match self {
            Self::Utf8 => "UTF-8",
            Self::Utf8Mark => "UTF-8 with mark",
            Self::Utf16 => "UTF-16",
            Self::Utf16Big => "UTF-16 BE",
            Self::Ansi => "ANSI",
        }
    }
}

#[derive(Clone, Debug)]
struct Edit {
    at: Pos,
    old: String,
    new: String,
    /// The caret and the other end of what was chosen, before.
    was: (Pos, Pos),
}

pub struct Text {
    pub lines: Vec<String>,
    pub at: Pos,
    /// The other end of what is chosen.
    pub from: Pos,
    pub code: Code,
    /// What stands between two lines on the disk.
    pub end: &'static str,
    past: Vec<Edit>,
    next: Vec<Edit>,
    /// A row of letters is undone as one.
    run: bool,
    /// How many edits were behind it when it was saved. None: that can no longer be reached.
    saved: Option<usize>,
    /// Goes up with every change.
    pub version: u64,
}

fn word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

fn kind(c: char) -> u8 {
    if c.is_whitespace() { 0 } else if word(c) { 1 } else { 2 }
}

fn wide(b: &[u8], big: bool) -> String {
    let n: Vec<u16> = b.chunks_exact(2).map(|c| if big { u16::from_be_bytes([c[0], c[1]]) } else { u16::from_le_bytes([c[0], c[1]]) }).collect();
    String::from_utf16_lossy(&n)
}

fn decode(b: &[u8]) -> (String, Code) {
    match b {
        [0xEF, 0xBB, 0xBF, rest @ ..] => return (String::from_utf8_lossy(rest).into_owned(), Code::Utf8Mark),
        [0xFF, 0xFE, rest @ ..] => return (wide(rest, false), Code::Utf16),
        [0xFE, 0xFF, rest @ ..] => return (wide(rest, true), Code::Utf16Big),
        _ => {}
    }
    if let Ok(s) = std::str::from_utf8(b) {
        return (s.to_string(), Code::Utf8);
    }
    let mut out = vec![0u16; b.len() + 1];
    // SAFETY: both buffers live through the call and say how long they are.
    let n = unsafe { MultiByteToWideChar(CP_ACP, MULTI_BYTE_TO_WIDE_CHAR_FLAGS(0), b, Some(&mut out)) };
    (String::from_utf16_lossy(&out[..n.max(0) as usize]), Code::Ansi)
}

fn end_of(at: Pos, s: &str) -> Pos {
    match s.rfind('\n') {
        None => (at.0, at.1 + s.len()),
        Some(i) => (at.0 + s.matches('\n').count(), s.len() - i - 1),
    }
}

impl Default for Text {
    fn default() -> Self {
        Self { lines: vec![String::new()], at: (0, 0), from: (0, 0), code: Code::Utf8, end: "\r\n", past: Vec::new(), next: Vec::new(), run: false, saved: Some(0), version: 0 }
    }
}

impl Text {
    pub fn read(b: &[u8]) -> Self {
        let (s, code) = decode(b);
        let (all, crlf) = (s.matches('\n').count(), s.matches("\r\n").count());
        // Where both kinds are mixed, the odd ones stay in their lines and go back to the disk as they came.
        let (end, lines): (_, Vec<String>) = if all == 0 && s.contains('\r') {
            ("\r", s.split('\r').map(str::to_string).collect())
        } else if all > 0 && crlf == all {
            ("\r\n", s.split("\r\n").map(str::to_string).collect())
        } else {
            (if all == 0 { "\r\n" } else { "\n" }, s.split('\n').map(str::to_string).collect())
        };
        Self { lines, code, end, ..Self::default() }
    }

    /// Words that were kept while they were not saved.
    pub fn kept(s: &str, code: Code, end: &'static str) -> Self {
        Self { lines: s.split('\n').map(str::to_string).collect(), code, end, saved: None, ..Self::default() }
    }

    /// As it goes to the disk. Letters its old encoding lacks turn it into UTF-8.
    pub fn bytes(&mut self) -> Vec<u8> {
        let s = self.lines.join(self.end);
        let words = |big: bool| -> Vec<u8> {
            let mark: &[u8] = if big { &[0xFE, 0xFF] } else { &[0xFF, 0xFE] };
            mark.iter().copied().chain(s.encode_utf16().flat_map(|u| if big { u.to_be_bytes() } else { u.to_le_bytes() })).collect()
        };
        match self.code {
            Code::Utf8 => s.into_bytes(),
            Code::Utf8Mark => [&[0xEF, 0xBB, 0xBF], s.as_bytes()].concat(),
            Code::Utf16 => words(false),
            Code::Utf16Big => words(true),
            Code::Ansi => {
                let u: Vec<u16> = s.encode_utf16().collect();
                if u.is_empty() {
                    return Vec::new();
                }
                let mut out = vec![0u8; u.len() * 4];
                let mut lost = windows_core::BOOL(0);
                // SAFETY: as above.
                let n = unsafe { WideCharToMultiByte(CP_ACP, WC_NO_BEST_FIT_CHARS, &u, Some(&mut out), windows_core::PCSTR::null(), Some(&mut lost)) };
                if n <= 0 || lost.as_bool() {
                    self.code = Code::Utf8;
                    return s.into_bytes();
                }
                out.truncate(n as usize);
                out
            }
        }
    }

    pub fn dirty(&self) -> bool {
        self.saved != Some(self.past.len())
    }

    pub fn is_saved(&mut self) {
        (self.saved, self.run) = (Some(self.past.len()), false);
    }

    /// Text that was never on the disk.
    pub fn unsaved(&mut self) {
        self.saved = None;
    }

    pub fn part(&self) -> (Pos, Pos) {
        (self.at.min(self.from), self.at.max(self.from))
    }

    pub fn end(&self) -> Pos {
        (self.lines.len() - 1, self.lines.last().map_or(0, String::len))
    }

    pub fn get(&self, a: Pos, b: Pos) -> String {
        if a.0 == b.0 {
            return self.lines[a.0][a.1..b.1].to_string();
        }
        let mut out = self.lines[a.0][a.1..].to_string();
        for l in &self.lines[a.0 + 1..b.0] {
            out.push('\n');
            out.push_str(l);
        }
        out.push('\n');
        out.push_str(&self.lines[b.0][..b.1]);
        out
    }

    pub fn chosen(&self) -> String {
        let (a, b) = self.part();
        self.get(a, b)
    }

    /// Counts `(lines, letters, words)` in the current selection.
    pub fn selection_counts(&self) -> (usize, usize, usize) {
        let (a, b) = self.part();
        if a == b {
            return (0, 0, 0);
        }
        // Line for line where they stand: a copy of a large file for each frame would be felt.
        let (mut letters, mut words) = (0, 0);
        for n in a.0..=b.0 {
            let l = &self.lines[n];
            let part = &l[if n == a.0 { a.1 } else { 0 }..if n == b.0 { b.1 } else { l.len() }];
            letters += part.chars().count();
            words += part.split_whitespace().count();
        }
        (b.0 - a.0 + 1, letters, words)
    }

    /// Inclusive line range `(first, last)` covered by the caret or selection.
    fn line_span(&self) -> (usize, usize) {
        let (a, b) = self.part();
        let last = if b.0 > a.0 && b.1 == 0 { b.0 - 1 } else { b.0 };
        (a.0, last)
    }

    /// Duplicates the current line (or selected lines) right below in one undo step.
    pub fn duplicate_lines(&mut self) {
        let (first, last) = self.line_span();
        let (at, from) = (self.at, self.from);
        let block = self.lines[first..=last].join("\n");
        let insert_at = (last, self.lines[last].len());
        self.replace(insert_at, insert_at, &format!("\n{block}"), false);
        let shift = last - first + 1;
        self.at = (at.0 + shift, at.1);
        self.from = (from.0 + shift, from.1);
    }

    /// Moves the current line (or selected lines) up or down by one line in one undo step.
    pub fn move_lines(&mut self, down: bool) -> bool {
        let (first, last) = self.line_span();
        let (at, from) = (self.at, self.from);
        if !down {
            if first == 0 {
                return false;
            }
            let mut moved = self.lines[first..=last].to_vec();
            moved.push(self.lines[first - 1].clone());
            let end = (last, self.lines[last].len());
            self.replace((first - 1, 0), end, &moved.join("\n"), false);
            self.at = (at.0 - 1, at.1);
            self.from = (from.0 - 1, from.1);
            true
        } else {
            if last + 1 >= self.lines.len() {
                return false;
            }
            let mut moved = vec![self.lines[last + 1].clone()];
            moved.extend_from_slice(&self.lines[first..=last]);
            let end = (last + 1, self.lines[last + 1].len());
            self.replace((first, 0), end, &moved.join("\n"), false);
            self.at = (at.0 + 1, at.1);
            self.from = (from.0 + 1, from.1);
            true
        }
    }

    /// Jumps the caret to 1-based line number `line`, clamped to the document bounds.
    pub fn go_to_line(&mut self, line: usize) {
        let idx = line.saturating_sub(1).min(self.lines.len() - 1);
        self.put((idx, 0), false);
    }

    /// Changes the lines only.
    fn swap(&mut self, a: Pos, b: Pos, new: &str) -> Pos {
        let tail = self.lines[b.0][b.1..].to_string();
        let end = end_of(a, new);
        self.lines[a.0].truncate(a.1);
        let mut parts = new.split('\n');
        self.lines[a.0].push_str(parts.next().unwrap_or_default());
        let mut more: Vec<String> = parts.map(str::to_string).collect();
        match more.last_mut() {
            Some(l) => l.push_str(&tail),
            None => self.lines[a.0].push_str(&tail),
        }
        if !(more.is_empty() && a.0 == b.0) {
            self.lines.splice(a.0 + 1..=b.0, more);
        }
        self.version += 1;
        end
    }

    /// Puts `new` in the place of what lies between two points.
    pub fn replace(&mut self, a: Pos, b: Pos, new: &str, letter: bool) {
        let new = &new.replace("\r\n", "\n").replace('\r', "\n");
        let old = self.get(a, b);
        if old.is_empty() && new.is_empty() {
            return;
        }
        let was = (self.at, self.from);
        let end = self.swap(a, b, new);
        if self.saved.is_some_and(|n| n > self.past.len()) {
            self.saved = None;
        }
        self.next.clear();
        let on = letter && self.run && old.is_empty() && self.saved != Some(self.past.len());
        match self.past.last_mut().filter(|e| on && end_of(e.at, &e.new) == a) {
            Some(e) => e.new.push_str(new),
            None => self.past.push(Edit { at: a, old, new: new.clone(), was }),
        }
        self.run = letter;
        (self.at, self.from) = (end, end);
    }

    pub fn insert(&mut self, s: &str) {
        let (a, b) = self.part();
        // A blank begins the next piece to be undone.
        let letter = s.chars().count() == 1 && !s.contains([' ', '\n', '\t']);
        self.replace(a, b, s, letter);
    }

    pub fn back(&mut self, again: bool) {
        self.run = false;
        if again {
            if let Some(e) = self.next.pop() {
                let end = end_of(e.at, &e.old);
                let to = self.swap(e.at, end, &e.new);
                (self.at, self.from) = (to, to);
                self.past.push(e);
            }
        } else if let Some(e) = self.past.pop() {
            let end = end_of(e.at, &e.new);
            self.swap(e.at, end, &e.old);
            (self.at, self.from) = e.was;
            self.next.push(e);
        }
    }

    pub fn put(&mut self, to: Pos, choose: bool) {
        self.at = to;
        self.run = false;
        if !choose {
            self.from = to;
        }
    }

    /// The letter before or after a point, over the ends of lines.
    pub fn beside(&self, p: Pos, on: bool) -> Pos {
        let l = &self.lines[p.0];
        if on {
            match l[p.1..].chars().next() {
                Some(c) => (p.0, p.1 + c.len_utf8()),
                None if p.0 + 1 < self.lines.len() => (p.0 + 1, 0),
                None => p,
            }
        } else {
            match l[..p.1].chars().next_back() {
                Some(c) => (p.0, p.1 - c.len_utf8()),
                None if p.0 > 0 => (p.0 - 1, self.lines[p.0 - 1].len()),
                None => p,
            }
        }
    }

    /// Where the next word begins, or the one before.
    pub fn leap(&self, p: Pos, on: bool) -> Pos {
        let l = &self.lines[p.0];
        if on {
            if p.1 == l.len() {
                return self.beside(p, true);
            }
            let first = l[p.1..].chars().next().map_or(0, kind);
            let rest = l[p.1..].trim_start_matches(|c| kind(c) == first && first != 0).trim_start();
            (p.0, l.len() - rest.len())
        } else {
            if p.1 == 0 {
                return self.beside(p, false);
            }
            let rest = l[..p.1].trim_end();
            let last = rest.chars().next_back().map_or(0, kind);
            (p.0, rest.trim_end_matches(|c| kind(c) == last && last != 0).len())
        }
    }

    /// The word at a point.
    pub fn word(&self, p: Pos) -> (Pos, Pos) {
        let l = &self.lines[p.0];
        let Some(k) = l[p.1..].chars().next().or_else(|| l[..p.1].chars().next_back()).map(kind) else { return (p, p) };
        let a = l[..p.1].trim_end_matches(|c| kind(c) == k).len();
        let b = l.len() - l[p.1..].trim_start_matches(|c| kind(c) == k).len();
        ((p.0, a), (p.0, b))
    }

    /// Every place of `words`, big and small letters alike, `most` of them.
    pub fn find(&self, words: &str, most: usize) -> Vec<(Pos, Pos)> {
        let q: Vec<char> = words.chars().flat_map(char::to_lowercase).collect();
        let mut out = Vec::new();
        if q.is_empty() {
            return out;
        }
        for (n, l) in self.lines.iter().enumerate() {
            let mut from = 0;
            while let Some((a, b)) = fits(l, from, &q) {
                out.push(((n, a), (n, b)));
                if out.len() >= most {
                    return out;
                }
                from = b;
            }
        }
        out
    }

    /// Replaces them all as one step that is undone at once.
    pub fn replace_all(&mut self, words: &str, new: &str) -> usize {
        let all = self.find(words, usize::MAX);
        let (Some(first), Some(last)) = (all.first(), all.last()) else { return 0 };
        let (a, b) = (first.0, last.1);
        let (mut out, mut at) = (String::new(), a);
        for (x, y) in &all {
            out.push_str(&self.get(at, *x));
            out.push_str(new);
            at = *y;
        }
        self.replace(a, b, &out, false);
        all.len()
    }
}

/// The first place from `from` on where the small letters `q` stand.
fn fits(l: &str, from: usize, q: &[char]) -> Option<(usize, usize)> {
    if l.is_ascii() && q.iter().all(char::is_ascii) {
        let (b, n) = (l.as_bytes(), q.len());
        return (from..(b.len() + 1).saturating_sub(n)).find(|i| b[*i..*i + n].iter().zip(q).all(|(x, y)| x.to_ascii_lowercase() == *y as u8)).map(|i| (i, i + n));
    }
    for (i, _) in l[from..].char_indices() {
        let start = from + i;
        let mut left = q;
        for (j, c) in l[start..].char_indices() {
            let low: Vec<char> = c.to_lowercase().collect();
            let Some(rest) = left.strip_prefix(low.as_slice()) else { break };
            left = rest;
            if left.is_empty() {
                return Some((start, start + j + c.len_utf8()));
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_read_is_written_back() {
        for b in [b"a\r\nb\r\n".as_slice(), b"a\nb", b"", b"a\rb", b"a\r\nb\nc\r\n", "\u{feff}h\u{e9}\r\n".as_bytes(), b"\xff\xfeh\0i\0\n\0", b"\xfe\xff\0h\0i", b"caf\xe9\r\n"] {
            assert_eq!(Text::read(b).bytes(), b, "{b:?}");
        }
        // A letter Windows' old page has not.
        let mut t = Text::read(b"caf\xe9");
        assert_eq!(t.code, Code::Ansi);
        t.insert("\u{4f60}");
        assert_eq!(t.bytes(), "\u{4f60}caf\u{e9}".as_bytes());
    }

    #[test]
    fn everything_comes_back() {
        let mut t = Text::read(b"one\ntwo\nthree");
        assert!(!t.dirty());
        t.put((0, 3), false);
        for c in ["a", "b", "\n", "c"] {
            t.insert(c);
        }
        assert_eq!(t.lines, ["oneab", "c", "two", "three"]);
        (t.from, t.at) = ((0, 1), (3, 2));
        t.insert("X\r\nY");
        assert_eq!(t.lines, ["oX", "Yree"]);
        assert_eq!(t.at, (1, 1));
        t.back(false);
        assert_eq!((t.lines.len(), t.part()), (4, ((0, 1), (3, 2))));
        for _ in 0..3 {
            t.back(false);
        }
        assert_eq!(t.lines, ["one", "two", "three"]);
        assert!(!t.dirty());
        for _ in 0..4 {
            t.back(true);
        }
        assert_eq!(t.lines, ["oX", "Yree"]);
        t.is_saved();
        t.back(false);
        assert!(t.dirty());
        t.insert("new");
        assert!(t.dirty());
    }

    #[test]
    fn words_and_places() {
        let mut t = Text::read("fn main() { \u{c4}pfel }\n  let x".as_bytes());
        assert_eq!(t.leap((0, 0), true), (0, 3));
        assert_eq!(t.leap((0, 3), true), (0, 7));
        assert_eq!(t.leap((1, 0), false), (0, t.lines[0].len()));
        assert_eq!(t.word((0, 4)), ((0, 3), (0, 7)));
        assert_eq!(t.find("\u{e4}PF", 9), [((0, 12), (0, 16))]);
        assert_eq!(t.find("MAIN", 9), [((0, 3), (0, 7))]);
        assert_eq!(t.replace_all("e", "ee"), 2);
        assert_eq!(t.lines, ["fn main() { \u{c4}pfeel }", "  leet x"]);
        t.back(false);
        assert_eq!(t.lines[1], "  let x");
    }

    #[test]
    fn duplicate_move_goto_and_counts() {
        let mut t = Text::read(b"one\ntwo three\nfour");
        // Selection counts
        (t.from, t.at) = ((1, 0), (1, 9));
        assert_eq!(t.selection_counts(), (1, 9, 2));
        (t.from, t.at) = ((0, 0), (2, 4));
        assert_eq!(t.selection_counts(), (3, 16, 4));

        // Duplicate single line
        t.put((1, 2), false);
        t.duplicate_lines();
        assert_eq!(t.lines, ["one", "two three", "two three", "four"]);
        assert_eq!(t.at, (2, 2));
        t.back(false);
        assert_eq!(t.lines, ["one", "two three", "four"]);

        // Move line up and down
        t.put((1, 1), false);
        assert!(t.move_lines(false));
        assert_eq!(t.lines, ["two three", "one", "four"]);
        assert_eq!(t.at, (0, 1));
        assert!(!t.move_lines(false));
        assert!(t.move_lines(true));
        assert_eq!(t.lines, ["one", "two three", "four"]);
        assert_eq!(t.at, (1, 1));
        t.back(false);
        assert_eq!(t.lines, ["two three", "one", "four"]);

        // Go to line clamps cleanly
        t.go_to_line(2);
        assert_eq!(t.at, (1, 0));
        t.go_to_line(999);
        assert_eq!(t.at, (2, 0));
        t.go_to_line(0);
        assert_eq!(t.at, (0, 0));
    }
}

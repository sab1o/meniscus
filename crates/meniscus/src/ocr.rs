//! The words in a picture, where they stand, and what a hand that is drawn over them takes. Read by
//! the recogniser that is part of Windows: nothing leaves the computer.

use ui::{Point, Rect};
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx, CoUninitialize};
use windows::Graphics::Imaging::{BitmapPixelFormat, SoftwareBitmap};
use windows::Media::Ocr::OcrEngine;
use windows::Storage::Streams::DataWriter;
use windows_core::Result;

#[derive(Clone, Debug)]
pub struct Word {
    pub text: String,
    /// In pixels of the picture.
    pub at: Rect,
    /// Lines are counted through the whole picture, and stand together in blocks.
    pub line: usize,
    pub block: usize,
}

/// In the order they are read: block for block, line for line.
#[derive(Clone, Default, Debug)]
pub struct Read {
    pub words: Vec<Word>,
    /// Around each block.
    blocks: Vec<Rect>,
}

/// Longest side Windows takes.
pub fn most() -> u32 {
    OcrEngine::MaxImageDimension().unwrap_or(2600)
}

/// The same picture `n` times as large. Small letters are read better.
fn larger(px: &[u8], (w, h): (usize, usize), n: usize) -> Vec<u8> {
    let (tw, th) = (w * n, h * n);
    let mut out = vec![0u8; tw * th * 4];
    // Between the middles of the pixels.
    let steps = |long: usize| -> Vec<(usize, usize, u32)> {
        (0..long * n)
            .map(|i| {
                let at = ((i as f32 + 0.5) / n as f32 - 0.5).max(0.0);
                let a = at as usize;
                (a, (a + 1).min(long - 1), ((at - a as f32) * 256.0) as u32)
            })
            .collect()
    };
    let (across, down) = (steps(w), steps(h));
    let part = th.div_ceil(4).max(1);
    std::thread::scope(|s| {
        for (i, rows) in out.chunks_mut(part * tw * 4).enumerate() {
            let (across, down) = (&across, &down);
            s.spawn(move || {
                for (y, row) in rows.chunks_mut(tw * 4).enumerate() {
                    let (a, b, t) = down[i * part + y];
                    let (a, b) = (&px[a * w * 4..], &px[b * w * 4..]);
                    for (to, &(l, r, u)) in row.chunks_exact_mut(4).zip(across) {
                        for c in 0..3 {
                            let mix = |row: &[u8]| u32::from(row[l * 4 + c]) * (256 - u) + u32::from(row[r * 4 + c]) * u;
                            to[c] = ((mix(a) * (256 - t) + mix(b) * t) >> 16) as u8;
                        }
                        to[3] = 255;
                    }
                }
            });
        }
    });
    out
}

/// Every screen of a picture of all of them. For a thread that may take its time.
pub fn screens(px: &[u8], (w, h): (u32, u32), all: &[Rect]) -> Read {
    let lines = std::thread::scope(|s| {
        let parts: Vec<_> = all
            .iter()
            .map(|r| {
                s.spawn(move || {
                    let (x0, y0) = (r.x.max(0.0) as usize, r.y.max(0.0) as usize);
                    let (x1, y1) = ((r.right() as usize).min(w as usize), (r.bottom() as usize).min(h as usize));
                    let mut part = Vec::with_capacity((x1 - x0) * (y1 - y0) * 4);
                    (y0..y1).for_each(|y| part.extend_from_slice(&px[(y * w as usize + x0) * 4..(y * w as usize + x1) * 4]));
                    // SAFETY: COM of this thread, balanced here.
                    let com = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_ok();
                    let mut got = lines(&part, (x1 - x0) as u32, (y1 - y0) as u32).unwrap_or_default();
                    if com {
                        // SAFETY: as above.
                        unsafe { CoUninitialize() };
                    }
                    got.iter_mut().flatten().for_each(|w| w.1 = Rect::new(w.1.x + x0 as f32, w.1.y + y0 as f32, w.1.w, w.1.h));
                    got
                })
            })
            .collect();
        parts.into_iter().flat_map(|p| p.join().unwrap_or_default()).collect()
    });
    Read::of(lines)
}

type Line = Vec<(String, Rect)>;

fn lines(px: &[u8], w: u32, h: u32) -> Result<Vec<Line>> {
    let n = if w.max(h) * 2 <= most() && w * h <= 3 << 20 { 2 } else { 1 };
    let big;
    let px = if n == 1 { &px[..(w * h * 4) as usize] } else { big = larger(px, (w as usize, h as usize), n as usize); &big };
    let to = DataWriter::new()?;
    to.WriteBytes(px)?;
    let picture = SoftwareBitmap::CreateCopyFromBuffer(&to.DetachBuffer()?, BitmapPixelFormat::Bgra8, (w * n) as i32, (h * n) as i32)?;
    let engine = OcrEngine::TryCreateFromUserProfileLanguages()?;
    let mut lines = Vec::new();
    let got = engine.RecognizeAsync(&picture)?.join()?;
    // None where it saw no tilt.
    let tilt = got.TextAngle().and_then(|a| a.Value()).unwrap_or(0.0) as f32;
    let mid = Point { x: w as f32 / 2.0, y: h as f32 / 2.0 };
    for line in got.Lines()? {
        let mut words = Vec::new();
        for word in line.Words()? {
            let (r, k) = (word.BoundingRect()?, 1.0 / n as f32);
            words.push((word.Text()?.to_string_lossy(), tilted(Rect::new(r.X * k, r.Y * k, r.Width * k, r.Height * k), tilt, mid)));
        }
        lines.push(words);
    }
    Ok(lines)
}

/// Windows straightens a picture it takes for tilted, at times one that is not, and says where the
/// words stand in that. This is where such a box stands in the picture itself: turned by `tilt`
/// degrees around its middle.
fn tilted(r: Rect, tilt: f32, mid: Point) -> Rect {
    let (s, c) = tilt.to_radians().sin_cos();
    let (x, y) = (r.center().x - mid.x, r.center().y - mid.y);
    Rect::around(Point { x: mid.x + x * c - y * s, y: mid.y + x * s + y * c }, r.w, r.h)
}

fn around(a: Rect, b: Rect) -> Rect {
    let (x, y) = (a.x.min(b.x), a.y.min(b.y));
    Rect::new(x, y, a.right().max(b.right()) - x, a.bottom().max(b.bottom()) - y)
}

/// Letters that stand without blanks between their words.
fn close(c: char) -> bool {
    matches!(c as u32, 0x3000..=0x30FF | 0x3400..=0x9FFF | 0xF900..=0xFAFF | 0xFF00..=0xFFEF)
}

impl Read {
    pub fn of(lines: Vec<Vec<(String, Rect)>>) -> Self {
        // A wide gap within a line is one between columns.
        let mut parts: Vec<(Rect, Vec<(String, Rect)>)> = Vec::new();
        for line in lines {
            let mut last: Option<Rect> = None;
            for (text, r) in line {
                if last.is_some_and(|l| r.x - l.right() < 1.6 * l.h.max(r.h)) && let Some(p) = parts.last_mut() {
                    p.0 = around(p.0, r);
                    p.1.push((text, r));
                } else {
                    parts.push((r, vec![(text, r)]));
                }
                last = Some(r);
            }
        }
        parts.sort_by(|a, b| a.0.y.total_cmp(&b.0.y));
        // Lines close below one another, of about one size, are a block.
        let mut blocks: Vec<(Rect, Vec<usize>)> = Vec::new();
        for (i, (r, _)) in parts.iter().enumerate() {
            let fits = |b: &(Rect, Vec<usize>)| {
                let l = parts[b.1[b.1.len() - 1]].0;
                let (small, large) = (l.h.min(r.h), l.h.max(r.h));
                r.y - l.bottom() < 0.9 * large && r.y > l.y + 0.5 * l.h && large < 1.7 * small && (r.x - l.x).abs() < 3.0 * large && r.x < l.right() && r.right() > l.x
            };
            match blocks.iter_mut().rev().find(|b| fits(b)) {
                Some(b) => {
                    b.0 = around(b.0, *r);
                    b.1.push(i);
                }
                None => blocks.push((*r, vec![i])),
            }
        }
        let mut out = Self::default();
        let mut line = 0;
        for (n, (r, lines)) in blocks.into_iter().enumerate() {
            out.blocks.push(r);
            for i in lines {
                out.words.extend(std::mem::take(&mut parts[i].1).into_iter().map(|(text, at)| Word { text, at, line, block: n }));
                line += 1;
            }
        }
        out
    }

    /// The word under `p`, with a little room around it.
    pub fn over(&self, p: Point) -> Option<usize> {
        self.words.iter().position(|w| {
            let r = w.at.grown(w.at.h * 0.2);
            p.x >= r.x && p.x < r.right() && p.y >= r.y && p.y < r.bottom()
        })
    }

    /// How far `p` is into the words of `block`: before which of them it stands.
    fn into(&self, block: usize, p: Point) -> usize {
        let words = self.words.iter().enumerate().filter(|(_, w)| w.block == block);
        let mut at = 0;
        for (i, w) in words {
            let (above, beside) = (p.y > w.at.bottom() + w.at.h * 0.15, p.y > w.at.y - w.at.h * 0.15 && p.x > w.at.center().x);
            if above || beside {
                at = i + 1;
            }
            at = at.max(self.first(block));
        }
        at.max(self.first(block))
    }

    fn first(&self, block: usize) -> usize {
        self.words.iter().position(|w| w.block == block).unwrap_or(0)
    }

    /// What a hand from `a` to `b` takes: from word to word within a block as in any text, and all of
    /// the blocks in between where it goes on into others.
    pub fn taken(&self, a: Point, b: Point) -> Vec<usize> {
        let box_ = around(Rect::new(a.x, a.y, 0.0, 0.0), Rect::new(b.x, b.y, 0.0, 0.0));
        let meets = |r: Rect| r.x <= box_.right() && r.right() >= box_.x && r.y <= box_.bottom() && r.bottom() >= box_.y;
        let near = |p: Point| self.blocks.iter().position(|r| r.grown(6.0).x <= p.x && r.grown(6.0).right() >= p.x && r.grown(6.0).y <= p.y && r.grown(6.0).bottom() >= p.y);
        let (from, to) = (near(a), near(b));
        let mut out = Vec::new();
        for (n, r) in self.blocks.iter().enumerate() {
            let own: Vec<usize> = (0..self.words.len()).filter(|i| self.words[*i].block == n).collect();
            if from == Some(n) && (to == Some(n) || self.blocks.iter().filter(|r| meets(**r)).count() == 1) {
                let (mut s, mut e) = (self.into(n, a), self.into(n, b));
                if s > e {
                    (s, e) = (e, s);
                }
                // The word under the hand belongs to it from its first letter on.
                for p in [a, b] {
                    if let Some(i) = self.over(p).filter(|i| own.contains(i)) {
                        (s, e) = (s.min(i), e.max(i + 1));
                    }
                }
                return (s..e).collect();
            }
            if !meets(*r) {
                continue;
            }
            // Of a block at either end only what lies on the way.
            let (top, low) = if a.y <= b.y { (a, b) } else { (b, a) };
            let (s, e) = (if near(top) == Some(n) { self.into(n, top) } else { own[0] }, if near(low) == Some(n) { self.into(n, low) } else { own[own.len() - 1] + 1 });
            out.extend(s..e);
        }
        out
    }

    /// The words as they would be typed.
    pub fn text(&self, which: impl IntoIterator<Item = usize>) -> String {
        joined(which.into_iter().filter_map(|i| self.words.get(i)).map(|w| (w, w.text.as_str())))
    }

    pub fn all(&self) -> String {
        self.text(0..self.words.len())
    }

    /// The line a word stands in.
    pub fn line(&self, i: usize) -> Vec<usize> {
        let n = self.words[i].line;
        (0..self.words.len()).filter(|i| self.words[*i].line == n).collect()
    }

    /// One mark for the words of a line that stand side by side.
    pub fn marks(&self, which: &[usize]) -> Vec<Rect> {
        let mut out: Vec<(usize, Rect)> = Vec::new();
        for &i in which {
            let Some(w) = self.words.get(i) else { continue };
            match out.last_mut() {
                Some((line, r)) if *line == w.line => *r = around(*r, w.at),
                _ => out.push((w.line, w.at)),
            }
        }
        out.into_iter().map(|o| o.1).collect()
    }
}

/// A place between two letters: before letter `at` of word `word`.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub struct Caret {
    pub word: usize,
    pub at: usize,
}

/// What a hand takes at once: one click, two, or three.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Grain {
    Letter,
    Word,
    Line,
}

/// About how wide a letter is beside others. Windows says where words stand, not their letters.
fn wide(c: char) -> f32 {
    match c {
        'i' | 'I' | 'l' | 'j' | '.' | ',' | ':' | ';' | '\'' | '|' | '!' => 0.5,
        'f' | 't' | 'r' | '(' | ')' | '[' | ']' | '1' => 0.7,
        'm' | 'w' | 'M' | 'W' | '@' => 1.5,
        c if c.is_uppercase() => 1.2,
        _ => 1.0,
    }
}

impl Word {
    fn letters(&self) -> usize {
        self.text.chars().count()
    }

    /// Where the place before letter `at` is, from the left.
    fn x(&self, at: usize) -> f32 {
        let all: f32 = self.text.chars().map(wide).sum();
        let before: f32 = self.text.chars().take(at).map(wide).sum();
        self.at.x + self.at.w * before / all.max(0.1)
    }

    fn part(&self, from: usize, to: usize) -> &str {
        let byte = |n: usize| self.text.char_indices().nth(n).map_or(self.text.len(), |c| c.0);
        &self.text[byte(from)..byte(to.max(from))]
    }
}

/// Selecting by letters, across lines, as in any text.
impl Read {
    /// The boxes of the pictures read smaller than they are.
    pub fn scale(&mut self, k: f32) {
        let by = |r: &mut Rect| *r = Rect::new(r.x * k, r.y * k, r.w * k, r.h * k);
        self.words.iter_mut().for_each(|w| by(&mut w.at));
        self.blocks.iter_mut().for_each(by);
    }

    /// The words of each line, and the box around them.
    fn rows(&self) -> impl Iterator<Item = (std::ops::Range<usize>, Rect)> + '_ {
        let mut from = 0;
        self.words.chunk_by(|a, b| a.line == b.line).map(move |words| {
            let range = from..from + words.len();
            from = range.end;
            (range, words.iter().skip(1).fold(words[0].at, |r, w| around(r, w.at)))
        })
    }

    /// The line `p` is on, and its box.
    pub fn line_under(&self, p: Point) -> Option<(usize, Rect)> {
        self.rows().find_map(|(words, r)| {
            let near = r.grown(r.h * 0.2);
            let on = p.x >= near.x && p.x < near.right() && p.y >= near.y && p.y < near.bottom();
            on.then(|| (self.words[words.start].line, r))
        })
    }

    /// The words of the line nearest to `p`, and its box.
    fn nearest(&self, p: Point) -> Option<(std::ops::Range<usize>, Rect)> {
        // Along a line before off it.
        let far = |r: &Rect| {
            let (dx, dy) = ((r.x - p.x).max(p.x - r.right()).max(0.0), (r.y - p.y).max(p.y - r.bottom()).max(0.0));
            dx * dx + 9.0 * dy * dy
        };
        self.rows().min_by(|a, b| far(&a.1).total_cmp(&far(&b.1)))
    }

    /// The place in the text nearest to `p`: below a line its end, above it its start.
    pub fn caret(&self, p: Point) -> Option<Caret> {
        let (words, r) = self.nearest(p)?;
        let (first, last) = (Caret { word: words.start, at: 0 }, Caret { word: words.end - 1, at: self.words[words.end - 1].letters() });
        if p.y < r.y - r.h * 0.5 {
            return Some(first);
        }
        if p.y > r.bottom() + r.h * 0.5 {
            return Some(last);
        }
        let places = words.flat_map(|i| (0..=self.words[i].letters()).map(move |at| Caret { word: i, at }));
        places.min_by(|a, b| (self.words[a.word].x(a.at) - p.x).abs().total_cmp(&(self.words[b.word].x(b.at) - p.x).abs()))
    }

    /// What one, two or three clicks at `p` take: a place, its word, its line.
    pub fn grab(&self, p: Point, grain: Grain) -> Option<(Caret, Caret)> {
        let caret = self.caret(p)?;
        let whole = |i: usize| (Caret { word: i, at: 0 }, Caret { word: i, at: self.words[i].letters() });
        Some(match grain {
            Grain::Letter => (caret, caret),
            Grain::Word => {
                let (words, _) = self.nearest(p)?;
                let off = |i: &usize| (self.words[*i].at.x - p.x).max(p.x - self.words[*i].at.right()).max(0.0);
                whole(words.min_by(|a, b| off(a).total_cmp(&off(b)))?)
            }
            Grain::Line => {
                let (words, _) = self.nearest(p)?;
                (whole(words.start).0, whole(words.end - 1).1)
            }
        })
    }

    pub fn everything(&self) -> Option<(Caret, Caret)> {
        let last = self.words.len().checked_sub(1)?;
        Some((Caret { word: 0, at: 0 }, Caret { word: last, at: self.words[last].letters() }))
    }

    /// The words between two places, each cut to what lies between them.
    fn cut(&self, (a, b): (Caret, Caret)) -> impl Iterator<Item = (&Word, usize, usize)> {
        let (a, b) = (a.min(b), a.max(b));
        (a.word..=b.word).filter_map(move |i| {
            let w = self.words.get(i)?;
            let (from, to) = (if i == a.word { a.at } else { 0 }, if i == b.word { b.at } else { w.letters() });
            (from < to).then_some((w, from, to))
        })
    }

    /// What lies between two places, as it would be typed.
    pub fn between(&self, ends: (Caret, Caret)) -> String {
        joined(self.cut(ends).map(|(w, from, to)| (w, w.part(from, to))))
    }

    /// One mark for each line of what lies between two places.
    pub fn spans(&self, ends: (Caret, Caret)) -> Vec<Rect> {
        let mut out: Vec<(usize, Rect)> = Vec::new();
        for (w, from, to) in self.cut(ends) {
            let r = Rect::new(w.x(from), w.at.y, w.x(to) - w.x(from), w.at.h);
            match out.last_mut() {
                Some((line, all)) if *line == w.line => *all = around(*all, r),
                _ => out.push((w.line, r)),
            }
        }
        out.into_iter().map(|o| o.1).collect()
    }

    /// The box of every line.
    pub fn line_boxes(&self) -> Vec<(usize, Rect)> {
        self.rows().map(|(words, r)| (self.words[words.start].line, r)).collect()
    }
}

/// Words with what stands between them: a blank, nothing, or a new line.
fn joined<'a>(words: impl Iterator<Item = (&'a Word, &'a str)>) -> String {
    let mut out = String::new();
    let mut last: Option<&Word> = None;
    for (w, text) in words {
        if let Some(l) = last {
            let tight = l.text.chars().last().is_some_and(close) && w.text.chars().next().is_some_and(close);
            out.push_str(if l.line != w.line { "\r\n" } else if tight { "" } else { " " });
        }
        out.push_str(text);
        last = Some(w);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use ui::point;

    fn line(x: f32, y: f32, words: &str) -> Vec<(String, Rect)> {
        let mut x = x;
        words
            .split(' ')
            .map(|w| {
                let r = Rect::new(x, y, w.len() as f32 * 8.0, 14.0);
                x += r.w + 5.0;
                (w.to_string(), r)
            })
            .collect()
    }

    #[test]
    fn letters_are_taken_across_lines() {
        let mut r = Read::of(vec![line(10.0, 100.0, "Hello wide world"), line(10.0, 120.0, "and again")]);
        let word = |r: &Read, w: &str| r.words.iter().find(|x| x.text == w).unwrap().at;
        let (wide, again) = (word(&r, "wide"), word(&r, "again"));
        // From the middle of a word to the middle of one in the next line, either way round.
        let (a, b) = (r.caret(point(wide.center().x, wide.center().y)).unwrap(), r.caret(point(again.center().x, again.center().y)).unwrap());
        assert!(a < b);
        let got = r.between((a, b));
        assert_eq!(got, r.between((b, a)));
        assert!(got.starts_with("de world\r\nand ag") || got.starts_with("e world\r\nand ag"), "{got:?}");
        assert_eq!(r.spans((a, b)).len(), 2);
        // Above everything is its start, below everything its end.
        let ends = (r.caret(point(300.0, 0.0)).unwrap(), r.caret(point(0.0, 900.0)).unwrap());
        assert_eq!(Some(ends), r.everything());
        assert_eq!(r.between(ends), "Hello wide world\r\nand again");
        let take = |p: Rect, g| r.between(r.grab(p.center(), g).unwrap());
        assert_eq!(take(wide, Grain::Word), "wide");
        assert_eq!(take(wide, Grain::Line), "Hello wide world");
        assert_eq!(take(wide, Grain::Letter), "");
        assert_eq!(r.line_under(point(wide.right() + 2.0, wide.center().y)).map(|l| l.0), Some(0), "the blank belongs to its line");
        assert!(r.line_under(point(500.0, 100.0)).is_none());
        r.scale(2.0);
        assert_eq!(word(&r, "wide").h, 28.0);
    }

    #[test]
    fn words_stand_where_they_are_in_a_picture_taken_for_tilted() {
        // As Windows gave them for a screenshot of 1508 by 935 that it took for tilted by 5.3 degrees.
        let mid = point(754.0, 467.5);
        for (given, is) in [((104.0, 345.0), (118.0, 285.0)), ((121.0, 114.0), (156.0, 57.0)), ((1318.0, 866.0), (1278.0, 916.0))] {
            let r = tilted(Rect::around(point(given.0, given.1), 40.0, 12.0), 5.3, mid);
            assert!((r.center().x - is.0).abs() < 2.0 && (r.center().y - is.1).abs() < 2.0, "{r:?} is not at {is:?}");
            assert_eq!((r.w.round(), r.h.round()), (40.0, 12.0));
        }
        let r = Rect::new(10.0, 20.0, 30.0, 12.0);
        assert_eq!(tilted(r, 0.0, mid), r);
    }

    #[test]
    fn words_are_taken_as_in_a_text() {
        // A sidebar, and a paragraph beside it.
        let all = vec![line(10.0, 100.0, "Desktop"), line(200.0, 100.0, "One two three"), line(200.0, 120.0, "four five six"), line(10.0, 160.0, "Music")];
        let r = Read::of(all);
        assert_eq!(r.blocks.len(), 3);
        let at = |w: &str| r.words.iter().find(|x| x.text == w).unwrap().at.center();
        assert_eq!(r.text(r.taken(at("two"), at("five"))), "two three\r\nfour five");
        assert_eq!(r.text(r.taken(at("five"), at("two"))), "two three\r\nfour five");
        assert_eq!(r.text(r.taken(at("two"), at("two"))), "two");
        // From beside the words over all of them, and only them.
        assert_eq!(r.text(r.taken(point(190.0, 90.0), point(500.0, 140.0))), "One two three\r\nfour five six");
        assert!(r.taken(point(600.0, 10.0), point(700.0, 20.0)).is_empty());
        assert_eq!(r.marks(&r.taken(at("two"), at("five"))).len(), 2);
        assert_eq!(r.line(r.over(at("six")).unwrap()).len(), 3);
        assert_eq!(r.all().lines().count(), 4);
        let read = Read::of(vec![vec![("\u{65e5}".into(), Rect::new(0.0, 0.0, 14.0, 14.0)), ("\u{672c}".into(), Rect::new(16.0, 0.0, 14.0, 14.0))]]);
        assert_eq!(read.all(), "\u{65e5}\u{672c}");
    }

    /// `MENISCUS_READ=<picture> cargo test -- --ignored --nocapture reads_a_picture`
    #[test]
    #[ignore = "reads a picture of yours"]
    fn reads_a_picture() {
        println!("no side longer than {}", most());
        // SAFETY: COM of this thread.
        unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED).ok().unwrap() };
        let photo = crate::viewer::read_whole(&std::env::var("MENISCUS_READ").unwrap()).unwrap();
        for _ in 0..3 {
            let t = std::time::Instant::now();
            let r = lines(&photo.0, photo.1, photo.2).map(Read::of).unwrap();
            println!("{:?}, {} words", t.elapsed(), r.words.len());
        }
        println!("{}", lines(&photo.0, photo.1, photo.2).map(Read::of).unwrap().all());
    }
}

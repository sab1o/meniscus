//! Looking for words inside files: plain text and code, and the words of Word, Excel and PowerPoint
//! files. Several threads of low priority read while the folders are still being listed, and all of
//! it stops at the next key. PDFs are not read: their letters cannot be had cheaply.

use super::folder::{self, Got, HOME, Post, Row};
use super::{look, zip};
use std::io::Read;
use std::os::windows::fs::MetadataExt;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering::Relaxed};
use std::sync::mpsc::{Receiver, channel};
use std::sync::{Arc, Mutex};
use std::time::Instant;
use windows::Win32::System::Threading::{GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_BELOW_NORMAL};

const LARGEST: u64 = 50 << 20;
const MOST: usize = 3000;
/// How much of a line is shown.
const SHOWN: usize = 160;
/// Kept in the cloud or away: reading one would fetch it.
const AWAY: u32 = 0x1000 | 0x4_0000 | 0x40_0000;

/// The line that has the words, and where they stand in it.
#[derive(Debug, Default, PartialEq)]
pub struct Line {
    pub text: String,
    pub marks: Vec<(usize, usize)>,
}

/// The small letter of each, one for one, so that places stay places.
fn fold(s: &str) -> String {
    if s.is_ascii() {
        return s.to_ascii_lowercase();
    }
    s.chars().map(|c| c.to_lowercase().next().unwrap_or(c)).collect()
}

/// What is looked for: every one of the words.
pub fn words_of(query: &str) -> Vec<String> {
    query.split_whitespace().map(fold).collect()
}

/// Where `words` stand in `text`, as bytes of it: in order, none upon another.
fn marks(text: &str, words: &[String]) -> Vec<(usize, usize)> {
    let low = fold(text);
    // Where each letter of the small text begins in the other one.
    let places: Vec<(usize, usize)> = low.char_indices().map(|c| c.0).zip(text.char_indices().map(|c| c.0)).collect();
    let back = |at: usize| places.binary_search_by_key(&at, |p| p.0).map_or(text.len(), |i| places[i].1);
    let mut all: Vec<(usize, usize)> = words.iter().flat_map(|w| low.match_indices(w.as_str()).map(|(i, m)| (i, i + m.len()))).collect();
    all.sort_unstable();
    let mut out: Vec<(usize, usize)> = Vec::new();
    for (a, b) in all {
        let (a, b) = (back(a), back(b));
        match out.last_mut() {
            Some(last) if a <= last.1 => last.1 = last.1.max(b),
            _ => out.push((a, b)),
        }
    }
    out
}

/// The line of `text` with the most of the words, if the whole of it has them all.
fn best(text: &str, words: &[String]) -> Option<Line> {
    let low = fold(text);
    let first: Vec<usize> = words.iter().map(|w| low.find(w.as_str())).collect::<Option<_>>()?;
    // Only lines where one of the words comes first can be the best that is worth looking for.
    let lines: Vec<&str> = first.iter().map(|at| low[..*at].matches('\n').count()).filter_map(|n| text.split('\n').nth(n)).collect();
    let score = |l: &str| {
        let l = fold(l);
        words.iter().filter(|w| l.contains(w.as_str())).count()
    };
    let line = lines.iter().copied().rev().max_by_key(|l| score(l))?;
    let line: String = line.chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
    let line = line.trim();
    // So much of it that the first of the words is in sight.
    let at = marks(line, words).first().map_or(0, |m| line[..m.0].chars().count());
    let from = at.saturating_sub(24);
    let mut shown: String = line.chars().skip(from).take(SHOWN).collect();
    if from > 0 {
        shown.insert(0, '\u{2026}');
    }
    Some(Line { marks: marks(&shown, words), text: shown })
}

/// The text between the tags, a line for each paragraph.
fn plain_of(xml: &str, out: &mut String) {
    let mut rest = xml;
    while let Some(open) = rest.find('<') {
        unescape(&rest[..open], out);
        let Some(close) = rest[open..].find('>') else { return };
        let tag = &rest[open + 1..open + close];
        if matches!(tag, "/w:p" | "/a:p" | "/si" | "w:br/" | "a:br/") {
            out.push('\n');
        } else if tag == "w:tab/" {
            out.push(' ');
        }
        rest = &rest[open + close + 1..];
    }
}

fn unescape(s: &str, out: &mut String) {
    let mut rest = s;
    while let Some(i) = rest.find('&') {
        out.push_str(&rest[..i]);
        rest = &rest[i..];
        let Some(end) = rest.find(';').filter(|e| *e < 10) else { break };
        let c = match &rest[1..end] {
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            n => n.strip_prefix('#').and_then(|n| n.strip_prefix('x').map_or_else(|| n.parse().ok(), |h| u32::from_str_radix(h, 16).ok())).and_then(char::from_u32),
        };
        match c {
            Some(c) => out.push(c),
            None => out.push_str(&rest[..=end]),
        }
        rest = &rest[end + 1..];
    }
    out.push_str(rest);
}

/// The words of a document of Office, which is a ZIP of XML.
fn office(path: &Path, ext: &str) -> Option<String> {
    let wanted = |name: &str| match ext {
        "docx" => name.starts_with("word/") && name.ends_with(".xml") && ["document", "header", "footer", "footnotes"].iter().any(|p| name[5..].starts_with(p)),
        "xlsx" => name == "xl/sharedStrings.xml",
        _ => name.starts_with("ppt/slides/slide") && name.ends_with(".xml"),
    };
    let mut out = String::new();
    for bytes in zip::parts(path, &wanted, LARGEST).ok()? {
        plain_of(&String::from_utf8_lossy(&bytes), &mut out);
        out.push('\n');
    }
    Some(out)
}

/// Kinds that are never text: not even opened.
fn sealed(ext: &str) -> bool {
    matches!(ext, "exe" | "dll" | "sys" | "msi" | "lnk" | "pdf" | "jpg" | "jpeg" | "png" | "gif" | "webp" | "bmp" | "ico" | "heic" | "mp3" | "mp4" | "m4a" | "mkv" | "mov" | "avi" | "webm" | "wav" | "flac" | "ogg" | "ttf" | "otf" | "woff" | "woff2" | "iso" | "bin" | "obj" | "pdb" | "lib" | "rlib" | "rmeta") || zip::known(ext)
}

fn read(path: &str, ext: &str) -> Option<String> {
    if matches!(ext, "docx" | "xlsx" | "pptx") {
        return office(Path::new(path), ext);
    }
    let mut file = std::fs::File::open(path).ok()?;
    let mut bytes = Vec::new();
    (&mut file).take(8192).read_to_end(&mut bytes).ok()?;
    let wide = matches!(bytes.get(..2), Some([0xff, 0xfe] | [0xfe, 0xff]));
    // A zero byte near the front: not a text, and the rest is not read.
    if !wide && bytes.contains(&0) {
        return None;
    }
    file.take(LARGEST).read_to_end(&mut bytes).ok()?;
    look::text(&bytes)
}

fn found(row: &Row, words: &[String]) -> Option<Line> {
    best(&read(&row.path, &row.ext)?, words)
}

/// Every file below `root` that could be read, until `active` says no.
fn list(root: String, hidden: bool, active: &dyn Fn() -> bool, give: &dyn Fn(Row)) {
    let mut left = std::collections::VecDeque::from([root]);
    while let Some(dir) = left.pop_front() {
        for e in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
            if !active() {
                return;
            }
            let Ok(m) = e.metadata() else { continue };
            let Some(row) = folder::row(&e, hidden) else { continue };
            if row.dir {
                // Not through links, which may lead round in a circle.
                if m.file_attributes() & 0x400 == 0 {
                    left.push_back(row.path);
                }
            } else if row.size <= LARGEST && m.file_attributes() & AWAY == 0 && !sealed(&row.ext) {
                give(row);
            }
        }
    }
}

/// One thread's part: what it finds is told as it comes, the first at once.
fn work(rows: &Mutex<Receiver<Row>>, words: &[String], active: &dyn Fn() -> bool, count: &AtomicUsize, tell: &dyn Fn(Vec<(Row, Line)>)) {
    let (mut hits, mut told) = (Vec::new(), None::<Instant>);
    loop {
        let next = rows.lock().unwrap_or_else(|e| e.into_inner()).try_recv();
        let row = match next {
            Ok(row) => row,
            Err(e) => {
                if !hits.is_empty() {
                    tell(std::mem::take(&mut hits));
                }
                if e == std::sync::mpsc::TryRecvError::Disconnected {
                    return;
                }
                std::thread::sleep(std::time::Duration::from_millis(1));
                continue;
            }
        };
        if !active() || count.load(Relaxed) >= MOST {
            return;
        }
        if let Some(line) = found(&row, words) {
            count.fetch_add(1, Relaxed);
            hits.push((row, line));
        }
        if !hits.is_empty() && told.is_none_or(|t| t.elapsed().as_millis() > 60) {
            tell(std::mem::take(&mut hits));
            told = Some(Instant::now());
        }
    }
}

/// Everything below `path` with `query` inside, for as long as `now` is still `turn`. The last word of
/// it says that it is through.
pub fn search(path: String, query: String, hidden: bool, turn: u64, now: Arc<AtomicU64>, post: Post) {
    std::thread::spawn(move || {
        let words = words_of(&query);
        let root = if path == HOME { std::env::var("USERPROFILE").unwrap_or_default() } else { path };
        let ended = AtomicBool::new(false);
        let active = || now.load(Relaxed) == turn && !ended.load(Relaxed);
        let (give, rows) = channel();
        let (rows, count) = (Mutex::new(rows), AtomicUsize::new(0));
        let threads = std::thread::available_parallelism().map_or(4, |n| n.get()).min(8);
        std::thread::scope(|s| {
            for _ in 0..threads {
                let post = post.clone();
                let (rows, words, active, count) = (&rows, &words, &active, &count);
                s.spawn(move || {
                    // SAFETY: the priority of this very thread.
                    let _ = unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_BELOW_NORMAL) };
                    if !words.is_empty() {
                        work(rows, words, active, count, &|hits| post.give(Got::Inside(turn, hits, false)));
                    }
                });
            }
            // Enough was found: the rest of the disk is not walked.
            list(root, hidden, &|| active() && count.load(Relaxed) < MOST, &|row| _ = give.send(row));
            drop(give);
        });
        ended.store(true, Relaxed);
        if now.load(Relaxed) == turn {
            post.give(Got::Inside(turn, Vec::new(), true));
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_line_with_the_words_is_shown_and_marked() {
        let words = words_of("Green TEA");
        let line = best("tea\r\nnothing\r\n  some Gr\u{fc}n and green tea here", &words).unwrap();
        assert_eq!(line.text, "some Gr\u{fc}n and green tea here");
        assert_eq!(line.marks.iter().map(|m| &line.text[m.0..m.1]).collect::<Vec<_>>(), ["green", "tea"]);
        assert_eq!(best("only tea", &words), None);
        let far = best(&format!("{}needle{}", "a ".repeat(200), " b".repeat(200)), &words_of("needle")).unwrap();
        assert!(far.text.starts_with('\u{2026}') && far.text.chars().count() <= SHOWN + 1);
        assert_eq!(&far.text[far.marks[0].0..far.marks[0].1], "needle");
        let mut out = String::new();
        plain_of("<w:p><w:r><w:t>Fish &amp; </w:t></w:r><w:r><w:t>chips &#233;</w:t></w:r></w:p><w:p/>", &mut out);
        assert_eq!(out, "Fish & chips \u{e9}\n");
    }

    fn look(dir: &Path, query: &str) -> Vec<String> {
        let (send, got) = channel();
        search(dir.to_string_lossy().into_owned(), query.into(), false, 0, Arc::default(), Post { to: 0, send });
        let mut names = Vec::new();
        while let Ok(Got::Inside(_, hits, done)) = got.recv_timeout(std::time::Duration::from_secs(20)) {
            names.extend(hits.into_iter().map(|h| h.0.name));
            if done {
                break;
            }
        }
        names.sort();
        names
    }

    #[test]
    fn texts_and_documents_are_read_and_the_rest_is_not() {
        let top = std::env::temp_dir().join(format!("meniscus-within-{}", std::process::id()));
        let dir = top.join("d");
        std::fs::create_dir_all(dir.join("deep")).unwrap();
        std::fs::write(dir.join("deep").join("a.rs"), "// the Needle\n").unwrap();
        std::fs::write(dir.join("zero.dat"), b"needle\0").unwrap();
        std::fs::write(dir.join("picture.png"), "needle").unwrap();
        std::fs::write(dir.join("other.txt"), "hay").unwrap();
        let wide: Vec<u8> = [0xff, 0xfe].into_iter().chain("a needle".encode_utf16().flat_map(u16::to_le_bytes)).collect();
        std::fs::write(dir.join("wide.txt"), wide).unwrap();
        // A document: packed by our own packer under the names Word uses.
        let word = top.join("word");
        std::fs::create_dir_all(&word).unwrap();
        std::fs::write(word.join("document.xml"), "<w:p><w:t>one nee</w:t><w:t>dle</w:t></w:p>").unwrap();
        let zipped = zip::pack(&[word.to_string_lossy().into_owned()]).unwrap();
        std::fs::rename(zipped, dir.join("letter.docx")).unwrap();
        assert_eq!(look(&dir, "needle"), ["a.rs", "letter.docx", "wide.txt"]);
        assert_eq!(look(&dir, "needle the"), ["a.rs"]);
        std::fs::remove_dir_all(top).unwrap();
    }

    /// 5,000 files of 32 KB, the word in every tenth and in one deep down:
    /// `cargo test -- --ignored --nocapture within_five`.
    #[test]
    #[ignore = "a measurement"]
    fn within_five_thousand() {
        let top = std::env::temp_dir().join(format!("meniscus-within5-{}", std::process::id()));
        let mut seed = 1u64;
        for i in 0..5000 {
            let mut text = String::new();
            while text.len() < 32 << 10 {
                seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
                text += &format!("line {} of {}\n", seed >> 40, seed >> 58);
            }
            if i % 10 == 0 {
                text += "here lies the needle\n";
            }
            let at = top.join((i / 100).to_string());
            std::fs::create_dir_all(&at).unwrap();
            std::fs::write(at.join(format!("{i}.txt")), text).unwrap();
        }
        for round in 0..4 {
            let (send, got) = channel();
            let start = Instant::now();
            search(top.to_string_lossy().into_owned(), "needle".into(), false, 0, Arc::default(), Post { to: 0, send });
            let (mut n, mut first) = (0, None);
            while let Ok(Got::Inside(_, hits, done)) = got.recv() {
                n += hits.len();
                if n > 0 && first.is_none() {
                    first = Some(start.elapsed());
                }
                if done {
                    break;
                }
            }
            println!("round {round}: {n} files, first {first:.0?}, all {:.0?}", start.elapsed());
        }
        std::fs::remove_dir_all(top).unwrap();
    }
}

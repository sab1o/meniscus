//! What is typed, understood: each word has to be met by the name of a file, by a folder it is in, or, for
//! some words, by what kind of file it is or when it was changed ("pdf last week", "videos in downloads").
//! A word that is such a word is found in names all the same.

use crate::{fold, typo, words};
use std::borrow::Cow;

const PHOTOS: &str = "jpg jpeg png gif webp heic bmp tif tiff avif";
const VIDEOS: &str = "mp4 mkv mov avi webm wmv m4v";
const MUSIC: &str = "mp3 flac wav m4a ogg aac wma opus";
const ARCHIVES: &str = "zip rar 7z tar gz xz zst";
const SHEETS: &str = "xlsx xls ods csv";
const SLIDES: &str = "pptx ppt odp key";
const DAY: i64 = 86_400;

/// The time, and how far from it the clock on the wall is.
#[derive(Clone, Copy, Debug)]
pub struct Clock {
    /// Seconds since 1970.
    pub now: u32,
    pub offset: i64,
}

impl Clock {
    pub fn now() -> Self {
        use windows::Win32::System::SystemInformation::{GetLocalTime, GetSystemTime};
        // SAFETY: plain calls.
        let (utc, here) = unsafe { (GetSystemTime(), GetLocalTime()) };
        let minutes = |t: windows::Win32::Foundation::SYSTEMTIME| days(t.wYear.into(), t.wMonth.into(), t.wDay.into()) * 1440 + i64::from(t.wHour) * 60 + i64::from(t.wMinute);
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() as u32);
        Self { now, offset: (minutes(here) - minutes(utc)) * 60 }
    }

    /// The day it is here, counted from 1970.
    pub fn day(&self) -> i64 {
        (i64::from(self.now) + self.offset).div_euclid(DAY)
    }

    /// The day a time falls on here.
    pub fn day_of(&self, time: u32) -> i64 {
        (i64::from(time) + self.offset).div_euclid(DAY)
    }

    /// From the first of these days to before the last, as times.
    fn span(&self, from: i64, to: i64) -> Want {
        let at = |day: i64| (day * DAY - self.offset).clamp(0, i64::from(u32::MAX)) as u32;
        Want::Time(at(from), at(to))
    }
}

/// Days since 1970 of a date, and the date of such a day.
fn days(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let (era, of) = (y.div_euclid(400), y.rem_euclid(400));
    let day = (153 * ((m + 9) % 12) + 2) / 5 + d - 1;
    era * 146_097 + of * 365 + of / 4 - of / 100 + day - 719_468
}

pub fn date(day: i64) -> (i64, i64, i64) {
    let z = day + 719_468;
    let (era, of) = (z.div_euclid(146_097), z.rem_euclid(146_097));
    let y = (of - of / 1460 + of / 36_524 - of / 146_096) / 365;
    let rest = of - (365 * y + y / 4 - y / 100);
    let m = (5 * rest + 2) / 153;
    let month = if m < 10 { m + 3 } else { m - 9 };
    (y + era * 400 + i64::from(month <= 2), month, rest - (153 * m + 2) / 5 + 1)
}

/// What else than its name meets a word.
#[derive(Clone, PartialEq, Debug)]
pub enum Want {
    /// Files with one of these endings.
    Ends(Cow<'static, str>),
    /// Changed from the first time to before the second.
    Time(u32, u32),
    /// Any file: the largest come first.
    Big,
    /// What lies in a folder that is called so is met as if the file itself were.
    Place,
}

#[derive(Clone, Debug)]
pub struct Term {
    pub word: String,
    pub want: Option<Want>,
}

impl Term {
    /// Whether a name has it only by what it has in writing.
    pub fn plain(&self) -> bool {
        self.want.is_none()
    }

    /// Whether every name that meets it has the word in it, so that it can be looked for by that.
    pub fn written(&self) -> bool {
        match &self.want {
            None => true,
            Some(Want::Ends(e)) => *e == self.word.trim_start_matches('.'),
            Some(_) => false,
        }
    }

    /// Whether the file itself meets it. `name` is folded, `has` says whether the word is written in it.
    pub fn met(&self, name: &[u8], dir: bool, time: u32, has: impl Fn() -> bool) -> bool {
        let ending = || {
            let dot = name.iter().rposition(|b| *b == b'.')?;
            (!dir && dot > 0).then_some(&name[dot + 1..])
        };
        match &self.want {
            None => has(),
            // ".rs" is a file of that kind, not any name with these letters in it.
            Some(Want::Ends(all)) => ending().is_some_and(|e| all.split(' ').any(|a| a.as_bytes() == e)) || !self.word.starts_with('.') && has(),
            Some(Want::Time(from, to)) => (*from..*to).contains(&time) || has(),
            Some(Want::Big) => !dir || has(),
            Some(Want::Place) => has(),
        }
    }
}

/// What was typed.
#[derive(Clone, Debug, Default)]
pub struct Query {
    /// All of it, folded.
    pub all: String,
    pub terms: Vec<Term>,
}

/// More words than this say nothing new.
const TERMS: usize = 16;

fn known(word: &str, clock: Clock) -> Option<Want> {
    let ends = |e: &'static str| Some(Want::Ends(e.into()));
    match word {
        "pdf" => ends("pdf"),
        "pdfs" => ends("pdf"),
        "photos" | "pictures" | "images" => ends(PHOTOS),
        "videos" => ends(VIDEOS),
        "music" | "songs" => ends(MUSIC),
        "zip" | "zips" | "archives" => ends(ARCHIVES),
        "spreadsheets" => ends(SHEETS),
        "presentations" | "slides" => ends(SLIDES),
        "downloads" | "desktop" | "documents" | "screenshots" => Some(Want::Place),
        "today" => Some(clock.span(clock.day(), clock.day() + 1)),
        "yesterday" => Some(clock.span(clock.day() - 1, clock.day())),
        "this week" | "last week" => {
            // 1970 began on a Thursday; a week begins on Monday.
            let monday = clock.day() - (clock.day() + 3).rem_euclid(7);
            let from = if word == "this week" { monday } else { monday - 7 };
            Some(clock.span(from, from + 7))
        }
        "this month" | "last month" => {
            let (y, m, _) = date(clock.day());
            let n = y * 12 + m - 1 - i64::from(word == "last month");
            let first = |n: i64| days(n.div_euclid(12), n.rem_euclid(12) + 1, 1);
            Some(clock.span(first(n), first(n + 1)))
        }
        "this year" | "last year" => {
            let y = date(clock.day()).0 - i64::from(word == "last year");
            Some(clock.span(days(y, 1, 1), days(y + 1, 1, 1)))
        }
        "big files" | "large files" => Some(Want::Big),
        _ => {
            let ending = word.strip_prefix('.')?;
            (!ending.is_empty() && ending.len() <= 8 && ending.bytes().all(|b| b.is_ascii_alphanumeric())).then(|| Want::Ends(ending.to_string().into()))
        }
    }
}

impl Query {
    pub fn new(q: &str, clock: Clock) -> Self {
        let typed = words(q);
        let mut terms = Vec::new();
        let mut i = 0;
        while i < typed.len() && terms.len() < TERMS {
            let two = typed.get(i + 1).map(|next| format!("{} {next}", typed[i]));
            let pair = two.and_then(|t| known(&t, clock).map(|w| (t, w)));
            i += 1 + usize::from(pair.is_some());
            let term = match pair {
                Some((word, want)) => Term { word, want: Some(want) },
                None => {
                    let word = typed[i - 1].clone();
                    let want = known(&word, clock);
                    // The folder is called so, and each of them in it.
                    let word = if word == "screenshots" { "screenshot".into() } else { word };
                    Term { word, want }
                }
            };
            terms.push(term);
        }
        // Beside a word for a kind or a time, these only join or say how large.
        if terms.iter().any(|t| t.want.is_some()) {
            for t in &mut terms {
                if t.want.is_none() && (t.word == "big" || t.word == "large") {
                    t.want = Some(Want::Big);
                }
            }
            terms.retain(|t| !["in", "from", "of", "my", "files", "file"].contains(&t.word.as_str()));
        }
        Self { all: fold(q.trim()), terms }
    }

    pub fn big(&self) -> bool {
        self.terms.iter().any(|t| t.want == Some(Want::Big))
    }

    pub fn dated(&self) -> bool {
        self.terms.iter().any(|t| matches!(t.want, Some(Want::Time(..))))
    }

    /// Whether a file meets all words. `below` are the folders it is in, under the one that is searched.
    /// One word at least has to be met by the file itself.
    pub fn matches(&self, name: &str, below: &str, dir: bool, time: u32) -> bool {
        self.all_met(name, below, dir, time, false)
    }

    /// The same, with words that may be written a little wrong: for where nothing is found otherwise.
    pub fn nearly(&self, name: &str, below: &str, dir: bool, time: u32) -> bool {
        self.all_met(name, below, dir, time, true)
    }

    fn all_met(&self, name: &str, below: &str, dir: bool, time: u32, wrong: bool) -> bool {
        let (name, below) = (fold(name), fold(below));
        let mut own = false;
        !self.terms.is_empty()
            && self.terms.iter().all(|t| {
                let in_folder = || below.split('\\').any(|f| f.contains(&t.word));
                let has = || name.contains(&t.word) || wrong && t.plain() && typo::close(name.as_bytes(), t.word.as_bytes(), typo::most(&t.word));
                let by_file = t.met(name.as_bytes(), dir, time, has) || t.want == Some(Want::Place) && in_folder();
                own |= by_file;
                by_file || t.plain() && in_folder()
            })
            && own
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Wednesday the 23rd of December 2026, at noon, an hour ahead of it.
    pub const CLOCK: Clock = Clock { now: 1_798_023_600, offset: 3600 };

    fn at(y: i64, m: i64, d: i64) -> u32 {
        (days(y, m, d) * DAY + 8 * 3600) as u32
    }

    #[test]
    fn dates_and_their_days() {
        assert_eq!(date(CLOCK.day()), (2026, 12, 23));
        for d in [-1, 0, 59, 60, 20_000] {
            let (y, m, day) = date(d);
            assert_eq!(days(y, m, day), d);
        }
    }

    #[test]
    fn words_of_kind_and_time() {
        let is = |q: &str, name: &str, below: &str, time: u32| Query::new(q, CLOCK).matches(name, below, false, time);
        let (today, last_week, old) = (at(2026, 12, 23), at(2026, 12, 16), at(2024, 3, 1));
        assert!(is("today", "a.txt", "", today) && !is("today", "a.txt", "", old));
        // A file that is called so is found by its name, whenever it was.
        assert!(is("today", "today.txt", "", old) && is("videos", "videos.txt", "", old) && is("last week", "last week.md", "", old));
        assert!(is("yesterday", "a", "", at(2026, 12, 22)) && is("this week", "a", "", at(2026, 12, 21)) && !is("this week", "a", "", last_week));
        assert!(is("last week", "a", "", last_week) && is("last month", "a", "", at(2026, 11, 30)) && is("this month", "a", "", at(2026, 12, 1)));
        assert!(is("pdf last week", "cv.pdf", "", last_week) && !is("pdf last week", "cv.pdf", "", today) && !is("pdf last week", "cv.txt", "", last_week));
        assert!(is("videos in downloads", "a.mp4", r"Downloads\x", old) && !is("videos in downloads", "a.mp4", "Videos", old));
        assert!(is("photos", "IMG.JPG", "", old) && is("zip", "a.7z", "", old) && is(".rs", "main.rs", "", old) && !is(".rs", "a.rsp", "", old));
        assert!(is("screenshots", "Screenshot 1.png", "", old) && is("screenshots", "1.png", "Screenshots", old));
        assert!(is("big files", "a.bin", "", old) && Query::new("big videos", CLOCK).big() && !Query::new("big", CLOCK).big());
        // Words in any order, in the name or in folders.
        assert!(is("invoice 2024 pdf", "Invoice.pdf", r"work\2024", old) && is("mth228 final exam", "Final exam.docx", "MTH228", old));
        assert!(!is("invoice 2024", "a.txt", r"invoice\2024", old));
    }
}

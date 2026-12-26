//! What fits the words that are typed, how well, and small sums. All of it runs at every key, over every app and
//! every settings page: names are made ready once, and most are told off by the letters in them.

pub use seek::fold;

use seek::typo;
use std::sync::LazyLock;

/// A name to be found, and other words for it. Both are folded; the other words stand one below the other.
pub struct Entry {
    pub name: String,
    pub keywords: String,
    /// The letters and digits of the name, and of all.
    in_name: u64,
    in_all: u64,
}

impl Entry {
    pub fn new(name: &str, keywords: &[String]) -> Self {
        let name = fold(name);
        let keywords = keywords.iter().filter(|k| !k.is_empty()).map(|k| fold(k)).collect::<Vec<_>>().join("\n");
        let in_name = letters(&name);
        Self { in_name, in_all: in_name | letters(&keywords), name, keywords }
    }
}

/// A bit for each letter and digit that occurs. Others have none.
fn letters(s: &str) -> u64 {
    s.bytes().fold(0, |all, b| {
        all | match b {
            b'a'..=b'z' => 1 << (b - b'a'),
            b'0'..=b'9' => 1 << (b - b'0' + 26),
            _ => 0,
        }
    })
}

fn separates(c: char) -> bool {
    matches!(c, ' ' | '\n' | '-' | '.' | '_' | '(' | ')' | '/' | '\\' | ',' | '&' | ':' | '\'')
}

/// What follows from the beginning of each word on.
fn from_words(s: &str) -> impl Iterator<Item = &str> {
    let mut fresh = true;
    s.char_indices().filter_map(move |(i, c)| {
        let apart = separates(c);
        let begins = fresh && !apart;
        fresh = apart;
        begins.then(|| &s[i..])
    })
}

fn begins_word(text: &str, q: &str) -> bool {
    from_words(text).any(|w| w.starts_with(q))
}

/// In points: how what is typed was found. Four times that, and up to 15 for a short name, make the score.
mod by {
    pub const WHOLE: u32 = 1100;
    pub const START: u32 = 1000;
    pub const WORD: u32 = 850;
    pub const INITIALS: u32 = 750;
    pub const KEYWORD: u32 = 650;
    pub const WORDS: u32 = 600;
    pub const INSIDE: u32 = 500;
    /// Less than that is a guess.
    pub const LETTERS: u32 = 200;
    pub const LETTERS_LEAST: u32 = 150;
    pub const TYPO: u32 = 130;
    pub const TYPO_KEYWORD: u32 = 110;
}

const SCALE: u32 = 4;

/// Among equals the shorter name comes first.
fn scaled(points: u32, name: &str) -> u32 {
    points * SCALE + 60u32.saturating_sub(name.chars().count() as u32) / 4
}

/// How well an entry fits a folded query, where nothing in that is written wrong.
pub fn right(e: &Entry, q: &str) -> Option<u32> {
    if q.is_empty() || letters(q) & !e.in_all != 0 {
        return None;
    }
    let points = if e.name == q {
        by::WHOLE
    } else if e.name.starts_with(q) {
        by::START
    } else if begins_word(&e.name, q) {
        by::WORD
    } else if initials(&e.name, q) {
        by::INITIALS
    } else if e.keywords.lines().any(|k| k.starts_with(q)) || begins_word(&e.keywords, q) {
        by::KEYWORD
    } else if q.split_whitespace().nth(1).is_some() && q.split_whitespace().all(|w| begins_word(&e.name, w) || begins_word(&e.keywords, w)) {
        by::WORDS
    } else if e.name.contains(q) {
        by::INSIDE
    } else {
        return None;
    };
    Some(scaled(points, &e.name))
}

/// Whether the query is made of beginnings of the name's words, from the first one on, at least two of them:
/// `vsc`, `vscode`, `vs code`.
fn initials(name: &str, q: &str) -> bool {
    // A bit for every place in the query that a word may begin at, so that all ways to cut it are gone at once.
    if q.len() < 2 || q.len() >= 64 {
        return false;
    }
    let mut places = 1u64;
    for (nth, word) in from_words(name).enumerate() {
        let word = word.split(separates).next().unwrap_or_default();
        let mut next = 0u64;
        for at in (0..q.len()).filter(|at| places >> at & 1 != 0) {
            let same = word.chars().zip(q[at..].chars()).take_while(|(a, b)| a == b);
            let mut end = at;
            for (c, _) in same {
                end += c.len_utf8();
                let left = q[end..].trim_start_matches(separates);
                if left.is_empty() {
                    if nth > 0 {
                        return true;
                    }
                    break;
                }
                next |= 1 << (q.len() - left.len());
            }
        }
        if next == 0 {
            return false;
        }
        places = next;
    }
    false
}

/// How well an entry fits a folded query, letters left out or mistyped included.
pub fn score(e: &Entry, q: &str) -> Option<u32> {
    let guessed = || left_out(e, q).or_else(|| mistyped(e, q).then(|| if q.split_whitespace().any(|w| close(&e.name, w)) { by::TYPO } else { by::TYPO_KEYWORD }));
    right(e, q).or_else(|| guessed().map(|points| scaled(points, &e.name)))
}

/// The points where only some letters of the name were typed, in their order.
fn left_out(e: &Entry, q: &str) -> Option<u32> {
    if letters(q) & !e.in_name != 0 || q.chars().nth(2).is_none() {
        return None;
    }
    let mut typed = q.chars().filter(|c| !c.is_whitespace());
    let first = typed.next()?;
    let start = from_words(&e.name).find(|w| w.starts_with(first))?;
    let mut rest = start[first.len_utf8()..].chars();
    let (mut points, mut last) = (by::LETTERS, first);
    for c in typed {
        let (mut skipped, mut before) = (0, last);
        loop {
            let l = rest.next()?;
            if l == c {
                break;
            }
            (skipped, before) = (skipped + 1, l);
        }
        let inside = if separates(before) { 0 } else { 6 };
        points = points.saturating_sub(inside + (2 * skipped).min(16));
        last = c;
    }
    (points >= by::LETTERS_LEAST).then_some(points)
}

fn close(text: &str, word: &str) -> bool {
    typo::close(text.as_bytes(), word.as_bytes(), typo::most(word))
}

/// Whether every word typed begins one of the entry's, but at least one of them only with mistakes.
pub fn mistyped(e: &Entry, q: &str) -> bool {
    if (letters(q) & !e.in_all).count_ones() > 2 {
        return false;
    }
    let mut wrong = false;
    let fit = q.split_whitespace().all(|w| {
        if begins_word(&e.name, w) || begins_word(&e.keywords, w) {
            return true;
        }
        wrong = true;
        close(&e.name, w) || close(&e.keywords, w)
    });
    fit && wrong
}

/// Whether a score is for a guess only.
pub fn loose(score: u32) -> bool {
    score < by::INSIDE * SCALE
}

/// What was opened often moves up, but never by more than from one kind of match to the next.
pub fn use_bonus(uses: u32) -> u32 {
    uses.min(15) * 40
}

/// Settings people look for by other words than Windows': the name, the address and the words. An address is kept
/// in users' files: it must not change. Where two are found by the same word, the first one is meant more often.
#[rustfmt::skip]
pub const COMMON_PAGES: &[(&str, &str, &str)] = &[
    ("Display", "ms-settings:display", "screen monitor brightness resolution refresh rate scale scaling hdr hertz hz orientation"),
    ("Sound", "ms-settings:sound", "sound volume audio speakers microphone input output mute"),
    ("Wi-Fi", "ms-settings:network-wifi", "wifi wi-fi wireless network internet wlan hotspot"),
    ("Bluetooth & devices", "ms-settings:bluetooth", "bluetooth headphones headset earbuds pair devices"),
    ("Virus & threat protection", "windowsdefender://threat/", "virus antivirus malware scan threat defender security"),
    ("Windows Security", "windowsdefender:", "security defender antivirus"),
    ("Firewall & network protection", "windowsdefender://network/", "firewall ports security"),
    ("Installed apps", "ms-settings:appsfeatures", "uninstall remove programs apps software"),
    ("Default apps", "ms-settings:defaultapps", "default associations browser apps open with"),
    ("Startup apps", "ms-settings:startupapps", "startup autostart boot apps programs"),
    ("App & browser control", "windowsdefender://appbrowser/", "smartscreen phishing reputation"),
    ("Device security", "windowsdefender://devicesecurity/", "tpm core isolation secure boot"),
    ("Background", "ms-settings:personalization-background", "background wallpaper desktop picture"),
    ("Night light", "ms-settings:nightlight", "night light blue warm"),
    ("Notifications", "ms-settings:notifications", "notifications focus do not disturb"),
    ("Power & battery", "ms-settings:powersleep", "power battery sleep energy timeout hibernate"),
    ("Storage", "ms-settings:storagesense", "storage disk space cleanup full"),
    ("Windows Update", "ms-settings:windowsupdate", "update upgrade patches"),
    ("Mouse", "ms-settings:mousetouchpad", "mouse pointer cursor speed scroll sensitivity"),
    ("Printers & scanners", "ms-settings:printers", "printer print scanner"),
    ("Date & time", "ms-settings:dateandtime", "date time clock timezone"),
    ("Language & region", "ms-settings:regionlanguage", "language region keyboard layout"),
    ("Sign-in options", "ms-settings:signinoptions", "password pin fingerprint face hello"),
    ("VPN", "ms-settings:network-vpn", "vpn connect disconnect tunnel"),
    ("Proxy", "ms-settings:network-proxy", "proxy"),
    ("Camera privacy", "ms-settings:privacy-webcam", "camera webcam"),
    ("Microphone privacy", "ms-settings:privacy-microphone", "microphone mic"),
    ("About this PC", "ms-settings:about", "version processor ram specs computer"),
];

/// The common pages that are asked for, by their place in [`COMMON_PAGES`], and whether the words were just what
/// such a page is looked for by.
pub fn common_pages(q: &str) -> Vec<(usize, bool)> {
    static READY: LazyLock<Vec<Entry>> = LazyLock::new(|| COMMON_PAGES.iter().map(|p| Entry::new(p.0, &[p.2.to_string()])).collect());
    let q = fold(q);
    let q = q.trim();
    if q.chars().nth(2).is_none() {
        return Vec::new();
    }
    let all = |fits: &dyn Fn(&str) -> bool| q.split_whitespace().all(fits);
    let asked = |e: &Entry| e.name.starts_with(q) || all(&|w| begins_word(&e.name, w) || begins_word(&e.keywords, w));
    let found: Vec<_> = READY.iter().enumerate().filter(|(_, e)| asked(e)).map(|(i, e)| (i, all(&|w| begins_word(&e.keywords, w)))).collect();
    if !found.is_empty() {
        return found;
    }
    READY.iter().enumerate().filter(|(_, e)| mistyped(e, q)).map(|(i, _)| (i, false)).collect()
}

/// How a file's name fits: 0 from its beginning, 1 from a word on, 2 somewhere, 3 not at all.
pub fn file_rank(name: &str, query: &str) -> u8 {
    let (name, query) = (fold(name), fold(query));
    let q = query.trim();
    if q.is_empty() || !name.contains(q) {
        3
    } else if name.starts_with(q) {
        0
    } else if name.char_indices().any(|(i, c)| separates(c) && name[i + c.len_utf8()..].starts_with(q)) {
        1
    } else {
        2
    }
}

/// Numbers as people write them, for a parser: a comma that parts thousands goes, any other is a point.
pub fn plain_commas(s: &str) -> String {
    let digits = |s: &str| s.bytes().take_while(u8::is_ascii_digit).count();
    let mut out = String::with_capacity(s.len());
    for (i, c) in s.char_indices() {
        if c != ',' {
            out.push(c);
            continue;
        }
        let before = out.len() - out.bytes().rev().take_while(u8::is_ascii_digit).count();
        let number = &out[before..];
        let fraction = out[..before].ends_with('.') || number.len() <= 3 && number.starts_with('0');
        if number.is_empty() || fraction || digits(&s[i + 1..]) != 3 {
            out.push('.');
        }
    }
    out
}

/// What a sum comes to. None for all that is none, a plain number and a sum that is not finished included.
pub fn calc(input: &str) -> Option<f64> {
    if !input.bytes().any(|b| b.is_ascii_digit()) {
        return None;
    }
    let line: String = input.chars().filter(|c| !c.is_whitespace()).flat_map(char::to_lowercase).collect();
    let line = plain_commas(line.trim_matches('=')).replace("sqrt", "√").replace(['x', '×'], "*").replace('÷', "/");
    if !line.contains(['+', '-', '*', '/', '^', '%', '(', '√']) {
        return None;
    }
    let mut sum = Sum { rest: &line, deep: 0 };
    let v = sum.sum()?;
    (sum.rest.is_empty() && v.is_finite()).then_some(v)
}

/// What is left of a sum while it is read. Each part takes what binds tighter than it.
struct Sum<'a> {
    rest: &'a str,
    deep: u32,
}

impl Sum<'_> {
    fn take(&mut self, what: &str) -> bool {
        let after = self.rest.strip_prefix(what);
        self.rest = after.unwrap_or(self.rest);
        after.is_some()
    }

    /// Every way for one part to hold another goes through here: a line of nothing but brackets must not use up the
    /// stack.
    fn deeper(&mut self, part: impl FnOnce(&mut Self) -> Option<f64>) -> Option<f64> {
        const MOST: u32 = 100;
        if self.deep == MOST {
            return None;
        }
        self.deep += 1;
        let v = part(self);
        self.deep -= 1;
        v
    }

    fn sum(&mut self) -> Option<f64> {
        let mut v = self.product()?;
        loop {
            if self.take("+") {
                v += self.product()?;
            } else if self.take("-") {
                v -= self.product()?;
            } else {
                return Some(v);
            }
        }
    }

    fn product(&mut self) -> Option<f64> {
        let mut v = self.share()?;
        loop {
            if self.take("*") {
                v *= self.share()?;
            } else if self.take("/") {
                v /= self.share()?;
            } else {
                return Some(v);
            }
        }
    }

    /// `5`, `5%`, `5% of 80`, `5% off 80`.
    fn share(&mut self) -> Option<f64> {
        let mut v = self.power()?;
        while self.take("%") {
            v /= 100.0;
            if self.take("off") {
                let whole = self.deeper(Self::share)?;
                return Some(whole - whole * v);
            }
            if self.take("of") {
                return Some(self.deeper(Self::share)? * v);
            }
        }
        Some(v)
    }

    fn power(&mut self) -> Option<f64> {
        let v = self.signed()?;
        if self.take("^") { Some(v.powf(self.deeper(Self::power)?)) } else { Some(v) }
    }

    fn signed(&mut self) -> Option<f64> {
        if self.take("-") {
            self.deeper(Self::signed).map(|v| -v)
        } else if self.take("+") {
            self.deeper(Self::signed)
        } else if self.take("√") {
            self.deeper(Self::signed).map(f64::sqrt)
        } else if self.take("(") {
            let v = self.deeper(Self::sum)?;
            // One that is missing is still to be typed.
            (self.take(")") || self.rest.is_empty()).then_some(v)
        } else {
            let (number, rest) = self.rest.split_at(self.rest.find(|c: char| !c.is_ascii_digit() && c != '.').unwrap_or(self.rest.len()));
            self.rest = rest;
            number.parse().ok()
        }
    }
}

/// A number as Windows' calculator shows it: twelve digits that count at most, and no zeros at the end.
pub fn format_number(v: f64, french: bool) -> String {
    const DIGITS: i32 = 12;
    let size = v.abs();
    let mut out = if size == 0.0 {
        "0".to_string()
    } else if !(1e-9..1e15).contains(&size) {
        format!("{v:e}")
    } else {
        let after = (DIGITS - 1 - size.log10().floor() as i32).clamp(0, DIGITS);
        let out = format!("{v:.*}", after as usize);
        if out.contains('.') { out.trim_end_matches('0').trim_end_matches('.').to_string() } else { out }
    };
    if french {
        out = out.replace('.', ",");
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(name: &str) -> Entry {
        Entry::new(name, &[])
    }

    /// The names that fit, the best first.
    fn found<'a>(names: &[&'a str], q: &str) -> Vec<&'a str> {
        let mut all: Vec<(u32, &str)> = names.iter().filter_map(|n| Some((score(&entry(n), q)?, *n))).collect();
        all.sort_by_key(|a| std::cmp::Reverse(a.0));
        all.into_iter().map(|a| a.1).collect()
    }

    #[test]
    fn scores() {
        let display = Entry::new("Display", &["Screen Resolution".into(), String::new()]);
        assert_eq!(display.keywords, "screen resolution");
        for (e, q, to) in [
            (&entry("Paint"), "paint", 4413),
            (&entry("Paint 3D"), "paint", 4013),
            (&entry("MS Paint"), "paint", 3413),
            (&entry("Unpaint"), "paint", 2013),
            (&entry("Visual Studio Code"), "vsc", 3010),
            (&entry("Visual Studio Code"), "studio visual", 2410),
            (&display, "resol", 2613),
            (&display, "screen reso", 2613),
            (&entry("Calculator"), "clculator", 612),
            (&entry("Calculator"), "calcualtor", 532),
            (&Entry::new("Display", &["resolution".into()]), "resolutoin", 453),
            (&entry("Notepad"), "npd", 733),
        ] {
            assert_eq!(score(e, q), Some(to), "{} {q}", e.name);
            assert_eq!(right(e, q), (to >= 2000).then_some(to));
        }
        assert_eq!(score(&entry("Paint"), "pt"), None);
        assert_eq!(score(&entry("Paint"), ""), None);
        assert!(!mistyped(&entry("Paint"), ""));
    }

    #[test]
    fn the_best_comes_first() {
        let some = ["Windows Terminal", "Terminal Preview", "Paint", "Notepad", "Calculator"];
        assert_eq!(found(&some, "term"), ["Terminal Preview", "Windows Terminal"]);
        assert_eq!(found(&some, "wt"), ["Windows Terminal"]);
        assert_eq!(found(&some, "calcu"), ["Calculator"]);
        assert_eq!(found(&some, "clcultor"), ["Calculator"]);
        assert_eq!(found(&["Calculator", "Local Security Policy"], "calc"), ["Calculator"]);
        assert_eq!(found(&["Discord", "Discard changes"], "discard")[0], "Discard changes");
        let display = Entry::new("Display", &["screen".into()]);
        assert!(score(&entry("Screen saver"), "screen") > score(&display, "screen"));
        let (paint, other) = (score(&entry("Paint"), "pa").unwrap(), score(&entry("Paint 3D"), "pa").unwrap());
        // Nearly as long: the order they came in decides.
        assert!(paint >= other && other + use_bonus(5) > paint);
    }

    #[test]
    fn names_are_found_however_they_are_typed() {
        let all = ["Spotify", "Calculator", "Settings", "Discord", "Visual Studio Code", "File Explorer", "Windows Terminal", "Wi-Fi Manager", "YouTube", "Notepad"];
        for (q, best) in [
            ("spotfy", "Spotify"),
            ("calcualtor", "Calculator"),
            ("setings", "Settings"),
            ("dicsord", "Discord"),
            ("vsc", "Visual Studio Code"),
            ("vscode", "Visual Studio Code"),
            ("vs code", "Visual Studio Code"),
            ("code studio", "Visual Studio Code"),
            ("fe", "File Explorer"),
            ("fileexplorer", "File Explorer"),
            ("wifi", "Wi-Fi Manager"),
            ("terminal win", "Windows Terminal"),
        ] {
            assert_eq!(found(&all, q).first(), Some(&best), "{q}");
        }
        assert!(found(&all, "yt").is_empty());
        for q in ["cot", "xyz", "nte"] {
            assert!(!found(&all, q).contains(&"Discord"), "{q}");
        }
    }

    #[test]
    fn words_may_be_cut_in_several_places() {
        assert!(initials("visual studio", "vst"));
        assert!(initials("aab ab c", "aababc") && initials("a ab c", "aabc"));
        assert!(initials("été élan", "étél") && !initials("été élan", "étl"));
        assert!(!initials("visual studio", "visu") && !initials("visual studio", "st") && !initials("", "ab"));
    }

    #[test]
    fn guesses_are_told_apart() {
        assert!(mistyped(&entry("Spotify"), "spotfy") && mistyped(&entry("Discord"), "dicsord"));
        assert!(!mistyped(&entry("Discord"), "discord"));
        assert!(!loose(score(&entry("Visual Studio Code"), "vsc").unwrap()) && loose(1999) && !loose(2000));
        assert_eq!([0, 5, 100].map(use_bonus), [0, 200, 600]);
    }

    /// The addresses found, the first first.
    fn pages(q: &str) -> Vec<&'static str> {
        common_pages(q).into_iter().map(|p| COMMON_PAGES[p.0].1).collect()
    }

    #[test]
    fn common_pages_are_found_by_common_words() {
        for (q, name) in [
            ("security", "Virus & threat protection"),
            ("secu", "Virus & threat protection"),
            ("virus", "Virus & threat protection"),
            ("Antivirus ", "Virus & threat protection"),
            ("uninstall", "Installed apps"),
            ("wallpaper", "Background"),
            ("connect vpn", "VPN"),
            ("screen brightness", "Display"),
            ("resolution", "Display"),
            ("refresh rate", "Display"),
            ("startup apps", "Startup apps"),
            ("default browser", "Default apps"),
            ("sound output", "Sound"),
            ("microphone", "Sound"),
            ("mouse speed", "Mouse"),
            ("night light", "Night light"),
        ] {
            let first = common_pages(q)[0];
            assert_eq!((COMMON_PAGES[first.0].0, first.1), (name, true), "{q}");
        }
        assert_eq!(pages("security")[1], "windowsdefender:");
        let first = common_pages("blutooth")[0];
        assert_eq!((COMMON_PAGES[first.0].0, first.1), ("Bluetooth & devices", false));
        for q in ["se", "zzz", "zzzz", ""] {
            assert!(common_pages(q).is_empty(), "{q}");
        }
    }

    #[test]
    fn every_common_page_is_found_by_its_words() {
        for (link, words) in [
            ("ms-settings:about", "version, processor, ram, specs, computer"),
            ("ms-settings:appsfeatures", "remove, uninstall, programs"),
            ("ms-settings:bluetooth", "bluetooth, headphones, pair, devices"),
            ("ms-settings:dateandtime", "clock, timezone, date, time"),
            ("ms-settings:defaultapps", "default, associations, browser, apps"),
            ("ms-settings:display", "brightness, resolution, refresh rate, scale, monitor, screen, hdr"),
            ("ms-settings:mousetouchpad", "mouse, pointer, cursor, speed, scroll, sensitivity"),
            ("ms-settings:network-proxy", "proxy"),
            ("ms-settings:network-vpn", "vpn, connect, disconnect, tunnel"),
            ("ms-settings:network-wifi", "wifi, wi-fi, wireless, network, internet"),
            ("ms-settings:nightlight", "night light, blue, warm"),
            ("ms-settings:notifications", "notifications, focus, do not disturb"),
            ("ms-settings:personalization-background", "wallpaper, background"),
            ("ms-settings:powersleep", "battery, power, sleep, energy, timeout"),
            ("ms-settings:printers", "printer, print, scanner"),
            ("ms-settings:privacy-microphone", "microphone, mic"),
            ("ms-settings:privacy-webcam", "camera, webcam"),
            ("ms-settings:regionlanguage", "keyboard, layout, language, region"),
            ("ms-settings:signinoptions", "password, pin, fingerprint, face, hello"),
            ("ms-settings:sound", "volume, audio, speakers, microphone, input, output"),
            ("ms-settings:startupapps", "startup, autostart, boot, apps, programs"),
            ("ms-settings:storagesense", "disk, space, storage, cleanup, full"),
            ("ms-settings:windowsupdate", "update, upgrade, patches"),
            ("windowsdefender:", "security, defender, antivirus"),
            ("windowsdefender://appbrowser/", "smartscreen, phishing, reputation"),
            ("windowsdefender://devicesecurity/", "tpm, core isolation, secure boot"),
            ("windowsdefender://network/", "firewall, ports, security"),
            ("windowsdefender://threat/", "virus, antivirus, malware, scan, threat, defender, security"),
        ] {
            for q in words.split(", ") {
                assert!(pages(q).contains(&link), "{link} {q}");
            }
        }
        assert_eq!(COMMON_PAGES.len(), 28);
        // They are compared with folded text.
        assert!(COMMON_PAGES.iter().all(|p| p.2 == fold(p.2) && !p.2.contains("  ")));
    }

    #[test]
    fn files_by_where_the_words_stand() {
        for (name, q, rank) in [("Rapport final.docx", "rap", 0), ("Rapport final.docx", " FINAL ", 1), ("unfinalized.md", "final", 2), ("notes.txt", "budget", 3), ("notes.txt", " ", 3), ("Été.txt", "ete", 0)] {
            assert_eq!(file_rank(name, q), rank, "{name} {q}");
        }
    }

    #[test]
    fn commas() {
        for (s, to) in [("1,000", "1000"), ("1,234,567", "1234567"), ("1,000.5", "1000.5"), ("1,5", "1.5"), ("0,125", "0.125"), ("12,3456", "12.3456"), ("1.5,250", "1.5.250"), (",5", ".5"), ("é,€", "é.€"), ("1,012,345", "1012345")] {
            assert_eq!(plain_commas(s), to);
        }
    }

    #[test]
    fn sums() {
        for (s, v) in [
            ("2+3*4", 14.0),
            ("(2+3)*4", 20.0),
            ("2^10", 1024.0),
            ("2^3^2", 512.0),
            ("2^-1", 0.5),
            ("-2^2", 4.0),
            ("2--3", 5.0),
            ("-3+1", -2.0),
            ("-5", -5.0),
            ("(5)", 5.0),
            ("(2+3", 5.0),
            ("1,5 x 2", 3.0),
            ("3X4", 12.0),
            ("6÷2", 3.0),
            ("1,000*2", 2000.0),
            ("0,125*8", 1.0),
            ("50%", 0.5),
            ("50%*2", 1.0),
            ("200+10%", 200.1),
            ("10 % of 50", 5.0),
            ("15% off 80", 68.0),
            ("15% off 1,000", 850.0),
            ("sqrt9", 3.0),
            ("√9", 3.0),
            ("=2+2=", 4.0),
        ] {
            assert!(calc(s).is_some_and(|got| (got - v).abs() < 1e-9), "{s} {:?}", calc(s));
        }
        for s in ["12", "paint", "1/0", "2+", "2(3)", "5%3", "2**3", "1.2.3+1", "1e3+1", "sqrt(-1)", "", "()", "2+(", "-", "5 of 3"] {
            assert_eq!(calc(s), None, "{s}");
        }
        for s in ["(", "-", "√", "2^", "1%of"] {
            assert_eq!(calc(&(s.repeat(100_000) + "1")), None);
        }
        assert_eq!(calc(&("1+".repeat(10_000) + "1")), Some(10_001.0));
    }

    #[test]
    fn numbers() {
        for (v, to) in [
            (14.0, "14"),
            (1.0 / 3.0, "0.333333333333"),
            (0.1 + 0.2, "0.3"),
            (2f64.sqrt(), "1.41421356237"),
            (1_234_567.891_234_567, "1234567.89123"),
            (123_456_789_012_345.0, "123456789012345"),
            (1e15, "1e15"),
            (1e-9, "0.000000001"),
            (1e-10, "1e-10"),
            (0.0, "0"),
            (-0.0, "0"),
            (-1200.0, "-1200"),
        ] {
            assert_eq!(format_number(v, false), to);
        }
        assert_eq!(format_number(2.5, true), "2,5");
    }

    #[test]
    #[ignore = "a measurement"]
    fn how_long_a_key_takes() {
        let words = ["visual", "studio", "settings", "windows", "network", "display", "sound", "printer", "update", "privacy", "account", "camera"];
        let name = |i: usize| format!("{} {} {i}", words[i % 12], words[i / 12 % 12]);
        let all: Vec<Entry> = (0..1500).map(|i| Entry::new(&name(i), &[name(i + 5), name(i + 40), name(i + 77)])).collect();
        for q in ["s", "set", "netwrok", "dispaly prnter", "vs"] {
            let t = std::time::Instant::now();
            let n = all.iter().filter_map(|e| score(e, q)).count();
            println!("{q}: {n} in {:?}", t.elapsed());
        }
    }
}

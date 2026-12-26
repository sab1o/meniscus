//! Subtitles that lie in the film itself: words in Matroska (.mkv, .webm) and in MP4. Those that are pictures, as
//! on discs, are left out.

use super::subs::{Cue, Subs, plain};
use std::fs::File;
use std::io::{BufReader, Error, ErrorKind, Read, Result, Seek, SeekFrom};
use std::time::{Duration, Instant};

/// No list of a film is larger than this, nor one thing that is said.
const LIST: u64 = 64 << 20;
const SAID: u64 = 1 << 20;
/// What says nothing of its end stays so long.
const STAYS: f64 = 5.0;
/// What was found is told this often while it is looked for.
const TELLS: Duration = Duration::from_millis(1200);

/// Tells what there is, more and more of it: always the same ones in the same order. Ends once `tell` says false.
pub fn read(path: &str, tell: &mut dyn FnMut(Vec<Subs>) -> bool) -> Result<()> {
    let mut f = Source { r: BufReader::with_capacity(32 << 10, File::open(path)?), at: 0, long: std::fs::metadata(path)?.len() };
    let head = f.take(8)?;
    f.go(0)?;
    if head.starts_with(&[0x1a, 0x45, 0xdf, 0xa3]) {
        matroska(&mut f, tell)
    } else if [&b"ftyp"[..], b"moov", b"wide", b"mdat", b"free", b"skip"].contains(&&head[4..8]) {
        mp4(&mut f, tell)
    } else {
        Ok(())
    }
}

fn wrong() -> Error {
    ErrorKind::InvalidData.into()
}

struct Source {
    r: BufReader<File>,
    at: u64,
    long: u64,
}

impl Source {
    fn go(&mut self, to: u64) -> Result<()> {
        // What is read already is kept where it is not far.
        match i64::try_from(i128::from(to) - i128::from(self.at)) {
            Ok(by) => self.r.seek_relative(by)?,
            Err(_) => drop(self.r.seek(SeekFrom::Start(to))?),
        }
        self.at = to;
        Ok(())
    }

    fn take(&mut self, n: u64) -> Result<Vec<u8>> {
        if n > LIST || n > self.long.saturating_sub(self.at) {
            return Err(wrong());
        }
        let mut b = vec![0; n as usize];
        self.r.read_exact(&mut b)?;
        self.at += n;
        Ok(b)
    }

    fn byte(&mut self) -> Result<u8> {
        let mut b = [0];
        self.r.read_exact(&mut b)?;
        self.at += 1;
        Ok(b[0])
    }

    /// A number of Matroska's; `whole` keeps the mark of its length, as names have it. None: not known.
    fn number(&mut self, whole: bool) -> Result<Option<u64>> {
        let first = self.byte()?;
        let n = first.leading_zeros();
        if n > 7 {
            return Err(wrong());
        }
        let mut v = u64::from(if whole { first } else { first & (0x7f >> n) });
        for _ in 0..n {
            v = v << 8 | u64::from(self.byte()?);
        }
        Ok((whole || v != (1 << (7 * (n + 1))) - 1).then_some(v))
    }

    /// The name of what comes, and where it ends, if that is told.
    fn element(&mut self) -> Result<(u64, Option<u64>)> {
        let id = self.number(true)?.ok_or_else(wrong)?;
        let size = self.number(false)?;
        Ok((id, size.map(|s| self.at.saturating_add(s))))
    }
}

/// What lies in a list of Matroska's that was read whole.
fn parts(b: &[u8]) -> Vec<(u64, &[u8])> {
    let (mut out, mut b) = (Vec::new(), b);
    while let Some((id, a)) = vint(b, true) {
        let Some((size, c)) = vint(&b[a..], false) else { break };
        let from = a + c;
        let Some(data) = usize::try_from(size).ok().and_then(|s| from.checked_add(s)).and_then(|to| b.get(from..to)) else { break };
        out.push((id, data));
        b = &b[from + data.len()..];
    }
    out
}

fn vint(b: &[u8], whole: bool) -> Option<(u64, usize)> {
    let first = *b.first()?;
    let n = first.leading_zeros() as usize;
    let rest = b.get(1..=n).filter(|_| n < 8)?;
    let v = u64::from(if whole { first } else { first & (0x7f_u8 >> n) });
    Some((rest.iter().fold(v, |v, b| v << 8 | u64::from(*b)), n + 1))
}

fn uint(b: &[u8]) -> u64 {
    b.iter().take(8).fold(0, |v, b| v << 8 | u64::from(*b))
}

fn text(b: &[u8]) -> String {
    String::from_utf8_lossy(b).trim_end_matches('\0').trim().to_string()
}

/// "German, Signs", or what is known of that.
fn named(tongue: &str, title: &str, n: usize) -> String {
    let tongue = super::words::language(tongue);
    match (tongue, title) {
        (None, "") => format!("Subtitles {}", n + 1),
        (None, t) => t.into(),
        (Some(l), "") => l,
        (Some(l), t) if t.to_lowercase().contains(&l.to_lowercase()) => t.into(),
        (Some(l), t) => format!("{l}, {t}"),
    }
}

/// How the words are written down.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Kind {
    Plain,
    /// Of SubStation: the words come after eight commas.
    Styled,
    /// Two lines with a name and settings come before the words.
    WebM,
}

struct Track {
    number: u64,
    kind: Kind,
    /// What was taken off the front of each, and whether they are packed.
    front: Vec<u8>,
    packed: bool,
    cues: Vec<Cue>,
}

impl Track {
    fn words(&self, b: &[u8]) -> Option<String> {
        let mut raw = Vec::new();
        if self.packed {
            flate2::read::ZlibDecoder::new(b).take(SAID).read_to_end(&mut raw).ok()?;
        } else {
            raw.extend_from_slice(&self.front);
            raw.extend_from_slice(b);
        }
        // The two lines before the words may be empty: nothing is taken off yet.
        let all = String::from_utf8_lossy(&raw).trim_end_matches('\0').replace('\r', "");
        let words = match self.kind {
            Kind::Plain => all.lines().map(|l| plain(l.trim())).collect::<Vec<_>>().join("\n"),
            Kind::WebM => all.splitn(3, '\n').nth(2)?.lines().map(|l| plain(l.trim())).collect::<Vec<_>>().join("\n"),
            Kind::Styled => styled(all.splitn(9, ',').nth(8)?)?,
        };
        let words = words.trim();
        (!words.is_empty()).then(|| words.into())
    }

    /// `b` is a block without its head; `long` how long it stays, if that is told.
    fn add(&mut self, from: f64, long: Option<f64>, b: &[u8]) {
        if let Some(words) = self.words(b).filter(|_| from >= 0.0) {
            self.cues.push(Cue { from, to: long.map_or(f64::INFINITY, |l| from + l), words });
        }
    }
}

/// Without what is between braces. None for a drawing.
fn styled(s: &str) -> Option<String> {
    let (mut out, mut rest) = (String::new(), s);
    while let Some(i) = rest.find('{') {
        out += &rest[..i];
        let end = rest[i..].find('}').map_or(rest.len(), |e| i + e + 1);
        let marks = &rest[i..end];
        if marks.match_indices("\\p").any(|(at, _)| marks[at + 2..].starts_with(|c: char| ('1'..='9').contains(&c))) {
            return None;
        }
        rest = &rest[end..];
    }
    out += rest;
    Some(out.replace("\\N", "\n").replace("\\n", "\n").replace("\\h", " ").lines().map(str::trim).collect::<Vec<_>>().join("\n"))
}

/// In order, and with an end for those that have none.
fn ordered(cues: &[Cue]) -> Vec<Cue> {
    let mut all = cues.to_vec();
    all.sort_by(|a, b| a.from.total_cmp(&b.from));
    for i in 0..all.len() {
        if all[i].to.is_infinite() {
            let next = all[i + 1..].iter().map(|c| c.from).find(|f| *f > all[i].from).unwrap_or(f64::INFINITY);
            all[i].to = next.min(all[i].from + STAYS);
        }
    }
    all.dedup();
    all
}

fn told(names: &[String], tracks: &[Track]) -> Vec<Subs> {
    names.iter().zip(tracks).map(|(name, t)| Subs { name: name.clone(), cues: ordered(&t.cues), inside: true }).collect()
}

const SEGMENT: u64 = 0x1853_8067;
const INFO: u64 = 0x1549_a966;
const TRACKS: u64 = 0x1654_ae6b;
const CLUSTER: u64 = 0x1f43_b675;
const CUES: u64 = 0x1c53_bb6b;
const HEADS: u64 = 0x114d_9b74;
const CLOCK: u64 = 0xe7;
const SIMPLE: u64 = 0xa3;
const GROUP: u64 = 0xa0;

fn track(b: &[u8]) -> Option<(Track, String, String)> {
    let (mut t, mut kind, mut codec) = (Track { number: 0, kind: Kind::Plain, front: Vec::new(), packed: false, cues: Vec::new() }, 0, String::new());
    // Without a word on it, it is English.
    let (mut old, mut new, mut title) = ("eng".to_string(), None, String::new());
    for (id, v) in parts(b) {
        match id {
            0xd7 => t.number = uint(v),
            0x83 => kind = uint(v),
            0x86 => codec = text(v),
            0x22_b59c => old = text(v),
            0x22_b59d => new = Some(text(v)),
            0x536e => title = text(v),
            0x6d80 => {
                for (_, one) in parts(v).into_iter().filter(|p| p.0 == 0x6240) {
                    let packing = parts(one).into_iter().find(|p| p.0 == 0x5034)?;
                    let how = parts(packing.1);
                    let what = how.iter().find(|p| p.0 == 0x4254).map_or(0, |p| uint(p.1));
                    match what {
                        0 => t.packed = true,
                        3 => t.front = how.iter().find(|p| p.0 == 0x4255).map_or(Vec::new(), |p| p.1.to_vec()),
                        _ => return None,
                    }
                }
            }
            _ => {}
        }
    }
    t.kind = match codec.as_str() {
        "S_TEXT/UTF8" | "S_TEXT/ASCII" => Kind::Plain,
        "S_TEXT/ASS" | "S_TEXT/SSA" | "S_ASS" | "S_SSA" => Kind::Styled,
        "S_TEXT/WEBVTT" => Kind::Plain,
        c if c.starts_with("D_WEBVTT") => Kind::WebM,
        _ => return None,
    };
    (kind == 17).then(|| (t, new.unwrap_or(old), title))
}

/// One of the blocks: whose it is, its time in the cluster, and where what it holds begins.
fn head(f: &mut Source) -> Result<(u64, i64)> {
    let number = f.number(false)?.ok_or_else(wrong)?;
    let at = i16::from_be_bytes([f.byte()?, f.byte()?]);
    f.byte()?;
    Ok((number, i64::from(at)))
}

/// What of a cluster holds words, if it is one of ours. `end` is where it ends.
fn block(f: &mut Source, id: u64, end: u64, clock: i64, unit: f64, tracks: &mut [Track]) -> Result<()> {
    let mut long = None;
    let mut found = None;
    if id == SIMPLE {
        let (number, at) = head(f)?;
        if let Some(n) = tracks.iter().position(|t| t.number == number).filter(|_| end.saturating_sub(f.at) < SAID) {
            found = Some((n, at, f.take(end.saturating_sub(f.at))?));
        }
    } else {
        while f.at < end {
            let (id, to) = f.element()?;
            let to = to.filter(|t| *t <= end).ok_or_else(wrong)?;
            match id {
                0xa1 => {
                    let (number, at) = head(f)?;
                    let Some(n) = tracks.iter().position(|t| t.number == number).filter(|_| to.saturating_sub(f.at) < SAID) else { break };
                    found = Some((n, at, f.take(to.saturating_sub(f.at))?));
                }
                0x9b => long = Some(uint(&f.take(to - f.at)?) as f64 * unit),
                _ => {}
            }
            f.go(to)?;
        }
    }
    if let Some((n, at, b)) = found {
        tracks[n].add((clock + at) as f64 * unit, long, &b);
    }
    Ok(())
}

fn matroska(f: &mut Source, tell: &mut dyn FnMut(Vec<Subs>) -> bool) -> Result<()> {
    // The head, then the one that holds all.
    loop {
        let (id, to) = f.element()?;
        if id == SEGMENT {
            break;
        }
        f.go(to.ok_or_else(wrong)?)?;
    }
    let base = f.at;
    let (mut unit, mut index) = (0.001, None);
    let (mut names, mut tracks) = (Vec::new(), Vec::new());
    let first = loop {
        let at = f.at;
        let (id, to) = f.element()?;
        if id == CLUSTER {
            break at;
        }
        let to = to.ok_or_else(wrong)?;
        match id {
            INFO => {
                let b = f.take(to - f.at)?;
                unit = parts(&b).iter().find(|p| p.0 == 0x2a_d7b1).map_or(0.001, |p| uint(p.1) as f64 / 1e9);
            }
            TRACKS => {
                let b = f.take(to - f.at)?;
                for (t, tongue, title) in parts(&b).into_iter().filter(|p| p.0 == 0xae).filter_map(|p| track(p.1)) {
                    names.push(named(&tongue, &title, names.len()));
                    tracks.push(t);
                }
                if tracks.is_empty() {
                    return Ok(());
                }
            }
            HEADS => {
                let b = f.take(to - f.at)?;
                index = parts(&b).iter().filter(|p| p.0 == 0x4dbb).map(|p| parts(p.1)).find(|p| p.iter().any(|q| q.0 == 0x53ab && uint(q.1) == CUES)).and_then(|p| p.iter().find(|q| q.0 == 0x53ac).map(|q| base + uint(q.1)));
            }
            CUES => index = Some(at),
            _ => {}
        }
        f.go(to)?;
    };
    if tracks.is_empty() || !tell(told(&names, &tracks)) {
        return Ok(());
    }
    // The index may know where they are: then they are there at once. It need not know all of them.
    let _ = index.map_or(Ok(()), |at| indexed(f, at, base, unit, &mut tracks));
    let quick = tracks.iter().any(|t| !t.cues.is_empty());
    if quick && !tell(told(&names, &tracks)) {
        return Ok(());
    }
    tracks.iter_mut().for_each(|t| t.cues.clear());
    f.go(first)?;
    let (mut clock, mut last) = (0, Instant::now());
    while f.at < f.long {
        // A film that is cut off is as good as it goes.
        let Ok((id, to)) = f.element() else { break };
        if id == CLUSTER || id == SEGMENT {
            if last.elapsed() > TELLS {
                last = Instant::now();
                // While the index knew some, they stand until all are found.
                if !tell(if quick { Vec::new() } else { told(&names, &tracks) }) {
                    return Ok(());
                }
            }
            continue;
        }
        let Some(to) = to.filter(|t| *t <= f.long) else { break };
        let done = match id {
            CLOCK => f.take(to - f.at).map(|b| clock = uint(&b) as i64),
            SIMPLE | GROUP => block(f, id, to, clock, unit, &mut tracks),
            _ => Ok(()),
        };
        if done.and_then(|()| f.go(to)).is_err() {
            break;
        }
    }
    tell(told(&names, &tracks));
    Ok(())
}

/// Reads what the index says of our tracks.
fn indexed(f: &mut Source, at: u64, base: u64, unit: f64, tracks: &mut [Track]) -> Result<()> {
    f.go(at)?;
    let (id, to) = f.element()?;
    let to = to.filter(|_| id == CUES).ok_or_else(wrong)?;
    let b = f.take(to - f.at)?;
    let mut spots = Vec::new();
    for (_, point) in parts(&b).into_iter().filter(|p| p.0 == 0xbb) {
        for (_, spot) in parts(point).into_iter().filter(|p| p.0 == 0xb7) {
            let spot = parts(spot);
            let of = |id| spot.iter().find(|p| p.0 == id).map(|p| uint(p.1));
            if let (Some(track), Some(cluster), Some(far)) = (of(0xf7), of(0xf1), of(0xf0))
                && tracks.iter().any(|t| t.number == track)
            {
                spots.push((base + cluster, far));
            }
        }
    }
    spots.sort_unstable();
    spots.dedup();
    let (mut open, mut from, mut clock) = (u64::MAX, 0, 0);
    for (cluster, far) in spots {
        if cluster != open {
            f.go(cluster)?;
            let (id, _) = f.element()?;
            if id != CLUSTER {
                return Err(wrong());
            }
            (open, from) = (cluster, f.at);
            // Its time comes first, or close to it.
            for _ in 0..4 {
                let (id, to) = f.element()?;
                let to = to.ok_or_else(wrong)?;
                if id == CLOCK {
                    clock = uint(&f.take(to - f.at)?) as i64;
                    break;
                }
                f.go(to)?;
            }
        }
        f.go(from + far)?;
        let (id, to) = f.element()?;
        if id == SIMPLE || id == GROUP {
            block(f, id, to.ok_or_else(wrong)?, clock, unit, tracks)?;
        }
    }
    Ok(())
}

/// What lies in a box of MP4 that was read whole.
fn boxes(b: &[u8]) -> Vec<(&[u8], &[u8])> {
    let (mut out, mut b) = (Vec::new(), b);
    while b.len() >= 8 {
        let (mut size, mut from) = (uint(&b[..4]) as usize, 8);
        if size == 1 && b.len() >= 16 {
            (size, from) = (uint(&b[8..16]) as usize, 16);
        } else if size == 0 {
            size = b.len();
        }
        let Some(data) = b.get(from..size) else { break };
        out.push((&b[4..8], data));
        b = &b[size..];
    }
    out
}

fn inner<'a>(b: &'a [u8], path: &[&[u8; 4]]) -> Option<&'a [u8]> {
    path.iter().try_fold(b, |b, name| boxes(b).into_iter().find(|x| x.0 == name.as_slice()).map(|x| x.1))
}

/// The numbers of a table with `wide` bytes each, after its head and `skip` more bytes.
fn table(b: &[u8], skip: usize, wide: usize) -> Vec<&[u8]> {
    let from = 4 + skip;
    let n = b.get(from..from + 4).map_or(0, |c| uint(c) as usize);
    b.get(from + 4..).unwrap_or_default().chunks_exact(wide).take(n).collect()
}

/// Where each thing that is said lies, how large it is, when it comes and for how long.
struct Spot {
    at: u64,
    size: u64,
    from: f64,
    long: f64,
}

/// One track of words: its name in parts, whether it is WebVTT, and what it holds.
fn words_of(trak: &[u8], film: f64) -> Option<(String, String, bool, Vec<Spot>)> {
    let mdia = inner(trak, &[b"mdia"])?;
    let kind = inner(mdia, &[b"hdlr"])?.get(8..12)?;
    let list = inner(mdia, &[b"minf", b"stbl"])?;
    let how = inner(list, &[b"stsd"])?.get(12..16)?;
    let web = how == b"wvtt";
    ([&b"sbtl"[..], b"text", b"subt"].contains(&kind) && (web || how == b"tx3g")).then_some(())?;
    let head = inner(mdia, &[b"mdhd"])?;
    let (scale, tongue) = if head.first()? == &1 { (head.get(20..24)?, head.get(32..34)?) } else { (head.get(12..16)?, head.get(20..22)?) };
    let (scale, tongue) = (uint(scale).max(1) as f64, uint(tongue) as u32);
    let tongue: String = [10, 5, 0].iter().filter_map(|s| char::from_u32((tongue >> s & 31) + 0x60)).collect();
    let title = inner(trak, &[b"udta", b"name"]).map(text).unwrap_or_default();
    // Where its beginning stands in the film.
    let mut moved = 0.0;
    if let Some(e) = inner(trak, &[b"edts", b"elst"]) {
        let new = e.first() == Some(&1);
        for one in table(e, 0, if new { 20 } else { 12 }) {
            let (long, at) = if new { (uint(&one[..8]), uint(&one[8..16]) as i64) } else { (uint(&one[..4]), i64::from(uint(&one[4..8]) as u32 as i32)) };
            if at >= 0 {
                moved -= at as f64 / scale;
                break;
            }
            moved += long as f64 / film;
        }
    }
    let stsz = inner(list, &[b"stsz"])?;
    let same = uint(stsz.get(4..8)?);
    let count = uint(stsz.get(8..12)?) as usize;
    let sizes: Vec<u64> = if same > 0 { vec![same; count.min(1 << 20)] } else { table(stsz, 4, 4).into_iter().map(uint).collect() };
    let chunks: Vec<u64> = match inner(list, &[b"stco"]) {
        Some(b) => table(b, 0, 4).into_iter().map(uint).collect(),
        None => table(inner(list, &[b"co64"])?, 0, 8).into_iter().map(uint).collect(),
    };
    let runs: Vec<(usize, usize)> = table(inner(list, &[b"stsc"])?, 0, 12).into_iter().map(|r| (uint(&r[..4]) as usize, uint(&r[4..8]) as usize)).collect();
    let mut longs = table(inner(list, &[b"stts"])?, 0, 8).into_iter().flat_map(|t| std::iter::repeat_n(uint(&t[4..]), uint(&t[..4]) as usize));
    let (mut out, mut sizes, mut clock, mut run) = (Vec::new(), sizes.into_iter(), 0u64, 0);
    'all: for (n, start) in chunks.into_iter().enumerate() {
        while runs.get(run + 1).is_some_and(|r| r.0 <= n + 1) {
            run += 1;
        }
        let mut at = start;
        for _ in 0..runs.get(run)?.1 {
            let (Some(size), Some(long)) = (sizes.next(), longs.next()) else { break 'all };
            out.push(Spot { at, size, from: clock as f64 / scale + moved, long: long as f64 / scale });
            at += size;
            clock += long;
        }
    }
    Some((tongue, title, web, out))
}

/// The words of one sample.
fn sample(b: &[u8], web: bool) -> Option<String> {
    let words = if web {
        let all = boxes(b);
        let said: Vec<String> = all.iter().filter(|x| x.0 == b"vttc").filter_map(|x| inner(x.1, &[b"payl"])).map(text).collect();
        said.join("\n")
    } else {
        let n = uint(b.get(..2)?) as usize;
        match b.get(2..2 + n)? {
            [0xfe, 0xff, wide @ ..] => String::from_utf16_lossy(&wide.chunks_exact(2).map(|c| u16::from_be_bytes([c[0], c[1]])).collect::<Vec<_>>()),
            b => text(b),
        }
    };
    let words = words.replace('\r', "\n").lines().map(|l| plain(l.trim())).collect::<Vec<_>>().join("\n");
    let words = words.trim();
    (!words.is_empty()).then(|| words.into())
}

fn mp4(f: &mut Source, tell: &mut dyn FnMut(Vec<Subs>) -> bool) -> Result<()> {
    let moov = loop {
        if f.at + 8 > f.long {
            return Ok(());
        }
        let from = f.at;
        let head = f.take(8)?;
        let size = match uint(&head[..4]) {
            0 => f.long - from,
            1 => uint(&f.take(8)?),
            n => n,
        };
        let to = from.checked_add(size).filter(|t| *t >= f.at && *t <= f.long).ok_or_else(wrong)?;
        if &head[4..] == b"moov" {
            break f.take(to - f.at)?;
        }
        f.go(to)?;
    };
    let film = inner(&moov, &[b"mvhd"]).and_then(|h| h.get(if h.first() == Some(&1) { 20..24 } else { 12..16 })).map_or(1000.0, |s| uint(s).max(1) as f64);
    let mut all = Vec::new();
    for (tongue, title, web, spots) in boxes(&moov).into_iter().filter(|b| b.0 == b"trak").filter_map(|b| words_of(b.1, film)) {
        let mut cues = Vec::new();
        for s in spots.iter().filter(|s| s.size > 2 && s.size < SAID) {
            f.go(s.at)?;
            if let Some(words) = sample(&f.take(s.size)?, web) {
                cues.push(Cue { from: s.from, to: s.from + s.long, words });
            }
        }
        all.push(Subs { name: named(&tongue, &title, all.len()), cues, inside: true });
    }
    if !all.is_empty() {
        tell(all);
    }
    Ok(())
}

/// Two of one name are told apart by their number.
pub fn apart(all: &mut [Subs]) {
    let names: Vec<String> = all.iter().map(|s| s.name.clone()).collect();
    for (i, s) in all.iter_mut().enumerate() {
        let before = names[..i].iter().filter(|n| **n == s.name).count();
        if before > 0 {
            s.name = format!("{} {}", s.name, before + 1);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn styles_are_left_out() {
        assert_eq!(styled("{\\an8\\i1}One\\Ntwo\\hthree{\\i0}").as_deref(), Some("One\ntwo three"));
        assert_eq!(styled("{\\pos(1,2)\\p1}m 0 0 l 5 5"), None);
        assert_eq!(styled("{\\pos(4,5)}At a place").as_deref(), Some("At a place"));
        let t = Track { number: 1, kind: Kind::Styled, front: Vec::new(), packed: false, cues: Vec::new() };
        assert_eq!(t.words(b"3,0,Default,,0,0,0,,Yes, with commas, too").as_deref(), Some("Yes, with commas, too"));
    }

    #[test]
    fn packed_and_shortened_words_are_whole_again() {
        use std::io::Write;
        let mut t = Track { number: 1, kind: Kind::Plain, front: b"He".to_vec(), packed: false, cues: Vec::new() };
        assert_eq!(t.words(b"llo").as_deref(), Some("Hello"));
        let mut z = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::fast());
        z.write_all(b"Packed").unwrap();
        t.packed = true;
        assert_eq!(t.words(&z.finish().unwrap()).as_deref(), Some("Packed"));
    }

    #[test]
    fn an_end_is_found_for_what_has_none() {
        let c = |from: f64, to: f64| Cue { from, to, words: "x".into() };
        let all = ordered(&[c(9.0, f64::INFINITY), c(1.0, f64::INFINITY), c(3.0, 4.0)]);
        assert_eq!(all, [c(1.0, 3.0), c(3.0, 4.0), c(9.0, 14.0)]);
    }

    #[test]
    fn nonsense_ends_well() {
        let path = std::env::temp_dir().join(format!("meniscus-inside-{}.mkv", std::process::id()));
        let mut seed = 7u32;
        for n in 0..300 {
            let mut b = if n % 2 == 0 { vec![0x1a, 0x45, 0xdf, 0xa3, 0x80, 0x18, 0x53, 0x80, 0x67, 0xff] } else { b"\0\0\0\x08ftyp\0\0\x01\0moov".to_vec() };
            for _ in 0..400 {
                seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                b.push((seed >> 24) as u8);
            }
            std::fs::write(&path, &b).unwrap();
            let _ = read(path.to_str().unwrap(), &mut |_| true);
        }
        let _ = std::fs::remove_file(&path);
    }

    /// `SUBS=<folder>`: films that ffmpeg made of the same words.
    #[test]
    #[ignore = "needs films"]
    fn films_say_what_was_put_in() {
        let folder = std::env::var("SUBS").unwrap();
        for name in ["text.mkv", "live.mkv", "vtt.webm", "text.mp4", "big.mkv"] {
            let (mut last, mut told, t) = (Vec::new(), 0, Instant::now());
            read(&format!("{folder}/{name}"), &mut |s| {
                told += 1;
                last = s;
                true
            })
            .unwrap();
            println!("{name}: {told} times, {:?}: {last:?}", t.elapsed());
            assert_eq!(last.len(), if name == "big.mkv" { 1 } else { 2 }, "{name}");
            assert!(name == "big.mkv" || last[0].name.starts_with("English"), "{name}");
            for (s, (first, end)) in last.iter().zip([("Hello there", "The end"), ("Hallo there", "Das Ende")]) {
                let near = |a: f64, b: f64| (a - b).abs() < 0.05;
                assert_eq!(s.cues.iter().map(|c| c.words.as_str()).collect::<Vec<_>>(), [first, "Two lines\nof words – ü", end], "{name}");
                assert!(near(s.cues[0].from, 1.0) && near(s.cues[0].to, 3.5) && near(s.cues[2].from, 20.25) && near(s.cues[2].to, 22.0), "{name}: {:?}", s.cues);
            }
        }
    }
}

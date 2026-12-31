//! What an H.265 stream says of itself, by the specification (ITU-T H.265): its sets, and the head of each picture.

/// None: it says something that cannot be.
type May<T> = Option<T>;

/// Reads bit by bit, with the bytes that only keep start codes apart left out.
struct Bits {
    data: Vec<u8>,
    at: usize,
}

impl Bits {
    /// `nal`: with its head of two bytes.
    fn new(nal: &[u8]) -> Self {
        let mut data = Vec::with_capacity(nal.len());
        let mut zeros = 0;
        for &b in nal.iter().skip(2) {
            if zeros >= 2 && b == 3 {
                zeros = 0;
                continue;
            }
            zeros = if b == 0 { zeros + 1 } else { 0 };
            data.push(b);
        }
        Self { data, at: 0 }
    }

    fn bit(&mut self) -> May<bool> {
        let b = *self.data.get(self.at / 8)? >> (7 - self.at % 8) & 1;
        self.at += 1;
        Some(b == 1)
    }

    fn u(&mut self, n: u32) -> May<u32> {
        (0..n).try_fold(0u32, |v, _| Some(v << 1 | u32::from(self.bit()?)))
    }

    fn skip(&mut self, n: usize) {
        self.at += n;
    }

    fn ue(&mut self) -> May<u32> {
        let mut n = 0;
        while !self.bit()? {
            n += 1;
            if n > 31 {
                return None;
            }
        }
        Some((1u32 << n) - 1 + self.u(n)?)
    }

    fn se(&mut self) -> May<i32> {
        let v = self.ue()?;
        Some(if v % 2 == 1 { v.div_ceil(2) as i32 } else { -((v / 2) as i32) })
    }

    /// No more than `most`.
    fn upto(&mut self, most: u32) -> May<u32> {
        self.ue().filter(|v| *v <= most)
    }
}

/// How the strength of each frequency is weighted, in the order of the stream.
#[derive(Clone, PartialEq, Debug)]
pub struct Lists {
    pub all: [[[u8; 64]; 6]; 4],
    /// The first of each of the two larger sizes.
    pub first: [[u8; 6]; 2],
}

const WITHIN: [u8; 64] = [
    16, 16, 16, 16, 16, 16, 16, 16, 16, 16, 17, 16, 17, 16, 17, 18, 17, 18, 18, 17, 18, 21, 19, 20, 21, 20, 19, 21, 24, 22, 22, 24, 24, 22, 22, 24, 25, 25, 27, 30, 27, 25, 25, 29, 31, 35, 35, 31, 29, 36, 41, 44, 41, 36, 47, 54, 54, 47,
    65, 70, 65, 88, 88, 115,
];
const BETWEEN: [u8; 64] = [
    16, 16, 16, 16, 16, 16, 16, 16, 16, 16, 17, 17, 17, 17, 17, 18, 18, 18, 18, 18, 18, 20, 20, 20, 20, 20, 20, 20, 24, 24, 24, 24, 24, 24, 24, 24, 25, 25, 25, 25, 25, 25, 25, 28, 28, 28, 28, 28, 28, 33, 33, 33, 33, 33, 41, 41, 41, 41,
    54, 54, 54, 71, 71, 91,
];

fn usual(size: usize, matrix: usize) -> [u8; 64] {
    if size == 0 { [16; 64] } else if matrix < 3 { WITHIN } else { BETWEEN }
}

impl Default for Lists {
    fn default() -> Self {
        Self { all: std::array::from_fn(|s| std::array::from_fn(|m| usual(s, m))), first: [[16; 6]; 2] }
    }
}

impl Lists {
    fn read(b: &mut Bits) -> May<Self> {
        let mut l = Self::default();
        for size in 0..4 {
            let step = if size == 3 { 3 } else { 1 };
            for m in (0..6).step_by(step) {
                if !b.bit()? {
                    let back = b.ue()? as usize * step;
                    if back == 0 {
                        l.all[size][m] = usual(size, m);
                        if size > 1 {
                            l.first[size - 2][m] = 16;
                        }
                    } else {
                        let from = m.checked_sub(back)?;
                        l.all[size][m] = l.all[size][from];
                        if size > 1 {
                            l.first[size - 2][m] = l.first[size - 2][from];
                        }
                    }
                    continue;
                }
                let mut next = 8;
                if size > 1 {
                    next = b.se()? + 8;
                    l.first[size - 2][m] = next as u8;
                }
                for i in 0..if size == 0 { 16 } else { 64 } {
                    next = (next + b.se()?).rem_euclid(256);
                    l.all[size][m][i] = next as u8;
                }
            }
        }
        Some(l)
    }
}

/// Which pictures near one are kept: how far each is, and whether this one looks at it. Those before it first.
#[derive(Clone, Default, PartialEq, Debug)]
pub struct Near {
    pub before: Vec<(i32, bool)>,
    pub after: Vec<(i32, bool)>,
}

impl Near {
    pub fn count(&self) -> usize {
        self.before.len() + self.after.len()
    }

    /// `known`: those of the stream. `own`: it is that of one picture. With it, how many the one it was made from has.
    fn read(b: &mut Bits, known: &[Self], own: bool) -> May<(Self, usize)> {
        let mut s = Self::default();
        if !known.is_empty() && b.bit()? {
            let back = if own { b.ue()? as usize + 1 } else { 1 };
            let from = &known[known.len().checked_sub(back)?];
            let less = b.bit()?;
            let by = b.upto(0x7fff)? as i32 + 1;
            let by = if less { -by } else { by };
            // For each of them, and for the picture itself: looked at, or kept at least.
            let mut keeps = Vec::new();
            for _ in 0..=from.count() {
                let used = b.bit()?;
                keeps.push((used, used || b.bit()?));
            }
            let (n, own) = (from.before.len(), from.count());
            let before = from.before.iter().enumerate().map(|(i, p)| (p.0 + by, keeps[i]));
            let after = from.after.iter().enumerate().map(|(i, p)| (p.0 + by, keeps[n + i]));
            let it = std::iter::once((by, keeps[own]));
            let near = |all: &mut dyn Iterator<Item = (i32, (bool, bool))>, sign: i32| all.filter(|(d, k)| d * sign > 0 && k.1).map(|(d, k)| (d, k.0)).collect::<Vec<_>>();
            s.before = near(&mut after.clone().rev().chain(it.clone()).chain(before.clone()), -1);
            s.after = near(&mut before.rev().chain(it).chain(after), 1);
            return (s.count() <= 16).then_some((s, own));
        }
        let (n, m) = (b.upto(16)?, b.upto(16)?);
        for (count, sign, to) in [(n, -1, &mut s.before), (m, 1, &mut s.after)] {
            let mut at = 0;
            for _ in 0..count {
                at += sign * (b.upto(0x7fff)? as i32 + 1);
                to.push((at, b.bit()?));
            }
        }
        (s.count() <= 16).then_some((s, 0))
    }
}

/// What holds for a whole stream.
#[derive(Clone, Default, PartialEq, Debug)]
pub struct Stream {
    pub chroma: u32,
    pub apart: bool,
    pub width: u32,
    pub height: u32,
    /// What is not to be seen: left, right, top, bottom.
    pub hidden: [u32; 4],
    /// Bits of a sample over eight: brightness, colour.
    pub deep: [u32; 2],
    pub order_bits: u32,
    /// Pictures kept at most, how many may come before one that is shown earlier, and how long one may wait for that.
    pub keeps: u32,
    pub late: u32,
    pub waits: u32,
    /// The sizes of its blocks, as they stand there.
    pub block: [u32; 6],
    pub lists: Option<Lists>,
    pub amp: bool,
    pub sao: bool,
    /// Bits of raw samples less one, twice, and the sizes of their blocks; whether they are not smoothed.
    pub raw: Option<([u32; 4], bool)>,
    pub near: Vec<Near>,
    pub far: Option<Vec<(u32, bool)>>,
    pub motion: bool,
    pub strong: bool,
    /// Which part of the range is used, and the numbers of its colours.
    pub full: bool,
    pub colours: Option<[u32; 3]>,
}

impl Stream {
    fn read(b: &mut Bits) -> May<(usize, Self)> {
        let mut s = Self::default();
        b.skip(4);
        let layers = b.u(3)? as usize;
        b.skip(1 + 88 + 8);
        let there: Vec<_> = (0..layers).map(|_| Some((b.bit()?, b.bit()?))).collect::<May<_>>()?;
        if layers > 0 {
            b.skip(2 * (8 - layers));
        }
        there.iter().for_each(|t| b.skip(88 * usize::from(t.0) + 8 * usize::from(t.1)));
        let id = b.upto(15)? as usize;
        s.chroma = b.upto(3)?;
        s.apart = s.chroma == 3 && b.bit()?;
        (s.width, s.height) = (b.upto(16384)?, b.upto(16384)?);
        if b.bit()? {
            let scale = [if matches!(s.chroma, 1 | 2) { 2 } else { 1 }, if s.chroma == 1 { 2 } else { 1 }];
            for (i, v) in s.hidden.iter_mut().enumerate() {
                *v = b.upto(8192)? * scale[i / 2];
            }
        }
        s.deep = [b.upto(8)?, b.upto(8)?];
        s.order_bits = b.upto(12)? + 4;
        let each = b.bit()?;
        for _ in if each { 0 } else { layers }..=layers {
            (s.keeps, s.late, s.waits) = (b.upto(15)? + 1, b.upto(15)?, b.ue()?);
        }
        for v in &mut s.block {
            *v = b.upto(5)?;
        }
        if b.bit()? {
            s.lists = Some(if b.bit()? { Lists::read(b)? } else { Lists::default() });
        }
        (s.amp, s.sao) = (b.bit()?, b.bit()?);
        if b.bit()? {
            s.raw = Some(([b.u(4)?, b.u(4)?, b.upto(2)?, b.upto(2)?], b.bit()?));
        }
        for _ in 0..b.upto(64)? {
            let next = Near::read(b, &s.near, false)?.0;
            s.near.push(next);
        }
        if b.bit()? {
            s.far = Some((0..b.upto(32)?).map(|_| Some((b.u(s.order_bits)?, b.bit()?))).collect::<May<_>>()?);
        }
        (s.motion, s.strong) = (b.bit()?, b.bit()?);
        // How it is to be seen. A stream that ends within that is as good as one without.
        if b.bit()? {
            let _ = s.seen(b);
        }
        (s.width > s.hidden[0] + s.hidden[1] && s.height > s.hidden[2] + s.hidden[3]).then_some((id, s))
    }

    fn seen(&mut self, b: &mut Bits) -> May<()> {
        if b.bit()? && b.u(8)? == 255 {
            b.skip(32);
        }
        if b.bit()? {
            b.skip(1);
        }
        if b.bit()? {
            b.skip(3);
            self.full = b.bit()?;
            if b.bit()? {
                self.colours = Some([b.u(8)?, b.u(8)?, b.u(8)?]);
            }
        }
        Some(())
    }

    /// As large as it is seen.
    pub fn size(&self) -> (u32, u32) {
        (self.width - self.hidden[0] - self.hidden[1], self.height - self.hidden[2] - self.hidden[3])
    }

    /// How large the largest blocks are, as a power of two.
    fn largest(&self) -> u32 {
        self.block[0] + 3 + self.block[1]
    }
}

/// What holds for some of its pictures.
#[derive(Clone, Default, PartialEq, Debug)]
pub struct Sheet {
    pub of: usize,
    pub dependent: bool,
    pub shows: bool,
    pub extra: u32,
    pub signs: bool,
    pub cabac: bool,
    pub refs: [u32; 2],
    pub qp: i32,
    pub within: bool,
    pub skips: bool,
    /// How deep the strength changes, if it does.
    pub qp_deep: Option<u32>,
    pub colour_qp: [i32; 2],
    pub slice_qp: bool,
    pub weighted: [bool; 2],
    pub lossless: bool,
    pub rows_apart: bool,
    /// The widths and heights of the tiles in blocks, all the same or not, and whether edges between them are smoothed.
    pub tiles: Option<(Vec<u32>, Vec<u32>, bool, bool)>,
    pub over_slices: bool,
    pub edge_changes: bool,
    pub edge_off: bool,
    pub edge: [i32; 2],
    pub lists: Option<Lists>,
    pub order_changes: bool,
    pub merge: u32,
    pub more: bool,
}

impl Sheet {
    fn read(b: &mut Bits, streams: &[Option<Stream>]) -> May<(usize, Self)> {
        let mut p = Self::default();
        let id = b.upto(63)? as usize;
        p.of = b.upto(15)? as usize;
        (p.dependent, p.shows, p.extra) = (b.bit()?, b.bit()?, b.u(3)?);
        (p.signs, p.cabac) = (b.bit()?, b.bit()?);
        p.refs = [b.upto(14)?, b.upto(14)?];
        p.qp = b.se()?;
        (p.within, p.skips) = (b.bit()?, b.bit()?);
        p.qp_deep = if b.bit()? { Some(b.upto(3)?) } else { None };
        p.colour_qp = [b.se()?, b.se()?];
        p.slice_qp = b.bit()?;
        p.weighted = [b.bit()?, b.bit()?];
        p.lossless = b.bit()?;
        let tiles = b.bit()?;
        p.rows_apart = b.bit()?;
        if tiles {
            let s = streams.get(p.of)?.as_ref()?;
            let blocks = [s.width, s.height].map(|v| v.div_ceil(1 << s.largest()));
            let count = [b.upto(19)? + 1, b.upto(21)? + 1];
            let even = b.bit()?;
            let mut all = [Vec::new(), Vec::new()];
            for ((to, n), whole) in all.iter_mut().zip(count).zip(blocks) {
                if even {
                    to.extend((0..n).map(|i| (i + 1) * whole / n - i * whole / n));
                } else {
                    for _ in 1..n {
                        to.push(b.ue()?.checked_add(1)?);
                    }
                    to.push(whole.checked_sub(to.iter().try_fold(0u32, |a, v| a.checked_add(*v))?)?);
                }
                if to.contains(&0) {
                    return None;
                }
            }
            let [w, h] = all;
            p.tiles = Some((w, h, even, b.bit()?));
        }
        p.over_slices = b.bit()?;
        if b.bit()? {
            (p.edge_changes, p.edge_off) = (b.bit()?, b.bit()?);
            if !p.edge_off {
                p.edge = [b.se()?, b.se()?];
            }
        }
        if b.bit()? {
            p.lists = Some(Lists::read(b)?);
        }
        p.order_changes = b.bit()?;
        p.merge = b.upto(4)?;
        p.more = b.bit()?;
        Some((id, p))
    }
}

/// The head of a picture, as far as it is of use here.
#[derive(Clone, Default, PartialEq, Debug)]
pub struct Head {
    pub sheet: usize,
    pub kind: u8,
    pub layer: u8,
    pub intra: bool,
    pub shown: bool,
    pub order: u32,
    pub near: Near,
    /// How many bits its own list took, and how many the list has that it was made from.
    pub near_bits: usize,
    pub near_from: usize,
    /// Pictures farther away: which, whether by the whole number, and whether it looks at them.
    pub far: Vec<(i32, bool, bool)>,
}

/// Those that a stream can begin with; and of those the ones after which nothing before is known.
pub fn begins(kind: u8) -> bool {
    (16..24).contains(&kind)
}

pub fn alone(kind: u8) -> bool {
    kind == 19 || kind == 20
}

/// All that was said so far.
#[derive(Clone, Default)]
pub struct Sets {
    pub streams: [Option<Stream>; 16],
    pub sheets: Vec<Option<Sheet>>,
}

pub fn kind(nal: &[u8]) -> u8 {
    nal.first().map_or(63, |b| b >> 1 & 63)
}

impl Sets {
    /// Keeps a set. Whether it was one.
    pub fn keep(&mut self, nal: &[u8]) -> bool {
        match kind(nal) {
            33 => {
                if let Some((id, s)) = Stream::read(&mut Bits::new(nal)) {
                    self.streams[id] = Some(s);
                }
            }
            34 => {
                if let Some((id, p)) = Sheet::read(&mut Bits::new(nal), &self.streams) {
                    self.sheets.resize(64, None);
                    self.sheets[id] = Some(p);
                }
            }
            _ => return false,
        }
        true
    }

    pub fn of(&self, h: &Head) -> May<(&Stream, &Sheet)> {
        let p = self.sheets.get(h.sheet)?.as_ref()?;
        Some((self.streams[p.of].as_ref()?, p))
    }

    /// The head of a picture; none where it is a later part of one.
    pub fn head(&self, nal: &[u8]) -> May<Head> {
        // It is short: the rest is the picture.
        let b = &mut Bits::new(&nal[..nal.len().min(1024)]);
        if !b.bit()? {
            return None;
        }
        let mut h = Head { kind: kind(nal), layer: (nal.get(1)? & 7).checked_sub(1)?, shown: true, ..Head::default() };
        if begins(h.kind) {
            b.skip(1);
        }
        h.sheet = b.upto(63)? as usize;
        let (s, p) = self.of(&h)?;
        b.skip(p.extra as usize);
        h.intra = b.upto(2)? == 2;
        if p.shows {
            h.shown = b.bit()?;
        }
        if s.apart {
            b.skip(2);
        }
        if alone(h.kind) {
            return Some(h);
        }
        h.order = b.u(s.order_bits)?;
        if !b.bit()? {
            let from = b.at;
            (h.near, h.near_from) = Near::read(b, &s.near, true)?;
            h.near_bits = b.at - from;
        } else {
            let n = b.u(bits(s.near.len()))? as usize;
            h.near = s.near.get(n)?.clone();
        }
        if let Some(known) = &s.far {
            let listed = if known.is_empty() { 0 } else { b.upto(32)? as usize };
            let own = b.upto(32)? as usize;
            let mut turns = 0;
            for i in 0..listed + own {
                let (order, used) = if i < listed { *known.get(b.u(bits(known.len()))? as usize)? } else { (b.u(s.order_bits)?, b.bit()?) };
                if i == 0 || i == listed {
                    turns = 0;
                }
                let whole = b.bit()?;
                if whole {
                    turns += b.upto(1 << 20)? as i32;
                }
                h.far.push((if whole { order as i32 - (turns << s.order_bits) } else { order as i32 }, whole, used));
            }
        }
        Some(h)
    }
}

/// How many bits tell `n` things apart.
fn bits(n: usize) -> u32 {
    if n < 2 { 0 } else { (n - 1).ilog2() + 1 }
}

/// The parts of a stream between its start codes.
pub fn parts(all: &[u8]) -> Vec<&[u8]> {
    let mut starts = Vec::new();
    let mut i = 0;
    while i + 3 <= all.len() {
        if all[i + 2] > 1 {
            i += 3;
        } else if all[i..i + 3] == [0, 0, 1] {
            starts.push(i);
            i += 3;
        } else {
            i += 1;
        }
    }
    let ends = starts.iter().skip(1).copied().chain([all.len()]);
    let cut = |(a, z): (&usize, usize)| {
        let part = &all[a + 3..z];
        &part[..part.iter().rposition(|b| *b != 0).map_or(0, |n| n + 1)]
    };
    starts.iter().zip(ends).map(cut).filter(|p| p.len() > 2).collect()
}

/// The parameter sets in an ISO `hvcC` configuration box, where a container passes that instead of start codes.
pub fn hvcc(all: &[u8]) -> Vec<&[u8]> {
    let mut out = Vec::new();
    if all.len() < 23 || all[0] != 1 {
        return out;
    }
    let mut at = 23;
    for _ in 0..all[22] {
        if at + 3 > all.len() {
            break;
        }
        let n = u16::from_be_bytes([all[at + 1], all[at + 2]]) as usize;
        at += 3;
        for _ in 0..n {
            if at + 2 > all.len() {
                return out;
            }
            let len = u16::from_be_bytes([all[at], all[at + 1]]) as usize;
            at += 2;
            if at + len > all.len() {
                return out;
            }
            if len > 2 {
                out.push(&all[at..at + len]);
            }
            at += len;
        }
    }
    out
}

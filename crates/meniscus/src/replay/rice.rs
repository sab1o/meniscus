//! Sound without loss in few bytes, as FLAC does it: each sample is guessed from the ones before it, and only by how
//! much the guess was off is written, in about as many bits as that is large. What was heard is kept for minutes, so
//! it pays; and it is quicker than a packer for everything.

/// So many samples share a way of guessing, and so many a width.
const STRETCH: usize = 2000;
const PART: usize = 250;
/// Widths that mean something else: all guesses were right; and more ones than this in a row begin a plain number.
const RIGHT: u64 = 31;
const FAR: u32 = 24;
/// The differences of 17-bit samples to the third order, with their sign.
const PLAIN: u32 = 21;

struct Bits {
    out: Vec<u8>,
    held: u64,
    n: u32,
}

impl Bits {
    /// At most 45 bits, all of `v`.
    #[inline(always)]
    fn put(&mut self, v: u64, n: u32) {
        self.held |= v << self.n;
        self.n += n;
        if self.n >= 64 {
            self.out.extend_from_slice(&self.held.to_le_bytes());
            self.n -= 64;
            // At most 45 bits per call, so only this value can straddle the word.
            self.held = v >> (n - self.n);
        }
    }
}

struct Read<'a> {
    from: &'a [u8],
    held: u64,
    n: u32,
}

impl Read<'_> {
    fn fill(&mut self) {
        while self.n <= 56 {
            let (first, rest) = self.from.split_first().map_or((0, &[][..]), |(f, r)| (*f, r));
            self.held |= u64::from(first) << self.n;
            self.from = rest;
            self.n += 8;
        }
    }

    fn get(&mut self, n: u32) -> u64 {
        self.fill();
        let v = self.held & ((1 << n) - 1);
        self.held >>= n;
        self.n -= n;
        v
    }

    /// How many ones come before the next zero, up to [`FAR`].
    fn ones(&mut self) -> u32 {
        self.fill();
        let n = self.held.trailing_ones().min(FAR);
        let used = if n == FAR { FAR } else { n + 1 };
        self.held >>= used;
        self.n -= used;
        n
    }
}

/// What the three before it, the latest first, make one expect.
fn guess(p: &[i32; 3], order: usize) -> i32 {
    match order {
        0 => 0,
        1 => p[0],
        2 => 2 * p[0] - p[1],
        _ => 3 * (p[0] - p[1]) + p[2],
    }
}

fn folded(e: i32) -> u32 {
    ((e << 1) ^ (e >> 31)) as u32
}

/// The four ways to write two channels: both, one with what the other is off it, or their middle with that.
fn ways(l: i16, r: i16) -> [i32; 4] {
    let (l, r) = (i32::from(l), i32::from(r));
    [l, r, l - r, (l + r) >> 1]
}
const PAIRS: [(usize, usize); 4] = [(0, 1), (0, 2), (2, 1), (3, 2)];

/// Pairs of samples, left and right in turn. None: it would be no smaller.
pub fn pack(px: &[i16]) -> Option<Box<[u8]>> {
    // Windows often supplies a mono microphone as identical stereo channels.
    // Decide once for the entire batch, including the predictor history.
    let mono = px.as_chunks::<2>().0.iter().all(|[l, r]| l == r);
    let mut bits = Bits { out: Vec::with_capacity(if mono { px.len() } else { px.len() * 2 }), held: 0, n: 0 };
    // Each way with the three samples before the stretch.
    let mut all = [[0i32; 3 + STRETCH]; 4];
    for stretch in px.as_chunks::<2>().0.chunks(STRETCH) {
        let n = stretch.len();
        if mono {
            for (to, &[l, _]) in all[0][3..].iter_mut().zip(stretch) {
                *to = i32::from(l);
            }
        } else {
            for (i, &[l, r]) in stretch.iter().enumerate() {
                for (to, v) in all.iter_mut().zip(ways(l, r)) {
                    to[i + 3] = v;
                }
            }
        }
        // What each way and order would cost, about: 2000 times 2^19 at most.
        let mut costs = [[0; 4]; 4];
        for (c, cost) in all.iter().zip(&mut costs).take(if mono { 1 } else { 4 }) {
            let c = &c[..n + 3];
            let mut sums = [0u32; 4];
            for ((v, a), (b, z)) in c[3..].iter().zip(&c[2..]).zip(c[1..].iter().zip(c)) {
                sums[0] += v.unsigned_abs();
                sums[1] += (v - a).unsigned_abs();
                sums[2] += (v - 2 * a + b).unsigned_abs();
                sums[3] += (v - 3 * (a - b) - z).unsigned_abs();
            }
            *cost = sums;
        }
        let best = costs.map(|c| (0..4).min_by_key(|o| c[*o]).unwrap_or(0));
        let width = |w: usize| (costs[w][best[w]] as f32 / stretch.len() as f32 + 0.5).log2();
        let way = if mono {
            1 // left and left minus right
        } else {
            (0..4).min_by(|a, b| (width(PAIRS[*a].0) + width(PAIRS[*a].1)).total_cmp(&(width(PAIRS[*b].0) + width(PAIRS[*b].1)))).unwrap_or(0)
        };
        bits.put(way as u64, 2);
        for w in [PAIRS[way].0, PAIRS[way].1] {
            if mono && w == 2 {
                // The difference is identically zero. Emit the usual zero
                // residual markers without building or searching that plane.
                bits.put(0, 2);
                for _ in 0..n.div_ceil(PART) {
                    bits.put(RIGHT, 5);
                }
                continue;
            }
            let order = best[w];
            bits.put(order as u64, 2);
            let c = &all[w];
            let mut es = [0u32; STRETCH];
            // One loop for each, or each sample would ask.
            match order {
                0 => (0..n).for_each(|i| es[i] = folded(c[i + 3])),
                1 => (0..n).for_each(|i| es[i] = folded(c[i + 3] - c[i + 2])),
                2 => (0..n).for_each(|i| es[i] = folded(c[i + 3] - 2 * c[i + 2] + c[i + 1])),
                _ => (0..n).for_each(|i| es[i] = folded(c[i + 3] - 3 * (c[i + 2] - c[i + 1]) - c[i])),
            }
            for es in es[..n].chunks(PART) {
                let sum = es.iter().sum::<u32>();
                if sum == 0 {
                    bits.put(RIGHT, 5);
                    continue;
                }
                let k = (sum / es.len() as u32).checked_ilog2().unwrap_or(0).min(20);
                // The one next to it is at times shorter.
                let long = |k: u32| es.iter().map(|e| (e >> k).min(FAR) + 1 + k).sum::<u32>();
                let k = if k > 0 && long(k - 1) < long(k) { k - 1 } else { k };
                bits.put(u64::from(k), 5);
                for &e in es {
                    let q = e >> k;
                    if q < FAR {
                        bits.put((1 << q) - 1 | u64::from(e & ((1 << k) - 1)) << (q + 1), q + 1 + k);
                    } else {
                        bits.put((1 << FAR) - 1 | u64::from(e) << FAR, FAR + PLAIN);
                    }
                }
            }
        }
        if bits.out.len() >= px.len() * 2 {
            return None;
        }
        for c in &mut all {
            c.copy_within(n..n + 3, 0);
        }
    }
    bits.out.extend_from_slice(&bits.held.to_le_bytes()[..bits.n.div_ceil(8) as usize]);
    (bits.out.len() < px.len() * 2).then(|| bits.out.into_boxed_slice())
}

/// The same `pairs` pairs again, bit for bit.
pub fn unpack(from: &[u8], pairs: usize, out: &mut Vec<i16>) {
    out.clear();
    out.reserve(pairs * 2);
    let mut bits = Read { from, held: 0, n: 0 };
    let mut before = [[0i32; 3]; 4];
    let mut two = [[0i32; STRETCH]; 2];
    let mut left = pairs;
    while left > 0 {
        let n = left.min(STRETCH);
        left -= n;
        let way = bits.get(2) as usize;
        for (w, to) in [PAIRS[way].0, PAIRS[way].1].into_iter().zip(&mut two) {
            let order = bits.get(2) as usize;
            let mut p = before[w];
            for part in to[..n].chunks_mut(PART) {
                let k = bits.get(5);
                for v in part {
                    let e = if k == RIGHT {
                        0
                    } else {
                        match bits.ones() {
                            FAR => bits.get(PLAIN) as u32,
                            q => q << k | bits.get(k as u32) as u32,
                        }
                    };
                    let e = (e >> 1) as i32 ^ -((e & 1) as i32);
                    *v = e + guess(&p, order);
                    p = [*v, p[0], p[1]];
                }
            }
        }
        for (&a, &b) in two[0][..n].iter().zip(&two[1][..n]) {
            let (l, r) = match way {
                0 => (a, b),
                1 => (a, a - b),
                2 => (a + b, b),
                // The bit the middle lost is the lowest of the difference.
                _ => {
                    let sum = a * 2 + (b & 1);
                    ((sum + b) >> 1, (sum - b) >> 1)
                }
            };
            out.extend([l as i16, r as i16]);
            for (p, v) in before.iter_mut().zip(ways(l as i16, r as i16)) {
                *p = [v, p[0], p[1]];
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn there_and_back(px: &[i16]) -> usize {
        let Some(packed) = pack(px) else { return px.len() * 2 };
        let mut out = Vec::new();
        unpack(&packed, px.len() / 2, &mut out);
        assert!(out == px, "{} samples", px.len());
        packed.len()
    }

    fn noise(seed: &mut u32, bits: u32) -> i16 {
        *seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
        (*seed as i32 >> (32 - bits)) as i16
    }

    /// Against the general packer used before, with the bytes of the differences set apart, on what Windows plays itself and on made-up sound.
    #[test]
    #[ignore = "a measurement; reads the sounds of Windows"]
    fn how_small() {
        use std::time::Instant;
        let mut all: Vec<(String, Vec<i16>)> = Vec::new();
        for f in std::fs::read_dir(r"C:\Windows\Media").unwrap().flatten().filter(|f| f.path().extension().is_some_and(|e| e == "wav")) {
            let b = std::fs::read(f.path()).unwrap();
            let Some(at) = b.windows(4).position(|w| w == b"data") else { continue };
            if b[22] == 2 && b[34] == 16 {
                all.push(("Windows' sounds".into(), b[at + 8..].as_chunks::<2>().0.iter().map(|c| i16::from_le_bytes(*c)).collect()));
            }
        }
        let mut s = 7;
        let tone = |i: usize, s: &mut u32, loud: f32, hiss: u32| {
            let t = i as f32 / 48000.0;
            let v: f32 = (1..12).map(|h| (t * 196.0 * h as f32 * 6.2832 * (1.0 + 0.001 * h as f32)).sin() / h as f32).sum();
            (v * loud * (0.6 + 0.4 * (t * 5.0).sin()) + f32::from(noise(s, hiss))) as i16
        };
        all.push(("chords with hiss".into(), (0..480000).flat_map(|i| { let a = tone(i, &mut s, 6000.0, 8); [a, tone(i + 40, &mut s, 5000.0, 8)] }).collect()));
        all.push(("a voice in the middle".into(), (0..480000).flat_map(|i| { let a = if i / 24000 % 3 == 0 { noise(&mut s, 5) } else { tone(i, &mut s, 3000.0, 7) }; [a, a] }).collect()));
        all.push(("a loud game".into(), (0..480000).flat_map(|i| { let a = tone(i, &mut s, 9000.0, 13); [a, a / 2 + noise(&mut s, 12)] }).collect()));
        all.push(("a quiet room".into(), (0..480000).flat_map(|_| { let a = noise(&mut s, 4); [a, a] }).collect()));
        let mut sums: Vec<(String, [f64; 6])> = Vec::new();
        for (name, px) in &all {
            let mut n = [0.0; 6];
            for px in px.chunks(24000) {
                let t = Instant::now();
                let old = {
                    let mut planes = vec![0; px.len() * 2];
                    let (mut last, pairs) = ([0i16; 2], px.len() / 2);
                    for (i, &[l, r]) in px.as_chunks::<2>().0.iter().enumerate() {
                        for (ch, v) in [l, r.wrapping_sub(l)].into_iter().enumerate() {
                            let d = v.wrapping_sub(last[ch]);
                            last[ch] = v;
                            [planes[2 * ch * pairs + i], planes[(2 * ch + 1) * pairs + i]] = ((d << 1) ^ (d >> 15)).to_le_bytes();
                        }
                    }
                    let mut packed = Vec::with_capacity(planes.len());
                    flate2::Compress::new(flate2::Compression::fast(), false).compress_vec(&planes, &mut packed, flate2::FlushCompress::Finish).unwrap();
                    packed
                };
                n[1] += old.len().min(px.len() * 2) as f64;
                n[2] += t.elapsed().as_secs_f64();
                let t = Instant::now();
                let new = pack(px);
                n[3] += new.as_ref().map_or(px.len() * 2, |b| b.len()) as f64;
                n[4] += t.elapsed().as_secs_f64();
                let (t, mut out) = (Instant::now(), Vec::new());
                if let Some(b) = &new { unpack(b, px.len() / 2, &mut out); assert!(out == px); }
                n[5] += t.elapsed().as_secs_f64();
                n[0] += px.len() as f64 * 2.0;
            }
            match sums.iter_mut().find(|s| s.0 == *name) {
                Some(s) => s.1.iter_mut().zip(n).for_each(|(a, b)| *a += b),
                None => sums.push((name.clone(), n)),
            }
        }
        for (name, n) in sums {
            let secs = n[0] / 192000.0;
            println!("{name} ({secs:.0} s): before {:.1} %, now {:.1} %; a second of it took {:.2} ms, now {:.2} and {:.2} back", n[1] / n[0] * 100.0, n[3] / n[0] * 100.0, n[2] / secs * 1e3, n[4] / secs * 1e3, n[5] / secs * 1e3);
        }
    }

    #[test]
    fn one_different_sample_keeps_both_channels() {
        let mut px: Vec<_> = (0..12000).flat_map(|i| [i as i16; 2]).collect();
        assert!(there_and_back(&px) < 1000);
        *px.last_mut().unwrap() -= 1;
        assert!(there_and_back(&px) < 1000);
    }

    #[test]
    fn every_sample_comes_back() {
        let mut s = 1;
        assert_eq!(there_and_back(&[]), 0);
        for n in [1, 2, 249, 250, 251, 1999, 2001, 12000, 12960] {
            for bits in [1, 2, 5, 12, 16] {
                there_and_back(&(0..n * 2).map(|_| noise(&mut s, bits)).collect::<Vec<_>>());
            }
            // The extremes in turn, on both sides alike and against one another; one side alone; a click in silence.
            let ends = |i: usize| if i % 2 == 0 { i16::MAX } else { i16::MIN };
            there_and_back(&(0..n * 2).map(|i| ends(i / 2)).collect::<Vec<_>>());
            there_and_back(&(0..n * 2).map(ends).collect::<Vec<_>>());
            there_and_back(&(0..n * 2).map(|i| if i % 2 == 0 { noise(&mut s, 16) } else { 0 }).collect::<Vec<_>>());
            let mut click = vec![0i16; n * 2];
            click[n] = i16::MIN;
            there_and_back(&click);
        }
        assert!(there_and_back(&[0; 24000]) < 80, "silence");
        // A tone, whose guesses need all three before it across the edges of the stretches.
        there_and_back(&(0..26000).map(|i| ((i / 2) as f32 * 0.01).sin().mul_add(32000.0, 0.0) as i16).collect::<Vec<_>>());
    }
}

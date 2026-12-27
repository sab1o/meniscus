//! Parts of a large file that libdeflate packed, one after the other as a single stream.
//!
//! libdeflate packs tighter in less time than zlib does, but each piece it makes says at its end that everything ends there. In
//! deflate only the head of the last block says so, and nothing tells where that one starts, so the piece is walked through
//! once: only how long each code is counts, nothing is unpacked.

/// How far a code leads: its own bits and those that follow it, and what it was.
const SKIP: u8 = 31;
const LENGTH: u8 = 32;
const END: u8 = 64;

struct Bits<'a> {
    all: &'a [u8],
    /// In bits.
    at: usize,
}

impl Bits<'_> {
    /// The next 57 at least, and zeros behind the last one.
    #[inline(always)]
    fn look(&self) -> u64 {
        let i = self.at >> 3;
        let word = match self.all.get(i..i + 8) {
            Some(b) => u64::from_le_bytes(b.try_into().unwrap()),
            None => self.all.get(i..).unwrap_or_default().iter().rev().fold(0, |n, &b| n << 8 | u64::from(b)),
        };
        word >> (self.at & 7)
    }

    fn take(&mut self, n: usize) -> usize {
        let v = self.look() & ((1 << n) - 1);
        self.at += n;
        v as usize
    }
}

/// What the next bits mean, for codes of these lengths. `what` says it of each: a code that there is not stays 0.
fn codes(lengths: &[u8], table: &mut Vec<u8>, what: impl Fn(usize) -> u8) -> usize {
    let longest = lengths.iter().copied().max().unwrap_or(0).max(1) as usize;
    table.clear();
    table.resize(1 << longest, 0);
    let mut code = 0usize;
    for n in 1..=longest {
        for (i, _) in lengths.iter().enumerate().filter(|l| *l.1 as usize == n) {
            // The first bit of a code is the lowest one of what is read.
            let first = (code as u16).reverse_bits() as usize >> (16 - n);
            table[first..].iter_mut().step_by(1 << n).for_each(|t| *t = what(i) + n as u8);
            code += 1;
        }
        code <<= 1;
    }
    longest
}

fn length_or_byte(i: usize) -> u8 {
    match i {
        0..=255 => 0,
        256 => END,
        257..=264 | 285 => LENGTH,
        _ => LENGTH + ((i - 261) / 4) as u8,
    }
}

fn distance(i: usize) -> u8 {
    (i as u8 / 2).saturating_sub(1)
}

#[derive(Default)]
pub(super) struct Joiner {
    first: Vec<u8>,
    second: Vec<u8>,
}

impl Joiner {
    /// Makes of a whole stream one that another can follow. `None` if it is no stream: it stays as it was then.
    pub(super) fn open(&mut self, stream: &mut Vec<u8>) -> Option<()> {
        let mut b = Bits { all: stream, at: 0 };
        let last = loop {
            let head = b.at;
            let (last, kind) = (b.take(1) == 1, b.take(2));
            match kind {
                0 => {
                    b.at = b.at.next_multiple_of(8);
                    let n = b.take(16);
                    if b.take(16) != n ^ 0xffff {
                        return None;
                    }
                    b.at += n * 8;
                }
                1 => {
                    let mut all = [8u8; 288];
                    all[144..256].fill(9);
                    all[256..280].fill(7);
                    self.block(&mut b, &all, &[5; 30])?;
                }
                2 => {
                    let (n, m, k) = (b.take(5) + 257, b.take(5) + 1, b.take(4) + 4);
                    let mut of = [0u8; 19];
                    for i in &[16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15][..k] {
                        of[*i] = b.take(3) as u8;
                    }
                    // The lengths of the codes are packed the same way. 0 to 18 and up to 7 bits: one byte for both.
                    let bits = codes(&of, &mut self.first, |i| (i as u8) << 3);
                    let mut all = [0u8; 288 + 32];
                    let mut i = 0;
                    while i < n + m {
                        let t = self.first[b.look() as usize & ((1 << bits) - 1)];
                        b.at += (t & 7) as usize;
                        let (what, times) = match t >> 3 {
                            _ if t == 0 => return None,
                            16 => (*all.get(i.checked_sub(1)?)?, b.take(2) + 3),
                            17 => (0, b.take(3) + 3),
                            18 => (0, b.take(7) + 11),
                            n => (n, 1),
                        };
                        all[..n + m].get_mut(i..i + times)?.fill(what);
                        i += times;
                    }
                    let (lengths, distances) = all.split_at(n);
                    self.block(&mut b, lengths, &distances[..m])?;
                }
                _ => return None,
            }
            if b.at > stream.len() * 8 {
                return None;
            }
            if last {
                break head;
            }
        };
        let end = b.at;
        if end.div_ceil(8) != stream.len() {
            return None;
        }
        stream[last >> 3] &= !(1 << (last & 7));
        // An empty block that holds nothing packed: three bits of 0, zeros up to a whole byte, and its length twice.
        stream.resize((end + 3).div_ceil(8), 0);
        stream.extend([0, 0, 0xff, 0xff]);
        Some(())
    }

    fn block(&mut self, b: &mut Bits, lengths: &[u8], distances: &[u8]) -> Option<()> {
        let one = (1usize << codes(lengths, &mut self.first, length_or_byte)) - 1;
        let two = (1usize << codes(distances, &mut self.second, distance)) - 1;
        let (first, second) = (&self.first[..], &self.second[..]);
        while b.at <= b.all.len() * 8 {
            let mut word = b.look();
            // Three bytes as they are take 45 bits at most.
            let mut t = first[word as usize & one];
            for _ in 0..2 {
                if t == 0 || t > SKIP {
                    break;
                }
                word >>= t;
                b.at += t as usize;
                t = first[word as usize & one];
            }
            if t == 0 {
                return None;
            }
            b.at += (t & SKIP) as usize;
            if t & END != 0 {
                return Some(());
            }
            if t & LENGTH != 0 {
                let d = second[b.look() as usize & two];
                if d == 0 {
                    return None;
                }
                b.at += d as usize;
            }
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::measure::Random;

    fn read(packed: &[u8], size: usize) -> Vec<u8> {
        let mut out = vec![0; size];
        assert_eq!(libdeflater::Decompressor::new().deflate_decompress(packed, &mut out).unwrap(), size);
        out
    }

    #[test]
    fn pieces_of_every_level_and_kind_are_one_stream() {
        let (mut r, mut joiner) = (Random::new(7), Joiner::default());
        for round in 0..300 {
            let mut c = libdeflater::Compressor::new(libdeflater::CompressionLvl::new(1 + round % 12).unwrap());
            let (mut plain, mut all) = (Vec::new(), Vec::new());
            for left in (0..1 + r.under(5)).rev() {
                let size = [0, 1 + r.under(4), r.under(300), 65_530 + r.under(12), r.under(200_000)][r.under(5) as usize] as usize;
                let kind = r.under(4);
                let piece: Vec<u8> = (0..size).map(|i| match kind {
                    0 => r.next() as u8,
                    1 => 7,
                    2 => b"some words "[(i + r.under(3) as usize) % 11],
                    _ => (i / 100 * 37) as u8,
                }).collect();
                let mut out = vec![0; c.deflate_compress_bound(size)];
                let n = c.deflate_compress(&piece, &mut out).unwrap();
                out.truncate(n);
                if left > 0 {
                    joiner.open(&mut out).unwrap();
                }
                all.extend(out);
                plain.extend(piece);
            }
            assert!(read(&all, plain.len()) == plain, "{round}");
        }
    }

    #[test]
    fn what_is_no_whole_stream_is_left_as_it_was() {
        let (mut r, mut joiner) = (Random::new(1), Joiner::default());
        let mut good = vec![0; 100_000];
        let plain: Vec<u8> = (0..90_000).map(|i| b"more of the words "[(i + r.under(2) as usize) % 18]).collect();
        let n = libdeflater::Compressor::default().deflate_compress(&plain, &mut good).unwrap();
        good.truncate(n);
        for cut in [0, 1, 2, 60, n / 2, n - 1] {
            let mut bad = good[..cut].to_vec();
            assert!(joiner.open(&mut bad).is_none() && bad == good[..cut], "{cut}");
        }
        let mut long = good.clone();
        long.push(0);
        assert!(joiner.open(&mut long).is_none());
        // Whatever stands there, it ends.
        for _ in 0..3000 {
            let mut bad = good[..200 + r.under(3000) as usize].to_vec();
            let at = r.under(200) as usize;
            bad[at] ^= 1 << r.under(8);
            let _ = joiner.open(&mut bad);
        }
    }
}

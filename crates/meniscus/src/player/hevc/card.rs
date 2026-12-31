//! Has the graphics card decode the pictures of an H.265 stream, and says in which order they are shown.

use super::read::{self, Head, Lists, Sets, Sheet, Stream};
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT, DXGI_FORMAT_NV12, DXGI_FORMAT_P010, DXGI_SAMPLE_DESC};
use windows_core::{Error, GUID, Interface, Result};

/// The pictures that the card can keep for it are as large as a multiple of this.
const EVEN: u32 = 128;
/// No picture.
const NONE: u8 = 0xff;

/// The bits of a sample decide what is asked of the card, and what comes of it.
pub fn made_of(s: &Stream) -> Option<(GUID, DXGI_FORMAT)> {
    match (s.chroma, s.deep) {
        (1, [0, 0]) => Some((D3D11_DECODER_PROFILE_HEVC_VLD_MAIN, DXGI_FORMAT_NV12)),
        (1, [0..=2, 0..=2]) => Some((D3D11_DECODER_PROFILE_HEVC_VLD_MAIN10, DXGI_FORMAT_P010)),
        _ => None,
    }
}

/// Whether this card decodes H.265 at all.
pub fn can(dev: &ID3D11Device) -> bool {
    // SAFETY: a plain question.
    dev.cast::<ID3D11VideoDevice>().is_ok_and(|v| unsafe { v.CheckVideoDecoderFormat(&D3D11_DECODER_PROFILE_HEVC_VLD_MAIN, DXGI_FORMAT_NV12) }.is_ok_and(|b| b.as_bool()))
}

/// One that is kept, for those that look at it or until it is shown.
#[derive(Clone)]
struct Kept {
    order: i32,
    /// Looked at still, and by its whole number.
    used: bool,
    far: bool,
    /// It is yet to be shown; how many came since.
    waits: bool,
    since: u32,
    /// It is to be handed on.
    ready: bool,
    at: (i64, i64),
}

/// What is given on: the picture `slot` of `all`.
pub struct Shown {
    pub all: ID3D11Texture2D,
    pub slot: u32,
    pub hidden: [u32; 4],
    pub size: (u32, u32),
    /// When it is shown, and for how long.
    pub at: (i64, i64),
}

struct Room {
    decoder: ID3D11VideoDecoder,
    all: ID3D11Texture2D,
    views: Vec<ID3D11VideoDecoderOutputView>,
    slots: Vec<Option<Kept>>,
    of: Stream,
}

pub struct Card {
    dev: ID3D11Device,
    video: ID3D11VideoDevice,
    ctx: ID3D11VideoContext,
    room: Option<Room>,
    /// The next to be handed on.
    ready: std::collections::VecDeque<usize>,
    /// The order of the last picture that others count from.
    order: i32,
    /// Nothing before the next picture is known; those that look back past the first one cannot be made.
    fresh: bool,
    drops: bool,
    told: u32,
}

/// The names of the card's own tables, byte by byte.
struct Table(Vec<u8>);

impl Table {
    fn b(&mut self, all: &[u32]) {
        all.iter().for_each(|v| self.0.push(*v as u8));
    }
    fn h(&mut self, v: u32) {
        self.0.extend((v as u16).to_le_bytes());
    }
    fn w(&mut self, v: u32) {
        self.0.extend(v.to_le_bytes());
    }
    /// Fields in one number, the lowest first: how much, and in how many bits.
    fn f(&mut self, all: &[(u32, u32)]) {
        let mut at = 0;
        let v = all.iter().fold(0, |v, (n, bits)| {
            at += bits;
            v | (n & ((1 << bits) - 1)) << (at - bits)
        });
        self.w(v);
    }
}

/// The table of one picture (`DXVA_PicParams_HEVC`). `refs`: those that are kept for later ones, `sets`: which of them this one
/// looks at.
fn table(s: &Stream, p: &Sheet, h: &Head, order: i32, slot: usize, refs: &[(usize, i32, bool)], sets: [[u8; 8]; 3], told: u32) -> Vec<u8> {
    let on = u32::from;
    let mut t = Table(Vec::with_capacity(232));
    t.h(s.width >> (s.block[0] + 3));
    t.h(s.height >> (s.block[0] + 3));
    t.h(s.chroma | on(s.apart) << 2 | s.deep[0] << 3 | s.deep[1] << 6 | (s.order_bits - 4) << 9);
    t.b(&[slot as u32, s.keeps - 1]);
    t.b(&s.block);
    t.b(&[s.near.len() as u32, s.far.as_ref().map_or(0, Vec::len) as u32, p.refs[0], p.refs[1], p.qp as u32, h.near_from as u32]);
    t.h(h.near_bits as u32);
    t.h(0);
    let (raw, rough) = s.raw.unwrap_or_default();
    t.f(&[
        (on(s.lists.is_some()), 1), (on(s.amp), 1), (on(s.sao), 1), (on(s.raw.is_some()), 1), (raw[0], 4), (raw[1], 4), (raw[2], 2), (raw[3], 2), (on(rough), 1),
        (on(s.far.is_some()), 1), (on(s.motion), 1), (on(s.strong), 1), (on(p.dependent), 1), (on(p.shows), 1), (p.extra, 3), (on(p.signs), 1), (on(p.cabac), 1),
    ]);
    let tiles = p.tiles.as_ref();
    t.f(&[
        (on(p.within), 1), (on(p.skips), 1), (on(p.qp_deep.is_some()), 1), (on(p.slice_qp), 1), (on(p.weighted[0]), 1), (on(p.weighted[1]), 1), (on(p.lossless), 1),
        (on(tiles.is_some()), 1), (on(p.rows_apart), 1), (on(tiles.is_some_and(|t| t.2)), 1), (on(tiles.is_none_or(|t| t.3)), 1), (on(p.over_slices), 1),
        (on(p.edge_changes), 1), (on(p.edge_off), 1), (on(p.order_changes), 1), (on(p.more), 1), (on(read::begins(h.kind)), 1), (on(read::alone(h.kind)), 1), (on(read::begins(h.kind) || h.intra), 1),
    ]);
    t.b(&[p.colour_qp[0] as u32, p.colour_qp[1] as u32]);
    t.b(&tiles.map_or([0, 0], |t| [t.0.len() as u32 - 1, t.1.len() as u32 - 1]));
    for (n, all) in [(19, tiles.map(|t| &t.0)), (21, tiles.map(|t| &t.1))] {
        (0..n).for_each(|i| t.h(all.and_then(|a| a.get(i).filter(|_| i + 1 < a.len())).map_or(0, |v| v - 1)));
    }
    t.b(&[p.qp_deep.unwrap_or(0), p.edge[0] as u32, p.edge[1] as u32, p.merge]);
    t.w(order as u32);
    (0..15).for_each(|i| t.b(&[refs.get(i).map_or(u32::from(NONE), |r| r.0 as u32 | on(r.2) << 7)]));
    t.b(&[0]);
    (0..15).for_each(|i| t.w(refs.get(i).map_or(0, |r| r.1 as u32)));
    sets.iter().for_each(|s| t.0.extend(s));
    t.w(0);
    t.w(told);
    t.0
}

/// The weights of the frequencies (`DXVA_Qmatrix_HEVC`).
fn weights(l: &Lists) -> Vec<u8> {
    let mut out = Vec::with_capacity(1000);
    l.all[0].iter().for_each(|m| out.extend(&m[..16]));
    l.all[1].iter().chain(&l.all[2]).chain([&l.all[3][0], &l.all[3][3]]).for_each(|m| out.extend(m));
    out.extend(l.first[0]);
    out.extend([l.first[1][0], l.first[1][3]]);
    out
}

impl Card {
    pub fn new(dev: &ID3D11Device) -> Result<Self> {
        // SAFETY: a plain question.
        let ctx = unsafe { dev.GetImmediateContext()? }.cast()?;
        Ok(Self { dev: dev.clone(), video: dev.cast()?, ctx, room: None, ready: Default::default(), order: 0, fresh: true, drops: false, told: 0 })
    }

    /// All as at the beginning, as after a jump.
    pub fn forget(&mut self) {
        self.ready.clear();
        self.room.iter_mut().for_each(|r| r.slots.iter_mut().for_each(|s| *s = None));
        self.fresh = true;
    }

    /// The next picture counts as the first of a stream.
    pub fn ends(&mut self) {
        self.fresh = true;
    }

    /// Whether there is something to hand on.
    pub fn has(&self) -> bool {
        !self.ready.is_empty()
    }

    pub fn next(&self) -> Option<Shown> {
        let (room, slot) = (self.room.as_ref()?, *self.ready.front()?);
        Some(Shown { all: room.all.clone(), slot: slot as u32, hidden: room.of.hidden, size: room.of.size(), at: room.slots[slot].as_ref()?.at })
    }

    /// It was handed on.
    pub fn took(&mut self) {
        if let (Some(slot), Some(room)) = (self.ready.pop_front(), &mut self.room) {
            if let Some(k) = &mut room.slots[slot] {
                k.ready = false;
            }
            room.tidy();
        }
    }

    /// All that waits is to be shown now.
    pub fn drain(&mut self) {
        while self.one() {}
    }

    /// The earliest of those that wait goes on.
    fn one(&mut self) -> bool {
        let Some(room) = &mut self.room else { return false };
        let next = room.slots.iter_mut().enumerate().filter_map(|(i, s)| s.as_mut().filter(|s| s.waits).map(|s| (i, s))).min_by_key(|(_, s)| s.order);
        let Some((i, k)) = next else { return false };
        (k.waits, k.ready) = (false, true);
        self.ready.push_back(i);
        true
    }

    /// Everything that is there was shown before, and a stream of another kind begins.
    fn settle(&mut self, s: &Stream) -> Result<()> {
        if self.room.as_ref().is_some_and(|r| r.of.width == s.width && r.of.height == s.height && r.of.deep == s.deep && r.slots.len() == slots(s)) {
            self.room.iter_mut().for_each(|r| r.of = s.clone());
            return Ok(());
        }
        self.room = None;
        self.room = Some(Room::new(&self.dev, &self.video, s)?);
        Ok(())
    }

    /// Whether the next picture needs other room, and what is still to be handed on goes first.
    pub fn moves(&self, s: &Stream) -> bool {
        self.room.as_ref().is_some_and(|r| r.of.width != s.width || r.of.height != s.height || r.of.deep != s.deep || r.slots.len() != slots(s))
    }

    /// One picture: `parts` are all that belong to it. False: it cannot be made, as what it looks at came before the first one.
    pub fn decode(&mut self, sets: &Sets, h: &Head, parts: &[&[u8]], at: (i64, i64)) -> Result<bool> {
        let bad = Error::empty;
        let (s, p) = sets.of(h).ok_or_else(bad)?;
        let begins = read::begins(h.kind);
        let anew = begins && (self.fresh || (16..=20).contains(&h.kind));
        if self.fresh && !begins {
            return Ok(false);
        }
        // A picture shown before one that all begins with, but sent after it, looks at what is not there.
        if self.drops && matches!(h.kind, 8 | 9) {
            return Ok(false);
        }
        // Its place in the order of all.
        let most = 1 << s.order_bits;
        let (low, was) = (h.order as i32, self.order.rem_euclid(most));
        let high = self.order - was;
        let high = if anew {
            0
        } else if low < was && was - low >= most / 2 {
            high + most
        } else if low > was && low - was > most / 2 {
            high - most
        } else {
            high
        };
        let order = high + low;
        if anew {
            self.drain();
            if self.has() {
                return Err(MORE.into());
            }
            self.room.iter_mut().for_each(|r| r.let_go());
        }
        self.settle(s)?;
        let looks = self.looks(h, order, most);
        // Room is made for it: what is neither looked at nor waits goes, and else the earliest is shown.
        let slot = loop {
            let room = self.room.as_mut().ok_or_else(bad)?;
            room.tidy();
            if let Some(i) = room.slots.iter().position(Option::is_none) {
                break i;
            }
            if self.one() {
                // Its place is free once it was handed on.
                return Err(MORE.into());
            }
            if !self.ready.is_empty() {
                return Err(MORE.into());
            }
            // More is looked at than there may be: the farthest is let go.
            let room = self.room.as_mut().ok_or_else(bad)?;
            let far = room.slots.iter_mut().flatten().max_by_key(|k| (k.order - order).abs()).ok_or_else(bad)?;
            far.used = false;
        };
        if begins {
            self.drops = anew;
        }
        self.fresh = false;
        if h.layer == 0 && !(h.kind < 16 && h.kind % 2 == 0) && !(6..=9).contains(&h.kind) {
            self.order = order;
        }
        let room = self.room.as_mut().ok_or_else(bad)?;
        let refs: Vec<_> = room.slots.iter().enumerate().filter_map(|(i, k)| k.as_ref().filter(|k| k.used).map(|k| (i, k.order, k.far))).take(15).collect();
        let named = looks.map(|all| std::array::from_fn(|i| all.get(i).and_then(|slot| refs.iter().position(|r| r.0 == *slot)).map_or(NONE, |n| n as u8)));
        self.told = self.told.wrapping_add(1).max(1);
        let head = table(s, p, h, order, slot, &refs, named, self.told);
        let weights = s.lists.as_ref().map(|l| weights(p.lists.as_ref().unwrap_or(l)));
        room.draws(&self.ctx, slot, &head, weights.as_deref(), parts)?;
        for k in room.slots.iter_mut().flatten().filter(|k| k.waits) {
            k.since += 1;
        }
        let waits = h.shown;
        room.slots[slot] = Some(Kept { order, used: true, far: false, waits, since: 0, ready: false, at });
        while self.room.as_ref().is_some_and(|r| {
            let waiting = r.slots.iter().flatten().filter(|k| k.waits);
            let most = if s.waits > 0 { s.late + s.waits - 1 } else { u32::MAX };
            waiting.clone().count() as u32 > s.late || waiting.into_iter().any(|k| k.since >= most)
        }) {
            self.one();
        }
        Ok(true)
    }

    /// Which pictures it looks at: before it, after it, far away. All others that are not kept for later ones are let go.
    fn looks(&mut self, h: &Head, order: i32, most: i32) -> [Vec<usize>; 3] {
        let mut out = [const { Vec::new() }; 3];
        let Some(room) = &mut self.room else { return out };
        let mut keeps = Vec::new();
        for (whole, by, used) in h.far.iter().map(|f| (f.1, f.0, f.2)) {
            let want = if whole { order - h.order as i32 + by } else { by };
            let there = room.slots.iter().position(|k| k.as_ref().is_some_and(|k| k.used && if whole { k.order == want } else { k.order.rem_euclid(most) == want }));
            if let Some(i) = there {
                keeps.push((i, true));
            }
            if used {
                out[2].push(there.unwrap_or(usize::MAX));
            }
        }
        for (n, near) in [&h.near.before, &h.near.after].into_iter().enumerate() {
            for (by, used) in near {
                let there = room.slots.iter().position(|k| k.as_ref().is_some_and(|k| k.used && !k.far && k.order == order + by));
                if let Some(i) = there {
                    keeps.push((i, false));
                }
                if *used {
                    out[n].push(there.unwrap_or(usize::MAX));
                }
            }
        }
        for (i, k) in room.slots.iter_mut().enumerate() {
            if let Some(k) = k {
                let kept = keeps.iter().find(|n| n.0 == i);
                (k.used, k.far) = (kept.is_some(), kept.is_some_and(|n| n.1));
            }
        }
        out
    }
}

/// What waits has to be handed on first; then the same picture is to be given again.
pub const MORE: windows_core::HRESULT = windows::Win32::Media::MediaFoundation::MF_E_NOTACCEPTING;

fn slots(s: &Stream) -> usize {
    s.keeps as usize + 2
}

impl Room {
    fn new(dev: &ID3D11Device, video: &ID3D11VideoDevice, s: &Stream) -> Result<Self> {
        let (guid, format) = made_of(s).ok_or_else(Error::empty)?;
        let up = |v: u32| v.next_multiple_of(EVEN);
        let count = slots(s);
        // SAFETY: descriptions of our own, which outlive the calls.
        unsafe {
            let what = D3D11_VIDEO_DECODER_DESC { Guid: guid, SampleWidth: s.width, SampleHeight: s.height, OutputFormat: format };
            let mut how = None;
            for i in 0..video.GetVideoDecoderConfigCount(&what)? {
                let mut c = Default::default();
                video.GetVideoDecoderConfig(&what, i, &mut c)?;
                if c.ConfigBitstreamRaw == 1 {
                    how = Some(c);
                    break;
                }
                if c.ConfigBitstreamRaw == 2 && how.is_none() {
                    how = Some(c);
                }
            }
            let decoder = video.CreateVideoDecoder(&what, &how.ok_or_else(Error::empty)?)?;
            let desc = D3D11_TEXTURE2D_DESC {
                Width: up(s.width), Height: up(s.height), MipLevels: 1, ArraySize: count as u32, Format: format, SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                Usage: D3D11_USAGE_DEFAULT, BindFlags: D3D11_BIND_DECODER.0 as u32, ..Default::default()
            };
            let mut all = None;
            dev.CreateTexture2D(&desc, None, Some(&mut all))?;
            let all = all.ok_or_else(Error::empty)?;
            let view = |i| {
                let how = D3D11_VIDEO_DECODER_OUTPUT_VIEW_DESC { DecodeProfile: guid, ViewDimension: D3D11_VDOV_DIMENSION_TEXTURE2D, Anonymous: D3D11_VIDEO_DECODER_OUTPUT_VIEW_DESC_0 { Texture2D: D3D11_TEX2D_VDOV { ArraySlice: i } } };
                let mut out = None;
                video.CreateVideoDecoderOutputView(&all, &how, Some(&mut out))?;
                out.ok_or_else(Error::empty)
            };
            let views = (0..count as u32).map(view).collect::<Result<_>>()?;
            Ok(Self { decoder, all, views, slots: vec![None; count], of: s.clone() })
        }
    }

    fn tidy(&mut self) {
        for s in &mut self.slots {
            if s.as_ref().is_some_and(|k| !k.used && !k.waits && !k.ready) {
                *s = None;
            }
        }
    }

    fn let_go(&mut self) {
        self.slots.iter_mut().flatten().for_each(|k| k.used = false);
        self.tidy();
    }

    /// Hands the tables and the picture's bytes to the card, which works on them by itself.
    fn draws(&self, ctx: &ID3D11VideoContext, slot: usize, head: &[u8], weights: Option<&[u8]>, parts: &[&[u8]]) -> Result<()> {
        let view = &self.views[slot];
        // SAFETY: each buffer of the driver is written within what it says it holds, and given back before it is used.
        unsafe {
            let mut tries = 0;
            // It may still be busy with the ones before.
            while let Err(e) = ctx.DecoderBeginFrame(&self.decoder, view, 0, None) {
                tries += 1;
                if tries > 500 {
                    return Err(e);
                }
                std::thread::sleep(std::time::Duration::from_millis(1));
            }
            let went = (|| {
                let put = |kind, write: &mut dyn FnMut(&mut [u8]) -> Option<usize>| -> Result<D3D11_VIDEO_DECODER_BUFFER_DESC> {
                    let (mut size, mut to) = (0, std::ptr::null_mut());
                    ctx.GetDecoderBuffer(&self.decoder, kind, &mut size, &mut to)?;
                    let n = write(std::slice::from_raw_parts_mut(to.cast(), size as usize));
                    ctx.ReleaseDecoderBuffer(&self.decoder, kind)?;
                    Ok(D3D11_VIDEO_DECODER_BUFFER_DESC { BufferType: kind, DataSize: n.ok_or_else(Error::empty)? as u32, ..Default::default() })
                };
                let whole = |from: &[u8], to: &mut [u8]| to.get_mut(..from.len()).map(|t| t.copy_from_slice(from)).map(|()| from.len());
                let mut all = vec![put(D3D11_VIDEO_DECODER_BUFFER_PICTURE_PARAMETERS, &mut |to| whole(head, to))?];
                if let Some(w) = weights {
                    all.push(put(D3D11_VIDEO_DECODER_BUFFER_INVERSE_QUANTIZATION_MATRIX, &mut |to| whole(w, to))?);
                }
                let mut places = Vec::with_capacity(parts.len() * 10);
                all.push(put(D3D11_VIDEO_DECODER_BUFFER_BITSTREAM, &mut |to| {
                    let mut at = 0;
                    for (i, p) in parts.iter().enumerate() {
                        let end = at + 3 + p.len();
                        to.get_mut(at..at + 3)?.copy_from_slice(&[0, 0, 1]);
                        to.get_mut(at + 3..end)?.copy_from_slice(p);
                        // The last one takes what fills the room up to a round number.
                        let full = if i + 1 == parts.len() { end.next_multiple_of(128).min(to.len()) } else { end };
                        to[end..full].fill(0);
                        places.extend((at as u32).to_le_bytes());
                        places.extend(((full - at) as u32).to_le_bytes());
                        places.extend([0, 0]);
                        at = full;
                    }
                    Some(at)
                })?);
                all.push(put(D3D11_VIDEO_DECODER_BUFFER_SLICE_CONTROL, &mut |to| whole(&places, to))?);
                ctx.SubmitDecoderBuffers(&self.decoder, &all)
            })();
            let ended = ctx.DecoderEndFrame(&self.decoder);
            went.and(ended)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_tables_are_as_long_as_the_card_expects() {
        let s = Stream { width: 1920, height: 1088, order_bits: 8, keeps: 5, ..Stream::default() };
        let t = table(&s, &Sheet::default(), &Head::default(), -3, 2, &[(1, -4, true)], [[NONE; 8]; 3], 7);
        assert_eq!(t.len(), 232);
        assert_eq!((t[6], t[7], &t[120..124]), (2, 4, &(-3i32).to_le_bytes()[..]));
        assert_eq!((t[124], t[125], &t[140..144]), (0x81, NONE, &(-4i32).to_le_bytes()[..]));
        assert_eq!(t[228..], 7u32.to_le_bytes());
        assert_eq!(weights(&Lists::default()).len(), 6 * 16 + 14 * 64 + 8);
    }
}

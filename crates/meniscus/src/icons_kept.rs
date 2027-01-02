//! The icons of the dock and of the desktop, packed, by where they come from. Windows keeps each large
//! icon a process ever asked it for, a quarter of a megabyte each, for as long as the process lives, and
//! with them the programs other makers hang into its icons. So a process of its own asks for them at the
//! start and ends; the shell asks only for those that come later. What it told last is kept in a file, so
//! the next start need not wait for it.

use crate::art::{self, ICON_PX};
use shelldata::Image;
use std::collections::HashMap;
use std::io::{Read, Write};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::thread::JoinHandle;

/// When the file and the program behind it were written last: a new version may have a new icon.
type Stamp = (u64, u64);

struct Kept {
    stamp: Stamp,
    icon: Packed,
}

/// A picture, packed.
pub struct Packed {
    pub width: u32,
    pub height: u32,
    pub bytes: Vec<u8>,
}

static KEPT: Mutex<Option<HashMap<String, Kept>>> = Mutex::new(None);
static AHEAD: Mutex<Option<JoinHandle<()>>> = Mutex::new(None);

fn stamp(path: &str, program: &str) -> Stamp {
    use std::os::windows::fs::MetadataExt;
    let of = |p: &str| if p.is_empty() { 0 } else { std::fs::metadata(p).map_or(0, |m| m.last_write_time()) };
    // A number of its own for what shows itself: of those an icon may be kept from an earlier version.
    (of(path), if shows(path) { 1 } else { of(program) })
}

/// A file with a picture in it, which is its icon.
fn shows(path: &str) -> bool {
    std::path::Path::new(path).extension().map(|e| e.to_string_lossy().to_lowercase()).is_some_and(|e| crate::viewer::known(&e) || crate::player::known(&e))
}

static READS: AtomicBool = AtomicBool::new(cfg!(test));

/// This is a process that reads for the shell and ends.
pub fn reads() {
    READS.store(true, Relaxed);
}

/// What is in a picture, with round corners, in the middle of a square. Windows brings a lot with it to read one, so
/// for the shell a process of its own does that.
fn seen(path: &str) -> Option<Image> {
    if !READS.load(Relaxed) {
        let told = read(&art::apart(&format!("picture:{path}"))?)?;
        return told.get(path)?.icon.image();
    }
    framed(&shelldata::icons::thumb_for_path(path, ICON_PX)?)
}

fn framed(from: &Image) -> Option<Image> {
    let side = ICON_PX as usize;
    let (w, h) = (from.width as usize, from.height as usize);
    if w == 0 || h == 0 || w > side || h > side {
        return None;
    }
    let (left, top) = ((side - w) / 2, (side - h) / 2);
    let round = (side as f32 * 0.07).min(w.min(h) as f32 / 2.0);
    let mut bgra = vec![0; side * side * 4];
    for y in 0..h {
        for x in 0..w {
            let past = |at: usize, long: usize| ((at as f32 + 0.5 - long as f32 / 2.0).abs() - (long as f32 / 2.0 - round)).max(0.0);
            let there = (round + 0.5 - past(x, w).hypot(past(y, h))).clamp(0.0, 1.0);
            let (px, to) = (&from.bgra[(y * w + x) * 4..][..4], ((top + y) * side + left + x) * 4);
            bgra[to..to + 3].copy_from_slice(&px[..3]);
            bgra[to + 3] = (f32::from(px[3]) * there).round() as u8;
        }
    }
    Some(Image { width: side as u32, height: side as u32, bgra })
}

/// The icon of `path`, which starts `program` where that is known.
pub fn icon(path: &str, program: &str) -> Option<Image> {
    let read = || shelldata::icons::icon_for_path(path, ICON_PX).map(art::trimmed);
    if path == art::BIN {
        return shelldata::icons::bin(crate::fileops::in_bin().0 == 0, ICON_PX).map(art::trimmed).or_else(read);
    }
    // Of Windows' question for an administrator an empty window may be kept from before.
    if shelldata::icons::asks_for_admin(path) {
        return read();
    }
    let stamp = stamp(path, program);
    let kept = || KEPT.lock().ok().and_then(|k| k.as_ref()?.get(path).filter(|k| k.stamp == stamp).and_then(|k| k.icon.image()));
    kept()
    // Not in the file of last time: the other process has it, unless it is new since this start.
    .or_else(|| {
        ready();
        kept()
    })
    .or_else(|| {
        let image = shows(path).then(|| seen(path)).flatten().or_else(read)?;
        let kept = Kept { stamp, icon: Packed::of(&image)? };
        if let Ok(mut all) = KEPT.lock() {
            let map = all.get_or_insert_default();
            if map.len() >= 512 && !map.contains_key(path) {
                map.clear();
            }
            map.insert(path.to_string(), kept);
        }
        Some(image)
    })
}

impl Packed {
    pub fn of(i: &Image) -> Option<Self> {
        let mut to = flate2::write::DeflateEncoder::new(Vec::new(), flate2::Compression::fast());
        to.write_all(&i.bgra).ok()?;
        let mut bytes = to.finish().ok()?;
        bytes.shrink_to_fit();
        Some(Self { width: i.width, height: i.height, bytes })
    }

    pub fn image(&self) -> Option<Image> {
        let size = self.width as usize * self.height as usize * 4;
        let mut bgra = Vec::with_capacity(size);
        flate2::read::DeflateDecoder::new(&self.bytes[..]).take(size as u64 + 1).read_to_end(&mut bgra).ok()?;
        (bgra.len() == size).then_some(Image { width: self.width, height: self.height, bgra })
    }
}

fn file() -> Option<std::path::PathBuf> {
    let set = std::env::var_os("MENISCUS_ICONS").map(Into::into);
    set.or_else(|| Some(crate::boot::home()?.join("icons.bin")))
}

/// Written beside and moved over, so that one reading it never gets half of it.
fn keep(told: &[u8]) {
    let Some(to) = file() else { return };
    let _ = crate::config::write_atomic(&to, told);
}

/// Reads what was told last time and has the other process start, while this one is busy with the
/// graphics driver.
pub fn ahead() {
    let Ok(mut slot) = AHEAD.lock() else { return };
    if slot.is_some() || KEPT.lock().is_ok_and(|k| k.is_some()) {
        return;
    }
    let last = file().and_then(|f| std::fs::read(f).ok()).and_then(|b| read(&b));
    if let (Some(last), Ok(mut kept)) = (last, KEPT.lock()) {
        *kept = Some(last);
    }
    *slot = std::thread::Builder::new()
        .name("icons".into())
        .spawn(|| {
            let Some(told) = art::apart("icons") else { return };
            if let (Some(all), Ok(mut kept)) = (read(&told), KEPT.lock()) {
                keep(&told);
                *kept = Some(all);
            }
        })
        .ok();
}

/// Waits for what [`ahead`] began.
fn ready() {
    if let Ok(mut slot) = AHEAD.lock()
        && let Some(t) = slot.take()
    {
        let _ = t.join();
    }
}

/// What the other process tells.
pub fn tell() -> Vec<u8> {
    KEPT.lock().ok().and_then(|k| k.as_ref().map(written)).unwrap_or_default()
}

fn written(all: &HashMap<String, Kept>) -> Vec<u8> {
    let mut out = Vec::new();
    for (path, k) in all {
        for n in [path.len() as u64, k.stamp.0, k.stamp.1, k.icon.width.into(), k.icon.height.into(), k.icon.bytes.len() as u64] {
            out.extend(n.to_le_bytes());
        }
        out.extend(path.as_bytes());
        out.extend(&k.icon.bytes);
    }
    out
}

/// None where it was cut short.
fn read(mut from: &[u8]) -> Option<HashMap<String, Kept>> {
    let mut all = HashMap::new();
    while !from.is_empty() {
        let mut head = [0u64; 6];
        for n in &mut head {
            let (first, rest) = from.split_first_chunk::<8>()?;
            (*n, from) = (u64::from_le_bytes(*first), rest);
        }
        let (path, rest) = from.split_at_checked(head[0] as usize)?;
        let (bytes, rest) = rest.split_at_checked(head[5] as usize)?;
        from = rest;
        all.insert(String::from_utf8(path.to_vec()).ok()?, Kept { stamp: (head[1], head[2]), icon: Packed { width: head[3] as u32, height: head[4] as u32, bytes: bytes.to_vec() } });
    }
    Some(all)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_keeps_its_shape_and_has_round_corners() {
        assert!(shows(r"C:\a\B.PNG") && !shows(r"C:\a\b.txt") && !shows(r"C:\png"));
        let one = framed(&Image { width: 128, height: 64, bgra: [1, 2, 3, 255].repeat(128 * 64) }).unwrap();
        let at = |x: usize, y: usize| one.bgra[(y * 128 + x) * 4 + 3];
        assert_eq!((one.width, one.height), (128, 128));
        assert_eq!((at(64, 31), at(0, 32), at(64, 32), at(0, 64), at(127, 95), at(64, 96)), (0, 0, 255, 255, 0, 0));
    }

    #[test]
    fn icons_survive_the_way_to_the_shell() {
        let bgra: Vec<u8> = (0..32 * 32 * 4).map(|i| (i / 7) as u8).collect();
        let kept = Kept { stamp: (5, 6), icon: Packed::of(&Image { width: 32, height: 32, bgra: bgra.clone() }).unwrap() };
        let told = written(&HashMap::from([("C:\\\u{e9}.lnk".to_string(), kept)]));
        let back = read(&told).unwrap();
        let one = &back["C:\\\u{e9}.lnk"];
        assert_eq!((one.stamp, one.icon.image().unwrap().bgra), ((5, 6), bgra));
        assert!(read(&told[..told.len() - 1]).is_none());
    }
}

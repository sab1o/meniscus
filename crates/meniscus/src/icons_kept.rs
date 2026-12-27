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
    (of(path), of(program))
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
        let image = read()?;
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

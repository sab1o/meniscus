//! What is on the clipboard and is no file yet becomes one: a picture, the files in a mail or in another
//! program, a table, code, a link, or plain text. Each gets the ending that belongs to it.

mod text;

use crate::fileops::{Clipboard, named};
use std::fs::File;
use std::io::{Error, Write};
use std::path::{Component, Path, PathBuf};
use windows::Win32::Foundation::HGLOBAL;
use windows::Win32::Graphics::Imaging::*;
use windows::Win32::System::Com::StructuredStorage::*;
use windows::Win32::System::Com::*;
use windows::Win32::System::DataExchange::*;
use windows::Win32::System::Memory::*;
use windows::Win32::System::Ole::*;
use windows::Win32::UI::Shell::*;
use windows_core::{HSTRING, Result};

const WORDS: u32 = 13;
const BITS: u32 = 8;
const VIRTUAL: &str = "FileGroupDescriptorW";
const ITEMS: &str = "Shell IDList Array";
/// Pictures as they are in files, best first.
const PICTURES: [(&str, &str); 7] = [("image/svg+xml", "svg"), ("GIF", "gif"), ("image/gif", "gif"), ("PNG", "png"), ("image/png", "png"), ("JFIF", "jpg"), ("image/jpeg", "jpg")];

fn there(format: u32) -> bool {
    // SAFETY: a plain query.
    unsafe { IsClipboardFormatAvailable(format) }.is_ok()
}

/// Whether there is anything a file can be made of.
pub fn ready() -> bool {
    [WORDS, BITS].into_iter().any(there) || [VIRTUAL, ITEMS].into_iter().chain(PICTURES.map(|p| p.0)).any(|n| there(named(n)))
}

/// Of the open clipboard.
fn block(format: u32) -> Option<Vec<u8>> {
    // SAFETY: the clipboard's own block, copied while it is open and held.
    unsafe {
        if !there(format) {
            return None;
        }
        copied(HGLOBAL(GetClipboardData(format).ok()?.0))
    }
}

unsafe fn copied(from: HGLOBAL) -> Option<Vec<u8>> {
    // SAFETY: a block that lives until the caller is done, read up to its size.
    unsafe {
        let at = GlobalLock(from).cast::<u8>();
        if at.is_null() {
            return None;
        }
        let out = std::slice::from_raw_parts(at, GlobalSize(from)).to_vec();
        let _ = GlobalUnlock(from);
        Some(out)
    }
}

/// What the clipboard holds, read at once: it is not kept from others while files are written.
enum Thing {
    Picture(Vec<u8>, &'static str, String),
    Bits(Vec<u8>, String),
    Words(String, Option<String>),
}

fn thing() -> Option<Thing> {
    let _open = Clipboard::open()?;
    let words = block(WORDS).map(|b| {
        let units: Vec<u16> = b.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).take_while(|c| *c != 0).collect();
        String::from_utf16_lossy(&units)
    });
    let words = words.filter(|w| !w.trim().is_empty());
    let picture = || {
        let name = block(named("HTML Format")).and_then(|h| text::pictured(&String::from_utf8_lossy(&h))).unwrap_or("Picture".into());
        let (png, ending) = PICTURES.iter().find_map(|(format, ending)| Some((block(named(format)).filter(|b| b.len() > 16)?, *ending))).unzip();
        match (png, ending) {
            (Some(all), Some(ending)) => Some(Thing::Picture(all, ending, name)),
            _ => Some(Thing::Bits(block(BITS)?, name)),
        }
    };
    match words {
        // A picture that was copied brings its address along, words bring how they look.
        Some(w) if text::link(&w).is_some() => picture().or(Some(Thing::Words(w, None))),
        Some(w) => {
            let editor = block(named("Chromium Web Custom MIME Data Format")).and_then(|b| text::told(&b));
            Some(Thing::Words(w, editor))
        }
        None => picture(),
    }
}

/// Makes files of it in `into`, and tells which.
pub fn bring(into: &Path) -> Result<Vec<String>> {
    if there(named(VIRTUAL)) || there(named(ITEMS)) {
        // SAFETY: OLE of this thread, let go once everything of it is dropped.
        unsafe {
            let ole = OleInitialize(None).is_ok();
            let done = OleGetClipboard().and_then(|data| if there(named(VIRTUAL)) { carried(&data, into) } else { items(&data, into).map(|()| Vec::new()) });
            if ole {
                OleUninitialize();
            }
            return done;
        }
    }
    let Some(thing) = thing() else { return Ok(Vec::new()) };
    let (name, ending, all) = match thing {
        Thing::Picture(all, ending, name) => (name, ending, if ending == "png" { ends(all) } else if ending == "svg" { trimmed(all) } else { all }),
        Thing::Bits(all, name) => (name, "png", drawn(&all)?),
        Thing::Words(words, editor) => {
            let f = text::file(&words, editor.as_deref());
            (f.name, f.ending, f.all)
        }
    };
    let (path, mut file) = fresh(into, &name, ending)?;
    file.write_all(&all)?;
    Ok(vec![path.to_string_lossy().into_owned()])
}

/// A new file of this name, or with a number behind it. One that is there is never written over.
fn fresh(into: &Path, name: &str, ending: &str) -> std::io::Result<(PathBuf, File)> {
    let dot = if ending.is_empty() { "" } else { "." };
    for n in 1..1000 {
        let path = into.join(if n == 1 { format!("{name}{dot}{ending}") } else { format!("{name} ({n}){dot}{ending}") });
        match File::create_new(&path) {
            Ok(f) => return Ok((path, f)),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(e),
        }
    }
    Err(Error::from(std::io::ErrorKind::AlreadyExists))
}

/// The clipboard's block is often larger than the picture in it.
fn ends(mut png: Vec<u8>) -> Vec<u8> {
    if let Some(at) = png.windows(8).rposition(|w| w == b"IEND\xae\x42\x60\x82") {
        png.truncate(at + 8);
    }
    png
}

fn trimmed(mut all: Vec<u8>) -> Vec<u8> {
    if all.get(1) == Some(&0) {
        let units: Vec<u16> = all.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
        all = String::from_utf16_lossy(&units).into_bytes();
    }
    while all.last() == Some(&0) {
        all.pop();
    }
    all
}

/// A bitmap as the clipboard has it, as a PNG.
fn drawn(dib: &[u8]) -> Result<Vec<u8>> {
    let bmp = bitmap(dib).ok_or_else(|| windows_core::Error::from(Error::from(std::io::ErrorKind::InvalidData)))?;
    // SAFETY: WIC calls on objects made here; the bytes outlive the stream that reads them.
    unsafe {
        let wic: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
        let from = wic.CreateStream()?;
        from.InitializeFromMemory(&bmp)?;
        let frame = wic.CreateDecoderFromStream(&from, std::ptr::null(), WICDecodeMetadataCacheOnDemand)?.GetFrame(0)?;
        let plain = WICConvertBitmapSource(&GUID_WICPixelFormat32bppBGRA, &frame)?;
        let (mut w, mut h) = (0, 0);
        plain.GetSize(&mut w, &mut h)?;
        let mut px = vec![0u8; w as usize * h as usize * 4];
        plain.CopyPixels(std::ptr::null(), w * 4, &mut px)?;
        // What a bitmap says about clearness is mostly nonsense.
        px.chunks_exact_mut(4).for_each(|p| p[3] = 255);
        crate::snip::picture::png(&px, w, h)
    }
}

/// With the head that a file has in front of it.
fn bitmap(dib: &[u8]) -> Option<Vec<u8>> {
    let long = |at: usize| Some(u32::from_le_bytes(dib.get(at..at + 4)?.try_into().ok()?));
    let (head, bits, kind, colors) = (long(0)?, long(12)? >> 16, long(16)?, long(32)?);
    let masks = if head == 40 { match kind { 3 => 12, 6 => 16, _ => 0 } } else { 0 };
    let table = if colors > 0 { colors.min(256) } else if bits <= 8 { 1 << bits } else { 0 };
    let mut out = b"BM".to_vec();
    out.extend((dib.len() as u32 + 14).to_le_bytes());
    out.extend([0; 4]);
    out.extend((14 + head + masks + table * 4).to_le_bytes());
    out.extend(dib);
    Some(out)
}

/// Things of the shell that are no files on a drive, as those on a phone.
unsafe fn items(data: &IDataObject, into: &Path) -> Result<()> {
    // SAFETY: shell calls of this thread's apartment.
    unsafe {
        let op = crate::fileops::Operation::new(FOF_RENAMEONCOLLISION)?;
        let to: IShellItem = SHCreateItemFromParsingName(&HSTRING::from(into), None)?;
        op.op.CopyItems(data, &to)?;
        op.perform().1
    }
}

/// Where a file that another program names may lie below a folder: never outside of it.
fn inner(name: &str) -> Option<PathBuf> {
    let mut out = PathBuf::new();
    for part in name.split(['\\', '/']).filter(|p| !p.is_empty()) {
        let clean: String = part.chars().map(|c| if c < ' ' || "<>:\"|?*".contains(c) { '_' } else { c }).collect();
        let clean = clean.trim_end_matches(['.', ' ']);
        if clean.is_empty() || !matches!(Path::new(clean).components().next(), Some(Component::Normal(_))) {
            return None;
        }
        out.push(clean);
    }
    (!out.as_os_str().is_empty()).then_some(out)
}

/// Files that are not on any drive yet: of a mail, an archive, another computer.
unsafe fn carried(data: &IDataObject, into: &Path) -> Result<Vec<String>> {
    // SAFETY: the format's own structures, read within the block's size; every medium is released.
    unsafe {
        let ask = |format: u32, at: i32, how: TYMED| FORMATETC { cfFormat: format as u16, ptd: std::ptr::null_mut(), dwAspect: DVASPECT_CONTENT.0, lindex: at, tymed: how.0 as u32 };
        let mut list = data.GetData(&ask(named(VIRTUAL), -1, TYMED_HGLOBAL))?;
        let all = copied(list.u.hGlobal);
        ReleaseStgMedium(&mut list);
        let all = all.unwrap_or_default();
        const ONE: usize = size_of::<FILEDESCRIPTORW>();
        let n = all.get(..4).map_or(0, |b| u32::from_le_bytes([b[0], b[1], b[2], b[3]])) as usize;
        // Where they come from, as Windows marks what was downloaded.
        let zone = data.GetData(&ask(named("ZoneIdentifier"), -1, TYMED_HGLOBAL)).ok().and_then(|mut m| {
            let b = copied(m.u.hGlobal);
            ReleaseStgMedium(&mut m);
            b?.first().copied().filter(|z| (3..5).contains(z))
        });
        // The first part of each name, as it is called here.
        let mut tops: Vec<(PathBuf, PathBuf)> = Vec::new();
        let mut made = Vec::new();
        for (i, one) in all.get(4..).unwrap_or_default().chunks_exact(ONE).take(n).enumerate() {
            let one: FILEDESCRIPTORW = std::ptr::read_unaligned(one.as_ptr().cast());
            let (letters, flags, about, high, low) = (one.cFileName, one.dwFlags, one.dwFileAttributes, one.nFileSizeHigh, one.nFileSizeLow);
            let name = String::from_utf16_lossy(&letters[..letters.iter().position(|c| *c == 0).unwrap_or(letters.len())]);
            let Some(name) = inner(&name) else { continue };
            let folder = flags & FD_ATTRIBUTES.0 as u32 != 0 && about & 0x10 != 0;
            let mut parts = name.components();
            let top = PathBuf::from(parts.next().map(|p| p.as_os_str().to_owned()).unwrap_or_default());
            let rest = parts.as_path().to_path_buf();
            let alone = rest.as_os_str().is_empty() && !folder;
            let mut file = None;
            let path = if alone {
                let (stem, ending) = (top.file_stem().unwrap_or_default().to_string_lossy(), top.extension().unwrap_or_default().to_string_lossy());
                let (path, f) = fresh(into, &stem, &ending)?;
                file = Some(f);
                made.push(path.clone());
                path
            } else {
                let here = match tops.iter().find(|t| t.0 == top) {
                    Some(t) => t.1.clone(),
                    None => {
                        let name = top.to_string_lossy();
                        let free = (1..1000).map(|n| into.join(if n == 1 { name.to_string() } else { format!("{name} ({n})") })).find(|p| std::fs::create_dir(p).is_ok());
                        let Some(free) = free else { return Err(Error::from(std::io::ErrorKind::PermissionDenied).into()) };
                        tops.push((top, free.clone()));
                        made.push(free.clone());
                        free
                    }
                };
                if rest.as_os_str().is_empty() { here } else { here.join(rest) }
            };
            if folder {
                std::fs::create_dir_all(&path)?;
                continue;
            }
            if let Some(dir) = path.parent() {
                std::fs::create_dir_all(dir)?;
            }
            let how = TYMED(TYMED_ISTREAM.0 | TYMED_HGLOBAL.0 | TYMED_ISTORAGE.0);
            let mut got = data.GetData(&ask(named("FileContents"), i as i32, how))?;
            let size = (flags & FD_FILESIZE.0 as u32 != 0).then_some((high as u64) << 32 | low as u64);
            let done = (|| -> Result<()> {
                if got.tymed == TYMED_ISTORAGE.0 as u32 {
                    drop(file.take());
                    let Some(from) = &*got.u.pstg else { return Ok(()) };
                    let to = StgCreateDocfile(&HSTRING::from(path.as_path()), STGM_CREATE | STGM_READWRITE | STGM_SHARE_EXCLUSIVE, None)?;
                    from.CopyTo(None, None, &to)?;
                    return to.Commit(STGC_DEFAULT.0 as u32);
                }
                let mut file = match file.take() {
                    Some(f) => f,
                    None => File::create(&path)?,
                };
                if got.tymed == TYMED_HGLOBAL.0 as u32 {
                    let mut all = copied(got.u.hGlobal).unwrap_or_default();
                    all.truncate(size.map_or(usize::MAX, |s| s as usize));
                    file.write_all(&all)?;
                } else if let Some(from) = &*got.u.pstm {
                    let mut part = vec![0u8; 256 << 10];
                    loop {
                        let mut n = 0;
                        from.Read(part.as_mut_ptr().cast(), part.len() as u32, Some(&mut n)).ok()?;
                        if n == 0 {
                            break;
                        }
                        file.write_all(&part[..n as usize])?;
                        crate::job::did(u64::from(n))?;
                    }
                }
                Ok(())
            })();
            ReleaseStgMedium(&mut got);
            done?;
            if let Some(zone) = zone {
                let mut mark = path.into_os_string();
                mark.push(":Zone.Identifier");
                let _ = std::fs::write(mark, format!("[ZoneTransfer]\r\nZoneId={zone}\r\n"));
            }
        }
        Ok(made.iter().map(|p| p.to_string_lossy().into_owned()).collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_stay_inside() {
        for bad in ["..\\up.txt", "a\\..\\..\\b", "...", ""] {
            assert_eq!(inner(bad), None, "{bad}");
        }
        assert_eq!(inner("C:\\Windows\\x.dll"), Some(PathBuf::from("C_\\Windows\\x.dll")));
        assert_eq!(inner("\\\\pc\\x: y?.txt"), Some(PathBuf::from("pc\\x_ y_.txt")));
    }

    #[test]
    fn nothing_is_written_over() {
        let dir = std::env::temp_dir().join(format!("meniscus-brought-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let names: Vec<_> = (0..3).map(|_| fresh(&dir, "Text", "txt").unwrap().0.file_name().unwrap().to_string_lossy().into_owned()).collect();
        assert_eq!(names, ["Text.txt", "Text (2).txt", "Text (3).txt"]);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_bitmap_becomes_a_png() {
        // SAFETY: COM of this thread.
        unsafe { CoInitializeEx(None, COINIT_MULTITHREADED).ok().unwrap() };
        // Two by one, 24 bits, blue and red, each row filled up to four bytes; then 32 bits with masks.
        let mut dib: Vec<u8> = [40u32, 2, 1, 1 | 24 << 16, 0, 0, 0, 0, 0, 0].iter().flat_map(|n| n.to_le_bytes()).collect();
        dib.extend([255, 0, 0, 0, 0, 255, 0, 0]);
        let png = drawn(&dib).unwrap();
        assert_eq!((&png[1..4], &png[16..24]), (&b"PNG"[..], &[0, 0, 0, 2, 0, 0, 0, 1][..]));
        let mut dib: Vec<u8> = [40u32, 1, 1, 1 | 32 << 16, 3, 0, 0, 0, 0, 0, 0xff0000, 0xff00, 0xff].iter().flat_map(|n| n.to_le_bytes()).collect();
        dib.extend([9, 8, 7, 0]);
        assert_eq!(&drawn(&dib).unwrap()[16..24], &[0, 0, 0, 1, 0, 0, 0, 1]);
        assert!(drawn(&[1, 2, 3]).is_err());
    }
}

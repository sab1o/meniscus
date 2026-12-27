//! Windows keeps a tray icon only as a small snapshot. The same picture is looked for in large among
//! the icons of the program's files, which are read as data and never run.

use shelldata::Image;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use windows::Win32::Foundation::{FreeLibrary, HMODULE};
use windows::Win32::Graphics::Gdi::{BITMAP, DeleteObject, GetObjectW};
use windows::Win32::System::LibraryLoader::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows_core::{BOOL, HSTRING, PCWSTR};

/// The largest mean difference per channel (of 255) and the largest share of strongly differing
/// places for the same picture. Measured on 51 tray icons of a real PC: the right group came to
/// 0.0 to 3.1 (share 0.00); another state or variant of the same program's icon to 3.2 to 6 with a
/// share of 0.04 and more; unrelated pictures to 16 and more.
const STRICT: (f32, f32) = (4.0, 0.02);
/// The program's main icon drawn by another hand may differ more in the mean, but not in places,
/// which is where a badge shows.
const LOOSE: (f32, f32) = (12.0, 0.02);
/// Around a mark, the picture may be of another hand, but no more than so.
const MARKED: f32 = 8.0;
/// A snapshot from this size on is sharp enough.
pub const ENOUGH: u32 = 48;
const FILES: usize = 40;
const BYTES: u64 = 64 << 20;

/// The program's own main icon from its PE resources (never Windows' generic placeholder), drawn
/// sharp from a larger frame and reduced to `target` pixels when possible.
pub fn of_exe(path: &Path, target: u32) -> Option<Image> {
    // SAFETY: loaded as data only, so nothing of it runs; let go at the end.
    unsafe {
        let module = LoadLibraryExW(&HSTRING::from(path.as_os_str()), None, LOAD_LIBRARY_AS_DATAFILE | LOAD_LIBRARY_AS_IMAGE_RESOURCE).ok()?;
        let icon = first_icon(module, target);
        let _ = FreeLibrary(module);
        icon
    }
}

/// Reads `FileDescription` from `RT_VERSION` and the main icon from the first `RT_GROUP_ICON` in a
/// single `LoadLibraryExW` mapping, avoiding redundant PE opens and full resource enumeration.
pub fn exe_face(path: &Path, target: u32) -> (Option<String>, Option<Image>) {
    // SAFETY: loaded as data only, so nothing of it runs; let go at the end.
    unsafe {
        let Ok(module) = LoadLibraryExW(&HSTRING::from(path.as_os_str()), None, LOAD_LIBRARY_AS_DATAFILE | LOAD_LIBRARY_AS_IMAGE_RESOURCE) else {
            return (None, None);
        };
        let desc = resource(module, PCWSTR(1 as _), PCWSTR(16 as _)).and_then(|v| version_string(&v, "FileDescription"));
        let icon = first_icon(module, target);
        let _ = FreeLibrary(module);
        (desc, icon)
    }
}

/// Reads one string (e.g. `FileDescription`) out of a raw `VS_VERSIONINFO` (`RT_VERSION`) resource.
fn version_string(block: &[u8], want: &str) -> Option<String> {
    fn node(buf: &[u8], at: usize) -> Option<(usize, u16, u16, String, usize)> {
        let len = usize::from(u16_at(buf, at)?);
        let val_len = u16_at(buf, at + 2)?;
        let kind = u16_at(buf, at + 4)?;
        if len < 6 || at + len > buf.len() {
            return None;
        }
        let mut p = at + 6;
        let mut units = Vec::new();
        while p + 2 <= at + len {
            let u = u16_at(buf, p)?;
            p += 2;
            if u == 0 {
                break;
            }
            units.push(u);
        }
        let val = (p + 3) & !3;
        Some((at + len, val_len, kind, String::from_utf16_lossy(&units), val))
    }
    let (root_end, root_vlen, _, root_key, root_val) = node(block, 0)?;
    if root_key != "VS_VERSION_INFO" {
        return None;
    }
    let mut at = (root_val + usize::from(root_vlen) + 3) & !3;
    while at + 6 <= root_end {
        let (end, _, _, key, val) = node(block, at)?;
        if key == "StringFileInfo" {
            let mut tbl = val;
            while tbl + 6 <= end {
                let (tbl_end, _, _, _, tbl_val) = node(block, tbl)?;
                let mut cur = tbl_val;
                while cur + 6 <= tbl_end {
                    let (s_end, s_vlen, s_kind, s_key, s_val) = node(block, cur)?;
                    if s_key.eq_ignore_ascii_case(want) && s_kind == 1 && s_vlen > 0 {
                        let bytes = usize::from(s_vlen).saturating_mul(2).min(s_end.saturating_sub(s_val));
                        let words: Vec<u16> = block[s_val..s_val + bytes].chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).take_while(|&c| c != 0).collect();
                        let text = String::from_utf16_lossy(&words).trim().to_string();
                        if !text.is_empty() {
                            return Some(text);
                        }
                    }
                    cur = (s_end + 3) & !3;
                }
                tbl = (tbl_end + 3) & !3;
            }
        }
        at = (end + 3) & !3;
    }
    None
}

unsafe extern "system" fn first_group(module: HMODULE, _: PCWSTR, name: PCWSTR, to: isize) -> BOOL {
    let (group, icon) = (PCWSTR(14 as _), PCWSTR(3 as _));
    // SAFETY: `to` points to `(target, Option<Frame>)` on the caller's stack.
    let state = unsafe { &mut *(to as *mut (u32, Option<Frame>)) };
    let Some(dir) = (unsafe { resource(module, name, group) }) else {
        return BOOL(1);
    };
    let target = state.0;
    let picked = entries(&dir, 14)
        .filter_map(|(width, bits, e)| Some((width, bits, u16_at(e, 12)?)))
        .fold(None, |best: Option<(u32, u16, u16)>, cur| match best {
            None => Some(cur),
            Some(b) => {
                let better = match (cur.0 >= target, b.0 >= target) {
                    (true, false) => true,
                    (false, true) => false,
                    (true, true) => (cur.0, std::cmp::Reverse(cur.1)) < (b.0, std::cmp::Reverse(b.1)),
                    (false, false) => cur.0 <= 256 && (b.0 > 256 || (cur.0, cur.1) > (b.0, b.1)),
                };
                Some(if better { cur } else { b })
            }
        });
    if let Some((width, bits, id)) = picked
        && let Some(data) = (unsafe { resource(module, PCWSTR(usize::from(id) as _), icon) })
    {
        state.1 = Some(Frame { width, bits, data });
        return BOOL(0);
    }
    BOOL(1)
}

unsafe fn first_icon(module: HMODULE, target: u32) -> Option<Image> {
    let mut state: (u32, Option<Frame>) = (target, None);
    // SAFETY: callback reads from `module` and stops on the first non-empty icon group.
    let _ = unsafe { EnumResourceNamesW(Some(module), PCWSTR(14 as _), Some(first_group), (&raw mut state) as isize) };
    let best = state.1?;
    let image = draw(&best)?;
    if !image.bgra.chunks_exact(4).any(|p| p[3] > 8) {
        return None;
    }
    Some(if best.width == target { image } else { fit(&image, target) })
}

/// What was found for a snapshot.
#[allow(dead_code)]
#[derive(Clone)]
pub struct Found {
    pub image: Image,
    /// The file, and which icon of it.
    pub from: String,
    pub differs: f32,
}

/// One size of an icon, as it lies in its file.
struct Frame {
    width: u32,
    bits: u16,
    data: Vec<u8>,
}

/// An icon with all its sizes.
struct Group {
    from: String,
    frames: Vec<Frame>,
}

fn premultiplied(p: &[u8]) -> [f32; 4] {
    let a = f32::from(p[3]);
    [f32::from(p[0]) * a / 255.0, f32::from(p[1]) * a / 255.0, f32::from(p[2]) * a / 255.0, a]
}

/// The mean difference of two pictures of one size where either shows something, and the share of
/// those places that differ strongly.
fn difference(a: &Image, b: &Image) -> (f32, f32) {
    let (mut sum, mut far, mut n) = (0.0, 0, 0);
    for (x, y) in a.bgra.chunks_exact(4).zip(b.bgra.chunks_exact(4)) {
        if x[3] <= 8 && y[3] <= 8 {
            continue;
        }
        let d = premultiplied(x).iter().zip(premultiplied(y)).map(|(x, y)| (x - y).abs()).sum::<f32>() / 4.0;
        sum += d;
        far += u32::from(d > 48.0);
        n += 1;
    }
    if n == 0 { (255.0, 1.0) } else { (sum / n as f32, far as f32 / n as f32) }
}

fn within(d: (f32, f32), limit: (f32, f32)) -> bool {
    d.0 <= limit.0 && d.1 <= limit.1
}

/// Made smaller: each new pixel is the mean of the area it covers.
pub fn smaller(i: &Image, width: u32) -> Image {
    let height = width;
    let (sx, sy) = (i.width as f32 / width as f32, i.height as f32 / height as f32);
    let mut bgra = Vec::with_capacity((width * height * 4) as usize);
    for y in 0..height {
        for x in 0..width {
            let (l, r, t, b) = (x as f32 * sx, (x + 1) as f32 * sx, y as f32 * sy, (y + 1) as f32 * sy);
            let (mut sum, mut area) = ([0.0f32; 4], 0.0);
            for v in t as u32..(b.ceil() as u32).min(i.height) {
                for u in l as u32..(r.ceil() as u32).min(i.width) {
                    let part = (r.min(u as f32 + 1.0) - l.max(u as f32)) * (b.min(v as f32 + 1.0) - t.max(v as f32));
                    let at = ((v * i.width + u) * 4) as usize;
                    for (s, c) in sum.iter_mut().zip(premultiplied(&i.bgra[at..at + 4])) {
                        *s += c * part;
                    }
                    area += part;
                }
            }
            let a = sum[3] / area;
            let back = |c: f32| if a > 0.0 { (c / area * 255.0 / a).round().min(255.0) as u8 } else { 0 };
            bgra.extend([back(sum[0]), back(sum[1]), back(sum[2]), a.round() as u8]);
        }
    }
    Image { width, height, bgra }
}

/// How much each of the four pixels around a place counts, `t` of the way from the second to the third.
fn weights(t: f32) -> [f32; 4] {
    let (t2, t3) = (t * t, t * t * t);
    [-0.5 * t + t2 - 0.5 * t3, 1.0 - 2.5 * t2 + 1.5 * t3, 0.5 * t + 2.0 * t2 - 1.5 * t3, -0.5 * t2 + 0.5 * t3]
}

/// Made larger along smooth curves through the pixels: no steps, and less soft than straight lines.
fn larger(i: &Image, width: u32) -> Image {
    let step = i.width as f32 / width as f32;
    let at = |x: i32, y: i32| {
        let p = ((y.clamp(0, i.height as i32 - 1) as u32 * i.width + x.clamp(0, i.width as i32 - 1) as u32) * 4) as usize;
        premultiplied(&i.bgra[p..p + 4])
    };
    let along: Vec<(i32, [f32; 4])> = (0..width)
        .map(|n| {
            let p = (n as f32 + 0.5) * step - 0.5;
            (p.floor() as i32, weights(p - p.floor()))
        })
        .collect();
    let mut bgra = Vec::with_capacity((width * width * 4) as usize);
    for (y, down) in &along {
        for (x, across) in &along {
            let mut c = [0.0f32; 4];
            for (v, d) in down.iter().enumerate() {
                for (u, a) in across.iter().enumerate() {
                    c.iter_mut().zip(at(x + u as i32 - 1, y + v as i32 - 1)).for_each(|(c, p)| *c += p * a * d);
                }
            }
            let a = c[3].clamp(0.0, 255.0);
            let back = |c: f32| if a > 0.5 { (c.clamp(0.0, a) * 255.0 / a).round() as u8 } else { 0 };
            bgra.extend([back(c[0]), back(c[1]), back(c[2]), a.round() as u8]);
        }
    }
    Image { width, height: width, bgra }
}

/// For a place `target` pixels wide: reduced to it, or made larger without steps.
pub fn fit(i: &Image, target: u32) -> Image {
    match i.width.cmp(&target) {
        std::cmp::Ordering::Equal => i.clone(),
        std::cmp::Ordering::Greater => smaller(i, target),
        std::cmp::Ordering::Less => larger(i, target),
    }
}

/// Where a program drew a mark (a count, a red dot) over a picture of its own: the snapshot is that picture
/// except in one part at a side of it. That part is told as the pixels that belong to the mark.
fn marked(snapshot: &Image, own: &Image) -> Option<Vec<bool>> {
    let w = snapshot.width as usize;
    let apart: Vec<f32> = snapshot.bgra.chunks_exact(4).zip(own.bgra.chunks_exact(4)).map(|(x, y)| premultiplied(x).iter().zip(premultiplied(y)).map(|(x, y)| (x - y).abs()).sum::<f32>() / 4.0).collect();
    let far = |i: usize| apart[i] > 24.0;
    let all: Vec<(usize, usize)> = (0..w * w).filter(|i| far(*i)).map(|i| (i % w, i / w)).collect();
    let (l, r) = (all.iter().map(|p| p.0).min()?, all.iter().map(|p| p.0).max()?);
    let (t, b) = (all.iter().map(|p| p.1).min()?, all.iter().map(|p| p.1).max()?);
    // It is no more than two thirds wide and high, at an edge, and filled rather than strewn about.
    let (wide, high) = (r - l + 1, b - t + 1);
    let edge = l <= 1 || t <= 1 || r + 2 >= w || b + 2 >= w;
    if wide * 3 > w * 2 || high * 3 > w * 2 || !edge || all.len() * 5 < wide * high * 2 {
        return None;
    }
    let near = |i: usize| {
        let (x, y) = (i % w, i / w);
        x + 1 >= l && x <= r + 1 && y + 1 >= t && y <= b + 1
    };
    // All that is not the mark is the picture itself.
    let rest = || (0..w * w).filter(|i| !near(*i) && (snapshot.bgra[i * 4 + 3] > 8 || own.bgra[i * 4 + 3] > 8));
    let n = rest().count();
    if n * 4 < w * w || rest().map(|i| apart[i]).sum::<f32>() / n as f32 > MARKED {
        return None;
    }
    // The mark with its soft edge.
    Some((0..w * w).map(|i| near(i) && apart[i] > 6.0).collect())
}

/// The large picture with the mark of the snapshot over it.
fn with_mark(large: &Image, snapshot: &Image, mark: &[bool]) -> Image {
    let cover = Image { bgra: mark.iter().flat_map(|m| [255, 255, 255, if *m { 255 } else { 0 }]).collect(), ..*snapshot };
    let (cover, over) = (larger(&cover, large.width), larger(snapshot, large.width));
    let mut out = large.clone();
    for ((o, c), m) in out.bgra.chunks_exact_mut(4).zip(over.bgra.chunks_exact(4)).zip(cover.bgra.chunks_exact(4)) {
        let k = f32::from(m[3]) / 255.0;
        let (below, above) = (premultiplied(o), premultiplied(c));
        let p: Vec<f32> = below.iter().zip(above).map(|(b, a)| b * (1.0 - k) + a * k).collect();
        for n in 0..3 {
            o[n] = if p[3] > 0.0 { (p[n] * 255.0 / p[3]).round().min(255.0) as u8 } else { 0 };
        }
        o[3] = p[3].round() as u8;
    }
    out
}

fn draw(f: &Frame) -> Option<Image> {
    // SAFETY: the bytes of one icon image as they lie in a resource; the icon is destroyed here.
    unsafe {
        let icon = CreateIconFromResourceEx(&f.data, true, 0x30000, f.width as i32, f.width as i32, LR_DEFAULTCOLOR).ok()?;
        let image = taskbar::icon_image(icon.0 as isize, f.width as i32);
        let _ = DestroyIcon(icon);
        image
    }
}

/// The group as large as the snapshot: its own frame of that size, else a larger one reduced.
fn sized(g: &Group, width: u32) -> Option<Image> {
    let best = g.frames.iter().filter(|f| f.width >= width).min_by_key(|f| (f.width, std::cmp::Reverse(f.bits)))?;
    let image = draw(best)?;
    Some(if best.width == width { image } else { smaller(&image, width) })
}

fn largest(g: &Group) -> Option<Image> {
    draw(g.frames.iter().filter(|f| f.width <= 256).max_by_key(|f| (f.width, f.bits))?)
}

fn u16_at(b: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(b.get(at..at + 2)?.try_into().ok()?))
}

fn u32_at(b: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(b.get(at..at + 4)?.try_into().ok()?))
}

/// The head that icon files and icon groups share: entries of `size` bytes, each with its width and
/// its colour depth.
fn entries(dir: &[u8], size: usize) -> impl Iterator<Item = (u32, u16, &[u8])> {
    let n = u16_at(dir, 4).unwrap_or(0).min(64) as usize;
    (0..n).filter_map(move |i| {
        let e = dir.get(6 + i * size..6 + (i + 1) * size)?;
        Some((if e[0] == 0 { 256 } else { u32::from(e[0]) }, u16_at(e, 6)?, e))
    })
}

fn from_ico(path: &Path) -> Vec<Group> {
    let Ok(all) = std::fs::read(path) else { return Vec::new() };
    let frames = entries(&all, 16).filter_map(|(width, bits, e)| {
        let (len, at) = (u32_at(e, 8)? as usize, u32_at(e, 12)? as usize);
        Some(Frame { width, bits, data: all.get(at..at.checked_add(len)?)?.to_vec() })
    });
    let from = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
    vec![Group { from, frames: frames.collect() }]
}

/// A resource of a file loaded as data, copied out.
unsafe fn resource(module: HMODULE, name: PCWSTR, kind: PCWSTR) -> Option<Vec<u8>> {
    // SAFETY: the bytes are those of the loaded file and copied before it is let go.
    unsafe {
        let found = FindResourceW(Some(module), name, kind);
        if found.0.is_null() {
            return None;
        }
        let size = SizeofResource(Some(module), found) as usize;
        let data = LockResource(LoadResource(Some(module), found).ok()?) as *const u8;
        (!data.is_null() && size > 0).then(|| std::slice::from_raw_parts(data, size).to_vec())
    }
}

unsafe extern "system" fn name_of(_: HMODULE, _: PCWSTR, name: PCWSTR, to: isize) -> BOOL {
    // SAFETY: `to` is the list of the caller, which waits for this.
    let all = unsafe { &mut *(to as *mut Vec<(usize, Vec<u16>)>) };
    // A number stands for itself; a word lasts only as long as this call.
    all.push(if (name.0 as usize) >> 16 == 0 { (name.0 as usize, Vec::new()) } else { (0, unsafe { name.as_wide() }.iter().copied().chain([0]).collect()) });
    BOOL::from(all.len() < 2000)
}

fn from_program(path: &Path) -> Vec<Group> {
    let (group, icon) = (PCWSTR(14 as _), PCWSTR(3 as _));
    let file = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
    let mut out = Vec::new();
    // SAFETY: loaded as data only, so nothing of it runs; let go at the end.
    unsafe {
        let Ok(module) = LoadLibraryExW(&HSTRING::from(path.as_os_str()), None, LOAD_LIBRARY_AS_DATAFILE | LOAD_LIBRARY_AS_IMAGE_RESOURCE) else { return out };
        let mut names: Vec<(usize, Vec<u16>)> = Vec::new();
        let _ = EnumResourceNamesW(Some(module), group, Some(name_of), (&raw mut names) as isize);
        for (i, (number, word)) in names.iter().enumerate() {
            let name = if word.is_empty() { PCWSTR(*number as _) } else { PCWSTR(word.as_ptr()) };
            let Some(dir) = resource(module, name, group) else { continue };
            let frames = entries(&dir, 14).filter_map(|(width, bits, e)| Some(Frame { width, bits, data: resource(module, PCWSTR(usize::from(u16_at(e, 12)?) as _), icon)? }));
            out.push(Group { from: format!("{file} #{i}"), frames: frames.collect() });
        }
        let _ = FreeLibrary(module);
    }
    out
}

fn groups(path: &Path) -> Vec<Group> {
    if path.extension().is_some_and(|e| e.eq_ignore_ascii_case("ico")) { from_ico(path) } else { from_program(path) }
}

/// Windows' files that draw tray icons.
fn windows_files() -> Vec<PathBuf> {
    let system = PathBuf::from(std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into())).join("System32");
    ["SecurityHealthSystray.exe", "SecurityHealthSSO.dll", "bthprops.cpl", "fsquirt.exe", "hotplug.dll", "stobject.dll", "SndVolSSO.dll", "pnidui.dll", "netshell.dll", "shell32.dll", "imageres.dll"].iter().map(|f| system.join(f)).collect()
}

/// The program's file first, then icons and libraries of its folder, within bounds. For what is part of
/// Windows, its own few files.
fn files(program: Option<&Path>) -> Vec<PathBuf> {
    let windows = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into()).to_lowercase();
    let Some(program) = program else { return windows_files() };
    let name = program.file_stem().unwrap_or_default().to_string_lossy().to_lowercase();
    if ["explorer", "sihost", "rundll32", "dllhost"].contains(&name.as_str()) || program.to_string_lossy().to_lowercase().starts_with(&windows) {
        return [program.to_path_buf()].into_iter().chain(windows_files()).collect();
    }
    let Some(folder) = program.parent() else { return vec![program.to_path_buf()] };
    // Its own folder, and where programs built like web pages keep their tray icons.
    let mut beside: Vec<(PathBuf, u64)> = ["", "resources", "assets", "resources/assets"]
        .iter()
        .filter_map(|d| std::fs::read_dir(folder.join(d)).ok())
        .flat_map(|d| d.flatten())
        .filter(|e| e.path().extension().is_some_and(|x| x.eq_ignore_ascii_case("ico") || x.eq_ignore_ascii_case("dll")))
        .filter_map(|e| Some((e.path(), e.metadata().ok().filter(|m| m.is_file())?.len())))
        .collect();
    // Icons first, then the small libraries.
    beside.sort_by_key(|f| (!f.0.extension().is_some_and(|x| x.eq_ignore_ascii_case("ico")), f.1));
    let mut read = 0;
    let beside = beside.into_iter().take(FILES).take_while(|f| {
        read += f.1;
        read <= BYTES
    });
    [program.to_path_buf()].into_iter().chain(beside.map(|f| f.0)).collect()
}

/// The group that draws the snapshot, if one does: the closest within the strict limit, else the
/// program's main icon (the first of its own file) within the loose one.
fn matching(snapshot: &Image, all: impl Iterator<Item = Vec<Group>>) -> Option<Found> {
    let (mut best, mut main): (Option<(f32, Group)>, Option<(f32, Group)>) = (None, None);
    let mut under: Option<(usize, f32, Group, Vec<bool>)> = None;
    for (n, groups) in all.enumerate() {
        for (i, g) in groups.into_iter().enumerate() {
            let Some(own) = sized(&g, snapshot.width) else { continue };
            let d = difference(snapshot, &own);
            if within(d, STRICT) && best.as_ref().is_none_or(|b| d.0 < b.0) {
                best = Some((d.0, g));
            } else if n == 0 && i == 0 && within(d, LOOSE) {
                main = Some((d.0, g));
            } else if let Some(mark) = marked(snapshot, &own) {
                // The one with the smallest mark is the nearest.
                let size = mark.iter().filter(|m| **m).count();
                if under.as_ref().is_none_or(|u| (size, d.0) < (u.0, u.1)) {
                    under = Some((size, d.0, g, mark));
                }
            }
        }
        // Nothing comes closer than the very picture.
        if best.as_ref().is_some_and(|b| b.0 < 0.5) {
            break;
        }
    }
    let Some((differs, g)) = best.or(main) else {
        let (_, differs, g, mark) = under?;
        let large = largest(&g).filter(|i| i.width > snapshot.width)?;
        return Some(Found { image: with_mark(&large, snapshot, &mark), from: g.from, differs });
    };
    Some(Found { image: largest(&g).filter(|i| i.width > snapshot.width)?, from: g.from, differs })
}

fn search(snapshot: &Image, program: Option<&Path>) -> Option<Found> {
    if snapshot.width != snapshot.height {
        return None;
    }
    matching(snapshot, files(program).iter().map(|f| groups(f)))
}

type Key = (u64, u64);
static KNOWN: Mutex<Option<HashMap<Key, Option<Found>>>> = Mutex::new(None);

/// One snapshot of one program, as that program's file is now.
fn key(snapshot: &Image, program: Option<&Path>) -> Key {
    use std::hash::{Hash, Hasher};
    let mut h = std::hash::DefaultHasher::new();
    (&snapshot.bgra, program).hash(&mut h);
    let time = program.and_then(|p| p.metadata().ok()?.modified().ok()?.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |t| t.as_secs());
    (h.finish(), time)
}

/// What an earlier search said: the outer none where there was no search yet.
pub fn known(snapshot: &Image, program: Option<&Path>) -> Option<Option<Found>> {
    KNOWN.lock().ok()?.as_ref()?.get(&key(snapshot, program)).cloned()
}

/// Searches, unless that was done, and remembers. Takes time: not for the drawing thread.
pub fn find(snapshot: &Image, program: Option<&Path>) -> Option<Found> {
    if let Some(found) = known(snapshot, program) {
        return found;
    }
    let found = search(snapshot, program);
    if let Ok(mut known) = KNOWN.lock() {
        let k = key(snapshot, program);
        let map = known.get_or_insert_default();
        if map.len() >= 256 && !map.contains_key(&k) {
            map.clear();
        }
        map.insert(k, found.clone());
    }
    found
}

/// The width an icon handle was made with.
fn width_of(icon: isize) -> Option<u32> {
    let mut info = ICONINFO::default();
    // SAFETY: a query; the two bitmaps it makes are deleted here.
    unsafe {
        GetIconInfo(HICON(icon as _), &mut info).ok()?;
        let of = if info.hbmColor.is_invalid() { info.hbmMask } else { info.hbmColor };
        let mut bitmap = BITMAP::default();
        let read = GetObjectW(of.into(), size_of::<BITMAP>() as i32, Some((&raw mut bitmap).cast()));
        let _ = (DeleteObject(info.hbmColor.into()), DeleteObject(info.hbmMask.into()));
        (read > 0).then_some(bitmap.bmWidth as u32)
    }
}

/// Small icons of the shell we host that wait for a search.
static WAITING: Mutex<Vec<(Image, Option<PathBuf>)>> = Mutex::new(Vec::new());

/// The picture of an icon a program handed to us, sharp if that is known by now.
pub fn hosted(icon: isize, window: isize) -> Option<Image> {
    let width = width_of(icon)?;
    let own = taskbar::icon_image(icon, width as i32)?;
    if width >= ENOUGH {
        return Some(own);
    }
    let mut pid = 0;
    // SAFETY: reads the owner of a window that may be gone.
    unsafe { GetWindowThreadProcessId(windows::Win32::Foundation::HWND(window as _), Some(&mut pid)) };
    let program = (pid != 0).then(|| shelldata::items::process_path(pid)).flatten().map(PathBuf::from);
    match known(&own, program.as_deref()) {
        Some(found) => Some(found.map_or(own, |f| f.image)),
        None => {
            if let Ok(mut w) = WAITING.lock()
                && w.len() < 64
            {
                w.push((own.clone(), program));
            }
            Some(own)
        }
    }
}

/// Searches for what waits, and then tells the window to read its icons again.
pub fn work(window: isize, again: u32) {
    let jobs = WAITING.lock().map(|mut w| std::mem::take(&mut *w)).unwrap_or_default();
    if jobs.is_empty() {
        return;
    }
    std::thread::spawn(move || {
        let mut any = false;
        for (own, program) in jobs {
            any |= find(&own, program.as_deref()).is_some();
        }
        if any {
            // SAFETY: a post without pointers to a window that may be gone.
            let _ = unsafe { PostMessageW(Some(windows::Win32::Foundation::HWND(window as _)), again, Default::default(), Default::default()) };
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A square of one colour with a mark of another in the corner, `mark` of its width.
    fn picture(width: u32, colour: [u8; 3], mark: f32) -> Image {
        let edge = (width as f32 * (1.0 - mark)) as u32;
        let bgra = (0..width * width)
            .flat_map(|i| {
                let (x, y) = (i % width, i / width);
                let c = if x >= edge && y >= edge { [0, 0, 255] } else { colour };
                [c[0], c[1], c[2], 255]
            })
            .collect();
        Image { width, height: width, bgra }
    }

    /// A group of made-up icon images, as a resource holds them: a head, the colours, an empty mask.
    fn group(name: &str, colour: [u8; 3], mark: f32) -> Group {
        let frame = |width: u32| {
            let mut data = Vec::new();
            for v in [40, width, width * 2] {
                data.extend(v.to_le_bytes());
            }
            data.extend([1, 0, 32, 0]);
            data.extend([0; 24]);
            let p = picture(width, colour, mark);
            data.extend(p.bgra.chunks_exact(width as usize * 4).rev().flatten());
            data.extend(vec![0; (width.div_ceil(32) * 4 * width) as usize]);
            Frame { width, bits: 32, data }
        };
        Group { from: name.into(), frames: vec![frame(16), frame(64)] }
    }

    #[test]
    fn the_same_picture_is_found_and_another_refused() {
        let all = || vec![vec![group("main", [200, 80, 0], 0.0), group("badged", [200, 80, 0], 0.5), group("other", [0, 200, 0], 0.0)]];
        let found = |snapshot: &Image| matching(snapshot, all().into_iter()).map(|f| (f.from, f.image.width));
        assert_eq!(found(&picture(16, [200, 80, 0], 0.5)), Some(("badged".into(), 64)));
        assert_eq!(found(&picture(16, [200, 80, 0], 0.0)), Some(("main".into(), 64)));
        assert_eq!(found(&picture(16, [10, 10, 10], 0.0)), None);
        // A mark no group draws lies over the large picture; one with too much of it is another picture.
        let only = || vec![vec![group("main", [200, 80, 0], 0.0)]];
        let f = matching(&picture(16, [200, 80, 0], 0.4), only().into_iter()).unwrap();
        let at = |x: usize, y: usize| f.image.bgra[(y * 64 + x) * 4..][..4].to_vec();
        assert_eq!((f.image.width, at(8, 8), at(50, 10), at(56, 56)), (64, vec![200, 80, 0, 255], vec![200, 80, 0, 255], vec![0, 0, 255, 255]));
        assert!(matching(&picture(16, [200, 80, 0], 0.8), only().into_iter()).is_none());
        // Two marks far apart are none.
        let mut strewn = picture(16, [200, 80, 0], 0.0);
        for i in [0, 1, 16, 17, 254, 255, 238, 239] {
            strewn.bgra[i * 4..i * 4 + 4].copy_from_slice(&[0, 0, 255, 255]);
        }
        assert!(matching(&strewn, only().into_iter()).is_none());
    }

    #[test]
    fn every_size_fits_without_steps() {
        let small = picture(16, [1, 2, 3], 0.5);
        for target in [16, 20, 26, 32, 39, 52] {
            assert_eq!(fit(&small, target).width, target);
        }
        assert_eq!(fit(&picture(256, [1, 2, 3], 0.0), 26).width, 26);
        assert_eq!(smaller(&picture(32, [1, 2, 3], 0.5), 16).bgra, small.bgra);
        // One colour stays that colour, and an edge rises over several pixels instead of at once.
        assert!(fit(&picture(16, [10, 200, 90], 0.0), 40).bgra.chunks_exact(4).all(|p| p == [10, 200, 90, 255]));
        let mut half = picture(16, [255, 255, 255], 0.0);
        half.bgra.chunks_exact_mut(4).enumerate().filter(|(i, _)| i % 16 >= 8).for_each(|(_, p)| p[3] = 0);
        let row: Vec<u8> = fit(&half, 48).bgra.chunks_exact(4).take(48).map(|p| p[3]).collect();
        assert!(row.iter().filter(|a| (1..255).contains(*a)).count() >= 2 && row[0] == 255 && row[47] == 0, "{row:?}");
    }

    #[test]
    fn exe_face_extracts_main_icon_and_version_in_one_pass() {
        // Test against our own test binary / explorer.exe on Windows.
        let explorer = PathBuf::from(std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into())).join("explorer.exe");
        let (desc, icon) = exe_face(&explorer, 32);
        let direct = of_exe(&explorer, 32);
        assert!(icon.is_some(), "explorer.exe has an embedded main icon");
        assert_eq!(icon.as_ref().map(|i| (i.width, i.height)), Some((32, 32)));
        assert_eq!(icon.as_ref().map(|i| &i.bgra), direct.as_ref().map(|i| &i.bgra));
        if let Some(d) = desc {
            assert!(!d.is_empty());
        }
    }
}

//! What a window of files shows until the card's driver is loaded, which takes seven times as long as all
//! the rest: a kept picture of its frame, with this folder's rows written on it by the processor. The
//! page then draws the same in the same places, so nothing is seen to change.

use super::bin::BIN;
use super::folder::{self, HOME, Row};
use super::page::{self, HEAD, Layout, PAD, SIDE, TOP};
use super::views::View;
use crate::config::Config;
use std::collections::HashMap;
use std::io::{Read, Write};
use std::path::PathBuf;
use std::sync::{LazyLock, Mutex};
use std::time::SystemTime;
use ui::ink::{Ink, Rgba, mixed};
use ui::sketch::Sketch;
use ui::{Rect, Side, Weight};
use windows::Win32::Storage::FileSystem::GetLogicalDrives;

fn place(name: &str) -> Option<PathBuf> {
    Some(crate::boot::home()?.join("first").join(name))
}

/// Which picture of a frame fits: all that it shows besides the folder.
#[derive(Clone)]
pub struct Key {
    pub size: (u32, u32),
    pub scale: f32,
    pub dark: bool,
    pub path: String,
    pub view: View,
}

impl Key {
    pub fn of(path: &str, size: (u32, u32), scale: f32, dark: bool, conf: &Config) -> Self {
        Self { size, scale, dark, path: path.into(), view: page::view(path, conf) }
    }

    /// Whether there is a picture for it.
    pub fn kept(&self, conf: &Config) -> bool {
        self.file(conf).is_some_and(|f| f.exists())
    }

    fn file(&self, conf: &Config) -> Option<PathBuf> {
        use std::hash::{Hash, Hasher};
        // Without the sidebar everything stands elsewhere.
        if conf.side_away {
            return None;
        }
        let mut h = std::hash::DefaultHasher::new();
        let kind = [HOME, BIN, folder::RECENT].iter().position(|p| *p == self.path);
        // Another build may draw it differently.
        let build = std::env::current_exe().and_then(std::fs::metadata).and_then(|m| m.modified()).ok();
        // SAFETY: a plain query.
        let drives = unsafe { GetLogicalDrives() };
        (self.size, self.scale.to_bits(), self.dark, kind, (self.view.list, self.view.by, self.view.down), build, drives, ui::say::now(), conf.accent, &conf.places, (conf.side, conf.pane), (crate::ground::mark(), render::style::look().glass.packed())).hash(&mut h);
        place(&format!("{:016x}.frame", h.finish()))
    }
}

/// A frame without a folder in it: its pixels, the places of the sidebar, and the sidebar with all of
/// them chosen.
pub struct Plate {
    pub pixels: Vec<u8>,
    pub side: Vec<u8>,
    pub spots: Vec<(Rect, String)>,
}

/// Set in the number of a run: that many pixels follow as they are, for none is like the one before it.
const MIXED: u32 = 1 << 31;

/// Runs of the same pixel: how many, and it.
fn pack(bgra: &[u8], out: &mut Vec<u8>) {
    let at = out.len();
    out.extend([0; 4]);
    let mut all = bgra.chunks_exact(4).map(|p| [p[0], p[1], p[2], p[3]]).peekable();
    while let Some(p) = all.next() {
        let mut n = 1u32;
        while all.next_if_eq(&p).is_some() {
            n += 1;
        }
        if n == 1 {
            let (head, mut last) = (out.len(), p);
            out.extend([0; 4]);
            out.extend(p);
            while let Some(p) = all.next_if(|p| *p != last) {
                (last, n) = (p, n + 1);
                out.extend(p);
            }
            out[head..head + 4].copy_from_slice(&(n | MIXED).to_le_bytes());
            continue;
        }
        out.extend(n.to_le_bytes());
        out.extend(p);
    }
    let len = (out.len() - at - 4) as u32;
    out[at..at + 4].copy_from_slice(&len.to_le_bytes());
}

struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        let (a, b) = self.0.split_at_checked(n)?;
        self.0 = b;
        Some(a)
    }
    fn number(&mut self) -> Option<u32> {
        Some(u32::from_le_bytes(self.take(4)?.try_into().ok()?))
    }
    fn float(&mut self) -> Option<f32> {
        self.number().map(f32::from_bits)
    }
    fn words(&mut self) -> Option<String> {
        let n = self.number()? as usize;
        String::from_utf8(self.take(n)?.to_vec()).ok()
    }
    fn picture(&mut self, pixels: usize) -> Option<Vec<u8>> {
        let n = self.number()? as usize;
        let mut out: Vec<u8> = Vec::with_capacity(pixels * 4);
        let mut runs = Reader(self.take(n)?);
        while !runs.0.is_empty() {
            let n = runs.number()?;
            let many = (n & !MIXED) as usize;
            if many == 0 || out.len() / 4 + many > pixels {
                return None;
            }
            if n & MIXED != 0 {
                out.extend_from_slice(runs.take(many * 4)?);
                continue;
            }
            out.extend_from_slice(runs.take(4)?);
            // Doubled until it is there: long runs are most of it.
            let (from, all) = (out.len() - 4, many * 4);
            while out.len() - from < all {
                let more = (out.len() - from).min(all - (out.len() - from));
                out.extend_from_within(from..from + more);
            }
        }
        (out.len() == pixels * 4).then_some(out)
    }
}

fn side_px(size: (u32, u32), scale: f32) -> usize {
    ((SIDE * scale) as usize).min(size.0 as usize)
}

impl Plate {
    fn write(&self) -> Vec<u8> {
        let mut out = (self.spots.len() as u32).to_le_bytes().to_vec();
        for (r, path) in &self.spots {
            for v in [r.x, r.y, r.w, r.h] {
                out.extend(v.to_bits().to_le_bytes());
            }
            out.extend((path.len() as u32).to_le_bytes());
            out.extend(path.as_bytes());
        }
        pack(&self.pixels, &mut out);
        pack(&self.side, &mut out);
        out
    }

    fn read(bytes: &[u8], size: (u32, u32), scale: f32) -> Option<Self> {
        let mut r = Reader(bytes);
        let n = r.number()?;
        let spots = (0..n).map(|_| Some((Rect::new(r.float()?, r.float()?, r.float()?, r.float()?), r.words()?))).collect::<Option<_>>()?;
        let pixels = r.picture(size.0 as usize * size.1 as usize)?;
        let side = r.picture(side_px(size, scale) * size.1 as usize)?;
        Some(Self { pixels, side, spots })
    }

    /// The left part of a whole picture.
    pub fn left(pixels: &[u8], size: (u32, u32), scale: f32) -> Vec<u8> {
        pixels.chunks_exact(size.0 as usize * 4).flat_map(|row| &row[..side_px(size, scale) * 4]).copied().collect()
    }
}

/// Keeps the picture of a frame for the next window. Only the ones used last stay.
pub fn keep(key: &Key, plate: &Plate) -> Option<()> {
    let to = key.file(&Config::load())?;
    let dir = to.parent()?;
    std::fs::create_dir_all(dir).ok()?;
    let mut old: Vec<_> = std::fs::read_dir(dir).ok()?.flatten().filter(|e| e.path().extension().is_some_and(|x| x == "frame")).filter_map(|e| Some((e.metadata().ok()?.modified().ok()?, e.path()))).collect();
    old.sort();
    for (_, p) in old.iter().take(old.len().saturating_sub(15)) {
        let _ = std::fs::remove_file(p);
    }
    let new = to.with_extension("new");
    std::fs::write(&new, plate.write()).ok()?;
    std::fs::rename(new, to).ok()
}

/// A picture of a kind of file, premultiplied: its width, its height, its pixels.
pub type Face = (u32, u32, Vec<u8>);

/// A face as it is kept, in the file and in a window: its pixels squeezed, to a third or less. Each by itself,
/// so that only those that are drawn are ever unpacked.
pub struct Squeezed {
    w: u32,
    h: u32,
    packed: Vec<u8>,
}

impl Squeezed {
    fn new((w, h, pixels): &Face) -> Option<Self> {
        let mut to = flate2::write::DeflateEncoder::new(Vec::new(), flate2::Compression::fast());
        to.write_all(pixels).ok()?;
        Some(Self { w: *w, h: *h, packed: to.finish().ok()? })
    }

    pub fn face(&self) -> Option<Face> {
        let n = (self.w as usize).checked_mul(self.h as usize)?.checked_mul(4).filter(|n| *n <= 1 << 22)?;
        let mut pixels = Vec::with_capacity(n);
        flate2::read::DeflateDecoder::new(&self.packed[..]).take(n as u64).read_to_end(&mut pixels).ok()?;
        (pixels.len() == n).then_some((self.w, self.h, pixels))
    }
}

/// What the file of faces begins with.
const FACES: &[u8] = b"faces 2\n";

fn unfiled(bytes: &[u8]) -> Option<HashMap<String, Squeezed>> {
    let mut r = Reader(bytes.strip_prefix(FACES)?);
    let mut out = HashMap::new();
    while !r.0.is_empty() {
        let (key, w, h, n) = (r.words()?, r.number()?, r.number()?, r.number()?);
        out.insert(key, Squeezed { w, h, packed: r.take(n as usize)?.to_vec() });
    }
    Some(out)
}

fn filed<'a>(all: impl Iterator<Item = (&'a String, &'a Squeezed)>) -> Vec<u8> {
    let mut out = FACES.to_vec();
    for (key, f) in all {
        out.extend((key.len() as u32).to_le_bytes());
        out.extend(key.as_bytes());
        for n in [f.w, f.h, f.packed.len() as u32] {
            out.extend(n.to_le_bytes());
        }
        out.extend(&f.packed);
    }
    out
}

/// The pictures of folders and of kinds of files, as they were last.
pub fn faces() -> HashMap<String, Squeezed> {
    static CACHE: LazyLock<Mutex<Option<(SystemTime, u64, Vec<u8>)>>> = LazyLock::new(|| Mutex::new(None));
    let read = || -> Option<HashMap<String, Squeezed>> {
        let path = place("faces")?;
        let meta = std::fs::metadata(&path).ok()?;
        let stamp = (meta.modified().ok()?, meta.len());
        if let Ok(guard) = CACHE.lock()
            && let Some((t, len, bytes)) = guard.as_ref()
            && *t == stamp.0
            && *len == stamp.1
        {
            return unfiled(bytes);
        }
        let mut bytes = Vec::with_capacity((stamp.1 as usize).min(16 << 20));
        std::fs::File::open(path).ok()?.take(16 << 20).read_to_end(&mut bytes).ok()?;
        let parsed = unfiled(&bytes);
        if parsed.is_some()
            && let Ok(mut guard) = CACHE.lock()
        {
            *guard = Some((stamp.0, stamp.1, bytes));
        }
        parsed
    };
    read().unwrap_or_default()
}

/// Whether a face stands for a kind and not for one file.
pub fn shared(key: &str) -> bool {
    key == "folder" || key.starts_with('.') || key.starts_with("in ")
}

pub fn learn(new: HashMap<String, Face>) -> Option<()> {
    if new.is_empty() {
        return None;
    }
    let to = place("faces")?;
    let mut all = faces();
    if new.iter().all(|(k, f)| all.get(k).and_then(Squeezed::face).as_ref() == Some(f)) {
        return None;
    }
    all.extend(new.iter().filter_map(|(k, f)| Some((k.clone(), Squeezed::new(f)?))));
    std::fs::create_dir_all(to.parent()?).ok()?;
    let new = to.with_extension("new");
    std::fs::write(&new, filed(all.iter().take(160))).ok()?;
    std::fs::rename(new, to).ok()
}

/// Lays a face over the picture, made smaller where it has to be: each pixel is the mean of those it covers.
fn lay(pixels: &mut [u8], size: (u32, u32), at: Rect, scale: f32, (w, h, face): &Face) {
    let (x0, y0) = ((at.x * scale).round() as i32, (at.y * scale).round() as i32);
    let (tw, th) = (((at.w * scale).round() as i32).max(1), ((at.h * scale).round() as i32).max(1));
    for y in 0..th {
        for x in 0..tw {
            let (px, py) = (x0 + x, y0 + y);
            if px < 0 || py < 0 || px >= size.0 as i32 || py >= size.1 as i32 {
                continue;
            }
            let span = |i: i32, to: i32, all: u32| {
                let from = (i as u32 * all / to as u32).min(all - 1);
                (from, ((i as u32 + 1) * all).div_ceil(to as u32).clamp(from + 1, all))
            };
            let ((ax, bx), (ay, by)) = (span(x, tw, *w), span(y, th, *h));
            let mut sum = [0u32; 4];
            for sy in ay..by {
                for sx in ax..bx {
                    let s = ((sy * w + sx) * 4) as usize;
                    (0..4).for_each(|c| sum[c] += u32::from(face[s + c]));
                }
            }
            let n = (bx - ax) * (by - ay);
            let to = &mut pixels[((py as u32 * size.0 + px as u32) * 4) as usize..][..4];
            let clear = 255 - sum[3] / n;
            for c in 0..3 {
                to[c] = (sum[c] / n + u32::from(to[c]) * clear / 255).min(255) as u8;
            }
        }
    }
}

/// How much of the dot at `x`, `y` lies in this rounded square.
fn within(r: Rect, round: f32, x: f32, y: f32) -> f32 {
    let c = r.center();
    let (dx, dy) = ((x - c.x).abs() - r.w / 2.0 + round, (y - c.y).abs() - r.h / 2.0 + round);
    (0.5 - (dx.max(0.0).hypot(dy.max(0.0)) + dx.max(dy).min(0.0) - round)).clamp(0.0, 1.0)
}

/// The page of our own that stands for files of this ending, as [`folder::sheet`] draws it: by the processor,
/// so that the first picture has it and the page shows the very same.
pub fn sheet(ext: &str, scale: f32) -> Option<Face> {
    static SHEETS: LazyLock<Mutex<HashMap<(String, u32), Face>>> = LazyLock::new(|| Mutex::new(HashMap::new()));
    let letters = ext.chars().take(4).collect::<String>().to_uppercase();
    let key = (letters.clone(), scale.to_bits());
    if let Ok(cache) = SHEETS.lock()
        && let Some(hit) = cache.get(&key)
    {
        return Some(hit.clone());
    }
    let px = (64.0 * scale).ceil().max(1.0) as u32;
    let all = px as f32;
    let page = Rect::around(ui::point(all / 2.0, all / 2.0), all * 0.74, all * 0.92);
    let (round, ear) = (page.w * 0.16, page.w * 0.3);
    let corner = Rect::new(page.right() - ear, page.y, ear, ear);
    let dots = || (0..px * px).map(|i| ((i % px) as f32 + 0.5, (i / px) as f32 + 0.5));
    let ground: Vec<u8> = dots()
        .flat_map(|(x, y)| {
            let turned = within(corner, round * 0.7, x, y);
            let edge = 1.0 - 0.16 * (1.0 - within(page.grown(-1.0), round - 1.0, x, y));
            let c = |page: f32, ear: f32| ((page + (ear - page) * turned) * edge * 255.0).round() as u8;
            [c(0.965, 0.83), c(0.955, 0.8), c(0.95, 0.78), 255]
        })
        .collect();
    let s = Sketch::new((px, px), 1.0).ok()?;
    s.ground(&ground).ok()?;
    s.text(Rect::new(page.x, page.y + page.h * 0.42, page.w, page.h * 0.44), &letters, (page.w * 0.27).max(7.0), Weight::Bold, Side::Middle, [0.22, 0.24, 0.28, 1.0]);
    let mut pixels = s.read()?;
    for (dot, (x, y)) in pixels.chunks_exact_mut(4).zip(dots()) {
        let seen = within(page, round, x, y);
        dot[3] = 255;
        dot.iter_mut().for_each(|c| *c = (f32::from(*c) * seen).round() as u8);
    }
    let face = (px, px, pixels);
    if let Ok(mut cache) = SHEETS.lock()
        && cache.len() < 128
    {
        cache.insert(key, face.clone());
    }
    Some(face)
}

/// The arrow between two steps of the path, as `Icon::Right` ten high.
fn arrow(pixels: &mut [u8], size: (u32, u32), at: (f32, f32), scale: f32, ink: Rgba) {
    let far = |x: f32, y: f32| {
        // To the line from the corner at the right to one of the ends, which mirror each other.
        let (px, py, dx, dy) = (x - 1.25, y.abs(), -2.5, 2.5);
        let t = ((px * dx + py * dy) / (dx * dx + dy * dy)).clamp(0.0, 1.0);
        (px - t * dx).hypot(py - t * dy)
    };
    let reach = (5.0 * scale) as i32;
    let (x0, y0) = ((at.0 * scale) as i32, (at.1 * scale) as i32);
    for y in y0 - reach..=y0 + reach {
        for x in x0 - reach..=x0 + reach {
            let d = far((x as f32 + 0.5) / scale - at.0, (y as f32 + 0.5) / scale - at.1);
            let cover = ((0.5 - d) * scale + 0.5).clamp(0.0, 1.0) * ink[3];
            if cover > 0.0 && x >= 0 && y >= 0 && x < size.0 as i32 && y < size.1 as i32 {
                let to = &mut pixels[(y as usize * size.0 as usize + x as usize) * 4..][..3];
                for (to, c) in to.iter_mut().zip([ink[2], ink[1], ink[0]]) {
                    *to = (f32::from(*to) * (1.0 - cover) + 255.0 * c * cover).round() as u8;
                }
            }
        }
    }
}

/// What the first frame of a window is made with, the folder apart: the picture that was kept, and something
/// to write with. Made while the folder is still read. None: its picture is not kept yet.
pub struct Ready(Plate, Sketch);

pub fn ready(key: &Key, conf: &Config) -> Option<Ready> {
    let bytes = std::fs::read(key.file(conf)?).ok()?;
    Some(Ready(Plate::read(&bytes, key.size, key.scale)?, Sketch::new(key.size, key.scale).ok()?))
}

/// The first frame of a window at this folder. `rows`: None when they
/// are not read yet, or not to be shown from the top.
pub fn frame(ready: Ready, key: &Key, conf: &Config, rows: Option<&[Row]>) -> Option<Vec<u8>> {
    written(ready, key, conf, rows)
}

fn written(Ready(plate, s): Ready, key: &Key, conf: &Config, rows: Option<&[Row]>) -> Option<Vec<u8>> {
    let Plate { mut pixels, side, spots } = plate;
    let (size, scale, path) = (key.size, key.scale, key.path.as_str());
    let ink = Ink::page(key.dark);
    let over = |c: Rgba| mixed(ink.page, [c[0], c[1], c[2], 1.0], c[3]);
    // The place in the sidebar one is in, from the picture where all are chosen.
    if let Some(i) = page::nearest(spots.iter().map(|s| s.1.as_str()), path) {
        let (wide, r) = (side_px(size, scale), spots[i].0);
        for y in ((r.y * scale) as usize)..(((r.bottom() * scale) as usize).min(size.1 as usize)) {
            let row = &side[y * wide * 4..][..wide * 4];
            pixels[y * size.0 as usize * 4..][..wide * 4].copy_from_slice(row);
        }
    }
    let (w, h) = (size.0 as f32 / scale, size.1 as f32 / scale);
    let shown = rows.map(|rows| {
        let (_, parts) = page::parts(rows, 0..rows.len(), path, key.view.by, &Default::default());
        (rows, Layout::new(page::room(w), !key.view.list, parts, conf))
    });
    let visible = |l: &Layout, i: usize| l.place(i).y < h;
    if let Some((rows, l)) = &shown {
        let faces = faces();
        // Many rows share one.
        let mut open: HashMap<String, Option<Face>> = HashMap::new();
        for (i, row) in rows.iter().enumerate().take_while(|(i, _)| visible(l, *i)) {
            let key = folder::face(row);
            let face = open.entry(key).or_insert_with_key(|k| match k.strip_prefix('.').filter(|e| folder::bare(e)) {
                Some(ext) => sheet(ext, scale),
                None => faces.get(k).and_then(Squeezed::face),
            });
            if let Some(face) = face {
                let r = l.icon(l.place(i));
                let k = (r.w / face.0.max(1) as f32).min(r.h / face.1.max(1) as f32).min(if l.grid { 1.0 } else { 9.0 } / scale.min(1.0));
                let r = Rect::around(r.center(), face.0 as f32 * k, face.1 as f32 * k);
                if r.bottom() > TOP + if l.grid { 0.0 } else { HEAD } {
                    lay(&mut pixels, size, r, scale, face);
                }
            }
        }
    }
    // The tab, and the way here.
    let bar = page::crumbs_at(w);
    let steps = page::steps(path);
    let long: Vec<f32> = steps.iter().enumerate().map(|(i, p)| s.width(&p.1, 15.0, if i + 1 == steps.len() { Weight::Bold } else { Weight::Medium })).collect();
    let (from, widths) = page::crumbs_in(&long, bar.w);
    let mut x = bar.x + 9.0;
    let places: Vec<(usize, Rect)> = (from..steps.len())
        .map(|i| {
            let c = Rect::new(x, bar.y + 6.0, widths[i], bar.h - 12.0);
            x = c.right() + page::BETWEEN;
            (i, c)
        })
        .collect();
    for (i, c) in &places {
        if i + 1 < steps.len() {
            arrow(&mut pixels, size, (c.right() + 8.0, c.center().y), scale, ink.third);
        }
    }
    // The line beside the name of each part, one pixel high.
    let titles: Vec<(Rect, &page::Part, f32, f32)> = shown
        .iter()
        .flat_map(|(_, l)| l.parts.iter().enumerate().map(|(i, p)| (l.title(i), p)))
        .take_while(|(r, _)| r.y < h)
        .map(|(r, p)| (r, p, s.width(p.name, 15.0, Weight::Bold), s.width(&p.many.to_string(), 14.0, Weight::Medium)))
        .collect();
    for (r, _, wide, count) in &titles {
        let y = (r.center().y.round() * scale) as usize;
        let (from, to) = (((r.x + 36.0 + wide + count) * scale) as usize, ((r.right() - 14.0) * scale) as usize);
        if y < size.1 as usize && from < to {
            let c = over(ink.line);
            for px in pixels[y * size.0 as usize * 4..][from * 4..to * 4].chunks_exact_mut(4) {
                for (to, c) in px.iter_mut().zip([c[2], c[1], c[0]]) {
                    *to = (c * 255.0).round() as u8;
                }
            }
        }
    }
    s.ground(&pixels).ok()?;
    s.text(Rect::new(SIDE + PAD - 6.0 + 35.0, 11.0, 210.0 - 68.0, 36.0), &page::title(path), 14.0, Weight::Medium, Side::Left, ink.text);
    for (i, c) in places {
        let last = i + 1 == steps.len();
        s.text(Rect::new(c.x + 9.0, c.y, c.w - 18.0, c.h), &steps[i].1, 15.0, if last { Weight::Bold } else { Weight::Medium }, Side::Middle, over(if last { ink.text } else { ink.second }));
    }
    if let Some((rows, l)) = &shown {
        let short = crate::settings::number(crate::settings::ADVANCED, "HideFileExt") != Some(0);
        for (r, p, wide, count) in titles {
            s.text(Rect::new(r.x + 14.0, r.y, wide + 4.0, r.h), p.name, 15.0, Weight::Bold, Side::Left, over(ink.text));
            s.text(Rect::new(r.x + 24.0 + wide, r.y, count + 4.0, r.h), &p.many.to_string(), 14.0, Weight::Medium, Side::Left, over(ink.second));
        }
        for (i, row) in rows.iter().enumerate().take_while(|(i, _)| visible(l, *i)) {
            for (r, words, size, weight, side, main) in l.words(l.place(i), row, short, conf.facts) {
                s.text(r, &words, size, weight, side, over(if main { ink.text } else { page::quiet(&ink) }));
            }
        }
    }
    s.read()
}

/// Both ways of drawing the same window, for pictures: by the processor and by the card. `new`: the newest
/// first, in a list or not.
pub fn both(dev: &render::Device, path: &str, new: Option<bool>, size: (u32, u32), dark: bool) -> windows_core::Result<[Vec<u8>; 2]> {
    let conf = Config::load();
    let mut key = Key::of(path, size, 1.0, dark, &conf);
    if let Some(list) = new {
        key.view = View { list, by: 1, down: true };
    }
    let read = || folder::listed(path, page::flag("Hidden"), (key.view.by, key.view.down, conf.folders_first));
    let (send, ahead) = std::sync::mpsc::channel();
    let _ = send.send(read());
    let mut files = page::Files::new(dev, size, 1.0, dark, 0, path, None, ahead)?;
    files.show_as(key.view);
    for _ in 0..60 {
        files.ready();
        files.frame(1.0 / 60.0)?;
        std::thread::sleep(std::time::Duration::from_millis(8));
    }
    learn(files.learned.clone());
    let plate = page::Files::plate(dev, &key)?;
    let quick = written(Ready(plate, Sketch::new(size, 1.0)?), &key, &conf, Some(&read().0.unwrap_or_default())).unwrap_or_default();
    Ok([quick, files.ui.board.read()?])
}

/// What `--shots .../start` with MENISCUS_FOLDER tells of a window of files at that folder: the same steps
/// as `files::run`, in a window nobody sees. A run before it has kept the frame.
pub fn timed(path: &str, step: &mut dyn FnMut(&str)) -> windows_core::Result<()> {
    use windows::Win32::UI::WindowsAndMessaging::*;
    let conf = Config::load();
    let ahead = folder::ahead(path);
    let dev = std::thread::spawn(render::Device::new);
    let size = (1080, 690);
    let key = Key::of(path, size, 1.0, true, &conf);
    let ready = ready(&key, &conf);
    let rows = ahead.recv_timeout(std::time::Duration::from_millis(25)).ok().and_then(|l| l.0.ok());
    step(if rows.is_some() { "rows" } else { "rows not there yet" });
    let picture = ready.and_then(|r| frame(r, &key, &conf, rows.as_deref()));
    step(if picture.is_some() { "processor picture" } else { "no kept frame" });
    let dev = dev.join().expect("the device")?;
    step("device");
    // SAFETY: a hidden window of this thread.
    let hwnd = unsafe { CreateWindowExW(WS_EX_NOREDIRECTIONBITMAP, windows_core::w!("STATIC"), None, WS_POPUP, 0, 0, 1080, 690, None, None, None, None)? };
    let surface = render::Surface::on(&dev, hwnd, size.0, size.1, 2)?;
    let (send, ahead) = std::sync::mpsc::channel();
    let _ = send.send(folder::ahead(path).recv().unwrap_or_else(|_| (Ok(Vec::new()), (0, false, true))));
    step("listed again");
    let mut files = page::Files::new(&dev, size, 1.0, true, 0, path, None, ahead)?;
    step("page");
    files.frame(1.0 / 60.0)?;
    files.ui.board.show(&surface)?;
    step("first frame");
    // Scrolling through it: a turn of the wheel every few frames, as a fast hand does.
    files.ui.pointer.at = Some(ui::point(600.0, 400.0));
    let (mut drawn, mut shown) = (Vec::new(), Vec::new());
    let mut ran = Vec::new();

    for i in 0..1200 {
        if i % 4 == 0 {
            files.wheel(if i < 600 { -3.0 } else { 3.0 });
        }
        files.ready();
        let t = std::time::Instant::now();
        let c = render::meter::cycles();
        files.frame(1.0 / 165.0)?;
        ran.push((render::meter::cycles() - c) as f64);
        drawn.push(t.elapsed().as_secs_f64() * 1000.0);
        files.ui.board.show(&surface)?;
        shown.push(t.elapsed().as_secs_f64() * 1000.0);
    }
    ran.sort_by(f64::total_cmp);
    step(&format!("scroll, this thread's own work: median {:.2}, 99 % {:.2}, worst {:.2} million cycles", ran[600] / 1e6, ran[1188] / 1e6, ran[1199] / 1e6));
    for (what, mut all) in [("drawn", drawn), ("and shown", shown)] {
        let over = all.iter().filter(|t| **t > 6.0).count();
        all.sort_by(f64::total_cmp);
        step(&format!("scroll {what}: median {:.2}, 99 % {:.2}, worst {:.2} ms, {over} of {} over 6 ms", all[all.len() / 2], all[all.len() * 99 / 100], all[all.len() - 1], all.len()));
    }
    learn(files.learned.clone());
    keep(&key, &page::Files::plate(&dev, &key)?);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Of every size a screen has: the page fills its square as it should, with letters on it, clear around.
    #[test]
    fn a_page_of_our_own() {
        for scale in [1.0, 1.25, 1.5, 2.0] {
            let (w, h, pixels) = sheet("txt", scale).unwrap();
            assert_eq!((w, h, pixels.len()), ((64.0 * scale) as u32, (64.0 * scale) as u32, (w * h * 4) as usize));
            let dot = |x: f32, y: f32| &pixels[((y * h as f32) as usize * w as usize + (x * w as f32) as usize) * 4..][..4];
            assert_eq!(dot(0.02, 0.5), [0; 4]);
            assert_eq!(dot(0.5, 0.25), [246, 244, 242, 255]);
            assert_eq!(dot(0.8, 0.12), [212, 204, 199, 255]);
            let row = &pixels[(0.68 * h as f32) as usize * w as usize * 4..][..w as usize * 4];
            assert!(row.chunks_exact(4).any(|d| d[3] == 255 && d[0] < 120), "no letters at {scale}");
            assert!(pixels.chunks_exact(4).all(|d| d[..3].iter().all(|c| *c <= d[3])), "not premultiplied");
        }
        let t = std::time::Instant::now();
        (0..50).for_each(|_| drop(sheet("json", 1.0)));
        println!("{:?} each", t.elapsed() / 50);
    }

    #[test]
    fn a_picture_comes_back() {
        let (size, scale) = ((300, 5), 1.0);
        let pixels: Vec<u8> = (0..1500u32).flat_map(|i| if i % 97 < 60 { [1, 2, 3, 255] } else { [i as u8, 0, 9, 255] }).collect();
        let side = Plate::left(&pixels, size, scale);
        assert_eq!(side.len(), 228 * 5 * 4);
        let plate = Plate { pixels: pixels.clone(), side: side.clone(), spots: vec![(Rect::new(1.0, 2.0, 3.0, 4.0), r"C:\é".into())] };
        let back = Plate::read(&plate.write(), size, scale).unwrap();
        assert!(back.pixels == pixels && back.side == side && back.spots == plate.spots);
        assert!(Plate::read(&plate.write()[..200], size, scale).is_none());
        assert!(Plate::read(&plate.write(), (299, 5), scale).is_none());
    }

    #[test]
    fn a_face_is_laid_over() {
        let mut to = vec![100u8; 4 * 4 * 4];
        lay(&mut to, (4, 4), Rect::new(1.0, 1.0, 2.0, 2.0), 1.0, &(4, 4, [0u8, 0, 200, 255].repeat(16)));
        assert_eq!((&to[..4], &to[(4 + 1) * 4..][..3]), (&[100u8; 4][..], &[0u8, 0, 200][..]));
        lay(&mut to, (4, 4), Rect::new(-1.0, 3.0, 2.0, 2.0), 1.0, &(1, 1, vec![0; 4]));
        assert_eq!(to[0], 100);
    }

    #[test]
    fn faces_come_back_from_their_file() {
        let face: Face = (64, 64, (0..64 * 64 * 4).map(|i| if i % 640 < 200 { 0 } else { (i / 256) as u8 }).collect());
        let all = HashMap::from([(".txt".to_string(), Squeezed::new(&face).unwrap()), ("folder".into(), Squeezed::new(&(1, 1, vec![9; 4])).unwrap())]);
        let back = unfiled(&filed(all.iter())).unwrap();
        assert_eq!(back.len(), 2);
        assert!(back[".txt"].face().as_ref() == Some(&face) && back[".txt"].packed.len() < face.2.len() / 4);
        assert!(unfiled(&filed(all.iter())[..40]).is_none() && unfiled(b"anything else").is_none());
        assert!(Squeezed { w: 2, h: 2, ..Squeezed::new(&(1, 1, vec![9; 4])).unwrap() }.face().is_none());
    }
}

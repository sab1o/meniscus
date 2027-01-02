//! What the desktop shows of this PC: its wallpaper, the apps of its taskbar and all the others.

use crate::icons_kept;
use crate::open::Start;
use shelldata::{Image, apps, wallpaper};
use ui::ink::Rgba;

/// The icons are read at this size, sharp up to 200 %.
pub const ICON_PX: i32 = 128;

pub struct App {
    pub name: String,
    pub start: Start,
    /// Its program, to find its windows; empty in the launcher.
    pub path: String,
    pub icon: Image,
    /// The colour its light has under the glass.
    pub light: Rgba,
    pub running: bool,
    pub active: bool,
    /// It stands in the dock without being open.
    pub kept: bool,
    /// Its pixels are not in `icon` but there, ready to be drawn.
    pub far: Option<Far>,
}

/// Where the pixels of an icon lie in a file of ours that nobody else sees, and that is gone once nobody has it.
#[derive(Clone)]
pub struct Far(std::sync::Arc<std::fs::File>, u64);

impl Far {
    pub fn read(&self, into: &mut [u8]) -> bool {
        use std::os::windows::fs::FileExt;
        let mut done = 0;
        while done < into.len() {
            match self.0.seek_read(&mut into[done..], self.1 + done as u64) {
                Ok(n) if n > 0 => done += n,
                _ => return false,
            }
        }
        true
    }
}

/// Lays the pixels of many icons down in a file: a few of them are looked at now and then, and all of them would
/// take 64 KB each on the graphics card for good. Those it fails for keep theirs.
pub(crate) fn far(apps: &mut [App]) {
    use std::io::Write;
    use std::os::windows::fs::OpenOptionsExt;
    const GONE_WHEN_SHUT: u32 = 0x0400_0000;
    const PASSING: u32 = 0x100;
    static N: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let n = N.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let place = std::env::temp_dir().join(format!("meniscus-icons-{}-{n}.tmp", std::process::id()));
    let Ok(file) = std::fs::File::options().read(true).write(true).create_new(true).share_mode(4).custom_flags(GONE_WHEN_SHUT).attributes(PASSING).open(place) else { return };
    let file = std::sync::Arc::new(file);
    let mut at = 0;
    for a in apps {
        let px = a.icon.to_premultiplied_bgra();
        if (&*file).write_all(&px).is_err() {
            return;
        }
        a.far = Some(Far(file.clone(), at));
        a.icon.bgra = Vec::new();
        at += px.len() as u64;
    }
}

#[derive(Default)]
pub struct Art {
    pub wallpaper: Option<Image>,
    pub docked: Vec<App>,
    pub all: Vec<App>,
}


/// Reads all of it: a second or so. COM must be up on this thread.
pub fn read() -> Art {
    // Enumerating the app catalog can take seconds. Let it overlap the wallpaper and dock.
    let catalog = std::thread::Builder::new().name("catalog".into()).spawn(|| {
        use windows::Win32::System::Com::*;
        // SAFETY: the worker owns this apartment. Only pixel buffers and strings leave it.
        unsafe {
            CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok().ok()?;
            let apps = all();
            CoUninitialize();
            Some(apps)
        }
    });
    icons_kept::ahead();
    let wallpaper = wallpaper::now();
    let docked = docked();
    let all = catalog.ok().and_then(|t| t.join().ok().flatten()).unwrap_or_else(all);
    Art { wallpaper, docked, all }
}

pub fn app(name: String, start: Start, icon: Image) -> App {
    let icon = trimmed(icon);
    App { light: light(&icon), name, start, path: String::new(), icon, running: false, active: false, kept: false, far: None }
}

/// Where the icon of a window of our own comes from.
pub fn face(path: &str) -> Option<&'static str> {
    match path {
        "meniscus:settings" => Some(r"shell:AppsFolder\windows.immersivecontrolpanel_cw5n1h2txyewy!microsoft.windows.immersivecontrolpanel"),
        "meniscus:files" => Some(r"shell:AppsFolder\Microsoft.Windows.Explorer"),
        "meniscus:note" => Some(r"C:\Windows\System32\notepad.exe"),
        "meniscus:view" => Some(r"shell:AppsFolder\Microsoft.Windows.Photos_8wekyb3d8bbwe!App"),
        "meniscus:play" => Some(r"shell:AppsFolder\Microsoft.ZuneMusic_8wekyb3d8bbwe!Microsoft.ZuneMusic"),
        "meniscus:tasks" => Some(r"C:\Windows\System32\Taskmgr.exe"),
        _ => None,
    }
}

/// The name and the icon of a window of our own.
fn own(path: &str) -> Option<(&'static str, Image)> {
    let icon = face(path)?;
    let name = match path {
        "meniscus:files" => "Files",
        "meniscus:note" => "Notepad",
        "meniscus:view" => "Pictures",
        "meniscus:play" => "Player",
        "meniscus:tasks" => "Task Manager",
        _ => "Settings",
    };
    let icon = icons_kept::icon(icon, "").or_else(|| icons_kept::icon(r"C:\Windows\explorer.exe", ""))?;
    Some((name, icon))
}

pub fn docked() -> Vec<App> {
    let config = crate::config::Config::load();
    let mut list = shaped(standing_with(&config), config.shape);
    // Last, whatever is open: it is told of as a kept app is.
    if config.dock_bin && let Some(icon) = icons_kept::icon(BIN, "") {
        list.push(App { path: BIN.into(), kept: true, ..app("Recycle Bin".into(), Start::Path(BIN.into()), icon) });
    }
    list
}

const APPS: &str = r"shell:AppsFolder\";

pub fn dock_key(start: &Start) -> String {
    match start {
        Start::Id(id) if is_explorer(id) => "meniscus:files".into(),
        _ => crate::scene::start_path(start),
    }
}

/// The launch key must keep the shortcut's arguments. Its target is only for finding windows.
pub fn dock_program(key: &str) -> String {
    use windows_core::Interface;
    let target = if let Some(id) = key.strip_prefix(APPS) {
        shelldata::items::apps_folder_item(id).and_then(|item| item.cast().ok()).and_then(|item| shelldata::items::link_target(&item))
            .or_else(|| std::path::Path::new(id).is_absolute().then(|| id.to_lowercase()))
    } else if key.to_ascii_lowercase().ends_with(".lnk") && !crate::open::far(key) {
        apps::target(key).filter(|p| !p.is_empty())
    } else {
        None
    };
    target.unwrap_or_else(|| key.to_lowercase())
}

fn standing_with(config: &crate::config::Config) -> Vec<App> {
    let mut list = apps::taskbar_apps_with(icons_kept::icon);
    // Those the user keeps here only, while they are not open.
    for k in &config.kept {
        if !list.iter().any(|a| a.open.eq_ignore_ascii_case(k)) {
            let path = dock_program(k);
            let name = apps::name_of(k);
            let icon = icons_kept::icon(k, &path).or_else(|| (k.starts_with(APPS) && !path.starts_with("shell:")).then(|| icons_kept::icon(&path, &path)).flatten());
            if let Some(running) = list.iter_mut().find(|a| a.running && !a.pinned && a.path == path) {
                running.open = k.clone();
                running.name = name;
                if icon.is_some() {
                    running.icon = icon;
                }
            } else {
                list.push(apps::TaskbarApp { name, path, open: k.clone(), icon, running: false, active: false, pinned: true });
            }
        }
    }
    // Our own explorer stands where Windows' is pinned.
    let files = list.iter().position(|a| a.path == "meniscus:files").map(|i| list.remove(i));
    if let Some(pin) = list.iter_mut().find(|a| a.pinned && a.path.ends_with("\\explorer.exe")) {
        (pin.path, pin.open) = ("meniscus:files".into(), "meniscus:files".into());
        (pin.running, pin.active) = files.as_ref().map_or((false, false), |f| (true, f.active));
    } else {
        list.extend(files);
    }
    let keeps = |a: &apps::TaskbarApp| (a.pinned || config.kept.iter().any(|k| k.eq_ignore_ascii_case(&a.open))) && !config.dropped.iter().any(|k| k.eq_ignore_ascii_case(&a.open));
    // Place explicit pins before running apps. Each screen chooses its own overflow.
    list.sort_by_key(|a| !keeps(a));
    list.into_iter()
        .filter(|a| a.running || keeps(a) && !gone(&a.open))
        .filter_map(|a| {
            let kept = keeps(&a);
            let (name, icon) = match own(&a.path) {
                Some((name, icon)) => (name.to_string(), icon),
                None => (called(a.name, &a.open), a.icon?),
            };
            let icon = crate::preferences::icon(config, &a.open, &name, &a.path).unwrap_or(icon);
            let start = match a.open.strip_prefix(APPS) {
                Some(id) => Start::Id(id.into()),
                None => Start::Path(a.open),
            };
            Some(App { running: a.running, active: a.active, kept, path: a.path, ..app(name, start, icon) })
        })
        .collect::<Vec<_>>()
}

use start::apps::gone;

/// An open program without a shortcut goes by its file's name: its maker's name for it says more.
pub fn called(name: String, open: &str) -> String {
    use windows::Win32::Storage::FileSystem::{GetFileVersionInfoSizeW, GetFileVersionInfoW, VerQueryValueW};
    use windows_core::HSTRING;
    if !open.to_lowercase().ends_with(".exe") {
        return name;
    }
    if shelldata::icons::asks_for_admin(open) {
        return "Administrator permission".into();
    }
    let path = HSTRING::from(open);
    // SAFETY: queries into a buffer of the size Windows asked for; the pointers it gives lie in it.
    let given = unsafe {
        let size = GetFileVersionInfoSizeW(&path, None);
        let mut block = vec![0u8; size as usize];
        (size > 0 && GetFileVersionInfoW(&path, None, size, block.as_mut_ptr().cast()).is_ok())
            .then(|| {
                let at = |name: &str| {
                    let (mut p, mut n) = (std::ptr::null_mut(), 0u32);
                    VerQueryValueW(block.as_ptr().cast(), &HSTRING::from(name), &mut p, &mut n).as_bool().then_some((p, n as usize))
                };
                let (lang, _) = at(r"\VarFileInfo\Translation").filter(|(_, n)| *n >= 4)?;
                let (a, b) = (*lang.cast::<u16>(), *lang.cast::<u16>().add(1));
                let (words, n) = at(&format!(r"\StringFileInfo\{a:04x}{b:04x}\FileDescription")).filter(|(_, n)| *n > 1)?;
                Some(String::from_utf16_lossy(std::slice::from_raw_parts(words.cast::<u16>(), n - 1)))
            })
            .flatten()
    };
    given.map(|s| s.trim_end_matches('\0').trim().to_string()).filter(|s| (2..=40).contains(&s.chars().count())).unwrap_or(name)
}

/// The files of Windows' desktop, as it shows them.
pub const BIN: &str = "shell:RecycleBinFolder";

pub fn files(sort: usize, descending: bool) -> Vec<App> {
    let folders = [std::env::var("PUBLIC").ok().map(|p| p + r"\Desktop"), crate::desktop::folder()];
    let mut out: Vec<_> = folders
        .into_iter()
        .flatten()
        .filter_map(|f| std::fs::read_dir(f).ok())
        .flat_map(|d| d.flatten())
        .filter(|e| {
            use std::os::windows::fs::MetadataExt;
            // Neither hidden nor of the system.
            e.metadata().is_ok_and(|m| m.file_attributes() & 6 == 0)
        })
        .filter_map(|e| {
            let path = e.path().to_string_lossy().into_owned();
            let name = e.file_name().to_string_lossy().into_owned();
            let short = name.strip_suffix(".lnk").or_else(|| name.strip_suffix(".url")).unwrap_or(&name).to_string();
            let meta = e.metadata().ok()?;
            let icon = icons_kept::icon(&path, "")?;
            Some((app(short, Start::Path(path), icon), meta.len(), e.path().extension().unwrap_or_default().to_string_lossy().to_lowercase(), meta.modified().ok()))
        })
        .collect();
    if let Some(icon) = icons_kept::icon(BIN, "") {
        out.push((app("Recycle Bin".into(), Start::Path(BIN.into()), icon), 0, String::new(), None));
    }
    out.sort_by_cached_key(|(a, bytes, ext, date)| (
        if sort == 1 { *bytes } else { 0 },
        if sort == 2 { ext.clone() } else { String::new() },
        if sort == 3 { *date } else { None },
        a.name.to_lowercase(),
    ));
    if descending {
        out.reverse();
    }
    out.into_iter().map(|(app, ..)| app).collect()
}

/// What a process of its own tells that reads for this one: see [`icons_kept`].
pub fn apart(what: &str) -> Option<Vec<u8>> {
    use std::os::windows::process::CommandExt;
    use std::process::{Command, Stdio};
    const NO_WINDOW: u32 = 0x0800_0000;
    let exe = std::env::current_exe().ok()?;
    let told = Command::new(exe).args(["--read", what]).creation_flags(NO_WINDOW).stdin(Stdio::null()).stderr(Stdio::null()).output().ok()?;
    told.status.success().then_some(told.stdout)
}

/// The same shape for all of them, if that is wanted.
fn alike(apps: Vec<App>) -> Vec<App> {
    shaped(apps, crate::config::Config::load().shape)
}

fn shaped(mut apps: Vec<App>, shape: bool) -> Vec<App> {
    if shape {
        for a in &mut apps {
            a.icon = crate::tiles::tile(&a.icon);
        }
    }
    apps
}

pub fn is_explorer(id: &str) -> bool {
    id.eq_ignore_ascii_case("Microsoft.Windows.Explorer")
}

/// Every app.
pub fn all() -> Vec<App> {
    let mut all = apart("apps").and_then(|told| unpacked(&told)).filter(|a| !a.is_empty()).unwrap_or_else(|| alike(catalog()));
    // Where folders open in ours, Windows' explorer goes by our name.
    if crate::config::Config::load().ours {
        for a in all.iter_mut().filter(|a| matches!(&a.start, Start::Id(id) if is_explorer(id))) {
            a.name = "Files".into();
        }
        all.sort_by_key(|a| start::model::sort_key(&a.name));
    }
    far(&mut all);
    all
}

/// The icons of files, read by a process that ends with it: what Windows loads for them takes 8 MB, and would stay.
pub fn file_icons(paths: &[&str], px: i32) -> Vec<Option<shelldata::Image>> {
    use std::io::Write;
    use std::os::windows::process::CommandExt;
    use std::process::{Command, Stdio};
    if paths.is_empty() {
        return Vec::new();
    }
    let fetch_local = || {
        // SAFETY: COM for the icons, for as long as this thread lives.
        let _ = unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_APARTMENTTHREADED) };
        paths.iter().map(|p| shelldata::icons::icon_for_path(p, px)).collect()
    };
    if cfg!(test) {
        return fetch_local();
    }
    const NO_WINDOW: u32 = 0x0800_0000;
    let Ok(exe) = std::env::current_exe() else { return fetch_local() };
    let Ok(mut child) = Command::new(exe).args(["--read", "file-icons"]).creation_flags(NO_WINDOW).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn() else {
        return fetch_local();
    };
    if let Some(mut stdin) = child.stdin.take() {
        let _ = writeln!(stdin, "{px}");
        for p in paths {
            let _ = writeln!(stdin, "{p}");
        }
    }
    let Ok(out) = child.wait_with_output() else { return fetch_local() };
    if !out.status.success() {
        return fetch_local();
    }
    let mut from = out.stdout.as_slice();
    let num = |f: &mut &[u8]| -> Option<u32> {
        let (a, b) = f.split_at_checked(4)?;
        *f = b;
        Some(u32::from_le_bytes(a.try_into().ok()?))
    };
    let mut res = Vec::with_capacity(paths.len());
    for _ in 0..paths.len() {
        let (Some(w), Some(h)) = (num(&mut from), num(&mut from)) else {
            res.push(None);
            continue;
        };
        if w == 0 || h == 0 {
            res.push(None);
            continue;
        }
        let n = (w as usize).saturating_mul(h as usize).saturating_mul(4);
        if let Some((px_bytes, rest)) = from.split_at_checked(n) {
            from = rest;
            res.push(Some(shelldata::Image { width: w, height: h, bgra: px_bytes.to_vec() }));
        } else {
            res.push(None);
        }
    }
    res
}

/// What `--read` does.
pub fn tell(what: &str) {
    use std::io::{BufRead, Write};
    // What is asked for here is read here.
    icons_kept::reads();
    if let Some(path) = what.strip_prefix("picture:") {
        let _ = icons_kept::icon(path, "");
        let _ = std::io::stdout().lock().write_all(&icons_kept::tell());
        return;
    }
    if what == "file-icons" {
        let mut lines = std::io::BufReader::new(std::io::stdin()).lines().map_while(Result::ok);
        let px: i32 = lines.next().and_then(|l| l.parse().ok()).unwrap_or(48);
        let mut out = Vec::new();
        for path in lines {
            if let Some(img) = shelldata::icons::icon_for_path(&path, px) {
                out.extend(img.width.to_le_bytes());
                out.extend(img.height.to_le_bytes());
                out.extend(&img.bgra);
            } else {
                out.extend(0u32.to_le_bytes());
                out.extend(0u32.to_le_bytes());
            }
        }
        let _ = std::io::stdout().lock().write_all(&out);
        return;
    }
    let told = if what == "icons" {
        docked();
        files(0, false);
        icons_kept::tell()
    } else {
        packed(&alike(catalog()))
    };
    let _ = std::io::stdout().lock().write_all(&told);
}

fn packed(apps: &[App]) -> Vec<u8> {
    let mut out = (apps.len() as u32).to_le_bytes().to_vec();
    for a in apps {
        let Start::Id(id) = &a.start else { continue };
        for part in [a.name.as_bytes(), id.as_bytes(), &a.icon.bgra] {
            out.extend((part.len() as u32).to_le_bytes());
            out.extend(part);
        }
        out.extend(a.icon.width.to_le_bytes());
        out.extend(a.icon.height.to_le_bytes());
        a.light.iter().for_each(|l| out.extend(l.to_le_bytes()));
    }
    out
}

/// None where it was cut short.
fn unpacked(mut from: &[u8]) -> Option<Vec<App>> {
    fn number(from: &mut &[u8]) -> Option<u32> {
        let (n, rest) = from.split_first_chunk::<4>()?;
        *from = rest;
        Some(u32::from_le_bytes(*n))
    }
    fn part(from: &mut &[u8]) -> Option<Vec<u8>> {
        let (part, rest) = { let n = number(from)? as usize; from.split_at_checked(n)? };
        *from = rest;
        Some(part.to_vec())
    }
    let n = number(&mut from)?;
    (0..n)
        .map(|_| {
            let (name, id, bgra) = (String::from_utf8(part(&mut from)?).ok()?, String::from_utf8(part(&mut from)?).ok()?, part(&mut from)?);
            let (width, height) = (number(&mut from)?, number(&mut from)?);
            let mut light = [0.0; 4];
            for l in &mut light {
                *l = f32::from_bits(number(&mut from)?);
            }
            let whole = bgra.len() as u64 == u64::from(width) * u64::from(height) * 4;
            whole.then(|| App { name, start: Start::Id(id), path: String::new(), icon: Image { width, height, bgra }, light, running: false, active: false, kept: false, far: None })
        })
        .collect()
}

fn catalog() -> Vec<App> {
    start::apps::load(ICON_PX)
        .unwrap_or_default()
        .into_iter()
        .filter_map(|a| Some(app(a.name, Start::Id(a.aumid), a.icon?)))
        .collect()
}

/// An app without a large icon: Windows puts its small one in the middle of an empty frame. Cut to
/// what is really there, with a little air.
pub(crate) fn trimmed(icon: Image) -> Image {
    let (w, h) = (icon.width as usize, icon.height as usize);
    let drawn = |x: usize, y: usize| icon.bgra[(y * w + x) * 4 + 3] > 8;
    // The frame is a line along the edge; past it, only the icon.
    let edge = w / 16 + 1;
    if w < 32 || w != h {
        return icon;
    }
    let (mut x0, mut y0, mut x1, mut y1) = (w, h, 0, 0);
    for y in edge..h - edge {
        for x in edge..w - edge {
            if drawn(x, y) {
                (x0, y0, x1, y1) = (x0.min(x), y0.min(y), x1.max(x + 1), y1.max(y + 1));
            }
        }
    }
    let size = x1.saturating_sub(x0).max(y1.saturating_sub(y0));
    if size == 0 || size > w * 9 / 20 {
        return icon;
    }
    let size = (size * 5 / 4).min(w);
    let from = |lo: usize, hi: usize| ((lo + hi) / 2).saturating_sub(size / 2).min(w - size);
    let (left, top) = (from(x0, x1), from(y0, y1));
    let mut bgra = Vec::with_capacity(size * size * 4);
    for row in icon.bgra.chunks_exact(w * 4).skip(top).take(size) {
        bgra.extend_from_slice(&row[left * 4..(left + size) * 4]);
    }
    Image { width: size as u32, height: size as u32, bgra }
}

/// The colour an icon is mostly made of: its vivid pixels count most. A grey icon gives white.
fn light(icon: &Image) -> Rgba {
    let (mut sum, mut total) = ([0.0f32; 3], 0.0f32);
    for px in icon.bgra.chunks_exact(4).step_by(7) {
        let c = [px[2], px[1], px[0]].map(|v| f32::from(v) / 255.0);
        let (most, least) = (c[0].max(c[1]).max(c[2]), c[0].min(c[1]).min(c[2]));
        let weight = (most - least).powi(2) * f32::from(px[3]) / 255.0;
        for i in 0..3 {
            sum[i] += c[i] * weight;
        }
        total += weight;
    }
    if total < 4.0 {
        return [1.0; 4];
    }
    let c = sum.map(|v| v / total);
    // As light rather than as paint: at full strength.
    let most = c[0].max(c[1]).max(c[2]).max(0.01);
    [c[0] / most, c[1] / most, c[2] / most, 1.0]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_catalog_survives_the_way() {
        let one = |n: u8| App { name: format!("\u{e9} {n}"), start: Start::Id(format!("id{n}")), path: String::new(), icon: Image { width: 2, height: 1, bgra: vec![n; 8] }, light: [0.5, 1.0, 0.25, 1.0], running: false, active: false, kept: false, far: None };
        let bytes = packed(&[one(1), one(2)]);
        let back = unpacked(&bytes).unwrap();
        assert_eq!((back.len(), back[1].name.as_str(), back[1].icon.bgra[7], back[0].light), (2, "\u{e9} 2", 2, [0.5, 1.0, 0.25, 1.0]));
        assert!(unpacked(&bytes[..bytes.len() - 1]).is_none());
        // Laid down in the file that goes by itself, each comes back as it was.
        let mut all = [one(1), one(2)];
        let whole = all[1].icon.to_premultiplied_bgra();
        far(&mut all);
        let mut px = [0; 8];
        assert!(all[1].icon.bgra.is_empty() && all[1].far.as_ref().unwrap().read(&mut px) && px[..] == whole);
        assert!(!all[1].far.as_ref().unwrap().read(&mut [0; 9]), "past the end");
    }

    #[test]
    fn the_light_has_the_icons_vivid_colour() {
        let icon = |px: [u8; 4]| Image { width: 32, height: 32, bgra: px.repeat(1024) };
        assert_eq!(light(&icon([255, 0, 0, 255])), [0.0, 0.0, 1.0, 1.0]);
        assert_eq!(light(&icon([128, 128, 128, 255])), [1.0; 4]);
    }

    #[test]
    fn a_small_icon_loses_its_empty_frame_and_a_large_one_keeps_its_size() {
        let icon = |half: usize| {
            let mut bgra = vec![0u8; 128 * 128 * 4];
            for (i, px) in bgra.chunks_exact_mut(4).enumerate() {
                let (x, y) = (i % 128, i / 128);
                let edge = x == 0 || y == 0 || x == 127 || y == 127;
                let middle = x.abs_diff(64) < half && y.abs_diff(64) < half;
                px[3] = if edge || middle { 255 } else { 0 };
            }
            Image { width: 128, height: 128, bgra }
        };
        assert!(trimmed(icon(20)).width < 60);
        assert_eq!(trimmed(trimmed(icon(20))).bgra, trimmed(icon(20)).bgra);
        assert_eq!(trimmed(icon(50)).width, 128);
    }
}

#[test]
#[ignore = "reads this PC"]
fn faces() {
    // SAFETY: COM for this test.
    let _ = unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_APARTMENTTHREADED) };
    for p in ["meniscus:settings", "meniscus:files", "meniscus:note", "meniscus:view", "meniscus:play", "meniscus:tasks"] {
        let t = std::time::Instant::now();
        println!("{p} {:?} {:?}", own(p).map(|(n, i)| (n, i.width, i.height)), t.elapsed());
    }
    println!("{:?}", shelldata::apps::open_windows());
}

#[cfg(test)]
mod own_tests {
    use super::*;

    /// Check a Start result on this machine without touching any saved pins or opening the app.
    #[test]
    #[ignore = "Requires an installed application ID in MENISCUS_TEST_APP"]
    fn start_result_in_the_dock() {
        use windows::Win32::System::Com::*;
        // SAFETY: COM of this thread.
        unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok().unwrap() };
        let id = std::env::var("MENISCUS_TEST_APP").unwrap();
        let key = dock_key(&Start::Id(id.clone()));
        let mut config = crate::config::Config::default();
        config.set_docked(key.clone(), true);
        let list = standing_with(&config);
        let found = list.iter().filter(|a| a.kept && dock_key(&a.start) == key).collect::<Vec<_>>();
        assert_eq!(found.len(), 1);
        assert!(!found[0].name.is_empty());
        assert!(matches!(&found[0].start, Start::Id(s) if s == &id));
        // SAFETY: balanced above.
        unsafe { CoUninitialize() };
    }

    /// What stands in the dock now: `cargo test -- --ignored --nocapture in_the_dock`.
    #[test]
    #[ignore]
    fn in_the_dock() {
        // SAFETY: COM of this thread.
        unsafe { let _ = windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_APARTMENTTHREADED); }
        println!("open: {:#?}", shelldata::apps::open_windows());
        for a in docked() {
            println!("{} | {} | running {} kept {}", a.name, a.path, a.running, a.kept);
        }
    }

    #[test]
    fn our_own_windows_have_an_icon() {
        // SAFETY: COM of this thread.
        unsafe { let _ = windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_APARTMENTTHREADED); }
        for path in ["meniscus:settings", "meniscus:files", "meniscus:note", "meniscus:view", "meniscus:play", "meniscus:tasks"] {
            let icon = face(path).unwrap();
            println!("{path}: {:?}, by itself {}", own(path).map(|o| (o.0, o.1.width)), icons_kept::icon(icon, "").is_some());
        }
    }
}

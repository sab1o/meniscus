//! A short-lived process owns these dialogs. Its modal loop never re-enters a drawing window.
use crate::config::{self, Config};
use render::style::{Document, Look};
use serde_json::{Value, json};
use std::{fs, io, path::{Path, PathBuf}};
use windows::Win32::{System::Com::*, UI::{Shell::*, WindowsAndMessaging::*}};
use ui::say::say;
use windows_core::{HSTRING, w};

const BAD: &str = "This file can’t be used.";

fn pack(c: &Config, look: Look) -> io::Result<Vec<u8>> {
    let mut style = serde_json::Map::new();
    look.put(&mut style);
    serde_json::to_vec_pretty(&json!({"meniscus": 1, "settings": c.json(), "style": style})).map_err(io::Error::other)
}

fn unpack(bytes: &[u8], old: &Config) -> io::Result<(Config, Look)> {
    let bad = || io::Error::other(BAD);
    let v: Value = serde_json::from_slice(bytes).map_err(|_| bad())?;
    if v["meniscus"] != 1 || !v["settings"]["dock_size"].is_number() { return Err(bad()); }
    let mut c = Config::parse(&serde_json::to_vec(&v["settings"])?);
    // Never opt a PC into recording, automatic updates, or shell integration by importing a layout.
    macro_rules! local { ($($field:ident),*) => { $(c.$field = old.$field;)* }; }
    local!(replay, replay_mic, replay_sound, updates, updates_alone, ours, ours_text, dialogs, boxes, tasks, run_box, emoji, print);
    Ok((c, Look::of(v["style"].as_object().ok_or_else(bad)?)))
}

fn backups(path: &Path) -> PathBuf { path.with_file_name("Settings backups") }

pub fn show() {
    if let Some(path) = config::path() {
        let dir = backups(&path);
        if fs::create_dir_all(&dir).is_ok() { crate::files::open(&[&dir.to_string_lossy()]); }
    }
}

pub fn before_change(path: &Path) {
    use std::time::SystemTime;
    let day = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).unwrap_or_default().as_secs() / 86400;
    let dir = backups(path);
    let dest = dir.join(format!("day-{day:08}.json"));
    if dest.exists() { return; }
    let Ok(bytes) = fs::read(path) else { return };
    if !serde_json::from_slice::<Value>(&bytes).is_ok_and(|v| v.is_object()) { return; }
    let Ok(data) = pack(&Config::parse(&bytes), render::style::look()) else { return };
    if config::write_atomic(&dest, &data).is_err() { return; }
    let mut days: Vec<_> = fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| {
        p.file_name().and_then(|n| n.to_str()) .and_then(|s| s.strip_prefix("day-")) .and_then(|s| s.strip_suffix(".json"))
            .is_some_and(|s| s.len() == 8 && s.bytes().all(|b| b.is_ascii_digit()))
    }).collect();
    days.sort();
    for p in days.iter().rev().skip(7) { let _ = fs::remove_file(p); }
}

pub fn ask(kind: &str, key: &str) {
    if let Ok(exe) = std::env::current_exe() {
        let _ = std::process::Command::new(exe).args(["--preferences", kind, key]).spawn();
    }
}

fn choose(kind: &str) -> windows_core::Result<String> {
    // SAFETY: all the COM objects live in the calling STA. The returned path belongs to this caller.
    unsafe {
        let save = kind == "export";
        let dialog: IFileDialog = CoCreateInstance(if save { &FileSaveDialog } else { &FileOpenDialog }, None, CLSCTX_INPROC_SERVER)?;
        let mut options = dialog.GetOptions()? | FOS_FORCEFILESYSTEM;
        let title = match kind {
            "pack" => { options |= FOS_PICKFOLDERS; "Dock icon pack" }
            "icon" => "Change icon",
            "export" => {
                dialog.SetDefaultExtension(w!("json"))?;
                dialog.SetFileName(w!("Meniscus settings.json"))?;
                options |= FOS_OVERWRITEPROMPT;
                "Export settings"
            }
            _ => "Import settings",
        };
        dialog.SetOptions(options)?;
        dialog.SetTitle(&HSTRING::from(&*say(title)))?;
        dialog.Show(None)?;
        let path = dialog.GetResult()?.GetDisplayName(SIGDN_FILESYSPATH)?;
        let value = path.to_string();
        CoTaskMemFree(Some(path.0.cast()));
        value.map_err(|_| windows_core::Error::empty())
    }
}

pub fn dialog(args: &[String]) {
    let [kind, key] = args else { return };
    let Ok(file) = choose(kind) else { return };
    if let Err(e) = apply(kind, key, &file) {
        // SAFETY: messages are valid throughout the call.
        unsafe { MessageBoxW(None, &HSTRING::from(&*say(&e.to_string())), w!("Meniscus"), MB_ICONERROR); }
    }
}

fn apply(kind: &str, key: &str, file: &str) -> io::Result<()> {
    match kind {
        "pack" if !crate::open::far(file) => { Config::change(|c| c.pack = file.into()); }
        "icon" if !key.is_empty() && load(Path::new(file)).is_some() => {
            Config::change(|c| { c.replacements.insert(key.into(), file.into()); });
        }
        "export" => config::write_atomic(Path::new(file), &pack(&Config::load(), render::style::look())?)?,
        "import" if fs::metadata(file)?.len() <= 4 << 20 => {
            let old = Config::load();
            let (c, style) = unpack(&fs::read(file)?, &old)?;
            let (ask, title) = (HSTRING::from(&*say("Replace your settings and pins? Only import a backup you trust.")), HSTRING::from(&*say("Import settings")));
            // SAFETY: both strings outlive the call. No is the default.
            if unsafe { MessageBoxW(None, &ask, &title, MB_YESNO | MB_DEFBUTTON2 | MB_ICONWARNING) } != IDYES { return Ok(()); }
            let path = config::path().ok_or_else(|| io::Error::other("Missing settings folder"))?;
            let previous = render::style::look();
            config::write_atomic(&backups(&path).join("Before import.json"), &pack(&old, previous)?)?;
            before_change(&path);
            Document::edit(|l| *l = style)?;
            if let Err(e) = c.save() {
                let _ = Document::edit(|l| *l = previous);
                return Err(e);
            }
            config::tell();
        }
        _ => return Err(io::Error::other(BAD)),
    }
    Ok(())
}

fn load(path: &Path) -> Option<shelldata::Image> {
    let file = path.to_str()?;
    if !matches!(path.extension()?.to_str()?.to_ascii_lowercase().as_str(), "ico" | "png") || crate::open::far(file) || fs::metadata(path).ok()?.len() > 8 << 20 { return None; }
    crate::person::small_picture(file, 512).ok()
}

pub fn icon(c: &Config, key: &str, name: &str, program: &str) -> Option<shelldata::Image> {
    if let Some(img) = c.replacements.get(key).and_then(|p| load(Path::new(p))) { return Some(img); }
    if c.pack.is_empty() { return None; }
    for stem in [Some(name), Path::new(program).file_stem().and_then(|n| n.to_str())].into_iter().flatten() {
        if stem.contains(['\\', '/', ':']) { continue; }
        for ext in ["png", "ico"] {
            if let Some(img) = load(&Path::new(&c.pack).join(format!("{stem}.{ext}"))) { return Some(img); }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn backup_round_trip_and_local_options() {
        let c = Config { edge: 2, replay: true, compact: true, ..Config::default() };
        let l = Look { glass: render::glass::recipe::Glass::of(render::glass::recipe::Variant::Clear), ..Look::default() };
        let old = Config { replay: false, ..Config::default() };
        let (got, style) = unpack(&pack(&c, l).unwrap(), &old).unwrap();
        assert!(got.compact && !got.replay);
        assert_eq!((got.edge, style), (2, l));
        assert!(unpack(b"{}", &old).is_err());
    }
}

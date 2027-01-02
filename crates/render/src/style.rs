//! What the user chose about the look, and the file it is kept in. Asked for at every window and in every
//! event, so the answers come from memory; [`refresh`] reads them again.

use crate::glass::recipe::{self, Glass, Variant};
use crate::glass::spring::{self, Feel, Kind};
use serde_json::{Map, Value, json};
use std::ffi::OsStr;
use std::fs::{self, File};
use std::io::{Error, ErrorKind, Read, Result, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU32, Ordering};
use windows::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW};
use windows_core::w;

pub use crate::spoken::LANGUAGES;
use crate::spoken::{like, windows_languages};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Theme {
    Light,
    Dark,
    /// As Windows' own taskbar.
    System,
}

impl Theme {
    /// In the order they are offered in.
    pub const ALL: [Theme; 3] = [Theme::Light, Theme::Dark, Theme::System];

    fn name(self) -> &'static str {
        match self {
            Self::Light => "light",
            Self::Dark => "dark",
            Self::System => "system",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Look {
    pub theme: Theme,
    pub reduce_motion: bool,
    /// Icons do not act under the pointer.
    pub calm_icons: bool,
    /// Everything moves a bit faster.
    pub quick: bool,
    /// The sidebars of our windows take no colour from the wallpaper.
    pub plain_sides: bool,
    pub glass: Glass,
    pub feel: Feel,
    /// One more than its place in [`LANGUAGES`]. 0: that of Windows.
    pub language: u8,
}

impl Default for Look {
    fn default() -> Self {
        Self { theme: Theme::System, reduce_motion: false, calm_icons: false, quick: false, plain_sides: false, glass: Glass::default(), feel: Feel::default(), language: 0 }
    }
}

/// What the file says about the glass. What it does not say is as that kind of glass comes.
fn glass_of(kept: Option<&Value>) -> Glass {
    let Some(kept) = kept.filter(|v| v.is_object()) else { return Glass::default() };
    let variant = Variant::ALL.into_iter().find(|v| kept["variant"] == v.name()).unwrap_or_default();
    let usual = Glass::of(variant);
    let of = |name: &str, steps: f64, usual: u8| kept[name].as_f64().map_or(usual, |v| (v * steps).round().clamp(0.0, 255.0) as u8);
    let tint = kept["tint"].as_str().and_then(|t| u32::from_str_radix(t.strip_prefix('#').filter(|t| t.len() == 6)?, 16).ok());
    Glass {
        variant,
        frost: of("frost", 2.0, usual.frost),
        refraction: of("refraction", 50.0, usual.refraction),
        dispersion: of("dispersion", 50.0, usual.dispersion),
        bezel: of("bezel", 1.0, usual.bezel),
        tint: tint.map_or(usual.tint, |t| [(t >> 16) as u8, (t >> 8) as u8, t as u8]),
        amount: of("tint_amount", 100.0, usual.amount),
    }
    .kept_in()
}

fn glass_json(g: Glass) -> Value {
    let [r, gr, b] = g.tint;
    let of = |v: u8, steps: f64| f64::from(v) / steps;
    json!({ "variant": g.variant.name(), "frost": of(g.frost, 2.0), "refraction": of(g.refraction, 50.0), "dispersion": of(g.dispersion, 50.0), "bezel": g.bezel, "tint": format!("#{r:02x}{gr:02x}{b:02x}"), "tint_amount": of(g.amount, 100.0) })
}

fn feel_of(kept: Option<&Value>) -> Feel {
    let Some(kept) = kept.filter(|v| v.is_object()) else { return Feel::default() };
    let kind = Kind::ALL.into_iter().find(|k| kept["feel"] == k.name()).unwrap_or_default();
    let elasticity = kept["elasticity"].as_f64().map_or(Feel::of(kind).elasticity, |v| (v * 20.0).round().clamp(0.0, f64::from(Feel::MOST)) as u8);
    Feel { kind, elasticity }
}

impl Look {
    pub fn of(kept: &Map<String, Value>) -> Self {
        let theme = kept.get("theme").and_then(Value::as_str);
        let on = |name| kept.get(name).and_then(Value::as_bool).unwrap_or(false);
        Self {
            theme: Theme::ALL.into_iter().find(|t| theme == Some(t.name())).unwrap_or(Theme::System),
            reduce_motion: on("reduce_motion"),
            calm_icons: on("calm_icons"),
            quick: on("quick"),
            plain_sides: on("plain_sides"),
            glass: glass_of(kept.get("glass")),
            feel: feel_of(kept.get("motion")),
            language: kept.get("language").and_then(Value::as_str).and_then(|c| LANGUAGES.iter().position(|l| l.0 == c)).map_or(0, |n| n as u8 + 1),
        }
    }

    /// Leaves alone whatever else is there: older versions kept more.
    pub fn put(self, kept: &mut Map<String, Value>) {
        kept.entry("version").or_insert(3.into());
        kept.insert("theme".into(), self.theme.name().into());
        kept.insert("reduce_motion".into(), self.reduce_motion.into());
        for (name, on) in [("calm_icons", self.calm_icons), ("quick", self.quick), ("plain_sides", self.plain_sides)] {
            if on || kept.contains_key(name) {
                kept.insert(name.into(), on.into());
            }
        }
        match self.language {
            0 => _ = kept.remove("language"),
            n => _ = kept.insert("language".into(), LANGUAGES[n as usize - 1].0.into()),
        }
        if self.glass != Glass::default() || kept.contains_key("glass") {
            kept.insert("glass".into(), glass_json(self.glass));
        }
        if self.feel != Feel::default() || kept.contains_key("motion") {
            kept.insert("motion".into(), json!({ "feel": self.feel.kind.name(), "elasticity": f64::from(self.feel.elasticity) / 20.0 }));
        }
    }
}

/// The look and whether Windows is dark, in one number, so that asking takes no lock. 0: not read yet. The glass and the
/// feel of its springs are kept where they are used.
static KNOWN: AtomicU32 = AtomicU32::new(0);
/// Held while they are read, so that an older reading never replaces a newer one.
static READING: Mutex<()> = Mutex::new(());

const READ: u32 = 1 << 31;
const WINDOWS_DARK: u32 = 1 << 30;
const STILL: u32 = 1 << 29;
const CALM: u32 = 1 << 28;
const QUICK: u32 = 1 << 27;
const PLAIN: u32 = 1 << 26;

fn packed(look: Look, windows_dark: bool) -> u32 {
    let bit = |on: bool, bit: u32| if on { bit } else { 0 };
    READ | bit(windows_dark, WINDOWS_DARK) | bit(look.reduce_motion, STILL) | bit(look.calm_icons, CALM) | bit(look.quick, QUICK) | bit(look.plain_sides, PLAIN) | u32::from(look.language) << 10 | (look.theme as u32) << 8
}

fn unpacked(known: u32) -> (Look, bool) {
    let theme = Theme::ALL[(known >> 8 & 3) as usize];
    (Look { theme, reduce_motion: known & STILL != 0, calm_icons: known & CALM != 0, quick: known & QUICK != 0, plain_sides: known & PLAIN != 0, glass: recipe::chosen(), feel: spring::chosen(), language: (known >> 10 & 0x3f) as u8 }, known & WINDOWS_DARK != 0)
}

fn known() -> (Look, bool) {
    match KNOWN.load(Ordering::Acquire) {
        0 => {
            read_anew(true);
            unpacked(KNOWN.load(Ordering::Acquire))
        }
        known => unpacked(known),
    }
}

fn read_anew(only_first: bool) {
    {
        let _reading = READING.lock().unwrap_or_else(|e| e.into_inner());
        let before = KNOWN.load(Ordering::Acquire);
        if only_first && before != 0 {
            return;
        }
        // A file that cannot be read just now says nothing new.
        let last = if before == 0 { Look::default() } else { unpacked(before).0 };
        let look = path().and_then(|p| read(&p)).map_or(last, |kept| Look::of(&kept));
        recipe::choose(look.glass);
        spring::choose(look.feel);
        KNOWN.store(packed(look, windows_dark()), Ordering::Release);
    }
}

/// Windows without a word about it is dark.
fn windows_dark() -> bool {
    let (mut light, mut size) = (0u32, size_of::<u32>() as u32);
    // SAFETY: the result and its size are locals.
    let _ = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            w!(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize"),
            w!("SystemUsesLightTheme"),
            RRF_RT_REG_DWORD,
            None,
            Some((&raw mut light).cast()),
            Some(&mut size),
        )
    };
    light == 0
}

pub fn look() -> Look {
    known().0
}

/// Whether surfaces are dark now.
pub fn dark() -> bool {
    let (look, windows) = known();
    dark_as(look.theme, windows)
}

fn dark_as(theme: Theme, windows: bool) -> bool {
    match theme {
        Theme::Light => false,
        Theme::Dark => true,
        Theme::System => windows,
    }
}

/// Whether things move. What Windows is told about animations does not count.
pub fn motion() -> bool {
    !look().reduce_motion
}

/// Whether an icon acts out what it stands for when the pointer comes to it.
pub fn icons_act() -> bool {
    !look().calm_icons
}

/// The place in [`LANGUAGES`] of the one that is spoken. `MENISCUS_LANGUAGE` names another, to see how that looks.
pub fn language() -> usize {
    static ASKED: std::sync::OnceLock<Option<usize>> = std::sync::OnceLock::new();
    static WINDOWS: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    if let Some(n) = ASKED.get_or_init(|| std::env::var("MENISCUS_LANGUAGE").ok().and_then(|c| LANGUAGES.iter().position(|l| l.0 == c))) {
        return *n;
    }
    match look().language {
        0 => *WINDOWS.get_or_init(|| windows_languages().iter().find_map(|w| like(w)).unwrap_or(0)),
        n => n as usize - 1,
    }
}

/// How many times as fast as usual everything moves.
pub fn pace() -> f32 {
    if look().quick { 1.4 } else { 1.0 }
}

/// Reads the look and Windows' own again, after either was changed.
pub fn refresh() {
    read_anew(false);
}

/// The file the look is kept in.
pub struct Document;

impl Document {
    /// Changes the look in the file and returns it. [`look`] still answers as before until [`refresh`].
    pub fn edit(change: impl FnOnce(&mut Look)) -> Result<Look> {
        edit(&path()?, change)
    }
}

/// A larger file is none of ours.
const LIMIT: usize = 1 << 20;

fn path() -> Result<PathBuf> {
    let folder = std::env::var_os("LOCALAPPDATA").filter(|f| !f.is_empty()).ok_or(ErrorKind::NotFound)?;
    Ok(Path::new(&folder).join(r"Meniscus\style.json"))
}

/// Nothing where there is no file.
fn read(path: &Path) -> Result<Map<String, Value>> {
    let file = match File::open(path) {
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(Map::new()),
        file => file?,
    };
    let mut text = Vec::new();
    file.take(LIMIT as u64 + 1).read_to_end(&mut text)?;
    if text.len() > LIMIT {
        return Err(Error::new(ErrorKind::InvalidData, "too large"));
    }
    serde_json::from_slice(&text).map_err(|e| Error::new(ErrorKind::InvalidData, e))
}

fn written(kept: &Map<String, Value>) -> Result<Vec<u8>> {
    for form in [serde_json::to_vec_pretty, serde_json::to_vec] {
        let mut text = form(kept)?;
        text.push(b'\n');
        if text.len() <= LIMIT {
            return Ok(text);
        }
    }
    Err(Error::new(ErrorKind::InvalidData, "too large"))
}

/// A name beside the file that nobody else has.
fn beside(path: &Path, ending: &str) -> PathBuf {
    static COUNT: AtomicU32 = AtomicU32::new(0);
    let now = std::time::UNIX_EPOCH.elapsed().map_or(0, |d| d.as_millis());
    let name = path.file_stem().unwrap_or(OsStr::new("style")).to_string_lossy();
    path.with_file_name(format!("{name}.{now}-{}-{}.{ending}", std::process::id(), COUNT.fetch_add(1, Ordering::Relaxed)))
}

/// A file on its way, which goes unless it arrives.
struct Draft(PathBuf);

impl Drop for Draft {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

fn edit(path: &Path, change: impl FnOnce(&mut Look)) -> Result<Look> {
    let (mut kept, valid) = match read(path) {
        Ok(kept) => (kept, true),
        Err(e) if e.kind() == ErrorKind::InvalidData => (Map::new(), false),
        Err(e) => return Err(e),
    };
    let mut look = Look::of(&kept);
    change(&mut look);
    look.put(&mut kept);
    let text = written(&kept)?;
    if let Some(folder) = path.parent() {
        fs::create_dir_all(folder)?;
    }
    let draft = Draft(beside(path, "new"));
    let mut file = File::create_new(&draft.0)?;
    file.write_all(&text)?;
    file.sync_all()?;
    drop(file);
    if !valid {
        // A second name for what nobody can read: it outlives the rename.
        fs::hard_link(path, beside(path, "invalid.json"))?;
    }
    fs::rename(&draft.0, path)?;
    // What was saved is what the file now says.
    Ok(Look::of(&kept))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A folder of its own that goes with the test.
    struct Folder(PathBuf);

    impl Folder {
        fn new() -> Self {
            Self(beside(&std::env::temp_dir().join("meniscus-look"), "test"))
        }

        fn file(&self) -> PathBuf {
            self.0.join("style.json")
        }

        fn with(text: &[u8]) -> Self {
            let folder = Self::new();
            fs::create_dir_all(&folder.0).unwrap();
            fs::write(folder.file(), text).unwrap();
            folder
        }

        fn names(&self) -> Vec<String> {
            fs::read_dir(&self.0).unwrap().map(|f| f.unwrap().file_name().into_string().unwrap()).collect()
        }

        fn look(&self) -> Look {
            Look::of(&read(&self.file()).unwrap())
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn without_a_file_it_goes_as_windows_does() {
        assert_eq!(Folder::new().look(), Look { theme: Theme::System, ..Default::default() });
        assert_eq!(Theme::ALL.map(|t| (dark_as(t, false), dark_as(t, true))), [(false, false), (true, true), (false, true)]);
    }

    #[test]
    fn the_language_of_windows_finds_ours() {
        let of = |w: &str| like(w).map(|n| LANGUAGES[n].0);
        for (windows, ours) in [("en-US", "en"), ("de-AT", "de"), ("zh-CN", "zh-Hans"), ("zh-Hant-HK", "zh-Hant"), ("zh-TW", "zh-Hant"), ("pt-BR", "pt-BR"), ("pt-AO", "pt-PT"), ("nn-NO", "nb"), ("sr-Cyrl-RS", "sr"), ("fil-PH", "fil")] {
            assert_eq!(of(windows), Some(ours));
        }
        assert_eq!(of("mt-MT"), None);
        assert!(LANGUAGES.len() < 63, "they fit in their bits");
    }

    #[test]
    fn every_look_is_read_as_it_was_written() {
        let folder = Folder::new();
        for theme in Theme::ALL {
            for (n, reduce_motion) in [(0, false), (1, true), (2, false), (0, true), (1, false), (2, true)] {
                let glass = Glass { frost: 7, refraction: 3, dispersion: 49, bezel: 9, tint: [1, 160, 255], amount: 33, ..Glass::of(Variant::ALL[n]) };
                let feel = Feel { elasticity: 13, ..Feel::of(Kind::ALL[n]) };
                let new = Look { theme, reduce_motion, calm_icons: n == 0, quick: n > 1, plain_sides: n == 1, glass, feel, language: if n == 0 { 0 } else { LANGUAGES.len() as u8 } };
                assert_eq!(edit(&folder.file(), |l| *l = new).unwrap(), new);
                assert_eq!(folder.look(), new);
                for windows in [false, true] {
                    let (got, dark) = unpacked(packed(new, windows));
                    assert_eq!((Look { glass, feel, ..got }, dark), (new, windows));
                }
            }
        }
        assert_eq!(folder.names(), ["style.json"]);
        assert!(fs::read(folder.file()).unwrap().ends_with(b"}\n"));
    }

    #[test]
    fn nonsense_counts_as_not_said() {
        for text in [r#"{"theme":"sepia","reduce_motion":"yes"}"#, r#"{"glass":70}"#, r##"{"glass":{"variant":"wood","frost":"much","tint":"#12"}}"##, r#"{"motion":"wild"}"#] {
            assert_eq!(Folder::with(text.as_bytes()).look(), Look::default(), "{text}");
        }
    }

    #[test]
    fn what_older_versions_wrote_stays() {
        let old = r#"{"version":2,"extra":true,"reduce_motion":true,"taskbar":{"material":"oled","opacity":30}}"#;
        let folder = Folder::with(old.as_bytes());
        assert_eq!(folder.look(), Look { reduce_motion: true, ..Default::default() });
        edit(&folder.file(), |l| l.theme = Theme::Light).unwrap();
        let mut all: Map<String, Value> = serde_json::from_str(old).unwrap();
        all.insert("theme".into(), "light".into());
        assert_eq!(read(&folder.file()).unwrap(), all);
    }

    #[test]
    fn a_file_nobody_can_read_is_kept_aside() {
        let mut long = b"{}".to_vec();
        long.resize(LIMIT + 1, b' ');
        for text in [b"{malformed".to_vec(), b"[1]".to_vec(), long] {
            let folder = Folder::with(&text);
            assert_eq!(read(&folder.file()).unwrap_err().kind(), ErrorKind::InvalidData);
            edit(&folder.file(), |l| l.theme = Theme::Dark).unwrap();
            assert_eq!(folder.look().theme, Theme::Dark);
            let names = folder.names();
            assert_eq!(names.len(), 2, "{names:?}");
            let aside = names.iter().find(|n| n.ends_with(".invalid.json")).unwrap();
            assert!(fs::read(folder.0.join(aside)).unwrap() == text);
        }
    }

    #[test]
    fn the_first_answer_is_read() {
        assert_eq!(motion(), !look().reduce_motion);
        refresh();
        assert_eq!(dark(), dark_as(look().theme, windows_dark()));
    }

    #[test]
    fn what_is_written_is_not_too_large() {
        let long = |n: usize| Map::from_iter([("a".to_string(), Value::from(vec![1; n]))]);
        // Each number takes a line of its own, or two bytes in the compact form.
        assert!(written(&long(LIMIT / 4)).unwrap().starts_with(b"{\"a\":[1,"));
        assert_eq!(written(&long(LIMIT)).unwrap_err().kind(), ErrorKind::InvalidData);
    }
}

//! Has the Open and Save windows of other programs be Files: for this account, Windows is told that
//! the library beside this program makes them. Off takes away just what was written.

use crate::defaults::{drop_empty, get, set, unset};

const CLASSES: &str = r"Software\Classes";
/// The window to open, and the one to save.
const MADE: [&str; 2] = ["{DC1C5A9C-E88A-4dde-A5A1-60F82A20AEF7}", "{C0B4E2F3-BA21-4773-8DBA-335EC946EB8B}"];
const LIBRARY: &str = "meniscus_dialog.dll";

fn beside() -> Option<std::path::PathBuf> {
    Some(std::env::current_exe().ok()?.with_file_name(LIBRARY))
}

/// Why not, in words for the settings.
pub fn on() -> Result<(), &'static str> {
    let library = beside().filter(|l| l.is_file()).ok_or("meniscus_dialog.dll is not beside Meniscus, so this stays off.")?;
    on_at(CLASSES, &library.to_string_lossy())
}

/// At the start: what Windows was told can be gone or lead to another folder, while the switch still says on.
pub fn mend() {
    let Some(library) = beside().filter(|l| crate::config::Config::load().dialogs && l.is_file()) else { return };
    if !mended(CLASSES, &library.to_string_lossy()) {
        // Another program has them: the switch says so.
        crate::config::Config::change(|c| c.dialogs = false);
        crate::config::tell();
    }
}

fn mended(root: &str, library: &str) -> bool {
    MADE.into_iter().all(|class| get(&key(root, class), "").is_some_and(|is| is.eq_ignore_ascii_case(library))) || on_at(root, library).is_ok()
}

pub fn off() {
    if let Some(library) = beside() {
        off_at(CLASSES, &library.to_string_lossy());
    }
}

fn key(root: &str, class: &str) -> String {
    format!(r"{root}\CLSID\{class}\InProcServer32")
}

fn on_at(root: &str, library: &str) -> Result<(), &'static str> {
    // One of ours from where it was installed before may be written over.
    let another = |class| get(&key(root, class), "").is_some_and(|is| !is.to_lowercase().ends_with(&format!(r"\{LIBRARY}")));
    if MADE.into_iter().any(another) {
        return Err("Another program has these windows already, so this stays off.");
    }
    for class in MADE {
        let at = key(root, class);
        if !(set(&at, "", library) && set(&at, "ThreadingModel", "Apartment")) {
            off_at(root, library);
            return Err("Windows did not take it, so this stays off.");
        }
    }
    Ok(())
}

fn off_at(root: &str, library: &str) {
    for class in MADE {
        let at = key(root, class);
        if get(&at, "").is_some_and(|is| is.eq_ignore_ascii_case(library)) {
            unset(&at, "");
            unset(&at, "ThreadingModel");
            drop_empty(&at);
            drop_empty(&format!(r"{root}\CLSID\{class}"));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A key of this test's own, gone however it ends.
    struct Trial(String);

    impl Drop for Trial {
        fn drop(&mut self) {
            crate::defaults::drop_key(&self.0);
            drop_empty(r"Software\Meniscus");
        }
    }

    #[test]
    fn on_and_off_again() {
        let root = Trial(format!(r"Software\Meniscus\Test-{}", std::process::id()));
        let (root, ours) = (root.0.as_str(), r"C:\Here\meniscus_dialog.dll");
        let [open, save] = MADE.map(|c| key(root, c));
        on_at(root, ours).unwrap();
        for at in [&open, &save] {
            assert_eq!((get(at, "").as_deref(), get(at, "ThreadingModel").as_deref()), (Some(ours), Some("Apartment")));
        }
        off_at(root, r"C:\Elsewhere\meniscus_dialog.dll");
        assert_eq!(get(&open, "").as_deref(), Some(ours));
        off_at(root, ours);
        assert_eq!((get(&open, ""), get(&save, "ThreadingModel")), (None, None));
        // Taken away by another hand, or left over from another folder: it is there again.
        assert!(mended(root, ours));
        unset(&save, "");
        set(&open, "", r"C:\Before\meniscus_dialog.dll");
        assert!(mended(root, ours));
        assert_eq!((get(&open, "").as_deref(), get(&save, "").as_deref()), (Some(ours), Some(ours)));
        off_at(root, ours);
        set(&save, "", r"C:\Other\theirs.dll");
        assert!(on_at(root, ours).is_err() && !mended(root, ours));
        off_at(root, ours);
        assert_eq!((get(&open, ""), get(&save, "").as_deref()), (None, Some(r"C:\Other\theirs.dll")));
    }
}

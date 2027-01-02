//! The desktop in our own design, full size and alive, before it takes over anything: a dock of
//! glass drops, the launcher and the panel of now, Alt+Tab, clipboard history and the settings, over the
//! user's own wallpaper.
//!
//! Nothing of Windows' shell is replaced: while this runs it answers Alt+Tab and Win+V itself, and
//! Windows does again once it ends. `--settings` opens only the settings. `--shots <folder>` draws a
//! few moments of it into picture files without opening a window.
// The settings are one long json!.
#![recursion_limit = "512"]
#![cfg_attr(all(windows, not(test)), windows_subsystem = "windows")]

#[cfg(windows)]
mod actions;
#[cfg(windows)]
mod appear;
#[cfg(windows)]
mod art;
#[cfg(windows)]
mod brought;
mod clips;
#[cfg(windows)]
mod emoji;
#[cfg(windows)]
mod config;
#[cfg(windows)]
mod cpu;
#[cfg(windows)]
mod commands;
#[cfg(windows)]
mod deskmenu;
mod cross;
#[cfg(windows)]
mod menus;
#[cfg(windows)]
mod desks;
#[cfg(windows)]
mod defaults;
#[cfg(windows)]
mod desktop;
#[cfg(windows)]
mod boxes;
mod dialogs;
#[cfg(windows)]
mod dock;
#[cfg(windows)]
mod eye;
#[cfg(windows)]
mod field;
#[cfg(windows)]
mod copier;
mod fileops;
#[cfg(windows)]
mod find;
#[cfg(windows)]
mod frame;
mod ground;

#[cfg(windows)]
mod hud;
#[cfg(windows)]
mod files;
#[cfg(windows)]
mod drop;
#[cfg(windows)]
mod ending;
#[cfg(windows)]
mod face;
#[cfg(windows)]
mod busy;
#[cfg(windows)]
mod bright;
#[cfg(windows)]
mod blink;
#[cfg(windows)]
mod bt;
#[cfg(windows)]
mod float;
#[cfg(windows)]
mod heaps;
#[cfg(windows)]
mod icons;
#[cfg(windows)]
mod icons_kept;
#[cfg(windows)]
mod helper;
#[cfg(windows)]
mod job;
#[cfg(windows)]
mod jump;
mod keys;
/// Memory handed back at rest.
mod lean;
#[cfg(windows)]
mod launcher;
#[cfg(windows)]
mod learned;
#[cfg(windows)]
mod media;
#[cfg(windows)]
mod menu;
mod mic;
#[cfg(windows)]
mod notes;
#[cfg(windows)]
mod notepad;
#[cfg(windows)]
mod month;
#[cfg(windows)]
mod names;
#[cfg(windows)]
mod now;
#[cfg(windows)]
mod ocr;
#[cfg(windows)]
mod open;
mod opens;
/// The user's own picture.
mod person;
#[cfg(windows)]
mod opened;
#[cfg(windows)]
#[cfg(windows)]
mod scene;
#[cfg(windows)]
mod peek;
#[cfg(windows)]
mod photos;
#[cfg(windows)]
mod player;
#[cfg(windows)]
mod quiet;
mod radios;
#[cfg(windows)]
mod chord;
mod replay;
#[cfg(windows)]
mod rates;
#[cfg(windows)]
mod runbox;
#[cfg(windows)]
mod runline;
#[cfg(windows)]
mod settings;
#[cfg(windows)]
mod preferences;
#[cfg(windows)]
mod snap;
/// A window with one thing in it, a picture or a film.
#[cfg(windows)]
mod show;
#[cfg(windows)]
mod shots;
#[cfg(windows)]
mod starting;
#[cfg(windows)]
mod boot;
#[cfg(windows)]
mod snip;
#[cfg(windows)]
mod sound;
#[cfg(windows)]
mod stay;
#[cfg(windows)]
mod switcher;
mod tidy;
/// Icons of apps in one shape.
#[cfg(windows)]
mod tiles;
#[cfg(windows)]
mod tabs;
#[cfg(windows)]
mod tasks;
#[cfg(windows)]
mod uninstall;
#[cfg(windows)]
mod update;
#[cfg(windows)]
mod viewer;
#[cfg(windows)]
mod wifi;
#[cfg(windows)]
mod window;
#[cfg(windows)]
mod signin;
#[cfg(windows)]
mod toast;
#[cfg(windows)]
mod told;
#[cfg(windows)]
mod tray;
mod windows_own;

#[cfg(windows)]
fn main() -> windows_core::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let value = |name: &str| args.iter().position(|a| a == name).and_then(|i| args.get(i + 1));
    // The one thing to be done as administrator: nothing else of this run is started.
    if args.first().is_some_and(|a| a == "--admin") {
        std::process::exit(tasks::serve(&args[1..]));
    }
    if args.first().is_some_and(|a| a == "--preferences") {
        // SAFETY: this short-lived picker owns this thread's apartment until exit.
        unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_APARTMENTTHREADED) }.ok()?;
        preferences::dialog(&args[1..]);
        return Ok(());
    }
    if let Some(what) = value("--read") {
        // SAFETY: the first use of COM on this thread, which ends with the process.
        unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_APARTMENTTHREADED) }.ok()?;
        art::tell(what);
        return Ok(());
    }
    // The switches of Settings, for tests of them.
    if let Some(on) = value("--defaults") {
        config::Config::change(|c| (c.ours, c.ours_text) = (on == "on", on == "on"));
        for side in defaults::Side::ALL {
            if on == "on" { defaults::on(side) } else { defaults::off(side) }
        }
        config::tell();
        return Ok(());
    }
    if let Some(on) = value("--dialogs") {
        let on = on == "on" && dialogs::on().inspect_err(|why| eprintln!("{why}")).is_ok();
        if !on {
            dialogs::off();
        }
        config::Config::change(|c| c.dialogs = on);
        config::tell();
        return Ok(());
    }
    if let Some(on) = value("--start-with-windows") {
        if let Err(e) = stay::start_with_windows(on == "on") {
            eprintln!("{e}");
            std::process::exit(1);
        }
        println!("at sign-in: {}, by a task: {}", stay::starts(), signin::is_on());
        return Ok(());
    }
    // For taking Meniscus off this PC.
    if args.iter().any(|a| a == "--give-back") {
        defaults::Side::ALL.into_iter().for_each(defaults::off);
        dialogs::off();
        tidy::give_back(!args.iter().any(|a| a == "--quiet"));
        // The switches too: with them on, the next start would take folders again.
        config::Config::change(|c| (c.dialogs, c.ours, c.ours_text) = (false, false, false));
        return Ok(());
    }
    if args.iter().any(|a| a == names::WRITE) {
        seek::build(false);
        return Ok(());
    }
    if args.first().is_some_and(|a| [update::CHECK, update::NOW, update::VERIFY].contains(&a.as_str())) {
        std::process::exit(update::run(&args));
    }
    if args.first().is_some_and(|a| a == replay::RUN) {
        return replay::run(value(stay::WITH).and_then(|pid| pid.parse().ok()));
    }
    let dark = value("--theme").map(|t| t != "light");
    if args.iter().any(|a| OTHERS.contains(&a.as_str())) {
        return other(dark, &args, None);
    }
    if args.iter().any(|a| a == "--files" || a == "--select" || a == "--rename") {
        return files::run(dark, &args);
    }
    if !args.is_empty() && !args.iter().any(|a| a == "--stay") {
        boot::smooth();
    }
    if args.iter().any(|a| a == "--pick") {
        return files::pick(dark);
    }
    if let Some(n) = value("--toasts") {
        toast::alone(n.parse().unwrap_or(20));
        return Ok(());
    }
    if args.iter().any(|a| a == "--boxes") {
        boxes::alone();
        return Ok(());
    }
    if args.iter().any(|a| a == "--snip") {
        snip::alone();
        return Ok(());
    }
    let with = value(stay::WITH).and_then(|pid| pid.parse().ok());
    // Started by hand, without a word: the shell itself, unless it runs already.
    if args.is_empty() || args.iter().any(|a| a == "--stay") {
        return stay::run(with);
    }
    let dock_only = args.iter().any(|a| a == "--dock");
    if dock_only {
        stay::log_panics();
        if args.iter().any(|a| a == replay::ALONE) {
            replay::apart();
        }
        if let Some(watchdog) = with {
            stay::guard(watchdog);
        }
    }
    // One it does not know must not start a second shell over the first.
    let known = |n: usize, a: &str| ["--dock", "--shots", "--theme", "--preview", replay::ALONE, stay::WITH].contains(&a) || n > 0 && ["--shots", "--theme", stay::WITH].contains(&args[n - 1].as_str());
    if let Some((_, odd)) = args.iter().enumerate().find(|(n, a)| !known(*n, a)) {
        eprintln!("{odd}?");
        std::process::exit(2);
    }
    match value("--shots") {
        Some(folder) => shots::run(std::path::Path::new(folder), dark.unwrap_or(true)),
        None => window::run(dark, dock_only),
    }
}

#[cfg(not(windows))]
fn main() {}

/// What asks for a window of ours that is none of files.
#[cfg(windows)]
const OTHERS: [&str; 5] = ["--settings", "--note", "--tasks", "--view", "--play"];

/// Opens it, and lives as long as it does. `dev`: the driver of the one that waited, if it had one.
#[cfg(windows)]
fn other(dark: Option<bool>, args: &[String], dev: Option<render::Device>) -> windows_core::Result<()> {
    let value = |name: &str| args.iter().position(|a| a == name).and_then(|i| args.get(i + 1));
    let has = |name: &str| args.iter().any(|a| a == name);
    if has("--settings") {
        return settings::run(dark, value("--settings").cloned(), dev);
    }
    if let Some(at) = args.iter().position(|a| a == "--note") {
        return notepad::run(dark, &args[at + 1..], dev);
    }
    if has("--tasks") {
        return tasks::run(dark, dev);
    }
    drop(dev);
    if let Some(path) = value("--play") {
        return player::run(dark, path);
    }
    match value("--view") {
        Some(path) => viewer::run(dark, path, has("--edit")),
        None => Ok(()),
    }
}

#[cfg(all(test, windows))]
mod measure;

/// Counts what each thread asks of the heap, for measurements.
#[cfg(test)]
pub mod counted {
    use std::alloc::{GlobalAlloc, Layout, System};
    use std::cell::Cell;

    thread_local!(static ASKED: Cell<usize> = const { Cell::new(0) });

    pub struct Counts;

    // SAFETY: the system's heap, with a count beside it.
    unsafe impl GlobalAlloc for Counts {
        unsafe fn alloc(&self, l: Layout) -> *mut u8 {
            let _ = ASKED.try_with(|a| a.set(a.get() + 1));
            // SAFETY: as asked.
            unsafe { System.alloc(l) }
        }
        unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
            // SAFETY: as asked.
            unsafe { System.dealloc(p, l) }
        }
    }

    #[global_allocator]
    static HEAP: Counts = Counts;

    pub fn asked() -> usize {
        ASKED.with(Cell::get)
    }
}

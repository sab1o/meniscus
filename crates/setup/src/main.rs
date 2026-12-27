//! The setup of Meniscus: one file that carries the program, puts it into the user's own folder and starts it. The same
//! file updates it and takes it away again. It needs no administrator and has no questions; dev/install.ps1 does the
//! same for one that was just built.
#![cfg_attr(not(test), windows_subsystem = "windows")]

#[cfg(windows)]
mod dialogs;
#[cfg(windows)]
mod listed;
#[cfg(windows)]
mod running;
#[cfg(windows)]
mod says;
#[cfg(windows)]
#[path = "../../render/src/spoken.rs"]
mod spoken;
#[cfg(windows)]
mod swap;

include!(concat!(env!("OUT_DIR"), "/payload.rs"));

#[cfg(windows)]
fn main() {
    std::process::exit(setup::run(&std::env::args().skip(1).collect::<Vec<_>>()));
}

#[cfg(not(windows))]
fn main() {}

#[cfg(windows)]
mod setup {
    use super::{PACKED, PAYLOAD};
    use super::{listed, running, says, swap};
    use std::path::{Path, PathBuf};
    use std::time::Duration;
    use swap::Swap;
    use windows::Win32::Foundation::{WAIT_ABANDONED, WAIT_OBJECT_0};
    use windows::Win32::System::LibraryLoader::{GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW, SetDefaultDllDirectories};
    use windows::Win32::System::Threading::{CreateMutexW, WaitForSingleObject};
    use windows::Win32::UI::WindowsAndMessaging::{MB_ICONERROR, MB_OK, MB_RIGHT, MB_RTLREADING, MB_SETFOREGROUND, MessageBoxW};
    use windows_core::{HSTRING, s, w};

    const EXE: &str = "Meniscus.exe";
    const DLL: &str = "meniscus_dialog.dll";
    /// This file, kept beside the program: Windows' list of apps removes Meniscus with it.
    const SETUP: &str = "Meniscus-Setup.exe";
    /// How long an update waits for the dock to be through with what it does.
    const PATIENCE: Duration = Duration::from_secs(10 * 60);

    #[derive(Clone, Copy, PartialEq, Eq, Debug)]
    enum What {
        Install,
        /// Started by Meniscus itself. What the user chose stays as it is.
        Update,
        Remove,
        /// The same from a copy elsewhere, so that this file can go as well.
        RemoveNow,
    }

    /// What Windows packed, unpacked by Windows. None where it is broken.
    fn unpack(packed: &[u8], long: usize) -> Option<Vec<u8>> {
        use std::{ffi::c_void, mem::transmute, ptr};
        type Create = unsafe extern "system" fn(u32, *const c_void, *mut *mut c_void) -> i32;
        type Decompress = unsafe extern "system" fn(*mut c_void, *const u8, usize, *mut u8, usize, *mut usize) -> i32;
        type Close = unsafe extern "system" fn(*mut c_void) -> i32;
        const LZMS: u32 = 5;
        let (mut with, mut came, mut out) = (ptr::null_mut(), 0, vec![0; long]);
        // SAFETY: the functions as Windows declares them, and buffers of the lengths told. The library is loaded only
        // now and from Windows' own folder, never from the one this was downloaded to.
        let done = unsafe {
            let from = LoadLibraryExW(w!("cabinet.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32).ok()?;
            let create = transmute::<_, Create>(GetProcAddress(from, s!("CreateDecompressor"))?);
            let decompress = transmute::<_, Decompress>(GetProcAddress(from, s!("Decompress"))?);
            let close = transmute::<_, Close>(GetProcAddress(from, s!("CloseDecompressor"))?);
            if create(LZMS, ptr::null(), &mut with) == 0 {
                return None;
            }
            let done = decompress(with, packed.as_ptr(), packed.len(), out.as_mut_ptr(), long, &mut came);
            close(with);
            done
        };
        (done != 0 && came == long).then_some(out)
    }

    /// What the setup carries, as it is installed, each file with its sum checked.
    fn unpacked(files: &[(&'static str, usize, u32)], packed: &[u8]) -> Result<Vec<(&'static str, Vec<u8>)>, String> {
        if files.is_empty() {
            return Ok(Vec::new());
        }
        let broken = "This setup is damaged. Get it again from where you found it.";
        let mut all = unpack(packed, files.iter().map(|f| f.1).sum()).ok_or(broken)?;
        files
            .iter()
            .map(|&(name, size, sum)| {
                let rest = all.split_off(size);
                let bytes = std::mem::replace(&mut all, rest);
                let mut is = flate2::Crc::new();
                is.update(&bytes);
                if is.sum() == sum { Ok((name, bytes)) } else { Err(broken.into()) }
            })
            .collect()
    }

    /// The PC, or two folders of a test in its place: then nothing is closed or started, and Windows is told nothing.
    struct Pc {
        to: PathBuf,
        /// Where Meniscus keeps its settings.
        home: PathBuf,
        real: bool,
    }

    #[derive(Debug, PartialEq)]
    struct Asked {
        what: What,
        /// Nobody waits for it: errors go to the log alone.
        quiet: bool,
        /// Nobody asked for it: only while nobody is there.
        away: bool,
        test: Option<(PathBuf, PathBuf)>,
    }

    impl Asked {
        /// None for what it does not know: that must not install anything.
        fn of(args: &[String]) -> Option<Self> {
            let mut out = Self { what: What::Install, quiet: false, away: false, test: None };
            let (mut hand, mut all) = (false, args.iter());
            while let Some(a) = all.next() {
                match a.as_str() {
                    "--update" => (out.what, out.quiet) = (What::Update, true),
                    "--away" => out.away = true,
                    "--by-hand" => hand = true,
                    "--remove" => out.what = What::Remove,
                    "--remove-now" => out.what = What::RemoveNow,
                    "--quiet" => out.quiet = true,
                    "--test" => out.test = Some((all.next()?.into(), all.next()?.into())),
                    _ => return None,
                }
            }
            out.quiet &= !hand;
            Some(out)
        }
    }

    pub fn run(args: &[String]) -> i32 {
        // SAFETY: before anything else is loaded: libraries come from Windows' own folder, not from beside a download.
        let _ = unsafe { SetDefaultDllDirectories(LOAD_LIBRARY_SEARCH_SYSTEM32) };
        let Some(asked) = Asked::of(args) else { return 2 };
        let done = Pc::of(asked.test.clone()).and_then(|pc| {
            // One at a time. A second one has nothing left to do, but the copy that goes on waits for the one before it.
            if pc.real && !alone(if asked.what == What::RemoveNow { 30_000 } else { 0 }) {
                return Ok(());
            }
            let done = match asked.what {
                What::Install | What::Update => {
                    let own = std::env::current_exe().and_then(std::fs::read).map_err(|e| format!("The setup could not read itself: {e}"))?;
                    // Before anything is touched: a setup that came broken says so and changes nothing.
                    let files = unpacked(PAYLOAD, PACKED)?;
                    let files: Vec<_> = files.iter().map(|(name, bytes)| (*name, &bytes[..])).collect();
                    pc.install(&files, &own, asked.what == What::Update, asked.away)
                }
                What::Remove => pc.moves_away(asked.quiet).unwrap_or_else(|| pc.remove(asked.quiet)),
                What::RemoveNow => pc.remove(asked.quiet),
            };
            pc.note(asked.what, &done);
            done
        });
        let Err(why) = done else { return 0 };
        if !asked.quiet && asked.test.is_none() {
            let title = if matches!(asked.what, What::Remove | What::RemoveNow) { "Meniscus was not removed" } else { "Meniscus was not installed" };
            let tongue = says::tongue(Pc::of(None).ok().map(|pc| pc.home).as_deref());
            let [why, title] = [&why, title].map(|s| HSTRING::from(says::say(s, tongue)));
            let mut how = MB_OK | MB_ICONERROR | MB_SETFOREGROUND;
            if says::from_the_right(tongue) {
                how |= MB_RIGHT | MB_RTLREADING;
            }
            // SAFETY: strings that live through the call.
            unsafe { MessageBoxW(None, &why, &title, how) };
        }
        1
    }

    fn alone(ms: u32) -> bool {
        // SAFETY: a mutex that lives as long as this program.
        unsafe { CreateMutexW(None, false, w!("Local\\meniscus.setup")).is_ok_and(|m| [WAIT_OBJECT_0, WAIT_ABANDONED].contains(&WaitForSingleObject(m, ms))) }
    }

    impl Pc {
        fn of(test: Option<(PathBuf, PathBuf)>) -> Result<Self, String> {
            if let Some((to, home)) = test {
                return Ok(Self { to, home: home.join("Meniscus"), real: false });
            }
            let of = |name: &str| std::env::var_os(name).filter(|v| Path::new(v).is_absolute()).map(PathBuf::from).ok_or_else(|| format!("Windows does not say where {name} is."));
            Ok(Self { to: of("USERPROFILE")?.join("Meniscus"), home: of("LOCALAPPDATA")?.join("Meniscus"), real: true })
        }

        fn exe(&self) -> PathBuf {
            self.to.join(EXE)
        }

        /// One line in the log of Meniscus.
        fn note(&self, what: What, done: &Result<(), String>) {
            use std::io::Write;
            let _ = std::fs::create_dir_all(&self.home);
            if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(self.home.join("meniscus.log")) {
                let secs = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
                let _ = writeln!(f, "{secs} setup {} {what:?}: {}", env!("CARGO_PKG_VERSION"), done.as_ref().map_or_else(|e| e.replace('\n', " "), |()| "done".into()));
            }
        }

        /// Restart the previous copy only when rollback completed.
        fn install(&self, payload: &[(&str, &[u8])], own: &[u8], update: bool, away: bool) -> Result<(), String> {
            if payload.is_empty() {
                return Err("There is nothing in this setup. Get it again from where you found it.".into());
            }
            let first = !self.exe().exists();
            let mut files = payload.to_vec();
            files.push((SETUP, own));
            // Written before anything is closed.
            let mut swap = Swap::new(&self.to, &files)?;
            if self.real {
                if away && !running::alone() {
                    self.untried();
                    return Err("Somebody is there. It waits.".into());
                }
                if !running::free(PATIENCE) {
                    self.untried();
                    return Err("Meniscus is busy with files. Try again when that is done.".into());
                }
                running::end(&self.exe(), away).inspect_err(|_| {
                    // Not the fault of this version.
                    if running::open() {
                        self.untried();
                    }
                    self.again(first);
                })?;
            }
            let entry = listed::in_start_menu().filter(|_| self.real);
            let done = swap.put().and_then(|()| {
                if !self.real {
                    return Ok(());
                }
                // An update leaves alone one that was deleted.
                if let Some(entry) = entry.as_ref().filter(|_| !update) {
                    let _ = listed::shortcut(entry, &self.exe());
                }
                running::start(&self.exe(), entry.as_deref())?;
                if running::stands() { Ok(()) } else { Err("The new Meniscus did not start.".into()) }
            });
            if let Err(why) = done {
                if self.real {
                    running::stop(&self.exe());
                }
                let back = swap.back();
                drop(swap);
                if let Some(entry) = entry.filter(|_| first) {
                    let _ = std::fs::remove_file(entry);
                }
                if back.is_ok() {
                    self.again(first);
                }
                return Err(match back {
                    Ok(()) if first => why,
                    Ok(()) => format!("{why} The one you had is back."),
                    Err(e) => format!("{why}\n{e}"),
                });
            }
            swap.done();
            if self.real {
                // Later it is the user's choice, in Settings.
                if first {
                    running::asks(&self.exe(), &["--start-with-windows", "on"]);
                    running::welcome(&self.exe());
                }
                let bytes = files.iter().map(|f| f.1.len() as u64).sum();
                listed::list(&listed::entry(&self.to, &self.to.join(SETUP), bytes));
            }
            Ok(())
        }

        /// Nothing was changed: Meniscus may try this version again by itself.
        fn untried(&self) {
            let _ = std::fs::remove_file(self.home.join("update.tried"));
        }

        /// Starts the one that was there.
        fn again(&self, first: bool) {
            if self.real && !first && self.exe().exists() {
                let _ = running::start(&self.exe(), listed::in_start_menu().as_deref());
            }
        }

        /// A program cannot delete its own file: a copy in the folder for temporary files goes on. None where this is
        /// no file of the folder that goes.
        fn moves_away(&self, quiet: bool) -> Option<Result<(), String>> {
            let own = std::env::current_exe().ok()?;
            if !own.parent()?.to_string_lossy().eq_ignore_ascii_case(&self.to.to_string_lossy()) {
                return None;
            }
            let copy = std::env::temp_dir().join("Meniscus-Remove.exe");
            let mut c = std::process::Command::new(&copy);
            c.arg("--remove-now").current_dir(std::env::temp_dir());
            if quiet {
                c.arg("--quiet");
            }
            if !self.real {
                c.arg("--test").arg(&self.to).arg(self.home.parent()?);
            }
            Some(std::fs::copy(&own, &copy).and_then(|_| c.spawn()).map(drop).map_err(|e| format!("The setup could not go on: {e}")))
        }

        /// Settings and files stay.
        fn remove(&self, quiet: bool) -> Result<(), String> {
            let exe = self.exe();
            if self.real {
                if !running::free(PATIENCE) {
                    return Err("Meniscus is busy with files. Try again when that is done.".into());
                }
                running::end(&exe, false).inspect_err(|_| self.again(false))?;
                if exe.exists() {
                    // Folders, archives and text go back to the programs they had, Open and Save windows to Windows.
                    running::asks(&exe, &["--start-with-windows", "off"]);
                    // What was turned off in Windows as well, which it asks about: nobody answers a quiet one.
                    running::asks_for(&exe, if quiet { &["--give-back", "--quiet"] } else { &["--give-back"] }, Duration::from_secs(150));
                }
                // The EXE may already have been removed, or --give-back may have failed.
                super::dialogs::detach(&self.to.join(DLL))?;
                for link in [listed::in_start_menu(), listed::at_startup()].into_iter().flatten() {
                    let _ = std::fs::remove_file(link);
                }
            }
            // The setup that started this one may take a moment to end.
            let setup = self.to.join(SETUP);
            for _ in 0..40 {
                if !setup.exists() || std::fs::remove_file(&setup).is_ok() {
                    break;
                }
                std::thread::sleep(Duration::from_millis(250));
            }
            swap::remove(&exe)?;
            swap::remove(&self.to.join(DLL))?;
            let _ = swap::remove(&setup);
            let texts = self.to.join("licenses");
            for (name, ..) in PAYLOAD.iter().filter(|p| p.0.starts_with("licenses")) {
                let _ = std::fs::remove_file(self.to.join(name));
            }
            // What the user put there keeps its folder.
            let _ = std::fs::remove_dir(texts);
            let _ = std::fs::remove_dir(&self.to);
            // What it can make again by itself.
            for name in ["names", "first", "update", "update.json", "update.tried"] {
                let at = self.home.join(name);
                let _ = if at.is_dir() { std::fs::remove_dir_all(at) } else { std::fs::remove_file(at) };
            }
            if self.real {
                listed::unlist();
            }
            Ok(())
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use crate::swap::tests::{Trial, all, used};
        use std::fs;

        const PARTS: [(&str, &[u8]); 3] = [(EXE, b"program 2"), (DLL, b"library 2"), (r"licenses\rust.txt", b"words")];

        fn pc(t: &Trial) -> Pc {
            Pc::of(Some((t.0.join("Meniscus"), t.0.join("Local")))).unwrap()
        }

        fn args(line: &str) -> Vec<String> {
            line.split_whitespace().map(Into::into).collect()
        }

        #[test]
        fn what_is_asked_for() {
            let is = |line: &str| Asked::of(&args(line)).map(|a| (a.what, a.quiet));
            assert_eq!(is(""), Some((What::Install, false)));
            assert_eq!(is("--update"), Some((What::Update, true)));
            assert_eq!(is("--update --by-hand"), Some((What::Update, false)), "somebody waits: errors are shown");
            assert!(Asked::of(&args("--update --away")).is_some_and(|a| a.away && a.quiet) && Asked::of(&args("--update")).is_some_and(|a| !a.away));
            assert_eq!(is("--remove --quiet"), Some((What::Remove, true)));
            assert_eq!(is("--remove-now"), Some((What::RemoveNow, false)));
            for odd in ["/S", "--help", "--test a", "C:\\file"] {
                assert_eq!(is(odd), None, "{odd}");
            }
            assert_eq!(run(&args("--what")), 2);
        }

        #[test]
        fn it_is_installed_updated_and_removed() {
            let t = Trial::new("whole");
            let pc = pc(&t);
            pc.install(&PARTS, b"setup 2", false, false).unwrap();
            let want = |of: &[(&str, &str)]| of.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect::<Vec<_>>();
            assert_eq!(all(&pc.to), want(&[(SETUP, "setup 2"), (EXE, "program 2"), (r"licenses\rust.txt", "words"), (DLL, "library 2")]));

            // An update, with the library in use by another program and settings that stay.
            fs::create_dir_all(pc.home.join("names")).unwrap();
            fs::write(pc.home.join("meniscus.json"), "{}").unwrap();
            fs::write(pc.home.join("update.json"), "{}").unwrap();
            let hold = used(&pc.to.join(DLL));
            pc.install(&[(EXE, b"program 3"), (DLL, b"library 3")], b"setup 3", true, true).unwrap();
            assert_eq!(fs::read(pc.exe()).unwrap(), b"program 3");
            assert_eq!(fs::read(pc.to.join(DLL)).unwrap(), b"library 3");
            drop(hold);

            pc.remove(true).unwrap();
            // Without a payload of its own a test build does not know the names of the licences.
            let _ = fs::remove_dir_all(pc.to.join("licenses"));
            let _ = fs::remove_dir(&pc.to);
            assert!(!pc.to.exists());
            assert_eq!(all(&pc.home), want(&[("meniscus.json", "{}")]));
            pc.remove(true).unwrap();
        }

        #[test]
        fn one_that_fails_leaves_the_old_one() {
            let t = Trial::new("fails");
            let pc = pc(&t);
            assert!(pc.install(&[], b"setup", false, false).is_err());
            assert!(!pc.to.exists(), "an empty one touches nothing");
            pc.install(&PARTS, b"setup 2", false, false).unwrap();
            let before = all(&pc.to);
            // A folder in the place of the last file: the others were in place by then.
            fs::remove_file(pc.to.join(SETUP)).unwrap();
            fs::create_dir_all(pc.to.join(SETUP).join("x")).unwrap();
            let hold = fs::File::create(pc.to.join(SETUP).join("x").join("y")).unwrap();
            let done = pc.install(&[(EXE, b"program 3"), (DLL, b"library 3")], b"setup 3", true, false);
            assert!(done.unwrap_err().contains("The one you had is back."));
            drop(hold);
            fs::remove_dir_all(pc.to.join(SETUP)).unwrap();
            fs::write(pc.to.join(SETUP), "setup 2").unwrap();
            assert_eq!(all(&pc.to), before);
        }

        /// With what a release carries: MENISCUS_PAYLOAD was set when this was built.
        #[test]
        fn it_carries_all_or_nothing() {
            let files = unpacked(PAYLOAD, PACKED).unwrap();
            let has = |name: &str| files.iter().any(|p| p.0 == name && p.1.starts_with(b"MZ"));
            assert!(files.is_empty() || has(EXE) && has(DLL));
        }

        #[test]
        fn a_broken_one_is_not_unpacked() {
            // 18,000 bytes, as the build packs them.
            let what = b"what is installed ".repeat(1000);
            let packed = include_bytes!(concat!(env!("OUT_DIR"), "/sample.lzms"));
            let mut sum = flate2::Crc::new();
            sum.update(&what);
            let sum = sum.sum();
            assert_eq!(unpacked(&[("a", what.len(), sum)], packed).unwrap(), [("a", what.clone())]);
            let two = [&what[..700], &what[700..]].map(|p| {
                let mut s = flate2::Crc::new();
                s.update(p);
                s.sum()
            });
            assert_eq!(unpacked(&[("a", 700, two[0]), ("b", 17_300, two[1])], packed).unwrap()[1].1, what[700..]);
            assert!(unpacked(&[("a", what.len() + 1, sum)], packed).is_err());
            assert!(unpacked(&[("a", what.len(), sum ^ 1)], packed).is_err());
            assert!(unpacked(&[("a", what.len(), sum)], &packed[..packed.len() - 6]).is_err());
        }
    }
}

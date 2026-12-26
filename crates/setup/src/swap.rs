//! Puts new files in the place of old ones, all of them or none: the new ones are written beside the old ones first,
//! then they change names. Until [`Swap::done`] the old ones lie there still, and [`Swap::back`] has them again.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// A program that just ended may hold its file for a moment.
const TRIES: u32 = if cfg!(test) { 2 } else { 40 };
const PAUSE: Duration = Duration::from_millis(250);

pub struct Swap {
    /// Where each belongs.
    all: Vec<PathBuf>,
    /// Those that are in place, and what was there before.
    put: Vec<(PathBuf, Option<PathBuf>)>,
    /// Folders made for them.
    made: Vec<PathBuf>,
    kept: bool,
}

fn with(path: &Path, end: &str) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(end);
    name.into()
}

/// A free name for one that has to make way.
fn away(path: &Path) -> PathBuf {
    (1..).map(|n| with(path, &format!(".old-{n}"))).find(|p| !p.exists()).unwrap_or_else(|| with(path, ".old"))
}

/// Deletes what made way for `path` earlier and was still in use then.
pub fn sweep(path: &Path) {
    let (Some(dir), Some(name)) = (path.parent(), path.file_name()) else { return };
    let old = format!("{}.old-", name.to_string_lossy());
    for e in fs::read_dir(dir).into_iter().flatten().flatten() {
        if e.file_name().to_string_lossy().strip_prefix(&old).is_some_and(|n| n.parse::<u32>().is_ok()) {
            let _ = fs::remove_file(e.path());
        }
    }
}

/// Deletes a file, or has it make way where other programs hold it: the library for Open and Save windows stays in
/// them until they end.
pub fn remove(path: &Path) -> Result<(), String> {
    sweep(path);
    clear(path)
}

/// The same, and leaves what made way before.
fn clear(path: &Path) -> Result<(), String> {
    if !path.exists() || fs::remove_file(path).is_ok() {
        return Ok(());
    }
    fs::rename(path, away(path)).map_err(|e| says(path, &e))
}

fn says(path: &Path, e: &std::io::Error) -> String {
    format!("{} could not be written: {e}", path.display())
}

impl Swap {
    /// Writes the new ones beside the old ones. Nothing that is in use is touched, and a full disk is noticed here.
    pub fn new(to: &Path, files: &[(&str, &[u8])]) -> Result<Self, String> {
        let mut s = Self { all: Vec::new(), put: Vec::new(), made: Vec::new(), kept: false };
        for (name, bytes) in files {
            let at = to.join(name);
            let dir = at.parent().unwrap_or(to);
            let missing: Vec<_> = dir.ancestors().take_while(|d| !d.exists()).map(Path::to_path_buf).collect();
            fs::create_dir_all(dir).map_err(|e| says(dir, &e))?;
            s.made.extend(missing.into_iter().rev());
            s.all.push(at.clone());
            let new = with(&at, ".new");
            fs::File::create(&new).and_then(|mut f| f.write_all(bytes).and_then(|()| f.sync_all())).map_err(|e| says(&new, &e))?;
        }
        Ok(s)
    }

    /// Has the new ones take the names of the old ones. After an error [`Self::back`] is due.
    pub fn put(&mut self) -> Result<(), String> {
        for at in &self.all {
            sweep(at);
            let old = at.exists().then(|| away(at));
            let mut n = 1;
            while let Some(old) = &old
                && fs::rename(at, old).is_err()
            {
                if n >= TRIES {
                    return Err(format!("{} is in use.", at.display()));
                }
                n += 1;
                std::thread::sleep(PAUSE);
            }
            self.put.push((at.clone(), old));
            fs::rename(with(at, ".new"), at).map_err(|e| says(at, &e))?;
        }
        Ok(())
    }

    /// The old ones again, as far as anything was changed.
    pub fn back(&mut self) -> Result<(), String> {
        let mut done = Ok(());
        while let Some((at, old)) = self.put.pop() {
            let gone = clear(&at);
            let there = old.map_or(Ok(()), |o| fs::rename(o, &at).map_err(|e| says(&at, &e)));
            done = done.and(gone).and(there);
        }
        done
    }

    /// The new ones stay, and the old ones go. One in use still is deleted next time.
    pub fn done(mut self) {
        self.kept = true;
        for old in self.put.iter().filter_map(|p| p.1.as_ref()) {
            let _ = fs::remove_file(old);
        }
    }
}

impl Drop for Swap {
    fn drop(&mut self) {
        if self.kept {
            return;
        }
        let _ = self.back();
        for at in &self.all {
            let _ = fs::remove_file(with(at, ".new"));
        }
        // Those that are empty.
        for dir in self.made.iter().rev() {
            let _ = fs::remove_dir(dir);
        }
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use std::os::windows::fs::OpenOptionsExt;

    /// A folder of this test alone, gone however it ends.
    pub struct Trial(pub PathBuf);

    impl Trial {
        pub fn new(name: &str) -> Self {
            let at = std::env::temp_dir().join(format!("meniscus-setup-{name}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&at);
            fs::create_dir_all(&at).unwrap();
            Self(at)
        }
    }

    impl Drop for Trial {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    /// All files below, with what they hold.
    pub fn all(dir: &Path) -> Vec<(String, String)> {
        let mut out = Vec::new();
        let mut todo = vec![dir.to_path_buf()];
        while let Some(d) = todo.pop() {
            for e in fs::read_dir(d).unwrap().flatten() {
                if e.path().is_dir() {
                    todo.push(e.path());
                } else {
                    out.push((e.path().strip_prefix(dir).unwrap().to_string_lossy().into_owned(), String::from_utf8_lossy(&fs::read(e.path()).unwrap()).into_owned()));
                }
            }
        }
        out.sort();
        out
    }

    /// Open as a program or library in use is: it can be renamed, not deleted or written.
    pub fn used(path: &Path) -> fs::File {
        fs::OpenOptions::new().read(true).share_mode(1 | 4).open(path).unwrap()
    }

    const OLD: [(&str, &[u8]); 3] = [("a.exe", b"old a"), ("b.dll", b"old b"), (r"licenses\c.txt", b"old c")];
    const NEW: [(&str, &[u8]); 3] = [("a.exe", b"new a"), ("b.dll", b"new b"), (r"licenses\c.txt", b"new c")];

    fn is(of: &[(&str, &[u8])]) -> Vec<(String, String)> {
        let mut v: Vec<_> = of.iter().map(|(n, b)| (n.to_string(), String::from_utf8_lossy(b).into_owned())).collect();
        v.sort();
        v
    }

    fn installed(to: &Path, files: &[(&str, &[u8])]) {
        let mut s = Swap::new(to, files).unwrap();
        s.put().unwrap();
        s.done();
    }

    #[test]
    fn new_files_take_the_place_of_old_ones() {
        let t = Trial::new("swap");
        let to = t.0.join("x").join("Meniscus");
        installed(&to, &OLD);
        assert_eq!(all(&to), is(&OLD));
        fs::write(to.join("mine.txt"), "kept").unwrap();
        installed(&to, &NEW);
        let mut want = is(&NEW);
        want.push(("mine.txt".into(), "kept".into()));
        want.sort();
        assert_eq!(all(&to), want);
    }

    #[test]
    fn until_it_is_done_all_can_be_as_before() {
        let t = Trial::new("back");
        let to = t.0.join("Meniscus");
        // Where nothing was, nothing is left, its folders included.
        let mut s = Swap::new(&to, &NEW).unwrap();
        s.put().unwrap();
        assert_eq!(all(&to), is(&NEW));
        drop(s);
        assert!(!to.exists() && t.0.exists());

        installed(&to, &OLD);
        drop(Swap::new(&to, &NEW).unwrap());
        assert_eq!(all(&to), is(&OLD), "only written beside them");
        let mut s = Swap::new(&to, &NEW).unwrap();
        s.put().unwrap();
        s.back().unwrap();
        drop(s);
        assert_eq!(all(&to), is(&OLD));
    }

    #[test]
    fn one_that_cannot_be_replaced_leaves_all_as_they_were() {
        let t = Trial::new("held");
        let to = t.0.join("Meniscus");
        installed(&to, &OLD);
        for held in ["a.exe", "b.dll", r"licenses\c.txt"] {
            // Open for reading alone: it cannot even be renamed.
            let hold = fs::OpenOptions::new().read(true).share_mode(1).open(to.join(held)).unwrap();
            let mut s = Swap::new(&to, &NEW).unwrap();
            assert!(s.put().unwrap_err().contains("in use"));
            drop(s);
            drop(hold);
            assert_eq!(all(&to), is(&OLD), "{held}");
        }
    }

    #[test]
    fn a_library_in_use_makes_way_and_goes_the_next_time() {
        let t = Trial::new("used");
        let to = t.0.join("Meniscus");
        installed(&to, &OLD);
        let hold = used(&to.join("b.dll"));
        installed(&to, &NEW);
        // Windows may let go of the name of a file that is open so; a library that is loaded keeps it.
        assert_eq!(fs::read(to.join("b.dll")).unwrap(), b"new b");
        drop(hold);
        fs::write(to.join("b.dll.old-7"), "from before").unwrap();
        fs::write(to.join("b.dll.old-mine"), "not ours").unwrap();
        installed(&to, &NEW);
        let mut want = is(&NEW);
        want.push(("b.dll.old-mine".into(), "not ours".into()));
        want.sort();
        assert_eq!(all(&to), want);
        remove(&to.join("b.dll")).unwrap();
        remove(&to.join("b.dll")).unwrap();
        assert!(!to.join("b.dll").exists());
    }
}

//! What lies in the Recycle Bin, read from the disk as Windows keeps it: every thing thrown away is a
//! `$R…`, and a `$I…` beside it says what it was called, how large it was and when it went.

mod throw;

use super::folder::Row;
pub use throw::throw;
use std::os::windows::fs::MetadataExt;
use std::path::{Path, PathBuf};
use windows::Win32::Storage::FileSystem::{GetLogicalDrives, GetLongPathNameW};
use windows::Win32::UI::Shell::{SHCNE_CREATE, SHCNE_UPDATEDIR, SHCNF_PATHW, SHChangeNotify};
use windows_core::HSTRING;

pub const BIN: &str = crate::art::BIN;

/// The folder of this user on each drive: those of others cannot be read.
pub fn folders() -> Vec<PathBuf> {
    // SAFETY: a plain query.
    let mask = unsafe { GetLogicalDrives() };
    let roots = (0..26u8).filter(|i| mask >> i & 1 != 0).map(|i| format!("{}:\\$Recycle.Bin", char::from(b'A' + i)));
    roots.filter_map(|r| std::fs::read_dir(r).ok()).flat_map(|d| d.flatten()).map(|e| e.path()).filter(|p| std::fs::read_dir(p).is_ok()).collect()
}

/// Where it was, how large it is and when it was thrown away.
fn read(said: &[u8]) -> Option<(String, u64, u64)> {
    let number = |at: usize| Some(u64::from_le_bytes(said.get(at..at + 8)?.try_into().ok()?));
    // Since Windows 10 the length of the name comes first; before, it had a fixed place.
    let name = said.get(if number(0)? >= 2 { 28 } else { 24 }..)?;
    let name: Vec<u16> = name.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).take_while(|c| *c != 0).collect();
    Some((String::from_utf16_lossy(&name), number(8)?, number(16)?)).filter(|(n, ..)| n.len() > 3)
}

/// `$I…` for `$R…`, and the other way round.
fn twin(path: &Path, letter: char) -> Option<PathBuf> {
    let name = path.file_name()?.to_str()?;
    Some(path.with_file_name(format!("${letter}{}", name.strip_prefix("$R").or_else(|| name.strip_prefix("$I"))?)))
}

pub fn list() -> Vec<Row> {
    let mut out = Vec::new();
    for folder in folders() {
        for e in std::fs::read_dir(folder).into_iter().flatten().flatten() {
            let path = e.path();
            if !e.file_name().to_string_lossy().starts_with("$I") {
                continue;
            }
            let Some(there) = twin(&path, 'R') else { continue };
            let Ok(m) = std::fs::symlink_metadata(&there) else { continue };
            let Some((was, size, date)) = std::fs::read(&path).ok().and_then(|b| read(&b)) else { continue };
            let dir = m.file_attributes() & 16 != 0;
            let name = was.rsplit('\\').next().unwrap_or(&was);
            out.push(Row::new(name, &there.to_string_lossy(), dir, size, date));
        }
    }
    out
}

/// Where a thing in the bin was before.
pub fn origin(path: &str) -> Option<String> {
    Some(read(&std::fs::read(twin(Path::new(path), 'I')?).ok()?)?.0)
}

/// A name nothing has yet, beside the wanted one.
fn free(to: &Path) -> PathBuf {
    let (stem, end) = (to.file_stem().unwrap_or_default().to_string_lossy(), to.extension().map(|e| format!(".{}", e.to_string_lossy())).unwrap_or_default());
    std::iter::once(to.to_path_buf()).chain((2..).map(|n| to.with_file_name(format!("{stem} ({n}){end}")))).find(|p| std::fs::symlink_metadata(p).is_err()).unwrap_or_default()
}

/// Puts one back where it was; where something else has its name now, beside it.
fn back(path: &str) -> std::io::Result<()> {
    let gone = || std::io::Error::from(std::io::ErrorKind::NotFound);
    let to = free(Path::new(&origin(path).ok_or_else(gone)?));
    if let Some(dir) = to.parent() {
        std::fs::create_dir_all(dir)?;
    }
    std::fs::rename(path, &to)?;
    let _ = std::fs::remove_file(twin(Path::new(path), 'I').ok_or_else(gone)?);
    // SAFETY: a path that outlives the call.
    unsafe { SHChangeNotify(SHCNE_CREATE, SHCNF_PATHW, Some(HSTRING::from(to.as_path()).as_ptr().cast()), None) };
    Ok(())
}

fn wipe(path: &str) -> std::io::Result<()> {
    let p = Path::new(path);
    // Never anything that does not lie in a bin.
    let said = twin(p, 'I').filter(|i| i.exists()).ok_or(std::io::ErrorKind::NotFound)?;
    let m = std::fs::symlink_metadata(p)?;
    let link = m.file_attributes() & 0x400 != 0;
    match (m.file_attributes() & 16 != 0, link) {
        (true, true) => std::fs::remove_dir(p)?,
        (true, false) => std::fs::remove_dir_all(p)?,
        _ => {
            if m.permissions().readonly() {
                let mut may = m.permissions();
                #[allow(clippy::permissions_set_readonly_false)]
                may.set_readonly(false);
                std::fs::set_permissions(p, may)?;
            }
            std::fs::remove_file(p)?;
        }
    }
    std::fs::remove_file(said)
}

/// The bin has the long names of folders, and a path may have come with short ones, such as `C:\Users\RUNNER~1`.
fn whole(path: &str) -> String {
    let p = Path::new(path);
    let (Some(dir), Some(name)) = (p.parent(), p.file_name()) else { return path.into() };
    let mut out = vec![0u16; 32768];
    // SAFETY: a path that outlives the call, and a buffer with its length.
    let n = unsafe { GetLongPathNameW(&HSTRING::from(dir), Some(&mut out)) } as usize;
    if n == 0 || n > out.len() { path.into() } else { Path::new(&String::from_utf16_lossy(&out[..n])).join(name).to_string_lossy().into_owned() }
}

/// Those that were at these places come back; of several with one place the one thrown away last.
pub fn restore(was: &[String]) -> std::io::Result<()> {
    back_to(&list(), was)
}

fn back_to(all: &[Row], was: &[String]) -> std::io::Result<()> {
    for w in was {
        let long = whole(w);
        let last = all.iter().filter(|r| origin(r.path()).is_some_and(|o| o.eq_ignore_ascii_case(w) || o.eq_ignore_ascii_case(&long))).max_by_key(|r| r.date);
        if let Some(r) = last {
            back(r.path())?;
        }
    }
    Ok(())
}

/// Deletes for good all that lies in it, one after the other, counted for the job of this thread.
/// False when the user ended it.
pub fn empty() -> bool {
    let done = wipe_all(&list());
    changed();
    done
}

fn wipe_all(all: &[Row]) -> bool {
    let job = crate::job::current();
    for (i, r) in all.iter().enumerate() {
        if let Some(j) = &job {
            if j.ended() {
                return false;
            }
            j.plain.store(false, std::sync::atomic::Ordering::Relaxed);
            j.set(i as u64, all.len() as u64);
        }
        // What stays is left for Windows' own emptying.
        let _ = wipe(r.path());
    }
    true
}

/// The bin on the desktop looks full or empty by it.
fn changed() {
    for f in folders() {
        // SAFETY: a path that outlives the call.
        unsafe { SHChangeNotify(SHCNE_UPDATEDIR, SHCNF_PATHW, Some(HSTRING::from(f.as_path()).as_ptr().cast()), None) };
    }
    // Windows passes that on in its own time.
    crate::window::bin_changed();
}

/// Restores them, or deletes them for good. `then`: with whether all of it worked.
pub fn run(paths: Vec<String>, restore: bool, then: impl FnOnce(bool) + Send + 'static) {
    let work = crate::fileops::Work::new();
    std::thread::spawn(move || {
        let _work = work;
        let mut fine = true;
        for p in &paths {
            fine &= if restore { back(p) } else { wipe(p) }.is_ok();
        }
        changed();
        then(fine);
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A bin of one's own making: what was thrown away comes back where it was, or goes for good.
    #[test]
    fn out_of_a_bin_and_gone() {
        let dir = std::env::temp_dir().join(format!("meniscus-thrown-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        // As Windows writes it down, also where the folder for temporary files has a short name.
        let dir = PathBuf::from(whole(&dir.join("x").to_string_lossy())).parent().unwrap().to_path_buf();
        let thrown = |n: &str, date: u64, text: &str| {
            let was = dir.join("was.txt");
            let name: Vec<u16> = was.to_string_lossy().encode_utf16().chain([0]).collect();
            let mut said = 2u64.to_le_bytes().to_vec();
            said.extend(1u64.to_le_bytes());
            said.extend(date.to_le_bytes());
            said.extend((name.len() as u32).to_le_bytes());
            said.extend(name.iter().flat_map(|c| c.to_le_bytes()));
            std::fs::write(dir.join(format!("$I{n}.txt")), said).unwrap();
            std::fs::write(dir.join(format!("$R{n}.txt")), text).unwrap();
            let path = dir.join(format!("$R{n}.txt")).to_string_lossy().into_owned();
            Row::new("was.txt", &path, false, 1, date)
        };
        let all = [thrown("A", 1, "older"), thrown("B", 2, "newer")];
        // Asked for by the short name of its folder, where the drive has such names.
        let mut out = vec![0u16; 1024];
        // SAFETY: a path that outlives the call, and a buffer with its length.
        let n = unsafe { windows::Win32::Storage::FileSystem::GetShortPathNameW(&HSTRING::from(dir.as_path()), Some(&mut out)) } as usize;
        let short = PathBuf::from(String::from_utf16_lossy(&out[..n]));
        println!("{}", short.display());
        back_to(&all, &[short.join("was.txt").to_string_lossy().into_owned()]).unwrap();
        assert_eq!(std::fs::read_to_string(dir.join("was.txt")).unwrap(), "newer");
        assert!(wipe_all(&all[..1]) && std::fs::read_dir(&dir).unwrap().count() == 1);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn what_windows_wrote_is_read() {
        let mut said = 2u64.to_le_bytes().to_vec();
        said.extend(1234u64.to_le_bytes());
        said.extend(99u64.to_le_bytes());
        let name: Vec<u16> = r"C:\a\é.txt".encode_utf16().chain([0]).collect();
        said.extend((name.len() as u32).to_le_bytes());
        said.extend(name.iter().flat_map(|c| c.to_le_bytes()));
        assert_eq!(read(&said), Some((r"C:\a\é.txt".into(), 1234, 99)));
        assert_eq!(read(&said[..20]), None);
        assert_eq!(twin(Path::new(r"C:\$Recycle.Bin\S\$RABC.txt"), 'I').unwrap(), Path::new(r"C:\$Recycle.Bin\S\$IABC.txt"));
        assert_eq!(twin(Path::new(r"C:\a.txt"), 'I'), None);
    }

    /// Made-up things in a folder of their own, laid out as in a bin.
    #[test]
    fn back_and_for_good() {
        let dir = std::env::temp_dir().join(format!("meniscus-bin-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let put = |id: &str, was: &Path| {
            let mut said = 2u64.to_le_bytes().to_vec();
            said.extend([0; 20]);
            said.extend(was.to_string_lossy().encode_utf16().chain([0]).flat_map(u16::to_le_bytes));
            std::fs::write(dir.join(format!("$I{id}.txt")), said).unwrap();
            let there = dir.join(format!("$R{id}.txt"));
            std::fs::write(&there, id).unwrap();
            there.to_string_lossy().into_owned()
        };
        let was = dir.join("deep").join("note.txt");
        for id in ["ONE", "TWO"] {
            back(&put(id, &was)).unwrap();
        }
        assert_eq!(std::fs::read_to_string(&was).unwrap(), "ONE");
        assert_eq!(std::fs::read_to_string(dir.join("deep").join("note (2).txt")).unwrap(), "TWO");
        let three = put("THREE", &was);
        wipe(&three).unwrap();
        assert!(!Path::new(&three).exists() && wipe(&was.to_string_lossy()).is_err() && was.exists());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    #[ignore = "looks into this PC's bin"]
    fn mine() {
        let t = std::time::Instant::now();
        let all = list();
        println!("{} things in {:?}", all.len(), t.elapsed());
    }
}

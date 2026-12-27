//! Into the Recycle Bin without looking at every file. For Windows the bin is a folder on the same drive: the thing is
//! renamed into it, and a note beside it says where it was. Windows visits each file of a folder first, which takes
//! seconds where there are many. Only what is plainly fine is done here; for anything else it says no, and Windows does it.

use super::{read, whole};
use std::ffi::c_void;
use std::io::Write;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use windows::Win32::Foundation::{FreeLibrary, HLOCAL, LocalFree};
use windows::Win32::Security::Authorization::{GetNamedSecurityInfoW, SE_FILE_OBJECT};
use windows::Win32::Security::{IsWellKnownSid, OWNER_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR, PSID, WinBuiltinAdministratorsSid, WinLocalSystemSid};
use windows::Win32::Storage::FileSystem::{GetDriveTypeW, GetVolumeInformationW, GetVolumeNameForVolumeMountPointW, MOVE_FILE_FLAGS, MoveFileExW};
use windows::Win32::System::LibraryLoader::{GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW};
use windows::Win32::System::Registry::*;
use windows::Win32::System::SystemInformation::GetSystemTimeAsFileTime;
use windows::Win32::UI::Shell::{SHCNE_DELETE, SHCNE_RMDIR, SHCNF_PATHW, SHChangeNotify};
use windows_core::{HSTRING, s, w};

/// A link, or something whose contents are in the cloud.
const APART: u32 = 0x400 | 0x1000 | 0x4_0000 | 0x40_0000;
/// With more than this in the bin, adding up what is in it takes longer than it saves.
const MANY: usize = 4000;

fn number(root: HKEY, path: &str, name: &str) -> Option<u32> {
    let (mut out, mut size) = (0u32, 4u32);
    // SAFETY: a number and its size, both of this call.
    let r = unsafe { RegGetValueW(root, &HSTRING::from(path), &HSTRING::from(name), RRF_RT_REG_DWORD, None, Some((&raw mut out).cast()), Some(&mut size)) };
    r.is_ok().then_some(out)
}

/// How much the bin of this drive may hold. None where it is off, or where somebody decided about it for this PC.
fn holds(root: &str) -> Option<u64> {
    const AT: &str = r"Software\Microsoft\Windows\CurrentVersion";
    let ruled = |k| ["NoRecycleFiles", "RecycleBinSize"].iter().any(|n| number(k, &format!(r"{AT}\Policies\Explorer"), n).is_some());
    if ruled(HKEY_CURRENT_USER) || ruled(HKEY_LOCAL_MACHINE) || number(HKEY_CURRENT_USER, &format!(r"{AT}\Explorer\BitBucket"), "UseGlobalSettings") == Some(1) {
        return None;
    }
    let mut name = [0u16; 64];
    // SAFETY: a path, and a buffer that says its length.
    unsafe { GetVolumeNameForVolumeMountPointW(&HSTRING::from(root), &mut name).ok()? };
    let name = String::from_utf16_lossy(&name);
    let id = &name[name.find('{')?..=name.find('}')?];
    let of = format!(r"{AT}\Explorer\BitBucket\Volume\{id}");
    (number(HKEY_CURRENT_USER, &of, "NukeOnDelete")? == 0).then_some(())?;
    Some(u64::from(number(HKEY_CURRENT_USER, &of, "MaxCapacity")?) << 20)
}

/// Whether this folder belongs to the user, or to Windows: on a PC of several people another could have made it.
fn own(bin: &Path, me: &str) -> bool {
    let (mut owner, mut all) = (PSID::default(), PSECURITY_DESCRIPTOR::default());
    // SAFETY: the owner lies in the description, which is freed at the end.
    unsafe {
        if GetNamedSecurityInfoW(&HSTRING::from(bin), SE_FILE_OBJECT, OWNER_SECURITY_INFORMATION, Some(&mut owner), None, None, None, &mut all).is_err() {
            return false;
        }
        let ok = IsWellKnownSid(owner, WinLocalSystemSid).as_bool() || IsWellKnownSid(owner, WinBuiltinAdministratorsSid).as_bool() || crate::person::said(owner).as_deref() == Some(me);
        LocalFree(Some(HLOCAL(all.0)));
        ok
    }
}

/// The user's bin on the drive of this path, and how much it may hold.
fn bin(path: &str) -> Option<(PathBuf, u64)> {
    let root = path.get(..3).filter(|r| r.ends_with(":\\"))?;
    let mut kind = [0u16; 16];
    // SAFETY: a path, and a buffer that says its length.
    let fixed = unsafe { GetDriveTypeW(&HSTRING::from(root)) == 3 && GetVolumeInformationW(&HSTRING::from(root), None, None, None, None, Some(&mut kind)).is_ok() };
    if !fixed || !String::from_utf16_lossy(&kind).starts_with("NTFS\0") {
        return None;
    }
    let me = crate::person::me()?;
    let bin = Path::new(root).join("$Recycle.Bin").join(&me);
    let m = std::fs::symlink_metadata(&bin).ok()?;
    (m.is_dir() && m.file_attributes() & APART == 0 && own(&bin, &me)).then_some(())?;
    Some((bin, holds(root)?))
}

/// Whether a program keeps this folder the same as one in the cloud. It has to hear of it in its own way.
fn synced(dir: &Path) -> bool {
    type Info = unsafe extern "system" fn(*const u16, i32, *mut c_void, u32, *mut u32) -> i32;
    // SAFETY: a library of Windows, asked for by its full place; the function has this shape. The answer fits.
    unsafe {
        let Ok(lib) = LoadLibraryExW(w!("cldapi.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32) else { return false };
        let is = GetProcAddress(lib, s!("CfGetSyncRootInfoByPath")).is_none_or(|f| {
            let ask: Info = std::mem::transmute(f);
            let (mut out, mut got) = ([0u64; 64], 0);
            let name: Vec<u16> = dir.as_os_str().encode_wide().chain([0]).collect();
            ask(name.as_ptr(), 0, out.as_mut_ptr().cast(), size_of_val(&out) as u32, &mut got) >= 0
        });
        let _ = FreeLibrary(lib);
        is
    }
}

/// How large it is with all in it. None with a link in it, something from the cloud, or what cannot be read.
fn weigh(path: &Path) -> Option<u64> {
    let m = std::fs::symlink_metadata(path).ok()?;
    if m.file_attributes() & APART != 0 {
        return None;
    }
    if !m.is_dir() {
        return Some(m.len());
    }
    let (mut all, mut left) = (0u64, vec![path.to_path_buf()]);
    while let Some(dir) = left.pop() {
        for e in std::fs::read_dir(&dir).ok()? {
            let e = e.ok()?;
            let m = e.metadata().ok()?;
            if m.file_attributes() & APART != 0 {
                return None;
            }
            if m.is_dir() { left.push(e.path()) } else { all = all.saturating_add(m.len()) }
        }
    }
    Some(all)
}

/// What lies in the bin already. None where there is too much to look, or a note as older Windows wrote them.
fn used(bin: &Path) -> Option<u64> {
    let (mut all, mut n) = (0u64, 0);
    for e in std::fs::read_dir(bin).ok()? {
        let e = e.ok()?;
        if e.file_name().to_string_lossy().starts_with("$I") {
            n += 1;
            let note = std::fs::read(e.path()).ok()?;
            if n > MANY || note.first() != Some(&2) {
                return None;
            }
            all = all.saturating_add(read(&note).map_or(0, |r| r.1));
        }
    }
    Some(all)
}

/// The note as Windows writes it: which kind, how large, when, and where it was.
fn note(was: &str, size: u64, when: u64) -> Vec<u8> {
    let name: Vec<u16> = was.encode_utf16().chain([0]).collect();
    let mut out = Vec::with_capacity(28 + name.len() * 2);
    for n in [2, size, when] {
        out.extend(n.to_le_bytes());
    }
    out.extend((name.len() as u32).to_le_bytes());
    out.extend(name.iter().flat_map(|c| c.to_le_bytes()));
    out
}

/// Six letters and digits.
fn six(seed: u64) -> String {
    let mut n = seed;
    (0..6)
        .map(|_| {
            let c = (n % 36) as u8;
            n /= 36;
            char::from(if c < 10 { b'0' + c } else { b'A' + c - 10 })
        })
        .collect()
}

/// One thing, renamed into this bin. The note comes first: without its thing it is nothing, the other way round
/// nobody would know where the thing was.
fn one(path: &Path, was: &str, size: u64, bin: &Path) -> std::io::Result<()> {
    use std::hash::{BuildHasher, RandomState};
    // SAFETY: plain numbers.
    let now = unsafe { GetSystemTimeAsFileTime() };
    let when = u64::from(now.dwHighDateTime) << 32 | u64::from(now.dwLowDateTime);
    let end = path.extension().map(|e| format!(".{}", e.to_string_lossy())).unwrap_or_default();
    for _ in 0..8 {
        let id = six(RandomState::new().hash_one(was));
        let (said, there) = (bin.join(format!("$I{id}{end}")), bin.join(format!("$R{id}{end}")));
        if std::fs::symlink_metadata(&there).is_ok() {
            continue;
        }
        let mut f = match std::fs::File::create_new(&said) {
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            f => f?,
        };
        let written = f.write_all(&note(was, size, when));
        drop(f);
        // SAFETY: paths that outlive the call. Neither over something else nor to another drive.
        let went = written.and_then(|()| unsafe { MoveFileExW(&HSTRING::from(path), &HSTRING::from(there.as_path()), MOVE_FILE_FLAGS(0)) }.map_err(Into::into));
        return went.inspect_err(|_| drop(std::fs::remove_file(&said)));
    }
    Err(std::io::ErrorKind::AlreadyExists.into())
}

/// The bin these can go to and how large each of them is, where all of it is plainly fine. Moves nothing.
fn plain(paths: &[String]) -> Option<(PathBuf, Vec<u64>)> {
    let first = paths.first()?;
    let drive = |p: &str| p.get(..3).map(str::to_ascii_uppercase);
    let same = paths.iter().all(|p| drive(p) == drive(first) && p.encode_utf16().count() < 250);
    if !same || !crate::copier::may_wipe(paths) || crate::copier::keeps(paths) {
        return None;
    }
    let (bin, most) = bin(first)?;
    let mut dirs: Vec<&Path> = paths.iter().filter_map(|p| Path::new(p).parent()).collect();
    dirs.sort_unstable();
    dirs.dedup();
    // A folder itself too: it may be the one that is kept the same.
    let inner = paths.iter().map(Path::new).filter(|p| p.is_dir());
    if dirs.into_iter().chain(inner).any(synced) {
        return None;
    }
    // All of it is weighed before the first one goes: together they must fit, or the oldest would have to leave.
    let sizes = paths.iter().map(|p| weigh(Path::new(p))).collect::<Option<Vec<_>>>()?;
    let all = sizes.iter().fold(used(&bin)?, |a, s| a.saturating_add(*s));
    (all <= most).then_some((bin, sizes))
}

/// Throws away what is plainly fine to throw away here, and gives back the rest, which lies where it was.
pub fn throw(paths: &[String]) -> Vec<String> {
    let Some((bin, sizes)) = plain(paths) else { return paths.to_vec() };
    let (next, job) = (AtomicUsize::new(0), crate::job::current());
    let work = || {
        let mut rest = Vec::new();
        loop {
            let i = next.fetch_add(1, Relaxed);
            let Some(path) = paths.get(i) else { return rest };
            let at = Path::new(path);
            let kind = if at.is_dir() { SHCNE_RMDIR } else { SHCNE_DELETE };
            if job.as_ref().is_some_and(|j| j.ended()) || one(at, &whole(path), sizes[i], &bin).is_err() {
                rest.push(path.clone());
                continue;
            }
            // SAFETY: a path that outlives the call.
            unsafe { SHChangeNotify(kind, SHCNF_PATHW, Some(HSTRING::from(path).as_ptr().cast()), None) };
        }
    };
    let rest = std::thread::scope(|s| {
        let others: Vec<_> = (1..if paths.len() < 32 { 1 } else { 8 }).map(|_| s.spawn(work)).collect();
        let mut rest = work();
        rest.extend(others.into_iter().flat_map(|o| o.join().unwrap_or_default()));
        rest
    });
    super::changed();
    rest
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("meniscus-throw-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        PathBuf::from(whole(&d.join("x").to_string_lossy())).parent().unwrap().to_path_buf()
    }

    /// Into a bin of the test's own, and out of it again with what reads Windows' notes.
    #[test]
    fn into_a_bin_and_back() {
        let d = dir("one");
        let (bin, tree) = (d.join("bin"), d.join("a tree.d"));
        std::fs::create_dir_all(&bin).unwrap();
        std::fs::create_dir_all(tree.join("in")).unwrap();
        std::fs::write(tree.join("in").join("caf\u{e9}.txt"), "words").unwrap();
        std::fs::write(tree.join("b"), "1234567").unwrap();
        let size = weigh(&tree).unwrap();
        assert_eq!(size, 12);
        let was = tree.to_string_lossy().into_owned();
        one(&tree, &was, size, &bin).unwrap();
        assert!(!tree.exists());
        assert_eq!(used(&bin), Some(12));
        let names: Vec<String> = std::fs::read_dir(&bin).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
        let r = names.iter().find(|n| n.starts_with("$R")).unwrap();
        assert!(names.len() == 2 && r.len() == 10 && r.ends_with(".d") && names.contains(&r.replacen("$R", "$I", 1)), "{names:?}");
        let there = bin.join(r).to_string_lossy().into_owned();
        assert_eq!(super::super::origin(&there).unwrap(), was);
        super::super::back(&there).unwrap();
        assert_eq!(std::fs::read_to_string(tree.join("in").join("caf\u{e9}.txt")).unwrap(), "words");
        assert_eq!(std::fs::read_dir(&bin).unwrap().count(), 0);
        // In use: it stays, and no note is left of it.
        let held = std::fs::File::open(tree.join("b")).unwrap();
        assert!(one(&tree, &was, size, &bin).is_err());
        assert!(tree.join("b").exists() && std::fs::read_dir(&bin).unwrap().count() == 0);
        drop(held);
        // To a note of an older Windows nothing is added.
        std::fs::write(bin.join("$IOLD"), [1, 0]).unwrap();
        assert_eq!(used(&bin), None);
        std::fs::remove_dir_all(d).unwrap();
    }

    /// Only asked, never done: nothing here is moved.
    #[test]
    fn what_is_not_plain_is_left_for_windows() {
        let d = dir("rest");
        let s = |p: &Path| p.to_string_lossy().into_owned();
        std::fs::create_dir_all(d.join("real")).unwrap();
        std::fs::create_dir_all(d.join("holds")).unwrap();
        // A junction needs no rights.
        let link = d.join("holds").join("link");
        let made = std::process::Command::new("cmd").args(["/c", "mklink", "/J", &s(&link), &s(&d.join("real"))]).output().unwrap();
        assert!(made.status.success());
        assert_eq!(weigh(&d.join("holds")), None);
        let shared = r"\\pc\share\a".to_string();
        for paths in [vec![], vec![s(&d.join("holds"))], vec![shared.clone()], vec![s(&d.join("real")), shared], vec![s(&d.join("not there"))]] {
            assert_eq!(plain(&paths), None, "{paths:?}");
        }
        std::fs::remove_dir(&link).unwrap();
        std::fs::remove_dir_all(d).unwrap();
    }

    /// Of a tree with 20,000 files, into a bin of the test's own.
    #[test]
    #[ignore = "a measurement"]
    fn how_long() {
        let d = dir("many");
        let (bin, tree) = (d.join("bin"), d.join("tree"));
        std::fs::create_dir_all(&bin).unwrap();
        for i in 0..20_000 {
            let at = tree.join((i / 100).to_string());
            if i % 100 == 0 {
                std::fs::create_dir_all(&at).unwrap();
            }
            std::fs::write(at.join(format!("{i}.txt")), "words ".repeat(i % 500)).unwrap();
        }
        println!("done here on this PC: {}", plain(&[tree.to_string_lossy().into_owned()]).is_some());
        for _ in 0..5 {
            let t = std::time::Instant::now();
            let size = weigh(&tree).unwrap();
            let weighed = t.elapsed();
            one(&tree, &tree.to_string_lossy(), size, &bin).unwrap();
            println!("weighed after {weighed:?}, gone after {:?}", t.elapsed());
            let r = std::fs::read_dir(&bin).unwrap().map(|e| e.unwrap().path()).find(|p| p.file_name().unwrap().to_string_lossy().starts_with("$R")).unwrap();
            super::super::back(&r.to_string_lossy()).unwrap();
        }
        std::fs::remove_dir_all(d).unwrap();
    }
}

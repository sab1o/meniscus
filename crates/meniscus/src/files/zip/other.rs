//! Archives of other kinds than ZIP, written with the library Windows itself brings along for them.

use super::*;
use std::ffi::{c_int, c_void};
use std::sync::LazyLock;
use windows::Win32::System::LibraryLoader::{GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW};
use windows_core::s;

type Handle = *mut c_void;
type Does = unsafe extern "C" fn(Handle) -> c_int;

struct Lib {
    new: unsafe extern "C" fn() -> Handle,
    free: Does,
    seven: Does,
    tar: Does,
    gzip: Does,
    open: unsafe extern "C" fn(Handle, *const u16) -> c_int,
    head: unsafe extern "C" fn(Handle, Handle) -> c_int,
    data: unsafe extern "C" fn(Handle, *const u8, usize) -> isize,
    close: Does,
    entry: unsafe extern "C" fn() -> Handle,
    clear: unsafe extern "C" fn(Handle) -> Handle,
    drop: unsafe extern "C" fn(Handle),
    name: unsafe extern "C" fn(Handle, *const u16),
    size: unsafe extern "C" fn(Handle, i64),
    kind: unsafe extern "C" fn(Handle, u32),
    rights: unsafe extern "C" fn(Handle, u16),
    time: unsafe extern "C" fn(Handle, i64, i32),
}

static LIB: LazyLock<Option<Lib>> = LazyLock::new(|| {
    // SAFETY: Windows' own library from its own folder; every name is of a function of this shape
    // in libarchive's public header.
    unsafe {
        let lib = LoadLibraryExW(w!("archiveint.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32).ok()?;
        macro_rules! get {
            ($name:literal) => {
                std::mem::transmute(GetProcAddress(lib, s!($name))?)
            };
        }
        Some(Lib {
            new: get!("archive_write_new"),
            free: get!("archive_write_free"),
            seven: get!("archive_write_set_format_7zip"),
            tar: get!("archive_write_set_format_pax_restricted"),
            gzip: get!("archive_write_add_filter_gzip"),
            open: get!("archive_write_open_filename_w"),
            head: get!("archive_write_header"),
            data: get!("archive_write_data"),
            close: get!("archive_write_close"),
            entry: get!("archive_entry_new"),
            clear: get!("archive_entry_clear"),
            drop: get!("archive_entry_free"),
            name: get!("archive_entry_copy_pathname_w"),
            size: get!("archive_entry_set_size"),
            kind: get!("archive_entry_set_filetype"),
            rights: get!("archive_entry_set_perm"),
            time: get!("archive_entry_set_mtime"),
        })
    }
});

/// The archive being written and the entry that is filled anew for each file.
struct Made(&'static Lib, Handle, Handle);

impl Drop for Made {
    fn drop(&mut self) {
        // SAFETY: both are ours, and used by nobody else.
        unsafe {
            (self.0.drop)(self.2);
            (self.0.free)(self.1);
        }
    }
}

/// Its warnings are no failures.
fn fine(code: c_int) -> Result<()> {
    if code >= -20 { Ok(()) } else { Err(wrong("refused")) }
}

/// Writes them into `to`, one after the other.
pub fn pack(items: &[Item], to: &Path, kind: &str) -> Result<()> {
    let lib = LIB.as_ref().ok_or_else(|| wrong("no library"))?;
    // SAFETY: the handles are ours and given back when `made` goes; every buffer lives through its call.
    unsafe {
        let made = Made(lib, (lib.new)(), (lib.entry)());
        let (at, entry) = (made.1, made.2);
        if at.is_null() || entry.is_null() {
            return Err(wrong("no memory"));
        }
        fine(if kind == "7z" { (lib.seven)(at) } else { (lib.tar)(at) })?;
        if matches!(kind, "gz" | "tgz") {
            fine((lib.gzip)(at))?;
        }
        fine((lib.open)(at, HSTRING::from(to).as_ptr()))?;
        let mut piece = vec![0; 1 << 18];
        for item in items {
            let (name, file) = match item {
                Item::Dir(name, _) => (name, None),
                Item::File(path, name) => (name, Some(File::open(path)?)),
            };
            let (len, when) = match (&file, item) {
                (Some(f), _) => f.metadata().map(|m| (m.len(), m.modified().ok()))?,
                (None, Item::Dir(_, when)) => (0, undos(when.0, when.1)),
                _ => (0, None),
            };
            (lib.clear)(entry);
            (lib.name)(entry, HSTRING::from(name).as_ptr());
            (lib.size)(entry, len as i64);
            (lib.kind)(entry, if file.is_some() { 0o100_000 } else { 0o040_000 });
            (lib.rights)(entry, if file.is_some() { 0o644 } else { 0o755 });
            let when = when.and_then(|t| t.duration_since(SystemTime::UNIX_EPOCH).ok()).unwrap_or_default();
            (lib.time)(entry, when.as_secs() as i64, when.subsec_nanos() as i32);
            fine((lib.head)(at, entry))?;
            // No more of it than was said, should it grow meanwhile.
            let Some(file) = file else { continue };
            let mut from = Counted(file.take(len));
            loop {
                let n = from.read(&mut piece)?;
                if n == 0 {
                    break;
                }
                if (lib.data)(at, piece.as_ptr(), n) < 0 {
                    return Err(wrong("refused"));
                }
            }
        }
        fine((lib.close)(at))
    }
}

//! What went on, line by line, for looking into a fault: only when `MENISCUS_LOG` names a file. Else nothing
//! is written: the disk is not kept busy with it.

use std::io::Write;
use std::path::PathBuf;
use std::sync::OnceLock;

pub fn line(what: &str) {
    static TO: OnceLock<Option<PathBuf>> = OnceLock::new();
    let Some(to) = TO.get_or_init(|| std::env::var_os("MENISCUS_LOG").map(PathBuf::from)) else { return };
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(to) {
        let ms = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis());
        let _ = writeln!(f, "{ms} [{}] {what}", std::process::id());
    }
}

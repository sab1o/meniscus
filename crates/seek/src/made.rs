//! A drive that is made up, for measurements and tests: nothing of this PC is in it.

use crate::base::{self, Base};
use crate::disk::{DIR, Disk, Listing, Mark, Row};
use crate::{Drive, Index};
use std::collections::HashMap;
use std::path::Path;
use std::sync::OnceLock;

/// `all`: each thing as the path below the top of the drive, a folder before what is in it, with whether it
/// is a folder and when it was changed. `home` is the user's folder below the top. The file of names is
/// written to `file`; the drive is as `letter`, one that is here.
pub fn made_up(all: impl Iterator<Item = (String, bool, u32)>, letter: char, home: &str, file: &Path) -> Option<Index> {
    let mut disk = Disk::open(letter)?;
    disk.root = 1;
    let mut ids: HashMap<String, u64> = HashMap::from([(String::new(), 1)]);
    let mut new: HashMap<u64, Listing> = HashMap::from([(1, Listing::default())]);
    for (path, dir, time) in all {
        let (parent, name) = path.rsplit_once('\\').unwrap_or(("", &path));
        let parent = *ids.get(parent)?;
        let id = if dir { ids.len() as u64 + 1 } else { 0 };
        let l = new.get_mut(&parent)?;
        l.names.push_str(name);
        l.rows.push(Row { end: l.names.len() as u32, time, flags: if dir { DIR } else { 0 }, id });
        if dir {
            new.insert(id, Listing::default());
            ids.insert(path, id);
        }
    }
    let home = format!("{letter}:\\{home}");
    base::write(&disk, Mark::default(), &new, None, &home, file).ok()?;
    // Never asks the journal: it stands as it was written.
    Some(Index(vec![Drive { mark: Mark::default(), disk, base: Base::open(file)?, new: HashMap::new(), at: HashMap::new(), lost: true }], OnceLock::new()))
}

/// The same file of names, opened anew.
pub fn made_again(letter: char, file: &Path) -> Option<Index> {
    let mut disk = Disk::open(letter)?;
    disk.root = 1;
    let base = Base::open(file)?;
    Some(Index(vec![Drive { mark: Mark::default(), disk, base, new: HashMap::new(), at: HashMap::new(), lost: true }], OnceLock::new()))
}

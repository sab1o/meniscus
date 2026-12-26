//! Which notifications are new. Windows counts them upwards; when its service starts again, the same ones come
//! back with the same numbers and must not pop up twice.

use std::collections::BTreeSet;

/// How many numbers are remembered one by one.
const MOST: usize = 4096;

/// What is different since the last look.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct News {
    /// The new ones, ascending.
    pub added: Vec<u32>,
}

#[derive(Clone, Debug, Default)]
pub struct Seen {
    /// Every number below this one counts as known.
    known_below: u64,
    known: BTreeSet<u32>,
}

impl Seen {
    /// None of the notifications there are now is ever new.
    pub fn start(ids: impl IntoIterator<Item = u32>) -> Self {
        Self { known_below: ids.into_iter().max().map_or(0, after), known: BTreeSet::new() }
    }

    /// Takes all that are there now.
    pub fn update(&mut self, ids: impl IntoIterator<Item = u32>) -> News {
        let mut added: Vec<u32> = ids.into_iter().filter(|&id| id as u64 >= self.known_below && self.known.insert(id)).collect();
        added.sort_unstable();
        while self.known.len() > MOST {
            self.forget();
        }
        News { added }
    }

    /// The lower half goes, and with it the question whether a number that low is new.
    fn forget(&mut self) {
        if let Some(&middle) = self.known.iter().nth(self.known.len() / 2) {
            let upper = self.known.split_off(&middle);
            self.known_below = self.known.last().copied().map_or(self.known_below, after);
            self.known = upper;
        }
    }
}

fn after(id: u32) -> u64 {
    id as u64 + 1
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_was_there_is_never_new() {
        let mut s = Seen::start([47, 33]);
        for (now, new) in [(vec![], vec![]), (vec![33, 47], vec![]), (vec![33, 47, 48], vec![48]), (vec![47], vec![]), (vec![47, 48], vec![]), (vec![40], vec![])] {
            assert_eq!(s.update(now.clone()).added, new, "{now:?}");
        }
        assert!(Seen::start([u32::MAX]).update([u32::MAX, 5]).added.is_empty());
    }

    #[test]
    fn new_ones_come_once_and_in_order() {
        let mut s = Seen::start([]);
        assert_eq!(s.update([7, 6, 7, 0]).added, [0, 6, 7]);
        assert!(s.update([6, 7]).added.is_empty());
    }

    #[test]
    fn little_is_remembered() {
        let mut s = Seen::start([]);
        for id in 1..=5000 {
            assert_eq!(s.update([id]).added, [id]);
            assert!(s.known.len() <= MOST);
        }
        assert!(s.update([3]).added.is_empty());
        assert_eq!(s.update([5000, 5001]).added, [5001]);
        assert_eq!(s.update(6000..20_000).added.len(), 14_000);
        assert!(s.known.len() <= MOST && s.update(1..20_000).added.is_empty());
    }
}

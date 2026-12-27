//! A piece of the film that is kept, in memory of its own: not among all else on a heap, so that what is around it can
//! be handed back while it stays. It grows where it is, page by page, and nothing of it is ever copied.

use std::collections::BTreeSet;
use std::sync::{Mutex, MutexGuard};
use windows::Win32::System::Memory::*;

/// The places set aside for one. Only what is written to takes memory.
const PLACE: usize = 8 << 20;
/// It grows by so much.
const STEP: usize = 32 << 10;

/// Where each of them begins.
static ALL: Mutex<BTreeSet<usize>> = Mutex::new(BTreeSet::new());

fn all() -> MutexGuard<'static, BTreeSet<usize>> {
    ALL.lock().unwrap_or_else(|e| e.into_inner())
}

/// Where each begins, in order.
pub fn kept() -> Vec<usize> {
    all().iter().copied().collect()
}

#[derive(Default)]
pub struct Strip {
    /// 0 until something is in it.
    at: usize,
    len: usize,
    /// How much is there to write to, and how much is set aside.
    there: usize,
    place: usize,
}

impl Strip {
    /// Keep the reservation so appending after a save can grow in place.
    pub fn compact(&mut self) {
        let end = self.len.next_multiple_of(4096);
        if end < self.there {
            // SAFETY: only complete unwritten pages of this reservation.
            if unsafe { VirtualFree((self.at + end) as *mut _, self.there - end, MEM_DECOMMIT) }.is_ok() {
                self.there = end;
            }
        }
    }

    pub fn all(&self) -> &[u8] {
        if self.at == 0 {
            return &[];
        }
        // SAFETY: that many bytes were written there, and go with this.
        unsafe { std::slice::from_raw_parts(self.at as *const u8, self.len) }
    }

    pub fn add(&mut self, data: &[u8]) {
        let needs = self.len + data.len();
        if needs > self.place {
            let mut larger = Self::with(needs.max(PLACE));
            larger.add(self.all());
            *self = larger;
        }
        if needs > self.there {
            let there = needs.next_multiple_of(STEP).min(self.place);
            // SAFETY: inside what was set aside.
            let more = unsafe { VirtualAlloc(Some((self.at + self.there) as *const _), there - self.there, MEM_COMMIT, PAGE_READWRITE) };
            assert!(!more.is_null(), "no memory for the film");
            self.there = there;
        }
        // SAFETY: there is room for it now, and it lies elsewhere.
        unsafe { std::ptr::copy_nonoverlapping(data.as_ptr(), (self.at + self.len) as *mut u8, data.len()) };
        self.len = needs;
    }

    fn with(place: usize) -> Self {
        let place = place.next_multiple_of(64 << 10);
        // SAFETY: sets addresses aside, nothing else.
        let at = unsafe { VirtualAlloc(None, place, MEM_RESERVE, PAGE_READWRITE) } as usize;
        assert!(at != 0, "no memory for the film");
        all().insert(at);
        Self { at, len: 0, there: 0, place }
    }
}

impl Drop for Strip {
    fn drop(&mut self) {
        if self.at != 0 {
            // Not a place of the film any more before something else can get it.
            all().remove(&self.at);
            // SAFETY: ours, and nobody has it any more.
            let _ = unsafe { VirtualFree(self.at as *mut _, 0, MEM_RELEASE) };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compacted_strip_can_grow_after_a_save() {
        let mut s = Strip::default();
        s.add(&[7; 4097]);
        s.compact();
        assert_eq!(s.there, 8192);
        s.add(&[3; STEP]);
        assert_eq!(&s.all()[..4097], &[7; 4097]);
        assert_eq!(&s.all()[4097..], &[3; STEP]);
    }

    #[test]
    fn it_holds_what_was_added() {
        let mut s = Strip::default();
        assert!(s.all().is_empty());
        let mut want = Vec::new();
        for n in [1usize, 40_000, 0, 300_000, 9 << 20, 5] {
            let part: Vec<u8> = (0..n).map(|i| (i * 31 + n) as u8).collect();
            s.add(&part);
            want.extend(part);
            assert!(s.all() == want, "{n}");
        }
        let at = s.at;
        assert!(kept().contains(&at));
        drop(s);
        assert!(!kept().contains(&at));
    }
}

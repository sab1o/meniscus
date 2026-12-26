//! Ending Meniscus itself. Its watchdog starts the dock again, and brings Windows' taskbar back where
//! that does not help: ended like any other program, the two leave the user with no dock and no
//! taskbar. So it is asked about first, and they go in an order of their own.

use super::procs::{self, Key, Proc};
use crate::stay::Leaving;
use windows::Win32::System::Threading::{PROCESS_SYNCHRONIZE, WaitForSingleObject};

/// What a process is to the rest of us, in the order in which they are ended.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum Part {
    /// First, or it starts the dock again.
    Watchdog,
    Dock,
    /// Our other windows, and other programs.
    Other,
    /// This one, or the rest would be left running.
    Ourselves,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Step {
    /// The one at this place of the list.
    End(usize),
    /// Windows' taskbar is shown again.
    Bars,
}

pub fn part(p: &Proc) -> Part {
    if p.pid == std::process::id() {
        Part::Ourselves
    } else if procs::is_ours(&p.known.path) {
        part_of(p.known.cmdline.get_or_init(|| procs::cmdline_of(p.pid)))
    } else {
        Part::Other
    }
}

/// By what one of ours was started with. Without a word it is the watchdog too.
fn part_of(line: &str) -> Part {
    // The program itself comes first, in quotes where its path has spaces.
    let words = match line.strip_prefix('"') {
        Some(rest) => rest.split_once('"').map(|r| r.1),
        None => Some(line.split_once(' ').map_or("", |r| r.1)),
    };
    // Windows does not tell of every process.
    let Some(words) = words.filter(|_| !line.is_empty()) else { return Part::Other };
    let has = |flag| words.split_whitespace().next() == Some(flag);
    if words.trim().is_empty() || has("--stay") {
        Part::Watchdog
    } else if has("--dock") {
        Part::Dock
    } else {
        Part::Other
    }
}

/// How they are ended. `watched`: a watchdog is left, which starts the dock again and has the taskbar in
/// its care.
pub fn steps(parts: &[Part], watched: bool) -> Vec<Step> {
    let mut order: Vec<usize> = (0..parts.len()).collect();
    order.sort_by_key(|&i| parts[i]);
    let first = order.iter().take_while(|&&i| parts[i] <= Part::Dock).count();
    let mut steps: Vec<Step> = order.into_iter().map(Step::End).collect();
    if first > 0 && !watched {
        steps.insert(first, Step::Bars);
    }
    steps
}

/// Ends them all. One that would not end is told of, and the others go nevertheless.
pub fn end(all: &[Key]) -> Result<(), &'static str> {
    let now = procs::Sampler::default().sample(&Default::default());
    let chosen: Vec<&Proc> = all.iter().filter_map(|k| now.iter().find(|p| p.key() == *k)).collect();
    let parts: Vec<Part> = chosen.iter().map(|p| part(p)).collect();
    let watched = now.iter().any(|p| part(p) == Part::Watchdog && !all.contains(&p.key()));
    let steps = steps(&parts, watched);
    // Until the end of this, no dock starts a new watchdog for the one it loses.
    let _leaving = if steps.contains(&Step::Bars) {
        Some(Leaving::begin().ok_or("Could not prepare to quit Meniscus.")?)
    } else {
        None
    };
    let mut done = Ok(());
    for step in steps {
        match step {
            Step::End(i) => {
                if parts[i] == Part::Watchdog {
                    procs::end(chosen[i])?;
                    gone(chosen[i]);
                } else if parts[i] == Part::Ourselves && done.is_err() {
                    return done;
                } else {
                    done = done.and(procs::end(chosen[i]));
                }
            }
            Step::Bars => {
                // As long as the dock is there, it hides every taskbar that comes up.
                chosen.iter().zip(&parts).filter(|(_, part)| **part == Part::Dock).for_each(|(p, _)| gone(p));
                crate::window::bars_back();
            }
        }
    }
    done
}

/// Waits until a process that was ended is gone, which takes a moment.
fn gone(p: &Proc) {
    if let Ok(h) = procs::same(p.key(), PROCESS_SYNCHRONIZE) {
        // SAFETY: a wait with an end, on a handle that lives as long.
        unsafe { WaitForSingleObject(h.0, 2000) };
    }
}

#[cfg(test)]
mod tests {
    use super::{Part::*, Step::*, *};

    #[test]
    fn each_of_ours_is_known_by_what_it_was_started_with() {
        for line in [r#""C:\Users\My Name\Meniscus\Meniscus.exe" --stay"#, r#""C:\M\Meniscus.exe" --stay --with 12"#, r#""C:\M\Meniscus.exe" "#, r"C:\M\Meniscus.exe", r"C:\M\Meniscus.exe --stay"] {
            assert_eq!(part_of(line), Watchdog, "{line}");
        }
        assert_eq!(part_of(r#""C:\M\Meniscus.exe" --dock --with 12"#), Dock);
        // A folder called like that is no word of it, and what Windows does not tell is no watchdog.
        for line in [r#""C:\M\Meniscus.exe" --files C:\a"#, r#""C:\x --stay y\Meniscus.exe" --tasks"#, "", "\""] {
            assert_eq!(part_of(line), Other, "{line}");
        }
    }

    #[test]
    fn the_watchdog_goes_first_and_this_window_last() {
        // As the group stands in the list, this window in the middle.
        assert_eq!(steps(&[Other, Dock, Ourselves, Watchdog, Other], false), [End(3), End(1), Bars, End(0), End(4), End(2)]);
        assert_eq!(steps(&[Watchdog, Dock], false), [End(0), End(1), Bars]);
        // The dock had gone before.
        assert_eq!(steps(&[Watchdog], false), [End(0), Bars]);
    }

    #[test]
    fn a_dock_that_is_started_again_keeps_the_taskbar_away() {
        assert_eq!(steps(&[Dock], true), [End(0)]);
        // Without a watchdog nobody starts it again.
        assert_eq!(steps(&[Dock], false), [End(0), Bars]);
        // Others are ended as they were chosen.
        assert_eq!(steps(&[Other, Other, Ourselves], false), [End(0), End(1), End(2)]);
        assert_eq!(steps(&[], false), []);
    }
}

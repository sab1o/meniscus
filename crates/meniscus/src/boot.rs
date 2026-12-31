//! The dock right after a start, when nothing is in memory yet and everything else starts too: what it
//! shows first is kept from last time, what takes long is begun before it is needed, and the log says
//! where the time went.

use crate::art::App;
use crate::icons_kept::Packed;
use crate::open::Start;
use shelldata::apps;
use std::path::PathBuf;
use std::sync::Mutex;
use windows::Win32::Foundation::FILETIME;
use windows::Win32::System::SystemInformation::GetSystemTimeAsFileTime;
use windows::Win32::System::Threading::{GetCurrentProcess, GetProcessTimes};

/// Since the process was made, the loading of its libraries included, in milliseconds.
pub fn age() -> f64 {
    let ticks = |t: FILETIME| u64::from(t.dwHighDateTime) << 32 | u64::from(t.dwLowDateTime);
    let [mut made, mut a, mut b, mut c] = [FILETIME::default(); 4];
    // SAFETY: queries into locals.
    let now = unsafe {
        let _ = GetProcessTimes(GetCurrentProcess(), &mut made, &mut a, &mut b, &mut c);
        GetSystemTimeAsFileTime()
    };
    ticks(now).saturating_sub(ticks(made)) as f64 / 10_000.0
}

static MARKS: Mutex<Vec<(&str, u32)>> = Mutex::new(Vec::new());

/// A step of the start is done.
pub fn mark(what: &'static str) {
    if let Ok(mut all) = MARKS.lock()
        && all.len() < 24
        && !all.iter().any(|m| m.0 == what)
    {
        all.push((what, age() as u32));
    }
}

/// When a step was done.
pub fn at(what: &str) -> Option<u32> {
    MARKS.lock().ok()?.iter().find(|m| m.0 == what).map(|m| m.1)
}

/// The steps so far, as one line: each with when it was done, after the process was made.
pub fn steps() -> String {
    MARKS.lock().map_or_else(|_| String::new(), |all| all.iter().map(|(what, at)| format!("{what} {at}")).collect::<Vec<_>>().join(", "))
}

/// Has the pages of this program read in one go, where they would come from the drive one by one as they
/// are first run.
pub fn prefetch() {
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::System::Memory::{PrefetchVirtualMemory, WIN32_MEMORY_RANGE_ENTRY};
    use windows::Win32::System::ProcessStatus::{GetModuleInformation, MODULEINFO};
    // SAFETY: the range of this program's own image, as Windows tells it; nothing is written.
    unsafe {
        let Ok(own) = GetModuleHandleW(None) else { return };
        let mut at = MODULEINFO::default();
        if GetModuleInformation(GetCurrentProcess(), own, &mut at, size_of::<MODULEINFO>() as u32).is_ok() {
            let all = [WIN32_MEMORY_RANGE_ENTRY { VirtualAddress: at.lpBaseOfDll, NumberOfBytes: at.SizeOfImage as usize }];
            let _ = PrefetchVirtualMemory(GetCurrentProcess(), &all, 0);
        }
    }
}

/// Before the others that start at sign-in while the dock is not there yet, and like them after.
/// Also while it films: see `replay::here`.
pub fn hurry(on: bool) {
    let on = on || crate::replay::joined();
    use windows::Win32::System::Threading::{ABOVE_NORMAL_PRIORITY_CLASS, NORMAL_PRIORITY_CLASS, SetPriorityClass};
    // SAFETY: of this process.
    let _ = unsafe { SetPriorityClass(GetCurrentProcess(), if on { ABOVE_NORMAL_PRIORITY_CLASS } else { NORMAL_PRIORITY_CLASS }) };
}

/// Where Meniscus keeps its settings and what it remembers. Made when it is not there; tests have one of their own.
pub fn home() -> Option<PathBuf> {
    static HOME: std::sync::LazyLock<Option<PathBuf>> = std::sync::LazyLock::new(|| {
        let at = if cfg!(test) { std::env::temp_dir().join("meniscus-tests") } else { PathBuf::from(std::env::var_os("LOCALAPPDATA")?).join("Meniscus") };
        let _ = std::fs::create_dir_all(&at);
        Some(at)
    });
    HOME.clone()
}

pub fn file(name: &str) -> Option<PathBuf> {
    let dir = std::env::var_os("MENISCUS_KEPT").map(PathBuf::from);
    dir.or_else(home).map(|d| d.join(name))
}

/// Written beside and moved over, so that one reading it never gets half of it.
fn write(name: &str, all: &[u8]) {
    let Some(to) = file(name) else { return };
    let _ = crate::config::write_atomic(&to, all);
}

fn packed(all: &[App]) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    for a in all {
        let (kind, start) = match &a.start {
            Start::Path(p) => (0, p),
            Start::Id(i) => (1, i),
        };
        let icon = Packed::of(&a.icon)?;
        out.extend([kind, u8::from(a.kept)]);
        a.light.iter().for_each(|l| out.extend(l.to_le_bytes()));
        out.extend(icon.width.to_le_bytes());
        out.extend(icon.height.to_le_bytes());
        for part in [a.name.as_bytes(), start.as_bytes(), a.path.as_bytes(), &icon.bytes] {
            out.extend((part.len() as u32).to_le_bytes());
            out.extend(part);
        }
    }
    Some(out)
}

/// None where it was cut short.
fn unpacked(mut from: &[u8]) -> Option<Vec<App>> {
    fn take<'a>(from: &mut &'a [u8], n: usize) -> Option<&'a [u8]> {
        let (a, b) = from.split_at_checked(n)?;
        *from = b;
        Some(a)
    }
    fn number(from: &mut &[u8]) -> Option<u32> {
        Some(u32::from_le_bytes(take(from, 4)?.try_into().ok()?))
    }
    fn part<'a>(from: &mut &'a [u8]) -> Option<&'a [u8]> {
        let n = number(from)? as usize;
        take(from, n)
    }
    let words = |from: &mut &[u8]| String::from_utf8(part(from)?.to_vec()).ok();
    let mut out = Vec::new();
    while !from.is_empty() {
        let head = take(&mut from, 2)?;
        let mut light = [0.0; 4];
        for l in &mut light {
            *l = f32::from_bits(number(&mut from)?);
        }
        let (width, height) = (number(&mut from)?, number(&mut from)?);
        let (name, start, path) = (words(&mut from)?, words(&mut from)?, words(&mut from)?);
        let icon = Packed { width, height, bytes: part(&mut from)?.to_vec() }.image()?;
        let start = if head[0] == 0 { Start::Path(start) } else { Start::Id(start) };
        out.push(App { name, start, path, icon, light, running: false, active: false, kept: head[1] != 0, far: None });
    }
    Some(out)
}

/// Keeps the dock as it is now for the next start.
pub fn keep(all: &[App]) {
    use std::hash::{Hash, Hasher};
    // Only changes to serialized content require compressing the icons again.
    static LAST: Mutex<Option<u64>> = Mutex::new(None);
    if all.is_empty() { return; }
    let mut h = std::hash::DefaultHasher::new();
    for a in all {
        match &a.start {
            Start::Path(p) => (0, p).hash(&mut h),
            Start::Id(id) => (1, id).hash(&mut h),
        }
        (&a.name, &a.path, a.kept, a.light.map(f32::to_bits), a.icon.width, a.icon.height, &a.icon.bgra).hash(&mut h);
    }
    let stamp = h.finish();
    if let Ok(mut last) = LAST.lock()
        && *last != Some(stamp)
        && let Some(to) = file("dock.kept")
        && let Some(new) = packed(all)
        && crate::config::write_atomic(&to, &new).is_ok()
    {
        *last = Some(stamp);
    }
}

/// The dock of last time: what is kept there, and what else is open now too.
pub fn dock() -> Vec<App> {
    let all = file("dock.kept").and_then(|p| std::fs::read(p).ok()).and_then(|b| unpacked(&b)).unwrap_or_default();
    let windows = apps::open_windows();
    all.into_iter().filter(|a| a.kept || apps::windows_of(&windows, &a.path).next().is_some()).collect()
}

/// What the corner of the dock shows of the PC: online, by wire, silent.
pub type Seen = (bool, bool, bool);

pub fn keep_seen(now: Seen) {
    static LAST: Mutex<Option<Seen>> = Mutex::new(None);
    if let Ok(mut last) = LAST.lock()
        && *last != Some(now)
    {
        write("dock.seen", &[now.0.into(), now.1.into(), now.2.into()]);
        *last = Some(now);
    }
}

pub fn seen() -> Option<Seen> {
    let all = std::fs::read(file("dock.seen")?).ok()?;
    let [online, wired, silent] = all.try_into().ok()?;
    Some((online != 0, wired != 0, silent != 0))
}

#[cfg(test)]
mod tests {
    use super::*;
    use shelldata::Image;

    #[test]
    fn the_dock_is_as_it_was_kept() {
        let one = App { name: "\u{e9}".into(), start: Start::Id("a!b".into()), path: r"c:\x.exe".into(), icon: Image { width: 2, height: 2, bgra: vec![7; 16] }, light: [0.5, 1.0, 0.0, 1.0], running: true, active: true, kept: true, far: None };
        let bytes = packed(std::slice::from_ref(&one)).unwrap();
        let back = unpacked(&bytes).unwrap();
        assert_eq!((back[0].name.as_str(), back[0].path.as_str(), back[0].icon.bgra.len(), back[0].light, back[0].kept), ("\u{e9}", r"c:\x.exe", 16, one.light, true));
        assert!(!back[0].running && matches!(&back[0].start, Start::Id(i) if i == "a!b"));
        assert!(unpacked(&bytes[..bytes.len() - 1]).is_none());
    }
}

/// Keeps what is seen going while the rest of the PC is busy: the thread that calls this, which draws, comes
/// before the work of other programs, and Windows does not slow this process down for being behind others.
/// It costs nothing: a thread that waits has no use for its turn.
pub fn smooth() {
    use windows::Win32::System::Threading::*;
    let no = PROCESS_POWER_THROTTLING_STATE { Version: PROCESS_POWER_THROTTLING_CURRENT_VERSION, ControlMask: PROCESS_POWER_THROTTLING_EXECUTION_SPEED, StateMask: 0 };
    // SAFETY: of this process and thread, from a local of the size told.
    unsafe {
        let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_HIGHEST);
        let _ = SetProcessInformation(GetCurrentProcess(), ProcessPowerThrottling, (&raw const no).cast(), size_of_val(&no) as u32);
    }
}

#[cfg(test)]
mod load {
    use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
    use std::time::{Duration, Instant};
    use windows::Win32::Graphics::Dwm::DwmFlush;

    /// How late a thread that draws comes to its turn with every core busy twice over: the longest gap
    /// between two frames and how many were missed, as it was and as it is now.
    #[test]
    #[ignore = "keeps every core busy for a few seconds"]
    fn frames_come_in_time_on_a_busy_pc() {
        let stop = AtomicBool::new(false);
        let gaps = |smooth: bool| {
            std::thread::spawn(move || {
                if smooth {
                    super::smooth();
                }
                let (began, mut last, mut all) = (Instant::now(), Instant::now(), Vec::new());
                while began.elapsed() < Duration::from_millis(2500) {
                    // SAFETY: waits for the compositor.
                    let _ = unsafe { DwmFlush() };
                    let work = Instant::now();
                    while work.elapsed() < Duration::from_micros(1500) {}
                    all.push(last.elapsed().as_secs_f32() * 1000.0);
                    last = Instant::now();
                }
                all.sort_by(f32::total_cmp);
                let half = all[all.len() / 2];
                (half, all[all.len() * 99 / 100], all[all.len() - 1], all.iter().filter(|g| **g > half * 1.8).count(), all.len())
            })
            .join()
            .unwrap()
        };
        std::thread::scope(|s| {
            for _ in 0..std::thread::available_parallelism().map_or(8, usize::from) * 2 {
                s.spawn(|| {
                    use windows::Win32::System::Threading::*;
                    // As a game or an encoder does that puts itself before others.
                    let _ = unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_ABOVE_NORMAL) };
                    while !stop.load(Relaxed) {
                        std::hint::spin_loop();
                    }
                });
            }
            std::thread::sleep(Duration::from_millis(200));
            for (name, smooth) in [("as it was", false), ("now", true)] {
                let (half, most, longest, missed, n) = gaps(smooth);
                println!("{name}: usual {half:.1} ms, 99 of 100 within {most:.1} ms, longest {longest:.1} ms, {missed} of {n} late");
            }
            stop.store(true, Relaxed);
        });
    }
}

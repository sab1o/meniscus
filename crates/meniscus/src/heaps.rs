//! What this process holds in memory, for `--shots` with MENISCUS_HEAPS naming a file to add it to.

use windows::Win32::System::Memory::*;

/// Whether MENISCUS_HEAPS names a file for [`report`].
pub fn reports() -> bool {
    static ON: std::sync::LazyLock<bool> = std::sync::LazyLock::new(|| std::env::var_os("MENISCUS_HEAPS").is_some());
    *ON
}

/// Adds one line to that file.
pub fn line(words: &str) {
    use std::io::Write;
    if let Some(mut to) = std::env::var_os("MENISCUS_HEAPS").and_then(|p| std::fs::OpenOptions::new().create(true).append(true).open(p).ok()) {
        let _ = writeln!(to, "{words}");
    }
}

/// Adds to that file what this process holds in memory by now: sizes and numbers, nothing of what is in it.
pub fn report(what: &str) {
    use std::io::Write;
    use windows::Win32::Foundation::{HANDLE, HMODULE};
    use windows::Win32::System::ProcessStatus::*;
    use windows::Win32::System::Threading::{GetCurrentProcess, GetProcessHandleCount};
    if !reports() {
        return;
    }
    let mut out = Vec::new();
    // SAFETY: queries into locals of the sizes told. Each heap is locked while it is walked, and nothing
    // is allocated from it meanwhile.
    unsafe {
        let mut m = PROCESS_MEMORY_COUNTERS_EX2 { cb: size_of::<PROCESS_MEMORY_COUNTERS_EX2>() as u32, ..Default::default() };
        let _ = GetProcessMemoryInfo(GetCurrentProcess(), (&raw mut m).cast(), m.cb);
        let (mut list, mut need) = ([HMODULE::default(); 512], 0);
        let _ = EnumProcessModules(GetCurrentProcess(), list.as_mut_ptr(), size_of_val(&list) as u32, &mut need);
        let mut handles = 0;
        let _ = GetProcessHandleCount(GetCurrentProcess(), &mut handles);
        out.push(format!("== {what}: private working set {:.1} MB, commit {:.0} MB, {} modules, {handles} handles", m.PrivateWorkingSetSize as f64 / 1048576.0, m.PrivateUsage as f64 / 1048576.0, need / 8));
        let mut heaps = [HANDLE::default(); 128];
        let n = GetProcessHeaps(&mut heaps) as usize;
        for h in &heaps[..n.min(128)] {
            let own = GetProcessHeap().is_ok_and(|p| p == *h);
            // How many of each size, by powers of two.
            let (mut busy, mut free, mut big, mut kinds) = ([0usize; 2], [0usize; 2], 0, [[0usize; 2]; 48]);
            let mut e = PROCESS_HEAP_ENTRY::default();
            let mut exact = std::collections::HashMap::<usize, usize>::new();
            let _ = HeapLock(*h);
            while HeapWalk(*h, &mut e).is_ok() {
                let size = e.cbData as usize;
                let to = match e.wFlags {
                    f if f & 4 != 0 => {
                        *exact.entry(size).or_default() += 1;
                        let kind = &mut kinds[(usize::BITS - size.leading_zeros()) as usize];
                        *kind = [kind[0] + 1, kind[1] + size];
                        &mut busy
                    }
                    f if f & 3 == 0 => {
                        big = big.max(size);
                        &mut free
                    }
                    _ => continue,
                };
                *to = [to[0] + 1, to[1] + size];
            }
            let _ = HeapUnlock(*h);
            if busy[1] + free[1] > 300_000 {
                out.push(format!("{} heap: {} KB in {} blocks, free {} KB in {}, largest {} KB", if own { "main" } else { "other" }, busy[1] >> 10, busy[0], free[1] >> 10, free[0], big >> 10));
                let mut most: Vec<_> = exact.iter().map(|(s, n)| (s * n, *s, *n)).collect();
                most.sort_by_key(|m| std::cmp::Reverse(m.0));
                out.push(format!("   exact sizes: {}", most.iter().take(12).map(|m| format!("{} x {} = {} KB", m.2, m.1, m.0 >> 10)).collect::<Vec<_>>().join(", ")));
                let mut top: Vec<_> = kinds.iter().enumerate().filter(|k| k.1[1] > 200_000).collect();
                top.sort_by_key(|k| std::cmp::Reverse(k.1[1]));
                out.push(top.iter().map(|(k, v)| format!("   under {} B: {} of them, {} KB", 1u64 << k, v[0], v[1] >> 10)).collect::<Vec<_>>().join("\n"));
            }
        }
        let (mut at, mut i) = (0usize, MEMORY_BASIC_INFORMATION::default());
        let (mut own_pages, mut in_images) = (0, 0);
        // What of it the card's driver maps to write to, what are stacks of threads, and whose the libraries' are.
        let (mut mapped, mut stacks) = (0, std::collections::HashSet::new());
        let mut lasting = std::collections::HashMap::<usize, usize>::new();
        let mut guarded = 0;
        while VirtualQuery(Some(at as _), &mut i, size_of_val(&i)) != 0 {
            if i.State == MEM_COMMIT && i.Type == MEM_PRIVATE {
                own_pages += i.RegionSize;
            }
            // Writable parts of libraries are this process's own too.
            if i.State == MEM_COMMIT && i.Type == MEM_IMAGE && (i.Protect.0 & (PAGE_READWRITE.0 | PAGE_WRITECOPY.0 | PAGE_EXECUTE_READWRITE.0)) != 0 {
                in_images += i.RegionSize;
                *lasting.entry(i.AllocationBase as usize).or_default() += i.RegionSize;
            }
            if i.State == MEM_COMMIT && i.Type == MEM_PRIVATE && i.Protect.0 & PAGE_WRITECOMBINE.0 != 0 {
                mapped += i.RegionSize;
            }
            if i.State == MEM_COMMIT && i.Protect.0 & PAGE_GUARD.0 != 0 {
                stacks.insert(i.AllocationBase as usize);
            }
            if stacks.contains(&(i.AllocationBase as usize)) && i.State == MEM_COMMIT {
                guarded += i.RegionSize;
            }
            if i.State == MEM_COMMIT && i.Type == MEM_PRIVATE && i.RegionSize >= 1 << 20 {
                out.push(format!("   pages at {:x}: {} KB, kind {:x}", i.BaseAddress as usize, i.RegionSize >> 10, i.Protect.0));
            }
            at = i.BaseAddress as usize + i.RegionSize;
        }
        out.push(format!("   all private pages {} MB ({} MB of them mapped by the driver, {} KB in {} stacks), writable in libraries {} MB", own_pages >> 20, mapped >> 20, guarded >> 10, stacks.len(), in_images >> 20));
        let mut lasting: Vec<_> = lasting.into_iter().collect();
        lasting.sort_by_key(|l| std::cmp::Reverse(l.1));
        let named = lasting.iter().take(6).map(|(base, size)| {
            let mut name = [0u16; 80];
            let n = GetModuleBaseNameW(GetCurrentProcess(), Some(HMODULE(*base as _)), &mut name) as usize;
            format!("{} {} KB", String::from_utf16_lossy(&name[..n]), size >> 10)
        });
        out.push(format!("   of the libraries: {}", named.collect::<Vec<_>>().join(", ")));
    }
    let to = std::env::var_os("MENISCUS_HEAPS").and_then(|p| std::fs::OpenOptions::new().create(true).append(true).open(p).ok());
    if let Some(mut to) = to {
        let _ = writeln!(to, "{}", out.join("\n"));
    }
}

/// What the shell holds at rest and after use, without a window anybody sees: `--shots .../rest`. Two screens,
/// each with a desktop and a dock, as [`crate::window`] makes them.
pub fn rest(dark: bool) -> windows_core::Result<()> {
    use crate::scene::{Open, Scene};
    use render::{Device, Surface};
    use windows::Win32::Foundation::HWND;
    use windows::Win32::UI::WindowsAndMessaging::*;
    use windows_core::w;
    const SIZE: (u32, u32) = (1920, 1080);
    // SAFETY: windows of this thread that are never shown.
    let hidden = || unsafe { CreateWindowExW(WS_EX_NOREDIRECTIONBITMAP, w!("STATIC"), w!(""), WS_POPUP, 0, 0, SIZE.0 as i32, SIZE.1 as i32, None, None, None, None) };
    let pump = |ms: u64| {
        let until = std::time::Instant::now() + std::time::Duration::from_millis(ms);
        // SAFETY: this thread's own messages.
        unsafe {
            let mut msg = MSG::default();
            while std::time::Instant::now() < until {
                while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                    DispatchMessageW(&msg);
                }
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
        }
    };
    crate::icons_kept::ahead();
    let dev = Device::new()?;
    let say = |what: &str| {
        let (card, near) = dev.holds();
        report(&format!("{what} (card {} MB, near {} MB)", card >> 20, near >> 20));
    };
    say("device");
    let mut all = Vec::new();
    for i in 0..4 {
        let mut s = Scene::new(&dev, SIZE, 1.0, dark)?;
        s.config = crate::config::Config::default();
        (s.desktop_only, s.dock_only, s.desktop_icons) = (i % 2 == 0, i % 2 == 1, i == 0);
        all.push((s, Surface::on(&dev, hidden()?, SIZE.0, SIZE.1, 2)?));
    }
    say("scenes");
    let art = std::thread::spawn(|| {
        // SAFETY: COM of this thread, which ends with it.
        let _ = unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_APARTMENTTHREADED) };
        crate::art::Art { wallpaper: shelldata::wallpaper::now(), docked: crate::art::docked(), all: Vec::new() }
    });
    let stock = all[0].0.stock(art.join().unwrap_or_default())?;
    for (s, on) in &mut all {
        s.furnish(stock.clone());
        s.frame(0.01)?;
        s.ui.board.show(on)?;
    }
    drop(stock);
    say("furnished");
    let apps = std::rc::Rc::new(all[0].0.entries(crate::art::all()));
    let files: Vec<_> = crate::art::files(0, false).into_iter().filter_map(|a| all[0].0.entry(a).ok()).collect();
    for (s, _) in &mut all {
        s.apps(apps.clone());
        if s.desktop_only {
            s.file(files.clone());
        }
    }
    say("apps");
    let play = |s: &mut Scene, on: &Surface, frames: usize| -> windows_core::Result<()> {
        for _ in 0..frames {
            s.frame(1.0 / 120.0)?;
            if on.narrowed().is_some() { s.ui.board.widen(on, 0)? } else { s.ui.board.show(on)? }
        }
        Ok(())
    };
    let photo = vec![90u8; (SIZE.0 * SIZE.1 * 4) as usize];
    for (s, on) in &mut all {
        if s.dock_only {
            s.behind((0, 0), SIZE, &photo);
        }
        play(s, on, 60)?;
    }
    drop(photo);
    pump(1500);
    say("at rest");
    // As the dock rests, with what looks behind a menu ready, and once that is let go of.
    let rests = |all: &mut Vec<(Scene, Surface)>, what: &str| {
        for (s, on) in all.iter_mut() {
            // Panels on their way out.
            let _ = play(s, on, 120);
            if s.dock_only && let Some(top) = s.low() {
                let _ = s.ui.board.narrow(on, top);
            }
            if let Some((wall, boxes)) = s.plain() {
                let _ = s.ui.board.share(on, &wall.0, &boxes);
            }
            s.rest();
        }
        let eyes = render::glass::Eyes::new(&dev);
        for _ in 0..4 {
            pump(400);
            all.iter().for_each(|s| s.1.let_go());
            dev.trim();
        }
        crate::lean::shed();
        pump(500);
        say(&format!("{what}, ready to look behind a menu"));
        if let Ok(eyes) = eyes {
            eyes.end();
        }
        dev.trim();
        crate::lean::shed();
        pump(700);
        say(&format!("{what}, with nothing ready"));
    };
    rests(&mut all, "handed back");
    let gn = 1;
    let to: HWND = hidden()?;
    menu::worker::send(menu::worker::Job::Fill { gn, reply: to.0 as isize, owner: to.0 as isize });
    pump(1500);
    say("menu read");
    for round in ["used", "used again"] {
        for what in [Open::Launcher, Open::Now, Open::Tools, Open::Menu(1)] {
            for (s, on) in &mut all {
                if s.dock_only {
                    s.toggle(Some(what));
                    play(s, on, 100)?;
                    s.toggle(None);
                    play(s, on, 100)?;
                }
            }
        }
        for n in 0..6 {
            let (s, on) = &mut all[0];
            s.toggle(Some(Open::Desk(400 + n * 40, 300, 900 + n as u32)));
            play(s, on, 60)?;
            s.toggle(None);
            play(s, on, 60)?;
        }
        pump(300);
        say(round);
    }
    pump(1500);
    say("a while later");
    rests(&mut all, "after the launcher and menus");
    // What is typed into the launcher shows other lines and other icons at every letter.
    for word in ["win", "read", "note", "set", "chro", "sys", "log", "data"] {
        for (s, on) in all.iter_mut().filter(|s| s.0.dock_only) {
            s.toggle(Some(Open::Launcher));
            s.find.begin(to);
            play(s, on, 30)?;
            for c in word.chars() {
                s.typed(c);
                play(s, on, 6)?;
                s.found_files();
                play(s, on, 6)?;
            }
            s.toggle(None);
            play(s, on, 60)?;
        }
    }
    pump(500);
    say("searched");
    rests(&mut all, "after searches");
    if std::env::var_os("MENISCUS_QUIET").is_some() {
        pump(23_000);
        say("not searched for a while");
    }
    if std::env::var_os("MENISCUS_QUIET").is_some() {
        let t = std::time::Instant::now();
        dev.trim();
        println!("a trim: {:.2} ms", t.elapsed().as_secs_f32() * 1000.0);
        say("trimmed");
        all.iter().for_each(|s| s.0.ui.paint.rest());
        say("lines gone");
        // What the first frames cost with all of that gone, and with nothing gone.
        let first = |all: &mut Vec<(Scene, Surface)>, what: &str| -> windows_core::Result<()> {
            let (s, on) = &mut all[1];
            let mut took = Vec::new();
            s.toggle(Some(Open::Launcher));
            for _ in 0..12 {
                let t = std::time::Instant::now();
                s.frame(1.0 / 120.0)?;
                took.push(format!("{:.1}", t.elapsed().as_secs_f32() * 1000.0));
                s.ui.board.show(on)?;
            }
            println!("{what}: first frames {} ms", took.join(" "));
            play(s, on, 90)?;
            s.toggle(None);
            play(s, on, 120)
        };
        first(&mut all, "after a rest")?;
        pump(500);
        first(&mut all, "without")?;
        dev.trim();
        first(&mut all, "after a trim alone")?;
        pump(500);
        first(&mut all, "without")?;
        all[1].0.ui.paint.rest();
        first(&mut all, "without lines alone")?;
        for _ in 0..2 {
            let t = std::time::Instant::now();
            crate::lean::shed();
            println!("handed back in {:.2} ms", t.elapsed().as_secs_f32() * 1000.0);
            say("handed back");
            pump(3000);
            first(&mut all, "after handing back")?;
            pump(500);
            first(&mut all, "without")?;
            say("used after it");
        }
        say("drawn again");
    }
    hold();
    Ok(())
}

/// Whether what is done over and over all day leaves anything behind: `--shots .../wear`. Each line says what a
/// thousand of it cost, after the drivers were asked to give back what they keep.
pub fn wear(dark: bool) -> windows_core::Result<()> {
    use crate::scene::{Open, Scene};
    use windows::Win32::System::ProcessStatus::*;
    use windows::Win32::System::Threading::GetCurrentProcess;
    use windows::Win32::UI::WindowsAndMessaging::*;
    use windows_core::w;
    const SIZE: (u32, u32) = (1920, 1080);
    let dev = render::Device::new()?;
    let mut s = Scene::new(&dev, SIZE, 1.0, dark)?;
    s.config = crate::config::Config::default();
    s.dock_only = true;
    let stock = s.stock(crate::art::Art { wallpaper: shelldata::wallpaper::now(), docked: crate::art::docked(), all: Vec::new() })?;
    s.furnish(stock);
    let photo = vec![90u8; (SIZE.0 * SIZE.1 * 4) as usize];
    // SAFETY: a window of this thread that is never shown.
    let hidden = unsafe { CreateWindowExW(WS_EX_NOREDIRECTIONBITMAP, w!("STATIC"), w!(""), WS_POPUP, 0, 0, SIZE.0 as i32, SIZE.1 as i32, None, None, None, None) }?;
    let on = render::Surface::on(&dev, hidden, SIZE.0, SIZE.1, 2)?;
    if std::env::var_os("MENISCUS_SEEN").is_some() {
        // SAFETY: our own window: there for the compositor, nearly clear, and nothing for the pointer.
        unsafe {
            SetWindowLongPtrW(hidden, GWL_EXSTYLE, (WS_EX_NOREDIRECTIONBITMAP | WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW | WS_EX_TOPMOST).0 as isize);
            let _ = SetLayeredWindowAttributes(hidden, windows::Win32::Foundation::COLORREF(0), 2, LWA_ALPHA);
            let _ = ShowWindow(hidden, SW_SHOWNOACTIVATE);
        }
    }
    // With MENISCUS_BUSY it never comes to rest, as a dock with something moving behind it.
    let busy = std::env::var_os("MENISCUS_BUSY").is_some();
    let held = || {
        if !busy {
            dev.trim();
        }
        std::thread::sleep(std::time::Duration::from_millis(300));
        let mut m = PROCESS_MEMORY_COUNTERS_EX2 { cb: size_of::<PROCESS_MEMORY_COUNTERS_EX2>() as u32, ..Default::default() };
        // SAFETY: a query into a structure of the size it tells.
        let _ = unsafe { GetProcessMemoryInfo(GetCurrentProcess(), (&raw mut m).cast(), m.cb) };
        m.PrivateUsage as f64 / 1024.0
    };
    type Step<'a> = (&'a str, usize, Box<dyn Fn(&mut Scene) + 'a>);
    let steps: Vec<Step> = vec![
        ("whole photos", 3000, Box::new(|s| _ = s.behind((0, 0), SIZE, &photo))),
        ("wide strips of a photo", 6000, Box::new(|s| _ = s.behind((0, 900), (1920, 180), &photo))),
        ("shown", 6000, Box::new(|s| drop(s.ui.board.show(&on)))),
        ("strips, drawn and shown", 6000, Box::new(|s| {
            s.behind((400, 940), (1000, 140), &photo);
            let _ = s.frame(1.0 / 120.0);
            let _ = s.ui.board.show(&on);
        })),
        ("threads", 20000, Box::new(|_| drop(std::thread::spawn(|| ()).join()))),
        ("grabs", 1500, Box::new(|_| drop(render::glass::grab(windows::Win32::Foundation::RECT { left: 0, top: 900, right: 1920, bottom: 1080 })))),
        ("shown in turn hidden from photos", 1500, Box::new(|s| {
            // SAFETY: our own window.
            unsafe {
                let _ = SetWindowDisplayAffinity(hidden, WDA_EXCLUDEFROMCAPTURE);
                let _ = windows::Win32::Graphics::Dwm::DwmFlush();
                let _ = SetWindowDisplayAffinity(hidden, WDA_NONE);
            }
            let _ = s.ui.board.show(&on);
        })),
        ("frames of the dock", 6000, Box::new(|s| {
            s.behind((0, 1000), (100, 8), &photo);
            let _ = s.frame(1.0 / 120.0);
        })),
        ("frames with a panel", 3000, Box::new(|s| {
            if s.opened().is_none() {
                s.toggle(Some(Open::Launcher));
            }
            s.ui.go_on(true);
            let _ = s.frame(1.0 / 120.0);
        })),
        ("panels opened", 60, Box::new(|s| {
            let open = s.opened().is_some();
            s.toggle((!open).then_some(Open::Now));
            for _ in 0..40 {
                let _ = s.frame(1.0 / 60.0);
            }
        })),
    ];
    // With MENISCUS_WEAR only what has that in its name.
    let only = std::env::var("MENISCUS_WEAR").unwrap_or_default();
    for (what, times, step) in steps.iter().filter(|s| s.0.contains(&only)) {
        // The first ones make what is kept.
        (0..times / 10).for_each(|_| step(&mut s));
        let before = held();
        (0..*times).for_each(|_| step(&mut s));
        let more = held() - before;
        println!("{what}: {more:.0} KB for {times}, {:.0} bytes each", more * 1024.0 / *times as f64);
    }
    hold();
    Ok(())
}

/// With MENISCUS_HOLD, it waits so many milliseconds to be looked at from outside.
fn hold() {
    if let Some(ms) = std::env::var("MENISCUS_HOLD").ok().and_then(|t| t.parse().ok()) {
        println!("{}", std::process::id());
        std::thread::sleep(std::time::Duration::from_millis(ms));
    }
}

/// The same for a window of Files: `--shots .../page`. It opens a large folder and scrolls through it.
pub fn page(dark: bool) -> windows_core::Result<()> {
    use render::{Device, Surface};
    use windows::Win32::UI::WindowsAndMessaging::*;
    use windows_core::w;
    let dev = Device::new()?;
    report("device");
    let size = (1080, 690);
    // SAFETY: a window of this thread that is never shown.
    let hidden = unsafe { CreateWindowExW(WS_EX_NOREDIRECTIONBITMAP, w!("STATIC"), w!(""), WS_POPUP, 0, 0, 1080, 690, None, None, None, None) }?;
    let on = Surface::on(&dev, hidden, size.0, size.1, 2)?;
    let at = r"C:\Windows\System32";
    let mut files = crate::files::film_of(&dev, size, dark, at)?;
    let mut play = |n: usize, by: f32| -> windows_core::Result<std::time::Duration> {
        let mut busy = std::time::Duration::ZERO;
        for _ in 0..n {
            files.ui.pointer.at = Some(ui::point(600.0, 400.0));
            files.wheel(by);
            files.ready();
            let t = std::time::Instant::now();
            files.frame(1.0 / 120.0)?;
            busy += t.elapsed();
            files.ui.board.show(&on)?;
        }
        Ok(busy / n as u32)
    };
    play(200, 0.0)?;
    report("opened");
    for back in [false, true, false, true] {
        let mut firsts = Vec::new();
        for _ in 0..12 {
            if back {
                crate::lean::shed();
            }
            firsts.push(play(1, -1.0)?.as_secs_f64() * 1000.0);
            play(30, -1.0)?;
        }
        firsts.sort_by(f64::total_cmp);
        println!("handed back {back}: the frame after it {:.2} ms in the middle, {:.2} at most", firsts[6], firsts[11]);
    }
    crate::lean::shed();
    play(60, -1.0)?;
    println!("scrolling needs {}", touched());
    for _ in 0..3 {
        let took = play(400, -1.0)?;
        report(&format!("scrolled, {:.2} ms a frame", took.as_secs_f32() * 1000.0));
    }
    play(200, 0.0)?;
    report("at rest");
    if std::env::var_os("MENISCUS_QUIET").is_some() {
        files.ui.paint.rest();
        let t = std::time::Instant::now();
        dev.trim();
        println!("a trim: {:.2} ms", t.elapsed().as_secs_f32() * 1000.0);
        report("trimmed");
        std::thread::sleep(std::time::Duration::from_millis(6000));
        report("later");
    }
    hold();
    Ok(())
}

/// What windows of files take that share one process: `--shots .../many`, with MENISCUS_MANY their number. Each
/// has a thread of its own, as in a process of its own, beside every screen.
pub fn many(dark: bool) -> windows_core::Result<()> {
    use std::sync::{Arc, Barrier};
    use std::time::{Duration, Instant};
    use windows::Win32::UI::WindowsAndMessaging::*;
    use windows_core::w;
    const SIZE: (u32, u32) = (1080, 690);
    let n = std::env::var("MENISCUS_MANY").ok().and_then(|s| s.parse().ok()).unwrap_or(1);
    let all = Arc::new(Barrier::new(n + 1));
    let threads: Vec<_> = (0..n).map(|i| {
        let all = all.clone();
        std::thread::spawn(move || -> windows_core::Result<()> {
            // SAFETY: COM of this thread, and a window of its own.
            let hwnd = unsafe {
                windows::Win32::System::Ole::OleInitialize(None)?;
                CreateWindowExW(WS_EX_NOREDIRECTIONBITMAP | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE, w!("STATIC"), w!(""), WS_POPUP, -20000, -20000, SIZE.0 as i32, SIZE.1 as i32, None, None, None, None)?
            };
            // SAFETY: as above.
            let _ = unsafe { ShowWindow(hwnd, SW_SHOWNOACTIVATE) };
            let t = Instant::now();
            let dev = render::Device::new()?;
            let surface = render::Surface::on(&dev, hwnd, SIZE.0, SIZE.1, 2)?;
            let mut files = crate::files::film_of(&dev, SIZE, dark, r"C:\Windows\System32")?;
            for k in 0..240 {
                files.ready();
                files.ui.pointer.at = Some(ui::point(500.0, 150.0 + k as f32));
                files.frame(1.0 / 60.0)?;
                files.ui.board.show(&surface)?;
                if k == 0 {
                    println!("window {i}: first frame after {:.0} ms", t.elapsed().as_secs_f64() * 1000.0);
                }
            }
            files.ui.rest();
            dev.trim();
            all.wait();
            all.wait();
            Ok(())
        })
    }).collect();
    all.wait();
    std::thread::sleep(Duration::from_secs(1));
    let dev = render::Device::new()?;
    let (card, near) = dev.holds();
    println!("{n} windows: card {:.1} MB, near {:.1} MB, own {:.1} MB", card as f64 / 1048576.0, near as f64 / 1048576.0, crate::lean::commits() as f64 / 1048576.0);
    all.wait();
    threads.into_iter().for_each(|t| drop(t.join()));
    Ok(())
}

/// What each kind of thing takes on the card: `--shots .../mem`. Two screens, each with a desktop and a dock,
/// built step by step as [`crate::window`] does, in windows nobody sees.
pub fn mem(dark: bool) -> windows_core::Result<()> {
    use crate::scene::Scene;
    use render::{Device, Surface};
    use std::time::Instant;
    use windows::Win32::UI::WindowsAndMessaging::*;
    use windows_core::w;
    const SIZE: (u32, u32) = (1920, 1080);
    let dev = Device::new()?;
    // What is let go of is gone only once the card has had its turn.
    let held = || {
        dev.trim();
        dev.landed();
        std::thread::sleep(std::time::Duration::from_millis(300));
        let (card, near) = dev.holds();
        (card as f64 / 1048576.0, near as f64 / 1048576.0)
    };
    let mut at = held();
    println!("device alone: card {:.1} MB, near {:.1} MB", at.0, at.1);
    let mut step = |what: &str| {
        let now = held();
        println!("{what}: card {:+.1} MB, near {:+.1} MB (card {:.1}, own {:.0})", now.0 - at.0, now.1 - at.1, now.0, crate::lean::commits() as f64 / 1048576.0);
        at = now;
    };
    let ms = |t: Instant| t.elapsed().as_secs_f64() * 1000.0;
    let mut all = Vec::new();
    for i in 0..4 {
        let mut s = Scene::new(&dev, SIZE, 1.0, dark)?;
        s.config = crate::config::Config::default();
        (s.desktop_only, s.dock_only, s.desktop_icons) = (i % 2 == 0, i % 2 == 1, i == 0);
        // Shown, as Windows gives nothing back for a window that is not, but far beside every screen.
        // SAFETY: a window of this thread.
        let hwnd = unsafe { CreateWindowExW(WS_EX_NOREDIRECTIONBITMAP | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE, w!("STATIC"), w!(""), WS_POPUP, -20000, -20000, SIZE.0 as i32, SIZE.1 as i32, None, None, None, None) }?;
        // SAFETY: as above.
        let _ = unsafe { ShowWindow(hwnd, SW_SHOWNOACTIVATE) };
        let on = if i % 2 == 0 { Surface::desktop(&dev, hwnd, SIZE.0, SIZE.1)? } else { Surface::on(&dev, hwnd, SIZE.0, SIZE.1, 2)? };
        all.push((s, on));
    }
    step("4 scenes and swap chains, nothing shown");
    for (_, on) in &all {
        for _ in 0..3 {
            on.begin();
            on.end()?;
        }
    }
    step("4 swap chains presented");
    let art = crate::art::Art { wallpaper: shelldata::wallpaper::now(), docked: Vec::new(), all: Vec::new() };
    let t = Instant::now();
    let stock = all[0].0.stock(art)?;
    dev.landed();
    println!("  hanging the wallpaper took {:.1} ms", ms(t));
    step("wallpaper (one for both screens)");
    let icons = |s: &Scene, apps| s.entries(apps);
    let docked = icons(&all[0].0, crate::art::docked());
    let apps = std::rc::Rc::new(icons(&all[0].0, crate::art::all()));
    println!("  {} apps in the dock, {} in all", docked.len(), apps.len());

    for (s, _) in &mut all {
        s.furnish(stock.clone());
        s.restock(docked.clone());
        s.apps(apps.clone());
    }
    // Some icons on the first desktop, in two columns and one apart from them.
    let one = docked.first().cloned();
    all[0].0.file((0..14).filter_map(|i| Some(crate::scene::Entry { name: format!("Something made up {i}"), start: crate::open::Start::Path(format!("C:\\nowhere\\{i}").into()), ..one.clone()? })).collect());
    drop(stock);
    step("icons");
    let play = |all: &mut Vec<(Scene, Surface)>| -> windows_core::Result<()> {
        for _ in 0..60 {
            for (s, on) in all.iter_mut() {
                s.frame(1.0 / 60.0)?;
                s.ui.board.show(on)?;
            }
            // SAFETY: only waits.
            let _ = unsafe { windows::Win32::Graphics::Dwm::DwmFlush() };
        }
        Ok(())
    };
    play(&mut all)?;
    step("4 boards after frames (stage and copies)");
    // The desktops out of one picture, as they come to rest, and back.
    for round in 0..3 {
        for (n, (s, on)) in all.iter().enumerate().filter(|(_, s)| s.0.desktop_only) {
            let Some((wall, boxes)) = s.plain() else {
                println!("  desktop {n} shows more than icons");
                continue;
            };
            if round == 0 {
                let (frame, under) = (s.ui.board.read()?, wall.0.read(&dev)?);
                let inside = |x: u32, y: u32| boxes.iter().any(|b| x as f32 >= b.x.floor() && (x as f32) < b.right() && y as f32 >= b.y.floor() && (y as f32) < b.bottom());
                let off = (0..SIZE.0 * SIZE.1).filter(|i| !inside(i % SIZE.0, i / SIZE.0) && frame[*i as usize * 4..][..4] != under[*i as usize * 4..][..4]).count();
                println!("  desktop {n}: {} boxes, {:.1} % of the screen, {off} pixels beside them differ from the wallpaper", boxes.len(), boxes.iter().map(|b| b.w * b.h).sum::<f32>() / (SIZE.0 * SIZE.1) as f32 * 100.0);
            }
            let t = Instant::now();
            let shared = s.ui.board.share(on, &wall.0, &boxes)?;
            println!("  desktop {n} shares: {shared}, {:.2} ms", ms(t));
        }
        dev.trim();
        std::thread::sleep(std::time::Duration::from_millis(200));
        step("desktops out of one picture");
        for (s, on) in all.iter().filter(|s| s.0.desktop_only) {
            let mut took = [0.0; 2];
            for took in &mut took {
                let t = Instant::now();
                s.ui.board.show(on)?;
                *took = ms(t);
            }
            println!("  a frame of its own again {:.2} ms, the next {:.2}", took[0], took[1]);
        }
        dev.trim();
        std::thread::sleep(std::time::Duration::from_millis(200));
        step("each with its own");
    }
    for (s, _) in &all {
        s.ui.rest();
    }
    step("4 boards at rest");
    let photo = vec![90u8; (SIZE.0 * SIZE.1 * 4) as usize];
    for (i, (s, _)) in all.iter_mut().enumerate().filter(|(_, s)| s.0.dock_only) {
        let t = Instant::now();
        s.behind((0, 0), SIZE, &photo);
        dev.landed();
        println!("  backdrop {i} from a photo took {:.1} ms", ms(t));
    }
    step("2 backdrops");
    play(&mut all)?;
    step("awake, with the backdrops");
    for (s, _) in &mut all {
        s.rest();
    }
    step("at rest, backdrops folded");
    // What the smaller sizes of a backdrop cost to build again, alone and in the first frame.
    let mut picture = render::glass::Canvas::of_pixels(&dev, SIZE.0, SIZE.1, &photo)?;
    for _ in 0..3 {
        picture.fold(&dev)?;
        dev.landed();
        let t = Instant::now();
        picture.unfold(&dev)?;
        let asked = ms(t);
        dev.landed();
        println!("  unfold: {asked:.2} ms asked, {:.2} ms until the card had done it", ms(t));
    }
    drop(picture);
    for round in 0..3 {
        for (i, (s, on)) in all.iter_mut().enumerate().filter(|(_, s)| s.0.dock_only) {
            s.rest();
            dev.landed();
            let mut took = [0.0; 2];
            for took in &mut took {
                let t = Instant::now();
                s.frame(1.0 / 120.0)?;
                s.ui.board.show(on)?;
                dev.landed();
                *took = ms(t);
            }
            println!("  round {round}, dock {i}: first frame after a rest {:.1} ms, the next {:.1} ms", took[0], took[1]);
        }
    }
    play(&mut all)?;
    step("awake again");
    for (s, _) in &mut all {
        s.rest();
    }
    step("at rest again");
    // Start, whose icons come from the disk.
    for round in 0..3 {
        let s = &mut all[1].0;
        s.toggle(Some(crate::scene::Open::Launcher));
        let mut took = Vec::new();
        for _ in 0..90 {
            let t = Instant::now();
            s.frame(1.0 / 120.0)?;
            dev.landed();
            took.push(ms(t));
        }
        if round == 0 {
            step("Start open");
        }
        let s = &mut all[1].0;
        let most = took[3..].iter().copied().fold(0.0, f64::max);
        println!("  Start opens: first frames {:.1} {:.1} {:.1} ms, at most {most:.1} after", took[0], took[1], took[2]);
        s.toggle(None);
        for _ in 0..90 {
            s.frame(1.0 / 120.0)?;
        }
        s.rest();
    }
    step("Start shut again");
    // The dock's windows with the strip alone, and all of them again.
    play(&mut all)?;
    for (s, on) in all.iter_mut().filter(|s| s.0.dock_only) {
        s.ui.pointer.at = Some(s.dock().cell(0).center());
        for _ in 0..90 {
            s.frame(1.0 / 120.0)?;
        }
        s.ui.pointer.at = None;
        for _ in 0..240 {
            s.frame(1.0 / 120.0)?;
        }
        let Some(top) = s.low() else {
            println!("  something stands above the dock");
            continue;
        };
        let clear = s.ui.board.read()?[..(top * SIZE.0 * 4) as usize].iter().all(|b| *b == 0);
        println!("  the dock alone leaves the rows above {top} clear: {clear}");
        let t = Instant::now();
        s.ui.board.narrow(on, top)?;
        println!("  narrowing took {:.1} ms", ms(t));
        step("a dock narrowed, its full chain still there");
        s.rest();
        step("its scene at rest");
        on.let_go();
        step("its full chain gone");
    }
    for (s, _) in all.iter_mut().filter(|s| !s.0.dock_only) {
        s.rest();
    }
    step("at rest, the docks' windows narrowed");
    // What the compositor gives back comes with a delay.
    for (what, shares) in [("the desktops out of one picture", true), ("each with its own", false), ("out of one again", true)] {
        for (s, on) in all.iter_mut().filter(|s| s.0.desktop_only) {
            s.frame(1.0 / 60.0)?;
            s.ui.board.show(on)?;
        }
        for (s, on) in all.iter().filter(|s| shares && s.0.desktop_only) {
            let Some((wall, boxes)) = s.plain() else { continue };
            s.ui.board.share(on, &wall.0, &boxes)?;
        }
        all.iter().filter(|s| s.0.desktop_only).for_each(|s| s.0.ui.rest());
        for wait in 0..4 {
            std::thread::sleep(std::time::Duration::from_millis(500));
            all[0].1.let_go();
            dev.trim();
            println!("  {what}, after {} ms: card {:.1} MB", (wait + 1) * 500, held().0);
        }
    }
    step("the desktops out of one picture");
    for round in 0..4 {
        // All of the window, and as much as Start needs.
        let top = [0, 256][round % 2];
        for (s, on) in all.iter_mut().filter(|s| s.0.dock_only) {
            s.frame(1.0 / 120.0)?;
            let t = Instant::now();
            s.ui.board.widen(on, top)?;
            dev.landed();
            let took = ms(t);
            println!("  round {round}: from row {top} on in {took:.2} ms");
            let t = Instant::now();
            s.ui.board.show(on)?;
            dev.landed();
            println!("    a frame after it {:.2} ms, card {:.1} MB", ms(t), held().0);
            let t = Instant::now();
            s.ui.board.narrow(on, s.low().unwrap_or(0))?;
            println!("    narrowing again {:.1} ms", ms(t));
            on.let_go();
        }
        dev.trim();
    }
    // Taken apart again as it is at rest: what each part gives back.
    for (s, on) in all.iter_mut().filter(|s| s.0.desktop_only) {
        if let Some((wall, boxes)) = s.plain() {
            s.ui.board.share(on, &wall.0, &boxes)?;
        }
    }
    let settled = || {
        for _ in 0..5 {
            std::thread::sleep(std::time::Duration::from_millis(400));
            dev.trim();
        }
    };
    // The docks as boxes, and back: over something, then over the bare wallpaper as it mostly is.
    let bare = all[0].0.plain().map(|p| p.0.0.read(&dev)).transpose()?;
    for (what, photo) in [("over something", Some(photo)), ("over the bare wallpaper", bare)] {
        let Some(photo) = photo else { continue };
        for (s, on) in all.iter_mut().filter(|s| s.0.dock_only) {
            s.behind((0, 0), SIZE, &photo);
            for round in 0..6 {
                let t = Instant::now();
                s.frame(1.0 / 120.0)?;
                match s.high() {
                    top if top >= on.from() => s.ui.board.show(on)?,
                    top => s.ui.board.widen(on, top)?,
                }
                let asked = ms(t);
                dev.landed();
                if round > 0 {
                    println!("  {what}: the first frame of a still dock {asked:.2} ms, {:.2} until the card had done it", ms(t));
                }
                let Some((top, boxes)) = s.still() else {
                    println!("  the dock is not still");
                    break;
                };
                let t = Instant::now();
                s.ui.board.settle(on, top, &boxes)?;
                let took = ms(t);
                s.rest();
                if round == 0 {
                    println!("  {what}: {} boxes with {:.0} % of the strip, made in {took:.2} ms, at rest in {:.2} ms", boxes.len(), boxes.iter().map(|b| b.w * b.h).sum::<f32>() / (SIZE.0 * (SIZE.1 - top)) as f32 * 100.0, ms(t));
                }
                std::thread::sleep(std::time::Duration::from_millis(60));
                on.let_go();
                dev.trim();
            }
        }
        all.iter_mut().filter(|s| s.0.desktop_only).for_each(|s| s.0.rest());
        all.iter().for_each(|s| s.1.let_go());
        settled();
        step(&format!("at rest once more, {what}"));
    }
    while let Some((mut s, on)) = all.pop() {
        let what = if s.dock_only { "dock" } else { "desktop" };
        s.no_behind();
        settled();
        step(&format!("{what} {}: without the picture behind its glass", all.len()));
        drop(on);
        settled();
        step("  its window");
        drop(s);
        settled();
        step("  its scene");
    }
    Ok(())
}

/// The private working set of this process, in MB.
fn held() -> f64 {
    use windows::Win32::System::ProcessStatus::*;
    let mut m = PROCESS_MEMORY_COUNTERS_EX2 { cb: size_of::<PROCESS_MEMORY_COUNTERS_EX2>() as u32, ..Default::default() };
    // SAFETY: a query into a local of the size told.
    let _ = unsafe { GetProcessMemoryInfo(windows::Win32::System::Threading::GetCurrentProcess(), (&raw mut m).cast(), m.cb) };
    m.PrivateWorkingSetSize as f64 / 1048576.0
}

/// Runs `work` and prints what was held before, at most, and after it. Looked at every fifth of a millisecond.
fn peaked(what: &str, work: impl FnOnce() -> windows_core::Result<()>) -> windows_core::Result<()> {
    use std::sync::atomic::{AtomicBool, Ordering};
    let (before, done) = (held(), AtomicBool::new(false));
    let most = std::thread::scope(|s| {
        let most = s.spawn(|| {
            let mut most: f64 = 0.0;
            while !done.load(Ordering::Relaxed) {
                most = most.max(held());
                std::thread::sleep(std::time::Duration::from_micros(200));
            }
            most
        });
        let ran = work();
        done.store(true, Ordering::Relaxed);
        ran.map(|()| most.join().unwrap_or(0.0))
    })?;
    println!("{what}: {before:.1} MB before, {most:.1} at most, {:.1} after", held());
    Ok(())
}

/// The most this process holds while things open, `--shots .../peak`: a dock as [`crate::window`] makes it,
/// with the screen photographed behind it (the photo is looked at by nobody and not kept).
pub fn peak(dark: bool) -> windows_core::Result<()> {
    use crate::scene::{Open, Scene};
    use render::{Device, Surface};
    use windows::Win32::Foundation::RECT;
    use windows::Win32::UI::WindowsAndMessaging::*;
    use windows_core::w;
    const SIZE: (u32, u32) = (1920, 1080);
    let dev = Device::new()?;
    let mut s = Scene::new(&dev, SIZE, 1.0, dark)?;
    s.config = crate::config::Config::default();
    s.dock_only = true;
    let stock = s.stock(crate::art::Art { wallpaper: shelldata::wallpaper::now(), docked: Vec::new(), all: Vec::new() })?;
    s.furnish(stock);
    let docked = s.entries(crate::art::docked());
    let all = std::rc::Rc::new(s.entries(crate::art::all()));
    s.restock(docked);
    s.apps(all);
    // SAFETY: a window of this thread that is never shown.
    let hwnd = unsafe { CreateWindowExW(WS_EX_NOREDIRECTIONBITMAP, w!("STATIC"), w!(""), WS_POPUP, 0, 0, SIZE.0 as i32, SIZE.1 as i32, None, None, None, None) }?;
    let on = Surface::on(&dev, hwnd, SIZE.0, SIZE.1, 2)?;
    let play = |s: &mut Scene| -> windows_core::Result<()> {
        for _ in 0..90 {
            s.frame(1.0 / 120.0)?;
            s.ui.board.show(&on)?;
        }
        Ok(())
    };
    // As `Window::photograph` and `seen_behind` do it: of all of the screen, or of the boxes stood on.
    let photo = |s: &mut Scene, whole: bool| {
        let boxes = if whole { vec![s.ui.board.bounds()] } else { s.stood_on() };
        let shots: Vec<_> = boxes.into_iter().filter_map(|r| {
            let area = RECT { left: r.x as i32, top: r.y as i32, right: r.right().ceil() as i32, bottom: r.bottom().ceil() as i32 };
            render::glass::shoot(area).map(|px| ((area.left as u32, area.top as u32), ((area.right - area.left) as u32, (area.bottom - area.top) as u32), px))
        }).collect();
        for (at, size, px) in shots {
            s.behind(at, size, &px);
        }
    };
    let rest = |s: &mut Scene| {
        s.rest();
        dev.landed();
        std::thread::sleep(std::time::Duration::from_millis(300));
    };
    play(&mut s)?;
    rest(&mut s);
    println!("at rest: {:.1} MB", held());
    for round in 0..3 {
        peaked("  a photo of the screen", || {
            photo(&mut s, true);
            Ok(())
        })?;
        rest(&mut s);
        for (what, open) in [("desktop menu", Open::Desk(400, 300, round)), ("dock menu", Open::Menu(0)), ("launcher", Open::Launcher)] {
            peaked(what, || {
                s.toggle(Some(open));
                s.frame(1.0 / 120.0)?;
                photo(&mut s, false);
                play(&mut s)?;
                s.toggle(None);
                play(&mut s)
            })?;
            rest(&mut s);
        }
    }
    Ok(())
}

/// What is in RAM of this process alone, by whose it is: megabytes, and the largest of them.
fn touched() -> String {
    use windows::Win32::Foundation::HMODULE;
    use windows::Win32::System::ProcessStatus::*;
    use windows::Win32::System::Threading::GetCurrentProcess;
    let mut by = std::collections::HashMap::<String, usize>::new();
    let mut regions = std::collections::HashMap::<usize, usize>::new();
    let mut stacks = std::collections::HashSet::new();
    // SAFETY: queries about this process into locals of the sizes told.
    unsafe {
        let (mut at, mut i) = (0usize, MEMORY_BASIC_INFORMATION::default());
        while VirtualQuery(Some(at as _), &mut i, size_of_val(&i)) != 0 {
            let from = i.BaseAddress as usize;
            at = from + i.RegionSize;
            if i.State != MEM_COMMIT {
                continue;
            }
            let base = i.AllocationBase as usize;
            if i.Protect.0 & PAGE_GUARD.0 != 0 {
                stacks.insert(base);
            }
            let mut pages: Vec<_> = (from..at).step_by(4096).map(|p| PSAPI_WORKING_SET_EX_INFORMATION { VirtualAddress: p as _, ..Default::default() }).collect();
            let _ = QueryWorkingSetEx(GetCurrentProcess(), pages.as_mut_ptr().cast(), size_of_val(&pages[..]) as u32);
            let own = pages.iter().filter(|p| p.VirtualAttributes.Flags & 1 != 0 && p.VirtualAttributes.Flags >> 15 & 1 == 0).count() * 4096;
            if own == 0 {
                continue;
            }
            let whose = if i.Type == MEM_IMAGE {
                let mut name = [0u16; 80];
                let n = GetModuleBaseNameW(GetCurrentProcess(), Some(HMODULE(base as _)), &mut name) as usize;
                String::from_utf16_lossy(&name[..n])
            } else if i.Type != MEM_PRIVATE {
                "files".into()
            } else if i.Protect.0 & PAGE_WRITECOMBINE.0 != 0 {
                "driver's".into()
            } else if stacks.contains(&base) {
                "stacks".into()
            } else {
                *regions.entry(base).or_default() += own;
                "private".into()
            };
            *by.entry(whose).or_default() += own;
        }
    }
    let mb = |n: usize| format!("{:.2}", n as f64 / 1048576.0);
    let sorted = |mut all: Vec<(String, usize)>, most: usize| {
        all.sort_by_key(|a| std::cmp::Reverse(a.1));
        all.iter().take(most).map(|(w, n)| format!("{w} {}", mb(*n))).collect::<Vec<_>>().join(", ")
    };
    let all = by.values().sum();
    format!("{} MB: {}\n      private: {}", mb(all), sorted(by.into_iter().collect(), 9), sorted(regions.into_iter().map(|(b, n)| (format!("{b:x}"), n)).collect(), 9))
}

/// What the dock needs in RAM while each of its panels is open, begun with nothing: `--shots .../touch`.
pub fn touch(dark: bool) -> windows_core::Result<()> {
    use crate::scene::{Open, Scene};
    use windows::Win32::UI::WindowsAndMessaging::*;
    use windows_core::w;
    const SIZE: (u32, u32) = (1920, 1080);
    let dev = render::Device::new()?;
    println!("device {}", touched());
    crate::lean::shed();
    println!("shed {}", touched());
    {
        // The least there is: an empty frame of an empty window.
        // SAFETY: a window of this thread that is never shown.
        let bare = unsafe { CreateWindowExW(WS_EX_NOREDIRECTIONBITMAP, w!("STATIC"), w!(""), WS_POPUP, 0, 0, 400, 100, None, None, None, None) }?;
        let on = render::Surface::on(&dev, bare, 400, 100, 2)?;
        for _ in 0..60 {
            on.begin();
            on.end()?;
        }
        crate::lean::shed();
        for _ in 0..60 {
            on.begin();
            on.end()?;
        }
        println!("empty frames {}", touched());
        // SAFETY: the window made above.
        let _ = unsafe { DestroyWindow(bare) };
    }
    let mut s = Scene::new(&dev, SIZE, 1.0, dark)?;
    s.config = crate::config::Config::default();
    s.dock_only = true;
    let stock = s.stock(crate::art::Art { wallpaper: shelldata::wallpaper::now(), docked: crate::art::docked(), all: Vec::new() })?;
    s.furnish(stock);
    let apps = std::rc::Rc::new(s.entries(crate::art::all()));
    s.apps(apps);
    let photo = vec![90u8; (SIZE.0 * SIZE.1 * 4) as usize];
    s.behind((0, 0), SIZE, &photo);
    drop(photo);
    // SAFETY: a window of this thread that is never shown.
    let hidden = unsafe { CreateWindowExW(WS_EX_NOREDIRECTIONBITMAP, w!("STATIC"), w!(""), WS_POPUP, 0, 0, SIZE.0 as i32, SIZE.1 as i32, None, None, None, None) }?;
    let on = render::Surface::on(&dev, hidden, SIZE.0, SIZE.1, 2)?;
    let play = |s: &mut Scene, n: usize| -> windows_core::Result<()> {
        for _ in 0..n {
            s.frame(1.0 / 120.0)?;
            s.ui.board.show(&on)?;
        }
        Ok(())
    };
    play(&mut s, 60)?;
    println!("made {}", touched());
    // What following the screen behind a panel takes: begun, with pictures taken, and laid behind the glass.
    let eyes = render::glass::Eyes::new(&dev)?;
    let whole = windows::Win32::Foundation::RECT { left: 0, top: 0, right: SIZE.0 as i32, bottom: SIZE.1 as i32 };
    let part = windows::Win32::Foundation::RECT { left: 600, top: 300, right: 1320, bottom: 1080 };
    for _ in 0..3 {
        crate::lean::shed();
        println!("follow: nothing {}", touched());
        let mut w = render::glass::Watch::of(&dev, eyes.clone(), whole)?;
        println!("  begun {}", touched());
        let (mut piece, mut n) = (None, 0);
        for _ in 0..25 {
            if w.next(40)?.is_some() {
                piece = Some(w.take(part, piece.take())?);
                n += 1;
            }
        }
        println!("  {n} pictures {}", touched());
        if let Some(p) = &piece {
            (0..10).for_each(|_| s.lay(p));
        }
        println!("  laid {}", touched());
        w.let_go();
        drop(w);
        println!("  let go of {}", touched());
        crate::lean::shed();
        let shot = render::glass::shoot(part);
        println!("a photo of the part {}", touched());
        if let Some(shot) = &shot {
            s.behind((600, 300), (720, 780), shot);
        }
        drop(shot);
        println!("  laid and let go of {}", touched());
        play(&mut s, 30)?;
        println!("  and the dock drawn {}", touched());
    }
    // Panels in quick succession, never at rest: the most that is held, and the frames.
    for closes in [false, true, false, true] {
        let (mut most, mut frames) = (0.0f32, Vec::new());
        for n in 0..24 {
            s.toggle(Some([Open::Launcher, Open::Now, Open::Tools, Open::Run][n % 4]));
            for f in 0..34 {
                if f == 20 {
                    s.toggle(None);
                }
                let t = std::time::Instant::now();
                s.frame(1.0 / 165.0)?;
                frames.push(t.elapsed().as_secs_f32() * 1000.0);
                s.ui.board.show(&on)?;
                if closes {
                    crate::lean::cut();
                }
                std::thread::sleep(std::time::Duration::from_millis(3));
                most = most.max(crate::lean::holds() as f32 / 1048576.0);
            }
        }
        frames.sort_by(f32::total_cmp);
        let at = |p: usize| frames[(frames.len() - 1) * p / 1000];
        println!("quick, handed back on the way {closes}: at most {most:.1} MB; frames middle {:.2}, 99 % {:.2}, 99.9 % {:.2}, worst {:.2} ms", at(500), at(990), at(999), at(1000));
        s.toggle(None);
        play(&mut s, 100)?;
    }
    // What the dock does at every rest, and what each of it costs the next opening.
    play(&mut s, 60)?;
    for round in 0..2 {
        for how in ["handed back alone", "scene at rest", "and trimmed", "and narrowed"] {
            if how != "handed back alone" {
                s.rest();
            }
            if how == "and narrowed" && let Some(top) = s.low() && s.ui.board.narrow(&on, top).is_ok() {
                std::thread::sleep(std::time::Duration::from_millis(60));
                on.let_go();
            }
            if how.starts_with("and") {
                dev.trim();
            }
            std::thread::sleep(std::time::Duration::from_millis(200));
            crate::lean::shed();
            let (card, commit) = (dev.holds().0 >> 20, crate::lean::commits() >> 20);
            s.toggle(Some(Open::Launcher));
            let (mut worst, mut all) = (0.0f32, 0.0);
            for n in 0..60 {
                let t = std::time::Instant::now();
                s.frame(1.0 / 165.0)?;
                match on.narrowed() {
                    Some(_) if n == 0 => s.ui.board.widen(&on, 0)?,
                    _ => s.ui.board.show(&on)?,
                }
                let took = t.elapsed().as_secs_f32() * 1000.0;
                all += took;
                worst = worst.max(if n < 4 { took } else { 0.0 });
            }
            println!("{round} {how}: at rest card {card} MB, commit {commit} MB; opened {}, slowest of the first frames {worst:.1} ms, all {all:.0}", touched().split("\n").next().unwrap_or_default());
            s.toggle(None);
            play(&mut s, 100)?;
        }
    }
    // What else goes on while one opens.
    for _ in 0..2 {
        crate::lean::shed();
        println!("alone {}", touched());
        let shot = render::glass::shoot(windows::Win32::Foundation::RECT { left: 0, top: 0, right: SIZE.0 as i32, bottom: SIZE.1 as i32 });
        println!("  a photo of the screen {}", touched());
        if let Some(shot) = &shot {
            s.behind((0, 0), SIZE, shot);
        }
        println!("  on the card {}", touched());
        drop(shot);
        println!("  let go of {}", touched());
        for round in 0..3 {
            crate::lean::shed();
            let t = std::time::Instant::now();
            let n = crate::names::ask(|_| ()).is_some();
            println!("  the names, {round}, {n}: {:.1} ms {}", t.elapsed().as_secs_f32() * 1000.0, touched());
            if round == 1 {
                crate::names::rest();
            }
        }
        for wait in [2, 12, 2] {
            std::thread::sleep(std::time::Duration::from_secs(wait));
            crate::lean::shed();
            let t = std::time::Instant::now();
            crate::names::ask(|_| ());
            println!("  the names after {wait} s: {:.1} ms {}", t.elapsed().as_secs_f32() * 1000.0, touched());
        }
        crate::lean::shed();
        s.find.begin(hidden);
        std::thread::sleep(std::time::Duration::from_millis(900));
        println!("  the search made ready {}", touched());
        crate::lean::shed();
        s.toggle(Some(Open::Launcher));
        for c in "sett".chars() {
            s.typed(c);
            play(&mut s, 30)?;
            std::thread::sleep(std::time::Duration::from_millis(60));
            s.found_files();
        }
        play(&mut s, 30)?;
        println!("  typed {}", touched());
        s.toggle(None);
        play(&mut s, 100)?;
    }
    // Opened, left open for two seconds, closed, and left alone: what is held at every quarter of a second.
    let mb = || crate::lean::holds() as f32 / 1048576.0;
    for what in [Open::Launcher, Open::Now, Open::Menu(1)] {
        let mut line = Vec::new();
        for (open, quarters) in [(true, 12), (false, 32)] {
            s.toggle(open.then_some(what));
            let from = std::time::Instant::now();
            let mut most = 0.0f32;
            for q in 1..=quarters {
                while from.elapsed().as_millis() < q * 250 {
                    let moving = s.frame(1.0 / 165.0)?;
                    if moving {
                        s.ui.board.show(&on)?;
                        crate::lean::drew(true);
                    }
                    // SAFETY: this thread's own messages.
                    unsafe {
                        let mut msg = MSG::default();
                        while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                            DispatchMessageW(&msg);
                        }
                    }
                    if !moving {
                        std::thread::sleep(std::time::Duration::from_millis(8));
                    }
                    most = most.max(mb());
                }
                line.push(format!("{:.0}", mb()));
            }
            line.push(format!("(at most {most:.1}) |"));
        }
        println!("{what:?} over time: {}", line.join(" "));
    }
    // What handing back costs: the slowest of the frames after it, against the same with nothing handed back.
    for what in [Open::Launcher, Open::Now, Open::Menu(1)] {
        for back in [false, true] {
            let (mut worst, mut sum, mut sheds) = (Vec::new(), 0.0, 0.0f64);
            for _ in 0..5 {
                for open in [true, false] {
                    if back {
                        let t = std::time::Instant::now();
                        crate::lean::shed();
                        sheds = sheds.max(t.elapsed().as_secs_f64() * 1000.0);
                    }
                    s.toggle(open.then_some(what));
                    let mut most = 0.0f64;
                    for _ in 0..90 {
                        let t = std::time::Instant::now();
                        s.frame(1.0 / 165.0)?;
                        let took = t.elapsed().as_secs_f64() * 1000.0;
                        s.ui.board.show(&on)?;
                        most = most.max(took);
                        sum += took;
                    }
                    worst.push(most);
                }
            }
            worst.sort_by(f64::total_cmp);
            println!("{what:?}, handed back before each {back}: slowest frame {:.2} ms in the middle, {:.2} at most; {:.3} on average; handing back {sheds:.2}", worst[5], worst[9], sum / (10.0 * 90.0));
        }
    }
    for round in 0..2 {
        println!("round {round}");
        crate::lean::shed();
        std::thread::sleep(std::time::Duration::from_millis(500));
        println!("  shed {}", touched());
        s.ui.go_on(true);
        s.frame(1.0 / 120.0)?;
        println!("  a frame {}", touched());
        s.ui.board.show(&on)?;
        println!("  and shown {}", touched());
        play(&mut s, 20)?;
        println!("  20 more {}", touched());
        for what in [Open::Launcher, Open::Now, Open::Tools, Open::Menu(1), Open::Run] {
            crate::lean::shed();
            s.toggle(Some(what));
            play(&mut s, 100)?;
            println!("  {what:?} {}", touched());
            // As it stands open, and is moved over.
            crate::lean::shed();
            s.ui.go_on(true);
            play(&mut s, 30)?;
            println!("    open, 30 more {}", touched());
            s.toggle(None);
            play(&mut s, 100)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    /// `--shots .../mem` without the program.
    #[test]
    #[ignore = "a list to read: what each part of the desktop takes on the card"]
    fn what_the_desktop_holds() {
        // SAFETY: about this thread.
        let _ = unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_APARTMENTTHREADED) };
        super::mem(true).unwrap();
    }
}

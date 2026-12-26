//! Opens apps and reaches their windows. Everything that can wait for another program runs on a
//! thread of its own.

use shelldata::apps;
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize};
use windows::Win32::UI::WindowsAndMessaging::*;

/// How an app is started.
#[derive(Clone, Debug)]
pub enum Start {
    /// A shortcut or a program.
    Path(String),
    /// Its id in Windows' own list of apps.
    Id(String),
}

/// Whether this lies on another computer. One that is switched off answers a question about a file only after many
/// seconds, so none may be asked on the thread of a window. Tells without asking there.
pub fn far(path: &str) -> bool {
    use windows::Win32::Storage::FileSystem::GetDriveTypeW;
    const REMOTE: u32 = 4;
    let path = path.strip_prefix(r"\\?\").map_or(path, |p| p.strip_prefix(r"UNC\").map_or(p, |_| r"\\"));
    if path.starts_with(r"\\") {
        return !path.starts_with(r"\\.\");
    }
    let drive = path.get(..2).filter(|d| d.ends_with(':') && d.as_bytes()[0].is_ascii_alphabetic());
    // SAFETY: a string that outlives the call.
    drive.is_some_and(|d| unsafe { GetDriveTypeW(&windows_core::HSTRING::from(format!("{d}\\"))) } == REMOTE)
}

pub fn start(what: &Start) {
    match what {
        Start::Path(p) if far(p) => {
            let what = what.clone();
            // SAFETY: a plain call, while the click that led here still counts.
            let _ = unsafe { AllowSetForegroundWindow(ASFW_ANY) };
            std::thread::spawn(move || go(&what));
        }
        _ => go(what),
    }
}

fn go(what: &Start) {
    // It asks for an app, and is not started by itself.
    if matches!(what, Start::Path(p) if shelldata::icons::asks_for_admin(p)) {
        return;
    }
    // Task Manager from our launcher or dock.
    if is_task_manager(what) && crate::config::Config::load().tasks {
        return crate::tasks::open();
    }
    if let Start::Id(id) = what
        && crate::art::is_explorer(id)
    {
        return crate::files::open(&[]);
    }
    if let Start::Path(path) = what {
        match path.as_str() {
            "meniscus:files" => return crate::files::open(&[]),
            "meniscus:note" => return crate::notepad::open(""),
            // By itself it has nothing to show: where the pictures are.
            "meniscus:view" => {
                let at = crate::files::known(&windows::Win32::UI::Shell::FOLDERID_Pictures).unwrap_or_default();
                return crate::files::open(&[&at]);
            }
            "meniscus:play" => {
                let at = crate::files::known(&windows::Win32::UI::Shell::FOLDERID_Videos).unwrap_or_default();
                return crate::files::open(&[&at]);
            }
            "meniscus:settings" => return crate::config::open_settings(),
            "meniscus:tasks" => return crate::tasks::open(),
            p if p == crate::art::BIN || std::path::Path::new(p).is_dir() => return crate::files::open(&[p]),
            p => {
                crate::opened::note(p);
                // Where ours is the default, it is asked without a detour through Windows.
                let kind = crate::files::ending(p);
                if crate::viewer::known(&kind) && crate::config::Config::load().viewer && std::path::Path::new(p).is_file() {
                    return crate::viewer::open(p);
                }
                if crate::player::plays(p) && crate::config::Config::load().player {
                    return crate::player::open(p);
                }
                let (text, packed) = (crate::notepad::KINDS.contains(&kind.as_str()), crate::files::zip::known(&kind));
                // An archive is a folder here, unless another program was chosen for it by hand.
                let folder = packed && std::path::Path::new(p).is_file() && crate::defaults::is_folder(&kind);
                let chosen = || { let c = crate::config::Config::load(); if text { c.ours_text } else { c.ours } };
                if folder || (text || packed) && chosen() && crate::defaults::is_ours(&kind) {
                    return if text { crate::notepad::open(p) } else { crate::files::open(&[p]) };
                }
            }
        }
    }
    // Whatever starts may come to the front.
    // SAFETY: a plain call.
    let _ = unsafe { AllowSetForegroundWindow(ASFW_ANY) };
    let what = what.clone();
    std::thread::spawn(move || {
        // SAFETY: COM for this thread only, balanced below.
        let com = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }.is_ok();
        let _ = match &what {
            Start::Path(path) => start::apps::open_path(path),
            Start::Id(id) => start::apps::launch(id),
        };
        if com {
            // SAFETY: as above.
            unsafe { CoUninitialize() };
        }
    });
}

/// Windows' task manager, as the list of apps or a shortcut names it.
fn is_task_manager(what: &Start) -> bool {
    let (Start::Path(id) | Start::Id(id)) = what;
    let mut s = id.to_ascii_lowercase();
    // Windows' list of apps knows it by a made-up id: where that leads tells.
    if s.starts_with("microsoft.autogenerated.")
        && let Some(item) = shelldata::items::apps_folder_item(id).and_then(|i| windows_core::Interface::cast(&i).ok())
        && let Some(to) = shelldata::items::link_target(&item)
    {
        s = to;
    }
    [r"\taskmgr.exe", r"\task manager.lnk", ".taskmanager"].iter().any(|end| s.ends_with(end))
}

/// Opens the folder a file lies in, with the file marked.
pub fn reveal(path: &str) {
    crate::files::open(&["--select", path]);
}

/// The front window of the app Windows' list calls `id`, found as the dock finds windows: by what
/// the window is known as, else through the open app of the dock of the same name.
pub fn window_of(id: &str, name: &str, docked: &[(&str, &str)]) -> Option<isize> {
    let all = apps::open_windows();
    let known = |(hwnd, exe): &&(isize, String)| is_of(id, exe, || ids(HWND(*hwnd as _), exe));
    all.iter().find(known).map(|w| w.0).or_else(|| {
        let same = docked.iter().filter(|d| d.0.eq_ignore_ascii_case(name));
        same.flat_map(|d| apps::windows_of(&all, d.1)).next()
    })
}

/// Whether the window of `exe` belongs to the app `id`. `ids`: what else it is known as.
fn is_of(id: &str, exe: &str, ids: impl FnOnce() -> Vec<String>) -> bool {
    let same = |other: &str| other.eq_ignore_ascii_case(id);
    // A Store app in Windows' frame, and our Files in the place of Explorer.
    let framed = exe.strip_prefix("shell:appsfolder\\").is_some_and(same);
    framed || exe == "meniscus:files" && same("Microsoft.Windows.Explorer") || ids().iter().any(|i| same(i))
}

/// What Windows may know a window by: its own id, its package's, its program's path.
fn ids(hwnd: HWND, exe: &str) -> Vec<String> {
    let mut pid = 0;
    // SAFETY: a query of a window that may be gone.
    unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
    let own = shelldata::items::window_app_id(hwnd).into_iter().chain(shelldata::items::process_app_id(pid));
    own.chain(crate::jump::by_path(exe)).collect()
}

/// Brings the window forward. False when Windows would not.
pub fn raise(hwnd: isize) -> bool {
    bring(HWND(hwnd as _))
}

fn windows(path: &str) -> Vec<HWND> {
    apps::windows_of(&apps::open_windows(), path).map(|h| HWND(h as _)).collect()
}

/// Brings the app's front window forward. False when it has none.
pub fn show(path: &str) -> bool {
    windows(path).first().is_some_and(|h| bring(*h))
}

fn bring(hwnd: HWND) -> bool {
    // SAFETY: calls on another program's window, which may be gone by now. The click that led here
    // lets this process hand the foreground over.
    unsafe {
        // A window with more rights than ours, as of a program that runs as administrator or of Windows' question for
        // one, is not to be restored by us. Windows does it when asked to switch there.
        if IsIconic(hwnd).as_bool() && !ShowWindowAsync(hwnd, SW_RESTORE).as_bool() {
            SwitchToThisWindow(hwnd, true);
            return true;
        }
        SetForegroundWindow(hwnd).as_bool()
    }
}

/// Brings forward the one of its windows that was longest not in use.
pub fn next(path: &str) {
    if let Some(&hwnd) = windows(path).last() {
        bring(hwnd);
    }
}

/// Whether one of its windows is not minimised.
pub fn stands(path: &str) -> bool {
    // SAFETY: a plain query.
    windows(path).iter().any(|h| !unsafe { IsIconic(*h) }.as_bool())
}

pub fn minimize(path: &str) {
    for hwnd in windows(path) {
        // SAFETY: as above.
        let mut class = [0u16; 16];
        // SAFETY: a query, a post and a request to a window that may be gone.
        unsafe {
            let n = GetClassNameW(hwnd, &mut class) as usize;
            // Ours shrink with a motion of their own when told like this.
            if String::from_utf16_lossy(&class[..n]).starts_with("meniscus.") {
                let _ = PostMessageW(Some(hwnd), WM_SYSCOMMAND, WPARAM(SC_MINIMIZE as usize), LPARAM(0));
            } else {
                let _ = ShowWindowAsync(hwnd, SW_MINIMIZE);
            }
        }
    }
}

/// Asks its windows to close, as their own close buttons do: they may still ask to save.
pub fn close(path: &str) {
    for hwnd in windows(path) {
        // SAFETY: as above.
        let _ = unsafe { PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0)) };
    }
}

/// How many windows it has.
pub fn count(path: &str) -> usize {
    windows(path).len()
}

/// One of its windows.
pub fn window(path: &str) -> isize {
    windows(path).first().map_or(0, |h| h.0 as isize)
}

/// Ends its programs at once, answering or not. `others`: the paths of the other apps: a program
/// that has windows of theirs too is asked to close its own instead.
pub fn end(path: &str, others: &[String]) {
    let all = apps::open_windows();
    let of = |p: &str| apps::windows_of(&all, p).collect::<Vec<_>>();
    let (mine, theirs) = (of(path), others.iter().filter(|o| *o != path).flat_map(|o| of(o)).collect::<Vec<_>>());
    std::thread::spawn(move || taskbar::end_task(&mine, &theirs));
}

/// Starts it with all rights: Windows asks first.
/// One of the things Windows offers for this kind of file, by the name it is called among programs.
pub fn verb(path: &str, verb: &'static str) {
    let path = path.to_string();
    std::thread::spawn(move || drop(start::sources::shell_execute(&path, Some(verb), None)));
}

pub fn admin(path: &str) {
    let path = path.to_string();
    // SAFETY: a plain call.
    let _ = unsafe { AllowSetForegroundWindow(ASFW_ANY) };
    std::thread::spawn(move || drop(start::sources::shell_execute(&path, Some("runas"), None)));
}

#[cfg(test)]
mod tests {
    use super::{Start, far, is_of, is_task_manager};

    #[test]
    fn what_lies_on_another_computer_is_known_by_its_path() {
        for p in [r"\\server\share\a.txt", r"\\?\UNC\server\share\a.txt"] {
            assert!(far(p), "{p}");
        }
        for p in [r"C:\Windows", r"\\?\C:\Windows", r"\\.\pipe\a", "meniscus:files", "ms-settings:about", "", "é", "ü:x"] {
            assert!(!far(p), "{p}");
        }
    }

    /// The part of the one below that has few rights.
    #[test]
    #[ignore = "part of a_window_with_more_rights_is_restored"]
    fn with_few_rights() {
        use super::*;
        let h = HWND(std::env::var("MENISCUS_BRING").unwrap().parse::<isize>().unwrap() as _);
        // SAFETY: a request about a window of the test that started this.
        println!("refused: {}", !unsafe { ShowWindowAsync(h, SW_RESTORE) }.as_bool());
        println!("brought: {}", bring(h));
    }

    /// Windows keeps a program with few rights from our window as it keeps us from one that runs as administrator.
    #[test]
    #[ignore = "takes the foreground for a moment"]
    fn a_window_with_more_rights_is_restored() {
        use super::*;
        let copy = std::env::current_exe().unwrap().with_file_name("few-rights.exe");
        std::fs::copy(std::env::current_exe().unwrap(), &copy).unwrap();
        assert!(std::process::Command::new("icacls").arg(&copy).args(["/setintegritylevel", "low"]).output().unwrap().status.success());
        // SAFETY: a window and messages of this thread.
        unsafe {
            let before = GetForegroundWindow();
            let h = CreateWindowExW(WS_EX_TOOLWINDOW, windows_core::w!("Static"), windows_core::w!("test"), WS_OVERLAPPEDWINDOW | WS_VISIBLE, 0, 0, 200, 100, None, None, None, None).unwrap();
            let _ = ShowWindow(h, SW_MINIMIZE);
            assert!(IsIconic(h).as_bool());
            let mut other = std::process::Command::new(&copy).args(["with_few_rights", "--ignored", "--nocapture"]).env("MENISCUS_BRING", (h.0 as isize).to_string()).spawn().unwrap();
            let _ = AllowSetForegroundWindow(other.id());
            let end = std::time::Instant::now() + std::time::Duration::from_secs(3);
            let mut m = MSG::default();
            while std::time::Instant::now() < end && IsIconic(h).as_bool() {
                while PeekMessageW(&mut m, None, 0, 0, PM_REMOVE).as_bool() {
                    DispatchMessageW(&m);
                }
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
            let restored = !IsIconic(h).as_bool();
            println!("in front: {}", GetForegroundWindow() == h);
            let _ = other.wait();
            let _ = DestroyWindow(h);
            let _ = SetForegroundWindow(before);
            let _ = std::fs::remove_file(&copy);
            assert!(restored);
        }
    }

    /// Asks Windows' own list of apps: nothing is started.
    #[test]
    fn task_manager_is_known_however_it_is_named() {
        // SAFETY: COM of this test's thread.
        let _ = unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_APARTMENTTHREADED) };
        assert!(is_task_manager(&Start::Path(r"C:\Windows\System32\Taskmgr.exe".into())));
        assert!(is_task_manager(&Start::Id("Microsoft.AutoGenerated.{923DD477-5846-686B-A659-0FCCD73851A8}".into())));
        assert!(!is_task_manager(&Start::Id("Microsoft.AutoGenerated.{C1C6F8AC-40A3-0F5C-146F-65A9DC70BBB4}".into())));
        assert!(!is_task_manager(&Start::Path("notepad".into())));
    }

    #[test]
    fn a_window_is_found_for_the_app_the_launcher_lists() {
        let none = Vec::new;
        assert!(is_of("Contoso.App_1!App", r"shell:appsfolder\contoso.app_1!app", none));
        assert!(is_of("Microsoft.Windows.Explorer", "meniscus:files", none));
        assert!(is_of("Helium.Browser", r"c:\apps\helium\chrome.exe", || vec!["helium.browser".into()]));
        assert!(!is_of("Helium.Browser", r"c:\apps\other\other.exe", || vec![r"c:\apps\other\other.exe".into()]));
    }
}

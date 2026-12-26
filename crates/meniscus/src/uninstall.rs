//! Uninstalling an app from its menu: finds what the app itself left with Windows for that, and runs it.
//! What cannot be told for sure is not offered: the wrong app would be gone.

mod left;

use crate::open::Start;
use ui::alert::{Alert, Tone};
use ui::{Rect, Ui};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use windows::Management::Deployment::PackageManager;
use windows::ApplicationModel::PackageSignatureKind;
use windows::Win32::Foundation::{CloseHandle, ERROR_CANCELLED, ERROR_SUCCESS, HWND, LPARAM, WPARAM};
use windows::Win32::Storage::EnhancedStorage::PKEY_Link_TargetParsingPath;
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoTaskMemFree, CoUninitialize};
use windows::Win32::System::Registry::*;
use windows::Win32::System::Threading::{GetExitCodeProcess, INFINITE, WaitForSingleObject};
use windows::Win32::UI::Shell::{IShellItem2, SEE_MASK_NOASYNC, SEE_MASK_NOCLOSEPROCESS, SHCreateItemFromParsingName, SHELLEXECUTEINFOW, ShellExecuteExW};
use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, SW_SHOWNORMAL};
use windows_core::{HSTRING, PCWSTR, PWSTR};

const LISTS: [(HKEY, &str); 3] = [
    (HKEY_CURRENT_USER, r"Software\Microsoft\Windows\CurrentVersion\Uninstall"),
    (HKEY_LOCAL_MACHINE, r"Software\Microsoft\Windows\CurrentVersion\Uninstall"),
    (HKEY_LOCAL_MACHINE, r"Software\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall"),
];
/// How long an uninstaller that went on by itself may still take until the app is gone.
const GOES_ON: Duration = Duration::from_secs(180);
/// Programs that run others: where they lie says nothing about the app.
const HOSTS: [&str; 14] = [
    "chrome_proxy.exe", "msedge_proxy.exe", "brave_proxy.exe", "java.exe", "javaw.exe", "python.exe", "pythonw.exe", "cmd.exe", "powershell.exe", "pwsh.exe", "wscript.exe", "mmc.exe", "rundll32.exe", "msiexec.exe",
];

/// What the PC is worse off without: parts of Windows, its protection, and where apps come from.
const KEPT: [&str; 4] = ["MicrosoftWindows.", "Microsoft.SecHealthUI_", "Microsoft.WindowsStore_", "Microsoft.DesktopAppInstaller_"];

/// One entry of Windows' list of installed programs.
#[derive(Clone, Debug, Default, PartialEq)]
struct Listed {
    root: isize,
    key: String,
    name: String,
    icon: String,
    place: String,
    command: String,
    quiet: String,
}

#[derive(Clone, Debug, PartialEq)]
enum How {
    /// The program's own uninstaller.
    Own(Listed),
    /// An app of the Store, by its family.
    Package(String),
}

/// An app that can be uninstalled.
#[derive(Clone, Debug, PartialEq)]
pub struct Removal {
    /// What will be gone, as Windows lists it.
    pub name: String,
    how: How,
}

impl Removal {
    pub fn question(&self, ui: &Ui) -> Alert<bool> {
        let about = "The app and what it keeps for itself will be removed from this PC. You can\u{2019}t undo this.";
        Alert::new(ui, Rect::default(), format!("Uninstall {}?", self.name), about, [("Cancel", Tone::Cancel, false), ("Uninstall", Tone::Red, true)])
    }
}

fn low(p: &str) -> String {
    p.trim().trim_matches('"').trim_end_matches('\\').replace('/', r"\").to_lowercase()
}

/// A folder that belongs to one program alone, not one all of them share.
fn own_folder(dir: &str) -> bool {
    let shared = ["ProgramFiles", "ProgramFiles(x86)", "ProgramData", "LOCALAPPDATA", "APPDATA", "USERPROFILE", "SystemRoot"].iter().filter_map(|v| std::env::var(v).ok()).map(|p| low(&p));
    let mut shared = shared.chain(std::env::var("LOCALAPPDATA").ok().map(|p| low(&p) + r"\programs"));
    let windows = std::env::var("SystemRoot").map(|p| low(&p) + r"\").unwrap_or_default();
    dir.get(1..3) == Some(r":\") && dir.len() > 3 && !shared.any(|s| s == dir || s.starts_with(&format!(r"{dir}\"))) && (windows.is_empty() || !dir.starts_with(&windows))
}

fn within(exe: &str, dir: &str) -> bool {
    own_folder(dir) && exe.strip_prefix(dir).is_some_and(|rest| rest.starts_with('\\'))
}

/// Which entry is this app, if that is sure: by its full name, else by where its program lies.
fn matching<'a>(name: &str, exe: Option<&str>, all: &'a [Listed]) -> Option<&'a Listed> {
    let name = name.trim().to_lowercase();
    let exe = exe.map(low).filter(|e| !e.rsplit('\\').next().is_some_and(|f| HOSTS.contains(&f)));
    let icon = |l: &Listed| low(l.icon.rsplit_once(',').filter(|(_, n)| n.trim().parse::<i32>().is_ok()).map_or(&*l.icon, |(p, _)| p));
    // How much speaks for it: its very program, or the folder it lies in, the deeper the better.
    let lies = |l: &Listed| -> usize {
        let Some(exe) = &exe else { return 0 };
        if own_folder(exe) && icon(l) == *exe {
            return 1000;
        }
        let remover = split(&l.command).map(|(p, _)| p).filter(|p| !p.to_lowercase().ends_with("msiexec.exe"));
        let beside = remover.as_deref().and_then(|p| Path::new(p).parent()).map(|p| low(&p.to_string_lossy()));
        // Installers that keep all their uninstallers in one place say nothing by it.
        [Some(low(&l.place)), beside].into_iter().flatten().filter(|d| within(exe, d)).map(|d| d.len()).max().unwrap_or(0)
    };
    let called = |l: &Listed| l.name.trim().to_lowercase() == name;
    let mut found: Vec<(bool, usize, &Listed)> = all.iter().map(|l| (called(l), lies(l), l)).filter(|f| f.0 || f.1 > 0).collect();
    found.sort_by_key(|f| std::cmp::Reverse((f.0, f.1)));
    match found[..] {
        [] => None,
        [one] => Some(one.2),
        // Two that are as likely as each other: none of them.
        [a, b, ..] => ((a.0, a.1) != (b.0, b.1) || a.2.command.eq_ignore_ascii_case(&b.2.command)).then_some(a.2),
    }
}

/// A command line in its program and the rest. Many are written without the marks their spaces need.
fn split(line: &str) -> Option<(String, String)> {
    let line = line.trim();
    if let Some(rest) = line.strip_prefix('"') {
        let (p, args) = rest.split_once('"')?;
        return Some((p.into(), args.trim().into()));
    }
    let end = line.to_ascii_lowercase().match_indices(".exe").map(|(i, _)| i + 4).find(|&i| line[i..].is_empty() || line[i..].starts_with(' '))?;
    Some((line[..end].into(), line[end..].trim().into()))
}

/// What to run. Windows' installer is asked to remove: its entries often say "change" instead.
fn ready(l: &Listed, quiet: bool) -> Option<(String, String)> {
    let line = if quiet { &l.quiet } else { &l.command };
    let (program, args) = split(line)?;
    if program.to_lowercase().ends_with("msiexec.exe") || program.eq_ignore_ascii_case("msiexec") {
        let id = args.find('{').and_then(|a| args[a..].find('}').map(|b| args[a..=a + b].to_string()))?;
        // Asked already: only how far it is, no questions.
        return Some(("msiexec.exe".into(), format!("/x {id} /qb! /norestart")));
    }
    Some((program, args))
}

fn text(key: HKEY, name: &str) -> String {
    let mut b = [0u16; 2048];
    let mut len = size_of_val(&b) as u32;
    // SAFETY: reads a string into a buffer of its length.
    let r = unsafe { RegGetValueW(key, None, &HSTRING::from(name), RRF_RT_REG_SZ, None, Some(b.as_mut_ptr().cast()), Some(&mut len)) };
    if r == ERROR_SUCCESS { String::from_utf16_lossy(&b[..(len as usize / 2).saturating_sub(1)]) } else { String::new() }
}

fn on(key: HKEY, name: &str) -> bool {
    let (mut v, mut len) = (0u32, 4u32);
    // SAFETY: reads a number into a local.
    let r = unsafe { RegGetValueW(key, None, &HSTRING::from(name), RRF_RT_REG_DWORD, None, Some((&raw mut v).cast()), Some(&mut len)) };
    r == ERROR_SUCCESS && v == 1
}

fn listed() -> Vec<Listed> {
    let mut all = Vec::new();
    for (root, path) in LISTS {
        // SAFETY: keys opened and closed here, names read into a buffer of the length told.
        unsafe {
            let mut list = HKEY::default();
            if RegOpenKeyExW(root, &HSTRING::from(path), None, KEY_READ, &mut list) != ERROR_SUCCESS {
                continue;
            }
            for i in 0.. {
                let mut b = [0u16; 256];
                let mut n = b.len() as u32;
                if RegEnumKeyExW(list, i, Some(PWSTR(b.as_mut_ptr())), &mut n, None, None, None, None) != ERROR_SUCCESS {
                    break;
                }
                let name = String::from_utf16_lossy(&b[..n as usize]);
                let mut key = HKEY::default();
                if RegOpenKeyExW(list, &HSTRING::from(&name), None, KEY_READ, &mut key) != ERROR_SUCCESS {
                    continue;
                }
                let l = Listed {
                    root: root.0 as isize,
                    key: format!(r"{path}\{name}"),
                    name: text(key, "DisplayName"),
                    icon: text(key, "DisplayIcon"),
                    place: text(key, "InstallLocation"),
                    command: text(key, "UninstallString"),
                    quiet: text(key, "QuietUninstallString"),
                };
                // Parts of others, updates and what may not be removed.
                let whole = !on(key, "SystemComponent") && !on(key, "NoRemove") && text(key, "ParentKeyName").is_empty();
                let _ = RegCloseKey(key);
                if whole && !l.name.is_empty() && ready(&l, false).is_some() {
                    all.push(l);
                }
            }
            let _ = RegCloseKey(list);
        }
    }
    all
}

impl Listed {
    fn there(&self) -> bool {
        let mut key = HKEY::default();
        // SAFETY: a key opened and closed here.
        unsafe {
            let there = RegOpenKeyExW(HKEY(self.root as _), &HSTRING::from(&self.key), None, KEY_READ, &mut key) == ERROR_SUCCESS;
            if there {
                let _ = RegCloseKey(key);
            }
            there
        }
    }
}

/// The program an app of Windows' list starts.
fn target(id: &str) -> Option<String> {
    // SAFETY: a property of a shell item of this thread's apartment; the string is given back.
    unsafe {
        let item: IShellItem2 = SHCreateItemFromParsingName(&HSTRING::from(format!(r"shell:AppsFolder\{id}")), None).ok()?;
        let p = item.GetString(&PKEY_Link_TargetParsingPath).ok()?;
        let s = p.to_string().ok();
        CoTaskMemFree(Some(p.0.cast()));
        s.filter(|s| s.get(1..3) == Some(r":\"))
    }
}

/// The app's family, if it is a packaged one that may go, and the name of it all where it holds several apps. What Windows itself is made of may not.
fn package(id: &str) -> Option<(String, Option<String>)> {
    let family = id.split_once('!')?.0.to_string();
    let all = PackageManager::new().ok()?.FindPackagesByUserSecurityIdPackageFamilyName(&HSTRING::new(), &HSTRING::from(&family)).ok()?;
    let one = all.into_iter().next()?;
    let own = one.SignatureKind().is_ok_and(|k| k == PackageSignatureKind::System);
    if own || KEPT.iter().any(|k| family.starts_with(k)) {
        return None;
    }
    // With several apps in one, the question names what goes, not the one of them that was clicked.
    let many = one.GetAppListEntries().is_ok_and(|l| l.Size().unwrap_or(0) > 1);
    let whole = if many { one.DisplayName().ok().map(|n| n.to_string()).filter(|n| !n.is_empty()) } else { None };
    Some((family, whole))
}

/// How this app can be uninstalled. None for what cannot be, or not for sure.
pub fn of(name: &str, start: &Start) -> Option<Removal> {
    let exe = match start {
        Start::Path(p) if p.starts_with("meniscus:") => return None,
        Start::Path(p) => p.to_lowercase().ends_with(".exe").then(|| p.clone()),
        Start::Id(id) if id.contains('!') && !id.contains('\\') => return package(id).map(|(f, whole)| Removal { name: whole.unwrap_or_else(|| name.into()), how: How::Package(f) }),
        Start::Id(id) => target(id),
    };
    // This very program is not taken away from under itself.
    if exe.as_deref().is_some_and(|e| std::env::current_exe().is_ok_and(|me| me.as_os_str().eq_ignore_ascii_case(e))) {
        return None;
    }
    let all = listed();
    matching(name, exe.as_deref(), &all).map(|l| Removal { name: l.name.clone(), how: How::Own(l.clone()) })
}

enum End {
    Gone,
    /// The user thought better of it, there or as Windows asked for permission.
    Left,
    Failed,
}

/// Runs it and waits. Its exit code, or none if the user did not let it.
fn run(program: &str, args: &str) -> Result<u32, bool> {
    let (file, args) = (HSTRING::from(program), HSTRING::from(args));
    let dir = HSTRING::from(Path::new(program).parent().map(PathBuf::from).unwrap_or_default().as_os_str());
    let mut info = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC,
        lpFile: PCWSTR(file.as_ptr()),
        lpParameters: PCWSTR(args.as_ptr()),
        lpDirectory: PCWSTR(dir.as_ptr()),
        nShow: SW_SHOWNORMAL.0,
        ..Default::default()
    };
    // SAFETY: strings that live through the call, and a process handle that is closed here.
    unsafe {
        ShellExecuteExW(&mut info).map_err(|e| e.code() == ERROR_CANCELLED.to_hresult())?;
        if info.hProcess.is_invalid() {
            return Ok(0);
        }
        WaitForSingleObject(info.hProcess, INFINITE);
        let mut code = 0;
        let _ = GetExitCodeProcess(info.hProcess, &mut code);
        let _ = CloseHandle(info.hProcess);
        Ok(code)
    }
}

/// Many copy themselves away and go on from there.
fn goes(l: &Listed, most: Duration) -> bool {
    let began = Instant::now();
    while l.there() {
        if began.elapsed() > most {
            return false;
        }
        std::thread::sleep(Duration::from_millis(400));
    }
    true
}

fn own(l: &Listed) -> End {
    // The question was asked already: without another one, where the program knows how.
    if let Some((program, args)) = ready(l, true) {
        match run(&program, &args) {
            Ok(0) => return if goes(l, GOES_ON) { End::Gone } else { End::Failed },
            Err(true) => return End::Left,
            // It could not without a window.
            _ if goes(l, Duration::from_secs(2)) => return End::Gone,
            _ => {}
        }
    }
    let Some((program, args)) = ready(l, false) else { return End::Failed };
    match run(&program, &args) {
        // Its own window may have been closed with "No", or it goes on by itself: only the list tells.
        // 1602 is the installer's word for that the user ended it.
        Ok(1602) | Err(true) => End::Left,
        Ok(_) => if goes(l, GOES_ON) { End::Gone } else { End::Left },
        Err(false) => End::Failed,
    }
}

fn packaged(family: &str) -> windows_core::Result<()> {
    let all = PackageManager::new()?;
    for p in all.FindPackagesByUserSecurityIdPackageFamilyName(&HSTRING::new(), &HSTRING::from(family))? {
        let done = all.RemovePackageAsync(&p.Id()?.FullName()?)?.join()?;
        done.ExtendedErrorCode()?.ok()?;
    }
    Ok(())
}

/// Uninstalls it on a thread of its own, with a card once it takes a while. `msg` is posted when it is gone.
pub fn go(what: Removal, hwnd: HWND, msg: u32) {
    let to = hwnd.0 as isize;
    std::thread::spawn(move || {
        // SAFETY: an apartment of this thread.
        let com = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }.is_ok();
        let card = crate::job::Job::start(format!("Uninstalling {}", what.name), &crate::busy::post());
        card.0.cannot_end();
        let end = match &what.how {
            How::Own(l) => own(l),
            How::Package(f) => if packaged(f).is_ok() { End::Gone } else { End::Failed },
        };
        if let (How::Own(l), End::Gone) = (&what.how, &end)
            && left::sweep(r"Software\Classes", &left::folders(l)) > 0
        {
            crate::defaults::told();
        }
        drop(card);
        match end {
            // SAFETY: a post without pointers to our own window.
            End::Gone => drop(unsafe { PostMessageW(Some(HWND(to as _)), msg, WPARAM(0), LPARAM(0)) }),
            End::Left => {}
            End::Failed => {
                let name = what.name.clone();
                crate::busy::failed(format!("\u{201c}{name}\u{201d} could not be uninstalled. Close it if it is open and try again."), Some(Box::new(move || go(what, HWND(to as _), msg))));
            }
        }
        if com {
            // SAFETY: opened above.
            unsafe { CoUninitialize() };
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn l(name: &str, icon: &str, place: &str, command: &str) -> Listed {
        Listed { name: name.into(), icon: icon.into(), place: place.into(), command: command.into(), ..Default::default() }
    }

    #[test]
    fn only_the_very_app_is_found() {
        let all = [
            l("rustyfiles", r"C:\Users\a\AppData\Local\rustyfiles\current\rustyfiles.exe", r"C:\Users\a\AppData\Local\rustyfiles", r#""C:\Users\a\AppData\Local\rustyfiles\Update.exe" --uninstall"#),
            l("Google Chrome", r"D:\Apps\Google\Chrome\chrome.exe,0", r"D:\Apps\Google\Chrome", r#""D:\Apps\Google\Chrome\setup.exe" --uninstall"#),
            l("Java 21", "", r"D:\Apps\Java", "MsiExec.exe /X{AB}"),
            l("Suite", "", r"D:\Apps", r"D:\Apps\remove.exe"),
            l("Suite Tool", "", r"D:\Apps\Tool\", r"D:\Apps\Tool\unins000.exe"),
            l("Wide open", "", r"C:\", r"C:\Windows\remove.exe"),
        ];
        let is = |name: &str, exe: Option<&str>| matching(name, exe, &all).map(|l| l.name.as_str());
        assert_eq!(is("RustyFiles", None), Some("rustyfiles"));
        assert_eq!(is("Another name", Some(r"C:\Users\a\AppData\Local\rustyfiles\current\rustyfiles.exe")), Some("rustyfiles"));
        assert_eq!(is("Files", Some(r"C:\Users\a\AppData\Local\rustyfiles2\x.exe")), None);
        // The deepest folder is the app's own.
        assert_eq!(is("Tool", Some(r"d:\apps\tool\bin\tool.exe")), Some("Suite Tool"));
        // A web app of the browser is not the browser, a game that runs on Java is not Java.
        assert_eq!(is("My web app", Some(r"D:\Apps\Google\Chrome\chrome_proxy.exe")), None);
        assert_eq!(is("A game", Some(r"D:\Apps\Java\bin\javaw.exe")), None);
        // Not everything on the disk belongs to the one that says so.
        assert_eq!(is("Something", Some(r"C:\Else\x.exe")), None);
        assert_eq!(is("Nothing", None), None);
        // Two that are as likely.
        let twice = [l("App", "", "", "a.exe"), l("App", "", "", "b.exe")];
        assert_eq!(matching("App", None, &twice), None);
    }

    #[test]
    fn shared_folders_belong_to_nobody() {
        for v in ["ProgramFiles", "LOCALAPPDATA", "APPDATA", "SystemRoot", "USERPROFILE"] {
            assert!(!own_folder(&low(&std::env::var(v).unwrap())), "{v}");
        }
        assert!(!own_folder(&low(&(std::env::var("SystemRoot").unwrap() + r"\System32"))));
        assert!(!own_folder(r"c:\users") && !own_folder("c:") && !own_folder("") && !own_folder(r"c:\"));
        assert!(own_folder(&low(&(std::env::var("LOCALAPPDATA").unwrap() + r"\Programs\One"))));
    }

    #[test]
    fn commands_are_read_as_they_are_written() {
        let is = |s: &str| split(s).map(|(a, b)| format!("{a}|{b}"));
        assert_eq!(is(r#""C:\A b\u.exe" --uninstall --x"#).as_deref(), Some(r"C:\A b\u.exe|--uninstall --x"));
        assert_eq!(is(r"C:\A b\u.exe /S").as_deref(), Some(r"C:\A b\u.exe|/S"));
        assert_eq!(is(r"C:\a.exe.old\u.exe").as_deref(), Some(r"C:\a.exe.old\u.exe|"));
        assert_eq!(is("nothing to run"), None);
        // "Change" becomes "remove".
        let m = l("M", "", "", "MsiExec.exe /I{12-AB}");
        assert_eq!(ready(&m, false), Some(("msiexec.exe".into(), "/x {12-AB} /qb! /norestart".into())));
        assert_eq!(ready(&m, true), None);
    }

    /// Uninstalls the app named in MENISCUS_UNINSTALL, for real, the way the menu does after its question.
    #[test]
    #[ignore = "uninstalls an app"]
    fn one_goes() {
        let Ok(name) = std::env::var("MENISCUS_UNINSTALL") else { return };
        // SAFETY: an apartment of this thread.
        let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
        let a = start::apps::load(16).unwrap().into_iter().find(|a| a.name == name).expect("in the launcher");
        let r = of(&a.name, &Start::Id(a.aumid.clone())).expect("offered");
        let How::Own(l) = &r.how else { panic!("a packaged one") };
        println!("{}: {:?}", r.name, ready(l, true).or_else(|| ready(l, false)));
        let t = Instant::now();
        assert!(matches!(own(l), End::Gone));
        println!("gone after {} ms", t.elapsed().as_millis());
        assert!(!start::apps::load(16).unwrap().iter().any(|a| a.name == name), "still among the apps");
    }

    /// What this PC's apps would run. Nothing is run.
    #[test]
    #[ignore = "reads the apps of this PC"]
    fn apps_of_this_pc() {
        // SAFETY: an apartment of this thread.
        let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
        for a in start::apps::load(16).unwrap() {
            let t = Instant::now();
            let r = of(&a.name, &Start::Id(a.aumid.clone()));
            let how = r.as_ref().map(|r| match &r.how { How::Own(l) => format!("{} | {:?} | {:?}", r.name, ready(l, true), ready(l, false)), How::Package(f) => format!("package {f}") });
            println!("{:>4} ms  {:<36} {}", t.elapsed().as_millis(), a.name, how.unwrap_or("-".into()));
        }
    }
}

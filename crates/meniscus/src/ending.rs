//! `end <name>` in the launcher: the programs of the user's by that name, to be ended with all their
//! processes. Windows' own are never offered. Processes are looked at only once such a word was typed.

use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::System::Diagnostics::ToolHelp::{CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS};
use windows::Win32::System::ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS_EX2};
use windows::Win32::System::RemoteDesktop::ProcessIdToSessionId;
use windows::Win32::System::Threading::{GetCurrentProcessId, OpenProcess, PROCESS_ACCESS_RIGHTS, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_TERMINATE, QueryFullProcessImageNameW, TerminateProcess};
use windows_core::PWSTR;

/// One process of the user's that could be ended.
#[derive(Clone, Debug, PartialEq)]
pub struct Proc {
    pub pid: u32,
    /// Its program's file.
    pub path: String,
    /// What its maker calls it.
    pub name: String,
    pub bytes: u64,
}

/// A program with all its processes.
#[derive(Clone, Debug, PartialEq)]
pub struct Target {
    pub name: String,
    pub path: String,
    pub pids: Vec<u32>,
    pub bytes: u64,
}

/// The name asked for, if the line asks to end something.
pub fn asked(q: &str) -> Option<String> {
    let (word, rest) = q.trim().split_once(' ')?;
    let rest = rest.trim().to_lowercase();
    (["end", "kill"].iter().any(|w| word.eq_ignore_ascii_case(w)) && rest.len() > 1).then_some(rest)
}

/// Whether a program is part of Windows, by where it lies and what it is called.
pub fn windows_own(path: &str, windows: &str) -> bool {
    let path = path.to_lowercase();
    let file = path.rsplit('\\').next().unwrap_or_default();
    path.starts_with(&format!("{}\\", windows.to_lowercase()))
        || [r"\windows defender", r"\microsoft\edgewebview\", r"\windowsapps\microsoft.windows.", r"\windowsapps\microsoftwindows."].iter().any(|p| path.contains(p))
        || ["explorer.exe", "applicationframehost.exe", "dwm.exe", "csrss.exe", "winlogon.exe", "lsass.exe", "services.exe", "svchost.exe"].contains(&file)
}

/// The programs that fit `asked`: its name or its file's holds it. Those that begin with it first.
pub fn offers(all: &[Proc], asked: &str) -> Vec<Target> {
    let stem = |p: &str| p.rsplit('\\').next().unwrap_or_default().to_lowercase().trim_end_matches(".exe").to_string();
    let mut out: Vec<Target> = Vec::new();
    for p in all.iter().filter(|p| p.name.to_lowercase().contains(asked) || stem(&p.path).contains(asked)) {
        match out.iter_mut().find(|t| t.path.eq_ignore_ascii_case(&p.path)) {
            Some(t) => {
                t.pids.push(p.pid);
                t.bytes += p.bytes;
            }
            None => out.push(Target { name: p.name.clone(), path: p.path.clone(), pids: vec![p.pid], bytes: p.bytes }),
        }
    }
    out.sort_by_key(|t| (!t.name.to_lowercase().starts_with(asked) && !stem(&t.path).starts_with(asked), std::cmp::Reverse(t.bytes)));
    out.truncate(5);
    out
}

/// What the row says beside the name.
pub fn told(t: &Target) -> String {
    let n = t.pids.len();
    let memory = crate::files::folder::bytes(t.bytes);
    if n == 1 { memory } else { format!("{n} processes  \u{b7}  {memory}") }
}

pub fn open(pid: u32, how: PROCESS_ACCESS_RIGHTS) -> Option<HANDLE> {
    // SAFETY: a handle the caller closes.
    unsafe { OpenProcess(how, false, pid) }.ok()
}

pub fn path_of(h: HANDLE) -> Option<String> {
    let mut buf = [0u16; 1024];
    let mut len = buf.len() as u32;
    // SAFETY: a buffer of the length told.
    unsafe { QueryFullProcessImageNameW(h, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut len) }.ok()?;
    Some(String::from_utf16_lossy(&buf[..len as usize]))
}

/// What the process holds for itself, or all it has in memory where Windows does not say.
pub fn holds(h: HANDLE) -> u64 {
    let mut m = PROCESS_MEMORY_COUNTERS_EX2 { cb: size_of::<PROCESS_MEMORY_COUNTERS_EX2>() as u32, ..Default::default() };
    // SAFETY: a query into a local of the size told.
    let new = unsafe { GetProcessMemoryInfo(h, (&raw mut m).cast(), m.cb) }.is_ok();
    if new {
        return m.PrivateWorkingSetSize as u64;
    }
    m.cb = size_of::<windows::Win32::System::ProcessStatus::PROCESS_MEMORY_COUNTERS>() as u32;
    // SAFETY: as above; the older form is the beginning of the newer.
    let _ = unsafe { GetProcessMemoryInfo(h, (&raw mut m).cast(), m.cb) };
    m.WorkingSetSize as u64
}

/// Every process of this session that is neither Windows' nor ours.
pub fn processes() -> Vec<Proc> {
    let windows = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into());
    let own = std::env::current_exe().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default();
    let mut names = std::collections::HashMap::<String, String>::new();
    let mut out = Vec::new();
    // SAFETY: a snapshot of our own, read with a sized entry and closed.
    unsafe {
        let mut mine = 0;
        let _ = ProcessIdToSessionId(GetCurrentProcessId(), &mut mine);
        let Ok(all) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else { return out };
        let mut entry = PROCESSENTRY32W { dwSize: size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
        let mut more = Process32FirstW(all, &mut entry).is_ok();
        while more {
            let pid = entry.th32ProcessID;
            more = Process32NextW(all, &mut entry).is_ok();
            let mut session = 0;
            if ProcessIdToSessionId(pid, &mut session).is_err() || session != mine {
                continue;
            }
            let Some(h) = open(pid, PROCESS_QUERY_LIMITED_INFORMATION) else { continue };
            let path = path_of(h).filter(|p| !windows_own(p, &windows) && !p.eq_ignore_ascii_case(&own));
            if let Some(path) = path {
                let name = names.entry(path.clone()).or_insert_with(|| {
                    let file = std::path::Path::new(&path).file_stem().unwrap_or_default().to_string_lossy().into_owned();
                    crate::art::called(file, &path)
                });
                out.push(Proc { pid, name: name.clone(), bytes: holds(h), path: path.clone() });
            }
            let _ = CloseHandle(h);
        }
        let _ = CloseHandle(all);
    }
    out
}

/// Ends them, each only if its number still belongs to the program that was offered.
pub fn end(t: &Target) {
    for &pid in &t.pids {
        let Some(h) = open(pid, PROCESS_TERMINATE | PROCESS_QUERY_LIMITED_INFORMATION) else { continue };
        // SAFETY: our own handle, closed here.
        unsafe {
            if path_of(h).is_some_and(|p| p.eq_ignore_ascii_case(&t.path)) {
                let _ = TerminateProcess(h, 1);
            }
            let _ = CloseHandle(h);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(pid: u32, path: &str, name: &str, bytes: u64) -> Proc {
        Proc { pid, path: path.into(), name: name.into(), bytes }
    }

    #[test]
    fn a_program_is_offered_once_with_all_of_it() {
        let all = [
            p(1, r"C:\a\chrome.exe", "Google Chrome", 100),
            p(2, r"C:\a\Chrome.exe", "Google Chrome", 50),
            p(3, r"C:\b\chromedriver.exe", "chromedriver", 500),
            p(4, r"C:\c\other.exe", "Other", 1),
        ];
        let got: Vec<_> = offers(&all, "chrome").into_iter().map(|t| (t.name, t.pids, t.bytes)).collect();
        assert_eq!(got, [("chromedriver".into(), vec![3], 500), ("Google Chrome".into(), vec![1, 2], 150)]);
        assert_eq!(offers(&all, "google").len(), 1);
        assert_eq!([asked("end chrome"), asked("Kill  Chrome "), asked("end c"), asked("ending x"), asked("chrome")], [Some("chrome".into()), Some("chrome".into()), None, None, None]);
    }

    #[test]
    fn windows_is_never_offered() {
        let own = |p| windows_own(p, r"C:\Windows");
        assert!([r"c:\windows\system32\cmd.exe", r"C:\Windows\explorer.exe", r"C:\ProgramData\Microsoft\Windows Defender\x\MsMpEng.exe", r"D:\x\dwm.exe"].into_iter().all(own));
        assert!(![r"C:\Program Files\App\app.exe", r"C:\Windows.old\app.exe"].into_iter().any(own));
    }

    /// Looks only: what runs now holds none of Windows' own, and not this test.
    #[test]
    #[ignore = "reads the processes of this PC"]
    fn what_runs_is_read() {
        let t = std::time::Instant::now();
        let all = processes();
        println!("{} processes in {:?}", all.len(), t.elapsed());
        assert!(all.iter().all(|p| !windows_own(&p.path, r"C:\Windows") && p.pid != std::process::id()));
    }
}

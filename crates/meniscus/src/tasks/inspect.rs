//! What a program that stopped answering waits for, and a picture of its memory in a file.

use super::procs::{self, Handle, Proc};
use std::path::{Path, PathBuf};
use windows::Win32::Storage::FileSystem::{CREATE_NEW, CreateFileW, FILE_ATTRIBUTE_NORMAL, FILE_SHARE_NONE};
use windows::Win32::System::Diagnostics::Debug::*;
use windows::Win32::System::Threading::{OpenProcess, PROCESS_DUP_HANDLE, PROCESS_QUERY_INFORMATION, PROCESS_VM_READ};
use windows::Win32::UI::Shell::{FOLDERID_Documents, KF_FLAG_DEFAULT, SHGetKnownFolderPath};
use windows::Win32::UI::WindowsAndMessaging::GetWindowThreadProcessId;
use windows::Win32::Foundation::{GENERIC_WRITE, HWND};
use windows_core::HSTRING;

/// What kind of thing a thread waits for, in words.
#[allow(non_upper_case_globals)]
fn thing(kind: WCT_OBJECT_TYPE) -> &'static str {
    match kind {
        WctCriticalSectionType | WctMutexType => "a lock",
        WctSendMessageType => "a window's answer",
        WctAlpcType => "an answer from a service",
        WctComType | WctComActivationType => "another program's object",
        WctThreadWaitType => "a thread to finish",
        WctProcessWaitType => "a program to finish",
        WctSocketIoType | WctSmbIoType => "the network",
        _ => "something Windows does not name",
    }
}

/// One line about a chain: what is waited for, and who holds it.
fn sentence(of: &str, waits: Option<&'static str>, holder: Option<String>, cycle: bool) -> String {
    let Some(waits) = waits else { return format!("{of} is not waiting for anything Windows can tell.") };
    let held = holder.map_or_else(String::new, |h| format!(" held by {h}"));
    let stuck = if cycle { " They wait for each other." } else { "" };
    format!("{of} waits for {waits}{held}.{stuck}")
}

/// Follows the chain of the thread that runs this window.
pub fn wait_chain(hwnd: isize, name: &str, all: &[Proc]) -> String {
    // SAFETY: a plain query of a window that may be gone.
    let thread = unsafe { GetWindowThreadProcessId(HWND(hwnd as _), None) };
    let mut nodes = [WAITCHAIN_NODE_INFO::default(); WCT_MAX_NODE_COUNT as usize];
    let (mut count, mut cycle) = (WCT_MAX_NODE_COUNT, windows_core::BOOL(0));
    // SAFETY: a session of our own, closed again; room for as many nodes as told.
    let told = unsafe {
        let session = OpenThreadWaitChainSession(OPEN_THREAD_WAIT_CHAIN_SESSION_FLAGS(0), None);
        if session.is_null() {
            return "Windows would not tell.".into();
        }
        let flags = WAIT_CHAIN_THREAD_OPTIONS(WCT_OUT_OF_PROC_FLAG.0 | WCT_OUT_OF_PROC_CS_FLAG.0 | WCT_OUT_OF_PROC_COM_FLAG.0);
        let told = GetThreadWaitChain(session, None, flags, thread, &mut count, nodes.as_mut_ptr(), &mut cycle).is_ok();
        CloseThreadWaitChainSession(session);
        told
    };
    if !told {
        return "Windows would not tell without administrator rights.".into();
    }
    let nodes = &nodes[..(count as usize).min(nodes.len())];
    let waits = nodes.get(1).map(|n| thing(n.ObjectType));
    let holder = nodes.iter().skip(2).find(|n| n.ObjectType == WctThreadType).map(|n| {
        // SAFETY: a node of the kind "thread" holds this half.
        let pid = unsafe { n.Anonymous.ThreadObject.ProcessId };
        all.iter().find(|p| p.pid == pid).map_or_else(|| format!("process {pid}"), |p| format!("{} ({pid})", p.known.name()))
    });
    sentence(name, waits, holder, cycle.as_bool())
}

/// A name in the folder that nothing has yet.
fn free_name(folder: &Path, stem: &str) -> PathBuf {
    let first = folder.join(format!("{stem}.dmp"));
    if !first.exists() {
        return first;
    }
    (2..).map(|n| folder.join(format!("{stem} ({n}).dmp"))).find(|p| !p.exists()).unwrap_or(first)
}

pub fn documents() -> Option<PathBuf> {
    // SAFETY: the string is ours to free.
    unsafe {
        let p = SHGetKnownFolderPath(&FOLDERID_Documents, KF_FLAG_DEFAULT, None).ok()?;
        let s = p.to_string().ok();
        windows::Win32::System::Com::CoTaskMemFree(Some(p.0.cast()));
        s.map(PathBuf::from)
    }
}

/// Writes its memory into a file in this folder, and says where. What Windows stands on is refused:
/// the memory of those holds passwords.
pub fn dump(p: &Proc, folder: &Path) -> Result<PathBuf, &'static str> {
    if procs::never(p.pid, &p.known) {
        return Err(procs::NEEDED);
    }
    // Still the one that was chosen.
    let _still = procs::same(p.key(), PROCESS_QUERY_INFORMATION).map_err(|_| procs::NEEDS_ADMIN)?;
    // SAFETY: handles of our own, closed with what holds them.
    unsafe {
        let process = OpenProcess(PROCESS_QUERY_INFORMATION | PROCESS_VM_READ | PROCESS_DUP_HANDLE, false, p.pid).map(Handle).map_err(|_| procs::NEEDS_ADMIN)?;
        let at = free_name(folder, &Path::new(&p.known.exe).file_stem().unwrap_or_default().to_string_lossy());
        let file = CreateFileW(&HSTRING::from(at.as_os_str()), GENERIC_WRITE.0, FILE_SHARE_NONE, None, CREATE_NEW, FILE_ATTRIBUTE_NORMAL, None).map(Handle).map_err(|_| "The file could not be made.")?;
        let what = MiniDumpWithFullMemory | MiniDumpWithHandleData | MiniDumpWithUnloadedModules | MiniDumpWithThreadInfo;
        if MiniDumpWriteDump(process.0, p.pid, file.0, what, None, None, None).is_err() {
            drop(file);
            // Half a dump is of no use; it is the file made just now.
            let _ = std::fs::remove_file(&at);
            return Err("The dump could not be written.");
        }
        Ok(at)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tasks::procs::Known;
    use std::os::windows::process::CommandExt;
    use std::sync::Arc;

    #[test]
    fn a_chain_in_one_line() {
        assert_eq!(sentence("A", Some("a lock"), Some("B (7)".into()), true), "A waits for a lock held by B (7). They wait for each other.");
        assert_eq!(sentence("A", None, None, false), "A is not waiting for anything Windows can tell.");
    }

    /// Dumps a program the test started itself, into a folder of its own.
    #[test]
    fn a_dump_of_our_own_child_and_none_of_lsass() {
        let folder = std::env::temp_dir().join(format!("meniscus-dump-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let mut child = std::process::Command::new("ping").args(["-n", "30", "127.0.0.1"]).creation_flags(0x0800_0000).stdout(std::process::Stdio::null()).spawn().unwrap();
        std::thread::sleep(std::time::Duration::from_millis(300));
        let p = procs::find_pid(child.id()).unwrap();
        let at = dump(&p, &folder);
        let _ = child.kill();
        let _ = child.wait();
        let at = at.unwrap();
        let head = std::fs::read(&at).unwrap();
        assert_eq!(&head[..4], b"MDMP");
        assert_eq!(free_name(&folder, "PING").file_name().unwrap(), "PING (2).dmp");
        std::fs::remove_dir_all(&folder).unwrap();
        let lsass = Proc::made((900, 1), Arc::new(Known::of("lsass.exe", "")));
        assert_eq!(dump(&lsass, &folder), Err(procs::NEEDED));
    }
}

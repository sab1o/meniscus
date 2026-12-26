//! "End task": the programs behind an app's windows are ended at once.

use std::collections::HashSet;
use windows::Win32::Foundation::{CloseHandle, HANDLE, HWND, LPARAM, WPARAM};
use windows::Win32::System::Threading::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows_core::{PWSTR, w};

/// A process, let go when dropped.
struct Program(HANDLE);

impl Program {
    fn open(pid: u32) -> Option<Self> {
        // SAFETY: a new handle, closed in `drop`.
        unsafe { OpenProcess(PROCESS_TERMINATE | PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }.ok().map(Self)
    }

    /// The name of its file.
    fn name(&self) -> Option<String> {
        let mut path = vec![0u16; 32768];
        let mut n = path.len() as u32;
        // SAFETY: the buffer is as long as is said.
        unsafe { QueryFullProcessImageNameW(self.0, PROCESS_NAME_WIN32, PWSTR(path.as_mut_ptr()), &mut n) }.ok()?;
        let path = String::from_utf16_lossy(&path[..n as usize]);
        path.rsplit('\\').next().map(str::to_string)
    }

    fn end(&self) {
        // SAFETY: an open handle with the right to do this.
        if let Err(e) = unsafe { TerminateProcess(self.0, 1) } {
            shelldata::log::line(&format!("end task: {:#x}", e.code().0));
        }
    }
}

impl Drop for Program {
    fn drop(&mut self) {
        // SAFETY: ours, closed once.
        let _ = unsafe { CloseHandle(self.0) };
    }
}

/// The process of the app in a window. The frame of a store app is not the app's own: that is the window inside.
fn app_of(window: isize) -> Option<u32> {
    let mut h = HWND(window as _);
    let (mut class, mut pid) = ([0u16; 64], 0);
    // SAFETY: queries into buffers of ours; windows that are gone fail them.
    unsafe {
        if h.is_invalid() {
            return None;
        }
        let n = GetClassNameW(h, &mut class) as usize;
        if String::from_utf16_lossy(&class[..n]) == "ApplicationFrameWindow" {
            h = FindWindowExW(Some(h), None, w!("Windows.UI.Core.CoreWindow"), None).ok()?;
        }
        GetWindowThreadProcessId(h, Some(&mut pid));
    }
    (pid != 0).then_some(pid)
}

/// The shell itself stays.
fn kept(name: &str) -> bool {
    ["explorer.exe", "ApplicationFrameHost.exe"].iter().any(|k| k.eq_ignore_ascii_case(name))
}

/// Ends the programs behind `wins`. One that has a window among `others` too goes on: only its windows
/// here are asked to close.
pub fn end_task(wins: &[isize], others: &[isize]) {
    let shared: HashSet<u32> = others.iter().filter_map(|&w| app_of(w)).collect();
    let mut done = HashSet::from([std::process::id()]);
    for &window in wins {
        let Some(pid) = app_of(window) else { continue };
        if shared.contains(&pid) {
            // SAFETY: a post without pointers.
            let _ = unsafe { PostMessageW(Some(HWND(window as _)), WM_SYSCOMMAND, WPARAM(SC_CLOSE as usize), LPARAM(0)) };
        } else if done.insert(pid)
            && let Some(program) = Program::open(pid)
            && program.name().is_some_and(|n| !kept(&n))
        {
            program.end();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader, Read, Write};
    use std::process::{Child, ChildStdin, Command, Stdio};

    /// Not a test: the program the tests below end. It has two unseen windows and says their numbers.
    #[test]
    #[ignore = "started by the others"]
    fn stand_in() {
        // SAFETY: windows and messages of this thread.
        unsafe {
            let make = || CreateWindowExW(WINDOW_EX_STYLE(0), w!("Static"), None, WS_OVERLAPPED, 0, 0, 9, 9, None, None, None, None).unwrap();
            println!("\nwindows {} {}", make().0 as isize, make().0 as isize);
            std::thread::spawn(|| {
                // The test is gone.
                let _ = std::io::stdin().read_line(&mut String::new());
                std::process::exit(0);
            });
            let mut m = MSG::default();
            while GetMessageW(&mut m, None, 0, 0).as_bool() {
                if m.message == WM_SYSCOMMAND {
                    println!("\nclose {} {}", m.hwnd.0 as isize, m.wParam.0);
                }
            }
        }
    }

    struct Other {
        child: Child,
        _in: ChildStdin,
        out: BufReader<std::process::ChildStdout>,
    }

    impl Other {
        fn start() -> (Self, [isize; 2]) {
            let mut child = Command::new(std::env::current_exe().unwrap())
                .args(["--ignored", "--exact", "--nocapture", "end::tests::stand_in"])
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .spawn()
                .unwrap();
            let mut o = Self { _in: child.stdin.take().unwrap(), out: BufReader::new(child.stdout.take().unwrap()), child };
            let w = o.says("windows ");
            (o, w)
        }

        fn says(&mut self, what: &str) -> [isize; 2] {
            for line in self.out.by_ref().lines() {
                if let Some(rest) = line.unwrap().strip_prefix(what) {
                    let mut n = rest.split(' ').map(|n| n.parse().unwrap());
                    return [n.next().unwrap(), n.next().unwrap()];
                }
            }
            panic!("it said nothing");
        }
    }

    impl Drop for Other {
        fn drop(&mut self) {
            let _ = self._in.write_all(b"\n");
            let _ = self.child.wait();
        }
    }

    #[test]
    fn a_program_is_ended_once_with_all_its_windows() {
        let (mut o, wins) = Other::start();
        end_task(&wins, &[]);
        assert_eq!(o.child.wait().unwrap().code(), Some(1));
    }

    #[test]
    fn a_program_with_other_windows_lives_and_closes_one() {
        let (mut o, [first, second]) = Other::start();
        end_task(&[first], &[second]);
        assert_eq!(o.says("close "), [first, SC_CLOSE as isize]);
        assert!(o.child.try_wait().unwrap().is_none());
    }

    #[test]
    fn dead_windows_and_our_own_are_left_alone() {
        end_task(&[0, -1, 0x7FFF_FFF0], &[0]);
        // SAFETY: a window of this thread.
        unsafe {
            let own = CreateWindowExW(WINDOW_EX_STYLE(0), w!("Static"), None, WINDOW_STYLE(0), 0, 0, 0, 0, Some(HWND_MESSAGE), None, None, None).unwrap();
            end_task(&[own.0 as isize], &[]);
            DestroyWindow(own).unwrap();
        }
        assert!(kept("EXPLORER.exe") && kept("applicationframehost.EXE") && !kept("explorer2.exe"));
    }
}

//! Starts our window, tells it what is asked for, and waits for it while the program's own windows go
//! on being drawn. One line for each thing, over the two pipes of the process: see `desk`,
//! `files/page/wish.rs`.

use super::*;
use custom::Change;
use std::io::{BufRead, BufReader, Write};
use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::process::{ChildStdin, Command, Stdio};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};
use windows::Win32::System::Threading::{CreateEventW, SetEvent};
use windows::Win32::UI::Input::KeyboardAndMouse::{EnableWindow, IsWindowEnabled};
use windows::Win32::UI::WindowsAndMessaging::*;

/// So long it has to say that it is there; then Windows' own window comes.
const SOON: Duration = Duration::from_secs(2);

/// Programs that keep Windows' window: those of Windows that show it for others, and ourselves.
pub fn apart() -> bool {
    let me = std::env::current_exe().ok().and_then(|p| Some(p.file_name()?.to_string_lossy().to_lowercase())).unwrap_or_default();
    ["pickerhost.exe", "explorer.exe", "consent.exe", "logonui.exe", "meniscus.exe"].contains(&me.as_str())
}

/// The program beside this library.
fn program() -> Option<PathBuf> {
    static HERE: u8 = 0;
    let mut lib = HMODULE::default();
    let mut b = [0u16; 1024];
    // SAFETY: an address in this library, and a buffer of its length.
    let n = unsafe {
        GetModuleHandleExW(GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT, PCWSTR((&raw const HERE).cast()), &mut lib).ok()?;
        GetModuleFileNameW(Some(lib), &mut b) as usize
    };
    let exe = PathBuf::from(String::from_utf16_lossy(&b[..n])).parent()?.join("Meniscus.exe");
    exe.is_file().then_some(exe)
}

fn question(core: &Core, owner: HWND, back: HWND) -> String {
    let s = core.state.borrow();
    let o = core.options();
    let mut out = String::new();
    let mut say = |key: &str, v: &str| {
        if !v.is_empty() {
            out += &format!("{key}\t{}\n", v.replace(['\r', '\n'], " "));
        }
    };
    say("kind", if core.save { "save" } else if o.contains(FOS_PICKFOLDERS) { "folders" } else { "open" });
    if o.contains(FOS_ALLOWMULTISELECT) {
        say("many", "1");
    }
    if o.contains(FOS_OVERWRITEPROMPT) {
        say("replaces", "1");
    }
    if o.contains(FOS_FILEMUSTEXIST) {
        say("must", "1");
    }
    for (key, v) in [("title", &s.title), ("ok", &s.ok), ("cancel", &s.cancel), ("label", &s.label), ("ext", &s.ext), ("folder", &s.folder), ("instead", &s.instead)] {
        say(key, v);
    }
    // A name may come with its folder.
    match s.name.rsplit_once('\\').filter(|n| n.0.contains(':') || n.0.starts_with("\\\\")) {
        Some((dir, name)) => {
            say("folder", dir);
            say("name", name);
        }
        None => say("name", &s.name),
    }
    for (name, like) in &s.types {
        say("type", &format!("{}\t{like}", name.replace('\t', " ")));
    }
    if s.typ > 0 {
        say("at", &s.typ.to_string());
    }
    say("owner", &(owner.0 as isize).to_string());
    say("back", &(back.0 as isize).to_string());
    say("who", &std::env::current_exe().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default());
    s.custom.write(&mut out);
    out + "\n"
}

/// The window of the program is off while ours is there, and comes back in any case.
struct Off {
    owner: HWND,
    on: bool,
    back: HWND,
}

impl Off {
    fn new(owner: HWND, back: HWND) -> Self {
        // SAFETY: the program's own window, of this thread.
        unsafe {
            let on = !owner.is_invalid() && IsWindowEnabled(owner).as_bool();
            if on {
                let _ = EnableWindow(owner, false);
            }
            Self { owner, on, back }
        }
    }
}

impl Drop for Off {
    fn drop(&mut self) {
        // SAFETY: as above.
        unsafe {
            if self.on {
                let _ = EnableWindow(self.owner, true);
            }
            if !self.back.is_invalid() {
                let _ = SetForegroundWindow(self.back);
            }
        }
    }
}

enum Said {
    Line(String),
    Nothing,
    /// Ours ended.
    Gone,
    /// The program closed the window, or is quitting.
    Stop,
}

/// Waits for a line while messages of the program's windows are handled.
fn wait(lines: &Receiver<String>, bell: HANDLE, until: Option<Instant>, core: &Core) -> Said {
    loop {
        match lines.try_recv() {
            Ok(l) => return Said::Line(l),
            Err(TryRecvError::Disconnected) => return Said::Gone,
            Err(TryRecvError::Empty) => {}
        }
        if core.closed.get().is_some() {
            return Said::Stop;
        }
        let left = until.map(|u| u.saturating_duration_since(Instant::now()));
        if left.is_some_and(|l| l.is_zero()) {
            return Said::Nothing;
        }
        // SAFETY: the usual loop of a thread with windows.
        unsafe {
            MsgWaitForMultipleObjects(Some(&[bell]), false, left.map_or(250, |l| l.as_millis().min(250) as u32), QS_ALLINPUT);
            let mut m = MSG::default();
            while PeekMessageW(&mut m, None, 0, 0, PM_REMOVE).as_bool() {
                if m.message == WM_QUIT {
                    // For the loop of the program.
                    PostQuitMessage(m.wParam.0 as i32);
                    return Said::Stop;
                }
                let _ = TranslateMessage(&m);
                DispatchMessageW(&m);
            }
        }
    }
}

/// The window in front, if it is one of this program: some ask without saying for which window.
fn in_front() -> Option<HWND> {
    // SAFETY: plain calls with a place for the answer.
    unsafe {
        let (w, mut id) = (GetForegroundWindow(), 0);
        GetWindowThreadProcessId(w, Some(&mut id));
        (!w.is_invalid() && id == std::process::id()).then_some(w)
    }
}

/// None: ours did not come up, Windows' own has to.
pub fn run(core: &Core, this: &IFileDialog, owner: HWND) -> Option<Result<()>> {
    let exe = program()?;
    // SAFETY: plain calls; the topmost window of the program is the one that waits.
    let owner = if owner.is_invalid() { owner } else { unsafe { GetAncestor(owner, GA_ROOT) } };
    let back = in_front().filter(|_| owner.is_invalid()).unwrap_or(owner);
    const NO_WINDOW: u32 = 0x0800_0000;
    let mut child = Command::new(&exe).arg("--pick").current_dir(exe.parent()?).creation_flags(NO_WINDOW).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().ok()?;
    let (mut to, from) = (child.stdin.take()?, child.stdout.take()?);
    // SAFETY: lets that one process come to the front.
    let _ = unsafe { AllowSetForegroundWindow(child.id()) };
    let bell = Arc::new(Bell::new()?);
    let (send, lines) = channel();
    // Never waited for: what ours starts may hold its pipe open long after it.
    let ring = bell.clone();
    std::thread::spawn(move || {
        for l in BufReader::new(from).lines().map_while(std::result::Result::ok) {
            if send.send(l).is_err() {
                break;
            }
            ring.ring();
        }
        drop(send);
        ring.ring();
    });
    // Written aside: one that does not read must not hold the program up.
    let ask = question(core, owner, back);
    let writer = std::thread::spawn(move || to.write_all(ask.as_bytes()).map(|()| to));
    let done = talk(core, this, (owner, back), writer, &lines, &bell);
    // With its pipes closed it goes, if it has not yet.
    if done.is_none() {
        let _ = child.kill();
    }
    done
}

/// Rings when a line has come; closed once nobody has it any more.
struct Bell(HANDLE);

// SAFETY: an event may be set and waited for from any thread.
unsafe impl Send for Bell {}
unsafe impl Sync for Bell {}

impl Bell {
    fn new() -> Option<Self> {
        // SAFETY: a plain call.
        unsafe { CreateEventW(None, false, false, None) }.ok().map(Self)
    }

    fn ring(&self) {
        // SAFETY: the event lives as long as this.
        let _ = unsafe { SetEvent(self.0) };
    }
}

impl Drop for Bell {
    fn drop(&mut self) {
        // SAFETY: as above.
        let _ = unsafe { CloseHandle(self.0) };
    }
}

type Writer = JoinHandle<std::io::Result<ChildStdin>>;

/// None: ours failed, by ending or by saying something else than it should.
fn talk(core: &Core, this: &IFileDialog, (owner, back): (HWND, HWND), writer: Writer, lines: &Receiver<String>, bell: &Bell) -> Option<Result<()>> {
    let off = Off::new(owner, back);
    let cancelled = || Some(Err(core.closed.get().filter(|h| h.is_err()).unwrap_or(HRESULT::from_win32(ERROR_CANCELLED.0)).into()));
    match wait(lines, bell.0, Some(Instant::now() + SOON), core) {
        Said::Line(l) if l == "here" => {}
        Said::Stop => return cancelled(),
        _ => return None,
    }
    // It has read the question before it says so.
    let mut to = writer.join().ok()?.ok()?;
    loop {
        let typ = match wait(lines, bell.0, None, core) {
            Said::Line(l) if l == "cancel" => return cancelled(),
            Said::Line(l) => l.strip_prefix("pick ")?.parse::<u32>().ok()?,
            Said::Stop => return cancelled(),
            _ => return None,
        };
        let (mut all, mut set) = (Vec::new(), Vec::new());
        loop {
            match wait(lines, bell.0, None, core) {
                Said::Line(l) if l == "done" => break,
                // A path has no tabs.
                Said::Line(l) if l.contains('\t') => set.push(l),
                Said::Line(l) => all.push(l),
                Said::Stop => return cancelled(),
                _ => return None,
            }
        }
        if all.is_empty() {
            return None;
        }
        let (events, other, changes) = {
            let mut s = core.state.borrow_mut();
            let other = typ > 0 && typ != s.typ.max(1);
            if typ > 0 {
                s.typ = typ;
            }
            s.name = all.first().and_then(|p| p.rsplit('\\').next()).unwrap_or_default().into();
            s.picked = all;
            let changes = s.custom.answer(&set);
            (s.events.iter().map(|e| e.1.clone()).collect::<Vec<_>>(), other, changes)
        };
        // What the program asks for from now on is what was picked here.
        core.ours.set(true);
        // SAFETY: the program's own objects, on their thread.
        let fine = unsafe {
            if other {
                events.iter().for_each(|e| drop(e.OnTypeChange(this)));
            }
            if !changes.is_empty() {
                tell(this, &events, &changes);
            }
            // S_FALSE is a no.
            events.iter().all(|e| {
                let hr = (Interface::vtable(e).OnFileOk)(e.as_raw(), this.as_raw());
                hr == S_OK || hr == E_NOTIMPL
            })
        };
        if !fine && core.closed.get().is_none() {
            core.ours.set(false);
            let _ = writeln!(to, "no");
            continue;
        }
        let _ = writeln!(to, "yes");
        drop(off);
        return Some(core.closed.get().map_or(Ok(()), HRESULT::ok));
    }
}

/// What was changed among the program's own controls, to those who listen for that.
///
/// # Safety
/// On the thread of the window, with nothing borrowed: they ask it for more.
unsafe fn tell(this: &IFileDialog, events: &[IFileDialogEvents], changes: &[Change]) {
    let Ok(window) = this.cast::<IFileDialogCustomize>() else { return };
    for to in events.iter().filter_map(|e| e.cast::<IFileDialogControlEvents>().ok()) {
        for change in changes {
            // SAFETY: the program's own object.
            drop(unsafe {
                match *change {
                    Change::Item(id, item) => to.OnItemSelected(&window, id, item),
                    Change::Check(id, on) => to.OnCheckButtonToggled(&window, id, on),
                }
            });
        }
    }
}

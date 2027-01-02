//! Notepad: a window for plain text in our own design. One process with a tab for each file; a
//! second start hands its file over to the first.

mod keep;
mod page;

mod text;

use crate::{config, menus};
use page::{Do, Page};
use render::style;
use render::{Device, Surface};
use std::cell::RefCell;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::Instant;
use text::Text;
use ui::ink::Ink;
use ui::point;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::Storage::FileSystem::{REPLACEFILE_IGNORE_MERGE_ERRORS, ReplaceFileW};
use windows::Win32::System::Com::*;
use windows::Win32::System::DataExchange::COPYDATASTRUCT;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Ole::{OleInitialize, OleUninitialize};
use windows::Win32::UI::HiDpi::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows_core::{HSTRING, Result, w};

const MIN: (f32, f32) = (520.0, 320.0);
const WM_MOUSELEAVE: u32 = 0x02A3;
const CARET: usize = 1;
const KEEP: usize = 2;
/// Nothing moved for a while.
const QUIET: usize = 3;
const READY: u32 = WM_APP + 1;
/// Smaller files are there with the first picture.
const AT_ONCE: u64 = 2 << 20;
/// Larger than this is left unopened so Notepad never stalls or runs out of memory.
const TOO_LARGE: u64 = 1 << 30;

/// Text that does something when it is opened, so that it is only edited where that is asked for.
const SCRIPTS: [&str; 11] = ["bat", "cmd", "ps1", "psm1", "reg", "vbs", "inf", "sh", "html", "htm", "svg"];

/// Whether files of this ending are text to edit.
pub fn edits(ending: &str) -> bool {
    KINDS.contains(&ending) || SCRIPTS.contains(&ending)
}

/// Whether "Edit" in Windows' menu means its Notepad for this file: then it is ours that opens it.
pub fn instead(path: &str) -> bool {
    let Some(ending) = std::path::Path::new(path).extension() else { return false };
    let kind = HSTRING::from(format!(".{}", ending.to_string_lossy()));
    let (mut exe, mut n) = ([0u16; 600], 600u32);
    // SAFETY: the strings live through the call, the buffer has the length that is given.
    let found = unsafe { AssocQueryStringW(ASSOCF_NONE, ASSOCSTR_EXECUTABLE, &kind, w!("edit"), Some(windows_core::PWSTR(exe.as_mut_ptr())), &mut n) };
    let exe = String::from_utf16_lossy(&exe[..(n as usize).saturating_sub(1).min(600)]);
    found.is_ok() && exe.rsplit('\\').next().is_some_and(|e| e.eq_ignore_ascii_case("notepad.exe"))
}

#[cfg(test)]
#[test]
fn edit_is_ours_where_it_is_notepad() {
    // Asks this PC what Windows would start; a folder or a picture is never for Notepad.
    assert!(instead(r"C:\x\start second monitor.bat") && instead(r"C:\x\A.CMD"));
    assert!(!instead(r"C:\x\folder") && !instead(r"C:\x\a.png"));
    assert!(edits("bat") && edits("txt") && !edits("exe"));
}

/// Opens a file in Notepad, or an empty page.
pub fn open(path: &str) {
    if path.is_empty() {
        crate::files::standby::opens(&["--note"]);
    } else {
        crate::files::standby::opens(&["--note", path]);
    }
}

/// Files that are text, whatever program they are for.
pub const KINDS: [&str; 26] = [
    "txt", "log", "md", "ini", "cfg", "conf", "json", "xml", "yml", "yaml", "toml", "csv", "tsv", "rs", "py", "js", "ts", "css", "c", "h", "cpp", "cs", "java", "sql", "gitignore", "nfo",
];

struct Window {
    hwnd: HWND,
    page: Page,
    surface: Surface,
    forced: Option<bool>,
    last: Option<Instant>,
    todo: Vec<Do>,
    titled: String,
    /// Files that were read, and whether they were on show before.
    send: Sender<(u64, bool, std::result::Result<Text, String>)>,
    get: Receiver<(u64, bool, std::result::Result<Text, String>)>,
}

thread_local! {
    static WINDOW: RefCell<Option<Window>> = const { RefCell::new(None) };
}

fn with<R>(f: impl FnOnce(&mut Window) -> R) -> Option<R> {
    WINDOW.with(|w| w.try_borrow_mut().ok()?.as_mut().map(f))
}

fn read(path: &str) -> std::result::Result<Text, String> {
    read_with_limit(path, TOO_LARGE)
}

fn read_with_limit(path: &str, limit: u64) -> std::result::Result<Text, String> {
    if let Ok(m) = std::fs::metadata(path) {
        if m.is_dir() {
            return Err("This is a folder, not a text file.".into());
        }
        if m.len() > limit {
            return Err("This file is too large to open in Notepad (over 1 GB). Use a tool made for very large files.".into());
        }
    }
    std::fs::read(path).map(|b| Text::read(&b)).map_err(|e| match e.kind() {
        std::io::ErrorKind::PermissionDenied => "Could not open: you don\u{2019}t have permission to read this file.".into(),
        std::io::ErrorKind::NotFound => "Could not open: this file isn\u{2019}t there anymore.".into(),
        _ => "Could not open this file. Check that it isn\u{2019}t open elsewhere and try again.".into(),
    })
}

/// Writes beside the file first, then puts it in its place with all its rights: a full disk or a
/// crash never leaves half a file.
fn save(path: &str, bytes: &[u8]) -> std::io::Result<()> {
    let to = std::fs::canonicalize(path).unwrap_or_else(|_| path.into());
    if !to.exists() {
        return std::fs::write(&to, bytes);
    }
    if std::fs::metadata(&to)?.permissions().readonly() {
        return Err(std::io::ErrorKind::PermissionDenied.into());
    }
    let mut name = to.file_name().unwrap_or_default().to_os_string();
    name.push(format!(".{}.new", std::process::id()));
    let new = to.with_file_name(name);
    if std::fs::write(&new, bytes).is_ok() {
        // SAFETY: paths that outlive the call.
        let done = unsafe { ReplaceFileW(&HSTRING::from(to.as_os_str()), &HSTRING::from(new.as_os_str()), None, REPLACEFILE_IGNORE_MERGE_ERRORS, None, None) };
        if done.is_ok() {
            return Ok(());
        }
    }
    // The folder takes no new files, or something holds this one: straight into it.
    let _ = std::fs::remove_file(&new);
    std::fs::write(&to, bytes)
}

fn whole(path: &str) -> String {
    std::path::absolute(path).map_or_else(|_| path.to_string(), |p| p.to_string_lossy().into_owned())
}

pub fn run(forced: Option<bool>, args: &[String], dev: Option<Device>) -> Result<()> {
    let files: Vec<String> = args.iter().filter(|a| !a.starts_with("--") && !a.is_empty()).map(|a| whole(a)).collect();
    // SAFETY: one window of this thread, its class, and its message loop.
    unsafe {
        if let Ok(other) = FindWindowW(w!("meniscus.Note"), None)
            && other != HWND::default()
        {
            for f in &files {
                let f: Vec<u16> = f.encode_utf16().collect();
                let data = COPYDATASTRUCT { dwData: 1, cbData: (f.len() * 2) as u32, lpData: f.as_ptr().cast_mut().cast() };
                SendMessageTimeoutW(other, WM_COPYDATA, WPARAM(0), LPARAM(&raw const data as isize), SMTO_ABORTIFHUNG, 3000, None);
            }
            if IsIconic(other).as_bool() {
                let _ = ShowWindowAsync(other, SW_RESTORE);
            }
            crate::window::front_us(other);
            return Ok(());
        }
        if crate::files::standby::hand(&std::iter::once("--note".to_string()).chain(files.iter().cloned()).collect::<Vec<_>>()) {
            return Ok(());
        }
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        OleInitialize(None)?;
        let instance = GetModuleHandleW(None)?;
        let class = WNDCLASSW { lpfnWndProc: Some(proc), hInstance: instance.into(), lpszClassName: w!("meniscus.Note"), hCursor: LoadCursorW(None, IDC_ARROW)?, ..Default::default() };
        RegisterClassW(&class);
        let (m, scale) = crate::float::monitor();
        let (w, h) = ((900.0 * scale) as i32, (640.0 * scale) as i32);
        let (x, y) = (m.left + (m.right - m.left - w) / 2, m.top + (m.bottom - m.top - h) * 2 / 5);
        let hwnd = CreateWindowExW(WS_EX_NOREDIRECTIONBITMAP | WS_EX_LAYERED, class.lpszClassName, w!("Notepad"), WS_OVERLAPPEDWINDOW, x, y, w, h, None, None, Some(instance.into()), None)?;
        crate::frame::dress(hwnd, forced.unwrap_or_else(style::dark));
        let _ = SetWindowPos(hwnd, None, 0, 0, 0, 0, SWP_FRAMECHANGED | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER);
        let dev = dev.map_or_else(Device::new, Ok)?;
        let size = (w.max(1) as u32, h.max(1) as u32);
        let surface = crate::frame::surface(&dev, hwnd, size, forced.unwrap_or_else(style::dark))?;
        let mut page = Page::new(&dev, size, scale, forced.unwrap_or_else(style::dark))?;
        page.ui.still = !style::motion();
        let (send, get) = channel();
        WINDOW.with(|slot| *slot.borrow_mut() = Some(Window { hwnd, page, surface, forced, last: None, todo: Vec::new(), titled: String::new(), send, get }));
        with(|w| files.iter().for_each(|f| w.open(f)));
        DragAcceptFiles(hwnd, true);
        with(Window::draw);
        crate::appear::open(hwnd);
        let _ = SetForegroundWindow(hwnd);
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        WINDOW.with(|slot| slot.borrow_mut().take());
        OleUninitialize();
    }
    Ok(())
}

impl Window {
    fn again(&self) {
        // SAFETY: our own window.
        let _ = unsafe { InvalidateRect(Some(self.hwnd), None, false) };
    }

    fn open(&mut self, path: &str) {
        crate::opened::note(path);
        keep::note_recent(path);
        if let Some(n) = self.page.open(path) {
            if std::fs::metadata(path).is_ok_and(|m| m.len() <= AT_ONCE) {
                self.page.loaded(n, read(path));
            } else {
                self.fetch(n, path.to_string(), false);
            }
        }
    }

    fn fetch(&self, n: u64, path: String, again: bool) {
        let (send, to) = (self.send.clone(), self.hwnd.0 as isize);
        std::thread::spawn(move || {
            let _ = send.send((n, again, read(&path)));
            // SAFETY: a post; the window may be gone.
            let _ = unsafe { PostMessageW(Some(HWND(to as _)), READY, WPARAM(0), LPARAM(0)) };
        });
    }

    fn draw(&mut self) {
        let now = Instant::now();
        let dt = self.last.map_or(1.0 / 120.0, |t| (now - t).as_secs_f32());
        let (moving, act) = self.page.frame(dt).unwrap_or_default();
        let _ = self.page.ui.board.show(&self.surface);
        if self.page.ui.menued.take() {
            menus::tell(self.hwnd);
        }
        self.last = moving.then_some(now);
        crate::lean::drew(moving);
        crate::blink::next(self.hwnd, CARET);
        if moving {
            self.again();
        } else {
            // SAFETY: a timer of our own window; each frame puts it off.
            unsafe { SetTimer(Some(self.hwnd), QUIET, 1500, None) };
        }
        self.todo.extend(act);
        // SAFETY: our own window and its timers.
        unsafe {
            if self.page.to_keep() {
                SetTimer(Some(self.hwnd), KEEP, 4000, None);
            }
            let title = self.page.title();
            if title != self.titled {
                let _ = SetWindowTextW(self.hwnd, &HSTRING::from(&title));
                self.titled = title;
            }
        }
        self.theme();
    }

    fn theme(&mut self) {
        let dark = self.forced.unwrap_or_else(style::dark);
        if self.page.ui.turn_to(Ink::page(dark)) {
            self.again();
        }
        crate::frame::rim(&self.surface, self.hwnd, self.page.ui.dark());
        self.page.ui.still = !style::motion();
    }

    fn pointer(&mut self, lparam: LPARAM, down: Option<bool>) {
        let scale = self.page.ui.board.scale;
        let at = |v: isize| f32::from(v as i16) / scale;
        let to = Some(point(self.page.ui.across(at(lparam.0)), at(lparam.0 >> 16)));
        let felt = down.is_some() || self.last.is_some() || self.page.ui.pointer.menu || self.page.ui.stirs(to);
        let p = &mut self.page.ui.pointer;
        p.at = to;
        if let Some(down) = down {
            p.down = down;
            if down { p.pressed = true } else { p.released = true }
        }
        if felt {
            self.again();
        }
    }
}

const ALL: [COMDLG_FILTERSPEC; 2] = [COMDLG_FILTERSPEC { pszName: w!("Text"), pszSpec: w!("*.txt;*.md;*.log;*.ini;*.json;*.xml;*.csv") }, COMDLG_FILTERSPEC { pszName: w!("All files"), pszSpec: w!("*.*") }];

fn ask_open(hwnd: HWND) -> Result<Vec<String>> {
    // SAFETY: a dialog of this thread, whose COM is entered.
    unsafe {
        let d: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER)?;
        d.SetFileTypes(&ALL)?;
        d.SetFileTypeIndex(2)?;
        d.SetOptions(d.GetOptions()? | FOS_ALLOWMULTISELECT | FOS_FORCEFILESYSTEM)?;
        d.Show(Some(hwnd))?;
        let all = d.GetResults()?;
        (0..all.GetCount()?).map(|i| path_of(&all.GetItemAt(i)?)).collect()
    }
}

fn ask_save(hwnd: HWND, name: &str, folder: Option<&str>) -> Result<String> {
    // SAFETY: as above.
    unsafe {
        let d: IFileSaveDialog = CoCreateInstance(&FileSaveDialog, None, CLSCTX_INPROC_SERVER)?;
        d.SetFileTypes(&ALL)?;
        d.SetFileTypeIndex(if name.contains('.') { 2 } else { 1 })?;
        d.SetFileName(&HSTRING::from(name))?;
        d.SetDefaultExtension(w!("txt"))?;
        if let Some(f) = folder
            && let Ok(item) = SHCreateItemFromParsingName::<_, _, IShellItem>(&HSTRING::from(f), None)
        {
            d.SetFolder(&item)?;
        }
        d.Show(Some(hwnd))?;
        path_of(&d.GetResult()?)
    }
}

fn path_of(item: &IShellItem) -> Result<String> {
    // SAFETY: the string is ours to free.
    unsafe {
        let p = item.GetDisplayName(SIGDN_FILESYSPATH)?;
        let s = p.to_string().unwrap_or_default();
        CoTaskMemFree(Some(p.0.cast()));
        Ok(s)
    }
}

/// What a frame asked for, done with nothing borrowed.
fn settle(hwnd: HWND) {
    for act in with(|w| std::mem::take(&mut w.todo)).unwrap_or_default() {
        let command = match act {
            Do::Min => SC_MINIMIZE,
            // SAFETY: a plain query.
            Do::Max if unsafe { IsZoomed(hwnd) }.as_bool() => SC_RESTORE,
            Do::Max => SC_MAXIMIZE,
            Do::Close => {
                crate::frame::close(hwnd);
                continue;
            }
            Do::Open => {
                let files = ask_open(hwnd).unwrap_or_default();
                with(|w| {
                    files.iter().for_each(|f| w.open(f));
                    w.again();
                });
                continue;
            }
            Do::OpenPath(path) => {
                with(|w| {
                    w.open(&path);
                    w.again();
                });
                continue;
            }
            Do::SaveAs(n, shut) => {
                let known = with(|w| w.page.tabs.iter().find(|t| t.n == n).map(|t| (t.path.clone(), t.name(), t.text.lines.iter().find(|l| !l.trim().is_empty()).cloned()))).flatten();
                let Some((path, name, first)) = known else { continue };
                let folder = path.as_ref().and_then(|p| Some(std::path::Path::new(p).parent()?.to_string_lossy().into_owned()));
                // Words without a name are called by their first ones.
                let name = if path.is_some() {
                    name
                } else {
                    let s: String = first.unwrap_or_default().chars().filter(|c| !"<>:\"/\\|?*.".contains(*c) && !c.is_control()).take(40).collect();
                    if s.trim().is_empty() { name } else { s.trim().to_string() }
                };
                if let Ok(to) = ask_save(hwnd, &name, folder.as_deref()) {
                    with(|w| w.page.save_to(n, to, shut));
                }
                with(|w| w.again());
                continue;
            }
        };
        // SAFETY: a post to our own window.
        let _ = unsafe { PostMessageW(Some(hwnd), WM_SYSCOMMAND, WPARAM(command as usize), LPARAM(0)) };
    }
}

extern "system" fn proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if msg == config::changed() && msg != 0 {
        if config::only_glass(wparam) {
            with(|w| w.again());
            return LRESULT(0);
        }
        style::refresh();
        with(|w| {
            w.page.again();
            w.theme();
            w.again();
        });
        return LRESULT(0);
    }
    // Before it fades: the words that are not saved wait for the next time.
    if msg == WM_CLOSE || msg == WM_QUERYENDSESSION {
        with(|w| w.page.keep(true));
        if msg == WM_QUERYENDSESSION {
            return LRESULT(1);
        }
    }
    if menus::dismiss(hwnd, msg, wparam, lparam) {
        with(|w| {
            w.page.close_menu();
            w.again();
        });
        return LRESULT(0);
    }
    if crate::appear::tells(hwnd, msg, wparam) {
        return LRESULT(0);
    }
    // SAFETY: the usual calls of a window procedure on its own window.
    unsafe {
        match msg {
            WM_NCCALCSIZE if wparam.0 != 0 => {
                if IsZoomed(hwnd).as_bool() {
                    let p = &mut *(lparam.0 as *mut NCCALCSIZE_PARAMS);
                    let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
                    let _ = GetMonitorInfoW(MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST), &mut info);
                    p.rgrc[0] = info.rcWork;
                }
                return LRESULT(0);
            }
            WM_NCHITTEST => {
                let mut p = POINT { x: i32::from(lparam.0 as i16), y: i32::from((lparam.0 >> 16) as i16) };
                if !IsZoomed(hwnd).as_bool()
                    && let Some(edge) = crate::files::edge(hwnd, p)
                {
                    return LRESULT(edge as isize);
                }
                let _ = ScreenToClient(hwnd, &mut p);
                let drags = with(|w| {
                    let s = w.page.ui.board.scale;
                    w.page.handle(w.page.ui.across(p.x as f32 / s), p.y as f32 / s)
                });
                return LRESULT(if drags == Some(true) { HTCAPTION } else { HTCLIENT } as isize);
            }
            WM_SETCURSOR if lparam.0 as u32 & 0xffff == HTCLIENT => {
                let text = with(|w| w.page.ui.pointer.at.is_some_and(|p| w.page.on_text(p))) == Some(true);
                if let Ok(c) = LoadCursorW(None, if text { IDC_IBEAM } else { IDC_ARROW }) {
                    SetCursor(Some(c));
                }
                return LRESULT(1);
            }
            WM_NCACTIVATE => {
                with(|w| w.surface.awake(wparam.0 != 0));
                return crate::frame::activate(hwnd, wparam);
            }
            WM_ACTIVATE => {
                with(|w| {
                    if wparam.0 & 0xffff == WA_INACTIVE as usize {
                        w.page.left();
                    } else {
                        w.page.focused = true;
                        for (n, path) in w.page.look_again() {
                            w.fetch(n, path, true);
                        }
                    }
                    w.again();
                });
                return DefWindowProcW(hwnd, msg, wparam, lparam);
            }
            WM_GETMINMAXINFO => {
                let info = &mut *(lparam.0 as *mut MINMAXINFO);
                let s = GetDpiForWindow(hwnd).max(96) as f32 / 96.0;
                info.ptMinTrackSize = POINT { x: (MIN.0 * s) as i32, y: (MIN.1 * s) as i32 };
            }
            WM_PAINT => {
                let mut ps = PAINTSTRUCT::default();
                BeginPaint(hwnd, &mut ps);
                let _ = EndPaint(hwnd, &ps);
                with(Window::draw);
                settle(hwnd);
            }
            WM_TIMER if wparam.0 == QUIET => {
                let _ = KillTimer(Some(hwnd), QUIET);
                with(|w| {
                    if w.last.is_none() {
                        w.page.ui.rest();
                    }
                });
            }
            WM_TIMER if wparam.0 == KEEP => {
                let _ = KillTimer(Some(hwnd), KEEP);
                with(|w| w.page.keep(false));
            }
            WM_TIMER => drop(with(|w| w.again())),
            READY => {
                with(|w| {
                    while let Ok((n, again, got)) = w.get.try_recv() {
                        match (again, got) {
                            (false, got) => w.page.loaded(n, got),
                            (true, Ok(text)) => w.page.reloaded(n, text),
                            _ => {}
                        }
                    }
                    w.again();
                });
            }
            WM_COPYDATA => {
                let data = &*(lparam.0 as *const COPYDATASTRUCT);
                if data.dwData != 1 || data.lpData.is_null() {
                    return LRESULT(0);
                }
                let path = String::from_utf16_lossy(std::slice::from_raw_parts(data.lpData.cast::<u16>(), data.cbData as usize / 2));
                with(|w| {
                    w.open(&path);
                    w.again();
                });
                return LRESULT(1);
            }
            WM_DROPFILES => {
                let drop = HDROP(wparam.0 as *mut _);
                let files: Vec<String> = (0..DragQueryFileW(drop, u32::MAX, None))
                    .map(|i| {
                        let mut b = vec![0u16; DragQueryFileW(drop, i, None) as usize + 1];
                        let n = DragQueryFileW(drop, i, Some(&mut b)) as usize;
                        String::from_utf16_lossy(&b[..n])
                    })
                    .collect();
                DragFinish(drop);
                with(|w| {
                    files.iter().for_each(|f| w.open(f));
                    w.again();
                });
            }
            WM_SIZE if wparam.0 != SIZE_MINIMIZED as usize => {
                with(|w| {
                    let size = ((lparam.0 & 0xffff).max(1) as u32, (lparam.0 >> 16 & 0xffff).max(1) as u32);
                    let scale = GetDpiForWindow(hwnd).max(96) as f32 / 96.0;
                    w.page.maximized = wparam.0 == SIZE_MAXIMIZED as usize;
                    if w.surface.resize(size.0, size.1).and_then(|()| w.page.ui.board.resize(size, scale)).is_ok() {
                        w.draw();
                    }
                });
            }
            WM_DPICHANGED => {
                let r = &*(lparam.0 as *const RECT);
                let _ = SetWindowPos(hwnd, None, r.left, r.top, r.right - r.left, r.bottom - r.top, SWP_NOZORDER | SWP_NOACTIVATE);
            }
            WM_SETTINGCHANGE => {
                style::refresh();
                with(|w| {
                    w.theme();
                    w.again();
                });
            }
            WM_MOUSEMOVE => {
                let mut track = TRACKMOUSEEVENT { cbSize: size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: hwnd, dwHoverTime: 0 };
                let _ = TrackMouseEvent(&mut track);
                with(|w| w.pointer(lparam, None));
            }
            WM_MOUSELEAVE => {
                with(|w| {
                    w.page.ui.pointer.at = None;
                    w.again();
                });
            }
            WM_LBUTTONDOWN => {
                SetCapture(hwnd);
                with(|w| w.pointer(lparam, Some(true)));
            }
            WM_LBUTTONUP => {
                let _ = ReleaseCapture();
                with(|w| w.pointer(lparam, Some(false)));
            }
            WM_RBUTTONUP => {
                with(|w| {
                    w.page.ui.pointer.menu = true;
                    w.pointer(lparam, None);
                });
            }
            WM_MBUTTONUP => {
                with(|w| {
                    w.pointer(lparam, None);
                    w.page.middle();
                    w.again();
                });
            }
            WM_MOUSEWHEEL => {
                with(|w| {
                    w.page.wheel(f32::from((wparam.0 >> 16) as i16) / 120.0);
                    w.again();
                });
            }
            WM_KEYDOWN | WM_SYSKEYDOWN => {
                let alt = msg == WM_SYSKEYDOWN;
                if alt && !matches!(VIRTUAL_KEY(wparam.0 as u16), VK_Z | VK_UP | VK_DOWN) {
                    return DefWindowProcW(hwnd, msg, wparam, lparam);
                }
                with(|w| {
                    w.page.key(VIRTUAL_KEY(wparam.0 as u16), alt);
                    w.again();
                });
            }
            WM_CHAR => {
                with(|w| {
                    w.page.typed(wparam.0 as u16);
                    w.again();
                });
            }
            WM_DESTROY => PostQuitMessage(0),
            WM_ERASEBKGND => return LRESULT(1),
            _ => return DefWindowProcW(hwnd, msg, wparam, lparam),
        }
    }
    LRESULT(0)
}

/// An empty page's first frame, for `--shots .../start`.
pub fn timed(dev: &Device, surface: &Surface, dark: bool, step: &mut dyn FnMut(&str)) -> Result<()> {
    let mut page = Page::new(dev, (980, 720), 1.0, dark)?;
    step("page");
    page.frame(1.0 / 60.0)?;
    page.ui.board.show(surface)?;
    Ok(())
}

/// Renders Notepad with a selection count and the Ctrl+G bar open (for `--shots .../more`).
pub fn film_more(dev: &Device, size: (u32, u32), dark: bool) -> Result<Vec<u8>> {
    let mut page = Page::new(dev, size, 1.0, dark)?;
    page.ui.still = false;
    let sample = "Line one of the note\nSecond line with words\nThird line here\nFourth line at the bottom";
    page.tabs[0].text = Text::read(sample.as_bytes());
    page.tabs[0].text.from = (1, 0);
    page.tabs[0].text.at = (1, 17);
    page.key(windows::Win32::UI::Input::KeyboardAndMouse::VK_G, false);
    page.open_goto_film();
    for _ in 0..80 {
        page.frame(1.0 / 60.0)?;
    }
    page.ui.board.read()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_oversized_and_missing_files_plainly() {
        let dir = std::env::temp_dir().join(format!("meniscus-note-limit-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let big = dir.join("big.txt");
        std::fs::write(&big, vec![b'a'; 256]).unwrap();
        let err = read_with_limit(&big.to_string_lossy(), 128).err().unwrap();
        assert!(err.contains("too large") && err.contains("1 GB"), "{err}");
        let missing = read_with_limit(&dir.join("gone.txt").to_string_lossy(), TOO_LARGE).err().unwrap();
        assert!(missing.contains("isn\u{2019}t there anymore"), "{missing}");
        let folder = read_with_limit(&dir.to_string_lossy(), TOO_LARGE).err().unwrap();
        assert!(folder.contains("folder"), "{folder}");
        let _ = std::fs::remove_dir_all(&dir);
    }
}

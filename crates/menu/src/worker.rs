//! The thread on which the menus of extensions are made, read and run. They are other people's code: slow at
//! times, and with windows of their own. Nobody who draws waits for them.

use crate::model::Entry;
use crate::shell::{Of, ShellMenu};
use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::rc::Rc;
use std::sync::{Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::Instant;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoInitializeEx};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Ole::OleInitialize;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows_core::{Result, w};

/// `gn` is the caller's number for a menu. Those from 2^63 on are menus of items, the others the desktop's.
/// Windows are handles as numbers, points are pixels of the screen.
pub enum Job {
    /// The menu of a file, a folder or an app.
    Item { gn: u64, path: String, reply: isize },
    /// The menu of the empty place in a folder.
    Ground { gn: u64, path: String, reply: isize },
    /// Runs a command of the item menu kept last.
    ItemCommand { gn: u64, id: u32, owner: isize, at: (i32, i32) },
    /// The menu of the desktop. Without `reply` it is only made ready.
    Fill { gn: u64, reply: isize, owner: isize },
    /// The rows of a submenu, which stands at `index` in its menu. `depth` and `row` come back as they are.
    Sub { gn: u64, menu: isize, index: u32, depth: usize, row: usize, reply: isize },
    /// Runs a command of the desktop's menu.
    Invoke { gn: u64, id: u32, owner: isize, at: (i32, i32), shift: bool, ctrl: bool },
}

/// Posted as a box in the lParam of `reply_msg`; whoever gets it owns it.
pub enum Reply {
    Filled { gn: u64, entries: Vec<Entry>, fill_ms: f64, ok: bool },
    Sub { gn: u64, depth: usize, row: usize, entries: Vec<Entry> },
}

/// The message answers come with, 0 if Windows gave none. Asked for each message of a window.
pub fn reply_msg() -> u32 {
    static NUMBER: OnceLock<u32> = OnceLock::new();
    // SAFETY: a constant text.
    *NUMBER.get_or_init(|| unsafe { RegisterWindowMessageW(w!("Meniscus.MenuReply")) })
}

/// What waits for the thread, and where the thread is.
struct Desk {
    waiting: VecDeque<Job>,
    started: bool,
    /// Its window, 0 until there is one.
    window: isize,
}

static DESK: Mutex<Desk> = Mutex::new(Desk { waiting: VecDeque::new(), started: false, window: 0 });

fn desk() -> MutexGuard<'static, Desk> {
    DESK.lock().unwrap_or_else(PoisonError::into_inner)
}

/// One message for each job that waits.
const WM_JOB: u32 = WM_APP;

fn knock(window: isize) -> bool {
    // SAFETY: a post without pointers.
    unsafe { PostMessageW(Some(HWND(window as _)), WM_JOB, WPARAM(0), LPARAM(0)) }.is_ok()
}

/// Hands a job to the worker, which is started by the first one. False if it will not be done.
pub fn send(job: Job) -> bool {
    let mut d = desk();
    d.waiting.push_back(job);
    let taken = if d.started {
        // Without a window yet it finds the job when it has one.
        d.window == 0 || knock(d.window)
    } else {
        d.started = std::thread::Builder::new().name("menus".into()).spawn(work).is_ok();
        d.started
    };
    if !taken {
        d.waiting.pop_back();
    }
    taken
}

fn next() -> Option<Job> {
    desk().waiting.pop_front()
}

fn work() {
    // SAFETY: COM of this thread, which lasts as long as the process. "Copy" needs OLE: what it puts on the
    // clipboard lives here.
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE);
        if let Err(e) = OleInitialize(None) {
            shelldata::log::line(&format!("menus: OLE {:#x}", e.code().0));
        }
    }
    if let Err(e) = window() {
        shelldata::log::line(&format!("menus: no window {:#x}", e.code().0));
        // Those who wait get their answer; the next job tries a new thread.
        loop {
            let mut d = desk();
            let Some(job) = d.waiting.pop_front() else {
                d.started = false;
                return;
            };
            drop(d);
            refuse(job);
        }
    }
    let mut m = MSG::default();
    // An extension that posts "quit" ends nothing: the clipboard still needs the thread.
    // SAFETY: the messages of this thread, also those of extensions and of the clipboard.
    unsafe {
        while GetMessageW(&mut m, None, 0, 0).0 != -1 {
            let _ = TranslateMessage(&m);
            DispatchMessageW(&m);
        }
    }
    shelldata::log::line("menus: no more messages");
    // The next job starts another one.
    let mut d = desk();
    (d.started, d.window) = (false, 0);
}

fn window() -> Result<()> {
    let class = w!("MeniscusMenus");
    // SAFETY: a class with a procedure that lives as long as the program, and a window that only takes messages.
    let hwnd = unsafe {
        let module = GetModuleHandleW(None)?.into();
        RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(procedure), hInstance: module, lpszClassName: class, ..Default::default() });
        CreateWindowExW(WINDOW_EX_STYLE(0), class, None, WINDOW_STYLE(0), 0, 0, 0, 0, Some(HWND_MESSAGE), None, Some(module), None)?
    };
    let mut d = desk();
    d.window = hwnd.0 as isize;
    d.waiting.iter().for_each(|_| _ = knock(d.window));
    Ok(())
}

extern "system" fn procedure(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if msg == WM_JOB {
        if let Some(job) = next() {
            run(job);
        }
        return LRESULT(0);
    }
    // SAFETY: what is not ours goes to Windows as it came.
    unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
}

/// Where one of the two menus is kept until the next of its sort.
#[derive(Default)]
struct Place {
    /// Shared, since a command may still run when the next menu takes its place.
    kept: RefCell<Option<(u64, Rc<ShellMenu>)>>,
    /// Counts the menus begun here.
    begun: Cell<u64>,
}

impl Place {
    /// Lets the menu go. Outside of the borrow: that calls into its extensions.
    fn put(&self, new: Option<(u64, Rc<ShellMenu>)>) {
        let old = self.kept.replace(new);
        drop(old);
    }

    fn get(&self, gn: u64) -> Option<Rc<ShellMenu>> {
        self.kept.borrow().as_ref().filter(|k| k.0 == gn).map(|k| k.1.clone())
    }
}

/// Runs with the place of a menu number. `place` is lent, never borrowed further, while extensions are called.
fn with<R>(gn: u64, what: impl FnOnce(&Place) -> R) -> R {
    thread_local! {
        static PLACES: [Place; 2] = Default::default();
    }
    PLACES.with(|p| what(&p[(gn >> 63) as usize]))
}

/// Posts an answer. It is freed here if the window is gone.
fn post(to: isize, reply: Reply) {
    let reply = Box::into_raw(Box::new(reply));
    // SAFETY: the box goes along, and is taken back if nobody got it.
    unsafe {
        if PostMessageW(Some(HWND(to as _)), reply_msg(), WPARAM(0), LPARAM(reply as isize)).is_err() {
            drop(Box::from_raw(reply));
        }
    }
}

fn run(job: Job) {
    match job {
        Job::Item { gn, path, reply } => open(gn, Of::Item(&path), reply),
        Job::Ground { gn, path, reply } => open(gn, Of::Ground(&path), reply),
        Job::Fill { gn, reply, owner } => {
            with(gn, |p| p.put(None));
            open(gn, Of::Desktop(HWND(owner as _)), reply);
        }
        Job::Sub { gn, menu, index, depth, row, reply } => {
            let entries = with(gn, |p| p.get(gn)).map(|m| m.submenu(menu, index)).unwrap_or_default();
            post(reply, Reply::Sub { gn, depth, row, entries });
        }
        Job::ItemCommand { gn, id, owner, at } => command(gn, id, owner, at, false, false),
        Job::Invoke { gn, id, owner, at, shift, ctrl } => command(gn, id, owner, at, shift, ctrl),
    }
}

fn open(gn: u64, of: Of, reply: isize) {
    let begin = Instant::now();
    let mine = with(gn, |p| {
        p.begun.set(p.begun.get() + 1);
        p.begun.get()
    });
    let made = ShellMenu::open(of).map(Rc::new);
    let ok = made.is_ok();
    let entries = match made {
        Ok(menu) => {
            let entries = if reply == 0 { Vec::new() } else { menu.entries() };
            // Another may have come while the extensions of this one served messages: then that one stays.
            with(gn, |p| {
                if p.begun.get() == mine {
                    p.put(Some((gn, menu)));
                }
            });
            entries
        }
        Err(e) => {
            shelldata::log::line(&format!("menus: none {:#x}", e.code().0));
            Vec::new()
        }
    };
    if reply != 0 {
        post(reply, Reply::Filled { gn, entries, fill_ms: begin.elapsed().as_secs_f64() * 1000.0, ok });
    }
}

fn command(gn: u64, id: u32, owner: isize, at: (i32, i32), shift: bool, ctrl: bool) {
    let Some(menu) = with(gn, |p| p.get(gn)) else { return };
    if let Err(e) = menu.run(id, HWND(owner as _), at, shift, ctrl) {
        shelldata::log::line(&format!("menus: a command gave {:#x}", e.code().0));
    }
}

/// The answer to a job that cannot be done.
fn refuse(job: Job) {
    match job {
        Job::Item { gn, reply, .. } | Job::Ground { gn, reply, .. } | Job::Fill { gn, reply, .. } if reply != 0 => {
            post(reply, Reply::Filled { gn, entries: Vec::new(), fill_ms: 0.0, ok: false });
        }
        Job::Sub { gn, depth, row, reply, .. } => post(reply, Reply::Sub { gn, depth, row, entries: Vec::new() }),
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Kind;
    use std::time::Duration;

    const ITEM: u64 = 1 << 63;

    struct Asker(HWND);

    impl Asker {
        fn new() -> Self {
            // SAFETY: a window of this thread that only takes messages.
            Self(unsafe { CreateWindowExW(WINDOW_EX_STYLE(0), w!("Static"), None, WINDOW_STYLE(0), 0, 0, 0, 0, Some(HWND_MESSAGE), None, None, None) }.unwrap())
        }

        fn to(&self) -> isize {
            self.0.0 as isize
        }

        fn answer(&self) -> Reply {
            let begin = Instant::now();
            let mut m = MSG::default();
            while begin.elapsed() < Duration::from_secs(60) {
                // SAFETY: messages of this window; the box in ours is taken once.
                unsafe {
                    while PeekMessageW(&mut m, Some(self.0), 0, 0, PM_REMOVE).as_bool() {
                        if m.message == reply_msg() {
                            return *Box::from_raw(m.lParam.0 as *mut Reply);
                        }
                    }
                }
                std::thread::sleep(Duration::from_millis(5));
            }
            panic!("no answer");
        }

        fn filled(&self) -> (u64, Vec<Entry>, bool) {
            match self.answer() {
                Reply::Filled { gn, entries, ok, .. } => (gn, entries, ok),
                Reply::Sub { .. } => panic!("the rows of a submenu"),
            }
        }

        fn rows(&self) -> (u64, usize, usize, Vec<Entry>) {
            match self.answer() {
                Reply::Sub { gn, depth, row, entries } => (gn, depth, row, entries),
                Reply::Filled { .. } => panic!("a menu"),
            }
        }
    }

    impl Drop for Asker {
        fn drop(&mut self) {
            // SAFETY: ours.
            let _ = unsafe { DestroyWindow(self.0) };
        }
    }

    #[test]
    fn the_message_has_one_number() {
        assert!(reply_msg() != 0 && reply_msg() == reply_msg());
    }

    /// One test, since all share the worker and its menus. No command is run.
    #[test]
    fn menus_of_the_real_shell() {
        let folder = std::env::temp_dir().join(format!("meniscus-menu-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let file = folder.join("a.txt");
        std::fs::write(&file, "x").unwrap();
        let (path, folder_path) = (file.to_string_lossy().into_owned(), folder.to_string_lossy().into_owned());
        let me = Asker::new();
        let reply = me.to();

        // A window that is gone: the answer is dropped, and the next job works.
        assert!(send(Job::Item { gn: ITEM, path: path.clone(), reply: 0x7FFF_FFF0 }));
        assert!(send(Job::Item { gn: ITEM + 1, path, reply }));
        let (gn, entries, ok) = me.filled();
        assert!(ok && gn == ITEM + 1);
        let open = entries.iter().find(|e| e.verb.eq_ignore_ascii_case("properties")).expect("properties");
        assert!(open.id != 0 && open.enabled && !open.label.is_empty() && open.kind == Kind::Command);

        // No such file; the menu before stays.
        assert!(send(Job::Item { gn: ITEM + 2, path: folder.join("none.txt").to_string_lossy().into_owned(), reply }));
        let (gn, entries, ok) = me.filled();
        assert!(gn == ITEM + 2 && entries.is_empty() && !ok);

        assert!(send(Job::Ground { gn: ITEM + 3, path: folder_path, reply }));
        let (_, entries, ok) = me.filled();
        assert!(ok);
        let at = entries.iter().position(|e| e.verb.eq_ignore_ascii_case("new")).expect("new");
        assert!(entries[at].kind == Kind::Submenu && entries[at].id == 0);
        let sub = |gn| Job::Sub { gn, menu: entries[at].submenu, index: at as u32, depth: 7, row: 9, reply };
        assert!(send(sub(ITEM + 3)));
        let (gn, depth, row, rows) = me.rows();
        assert_eq!((gn, depth, row), (ITEM + 3, 7, 9));
        assert!(rows.iter().any(|e| e.kind == Kind::Command && e.id != 0));

        // Numbers of menus that are gone.
        assert!(send(Job::ItemCommand { gn: ITEM + 1, id: 1, owner: 0, at: (0, 0) }));
        assert!(send(sub(ITEM + 1)));
        assert!(me.rows().3.is_empty());

        assert!(send(Job::Fill { gn: 4, reply: 0, owner: 0 }));
        assert!(send(Job::Fill { gn: 5, reply, owner: 0 }));
        let (gn, entries, ok) = me.filled();
        assert!(ok && gn == 5 && entries.iter().any(|e| e.verb.eq_ignore_ascii_case("new")));
        assert!(send(Job::Invoke { gn: 4, id: 1, owner: 0, at: (0, 0), shift: false, ctrl: false }));
        // The folder's menu is still there beside the desktop's.
        assert!(send(sub(ITEM + 3)));
        assert!(!me.rows().3.is_empty());
        std::fs::remove_dir_all(&folder).unwrap();
    }
}

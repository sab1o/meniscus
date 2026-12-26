//! Windows' clipboard history, on a thread of its own: Windows answers only one with a message loop, and some
//! of the answers come from the program that copied. Of what was copied nothing goes into a log, not even how
//! much or of which kind.

use super::{MSG_HISTORY, input};
use crate::clip::{Body, Entry, LOOK, fit};
use crate::model::History;
use std::cell::RefCell;
use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};
use windows::ApplicationModel::DataTransfer::*;
use windows::Foundation::EventHandler;
use windows::Graphics::Imaging::*;
use windows::Win32::Foundation::{CloseHandle, E_FAIL, HANDLE, HWND, LPARAM, WPARAM};
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize};
use windows::Win32::System::Registry::{HKEY_CURRENT_USER, REG_DWORD, RegSetKeyValueW};
use windows::Win32::System::Threading::{CreateEventW, INFINITE, SetEvent};
use windows::Win32::UI::Input::KeyboardAndMouse::INPUT;
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows_core::{Error, IInspectable, RuntimeType, w};
use windows_future::{AsyncOperationCompletedHandler, AsyncStatus, IAsyncOperation};

/// How long one entry may take, and a whole reading: the program it was copied from may hang.
const ENTRY: Duration = Duration::from_secs(2);
const READING: Duration = Duration::from_secs(5);
/// How often a wait looks whether it is still wanted.
const LOOK_EVERY: Duration = Duration::from_millis(30);
/// Twice the room of a picture in a row, for screens at 200 %.
const PICTURE: (u32, u32) = (560, 220);

/// What the panel wants. An entry goes by its id, a window by its handle as a number.
pub enum Job {
    /// Reads the history and posts it.
    Refresh,
    /// Puts an entry on the clipboard and pastes it into the window.
    Paste(String, isize),
    /// The same as text without formatting.
    Plain(String, isize),
    /// Puts it on the clipboard; the window only gets the foreground back.
    Put(String, isize),
    /// The window gets the foreground back, then these keys.
    Back(Vec<INPUT>, isize),
    Delete(String),
    Clear,
    /// Turns Windows' history on.
    Enable,
    Stop,
}

impl Job {
    /// The user waits for these more than for a reading, and the thread's end does too.
    fn hurries(&self) -> bool {
        matches!(self, Job::Paste(..) | Job::Plain(..) | Job::Put(..) | Job::Back(..) | Job::Stop)
    }
}

/// True while the panel is open: only then are changes read.
pub static WATCHING: AtomicBool = AtomicBool::new(false);

/// What wakes the thread: a job, or the end of something it waits for.
struct Bell(HANDLE);

// SAFETY: an event may be used from any thread.
unsafe impl Send for Bell {}
// SAFETY: as above.
unsafe impl Sync for Bell {}

impl Bell {
    fn new() -> windows_core::Result<Self> {
        // SAFETY: a new event, closed in `drop`.
        unsafe { CreateEventW(None, false, false, None) }.map(Self)
    }

    fn ring(&self) {
        // SAFETY: open for as long as `self`.
        let _ = unsafe { SetEvent(self.0) };
    }

    /// Sleeps until it rings, a message came or the time is up (None: no limit), and hands the messages out.
    fn sleep(&self, limit: Option<Duration>) {
        // Rounded up, so that the last bit of a wait is not spent spinning.
        let ms = limit.map_or(INFINITE, |d| d.as_micros().div_ceil(1000).min(1_000_000) as u32);
        let mut m = MSG::default();
        // SAFETY: the event is open; the messages are those of this thread.
        unsafe {
            MsgWaitForMultipleObjectsEx(Some(&[self.0]), ms, QS_ALLINPUT, MWMO_INPUTAVAILABLE);
            while PeekMessageW(&mut m, None, 0, 0, PM_REMOVE).as_bool() {
                let _ = TranslateMessage(&m);
                DispatchMessageW(&m);
            }
        }
    }

    /// Waits until it is so. Says whether it became so in time.
    fn wait(&self, end: Instant, so: impl Fn() -> bool) -> bool {
        loop {
            if so() {
                return true;
            }
            let left = end.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return false;
            }
            self.sleep(Some(left.min(LOOK_EVERY)));
        }
    }
}

impl Drop for Bell {
    fn drop(&mut self) {
        // SAFETY: ours, closed once.
        let _ = unsafe { CloseHandle(self.0) };
    }
}

struct Queue {
    /// None once the thread has ended.
    jobs: Mutex<Option<VecDeque<Job>>>,
    bell: Bell,
}

impl Queue {
    fn new() -> windows_core::Result<Arc<Self>> {
        Ok(Arc::new(Self { jobs: Mutex::new(Some(VecDeque::new())), bell: Bell::new()? }))
    }

    fn lock(&self) -> MutexGuard<'_, Option<VecDeque<Job>>> {
        self.jobs.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn send(&self, job: Job) {
        if let Some(jobs) = &mut *self.lock() {
            // Windows tells of one change several times: one reading at the end is enough for all.
            if !(matches!(job, Job::Refresh) && matches!(jobs.back(), Some(Job::Refresh))) {
                jobs.push_back(job);
            }
        }
        self.bell.ring();
    }

    fn hurried(&self) -> bool {
        self.lock().as_ref().is_some_and(|jobs| jobs.iter().any(Job::hurries))
    }

    /// Does the jobs in their order until `Stop`.
    fn serve(&self, mut act: impl FnMut(Job)) {
        loop {
            let job = self.lock().as_mut().and_then(VecDeque::pop_front);
            match job {
                Some(Job::Stop) => break,
                Some(job) => act(job),
                None => self.bell.sleep(None),
            }
        }
        self.close();
    }

    fn close(&self) {
        *self.lock() = None;
    }
}

/// The way to the thread.
pub struct Jobs(Option<Arc<Queue>>);

impl Jobs {
    /// Never waits. After `Stop`, or without a thread, nothing happens.
    pub fn send(&self, job: Job) {
        if let Some(queue) = &self.0 {
            queue.send(job);
        }
    }
}

impl Drop for Jobs {
    fn drop(&mut self) {
        // Nobody could end the thread any more.
        self.send(Job::Stop);
    }
}

/// Starts the thread. It posts `MSG_HISTORY` to the panel.
pub fn spawn(panel: HWND) -> Jobs {
    let panel = panel.0 as isize;
    let start = || {
        let queue = Queue::new().ok()?;
        let its = queue.clone();
        std::thread::Builder::new().name("clipboard".into()).spawn(move || work(its, panel)).ok()?;
        Some(queue)
    };
    let queue = start();
    if queue.is_none() {
        shelldata::log::line("clipboard: no thread");
    }
    Jobs(queue)
}

/// COM of this thread, let go last.
struct Com;

impl Drop for Com {
    fn drop(&mut self) {
        // SAFETY: made in `work`, on this thread.
        unsafe { CoUninitialize() };
    }
}

fn work(queue: Arc<Queue>, panel: isize) {
    // SAFETY: COM of this thread. Windows' history works in this kind only.
    if let Err(e) = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }.ok() {
        log("COM", &e);
        return queue.close();
    }
    let _com = Com;
    let _events = Events::new(&queue);
    let worker = Worker { queue: &queue, panel, items: RefCell::default() };
    queue.serve(|job| worker.act(job));
}

fn log(what: &str, e: &Error) {
    shelldata::log::line(&format!("clipboard: {what} {:#x}", e.code().0));
}

/// Windows tells of changes here, on threads of its own.
struct Events {
    history: Option<i64>,
    switch: Option<i64>,
}

impl Events {
    fn new(queue: &Arc<Queue>) -> Self {
        let changed = || {
            let queue = queue.clone();
            move || {
                if WATCHING.load(Relaxed) {
                    queue.send(Job::Refresh);
                }
                Ok(())
            }
        };
        let (one, other) = (changed(), changed());
        Self {
            history: Clipboard::HistoryChanged(&EventHandler::<ClipboardHistoryChangedEventArgs>::new(move |_, _| one())).ok(),
            switch: Clipboard::HistoryEnabledChanged(&EventHandler::<IInspectable>::new(move |_, _| other())).ok(),
        }
    }
}

impl Drop for Events {
    fn drop(&mut self) {
        let _ = self.history.map(Clipboard::RemoveHistoryChanged);
        let _ = self.switch.map(Clipboard::RemoveHistoryEnabledChanged);
    }
}

/// Why something did not come to its end.
enum Halt {
    Late,
    /// Nobody waits for it any more, or something else is more urgent.
    Unwanted,
    Failed(Error),
}

impl From<Error> for Halt {
    fn from(e: Error) -> Self {
        Self::Failed(e)
    }
}

/// Waits for what Windows does meanwhile; what takes too long is cancelled.
fn finish<T: RuntimeType + 'static>(queue: &Arc<Queue>, op: IAsyncOperation<T>, end: Instant, unwanted: impl Fn() -> bool) -> Result<T, Halt> {
    let its = queue.clone();
    op.SetCompleted(&AsyncOperationCompletedHandler::new(move |_, _| {
        its.bell.ring();
        Ok(())
    }))?;
    let done = || op.Status().is_ok_and(|s| s != AsyncStatus::Started);
    queue.bell.wait(end, || done() || unwanted());
    if done() {
        return Ok(op.GetResults()?);
    }
    let _ = op.Cancel();
    Err(if unwanted() { Halt::Unwanted } else { Halt::Late })
}

/// Posts a box to the panel. It is freed here if the window is gone.
fn post<T>(panel: isize, msg: u32, what: T) -> bool {
    let what = Box::into_raw(Box::new(what));
    // SAFETY: the box goes along, and is taken back if nobody got it.
    unsafe {
        let sent = PostMessageW(Some(HWND(panel as _)), msg, WPARAM(0), LPARAM(what as isize)).is_ok();
        if !sent {
            drop(Box::from_raw(what));
        }
        sent
    }
}

struct Worker<'a> {
    queue: &'a Arc<Queue>,
    panel: isize,
    /// Windows' objects of the entries posted last.
    items: RefCell<HashMap<String, ClipboardHistoryItem>>,
}

impl Worker<'_> {
    fn act(&self, job: Job) {
        let done = match job {
            Job::Refresh => self.refresh(),
            Job::Paste(id, to) => self.paste(&id, to),
            Job::Plain(id, to) => self.plain(&id, to),
            Job::Put(id, to) => {
                let put = self.item(&id).map_or(Ok(()), |i| put(&i));
                self.give(to);
                put
            }
            Job::Back(keys, to) => {
                if self.give(to) && !keys.is_empty() {
                    input::settle(HWND(to as _));
                    input::send(&keys);
                }
                Ok(())
            }
            Job::Delete(id) => self.item(&id).map_or(Ok(()), |i| Clipboard::DeleteItemFromHistory(&i).map_err(Halt::from).and_then(|_| self.refresh())),
            Job::Clear => Clipboard::ClearHistory().map_err(Halt::from).and_then(|_| self.refresh()),
            Job::Enable => self.enable(),
            Job::Stop => Ok(()),
        };
        match done {
            Err(Halt::Failed(e)) => log("a job gave", &e),
            Err(Halt::Late) => shelldata::log::line("clipboard: a job took too long"),
            Err(Halt::Unwanted) | Ok(()) => {}
        }
    }

    fn item(&self, id: &str) -> Option<ClipboardHistoryItem> {
        self.items.borrow().get(id).cloned()
    }

    /// Reads the history for the panel. What it shows stays when the reading is given up.
    fn refresh(&self) -> Result<(), Halt> {
        let mut items = HashMap::new();
        let read = self.read(&mut items);
        let (state, entries, done) = match read {
            Ok((state, entries)) => (state, entries, Ok(())),
            Err(Halt::Unwanted) => return Err(Halt::Unwanted),
            Err(why) => (History::Denied, Vec::new(), Err(why)),
        };
        self.items.replace(items);
        post(self.panel, MSG_HISTORY, (state, entries));
        done
    }

    fn read(&self, items: &mut HashMap<String, ClipboardHistoryItem>) -> Result<(History, Vec<Entry>), Halt> {
        let end = Instant::now() + READING;
        if !Clipboard::IsHistoryEnabled()? {
            return Ok((History::Off, Vec::new()));
        }
        let all = self.wanted(Clipboard::GetHistoryItemsAsync()?, end)?;
        match all.Status()? {
            ClipboardHistoryItemsResultStatus::Success => {}
            ClipboardHistoryItemsResultStatus::ClipboardHistoryDisabled => return Ok((History::Off, Vec::new())),
            _ => return Ok((History::Denied, Vec::new())),
        }
        let mut entries = Vec::new();
        for item in all.Items()? {
            match self.entry(&item, end.min(Instant::now() + ENTRY)) {
                Ok(Some(entry)) => {
                    items.insert(entry.id.clone(), item);
                    entries.push(entry);
                }
                Ok(None) => {}
                Err(Halt::Unwanted) => return Err(Halt::Unwanted),
                Err(Halt::Late) => shelldata::log::line("clipboard: an entry took too long"),
                Err(Halt::Failed(e)) => log("an entry gave", &e),
            }
        }
        Ok((History::On, entries))
    }

    /// Waits as part of a reading, which makes way for a pick and ends with the panel.
    fn wanted<T: RuntimeType + 'static>(&self, op: IAsyncOperation<T>, end: Instant) -> Result<T, Halt> {
        finish(self.queue, op, end, || !WATCHING.load(Relaxed) || self.queue.hurried())
    }

    /// None for what is neither a text nor a picture.
    fn entry(&self, item: &ClipboardHistoryItem, end: Instant) -> Result<Option<Entry>, Halt> {
        let id = item.Id()?.to_string_lossy();
        let content = item.Content()?;
        if content.Contains(&StandardDataFormats::Text()?)? {
            let text = self.wanted(content.GetTextAsync()?, end)?;
            // A character takes two units at most: this is all of what is looked at.
            let begin = String::from_utf16_lossy(&text[..text.len().min(2 * LOOK)]);
            return Ok(Some(Entry::text(id, &begin)));
        }
        if !content.Contains(&StandardDataFormats::Bitmap()?)? {
            return Ok(None);
        }
        let stream = self.wanted(self.wanted(content.GetBitmapAsync()?, end)?.OpenReadAsync()?, end)?;
        let decoder = self.wanted(BitmapDecoder::CreateAsync(&stream)?, end)?;
        let (width, height) = fit((decoder.PixelWidth()?, decoder.PixelHeight()?), PICTURE);
        // The decoder makes it smaller on the way: a photo never lies here whole.
        let how = BitmapTransform::new()?;
        how.SetScaledWidth(width)?;
        how.SetScaledHeight(height)?;
        how.SetInterpolationMode(BitmapInterpolationMode::Fant)?;
        let data = decoder.GetPixelDataTransformedAsync(
            BitmapPixelFormat::Bgra8,
            BitmapAlphaMode::Premultiplied,
            &how,
            ExifOrientationMode::IgnoreExifOrientation,
            ColorManagementMode::DoNotColorManage,
        )?;
        let pixels = self.wanted(data, end)?.DetachPixelData()?.to_vec();
        let whole = pixels.len() == width as usize * height as usize * 4;
        Ok(whole.then_some(Entry { id, body: Body::Image { width, height, pixels } }))
    }

    fn paste(&self, id: &str, to: isize) -> Result<(), Halt> {
        let Some(item) = self.item(id) else { return Ok(()) };
        put(&item)?;
        self.type_paste(to);
        Ok(())
    }

    fn plain(&self, id: &str, to: isize) -> Result<(), Halt> {
        let Some(item) = self.item(id) else { return Ok(()) };
        let content = item.Content()?;
        if !content.Contains(&StandardDataFormats::Text()?)? {
            return self.paste(id, to);
        }
        let text = finish(self.queue, content.GetTextAsync()?, Instant::now() + ENTRY, || false)?;
        let bare = DataPackage::new()?;
        bare.SetText(&text)?;
        Clipboard::SetContent(&bare)?;
        // Without it the text would go with us. It is there for now all the same.
        if let Err(e) = Clipboard::Flush() {
            log("it stays ours", &e);
        }
        self.type_paste(to);
        Ok(())
    }

    fn type_paste(&self, to: isize) {
        if self.give(to) {
            input::settle(HWND(to as _));
            if !input::paste() {
                shelldata::log::line("clipboard: the keys were not taken");
            }
        }
    }

    /// The window gets the foreground back, unless the user went to a third one meanwhile.
    fn give(&self, to: isize) -> bool {
        // SAFETY: a query.
        let front = unsafe { GetForegroundWindow() }.0 as isize;
        [0, self.panel, to].contains(&front) && input::give_foreground(HWND(to as _))
    }

    /// Does what the switch in Windows' settings does, or shows that switch if this is not enough.
    fn enable(&self) -> Result<(), Halt> {
        let on = 1u32;
        // SAFETY: the value is a number of 4 bytes, as is said.
        let written = unsafe { RegSetKeyValueW(HKEY_CURRENT_USER, w!(r"Software\Microsoft\Clipboard"), w!("EnableClipboardHistory"), REG_DWORD.0, Some((&raw const on).cast()), size_of::<u32>() as u32) };
        if let Err(e) = written.ok() {
            log("turning it on gave", &e);
        }
        let is_on = || Clipboard::IsHistoryEnabled().unwrap_or(false);
        if !self.queue.bell.wait(Instant::now() + Duration::from_secs(1), is_on) {
            // SAFETY: constant texts.
            unsafe { ShellExecuteW(None, w!("open"), w!("ms-settings:clipboard"), None, None, SW_SHOWNORMAL) };
        }
        self.refresh()
    }
}

fn put(item: &ClipboardHistoryItem) -> Result<(), Halt> {
    match Clipboard::SetHistoryItemAsContent(item)? {
        SetHistoryItemAsContentStatus::Success => Ok(()),
        _ => Err(Error::from_hresult(E_FAIL).into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A thread that notes its jobs, beside Windows' clipboard.
    fn noted(queue: &Arc<Queue>) -> std::thread::JoinHandle<Vec<String>> {
        let its = queue.clone();
        std::thread::spawn(move || {
            let mut all = Vec::new();
            its.serve(|job| {
                all.push(match job {
                    Job::Refresh => "refresh".into(),
                    Job::Delete(id) => id,
                    _ => "other".into(),
                });
            });
            all
        })
    }

    #[test]
    fn jobs_are_done_in_order_until_stop() {
        let queue = Queue::new().unwrap();
        let jobs = Jobs(Some(queue.clone()));
        let thread = noted(&queue);
        for i in 0..50 {
            jobs.send(Job::Delete(i.to_string()));
        }
        jobs.send(Job::Clear);
        jobs.send(Job::Stop);
        let mut want: Vec<String> = (0..50).map(|i| i.to_string()).collect();
        want.push("other".into());
        assert_eq!(thread.join().unwrap(), want);
        jobs.send(Job::Refresh);
        assert!(queue.lock().is_none());
        Jobs(None).send(Job::Refresh);
    }

    #[test]
    fn a_thread_nobody_can_reach_ends() {
        let queue = Queue::new().unwrap();
        let thread = noted(&queue);
        drop(Jobs(Some(queue)));
        assert!(thread.join().unwrap().is_empty());
    }

    #[test]
    fn many_changes_are_one_reading() {
        let queue = Queue::new().unwrap();
        for job in [Job::Refresh, Job::Refresh, Job::Clear, Job::Refresh, Job::Refresh, Job::Stop] {
            queue.send(job);
        }
        assert_eq!(noted(&queue).join().unwrap(), ["refresh", "other", "refresh"]);
    }

    #[test]
    fn a_wait_ends_in_time_and_serves_messages() {
        let bell = Bell::new().unwrap();
        static CAME: AtomicBool = AtomicBool::new(false);
        extern "system" fn tick(_: HWND, _: u32, _: usize, _: u32) {
            CAME.store(true, Relaxed);
        }
        // SAFETY: a timer of this thread, whose message the wait hands out.
        let timer = unsafe { SetTimer(None, 0, 10, Some(tick)) };
        let begin = Instant::now();
        assert!(!bell.wait(begin + Duration::from_millis(120), || false));
        let took = begin.elapsed();
        assert!(took >= Duration::from_millis(120) && took < Duration::from_millis(600), "{took:?}");
        assert!(CAME.load(Relaxed));
        // SAFETY: the timer above.
        unsafe { KillTimer(None, timer) }.unwrap();
    }

    #[test]
    fn a_pick_makes_a_reading_give_up() {
        let queue = Queue::new().unwrap();
        queue.send(Job::Delete(String::new()));
        assert!(!queue.hurried());
        let other = queue.clone();
        let begin = Instant::now();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(40));
            other.send(Job::Paste(String::new(), 0));
        });
        assert!(queue.bell.wait(begin + Duration::from_secs(20), || queue.hurried()));
        assert!(begin.elapsed() < Duration::from_secs(2));
    }

    #[test]
    fn nothing_leaks_when_the_panel_is_gone() {
        let what = Arc::new(());
        assert!(!post(0x7FFF_FFF0, MSG_HISTORY, what.clone()));
        assert_eq!(Arc::strong_count(&what), 1);
    }

    #[test]
    #[ignore = "asks the clipboard of this PC, which has to refuse or hand over; says only how it went"]
    fn the_thread_starts_answers_and_ends() {
        // SAFETY: a window of this thread that only takes messages.
        let panel = unsafe { CreateWindowExW(WINDOW_EX_STYLE(0), w!("Static"), None, WINDOW_STYLE(0), 0, 0, 0, 0, Some(HWND_MESSAGE), None, None, None) }.unwrap();
        WATCHING.store(true, Relaxed);
        let jobs = spawn(panel);
        jobs.send(Job::Refresh);
        let (begin, mut m) = (Instant::now(), MSG::default());
        let state = loop {
            assert!(begin.elapsed() < Duration::from_secs(20));
            // SAFETY: the box in our message is taken once.
            unsafe {
                if PeekMessageW(&mut m, Some(panel), 0, 0, PM_REMOVE).as_bool() && m.message == MSG_HISTORY {
                    break Box::from_raw(m.lParam.0 as *mut (History, Vec<Entry>)).0;
                }
            }
            std::thread::sleep(Duration::from_millis(5));
        };
        println!("{state:?} after {:?}", begin.elapsed());
        jobs.send(Job::Stop);
        let queue = jobs.0.clone().unwrap();
        while queue.lock().is_some() {
            assert!(begin.elapsed() < Duration::from_secs(20));
            std::thread::sleep(Duration::from_millis(5));
        }
        WATCHING.store(false, Relaxed);
        // SAFETY: ours.
        unsafe { DestroyWindow(panel) }.unwrap();
    }
}

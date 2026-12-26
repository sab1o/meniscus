//! What apps told the user: the notifications Windows keeps. Read only where the user allows it;
//! each look is a short thread, nothing waits in between.

use shelldata::Image;
use std::sync::Mutex;
use windows::UI::Notifications::Management::{UserNotificationListener as Listener, UserNotificationListenerAccessStatus as Access};
use windows::UI::Notifications::{KnownNotificationBindings, NotificationKinds, UserNotification};
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx, CoUninitialize};
use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_APP};

/// To the window that looked: [`take`] has what there is.
pub const WM_NOTES: u32 = WM_APP + 16;
/// Older ones than this many are left to Windows.
const MOST: usize = 200;
/// What was read already, so that a new look reads only what is new.
static READ: Mutex<Vec<Note>> = Mutex::new(Vec::new());

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Note {
    pub id: u32,
    pub app: String,
    /// The name Windows knows the app by.
    pub from: String,
    pub title: String,
    pub body: String,
    /// When, in ticks of 100 ns since 1601.
    pub at: i64,
}

/// How long ago, in a word.
pub fn ago(at: i64, now: i64) -> String {
    match (now - at) / 600_000_000 {
        ..1 => "now".into(),
        m @ 1..60 => format!("{m} min"),
        m @ 60..1440 => format!("{} h", m / 60),
        m => format!("{} d", m / 1440),
    }
}

pub fn now() -> i64 {
    // SAFETY: a plain query.
    let t = unsafe { windows::Win32::System::SystemInformation::GetSystemTimeAsFileTime() };
    (i64::from(t.dwHighDateTime) << 32) | i64::from(t.dwLowDateTime)
}

type Found = (Vec<Note>, Vec<(String, Image)>);
static FOUND: Mutex<Option<Found>> = Mutex::new(None);

pub fn take() -> Option<Found> {
    FOUND.lock().ok()?.take()
}

pub fn read(n: &UserNotification) -> windows_core::Result<Note> {
    let info = n.AppInfo()?;
    let from = info.AppUserModelId().map(|s| s.to_string()).unwrap_or_default();
    let app = info.DisplayInfo().and_then(|d| d.DisplayName()).map(|s| s.to_string()).unwrap_or_default();
    let mut texts = Vec::new();
    if let Ok(b) = n.Notification()?.Visual()?.GetBinding(&KnownNotificationBindings::ToastGeneric()?) {
        for t in b.GetTextElements()? {
            texts.push(t.Text()?.to_string().split_whitespace().collect::<Vec<_>>().join(" "));
        }
    }
    let mut texts = texts.into_iter().filter(|t| !t.is_empty());
    // One without a word of its own at least says whose it is.
    let known = from.split(['!', '_']).next().and_then(|f| f.rsplit(['.', '\\', '/']).next()).unwrap_or_default();
    let app = if app.is_empty() { known.to_string() } else { app };
    let title = texts.next().unwrap_or_else(|| if app.is_empty() { "Notification".into() } else { app.clone() });
    Ok(Note { id: n.Id()?, app, from, title, body: texts.collect::<Vec<_>>().join(" "), at: n.CreationTime()?.UniversalTime })
}

fn with(what: impl FnOnce(&Listener) -> windows_core::Result<()> + Send + 'static) {
    let _ = std::thread::Builder::new().name("notes".into()).spawn(move || {
        // SAFETY: COM for this thread, let go once everything of it is dropped.
        let com = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_ok();
        if let Ok(l) = Listener::Current()
            && l.GetAccessStatus() == Ok(Access::Allowed)
        {
            let _ = what(&l);
        }
        if com {
            // SAFETY: as above.
            unsafe { CoUninitialize() };
        }
    });
}

fn give(to: isize, notes: Vec<Note>, mut faces: Vec<(String, Image)>) {
    if let Ok(mut f) = FOUND.lock() {
        // Faces of a look nobody has taken yet are still wanted.
        if let Some(was) = f.take() {
            faces.extend(was.1);
        }
        *f = Some((notes, faces));
    }
    // SAFETY: a post to a window that may be gone.
    let _ = unsafe { PostMessageW(Some(HWND(to as _)), WM_NOTES, WPARAM(0), LPARAM(0)) };
}

/// Asks for all there is; the newest comes first.
pub fn look(to: HWND) {
    let to = to.0 as isize;
    with(move |l| {
        let all = l.GetNotificationsAsync(NotificationKinds::Toast)?.join()?;
        let mut all: Vec<_> = all.into_iter().filter_map(|n| Some((n.CreationTime().ok()?.UniversalTime, n.Id().ok()?, n))).collect();
        all.sort_by_key(|n| std::cmp::Reverse(n.0));
        // To read one takes a while: each is read once.
        let known = READ.lock().map(|r| r.clone()).unwrap_or_default();
        let notes: Vec<Note> = all.iter().take(MOST).filter_map(|(at, id, n)| known.iter().find(|k| (k.id, k.at) == (*id, *at)).cloned().or_else(|| read(n).ok())).collect();
        if let Ok(mut r) = READ.lock() {
            r.clone_from(&notes);
        }
        give(to, notes.clone(), Vec::new());
        // Of each app once; every window that shows them wants them.
        let mut from: Vec<&String> = notes.iter().map(|n| &n.from).collect();
        from.sort();
        from.dedup();
        let faces: Vec<_> = from.into_iter().filter_map(|f| Some((f.clone(), crate::face::of(f)?))).collect();
        if !faces.is_empty() {
            give(to, notes, faces);
        }
        Ok(())
    });
}

/// Takes notifications off Windows' list, then looks at what is left.
pub fn drop_these(ids: Vec<u32>, to: HWND) {
    let to = to.0 as isize;
    with(move |l| {
        for id in ids {
            let _ = l.RemoveNotification(id);
        }
        look(HWND(to as _));
        Ok(())
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    /// How many there are, and what keeps the others from being read; nothing of what they say.
    #[test]
    #[ignore = "reads the notifications of this PC"]
    fn they_can_be_read() {
        // SAFETY: COM of this thread.
        let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        let l = Listener::Current().unwrap();
        println!("access {:?}", l.GetAccessStatus());
        let all = l.GetNotificationsAsync(NotificationKinds::Toast).unwrap().join().unwrap();
        let read: Vec<_> = all.into_iter().map(|n| read(&n)).collect();
        println!("{} of {} read, {:?}", read.iter().filter(|r| r.is_ok()).count(), read.len(), read.iter().find_map(|r| r.as_ref().err()));
    }

    #[test]
    fn ages_are_told_in_a_word() {
        let min = 600_000_000;
        let told = |m: i64| ago(0, m * min);
        assert_eq!([told(0), told(5), told(59), told(61), told(1441 * 2)], ["now", "5 min", "59 min", "1 h", "2 d"]);
    }
}

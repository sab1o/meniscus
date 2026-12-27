//! The recorder sleeps on its own capture deadline and incoming messages together.
//! A timer tick needs neither a helper thread nor a channel allocation.
use super::{Msg, now};
use std::cell::Cell;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};
use windows::Win32::Foundation::{HANDLE, WAIT_EVENT, WAIT_OBJECT_0};
use windows::Win32::System::Threading::*;
use windows_core::{Error, Result};

#[derive(Clone)]
pub(super) struct Post {
    to: Sender<Msg>,
    event: Arc<OwnedHandle>,
}

pub(super) struct Inbox {
    from: Receiver<Msg>,
    event: Arc<OwnedHandle>,
    timer: OwnedHandle,
    armed: Cell<Option<i64>>,
}

pub(super) fn pair() -> Result<(Post, Inbox)> {
    let (to, from) = channel();
    // SAFETY: unnamed auto-reset objects, each owned exactly once.
    unsafe {
        let event = Arc::new(OwnedHandle::from_raw_handle(CreateEventW(None, false, false, None)?.0));
        let timer = OwnedHandle::from_raw_handle(CreateWaitableTimerExW(None, None, CREATE_WAITABLE_TIMER_HIGH_RESOLUTION, TIMER_ALL_ACCESS.0)?.0);
        Ok((Post { to, event: event.clone() }, Inbox { from, event, timer, armed: Cell::new(None) }))
    }
}

impl Post {
    pub(super) fn send(&self, msg: Msg) -> Result<()> {
        self.to.send(msg).map_err(|_| super::film::gone())?;
        // SAFETY: the sender holds the event until after the signal.
        unsafe { SetEvent(HANDLE(self.event.as_raw_handle())) }
    }
}

impl Inbox {
    pub(super) fn next(&self, frame: Option<i64>, trim: Option<i64>) -> Result<Msg> {
        let event = HANDLE(self.event.as_raw_handle());
        let timer = HANDLE(self.timer.as_raw_handle());
        let deadline = match (frame, trim) {
            (Some(a), Some(b)) => Some(a.min(b)),
            _ => frame.or(trim),
        };
        loop {
            // Check the queue before every wait. Multiple sends may share one signal.
            if let Ok(msg) = self.from.try_recv() {
                return Ok(msg);
            }
            let Some(at) = deadline else {
                // SAFETY: no timer for an event-driven capture without expiring data.
                if unsafe { WaitForSingleObject(event, INFINITE) } != WAIT_OBJECT_0 {
                    return Err(Error::from_thread());
                }
                continue;
            };
            let left = at - now();
            if left > 0 {
                // SAFETY: both handles live for the whole wait. No graphics lock is held.
                unsafe {
                    // Encoder callbacks often arrive in pairs before the same frame.
                    if self.armed.get() != Some(at) {
                        SetWaitableTimer(timer, &-left, 0, None, None, false)?;
                        self.armed.set(Some(at));
                    }
                    match WaitForMultipleObjects(&[event, timer], false, INFINITE) {
                        WAIT_OBJECT_0 => continue,
                        WAIT_EVENT(1) => self.armed.set(None),
                        _ => return Err(Error::from_thread()),
                    }
                }
            }
            return Ok(if trim == Some(at) { Msg::Trim } else { Msg::Frame });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn messages_and_expiry_interrupt_capture() {
        let (to, from) = pair().unwrap();
        to.send(Msg::Wants).unwrap();
        to.send(Msg::Has).unwrap();
        assert!(matches!(from.next(Some(0), None), Ok(Msg::Wants)));
        assert!(matches!(from.next(Some(0), None), Ok(Msg::Has)));
        assert!(matches!(from.next(Some(now() + 10_000), None), Ok(Msg::Frame)));
        assert!(matches!(from.next(Some(now() + 100_000), Some(0)), Ok(Msg::Trim)));
        std::thread::spawn(move || to.send(Msg::Stop).unwrap());
        assert!(matches!(from.next(Some(now() + 10_000_000), None), Ok(Msg::Stop)));
    }
}

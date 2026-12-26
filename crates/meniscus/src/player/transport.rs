//! The keys for media, and what Windows shows of a film that plays: the dock's own view of media reads that too.

use windows::Foundation::{TimeSpan, TypedEventHandler};
use windows::Media::*;
use windows::Win32::Foundation::HWND;
use windows::Win32::System::WinRT::ISystemMediaTransportControlsInterop;
use windows_core::{HSTRING, Ref, Result, factory};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Press {
    Play(bool),
    Go(isize),
    To(f64),
}

pub struct Transport(SystemMediaTransportControls);

fn span(secs: f64) -> TimeSpan {
    TimeSpan { Duration: (secs.max(0.0) * 1e7) as i64 }
}

impl Transport {
    /// `press` is called on a thread of Windows'.
    pub fn new(hwnd: HWND, press: impl Fn(Press) + Send + Sync + 'static) -> Result<Self> {
        // SAFETY: a window of this thread, there for as long as what is made here.
        let c: SystemMediaTransportControls = unsafe { factory::<SystemMediaTransportControls, ISystemMediaTransportControlsInterop>()?.GetForWindow(hwnd)? };
        c.SetIsPlayEnabled(true)?;
        c.SetIsPauseEnabled(true)?;
        c.SetIsStopEnabled(true)?;
        let press = std::sync::Arc::new(press);
        let to = press.clone();
        c.ButtonPressed(&TypedEventHandler::new(move |_: Ref<'_, SystemMediaTransportControls>, e: Ref<'_, SystemMediaTransportControlsButtonPressedEventArgs>| {
            let Some(e) = e.as_ref() else { return Ok(()) };
            press(match e.Button()? {
                SystemMediaTransportControlsButton::Play => Press::Play(true),
                SystemMediaTransportControlsButton::Pause | SystemMediaTransportControlsButton::Stop => Press::Play(false),
                SystemMediaTransportControlsButton::Next => Press::Go(1),
                SystemMediaTransportControlsButton::Previous => Press::Go(-1),
                _ => return Ok(()),
            });
            Ok(())
        }))?;
        c.PlaybackPositionChangeRequested(&TypedEventHandler::new(move |_: Ref<'_, SystemMediaTransportControls>, e: Ref<'_, PlaybackPositionChangeRequestedEventArgs>| {
            if let Some(e) = e.as_ref() {
                to(Press::To(e.RequestedPlaybackPosition()?.Duration as f64 / 1e7));
            }
            Ok(())
        }))?;
        Ok(Self(c))
    }

    pub fn film(&self, name: &str, others: bool) -> Result<()> {
        self.0.SetIsEnabled(true)?;
        self.0.SetIsNextEnabled(others)?;
        self.0.SetIsPreviousEnabled(others)?;
        let d = self.0.DisplayUpdater()?;
        d.SetType(MediaPlaybackType::Video)?;
        d.VideoProperties()?.SetTitle(&HSTRING::from(name))?;
        d.Update()
    }

    pub fn plays(&self, on: bool, rate: f64) -> Result<()> {
        self.0.SetPlaybackRate(rate)?;
        self.0.SetPlaybackStatus(if on { MediaPlaybackStatus::Playing } else { MediaPlaybackStatus::Paused })
    }

    pub fn time(&self, now: f64, long: f64) -> Result<()> {
        let t = SystemMediaTransportControlsTimelineProperties::new()?;
        t.SetEndTime(span(long))?;
        t.SetMaxSeekTime(span(long))?;
        t.SetPosition(span(now))?;
        self.0.UpdateTimelineProperties(&t)
    }

    /// Nothing is there to be shown any more.
    pub fn gone(&self) {
        let _ = self.0.SetPlaybackStatus(MediaPlaybackStatus::Closed);
        let _ = self.0.SetIsEnabled(false);
    }
}

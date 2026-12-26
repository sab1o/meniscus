//! How loud the default output is: read, followed, and changed.

use crate::appcommand::Volume;
use std::sync::{Condvar, Mutex, MutexGuard, PoisonError};
use std::time::Duration;
use windows::Win32::Foundation::{HWND, LPARAM, PROPERTYKEY, WPARAM};
use windows::Win32::Media::Audio::Endpoints::{IAudioEndpointVolume, IAudioEndpointVolumeCallback, IAudioEndpointVolumeCallback_Impl};
use windows::Win32::Media::Audio::*;
use windows::Win32::System::Com::{CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoUninitialize};
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;
use windows_core::{PCWSTR, Result, implement};

/// Where a change is told. The audio service calls on threads of its own, where nothing but a post is allowed.
#[derive(Clone, Copy)]
pub(crate) struct Bell {
    pub hwnd: isize,
    pub msg: u32,
}

impl Bell {
    pub fn ring(self) {
        // SAFETY: a post without pointers; a window that is gone fails it.
        let _ = unsafe { PostMessageW(Some(HWND(self.hwnd as _)), self.msg, WPARAM(0), LPARAM(0)) };
    }
}

#[implement(IAudioEndpointVolumeCallback)]
struct Loudness(Bell);

impl IAudioEndpointVolumeCallback_Impl for Loudness_Impl {
    fn OnNotify(&self, _: *mut AUDIO_VOLUME_NOTIFICATION_DATA) -> Result<()> {
        self.0.ring();
        Ok(())
    }
}

#[implement(IMMNotificationClient)]
struct Devices(Bell);

impl IMMNotificationClient_Impl for Devices_Impl {
    fn OnDeviceStateChanged(&self, _: &PCWSTR, _: DEVICE_STATE) -> Result<()> {
        Ok(())
    }

    fn OnDeviceAdded(&self, _: &PCWSTR) -> Result<()> {
        Ok(())
    }

    fn OnDeviceRemoved(&self, _: &PCWSTR) -> Result<()> {
        Ok(())
    }

    fn OnDefaultDeviceChanged(&self, flow: EDataFlow, role: ERole, _: &PCWSTR) -> Result<()> {
        if (flow, role) == (eRender, eConsole) {
            self.0.ring();
        }
        Ok(())
    }

    fn OnPropertyValueChanged(&self, _: &PCWSTR, _: &PROPERTYKEY) -> Result<()> {
        Ok(())
    }
}

pub(crate) fn enumerator() -> Result<IMMDeviceEnumerator> {
    // SAFETY: a documented class; the caller has COM.
    unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL) }
}

/// The volume of the device that is default now.
fn endpoint(all: &IMMDeviceEnumerator) -> Result<IAudioEndpointVolume> {
    // SAFETY: plain calls on objects of this thread.
    unsafe { all.GetDefaultAudioEndpoint(eRender, eConsole)?.Activate(CLSCTX_ALL, None) }
}

/// The device in use, and who hears of its changes.
struct Output {
    volume: IAudioEndpointVolume,
    told: Option<IAudioEndpointVolumeCallback>,
}

impl Output {
    fn open(all: &IMMDeviceEnumerator, bell: Bell) -> Option<Self> {
        let volume = endpoint(all).ok()?;
        let told: IAudioEndpointVolumeCallback = Loudness(bell).into();
        // SAFETY: the callback is kept until it is unregistered in `drop`.
        let done = unsafe { volume.RegisterControlChangeNotify(&told) };
        Some(Self { volume, told: done.is_ok().then_some(told) })
    }
}

impl Drop for Output {
    fn drop(&mut self) {
        if let Some(told) = &self.told {
            // SAFETY: registered here before, on this thread.
            let _ = unsafe { self.volume.UnregisterControlChangeNotify(told) };
        }
    }
}

pub struct Audio {
    all: IMMDeviceEnumerator,
    devices: Option<IMMNotificationClient>,
    output: Option<Output>,
    bell: Bell,
}

impl Audio {
    /// Posts `volume_msg` when level or mute change, `output_msg` when another device becomes the default.
    pub fn new(hwnd: HWND, volume_msg: u32, output_msg: u32) -> Result<Self> {
        let all = enumerator()?;
        let bell = |msg| Bell { hwnd: hwnd.0 as isize, msg };
        let devices: IMMNotificationClient = Devices(bell(output_msg)).into();
        // SAFETY: the client is kept until it is unregistered in `drop`.
        let done = unsafe { all.RegisterEndpointNotificationCallback(&devices) };
        let output = Output::open(&all, bell(volume_msg));
        Ok(Self { all, devices: done.is_ok().then_some(devices), output, bell: bell(volume_msg) })
    }

    /// Follows the device that is default now.
    pub fn rebind(&mut self) {
        self.output = None;
        self.output = Output::open(&self.all, self.bell);
    }

    /// The level from 0 to 1, and whether it is muted.
    pub fn read(&self) -> Option<(f32, bool)> {
        let v = &self.output.as_ref()?.volume;
        // SAFETY: plain queries of this thread's object.
        unsafe { Some((v.GetMasterVolumeLevelScalar().ok()?, v.GetMute().ok()?.as_bool())) }
    }

    /// Does what a volume key asks.
    pub fn key(&self, key: Volume) {
        let Some(Output { volume, .. }) = &self.output else { return };
        // SAFETY: plain calls on this thread's object; no context is given.
        let done = unsafe {
            match key {
                Volume::Up => volume.VolumeStepUp(std::ptr::null()),
                Volume::Down => volume.VolumeStepDown(std::ptr::null()),
                Volume::Mute => volume.GetMute().and_then(|m| volume.SetMute(!m.as_bool(), std::ptr::null())),
            }
        };
        if let Err(e) = done {
            shelldata::log::line(&format!("volume key: {:#x}", e.code().0));
        }
    }
}

impl Drop for Audio {
    fn drop(&mut self) {
        if let Some(devices) = &self.devices {
            // SAFETY: registered in `new`, on this thread.
            let _ = unsafe { self.all.UnregisterEndpointNotificationCallback(devices) };
        }
    }
}

/// How long the thread that sets the level waits for another wish.
const LINGER: Duration = Duration::from_secs(1);

/// The newest wish for a level, and whether a thread is there to grant it.
struct Slider {
    wish: Mutex<(Option<f32>, bool)>,
    came: Condvar,
}

impl Slider {
    const fn new() -> Self {
        Self { wish: Mutex::new((None, false)), came: Condvar::new() }
    }

    fn lock(&self) -> MutexGuard<'_, (Option<f32>, bool)> {
        self.wish.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// True when a thread has to be started for it.
    fn ask(&self, level: f32) -> bool {
        let mut w = self.lock();
        w.0 = Some(level);
        self.came.notify_one();
        !std::mem::replace(&mut w.1, true)
    }

    /// The next wish, None when there was none for this long.
    fn next(&self, linger: Duration) -> Option<f32> {
        let (mut w, _) = self.came.wait_timeout_while(self.lock(), linger, |w| w.0.is_none()).unwrap_or_else(PoisonError::into_inner);
        w.0.take()
    }

    /// The thread wants to end. False if a wish came just now: then it has to go on.
    fn leave(&self) -> bool {
        let mut w = self.lock();
        w.1 = w.0.is_some();
        !w.1
    }

    /// Grants wishes until none come. `open` makes what sets the level.
    fn serve<F: FnMut(f32)>(&self, linger: Duration, open: impl Fn() -> F) {
        loop {
            let mut set = open();
            while let Some(level) = self.next(linger) {
                set(level);
            }
            // Let go before anybody can start another thread.
            drop(set);
            if self.leave() {
                return;
            }
        }
    }
}

static SLIDER: Slider = Slider::new();

/// Sets the level without waiting for the device. Of many wishes the last one counts.
pub fn set_soon(level: f32) {
    if level.is_nan() || !SLIDER.ask(level.clamp(0.0, 1.0)) {
        return;
    }
    let thread = std::thread::Builder::new().name("volume".into()).spawn(|| {
        // SAFETY: COM of this thread, let go after everything that uses it.
        let com = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_ok();
        SLIDER.serve(LINGER, setter);
        if com {
            // SAFETY: as above.
            unsafe { CoUninitialize() };
        }
    });
    if thread.is_err() {
        // The next wish tries again.
        *SLIDER.lock() = (None, false);
    }
}

/// What sets the level of the output that is default now.
fn setter() -> impl FnMut(f32) {
    let volume = enumerator().and_then(|all| endpoint(&all)).ok();
    let mut muted = true;
    move |level| {
        let Some(v) = &volume else { return };
        // SAFETY: plain calls on this thread's object; no context is given.
        unsafe {
            let _ = v.SetMasterVolumeLevelScalar(level, std::ptr::null());
            // Once is enough: Windows tells everybody each time.
            if level > 0.0 && std::mem::take(&mut muted) {
                let _ = v.SetMute(false, std::ptr::null());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};
    use std::time::Instant;
    use windows::Win32::System::Com::COINIT_APARTMENTTHREADED;

    #[test]
    fn the_last_wish_is_granted_and_few_of_the_others() {
        let (slider, set, opened) = (Slider::new(), Mutex::new(Vec::new()), AtomicUsize::new(0));
        std::thread::scope(|s| {
            let begin = Instant::now();
            assert!(slider.ask(0.0));
            s.spawn(|| {
                slider.serve(Duration::from_millis(60), || {
                    opened.fetch_add(1, SeqCst);
                    // A slow driver.
                    |level| {
                        std::thread::sleep(Duration::from_millis(5));
                        set.lock().unwrap().push(level);
                    }
                });
            });
            for i in 1..=1000 {
                assert!(!slider.ask(i as f32 / 1000.0));
            }
            assert!(begin.elapsed() < Duration::from_millis(100));
        });
        let set = set.into_inner().unwrap();
        assert_eq!((set.last(), opened.into_inner()), (Some(&1.0), 1));
        assert!(set.len() < 100, "{}", set.len());
        // It has ended: the next wish needs a new thread.
        assert!(slider.ask(0.5));
    }

    #[test]
    fn a_wish_at_the_very_end_is_not_lost() {
        let slider = Slider::new();
        assert!(slider.ask(0.1));
        assert_eq!(slider.next(Duration::ZERO), Some(0.1));
        assert_eq!(slider.next(Duration::ZERO), None);
        assert!(!slider.ask(0.2) && !slider.leave());
        assert_eq!(slider.next(Duration::ZERO), Some(0.2));
        assert!(slider.leave());
    }

    #[test]
    fn a_device_if_there_is_one_has_a_level() {
        // SAFETY: COM of this test's thread, for as long as it runs.
        let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
        if let Ok(mut a) = Audio::new(HWND(0x7FFF_FFF0 as _), 0, 0) {
            let second = Audio::new(HWND(0x7FFF_FFF0 as _), 0, 0);
            drop(second);
            a.rebind();
            assert!(a.read().is_none_or(|(level, _)| (0.0..=1.0).contains(&level)));
        }
    }
}

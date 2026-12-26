//! The microphones of this PC, and whether Windows lets programs hear them.

use windows::Win32::Devices::FunctionDiscovery::PKEY_Device_FriendlyName;
use windows::Win32::Media::Audio::*;
use windows::Win32::System::Com::{CLSCTX_ALL, CoCreateInstance, CoTaskMemFree, STGM_READ};
use windows::Win32::System::Registry::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE};
use windows::Win32::Foundation::PROPERTYKEY;
use windows_core::{HSTRING, PCWSTR, Result, implement};

/// Windows' own page with the switches for it: nobody else may turn them.
pub const PAGE: &str = "ms-settings:privacy-microphone";
const CONSENT: &str = r"Software\Microsoft\Windows\CurrentVersion\CapabilityAccessManager\ConsentStore\microphone";

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Mic {
    pub id: String,
    pub name: String,
}

pub fn id_of(one: &IMMDevice) -> Result<String> {
    // SAFETY: the name is Windows' own and freed here.
    unsafe {
        let name = one.GetId()?;
        let id = name.to_string().unwrap_or_default();
        CoTaskMemFree(Some(name.0.cast()));
        Ok(id)
    }
}

/// Those that are plugged in.
pub fn all() -> Vec<Mic> {
    // SAFETY: COM objects of this thread, which has COM.
    let list = || -> Result<Vec<Mic>> {
        unsafe {
            let from: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
            let list = from.EnumAudioEndpoints(eCapture, DEVICE_STATE_ACTIVE)?;
            (0..list.GetCount()?)
                .map(|i| {
                    let one = list.Item(i)?;
                    let name = one.OpenPropertyStore(STGM_READ)?.GetValue(&PKEY_Device_FriendlyName)?.to_string();
                    Ok(Mic { id: id_of(&one)?, name })
                })
                .collect()
        }
    };
    list().unwrap_or_default()
}

#[implement(IMMNotificationClient)]
struct Sink(Box<dyn Fn() + Send + Sync>);

impl Sink {
    fn tell(&self) -> Result<()> {
        (self.0)();
        Ok(())
    }
}

impl IMMNotificationClient_Impl for Sink_Impl {
    fn OnDeviceStateChanged(&self, _: &PCWSTR, _: DEVICE_STATE) -> Result<()> { self.tell() }
    fn OnDeviceAdded(&self, _: &PCWSTR) -> Result<()> { self.tell() }
    fn OnDeviceRemoved(&self, _: &PCWSTR) -> Result<()> { self.tell() }
    fn OnDefaultDeviceChanged(&self, _: EDataFlow, _: ERole, _: &PCWSTR) -> Result<()> { self.tell() }
    fn OnPropertyValueChanged(&self, _: &PCWSTR, _: &PROPERTYKEY) -> Result<()> { Ok(()) }
}

/// Tells of each microphone and speaker that comes, goes or becomes the usual one, for as long as it is kept.
pub struct Watch {
    all: IMMDeviceEnumerator,
    sink: IMMNotificationClient,
}

impl Watch {
    /// `told` is called on a thread of Windows', which is not to be kept waiting. This thread needs COM.
    pub fn new(told: impl Fn() + Send + Sync + 'static) -> Result<Self> {
        let sink: IMMNotificationClient = Sink(Box::new(told)).into();
        // SAFETY: the sink is kept until it is let go of in `drop`.
        unsafe {
            let all: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
            all.RegisterEndpointNotificationCallback(&sink)?;
            Ok(Self { all, sink })
        }
    }
}

impl Drop for Watch {
    fn drop(&mut self) {
        // SAFETY: registered in `new`.
        let _ = unsafe { self.all.UnregisterEndpointNotificationCallback(&self.sink) };
    }
}

/// The one with this `id` while it is plugged in, else the one Windows uses.
pub fn one(from: &IMMDeviceEnumerator, id: &str) -> Result<IMMDevice> {
    // SAFETY: plain queries.
    unsafe {
        let chosen = if id.is_empty() { None } else { from.GetDevice(&HSTRING::from(id)).ok() };
        match chosen.filter(|d| d.GetState().is_ok_and(|s| s == DEVICE_STATE_ACTIVE)) {
            Some(d) => Ok(d),
            None => from.GetDefaultAudioEndpoint(eCapture, eConsole),
        }
    }
}

/// Whether Windows keeps programs like ours from the microphone: for this PC, this user, or all that are not from its
/// store. It says nothing where it never was asked.
pub fn blocked() -> bool {
    let apart = format!(r"{CONSENT}\NonPackaged");
    [(HKEY_LOCAL_MACHINE, CONSENT), (HKEY_CURRENT_USER, CONSENT), (HKEY_CURRENT_USER, &apart)].into_iter().any(|(root, path)| crate::defaults::read(root, path, "Value").is_some_and(|v| denies(&v)))
}

fn denies(v: &str) -> bool {
    v.eq_ignore_ascii_case("deny")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What Windows does as something is plugged in, without anything being plugged in.
    #[test]
    fn whatever_comes_or_goes_is_told() {
        use std::sync::{Arc, atomic::{AtomicUsize, Ordering::SeqCst}};
        // SAFETY: this thread's own.
        let _ = unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED) };
        let (n, name) = (Arc::new(AtomicUsize::new(0)), HSTRING::from("one"));
        let count = n.clone();
        let watch = Watch::new(move || { count.fetch_add(1, SeqCst); }).unwrap();
        let before = n.load(SeqCst);
        // SAFETY: calls on our own object.
        unsafe {
            watch.sink.OnDeviceStateChanged(&name, DEVICE_STATE_ACTIVE).unwrap();
            watch.sink.OnDeviceAdded(&name).unwrap();
            watch.sink.OnDeviceRemoved(&name).unwrap();
            watch.sink.OnDefaultDeviceChanged(eCapture, eConsole, &name).unwrap();
        }
        assert!(n.load(SeqCst) >= before + 4);
        drop(watch);
        assert_eq!(Arc::strong_count(&n), 1, "nothing is told after it is gone");
    }

    #[test]
    fn only_a_plain_no_is_one() {
        assert!(denies("Deny") && !denies("Allow") && !denies("Prompt") && !denies(""));
    }

    /// `cargo test -- --ignored --nocapture the_mics_there_are`: how many, never which.
    #[test]
    #[ignore = "asks this PC"]
    fn the_mics_there_are() {
        // SAFETY: this thread's own.
        let _ = unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED) };
        let t = std::time::Instant::now();
        let all = all();
        println!("{} microphones in {:.1?}, blocked: {}", all.len(), t.elapsed(), blocked());
        // SAFETY: as above.
        let from: IMMDeviceEnumerator = unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL) }.unwrap();
        for m in &all {
            assert_eq!(id_of(&one(&from, &m.id).unwrap()).unwrap(), m.id);
        }
        if !all.is_empty() {
            assert!(one(&from, "gone").is_ok(), "one that is unplugged gives way to Windows' own");
        }
    }
}

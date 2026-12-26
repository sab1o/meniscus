//! Connects headphones and speakers that are paired, and disconnects them, as Windows' own settings do:
//! the sound device they are to Windows is asked to by its driver. Mice and keyboards have nothing of the
//! kind and connect by themselves.

use super::{Device, Kind};
use std::time::Duration;
use windows::Win32::Devices::FunctionDiscovery::PKEY_Device_FriendlyName;
use windows::Win32::Media::Audio::*;
use windows::Win32::Media::KernelStreaming::*;
use windows::Win32::System::Com::{CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoUninitialize, STGM_READ};
use windows_core::{PCWSTR, Result};

/// Windows answers before the device does. One that is not there after so long will not come.
pub const PATIENCE: Duration = Duration::from_secs(12);

/// What is being done about a device, or what came of it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Step {
    Connecting,
    Disconnecting,
    /// To connect it, or to disconnect it.
    Failed(bool),
}

impl Step {
    pub fn to(on: bool) -> Self {
        if on { Self::Connecting } else { Self::Disconnecting }
    }

    /// Whether it is still on its way.
    pub fn works(self) -> bool {
        !matches!(self, Self::Failed(_))
    }

    /// What is left of it once the device was read again, `waited` after it began.
    pub fn next(self, connected: bool, waited: Duration) -> Option<Self> {
        let goal = match self {
            Self::Connecting | Self::Failed(true) => true,
            Self::Disconnecting | Self::Failed(false) => false,
        };
        if connected == goal {
            None
        } else {
            Some(if waited > PATIENCE { Self::Failed(goal) } else { self })
        }
    }
}

/// What a click does: true connects, false disconnects. None where it is not ours to do, or already is
/// being done.
pub fn click(dev: &Device, step: Option<Step>) -> Option<bool> {
    (dev.kind == Kind::Audio && !step.is_some_and(Step::works)).then_some(!dev.connected)
}

/// The words at the end of a row, and those a click there stands for.
pub fn words(dev: &Device, step: Option<Step>) -> (&'static str, Option<&'static str>) {
    let is = match step {
        Some(Step::Connecting) => "Connecting\u{2026}",
        Some(Step::Disconnecting) => "Disconnecting\u{2026}",
        Some(Step::Failed(true)) => "Could not connect",
        Some(Step::Failed(false)) => "Could not disconnect",
        None => super::status_text(dev),
    };
    (is, click(dev, step).map(|on| if on { "Connect" } else { "Disconnect" }))
}

/// The address in the path Windows gives the driver of a Bluetooth device: twelve digits that stand alone.
/// Those within braces belong to a kind of device, not to one.
fn address(path: &str) -> Option<u64> {
    let mut depth = 0;
    let plain: String = path
        .chars()
        .map(|c| {
            depth += i32::from(c == '{') - i32::from(c == '}');
            if depth > 0 { ' ' } else { c }
        })
        .collect();
    let mut parts = plain.split(|c: char| !c.is_ascii_alphanumeric());
    parts.find_map(|p| (p.len() == 12).then(|| u64::from_str_radix(p, 16).ok()).flatten())
}

/// Whether the sound device `name`, driven by what `path` names, is the Bluetooth device `addr`. Where the
/// path has no address, the longest of the paired names in its own says whose it is: "AirPods Pro" is not
/// "AirPods".
fn belongs(path: &str, name: &str, addr: u64, paired: &[Device]) -> bool {
    let path = path.to_lowercase();
    if !path.contains("bth") {
        return false;
    }
    if let Some(a) = address(&path) {
        return a == addr;
    }
    let name = name.to_lowercase();
    let of = paired.iter().filter(|d| !d.name.is_empty() && name.contains(&d.name.to_lowercase())).max_by_key(|d| d.name.len());
    of.is_some_and(|d| d.addr == addr)
}

/// Asks Windows to connect the device or to disconnect it. True when a driver took it: whether the device
/// follows is seen when it is read again. Can take seconds.
pub fn set(addr: u64, on: bool, paired: &[Device]) -> bool {
    // SAFETY: COM of this thread, balanced once everything of it is dropped.
    let com = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_ok();
    let done = ask(addr, on, paired).unwrap_or(false);
    if com {
        // SAFETY: as above.
        unsafe { CoUninitialize() };
    }
    done
}

fn ask(addr: u64, on: bool, paired: &[Device]) -> Result<bool> {
    let what = if on { KSPROPERTY_ONESHOT_RECONNECT } else { KSPROPERTY_ONESHOT_DISCONNECT };
    let property = KSIDENTIFIER { Anonymous: KSIDENTIFIER_0 { Anonymous: KSIDENTIFIER_0_0 { Set: KSPROPSETID_BtAudio, Id: what.0 as u32, Flags: KSPROPERTY_TYPE_GET } } };
    let (mut asked, mut done): (Vec<String>, bool) = (Vec::new(), false);
    // SAFETY: COM objects of this thread, and a property without data that lives through the call.
    unsafe {
        let all: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
        // Those that are not connected are there too, as unplugged.
        let list = all.EnumAudioEndpoints(eAll, DEVICE_STATE(DEVICE_STATEMASK_ALL))?;
        for i in 0..list.GetCount()? {
            let Ok(end) = list.Item(i) else { continue };
            let driver = end.Activate::<IDeviceTopology>(CLSCTX_ALL, None).and_then(|t| t.GetConnector(0)?.GetDeviceIdConnectedTo()).map(crate::sound::taken);
            let Ok(path) = driver else { continue };
            let name = end.OpenPropertyStore(STGM_READ).and_then(|s| s.GetValue(&PKEY_Device_FriendlyName)).map(|v| v.to_string()).unwrap_or_default();
            // Music and calls are two of them, a speaker and a microphone can share one.
            if !belongs(&path, &name, addr, paired) || asked.contains(&path) {
                continue;
            }
            let id: Vec<u16> = path.encode_utf16().chain([0]).collect();
            asked.push(path);
            let Ok(control) = all.GetDevice(PCWSTR(id.as_ptr())).and_then(|d| d.Activate::<IKsControl>(CLSCTX_ALL, None)) else { continue };
            let mut none = 0;
            done |= control.KsProperty(&property, size_of::<KSIDENTIFIER>() as u32, std::ptr::null_mut(), 0, &mut none).is_ok();
        }
    }
    Ok(done)
}

#[cfg(test)]
mod tests {
    use super::*;

    const MUSIC: &str = r"{2}.\\?\bthenum#{0000110b-0000-1000-8000-00805f9b34fb}_vid&0001004c_pid&200e#7&1d8a3c6&0&A4C6F0112233_c00000000#{6994ad04-93ef-11d0-a3cc-00a0c9223196}\snk";
    const CALLS: &str = r"{2}.\\?\bthhfenum#bthhfpaudio#8&2f5a0c1&0&97#{6994ad04-93ef-11d0-a3cc-00a0c9223196}\hf";
    const REALTEK: &str = r"{2}.\\?\hdaudio#func_01&ven_10ec&dev_0897#5&2b9d&0&0001#{6994ad04-93ef-11d0-a3cc-00a0c9223196}\ewave";

    fn dev(addr: u64, name: &str, kind: Kind, connected: bool) -> Device {
        Device { addr, name: name.into(), kind, connected, battery: None }
    }

    #[test]
    fn the_address_is_read_from_a_path_and_not_from_a_kind() {
        assert_eq!(address(MUSIC), Some(0xA4C6_F011_2233));
        assert_eq!(address(CALLS), None);
        assert_eq!(address("{0000110b-0000-1000-8000-00805f9b34fb}"), None);
        assert_eq!(address("a4c6f01122334"), None);
        assert_eq!(address(""), None);
    }

    #[test]
    fn a_sound_device_is_found_by_its_address_or_its_name() {
        let paired = [dev(0xA4C6_F011_2233, "AirPods", Kind::Audio, false), dev(7, "AirPods Pro", Kind::Audio, true)];
        // The address counts, whatever the names say.
        assert!(belongs(MUSIC, "Headphones (AirPods Pro Stereo)", 0xA4C6_F011_2233, &paired));
        assert!(!belongs(MUSIC, "Headphones (AirPods Pro Stereo)", 7, &paired));
        // Without one, the name does, the longest that fits.
        assert!(belongs(CALLS, "Headset (AirPods Pro Hands-Free AG Audio)", 7, &paired));
        assert!(!belongs(CALLS, "Headset (AirPods Pro Hands-Free AG Audio)", 0xA4C6_F011_2233, &paired));
        assert!(belongs(CALLS, "Kopfh\u{f6}rer (2- AIRPODS)", 0xA4C6_F011_2233, &paired));
        assert!(!belongs(CALLS, "Headset (Buds)", 7, &paired));
        // What is on a cable never is.
        assert!(!belongs(REALTEK, "Speakers (AirPods Pro)", 7, &paired));
    }

    #[test]
    fn a_step_ends_when_the_device_follows_or_does_not() {
        let (soon, late) = (Duration::from_secs(3), PATIENCE + Duration::from_secs(1));
        assert_eq!(Step::to(true).next(false, soon), Some(Step::Connecting));
        assert_eq!(Step::to(true).next(true, soon), None);
        assert_eq!(Step::to(true).next(false, late), Some(Step::Failed(true)));
        assert_eq!(Step::to(false).next(true, soon), Some(Step::Disconnecting));
        assert_eq!(Step::to(false).next(true, late), Some(Step::Failed(false)));
        assert_eq!(Step::to(false).next(false, late), None);
        // What failed stays said, until it came right after all.
        assert_eq!(Step::Failed(true).next(false, soon), Some(Step::Failed(true)));
        assert_eq!(Step::Failed(true).next(true, late), None);
    }

    #[test]
    fn a_row_says_how_it_is_and_what_a_click_does() {
        let (off, on) = (dev(1, "Buds", Kind::Audio, false), dev(1, "Buds", Kind::Audio, true));
        assert_eq!(words(&off, None), ("Paired", Some("Connect")));
        assert_eq!(words(&on, None), ("Connected", Some("Disconnect")));
        assert_eq!(words(&off, Some(Step::Connecting)), ("Connecting\u{2026}", None));
        assert_eq!(words(&on, Some(Step::Disconnecting)), ("Disconnecting\u{2026}", None));
        // It can be tried again.
        assert_eq!(words(&off, Some(Step::Failed(true))), ("Could not connect", Some("Connect")));
        for kind in [Kind::Mouse, Kind::Keyboard, Kind::Gamepad, Kind::Phone, Kind::Other] {
            assert_eq!(words(&dev(2, "Mouse", kind, true), None), ("Connected", None));
        }
        assert_eq!(click(&off, None), Some(true));
        assert_eq!(click(&on, None), Some(false));
        assert_eq!(click(&off, Some(Step::Connecting)), None);
    }
}

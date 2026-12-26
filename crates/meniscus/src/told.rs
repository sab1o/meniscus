//! What the hints over the state of things say: which network, and which speakers. Asked for as the
//! pointer comes near, on a thread of its own: Windows may take its time.

use std::sync::Mutex;
use std::time::{Duration, Instant};
use windows::Win32::Devices::FunctionDiscovery::PKEY_Device_FriendlyName;
use windows::Win32::Media::Audio::{IMMDeviceEnumerator, MMDeviceEnumerator, eConsole, eRender};
use windows::Win32::Networking::NetworkListManager::{INetworkListManager, NLM_ENUM_NETWORK_CONNECTED, NetworkListManager};
use windows::Win32::System::Com::{CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoUninitialize, STGM_READ};
use windows_core::Result;

#[derive(Clone, Default)]
pub struct Told {
    pub net: String,
    /// The bare name of that network. Empty without one.
    pub name: String,
    pub speaker: String,
}

static TOLD: Mutex<(Option<Told>, Option<Instant>)> = Mutex::new((None, None));

fn network() -> Result<(String, String)> {
    // SAFETY: COM objects of this thread.
    unsafe {
        let all: INetworkListManager = CoCreateInstance(&NetworkListManager, None, CLSCTX_ALL)?;
        let list = all.GetNetworks(NLM_ENUM_NETWORK_CONNECTED)?;
        let mut found = Vec::new();
        loop {
            let (mut one, mut n) = ([None], 0);
            if list.Next(&mut one, Some(&mut n)).is_err() || n == 0 {
                break;
            }
            if let [Some(net)] = one {
                found.push((net.IsConnectedToInternet().is_ok_and(|b| b.as_bool()), net.GetName()?.to_string()));
            }
        }
        // The one that leads outside, of several.
        found.sort_by_key(|f| !f.0);
        Ok(found.into_iter().next().map_or_else(
            || ("Not connected".into(), String::new()),
            |(online, name)| (format!("{name}  \u{b7}  {}", if online { "Connected" } else { "No internet" }), name),
        ))
    }
}

fn speaker() -> Result<String> {
    // SAFETY: as above.
    unsafe {
        let all: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
        let store = all.GetDefaultAudioEndpoint(eRender, eConsole)?.OpenPropertyStore(STGM_READ)?;
        Ok(store.GetValue(&PKEY_Device_FriendlyName)?.to_string())
    }
}

/// What is known by now; it is asked for again when it is some seconds old.
pub fn now() -> Option<Told> {
    let Ok(mut all) = TOLD.lock() else { return None };
    if all.1.is_none_or(|t| t.elapsed() > Duration::from_secs(5)) {
        all.1 = Some(Instant::now());
        std::thread::spawn(|| {
            // SAFETY: COM of this thread, balanced.
            let com = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_ok();
            let (net, name) = network().unwrap_or_default();
            let new = Told { net, name, speaker: speaker().unwrap_or_default() };
            if let Ok(mut all) = TOLD.lock() {
                all.0 = Some(new);
            }
            if com {
                // SAFETY: as above.
                unsafe { CoUninitialize() };
            }
        });
    }
    all.0.clone()
}

#[test]
fn windows_tells() {
    now();
    // The answer comes from a thread: at once on a PC at rest, later on one that is building.
    let since = Instant::now();
    while now().is_none() && since.elapsed() < Duration::from_secs(4) {
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(now().is_some());
}

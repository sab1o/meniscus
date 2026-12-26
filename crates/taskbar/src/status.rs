//! Sound and network for the corner of the dock.

use crate::audio::{self, Audio, Bell};
use windows::Win32::Foundation::{ERROR_BUFFER_OVERFLOW, ERROR_SUCCESS, HWND};
use windows::Win32::NetworkManagement::IpHelper::*;
use windows::Win32::NetworkManagement::Ndis::IfOperStatusUp;
use windows::Win32::Networking::NetworkListManager::*;
use windows::Win32::Networking::WinSock::AF_UNSPEC;
use windows::Win32::System::Com::{CLSCTX_ALL, CoCreateInstance, IConnectionPoint, IConnectionPointContainer};
use windows_core::{Interface, Result, implement};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Net {
    Wired,
    Wifi,
    /// Connected, but not to the internet. True: by cable.
    Limited(bool),
    Offline,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Status {
    /// The level from 0 to 1, and whether it is muted.
    pub volume: Option<(f32, bool)>,
    pub net: Net,
}

/// Which adapters are up.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Up {
    cable: bool,
    wifi: bool,
}

fn net(internet: bool, up: Up) -> Net {
    match (internet, up.cable, up.wifi) {
        (true, false, true) => Net::Wifi,
        (true, ..) => Net::Wired,
        (false, true, _) => Net::Limited(true),
        (false, false, true) => Net::Limited(false),
        (false, false, false) => Net::Offline,
    }
}

fn adapters() -> Up {
    let mut up = Up::default();
    // One that leads nowhere, as those that virtual machines bring, is a cable only where there is no Wi-Fi.
    let mut blind = false;
    // In words of 8 bytes, as the structures want it.
    let mut room = vec![0u64; 2048];
    let mut size = (room.len() * 8) as u32;
    for again in [true, false] {
        let how = GAA_FLAG_SKIP_ANYCAST | GAA_FLAG_SKIP_MULTICAST | GAA_FLAG_INCLUDE_GATEWAYS;
        // SAFETY: the buffer is as large as is said and aligned.
        let said = unsafe { GetAdaptersAddresses(AF_UNSPEC.0 as u32, how, None, Some(room.as_mut_ptr().cast()), &mut size) };
        if said == ERROR_BUFFER_OVERFLOW.0 && again {
            room = vec![0; (size as usize).div_ceil(8)];
            size = (room.len() * 8) as u32;
            continue;
        }
        if said != ERROR_SUCCESS.0 {
            return up;
        }
        break;
    }
    let mut next = room.as_ptr().cast::<IP_ADAPTER_ADDRESSES_LH>();
    // SAFETY: Windows filled the buffer with a list that ends in null and lies within it.
    while let Some(a) = unsafe { next.as_ref() } {
        if a.OperStatus == IfOperStatusUp {
            let cable = a.IfType == IF_TYPE_ETHERNET_CSMACD;
            up.cable |= cable && !a.FirstGatewayAddress.is_null();
            blind |= cable;
            up.wifi |= a.IfType == IF_TYPE_IEEE80211;
        }
        next = a.Next;
    }
    up.cable |= blind && !up.wifi;
    up
}

#[implement(INetworkListManagerEvents)]
struct Connectivity(Bell);

impl INetworkListManagerEvents_Impl for Connectivity_Impl {
    fn ConnectivityChanged(&self, _: NLM_CONNECTIVITY) -> Result<()> {
        self.0.ring();
        Ok(())
    }
}

/// Windows' word on the internet, and where our subscription lies.
struct Network {
    manager: INetworkListManager,
    told: Option<(IConnectionPoint, u32)>,
}

fn manager() -> Result<INetworkListManager> {
    // SAFETY: a documented class; the caller has COM.
    unsafe { CoCreateInstance(&NetworkListManager, None, CLSCTX_ALL) }
}

impl Network {
    fn open(bell: Bell) -> Result<Self> {
        let manager = manager()?;
        let subscribe = || -> Result<_> {
            let sink: INetworkListManagerEvents = Connectivity(bell).into();
            // SAFETY: plain calls; Windows keeps the sink until `Unadvise`.
            unsafe {
                let point = manager.cast::<IConnectionPointContainer>()?.FindConnectionPoint(&INetworkListManagerEvents::IID)?;
                let cookie = point.Advise(&sink)?;
                Ok((point, cookie))
            }
        };
        let told = subscribe().ok();
        Ok(Self { manager, told })
    }

    fn internet(&self) -> bool {
        // SAFETY: a query on this thread's object.
        let c = unsafe { self.manager.GetConnectivity() }.map_or(0, |c| c.0);
        c & (NLM_CONNECTIVITY_IPV4_INTERNET.0 | NLM_CONNECTIVITY_IPV6_INTERNET.0) != 0
    }
}

impl Drop for Network {
    fn drop(&mut self) {
        if let Some((point, cookie)) = &self.told {
            // SAFETY: the subscription made in `open`, on this thread.
            let _ = unsafe { point.Unadvise(*cookie) };
        }
    }
}

/// Follows sound and network for one window.
pub struct Watch {
    pub audio: Option<Audio>,
    network: Option<Network>,
}

impl Watch {
    /// One that holds nothing: before the services of Windows are there, the first question can take seconds.
    pub fn idle() -> Self {
        Self { audio: None, network: None }
    }

    /// Whether anything was opened.
    pub fn live(&self) -> bool {
        self.audio.is_some() || self.network.is_some()
    }

    /// Asks both services a small question and waits until they are up. For a thread of its own, with COM.
    pub fn wake() {
        use windows::Win32::Media::Audio::{eConsole, eRender};
        // SAFETY: queries on objects made and dropped here.
        unsafe {
            let _ = manager().and_then(|m| m.GetConnectivity());
            let _ = audio::enumerator().and_then(|a| a.GetDefaultAudioEndpoint(eRender, eConsole));
        }
    }

    /// Posts `msg` when volume or network change, `output_msg` when the sound goes to another device.
    pub fn new(hwnd: HWND, msg: u32, output_msg: u32) -> Self {
        Self { audio: Audio::new(hwnd, msg, output_msg).ok(), network: Network::open(Bell { hwnd: hwnd.0 as isize, msg }).ok() }
    }

    pub fn read(&self) -> Status {
        Status { volume: self.audio.as_ref().and_then(Audio::read), net: net(self.network.as_ref().is_some_and(Network::internet), adapters()) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx};

    #[test]
    fn what_the_net_is_called() {
        let up = |cable, wifi| Up { cable, wifi };
        for (internet, cable, wifi, want) in [
            (true, false, true, Net::Wifi),
            (true, true, true, Net::Wired),
            (true, true, false, Net::Wired),
            (true, false, false, Net::Wired),
            (false, false, true, Net::Limited(false)),
            (false, true, false, Net::Limited(true)),
            (false, true, true, Net::Limited(true)),
            (false, false, false, Net::Offline),
        ] {
            assert_eq!(net(internet, up(cable, wifi)), want);
        }
    }

    #[test]
    fn an_idle_one_knows_nothing() {
        let w = Watch::idle();
        assert!(!w.live());
        let s = w.read();
        assert!(s.volume.is_none() && matches!(s.net, Net::Limited(_) | Net::Offline));
    }

    #[test]
    fn a_window_that_is_gone_does_no_harm() {
        // SAFETY: COM of this test's thread, for as long as it runs.
        let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
        Watch::wake();
        let w = Watch::new(HWND(0x7FFF_FFF0 as _), 0, 0);
        w.read();
        println!("live: {}", w.live());
    }
}

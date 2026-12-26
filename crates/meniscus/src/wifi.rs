//! The networks in reach, read by a thread of its own while their list is open. Windows calls it when
//! a look around is done or a join ends. A password is handed to Windows, which keeps it for this
//! user; it is written over here and said nowhere.

use std::sync::Mutex;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::time::Duration;
use windows::Win32::Foundation::{HANDLE, HWND, LPARAM, WPARAM};
use windows::Win32::NetworkManagement::WiFi::*;
use windows::Win32::System::LibraryLoader::{GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW};
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;
use windows_core::{BOOL, GUID, PCWSTR, s, w};

/// What it takes to get in.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Auth {
    #[default]
    Open,
    /// A password: WPA, WPA2 or WPA3.
    Wpa,
    Wpa2,
    Wpa3,
    /// A company's sign-in and the like, which Windows' own pages are for.
    Other,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Net {
    pub ssid: Vec<u8>,
    pub name: String,
    /// The signal, of 100.
    pub quality: u32,
    pub auth: Auth,
    /// The older of the two ciphers.
    pub tkip: bool,
    /// What Windows keeps of it, if it knows it.
    pub profile: Option<String>,
    pub used: bool,
}

/// What a click on one does.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Join {
    /// Nothing: it is the one in use.
    Here,
    /// At once.
    Now,
    Password,
    /// Not from here.
    No,
}

impl Net {
    pub fn join(&self) -> Join {
        match self.auth {
            _ if self.used => Join::Here,
            _ if self.profile.is_some() => Join::Now,
            Auth::Open => Join::Now,
            Auth::Wpa | Auth::Wpa2 | Auth::Wpa3 => Join::Password,
            Auth::Other => Join::No,
        }
    }

    /// Of three.
    pub fn bars(&self) -> u32 {
        match self.quality {
            67.. => 3,
            34.. => 2,
            _ => 1,
        }
    }
}

/// Each network once, hidden ones left out: the one in use first, then those Windows knows, the
/// loudest first.
pub fn merged(all: Vec<Net>) -> Vec<Net> {
    let mut out: Vec<Net> = Vec::new();
    for net in all.into_iter().filter(|n| !n.name.is_empty()) {
        match out.iter_mut().find(|o| o.ssid == net.ssid) {
            Some(o) => {
                o.quality = o.quality.max(net.quality);
                o.used |= net.used;
                o.profile = o.profile.take().or(net.profile);
            }
            None => out.push(net),
        }
    }
    out.sort_by_key(|n| (!n.used, n.profile.is_none(), std::cmp::Reverse(n.quality), n.name.to_lowercase()));
    out
}

/// Whether it can be a password at all.
pub fn fits(password: &str) -> bool {
    (8..=63).contains(&password.chars().count()) && password.chars().all(|c| (' '..='~').contains(&c))
}

fn escaped(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;").replace('\'', "&apos;")
}

/// What Windows is to keep of a network with a password.
pub fn profile(net: &Net, password: &str) -> Option<String> {
    let kind = match net.auth {
        Auth::Wpa => "WPAPSK",
        Auth::Wpa2 => "WPA2PSK",
        Auth::Wpa3 => "WPA3SAE",
        Auth::Open | Auth::Other => return None,
    };
    let cipher = if net.tkip { "TKIP" } else { "AES" };
    let hex: String = net.ssid.iter().map(|b| format!("{b:02X}")).collect();
    let (name, key) = (escaped(&net.name), escaped(password));
    Some(format!(
        "<?xml version=\"1.0\"?><WLANProfile xmlns=\"http://www.microsoft.com/networking/WLAN/profile/v1\"><name>{name}</name>\
         <SSIDConfig><SSID><hex>{hex}</hex><name>{name}</name></SSID></SSIDConfig><connectionType>ESS</connectionType><connectionMode>auto</connectionMode>\
         <MSM><security><authEncryption><authentication>{kind}</authentication><encryption>{cipher}</encryption><useOneX>false</useOneX></authEncryption>\
         <sharedKey><keyType>passPhrase</keyType><protected>false</protected><keyMaterial>{key}</keyMaterial></sharedKey></security></MSM></WLANProfile>"
    ))
}

/// Writes over what held a password.
pub fn forget(mut secret: String) {
    // SAFETY: zeros are letters too.
    unsafe { secret.as_bytes_mut() }.fill(0);
    std::hint::black_box(&secret);
}

/// What the list shows.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Read {
    pub nets: Vec<Net>,
    /// Still looking around.
    pub looking: bool,
    /// The one being joined, and the one that could not be.
    pub joining: Option<Vec<u8>>,
    pub failed: Option<Vec<u8>>,
    /// Windows gives no list while Location is off.
    pub barred: bool,
}

pub enum Do {
    Join(Vec<u8>, Option<String>),
}

enum Msg {
    /// The look around is over.
    Seen,
    /// The list changed.
    Changed,
    Joined(bool),
    Do(Do),
    Close,
}

/// wlanapi.dll, found when first wanted: not every Windows has it.
struct Api {
    open: unsafe extern "system" fn(u32, *const u8, *mut u32, *mut HANDLE) -> u32,
    close: unsafe extern "system" fn(HANDLE, *const u8) -> u32,
    free: unsafe extern "system" fn(*const u8),
    cards: unsafe extern "system" fn(HANDLE, *const u8, *mut *mut WLAN_INTERFACE_INFO_LIST) -> u32,
    scan: unsafe extern "system" fn(HANDLE, *const GUID, *const u8, *const u8, *const u8) -> u32,
    list: unsafe extern "system" fn(HANDLE, *const GUID, u32, *const u8, *mut *mut WLAN_AVAILABLE_NETWORK_LIST) -> u32,
    connect: unsafe extern "system" fn(HANDLE, *const GUID, *const WLAN_CONNECTION_PARAMETERS, *const u8) -> u32,
    keep: unsafe extern "system" fn(HANDLE, *const GUID, u32, PCWSTR, PCWSTR, BOOL, *const u8, *mut u32) -> u32,
    delete: unsafe extern "system" fn(HANDLE, *const GUID, PCWSTR, *const u8) -> u32,
    tell: unsafe extern "system" fn(HANDLE, u32, BOOL, WLAN_NOTIFICATION_CALLBACK, *const core::ffi::c_void, *const u8, *mut u32) -> u32,
}

fn api() -> Option<&'static Api> {
    static API: std::sync::OnceLock<Option<Api>> = std::sync::OnceLock::new();
    API.get_or_init(|| {
        struct Guard(windows::Win32::Foundation::HMODULE);
        impl Drop for Guard {
            fn drop(&mut self) {
                // SAFETY: loaded by LoadLibraryExW just below and not yet leaked into the static.
                let _ = unsafe { windows::Win32::Foundation::FreeLibrary(self.0) };
            }
        }
        // SAFETY: a library of Windows' own folder, kept for good once all symbols resolve.
        unsafe {
            let dll = LoadLibraryExW(w!("wlanapi.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32).ok()?;
            let guard = Guard(dll);
            macro_rules! get {
                ($name:literal) => {
                    std::mem::transmute(GetProcAddress(dll, s!($name))?)
                };
            }
            let api = Api {
                open: get!("WlanOpenHandle"),
                close: get!("WlanCloseHandle"),
                free: get!("WlanFreeMemory"),
                cards: get!("WlanEnumInterfaces"),
                scan: get!("WlanScan"),
                list: get!("WlanGetAvailableNetworkList"),
                connect: get!("WlanConnect"),
                keep: get!("WlanSetProfile"),
                delete: get!("WlanDeleteProfile"),
                tell: get!("WlanRegisterNotification"),
            };
            std::mem::forget(guard);
            Some(api)
        }
    })
    .as_ref()
}

pub fn there() -> bool {
    api().is_some()
}

static NOW: Mutex<Option<Read>> = Mutex::new(None);

pub fn take() -> Option<Read> {
    NOW.lock().ok()?.take()
}

/// Reads until it is let go of.
pub struct Listener(Sender<Msg>);

impl Listener {
    /// Only once the user wanted the networks nearby: from here on Windows may ask for their location.
    pub fn open(hwnd: HWND, msg: u32) -> Self {
        let (tx, rx) = channel();
        let (own, to) = (tx.clone(), hwnd.0 as isize);
        std::thread::spawn(move || {
            let _ = listen(own, &rx, to, msg);
        });
        Self(tx)
    }

    pub fn act(&self, what: Do) {
        let _ = self.0.send(Msg::Do(what));
    }
}

impl Drop for Listener {
    fn drop(&mut self) {
        let _ = self.0.send(Msg::Close);
    }
}

unsafe extern "system" fn told(data: *mut L2_NOTIFICATION_DATA, to: *mut core::ffi::c_void) {
    // SAFETY: `to` is the sender that lives until this is unregistered; the data is as long as its code says.
    unsafe {
        let (Some(data), Some(tx)) = (data.as_ref(), (to as *const Sender<Msg>).as_ref()) else { return };
        let code = data.NotificationCode as i32;
        let m = if code == wlan_notification_acm_scan_complete.0 || code == wlan_notification_acm_scan_fail.0 {
            Msg::Seen
        } else if code == wlan_notification_acm_connection_complete.0 && data.dwDataSize as usize >= size_of::<WLAN_CONNECTION_NOTIFICATION_DATA>() {
            Msg::Joined((*data.pData.cast::<WLAN_CONNECTION_NOTIFICATION_DATA>()).wlanReasonCode == 0)
        } else if code == wlan_notification_acm_scan_list_refresh.0 || code == wlan_notification_acm_disconnected.0 {
            Msg::Changed
        } else {
            return;
        };
        let _ = tx.send(m);
    }
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

fn ended(s: &[u16]) -> String {
    String::from_utf16_lossy(&s[..s.iter().position(|c| *c == 0).unwrap_or(s.len())])
}

fn net(n: &WLAN_AVAILABLE_NETWORK) -> Net {
    let ssid = n.dot11Ssid.ucSSID[..(n.dot11Ssid.uSSIDLength as usize).min(32)].to_vec();
    let auth = match n.dot11DefaultAuthAlgorithm {
        _ if !n.bSecurityEnabled.as_bool() => Auth::Open,
        DOT11_AUTH_ALGO_WPA_PSK => Auth::Wpa,
        DOT11_AUTH_ALGO_RSNA_PSK => Auth::Wpa2,
        DOT11_AUTH_ALGO_WPA3_SAE => Auth::Wpa3,
        _ => Auth::Other,
    };
    Net {
        name: String::from_utf8_lossy(&ssid).into_owned(),
        ssid,
        quality: n.wlanSignalQuality,
        auth,
        tkip: n.dot11DefaultCipherAlgorithm == DOT11_CIPHER_ALGO_TKIP,
        profile: (n.dwFlags & WLAN_AVAILABLE_NETWORK_HAS_PROFILE != 0).then(|| ended(&n.strProfileName)).filter(|p| !p.is_empty()),
        used: n.dwFlags & WLAN_AVAILABLE_NETWORK_CONNECTED != 0,
    }
}

/// A join on its way.
struct Pending {
    ssid: Vec<u8>,
    /// What we had Windows keep for it, taken back if the password was wrong.
    made: Option<Vec<u16>>,
}

struct Card<'a> {
    api: &'a Api,
    handle: HANDLE,
    id: GUID,
}

impl Card<'_> {
    fn nets(&self) -> Result<Vec<Net>, u32> {
        let mut list = std::ptr::null_mut();
        // SAFETY: the list is Windows', read within its count and given back.
        unsafe {
            match (self.api.list)(self.handle, &self.id, 0, std::ptr::null(), &mut list) {
                0 => {}
                e => return Err(e),
            }
            let all = std::slice::from_raw_parts((*list).Network.as_ptr(), (*list).dwNumberOfItems as usize);
            let nets = merged(all.iter().map(net).collect());
            (self.api.free)(list.cast());
            Ok(nets)
        }
    }

    fn join(&self, net: &Net, password: Option<String>) -> Option<Pending> {
        let mut made = None;
        if let Some(password) = password {
            let xml = profile(net, &password).map(|x| {
                let out = wide(&x);
                forget(x);
                out
            });
            forget(password);
            let mut xml = xml?;
            let mut reason = 0;
            // SAFETY: strings that end. For this user only, and never over one that is there.
            let kept = unsafe { (self.api.keep)(self.handle, &self.id, WLAN_PROFILE_USER, PCWSTR(xml.as_ptr()), PCWSTR::null(), false.into(), std::ptr::null(), &mut reason) };
            xml.fill(0);
            std::hint::black_box(&xml);
            if kept != 0 {
                return None;
            }
            made = Some(wide(&net.name));
        }
        let name = made.clone().or_else(|| net.profile.as_deref().map(wide));
        let mut ssid = DOT11_SSID { uSSIDLength: net.ssid.len() as u32, ..Default::default() };
        ssid.ucSSID[..net.ssid.len()].copy_from_slice(&net.ssid);
        let how = WLAN_CONNECTION_PARAMETERS {
            wlanConnectionMode: if name.is_some() { wlan_connection_mode_profile } else { wlan_connection_mode_discovery_unsecure },
            strProfile: name.as_ref().map_or(PCWSTR::null(), |n| PCWSTR(n.as_ptr())),
            pDot11Ssid: if name.is_some() { std::ptr::null_mut() } else { &mut ssid },
            dot11BssType: dot11_BSS_type_infrastructure,
            ..Default::default()
        };
        // SAFETY: the parameters point at locals that live through the call.
        if unsafe { (self.api.connect)(self.handle, &self.id, &how, std::ptr::null()) } != 0 {
            self.take_back(&made);
            return None;
        }
        Some(Pending { ssid: net.ssid.clone(), made })
    }

    fn take_back(&self, made: &Option<Vec<u16>>) {
        if let Some(name) = made {
            // SAFETY: a string that ends.
            unsafe { (self.api.delete)(self.handle, &self.id, PCWSTR(name.as_ptr()), std::ptr::null()) };
        }
    }
}

fn listen(tx: Sender<Msg>, rx: &Receiver<Msg>, to: isize, msg: u32) -> Option<()> {
    let api = api()?;
    let (mut version, mut handle) = (0, HANDLE::default());
    // SAFETY: a handle of our own, closed below; the card list is read and given back.
    let id = unsafe {
        if (api.open)(2, std::ptr::null(), &mut version, &mut handle) != 0 {
            return None;
        }
        let mut cards = std::ptr::null_mut();
        let found = (api.cards)(handle, std::ptr::null(), &mut cards) == 0 && (*cards).dwNumberOfItems > 0;
        let id = found.then(|| (*cards).InterfaceInfo[0].InterfaceGuid);
        if !cards.is_null() {
            (api.free)(cards.cast());
        }
        id
    };
    let done = id.map(|id| {
        let card = Card { api, handle, id };
        let sender = Box::new(tx);
        // SAFETY: the sender outlives the registration, which ends before it is dropped.
        unsafe {
            (api.tell)(handle, WLAN_NOTIFICATION_SOURCE_ACM.0, true.into(), Some(told), (&raw const *sender).cast(), std::ptr::null(), std::ptr::null_mut());
            (api.scan)(handle, &card.id, std::ptr::null(), std::ptr::null(), std::ptr::null());
        }
        run(&card, rx, |read| {
            if let Ok(mut now) = NOW.lock() {
                *now = Some(read);
            }
            // SAFETY: a post without pointers to our own window, which may be gone.
            let _ = unsafe { PostMessageW(Some(HWND(to as _)), msg, WPARAM(0), LPARAM(0)) };
        });
        // SAFETY: nothing is told once this returns.
        unsafe { (api.tell)(handle, 0, true.into(), None, std::ptr::null(), std::ptr::null(), std::ptr::null_mut()) };
    });
    // SAFETY: our own handle.
    unsafe { (api.close)(handle, std::ptr::null()) };
    done
}

fn run(card: &Card, rx: &Receiver<Msg>, give: impl Fn(Read)) {
    let mut read = Read { looking: true, ..Default::default() };
    let (mut pending, mut open): (Option<Pending>, bool) = (None, true);
    // A list that was closed while joining stays until the join ends: a wrong password is not kept.
    while open || pending.as_ref().is_some_and(|p| p.made.is_some()) {
        if open {
            match card.nets() {
                Ok(nets) => (read.nets, read.barred) = (nets, false),
                // Access denied: Location is off.
                Err(e) => read.barred = e == 5,
            }
            read.joining = pending.as_ref().map(|p| p.ssid.clone());
            give(read.clone());
        }
        let next = if open { rx.recv().map_err(|_| RecvTimeoutError::Disconnected) } else { rx.recv_timeout(Duration::from_secs(40)) };
        let Ok(next) = next else { break };
        match next {
            Msg::Seen => read.looking = false,
            Msg::Changed => {}
            Msg::Close => open = false,
            Msg::Joined(well) => {
                if let Some(p) = pending.take()
                    && !well
                {
                    card.take_back(&p.made);
                    read.failed = Some(p.ssid);
                }
            }
            Msg::Do(Do::Join(ssid, password)) => {
                read.failed = None;
                if let Some(net) = read.nets.iter().find(|n| n.ssid == ssid) {
                    pending = card.join(net, password);
                    if pending.is_none() {
                        read.failed = Some(ssid);
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn net(name: &str, quality: u32, auth: Auth, known: bool, used: bool) -> Net {
        Net { ssid: name.into(), name: name.into(), quality, auth, profile: known.then(|| name.into()), used, ..Default::default() }
    }

    #[test]
    fn each_once_the_one_in_use_first_then_the_known() {
        let all = vec![
            net("far", 20, Auth::Wpa2, false, false),
            net("near", 90, Auth::Open, false, false),
            net("", 99, Auth::Open, false, false),
            net("home", 40, Auth::Wpa2, false, true),
            net("home", 70, Auth::Wpa2, true, false),
            net("work", 30, Auth::Other, true, false),
        ];
        let got: Vec<_> = merged(all).into_iter().map(|n| (n.name.clone(), n.quality, n.join())).collect();
        let want = [("home", 70, Join::Here), ("work", 30, Join::Now), ("near", 90, Join::Now), ("far", 20, Join::Password)];
        assert_eq!(got, want.map(|(n, q, j)| (n.to_string(), q, j)));
        assert_eq!(net("corp", 50, Auth::Other, false, false).join(), Join::No);
    }

    #[test]
    fn what_windows_keeps_is_written_safely() {
        let n = net("A & <B>", 50, Auth::Wpa3, false, false);
        let xml = profile(&n, "pa\"ss<word>").unwrap();
        assert!(xml.contains("<name>A &amp; &lt;B&gt;</name>") && xml.contains("WPA3SAE") && xml.contains("pa&quot;ss&lt;word&gt;"));
        assert!(profile(&net("open", 1, Auth::Open, false, false), "password").is_none());
        assert_eq!(["1234567", "12345678", &"x".repeat(63), &"x".repeat(64), "pässword1"].map(fits), [false, true, true, false, false]);
    }

    /// Reads only: how many are in reach. Nothing is scanned, joined or kept.
    #[test]
    #[ignore = "asks the Wi-Fi of this PC"]
    fn the_library_is_there() {
        assert!(there());
    }
}

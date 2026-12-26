//! Paired Bluetooth devices, read on a thread of their own while their list is open.
//! Uses `bthprops.cpl` / `BluetoothApis.dll` dynamically (like `wifi.rs` uses `wlanapi.dll`)
//! and `SetupDi*` for battery percentage when Windows exposes `DEVPKEY_Bluetooth_Battery`.
//!
//! `BluetoothSetServiceState` is NOT used: disabling the service removes the driver and is remembered by
//! Windows, so that headphones stop connecting by themselves. How they are connected instead: [`link`].

pub mod link;

use link::Step;
use std::collections::{HashMap, VecDeque};
use std::sync::Mutex;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::time::{Duration, Instant};
use windows::Win32::Devices::DeviceAndDriverInstallation::*;
use windows::Win32::Devices::Properties::{DEVPROP_TYPE_BYTE, DEVPROPTYPE};
use windows::Win32::Foundation::{DEVPROPKEY, HANDLE, HWND, LPARAM, SYSTEMTIME, WPARAM};
use windows::Win32::System::LibraryLoader::{GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW};
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;
use windows_core::{GUID, s, w};

/// `DEVPKEY_Bluetooth_Battery` (`{104EA319-6EE2-4701-BD47-8DDBF425BBE5}`, pid 2).
const DEVPKEY_BT_BATTERY: DEVPROPKEY = DEVPROPKEY {
    fmtid: GUID::from_u128(0x104ea319_6ee2_4701_bd47_8ddbf425bbe5),
    pid: 2,
};
/// `DEVPKEY_NAME` (`{B725F130-47EF-101A-A5F1-02608C9EEBAC}`, pid 10).
const DEVPKEY_NAME: DEVPROPKEY = DEVPROPKEY {
    fmtid: GUID::from_u128(0xb725f130_47ef_101a_a5f1_02608c9eebac),
    pid: 10,
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Kind {
    Audio,
    Keyboard,
    Mouse,
    Gamepad,
    Phone,
    #[default]
    Other,
}

/// Decodes the Bluetooth Class of Device (CoD) major and minor class bits.
pub fn kind_of(cod: u32) -> Kind {
    let major = (cod >> 8) & 0x1F;
    let minor = (cod >> 2) & 0x3F;
    match major {
        0x04 => Kind::Audio,
        0x02 => Kind::Phone,
        0x05 => match minor {
            0x01 | 0x02 => Kind::Gamepad,
            0x10..=0x1F => Kind::Keyboard,
            0x20..=0x2F => Kind::Mouse,
            _ if minor & 0x10 != 0 => Kind::Keyboard,
            _ if minor & 0x20 != 0 => Kind::Mouse,
            _ => Kind::Other,
        },
        _ => Kind::Other,
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Device {
    pub addr: u64,
    pub name: String,
    pub kind: Kind,
    pub connected: bool,
    pub battery: Option<u8>,
}

/// Deduplicates by address, drops unnamed entries, sorts connected first then alphabetically.
pub fn sorted(all: Vec<Device>) -> Vec<Device> {
    let mut out: Vec<Device> = Vec::new();
    for dev in all.into_iter().filter(|d| !d.name.trim().is_empty()) {
        match out.iter_mut().find(|o| o.addr == dev.addr) {
            Some(o) => {
                o.connected |= dev.connected;
                o.battery = o.battery.or(dev.battery);
            }
            None => out.push(dev),
        }
    }
    out.sort_by_key(|d| (!d.connected, d.name.to_lowercase()));
    out
}

pub fn format_battery(b: u8) -> String {
    format!("{}%", b.min(100))
}

pub fn status_text(dev: &Device) -> &'static str {
    if dev.connected { "Connected" } else { "Paired" }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Read {
    pub devices: Vec<Device>,
    pub looking: bool,
    pub unavailable: bool,
    /// What is being done about some of them, or failed, by address.
    pub steps: Vec<(u64, Step)>,
}

impl Read {
    pub fn step(&self, addr: u64) -> Option<Step> {
        self.steps.iter().find(|s| s.0 == addr).map(|s| s.1)
    }

    /// Says at once what was asked for: what is read next goes on from there.
    pub fn begin(&mut self, addr: u64, on: bool) {
        self.steps.retain(|s| s.0 != addr);
        self.steps.push((addr, Step::to(on)));
    }
}

/// Connect this one, or disconnect it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Do {
    pub addr: u64,
    pub on: bool,
}

/// Those that were there keep their places while the list is open: no row goes away from under the pointer
/// because it connected.
fn in_place(new: Vec<Device>, old: &[Device]) -> Vec<Device> {
    let mut new = new;
    new.sort_by_key(|d| old.iter().position(|o| o.addr == d.addr).unwrap_or(old.len()));
    new
}

#[repr(C)]
struct BtSearchParams {
    dw_size: u32,
    f_return_authenticated: i32,
    f_return_remembered: i32,
    f_return_unknown: i32,
    f_return_connected: i32,
    f_issue_inquiry: i32,
    c_timeout_multiplier: u8,
    h_radio: HANDLE,
}

#[repr(C)]
struct BtDeviceInfo {
    dw_size: u32,
    address: u64,
    ul_class_of_device: u32,
    f_connected: i32,
    f_remembered: i32,
    f_authenticated: i32,
    st_last_seen: SYSTEMTIME,
    st_last_used: SYSTEMTIME,
    sz_name: [u16; 248],
}

struct Api {
    find_first_device: unsafe extern "system" fn(*const BtSearchParams, *mut BtDeviceInfo) -> isize,
    find_next_device: unsafe extern "system" fn(isize, *mut BtDeviceInfo) -> i32,
    find_device_close: unsafe extern "system" fn(isize) -> i32,
}

fn api() -> Option<&'static Api> {
    static API: std::sync::OnceLock<Option<Api>> = std::sync::OnceLock::new();
    API.get_or_init(|| {
        // SAFETY: loads Windows' Bluetooth library from System32 once and resolves documented exports.
        unsafe {
            let dll = LoadLibraryExW(w!("bthprops.cpl"), None, LOAD_LIBRARY_SEARCH_SYSTEM32)
                .or_else(|_| LoadLibraryExW(w!("BluetoothApis.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32))
                .ok()?;
            macro_rules! get {
                ($name:literal) => {
                    std::mem::transmute(GetProcAddress(dll, s!($name))?)
                };
            }
            Some(Api {
                find_first_device: get!("BluetoothFindFirstDevice"),
                find_next_device: get!("BluetoothFindNextDevice"),
                find_device_close: get!("BluetoothFindDeviceClose"),
            })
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

/// So long after a read the next one starts, and so long while something is being connected.
const PACE: [Duration; 2] = [Duration::from_secs(4), Duration::from_secs(1)];

enum Msg {
    Do(Do),
    /// Whether Windows took it up.
    Asked(Do, bool),
    Close,
}

/// Reads the paired devices again and again on a thread of its own, for as long as the list is open. Once it
/// is dropped nothing is read or told any more; what was being connected still is.
pub struct Listener(Sender<Msg>);

impl Listener {
    pub fn open(hwnd: HWND, msg: u32) -> Self {
        let (tx, rx) = channel();
        let (own, to) = (tx.clone(), hwnd.0 as isize);
        let _ = std::thread::Builder::new().name("bluetooth".into()).spawn(move || match api() {
            Some(api) => listen(&own, &rx, PACE, || read_devices(api), link::set, |read| publish(to, msg, read)),
            None => publish(to, msg, Read { unavailable: true, ..Default::default() }),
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

/// `read`: the devices as they are. `set`: connects one, slowly, and is called on a thread of its own.
/// `give`: is told whenever something changed.
fn listen(tx: &Sender<Msg>, rx: &Receiver<Msg>, pace: [Duration; 2], read: impl Fn() -> Vec<Device>, set: fn(u64, bool, &[Device]) -> bool, give: impl Fn(Read)) {
    let [again, soon] = pace;
    let mut now = Read { looking: true, ..Default::default() };
    let mut told = now.clone();
    let mut since: HashMap<u64, Instant> = HashMap::new();
    let (mut waiting, mut due) = (VecDeque::new(), Instant::now());
    loop {
        let next = waiting.pop_front().map_or_else(|| rx.recv_timeout(due.saturating_duration_since(Instant::now())), Ok);
        match next {
            Ok(Msg::Close) | Err(RecvTimeoutError::Disconnected) => return,
            Ok(Msg::Do(what)) => {
                now.begin(what.addr, what.on);
                since.insert(what.addr, Instant::now());
                let (tx, paired) = (tx.clone(), now.devices.clone());
                std::thread::spawn(move || {
                    let _ = tx.send(Msg::Asked(what, set(what.addr, what.on, &paired)));
                });
            }
            // Nobody took it up: there is nothing to wait for.
            Ok(Msg::Asked(what, false)) => {
                if let Some(s) = now.steps.iter_mut().find(|s| **s == (what.addr, Step::to(what.on))) {
                    s.1 = Step::Failed(what.on);
                }
            }
            Ok(Msg::Asked(_, true)) => {}
            Err(RecvTimeoutError::Timeout) => {
                (now.devices, now.looking) = (in_place(read(), &now.devices), false);
                due = Instant::now() + again;
                // That can have taken seconds.
                waiting.extend(rx.try_iter());
                if waiting.iter().any(|m| matches!(m, Msg::Close)) {
                    return;
                }
            }
        }
        now.steps = now.steps.iter().filter_map(|&(addr, step)| {
            let dev = now.devices.iter().find(|d| d.addr == addr)?;
            let waited = since.get(&addr).map_or(Duration::ZERO, Instant::elapsed);
            Some((addr, step.next(dev.connected, waited)?))
        }).collect();
        if now.steps.iter().any(|s| s.1.works()) {
            due = due.min(Instant::now() + soon);
        }
        // What was asked for meanwhile is said along with it.
        if waiting.is_empty() && now != told {
            told = now.clone();
            give(now.clone());
        }
    }
}

fn ended(s: &[u16]) -> String {
    String::from_utf16_lossy(&s[..s.iter().position(|c| *c == 0).unwrap_or(s.len())]).trim().to_string()
}

/// Reads battery percentages exposed via `DEVPKEY_Bluetooth_Battery` mapped by lowercase device name.
fn battery_map() -> Vec<(String, u8)> {
    let mut out = Vec::new();
    // SAFETY: enumerates present PnP devices and frees the device info list cleanly.
    unsafe {
        let Ok(set) = SetupDiGetClassDevsW(None, None, None, DIGCF_ALLCLASSES | DIGCF_PRESENT) else {
            return out;
        };
        let mut idx = 0u32;
        loop {
            let mut info = SP_DEVINFO_DATA { cbSize: size_of::<SP_DEVINFO_DATA>() as u32, ..Default::default() };
            if SetupDiEnumDeviceInfo(set, idx, &mut info).is_err() {
                break;
            }
            idx += 1;
            let mut ptype = DEVPROPTYPE::default();
            let mut level = [0u8; 4];
            let mut needed = 0u32;
            if SetupDiGetDevicePropertyW(set, &info, &DEVPKEY_BT_BATTERY, &mut ptype, Some(&mut level), Some(&mut needed), 0).is_ok()
                && ptype == DEVPROP_TYPE_BYTE
                && needed >= 1
            {
                let mut name_buf = [0u8; 512];
                let mut ntype = DEVPROPTYPE::default();
                let mut nneeded = 0u32;
                if SetupDiGetDevicePropertyW(set, &info, &DEVPKEY_NAME, &mut ntype, Some(&mut name_buf), Some(&mut nneeded), 0).is_ok()
                    && nneeded >= 2
                {
                    let u16_len = (nneeded as usize / 2).min(name_buf.len() / 2);
                    let mut wide = Vec::with_capacity(u16_len);
                    for i in 0..u16_len {
                        wide.push(u16::from_le_bytes([name_buf[i * 2], name_buf[i * 2 + 1]]));
                    }
                    let name = ended(&wide).to_lowercase();
                    if !name.is_empty() && level[0] <= 100 {
                        out.push((name, level[0]));
                    }
                }
            }
        }
        let _ = SetupDiDestroyDeviceInfoList(set);
    }
    out
}

fn find_battery(name: &str, map: &[(String, u8)]) -> Option<u8> {
    let lower = name.to_lowercase();
    map.iter().find(|(k, _)| k == &lower || k.starts_with(&lower) || lower.starts_with(k.as_str())).map(|(_, v)| *v)
}

fn read_devices(api: &Api) -> Vec<Device> {
    let batteries = battery_map();
    let mut devices = Vec::new();
    let search = BtSearchParams {
        dw_size: size_of::<BtSearchParams>() as u32,
        f_return_authenticated: 1,
        f_return_remembered: 1,
        f_return_unknown: 0,
        f_return_connected: 1,
        f_issue_inquiry: 0,
        c_timeout_multiplier: 0,
        h_radio: HANDLE::default(),
    };
    let mut info = BtDeviceInfo {
        dw_size: size_of::<BtDeviceInfo>() as u32,
        address: 0,
        ul_class_of_device: 0,
        f_connected: 0,
        f_remembered: 0,
        f_authenticated: 0,
        st_last_seen: SYSTEMTIME::default(),
        st_last_used: SYSTEMTIME::default(),
        sz_name: [0; 248],
    };
    // SAFETY: calls BluetoothFindFirstDevice/Next/Close with exact x64 struct sizes and closes handle.
    unsafe {
        let find = (api.find_first_device)(&search, &mut info);
        if find != 0 {
            loop {
                let name = ended(&info.sz_name);
                let kind = kind_of(info.ul_class_of_device);
                let battery = find_battery(&name, &batteries);
                devices.push(Device {
                    addr: info.address,
                    name,
                    kind,
                    connected: info.f_connected != 0,
                    battery,
                });
                if (api.find_next_device)(find, &mut info) == 0 {
                    break;
                }
            }
            (api.find_device_close)(find);
        }
    }
    sorted(devices)
}

fn publish(to: isize, msg: u32, read: Read) {
    if let Ok(mut slot) = NOW.lock() {
        *slot = Some(read);
    }
    // SAFETY: post without pointers to our own dock window.
    let _ = unsafe { PostMessageW(Some(HWND(to as _)), msg, WPARAM(0), LPARAM(0)) };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn win32_bluetooth_struct_sizes_match_x64_abi() {
        assert_eq!(size_of::<BtSearchParams>(), 40);
        assert_eq!(size_of::<BtDeviceInfo>(), 560);
    }

    #[test]
    fn a_device_keeps_its_row_when_it_connects() {
        let dev = |addr, connected| Device { addr, name: format!("Device {addr}"), connected, ..Default::default() };
        let order = |all: Vec<Device>| all.iter().map(|d| d.addr).collect::<Vec<_>>();
        let first = in_place(sorted(vec![dev(3, false), dev(1, true), dev(2, false)]), &[]);
        assert_eq!(order(first.clone()), [1, 2, 3]);
        let next = in_place(sorted(vec![dev(1, false), dev(2, false), dev(3, true), dev(0, true)]), &first);
        assert_eq!(order(next), [1, 2, 3, 0]);
    }

    /// Read again until the device follows, told only what changed, and still at once when the list closes.
    #[test]
    fn the_list_is_read_for_as_long_as_it_is_open() {
        use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
        static READS: AtomicU32 = AtomicU32::new(0);
        static ON: AtomicU32 = AtomicU32::new(0);
        let read = || {
            READS.fetch_add(1, Relaxed);
            vec![Device { addr: 5, name: "Buds".into(), kind: Kind::Audio, connected: ON.load(Relaxed) == 1, battery: None }]
        };
        let set = |addr, on: bool, paired: &[Device]| {
            ON.store(u32::from(on), Relaxed);
            addr == 5 && paired.len() == 1
        };
        let ((tx, rx), (give, got)) = (channel(), channel());
        let own = tx.clone();
        let thread = std::thread::spawn(move || listen(&own, &rx, [Duration::from_millis(30); 2], read, set, |r| give.send(r).unwrap()));
        let next = || got.recv_timeout(Duration::from_secs(5)).unwrap();
        let first = next();
        assert!(!first.looking && !first.devices[0].connected && first.steps.is_empty());
        tx.send(Msg::Do(Do { addr: 5, on: true })).unwrap();
        assert_eq!(next().step(5), Some(Step::Connecting));
        let done = next();
        assert!(done.devices[0].connected && done.steps.is_empty(), "{done:?}");
        // Nothing changes: it is read, and nothing is told.
        let reads = READS.load(Relaxed);
        assert!(got.recv_timeout(Duration::from_millis(300)).is_err());
        assert!(READS.load(Relaxed) > reads);
        tx.send(Msg::Close).unwrap();
        thread.join().unwrap();
        let reads = READS.load(Relaxed);
        std::thread::sleep(Duration::from_millis(100));
        assert_eq!(READS.load(Relaxed), reads);
    }

    #[test]
    fn class_of_device_identifies_device_kinds() {
        assert_eq!(kind_of(0x240404), Kind::Audio);
        assert_eq!(kind_of(0x00020C), Kind::Phone);
        assert_eq!(kind_of(0x000540), Kind::Keyboard);
        assert_eq!(kind_of(0x000580), Kind::Mouse);
        assert_eq!(kind_of(0x000508), Kind::Gamepad);
        assert_eq!(kind_of(0x000100), Kind::Other);
    }

    #[test]
    fn devices_sort_connected_first_and_deduplicate() {
        let dev = |addr, name: &str, connected, battery| Device { addr, name: name.into(), kind: Kind::Audio, connected, battery };
        let got = sorted(vec![
            dev(2, "Zeta Pods", false, None),
            dev(1, "Alpha Mouse", true, Some(85)),
            dev(2, "Zeta Pods", true, Some(40)),
            dev(3, "  ", true, None),
        ]);
        assert_eq!(got.len(), 2);
        assert_eq!(got[0].name, "Alpha Mouse");
        assert_eq!(got[1].name, "Zeta Pods");
        assert!(got[1].connected && got[1].battery == Some(40));
        assert_eq!(format_battery(85), "85%");
        assert_eq!(status_text(&got[0]), "Connected");
        assert_eq!(status_text(&Device { connected: false, ..got[0].clone() }), "Paired");
    }
}

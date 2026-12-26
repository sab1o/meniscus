//! What the machine is, for the Performance page: the processor's name and make-up, the memory's
//! modules, what each disk and adapter is. Read when that page is first shown, and little of it again.

use std::collections::HashMap;
use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::NetworkManagement::IpHelper::{GAA_FLAG_SKIP_ANYCAST, GAA_FLAG_SKIP_DNS_SERVER, GAA_FLAG_SKIP_MULTICAST, GetAdaptersAddresses, IP_ADAPTER_ADDRESSES_LH};
use windows::Win32::Networking::WinSock::{AF_INET, AF_INET6, AF_UNSPEC, SOCKADDR_IN, SOCKADDR_IN6};
use windows::Win32::Storage::FileSystem::{CreateFileW, FILE_FLAGS_AND_ATTRIBUTES, FILE_SHARE_READ, FILE_SHARE_WRITE, GetLogicalDrives, OPEN_EXISTING};
use windows::Win32::System::IO::DeviceIoControl;
use windows::Win32::System::Performance::*;
use windows::Win32::System::Registry::{HKEY_LOCAL_MACHINE, RRF_RT_REG_DWORD, RRF_RT_REG_SZ, RegGetValueW};
use windows::Win32::System::SystemInformation::{FIRMWARE_TABLE_PROVIDER, GetLogicalProcessorInformationEx, GetPhysicallyInstalledSystemMemory, GetSystemFirmwareTable, RelationAll};
use windows::Win32::System::Threading::{IsProcessorFeaturePresent, PROCESSOR_FEATURE_ID};
use windows_core::{HSTRING, PCWSTR, w};

const GEOMETRY: u32 = 0x0007_00A0;
const PROPERTY: u32 = 0x002D_1400;
const DEVICE_NUMBER: u32 = 0x002D_1080;
/// Firmware says virtualisation is switched on.
const VIRTUALISATION: u32 = 21;

/// The processor, which does not change.
#[derive(Clone, Default, Debug)]
pub struct Cpu {
    pub name: String,
    pub base_mhz: u32,
    pub sockets: u32,
    pub cores: u32,
    /// Bytes of each level.
    pub cache: [u64; 3],
    pub virtualisation: bool,
}

#[derive(Clone, Default, Debug)]
pub struct Memory {
    pub used_slots: u32,
    pub slots: u32,
    /// Millions of transfers a second.
    pub speed: u32,
    /// All that is built in, of which the machine keeps some to itself.
    pub installed: u64,
}

#[derive(Clone, Default, Debug)]
pub struct Drive {
    pub model: String,
    pub kind: &'static str,
    pub size: u64,
    /// The letters that lie on it, as `C: D:`.
    pub letters: String,
}

/// Counts cores, packages and caches in what Windows returns: records of a kind and a length.
fn layout(records: &[u8], cpu: &mut Cpu) {
    let number = |at: usize| records.get(at..at + 4).map_or(0, |b| u32::from_le_bytes(b.try_into().unwrap_or_default()));
    let mut at = 0;
    while at + 8 <= records.len() {
        let (kind, size) = (number(at), number(at + 4) as usize);
        match kind {
            0 => cpu.cores += 1,
            3 => cpu.sockets += 1,
            2 => {
                let level = records.get(at + 8).copied().unwrap_or(0);
                if (1..=3).contains(&level) {
                    cpu.cache[usize::from(level) - 1] += u64::from(number(at + 12));
                }
            }
            _ => {}
        }
        if size == 0 {
            break;
        }
        at += size;
    }
}

fn registry_word(value: PCWSTR, kind: windows::Win32::System::Registry::REG_ROUTINE_FLAGS, into: &mut [u8]) -> bool {
    let mut len = into.len() as u32;
    // SAFETY: a buffer as long as told.
    unsafe { RegGetValueW(HKEY_LOCAL_MACHINE, w!(r"HARDWARE\DESCRIPTION\System\CentralProcessor\0"), value, kind, None, Some(into.as_mut_ptr().cast()), Some(&mut len)) }.is_ok()
}

pub fn cpu() -> Cpu {
    let mut out = Cpu::default();
    let mut name = [0u8; 256];
    if registry_word(w!("ProcessorNameString"), RRF_RT_REG_SZ, &mut name) {
        let wide: Vec<u16> = name.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).take_while(|c| *c != 0).collect();
        out.name = String::from_utf16_lossy(&wide).trim().to_string();
    }
    let mut mhz = [0u8; 4];
    if registry_word(w!("~MHz"), RRF_RT_REG_DWORD, &mut mhz) {
        out.base_mhz = u32::from_le_bytes(mhz);
    }
    let mut len = 0;
    // SAFETY: first asked how much room, then given that.
    unsafe {
        let _ = GetLogicalProcessorInformationEx(RelationAll, None, &mut len);
        let mut buf = vec![0u8; len as usize];
        if GetLogicalProcessorInformationEx(RelationAll, Some(buf.as_mut_ptr().cast()), &mut len).is_ok() {
            layout(&buf, &mut out);
        }
        out.virtualisation = IsProcessorFeaturePresent(PROCESSOR_FEATURE_ID(VIRTUALISATION)).as_bool();
    }
    out
}

/// The memory modules out of the firmware's table (SMBIOS, entries of type 17).
fn modules(table: &[u8], out: &mut Memory) {
    let mut at = 8;
    while at + 4 <= table.len() {
        let (kind, len) = (table[at], usize::from(table[at + 1]));
        if len < 4 || at + len > table.len() {
            break;
        }
        let entry = &table[at..at + len];
        let word = |o: usize| entry.get(o..o + 2).map_or(0, |b| u16::from_le_bytes([b[0], b[1]]));
        if kind == 17 {
            out.slots += 1;
            if word(0x0C) != 0 {
                out.used_slots += 1;
                // The speed it runs at, else the one it can.
                let speed = if word(0x20) != 0 { word(0x20) } else { word(0x15) };
                if speed != 0 && speed != 0xFFFF {
                    out.speed = out.speed.max(u32::from(speed));
                }
            }
        }
        // The entry's strings follow it and end with an empty one.
        at += len;
        while at + 2 <= table.len() && table[at..at + 2] != [0, 0] {
            at += 1;
        }
        at += 2;
    }
}

pub fn memory() -> Memory {
    let mut out = Memory::default();
    let provider = FIRMWARE_TABLE_PROVIDER(u32::from_be_bytes(*b"RSMB"));
    // SAFETY: first asked how much room, then given that; a number into a local.
    unsafe {
        let size = GetSystemFirmwareTable(provider, 0, None);
        let mut table = vec![0u8; size as usize];
        if size > 0 && GetSystemFirmwareTable(provider, 0, Some(&mut table)) == size {
            modules(&table, &mut out);
        }
        let mut kb = 0;
        if GetPhysicallyInstalledSystemMemory(&mut kb).is_ok() {
            out.installed = kb * 1024;
        }
    }
    out
}

/// Opened for no access, which needs no rights.
fn device(path: &str) -> Option<HANDLE> {
    // SAFETY: the handle is closed by the caller.
    unsafe { CreateFileW(&HSTRING::from(path), 0, FILE_SHARE_READ | FILE_SHARE_WRITE, None, OPEN_EXISTING, FILE_FLAGS_AND_ATTRIBUTES(0), None) }.ok()
}

fn ask(h: HANDLE, code: u32, question: &[u8], answer: &mut [u8]) -> bool {
    let mut len = 0;
    let input = (!question.is_empty()).then(|| question.as_ptr().cast());
    // SAFETY: both buffers as long as told.
    unsafe { DeviceIoControl(h, code, input, question.len() as u32, Some(answer.as_mut_ptr().cast()), answer.len() as u32, Some(&mut len), None) }.is_ok()
}

fn number(b: &[u8], at: usize) -> u32 {
    b.get(at..at + 4).map_or(0, |b| u32::from_le_bytes(b.try_into().unwrap_or_default()))
}

/// What kind of drive it is, by how it is attached and whether it must move to seek.
fn kind(bus: u32, seeks: Option<bool>) -> &'static str {
    match (bus, seeks) {
        (17, _) => "SSD (NVMe)",
        (7, _) => "USB drive",
        (12 | 13, _) => "Memory card",
        (14 | 15, _) => "Virtual disk",
        (_, Some(true)) => "Hard disk",
        (_, Some(false)) => "SSD",
        _ => "Disk",
    }
}

fn letters_of(n: u32) -> String {
    // SAFETY: a plain query.
    let mask = unsafe { GetLogicalDrives() };
    let mut out = Vec::new();
    for i in (0..26).filter(|i| mask & 1 << i != 0) {
        let letter = char::from(b'A' + i);
        let Some(h) = device(&format!(r"\\.\{letter}:")) else { continue };
        let mut answer = [0u8; 12];
        if ask(h, DEVICE_NUMBER, &[], &mut answer) && number(&answer, 4) == n {
            out.push(format!("{letter}:"));
        }
        // SAFETY: a handle of our own.
        let _ = unsafe { CloseHandle(h) };
    }
    out.join(" ")
}

pub fn drive(n: u32) -> Drive {
    let mut out = Drive { kind: "Disk", letters: letters_of(n), ..Default::default() };
    let Some(h) = device(&format!(r"\\.\PhysicalDrive{n}")) else { return out };
    let mut geometry = [0u8; 256];
    if ask(h, GEOMETRY, &[], &mut geometry) {
        out.size = u64::from(number(&geometry, 24)) | u64::from(number(&geometry, 28)) << 32;
    }
    // The property asked for, and the plain way of asking.
    let question = |id: u8| [id, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
    let (mut about, mut bus) = ([0u8; 1024], 0);
    if ask(h, PROPERTY, &question(0), &mut about) {
        bus = number(&about, 28);
        let from = number(&about, 16) as usize;
        if from > 0 && from < about.len() {
            let text: Vec<u8> = about[from..].iter().copied().take_while(|c| *c != 0).collect();
            out.model = String::from_utf8_lossy(&text).trim().to_string();
        }
    }
    let mut penalty = [0u8; 12];
    let seeks = ask(h, PROPERTY, &question(7), &mut penalty).then(|| penalty[8] != 0);
    out.kind = kind(bus, seeks);
    // SAFETY: a handle of our own.
    let _ = unsafe { CloseHandle(h) };
    out
}

/// The addresses of every adapter, by its id.
pub fn addresses() -> HashMap<u64, Vec<String>> {
    let mut out: HashMap<u64, Vec<String>> = HashMap::new();
    let flags = GAA_FLAG_SKIP_ANYCAST | GAA_FLAG_SKIP_MULTICAST | GAA_FLAG_SKIP_DNS_SERVER;
    let mut len = 32 * 1024u32;
    let mut buf = vec![0u64; len as usize / 8];
    // SAFETY: the buffer is as long as told and aligned; the lists lie within it.
    unsafe {
        let mut r = GetAdaptersAddresses(u32::from(AF_UNSPEC.0), flags, None, Some(buf.as_mut_ptr().cast()), &mut len);
        if r == 111 {
            buf = vec![0u64; len as usize / 8 + 64];
            r = GetAdaptersAddresses(u32::from(AF_UNSPEC.0), flags, None, Some(buf.as_mut_ptr().cast()), &mut len);
        }
        if r != 0 {
            return out;
        }
        let mut at = buf.as_ptr().cast::<IP_ADAPTER_ADDRESSES_LH>();
        while !at.is_null() {
            let adapter = &*at;
            let list = out.entry(adapter.Luid.Value).or_default();
            let mut one = adapter.FirstUnicastAddress;
            while !one.is_null() {
                let sa = (*one).Address.lpSockaddr;
                if !sa.is_null() {
                    if (*sa).sa_family == AF_INET {
                        let b = (*sa.cast::<SOCKADDR_IN>()).sin_addr.S_un.S_addr.to_le_bytes();
                        list.insert(0, std::net::Ipv4Addr::from(b).to_string());
                    } else if (*sa).sa_family == AF_INET6 {
                        let b = (*sa.cast::<SOCKADDR_IN6>()).sin6_addr.u.Byte;
                        list.push(std::net::Ipv6Addr::from(b).to_string());
                    }
                }
                one = (*one).Next;
            }
            at = adapter.Next;
        }
    }
    out
}

/// The speed the processor runs at, as a share of its base speed.
pub struct Speed {
    query: PDH_HQUERY,
    counter: PDH_HCOUNTER,
}

impl Speed {
    pub fn open() -> Option<Self> {
        let (mut query, mut counter) = Default::default();
        // SAFETY: a query of our own, closed when this is dropped.
        unsafe {
            if PdhOpenQueryW(PCWSTR::null(), 0, &mut query) != 0 {
                return None;
            }
            let this = Self { query, counter: Default::default() };
            if PdhAddEnglishCounterW(query, w!(r"\Processor Information(_Total)\% Processor Performance"), 0, &mut counter) != 0 {
                return None;
            }
            PdhCollectQueryData(query);
            let mut this = this;
            this.counter = counter;
            Some(this)
        }
    }

    /// In percent of the base speed. None at the first reading.
    pub fn read(&self) -> Option<f32> {
        let mut value = PDH_FMT_COUNTERVALUE::default();
        // SAFETY: our own query; a value into a local.
        unsafe {
            PdhCollectQueryData(self.query);
            if PdhGetFormattedCounterValue(self.counter, PDH_FMT_DOUBLE, None, &mut value) != 0 {
                return None;
            }
            Some(value.Anonymous.doubleValue as f32)
        }
    }
}

impl Drop for Speed {
    fn drop(&mut self) {
        // SAFETY: our own query.
        unsafe { PdhCloseQuery(self.query) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn records_of_processors_and_modules_are_counted() {
        let record = |kind: u32, level: u8, cache: u32| {
            let mut r = vec![0u8; 24];
            r[..4].copy_from_slice(&kind.to_le_bytes());
            r[4..8].copy_from_slice(&24u32.to_le_bytes());
            r[8] = level;
            r[12..16].copy_from_slice(&cache.to_le_bytes());
            r
        };
        let mut cpu = Cpu::default();
        layout(&[record(3, 0, 0), record(0, 0, 0), record(0, 0, 0), record(2, 1, 32), record(2, 1, 32), record(2, 3, 999)].concat(), &mut cpu);
        assert_eq!((cpu.sockets, cpu.cores, cpu.cache), (1, 2, [64, 0, 999]));

        let entry = |size: u16, speed: u16| {
            let mut e = vec![0u8; 0x22];
            (e[0], e[1]) = (17, 0x22);
            e[0x0C..0x0E].copy_from_slice(&size.to_le_bytes());
            e[0x15..0x17].copy_from_slice(&speed.to_le_bytes());
            e.extend_from_slice(b"Maker\0\0");
            e
        };
        let mut m = Memory::default();
        modules(&[vec![0; 8], entry(8192, 6000), entry(0, 0), entry(8192, 5600)].concat(), &mut m);
        assert_eq!((m.slots, m.used_slots, m.speed), (3, 2, 6000));
        assert_eq!((kind(17, None), kind(11, Some(true)), kind(11, Some(false))), ("SSD (NVMe)", "Hard disk", "SSD"));
    }

    /// Reads this PC: nothing is changed.
    #[test]
    fn this_machine_is_described() {
        let from = std::time::Instant::now();
        let (c, m, d, a) = (cpu(), memory(), drive(0), addresses());
        println!("{:?}: {c:?} {m:?} {d:?} {} adapters", from.elapsed(), a.len());
        assert!(c.cores > 0 && !c.name.is_empty() && m.installed > 0 && d.size > 0);
    }
}

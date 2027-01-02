//! How busy the processors, the memory, the disks and the network are: the last minute of each.

use super::hardware;
use std::collections::{HashMap, VecDeque};
use std::time::Instant;
use windows::Win32::Foundation::CloseHandle;
use windows::Win32::NetworkManagement::IpHelper::{FreeMibTable, GetIfEntry2, GetIfTable2, MIB_IF_ROW2};
use windows::Win32::NetworkManagement::Ndis::IfOperStatusUp;
use windows::Win32::Storage::FileSystem::{CreateFileW, FILE_FLAGS_AND_ATTRIBUTES, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING};
use windows::Win32::System::IO::DeviceIoControl;
use windows::Win32::System::ProcessStatus::{GetPerformanceInfo, PERFORMANCE_INFORMATION};
use windows::Win32::System::SystemInformation::{GetTickCount64, GlobalMemoryStatusEx, MEMORYSTATUSEX};
use windows_core::HSTRING;

#[link(name = "ntdll")]
unsafe extern "system" {
    fn NtQuerySystemInformation(class: i32, into: *mut core::ffi::c_void, len: u32, needed: *mut u32) -> i32;
}

const PROCESSORS: i32 = 8;
const DISK_PERFORMANCE: u32 = 0x0007_0020;
/// A minute at one reading a second.
pub const LONG: usize = 60;
/// Windows' whole table of adapters is read every so many readings, to notice one that came.
const LOOKS: u32 = 5;

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct Core {
    idle: i64,
    /// Holds the idle time too.
    kernel: i64,
    user: i64,
    rest: [i64; 2],
    interrupts: u32,
}

/// As Windows lays it out: nothing of ours goes in between.
#[repr(C)]
#[derive(Default)]
struct Disk {
    read: i64,
    written: i64,
    read_time: i64,
    write_time: i64,
    idle: i64,
    pub reads: u32,
    writes: u32,
    queued: u32,
    split: u32,
    asked: i64,
    number: u32,
    manager: [u16; 8],
}

#[derive(Clone, Default, Debug)]
pub struct Line(pub VecDeque<f32>);

impl Line {
    pub fn push(&mut self, v: f32) {
        if self.0.len() == LONG {
            self.0.pop_front();
        }
        self.0.push_back(v);
    }

    pub fn last(&self) -> f32 {
        self.0.back().copied().unwrap_or(0.0)
    }

    pub fn most(&self) -> f32 {
        self.0.iter().copied().fold(0.0, f32::max)
    }
}

/// One disk or one network adapter.
#[derive(Clone, Default, Debug)]
pub struct Part {
    pub id: u64,
    pub name: String,
    /// A disk: how much of the time it was busy, in percent. A network: bytes received a second.
    pub line: Line,
    /// A disk: bytes read a second. A network: unused.
    pub read: f32,
    /// Bytes written or sent a second.
    pub out: f32,
    pub was: (i64, i64, i64, i64),
    /// A disk: how long an answer took, in ms, and what it is.
    pub response: f32,
    pub drive: hardware::Drive,
    /// A network: its link speed in bits a second, what it is called, and its addresses.
    pub link: u64,
    pub kind: &'static str,
    pub device: String,
    pub addresses: Vec<String>,
    /// Time and number of the disk's answers so far.
    pub answers: (i64, u32),
    /// The last minute of a second figure: bytes read, written or sent a second.
    pub read_line: Line,
    pub out_line: Line,
}

#[derive(Clone, Default, Debug)]
pub struct Perf {
    pub cpu: Line,
    /// How much of that was Windows' own work.
    pub kernel: Line,
    pub cores: Vec<Line>,
    /// Percent of memory in use; bytes used, in all, committed.
    pub memory: Line,
    pub used: u64,
    pub total: u64,
    pub committed: u64,
    pub disks: Vec<Part>,
    pub nets: Vec<Part>,
    pub cards: Vec<super::gpu::Card>,
    /// Of every processor: its time idle, in Windows' own work (idle with it), and in all.
    pub was: Vec<(i64, i64, i64)>,
    pub last: Option<Instant>,
    /// Read once the page that shows them is open.
    pub cpu_is: hardware::Cpu,
    pub memory_is: hardware::Memory,
    /// Percent of the base speed the processors run at.
    pub speed: f32,
    pub counts: Counts,
    pub up: u64,
    pub addresses_of: HashMap<u64, Vec<String>>,
    pub reads: u32,
    /// Readings of the network, to tell when to look for new adapters.
    pub(super) looked: u32,
}

/// What Windows counts of the whole machine. Bytes where it is memory.
#[derive(Clone, Copy, Default, Debug)]
pub struct Counts {
    pub processes: u32,
    pub threads: u32,
    pub handles: u32,
    pub cached: u64,
    pub limit: u64,
    pub paged: u64,
    pub nonpaged: u64,
}

impl Perf {
    /// What only the page itself shows, read while it is open.
    pub fn details(&mut self) {
        if self.cpu_is.name.is_empty() {
            self.cpu_is = hardware::cpu();
            self.memory_is = hardware::memory();
        }
        let mut p = PERFORMANCE_INFORMATION { cb: size_of::<PERFORMANCE_INFORMATION>() as u32, ..Default::default() };
        // SAFETY: a sized struct; a plain query.
        unsafe {
            if GetPerformanceInfo(&mut p, p.cb).is_ok() {
                let pages = |n: usize| n as u64 * p.PageSize as u64;
                self.counts = Counts { processes: p.ProcessCount, threads: p.ThreadCount, handles: p.HandleCount, cached: pages(p.SystemCache), limit: pages(p.CommitLimit), paged: pages(p.KernelPaged), nonpaged: pages(p.KernelNonpaged) };
            }
            self.up = GetTickCount64() / 1000;
        }
        // Addresses change seldom.
        if self.reads.is_multiple_of(30) || self.nets.iter().any(|n| !self.addresses_of.contains_key(&n.id)) {
            self.addresses_of = hardware::addresses();
        }
        self.reads += 1;
        for n in &mut self.nets {
            n.addresses = self.addresses_of.get(&n.id).cloned().unwrap_or_default();
        }
        for d in &mut self.disks {
            if d.drive.kind.is_empty() {
                d.drive = hardware::drive(d.id as u32);
                if !d.drive.letters.is_empty() {
                    d.name = format!("Disk {} ({})", d.id, d.drive.letters);
                }
            }
        }
    }


    pub fn read(&mut self) {
        let now = Instant::now();
        let span = self.last.map_or(0.0, |t| (now - t).as_secs_f32());
        self.last = Some(now);
        self.processors();
        self.memory();
        self.disks(span);
        self.network(span);
    }

    fn processors(&mut self) {
        let mut all = [Core::default(); 256];
        let mut len = 0;
        // SAFETY: room for as many as told.
        if unsafe { NtQuerySystemInformation(PROCESSORS, all.as_mut_ptr().cast(), size_of_val(&all) as u32, &mut len) } < 0 {
            return;
        }
        let n = (len as usize / size_of::<Core>()).min(all.len());
        let first = self.was.len() != n;
        self.was.resize(n, (0, 0, 0));
        self.cores.resize(n, Line::default());
        let (mut idle, mut own, mut whole) = (0, 0, 0);
        for ((c, was), line) in all[..n].iter().zip(&mut self.was).zip(&mut self.cores) {
            let (i, k, w) = (c.idle - was.0, c.kernel - was.1, c.kernel + c.user - was.2);
            *was = (c.idle, c.kernel, c.kernel + c.user);
            (idle, own, whole) = (idle + i, own + k, whole + w);
            if !first {
                line.push(busy(i, w));
            }
        }
        if !first {
            self.cpu.push(busy(idle, whole));
            self.kernel.push(busy(whole - (own - idle), whole));
        }
    }

    fn memory(&mut self) {
        let mut m = MEMORYSTATUSEX { dwLength: size_of::<MEMORYSTATUSEX>() as u32, ..Default::default() };
        // SAFETY: a sized struct.
        if unsafe { GlobalMemoryStatusEx(&mut m) }.is_ok() {
            (self.total, self.used) = (m.ullTotalPhys, m.ullTotalPhys - m.ullAvailPhys);
            self.committed = m.ullTotalPageFile - m.ullAvailPageFile;
            self.memory.push(m.dwMemoryLoad as f32);
        }
    }

    /// Asked of the drive itself, which needs no rights for it.
    fn disks(&mut self, span: f32) {
        for n in 0..16u64 {
            let at = HSTRING::from(format!(r"\\.\PhysicalDrive{n}"));
            // SAFETY: a handle opened for no access, closed below; the struct and its size.
            let read = unsafe {
                let Ok(h) = CreateFileW(&at, 0, FILE_SHARE_READ | FILE_SHARE_WRITE, None, OPEN_EXISTING, FILE_FLAGS_AND_ATTRIBUTES(0), None) else { continue };
                let (mut d, mut len) = (Disk::default(), 0);
                let ok = DeviceIoControl(h, DISK_PERFORMANCE, None, 0, Some((&raw mut d).cast()), size_of::<Disk>() as u32, Some(&mut len), None).is_ok();
                let _ = CloseHandle(h);
                ok.then_some(d)
            };
            let Some(d) = read else { continue };
            let new = !self.disks.iter().any(|p| p.id == n);
            if new {
                self.disks.push(Part { id: n, name: format!("Disk {n}"), ..Default::default() });
            }
            let Some(p) = self.disks.iter_mut().find(|p| p.id == n) else { continue };
            if !new && span > 0.0 {
                let (idle, asked) = (d.idle - p.was.2, d.asked - p.was.3);
                p.line.push(busy(idle, asked));
                p.read = (d.read - p.was.0).max(0) as f32 / span;
                p.out = (d.written - p.was.1).max(0) as f32 / span;
                let (time, n) = (d.read_time + d.write_time - p.answers.0, d.reads.wrapping_add(d.writes).wrapping_sub(p.answers.1));
                // In the system's units of 100 ns.
                p.response = if n == 0 { 0.0 } else { time.max(0) as f32 / n as f32 / 10_000.0 };
                p.read_line.push(p.read);
                p.out_line.push(p.out);
            }
            p.answers = (d.read_time + d.write_time, d.reads.wrapping_add(d.writes));
            p.was = (d.read, d.written, d.idle, d.asked);
        }
    }

    /// The adapters known are asked one by one: Windows' table of all of them, most not real hardware,
    /// costs many times as much.
    fn network(&mut self, span: f32) {
        let look = self.looked.is_multiple_of(LOOKS);
        self.looked = self.looked.wrapping_add(1);
        if !look {
            self.nets.retain_mut(|p| {
                let mut r = MIB_IF_ROW2::default();
                r.InterfaceLuid.Value = p.id;
                // SAFETY: a row of our own that says which adapter.
                let up = unsafe { GetIfEntry2(&mut r) }.is_ok() && r.OperStatus == IfOperStatusUp;
                if up {
                    p.counted(&r, span, false);
                }
                up
            });
            return;
        }
        let mut table = std::ptr::null_mut();
        // SAFETY: Windows makes the table, which is read within its count and freed.
        unsafe {
            if GetIfTable2(&mut table).is_err() || table.is_null() {
                return;
            }
            let rows = std::slice::from_raw_parts((&raw const (*table).Table).cast::<MIB_IF_ROW2>(), (*table).NumEntries as usize);
            let mut up = Vec::new();
            for r in rows {
                // Real hardware that is connected: the first bit says so.
                if r.InterfaceAndOperStatusFlags._bitfield & 1 == 0 || r.OperStatus != IfOperStatusUp {
                    continue;
                }
                let id = r.InterfaceLuid.Value;
                up.push(id);
                let new = !self.nets.iter().any(|p| p.id == id);
                if new {
                    let end = r.Alias.iter().position(|c| *c == 0).unwrap_or(r.Alias.len());
                    let till = r.Description.iter().position(|c| *c == 0).unwrap_or(r.Description.len());
                    let kind = match r.Type {
                        71 => "Wi-Fi",
                        6 => "Ethernet",
                        _ => "Network",
                    };
                    self.nets.push(Part { id, kind, name: String::from_utf16_lossy(&r.Alias[..end]), device: String::from_utf16_lossy(&r.Description[..till]), ..Default::default() });
                }
                let Some(p) = self.nets.iter_mut().find(|p| p.id == id) else { continue };
                p.counted(r, span, new);
            }
            FreeMibTable(table.cast());
            self.nets.retain(|p| up.contains(&p.id));
        }
    }
}

impl Part {
    /// What an adapter has counted, as bytes a second.
    fn counted(&mut self, r: &MIB_IF_ROW2, span: f32, new: bool) {
        let (got, sent) = (r.InOctets as i64, r.OutOctets as i64);
        if !new && span > 0.0 {
            self.line.push((got - self.was.0).max(0) as f32 / span);
            self.out = (sent - self.was.1).max(0) as f32 / span;
            self.out_line.push(self.out);
        }
        self.was = (got, sent, 0, 0);
        self.link = r.ReceiveLinkSpeed;
    }
}

/// Percent of `whole` that was not `idle`.
fn busy(idle: i64, whole: i64) -> f32 {
    if whole <= 0 { 0.0 } else { (100.0 - idle as f32 * 100.0 / whole as f32).clamp(0.0, 100.0) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_minute_is_kept_and_busy_is_what_was_not_idle() {
        let mut l = Line::default();
        (0..70).for_each(|i| l.push(i as f32));
        assert_eq!((l.0.len(), l.0[0], l.last(), l.most()), (LONG, 10.0, 69.0, 69.0));
        assert_eq!((busy(25, 100), busy(0, 0), busy(200, 100)), (75.0, 0.0, 0.0));
    }

    #[test]
    fn a_disk_is_laid_out_as_windows_fills_it() {
        use std::mem::offset_of;
        assert_eq!((offset_of!(Disk, writes), offset_of!(Disk, queued), offset_of!(Disk, asked), size_of::<Disk>()), (44, 48, 56, 88));
    }

    /// Reads this PC: nothing is changed.
    #[test]
    fn the_readings_of_this_pc_make_sense() {
        let mut p = Perf::default();
        p.read();
        std::thread::sleep(std::time::Duration::from_millis(100));
        let from = Instant::now();
        p.read();
        println!("readings in {:?}: {} cores, {} disks, {} adapters", from.elapsed(), p.cores.len(), p.disks.len(), p.nets.len());
        assert!(p.total > 0 && p.used < p.total && !p.cores.is_empty());
        assert!((0.0..=100.0).contains(&p.cpu.last()));
    }
}

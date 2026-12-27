//! The graphics cards, from Windows' counters, asked for by their ids. By their names (`pdh.dll`) they
//! took 110 ms to open and 760 KB off the disk, for the same figures; so it is 20 ms and nothing off the
//! disk, and one to two a reading. Asking the kernel itself (`D3DKMTQueryStatistics`) takes 7 to 16.

use super::perf::Line;
use super::procs::Proc;
use std::collections::HashMap;
use windows::Wdk::Graphics::Direct3D::*;
use windows::Win32::Foundation::{HANDLE, LUID};
use windows::Win32::Graphics::Dxgi::{CreateDXGIFactory1, DXGI_ADAPTER_FLAG_SOFTWARE, IDXGIFactory1};

#[link(name = "advapi32")]
unsafe extern "system" {
    fn PerfOpenQueryHandle(machine: *const u16, query: *mut HANDLE) -> u32;
    fn PerfCloseQueryHandle(query: HANDLE) -> u32;
    fn PerfAddCounters(query: HANDLE, ids: *mut u8, size: u32) -> u32;
    fn PerfQueryCounterData(query: HANDLE, data: *mut u8, size: u32, needed: *mut u32) -> u32;
}

const fn guid(d1: u32, d2: u16, d3: u16, d4: [u8; 8]) -> [u8; 16] {
    let a = d1.to_le_bytes();
    let b = d2.to_le_bytes();
    let c = d3.to_le_bytes();
    [a[0], a[1], a[2], a[3], b[0], b[1], c[0], c[1], d4[0], d4[1], d4[2], d4[3], d4[4], d4[5], d4[6], d4[7]]
}

/// `GPU Engine` (`{978c167d-4764-4d9c-9824-14747351dc81}`), counter 2 = Utilization Percentage (`PERF_100NSEC_TIMER`).
const GPU_ENGINE: ([u8; 16], u32) = (guid(0x978c_167d, 0x4764, 0x4d9c, [0x98, 0x24, 0x14, 0x74, 0x73, 0x51, 0xdc, 0x81]), 2);
/// `GPU Adapter Memory` (`{be2139c7-ab81-424d-b107-d87f7c9322ac}`), counter 2 = Dedicated Usage, counter 3 = Shared Usage.
const GPU_ADAPTER_MEM: [u8; 16] = guid(0xbe21_39c7, 0xab81, 0x424d, [0xb1, 0x07, 0xd8, 0x7f, 0x7c, 0x93, 0x22, 0xac]);
const ADAPTER_DEDICATED: u32 = 2;
const ADAPTER_SHARED: u32 = 3;
/// `GPU Process Memory` (`{f802502b-77b4-4713-81b3-3be05759da5d}`), counter 4 = Dedicated Usage.
const GPU_PROC_MEM: ([u8; 16], u32) = (guid(0xf802_502b, 0x77b4, 0x4713, [0x81, 0xb3, 0x3b, 0xe0, 0x57, 0x59, 0xda, 0x5d]), 4);

const ERROR_NOT_ENOUGH_MEMORY: u32 = 8;
const PERF_MULTIPLE_INSTANCES: u32 = 4;

struct Query(HANDLE);

impl Query {
    fn open(set: [u8; 16], counter_id: u32) -> Option<Self> {
        let mut h = HANDLE::default();
        // SAFETY: creates a Perflib V2 query handle and registers one wildcard counter.
        unsafe {
            if PerfOpenQueryHandle(std::ptr::null(), &mut h) != 0 || h.is_invalid() {
                return None;
            }
            let mut id = [0u8; 48];
            id[0..16].copy_from_slice(&set);
            id[20..24].copy_from_slice(&48u32.to_le_bytes());
            id[24..28].copy_from_slice(&counter_id.to_le_bytes());
            id[28..32].copy_from_slice(&0xFFFF_FFFFu32.to_le_bytes());
            id[40..44].copy_from_slice(&[b'*', 0, 0, 0]);
            let err = PerfAddCounters(h, id.as_mut_ptr(), id.len() as u32);
            let status = u32::from_le_bytes([id[16], id[17], id[18], id[19]]);
            if err != 0 || status != 0 {
                let _ = PerfCloseQueryHandle(h);
                return None;
            }
        }
        Some(Self(h))
    }

    /// Queries all instances into `buf`, returning `(perf_time_100ns, (instance_name, raw_u64))`.
    fn read(&self, buf: &mut Vec<u8>) -> Option<(i64, Vec<(String, u64)>)> {
        if buf.len() < 16384 {
            buf.resize(16384, 0);
        }
        let mut needed = 0u32;
        loop {
            // SAFETY: `buf` is writable for `buf.len()` bytes; `self.0` is our open query handle.
            let err = unsafe { PerfQueryCounterData(self.0, buf.as_mut_ptr(), buf.len() as u32, &mut needed) };
            if err == ERROR_NOT_ENOUGH_MEMORY && needed > 0 && needed < 32 * 1024 * 1024 {
                buf.resize((needed as usize + 8192).next_multiple_of(8), 0);
                continue;
            }
            if err != 0 {
                return None;
            }
            break;
        }
        let used = (needed as usize).min(buf.len());
        if used < 72 {
            return None;
        }
        let u32_at = |o: usize| u32::from_le_bytes([buf[o], buf[o + 1], buf[o + 2], buf[o + 3]]);
        let u64_at = |o: usize| u64::from_le_bytes([buf[o], buf[o + 1], buf[o + 2], buf[o + 3], buf[o + 4], buf[o + 5], buf[o + 6], buf[o + 7]]);
        let total = (u32_at(0) as usize).min(used);
        let num_counters = u32_at(4);
        let time_100ns = u64_at(16) as i64;
        if num_counters == 0 || total < 72 {
            return Some((time_100ns, Vec::new()));
        }
        let status = u32_at(48);
        let kind = u32_at(52);
        let block_size = u32_at(56) as usize;
        if status != 0 || kind != PERF_MULTIPLE_INSTANCES {
            return Some((time_100ns, Vec::new()));
        }
        let end = 48usize.saturating_add(block_size).min(total);
        if end < 72 {
            return Some((time_100ns, Vec::new()));
        }
        let instances = u32_at(68) as usize;
        let mut out = Vec::with_capacity(instances.min(4096));
        let mut p = 72usize;
        for _ in 0..instances {
            if p + 8 > end {
                break;
            }
            let isz = u32_at(p) as usize;
            if isz < 8 || p + isz > end {
                break;
            }
            let name_bytes = &buf[p + 8..p + isz];
            let words: Vec<u16> = name_bytes.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).take_while(|&u| u != 0).collect();
            let name = String::from_utf16_lossy(&words);
            p += isz;
            if p + 8 > end {
                break;
            }
            let dlen = u32_at(p) as usize;
            let cdsz = u32_at(p + 4) as usize;
            if cdsz < 8 || p + cdsz > end {
                break;
            }
            let val = if dlen >= 8 && p + 16 <= end {
                u64_at(p + 8)
            } else if dlen >= 4 && p + 12 <= end {
                u64::from(u32_at(p + 8))
            } else {
                0
            };
            out.push((name, val));
            p += cdsz;
        }
        Some((time_100ns, out))
    }
}

impl Drop for Query {
    fn drop(&mut self) {
        // SAFETY: closes our own Perflib V2 query handle.
        unsafe {
            let _ = PerfCloseQueryHandle(self.0);
        }
    }
}

/// What Performance shows of one card.
#[derive(Clone, Debug, Default)]
pub struct Card {
    /// As the counters name it.
    pub luid: String,
    pub name: String,
    /// Of its busiest engine.
    pub busy: f32,
    /// Its own memory: in use, and all of it.
    pub used: u64,
    pub total: u64,
    pub line: Line,
    /// Its kinds of engine, each with its last minute.
    pub engines: Vec<(String, Line)>,
    pub shared_used: u64,
    pub shared_total: u64,
    /// Degrees Celsius, where the driver tells.
    pub heat: Option<f32>,
    pub at: LUID,
}

/// The kinds people know come first.
fn rank(kind: &str) -> usize {
    ["3D", "Copy", "Video Decode", "Video Encode", "Compute"].iter().position(|k| *k == kind).unwrap_or(9)
}

pub struct Gpu {
    engines: Query,
    memory: Option<Query>,
    shared: Option<Query>,
    proc_mem: Option<Query>,
    cards: Vec<Card>,
    buf: Vec<u8>,
    prev_engines: HashMap<String, u64>,
    prev_time: i64,
    read: bool,
}

/// The cards that are hardware.
fn cards() -> Vec<Card> {
    let mut out: Vec<Card> = Vec::new();
    // SAFETY: COM objects released as they are dropped.
    unsafe {
        let Ok(factory) = CreateDXGIFactory1::<IDXGIFactory1>() else { return out };
        for i in 0.. {
            let Ok(a) = factory.EnumAdapters1(i) else { break };
            let Ok(d) = a.GetDesc1() else { continue };
            if d.Flags & DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32 != 0 {
                continue;
            }
            let end = d.Description.iter().position(|c| *c == 0).unwrap_or(d.Description.len());
            let luid = format!("luid_0x{:08x}_0x{:08x}", d.AdapterLuid.HighPart, d.AdapterLuid.LowPart);
            if !out.iter().any(|c| c.luid == luid) {
                out.push(Card { luid, name: String::from_utf16_lossy(&d.Description[..end]), total: d.DedicatedVideoMemory as u64, shared_total: d.SharedSystemMemory as u64, at: d.AdapterLuid, ..Default::default() });
            }
        }
    }
    out
}

/// How hot the card is, asked of its driver.
fn heat(at: LUID) -> Option<f32> {
    let mut open = D3DKMT_OPENADAPTERFROMLUID { AdapterLuid: at, ..Default::default() };
    let mut data = D3DKMT_ADAPTER_PERFDATA::default();
    // SAFETY: structs of the sizes told; the adapter is closed again.
    unsafe {
        if D3DKMTOpenAdapterFromLuid(&mut open).is_err() {
            return None;
        }
        let mut ask = D3DKMT_QUERYADAPTERINFO { hAdapter: open.hAdapter, Type: KMTQAITYPE_ADAPTERPERFDATA, pPrivateDriverData: (&raw mut data).cast(), PrivateDriverDataSize: size_of_val(&data) as u32 };
        let told = D3DKMTQueryAdapterInfo(&mut ask).is_ok();
        let _ = D3DKMTCloseAdapter(&D3DKMT_CLOSEADAPTER { hAdapter: open.hAdapter });
        // In tenths of a degree; a card that does not say gives 0.
        (told && data.Temperature > 0).then(|| data.Temperature as f32 / 10.0)
    }
}

/// The kind of engine of an instance, as `3D` or `VideoDecode`, in words.
fn engine_name(instance: &str) -> String {
    let kind = instance.rsplit_once("engtype_").map_or("", |k| k.1);
    // `Compute_0` and `Compute_1` are two of one kind.
    let kind = kind.trim_end_matches(|c: char| c.is_ascii_digit()).trim_end_matches(['_', ' ']).replace('_', " ");
    let mut out = String::new();
    for (i, c) in kind.chars().enumerate() {
        if i > 0 && c.is_uppercase() && kind.chars().nth(i - 1).is_some_and(char::is_lowercase) {
            out.push(' ');
        }
        out.push(c);
    }
    out
}

/// The process, the card and the engine of an instance such as
/// `pid_12_luid_0x00000000_0x0000d1b2_phys_0_eng_3_engtype_3D`.
pub fn parse(name: &str) -> Option<(u32, String, u32)> {
    let name = name.to_ascii_lowercase();
    let rest = name.strip_prefix("pid_")?;
    let (pid, rest) = rest.split_once('_')?;
    let (luid, rest) = rest.split_once("_phys_")?;
    let engine = rest.split_once("_eng_")?.1.split('_').next()?;
    Some((pid.parse().ok()?, luid.to_string(), engine.parse().ok()?))
}

impl Gpu {
    /// Opens the kernel GPU counter queries and takes the first baseline sample.
    pub fn open() -> Option<Self> {
        let engines = Query::open(GPU_ENGINE.0, GPU_ENGINE.1)?;
        let memory = Query::open(GPU_ADAPTER_MEM, ADAPTER_DEDICATED);
        let shared = Query::open(GPU_ADAPTER_MEM, ADAPTER_SHARED);
        let mut buf = Vec::new();
        let (prev_time, first) = engines.read(&mut buf)?;
        let prev_engines: HashMap<String, u64> = first.into_iter().collect();
        Some(Self { engines, memory, shared, proc_mem: None, cards: cards(), buf, prev_engines, prev_time, read: false })
    }

    /// Fills in each process's share of its busiest engine, and gives the cards. `closely`: with what
    /// only the Performance page shows.
    #[cfg(test)]
    pub fn read(&mut self, all: &mut [Proc], closely: bool) -> Vec<Card> {
        self.read_with(all, closely, false, false)
    }

    /// As [`Gpu::read`], optionally reading each process's busiest engine name and dedicated GPU memory
    /// only while those columns are shown.
    pub fn read_with(&mut self, all: &mut [Proc], closely: bool, want_engine: bool, want_mem: bool) -> Vec<Card> {
        if want_mem && self.proc_mem.is_none() {
            self.proc_mem = Query::open(GPU_PROC_MEM.0, GPU_PROC_MEM.1);
        }
        let Some((now_time, raw_engines)) = self.engines.read(&mut self.buf) else {
            return Vec::new();
        };
        let dt = now_time.saturating_sub(self.prev_time).max(1) as f64;
        let mut next_engines = HashMap::with_capacity(raw_engines.len());
        let mut engines: HashMap<(String, u32), f64> = HashMap::new();
        let mut processes: HashMap<u32, (f64, String)> = HashMap::new();
        let mut kinds: HashMap<(String, String), HashMap<u32, f64>> = HashMap::new();
        for (name, raw) in raw_engines {
            let v = self.prev_engines.get(&name).map_or(0.0, |&prev| raw.saturating_sub(prev) as f64 * 100.0 / dt);
            if let Some((pid, luid, engine)) = parse(&name) {
                if !closely && v == 0.0 {
                    engines.entry((luid, engine)).or_default();
                } else {
                    let eng = if closely || (want_engine && v > 0.05) { engine_name(&name) } else { String::new() };
                    if closely {
                        *kinds.entry((luid.clone(), eng.clone())).or_default().entry(engine).or_default() += v;
                    }
                    *engines.entry((luid, engine)).or_default() += v;
                    let best = processes.entry(pid).or_default();
                    if v > best.0 || (v == best.0 && best.1.is_empty() && !eng.is_empty()) {
                        best.0 = v;
                        if want_engine && !eng.is_empty() {
                            best.1 = eng;
                        }
                    }
                }
            }
            next_engines.insert(name, raw);
        }
        self.prev_engines = next_engines;
        self.prev_time = now_time;
        let memory = self.memory.as_ref().and_then(|q| q.read(&mut self.buf)).map_or_else(Vec::new, |r| r.1);
        let shared = if closely { self.shared.as_ref().and_then(|q| q.read(&mut self.buf)).map_or_else(Vec::new, |r| r.1) } else { Vec::new() };
        let mut pid_mem: HashMap<u32, u64> = HashMap::new();
        if want_mem
            && let Some(pm) = &self.proc_mem
            && let Some((_, items)) = pm.read(&mut self.buf)
        {
            for (name, v) in items {
                if let Some(pid) = name.to_ascii_lowercase().strip_prefix("pid_").and_then(|r| r.split('_').next()).and_then(|s| s.parse::<u32>().ok()) {
                    *pid_mem.entry(pid).or_default() += v;
                }
            }
        }
        for p in all.iter_mut() {
            if let Some((v, eng)) = processes.get(&p.pid) {
                p.gpu = Some((*v as f32).clamp(0.0, 100.0));
                if want_engine && *v > 0.05 {
                    p.gpu_engine = eng.clone();
                } else if !want_engine {
                    p.gpu_engine.clear();
                }
            } else {
                p.gpu = Some(0.0);
                p.gpu_engine.clear();
            }
            p.gpu_mem = want_mem.then(|| pid_mem.get(&p.pid).copied().unwrap_or(0));
        }
        for c in &mut self.cards {
            c.busy = engines.iter().filter(|e| e.0.0 == c.luid).map(|e| *e.1 as f32).fold(0.0, f32::max).clamp(0.0, 100.0);
            c.used = memory.iter().filter(|m| m.0.to_ascii_lowercase().starts_with(&c.luid)).map(|m| m.1).sum();
            if self.read {
                c.line.push(c.busy);
            }
            if closely {
                c.shared_used = shared.iter().filter(|m| m.0.to_ascii_lowercase().starts_with(&c.luid)).map(|m| m.1).sum();
                c.heat = heat(c.at);
                for ((_, kind), engines) in kinds.iter().filter(|k| k.0.0 == c.luid && !k.0.1.is_empty()) {
                    let most = engines.values().fold(0.0, |a: f64, b| a.max(*b)) as f32;
                    match c.engines.iter_mut().find(|e| e.0 == *kind) {
                        Some(e) => e.1.push(most.min(100.0)),
                        None => c.engines.push((kind.clone(), Line([most.min(100.0)].into()))),
                    }
                }
                // Those used most of late first: they are the ones shown.
                c.engines.sort_by(|a, b| rank(&a.0).cmp(&rank(&b.0)).then(a.0.cmp(&b.0)));
            }
        }
        self.read = true;
        // A card Windows counts nothing for is not one in use.
        self.cards.iter().filter(|c| engines.keys().any(|k| k.0 == c.luid)).cloned().collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_instance_is_read() {
        assert_eq!(parse("pid_12_luid_0x00000000_0x0000D1B2_phys_0_eng_3_engtype_3D"), Some((12, "luid_0x00000000_0x0000d1b2".into(), 3)));
        assert_eq!(parse("luid_0x0_0x1_phys_0"), None);
        assert_eq!((engine_name("pid_1_eng_0_engtype_VideoDecode"), engine_name("x_engtype_Compute_1"), engine_name("x_engtype_3D")), ("Video Decode".into(), "Compute".into(), "3D".into()));
    }

    /// Reads this PC's cards.
    #[test]
    fn the_cards_are_read() {
        let from = std::time::Instant::now();
        let Some(mut g) = Gpu::open() else { return };
        let opened = from.elapsed();
        std::thread::sleep(std::time::Duration::from_millis(200));
        let from = std::time::Instant::now();
        let cards = g.read(&mut [], true);
        println!("{:?}", cards.iter().map(|c| (c.heat, c.shared_used >> 20, c.engines.iter().map(|e| &e.0).collect::<Vec<_>>())).collect::<Vec<_>>());
        println!("opened in {opened:?}, read in {:?}: {:?}", from.elapsed(), cards.iter().map(|c| (&c.name, c.busy, c.used >> 20, c.total >> 20)).collect::<Vec<_>>());
        assert!(cards.iter().all(|c| c.busy <= 100.0));
        let mut procs = super::super::procs::Sampler::default().sample(&super::super::procs::Windows::default());
        let _ = g.read_with(&mut procs, false, true, true);
        assert!(procs.iter().all(|p| p.gpu.is_some() && p.gpu_mem.is_some()));
        let gpu_users = procs.iter().filter(|p| p.gpu_mem.is_some_and(|m| m > 0)).count();
        println!("per-process GPU memory reported for {gpu_users} processes");
    }
}

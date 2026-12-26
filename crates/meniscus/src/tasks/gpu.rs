//! The graphics cards, from Windows' counters. Measured against asking the kernel itself
//! (`D3DKMTQueryStatistics`, 7 to 16 ms a reading for all processes) the counters are far cheaper:
//! about half a millisecond, after some 100 ms to open them once.

use super::perf::Line;
use super::procs::Proc;
use std::collections::HashMap;
use windows::Wdk::Graphics::Direct3D::*;
use windows::Win32::Foundation::LUID;
use windows::Win32::Graphics::Dxgi::{CreateDXGIFactory1, DXGI_ADAPTER_FLAG_SOFTWARE, IDXGIFactory1};
use windows::Win32::System::Performance::*;
use windows_core::{PCWSTR, w};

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
    query: PDH_HQUERY,
    engines: PDH_HCOUNTER,
    memory: PDH_HCOUNTER,
    shared: PDH_HCOUNTER,
    proc_mem: Option<PDH_HCOUNTER>,
    cards: Vec<Card>,
    /// In words of 8 bytes, as the items want to lie.
    buf: Vec<u64>,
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
    /// Slow the first time: for the reading thread, once the list is up.
    pub fn open() -> Option<Self> {
        let (mut query, mut engines, mut memory, mut shared) = Default::default();
        // SAFETY: a query of our own, closed when this is dropped.
        unsafe {
            if PdhOpenQueryW(PCWSTR::null(), 0, &mut query) != 0 {
                return None;
            }
            let mut this = Self { query, engines: Default::default(), memory: Default::default(), shared: Default::default(), proc_mem: None, cards: cards(), buf: Vec::new(), read: false };
            if PdhAddEnglishCounterW(this.query, w!(r"\GPU Engine(*)\Utilization Percentage"), 0, &mut engines) != 0 {
                return None;
            }
            let _ = PdhAddEnglishCounterW(this.query, w!(r"\GPU Adapter Memory(*)\Dedicated Usage"), 0, &mut memory);
            let _ = PdhAddEnglishCounterW(this.query, w!(r"\GPU Adapter Memory(*)\Shared Usage"), 0, &mut shared);
            PdhCollectQueryData(this.query);
            (this.engines, this.memory, this.shared) = (engines, memory, shared);
            Some(this)
        }
    }

    /// Every instance of a counter with its value.
    fn items(&mut self, counter: PDH_HCOUNTER) -> Vec<(String, f64)> {
        let (mut size, mut n) = (0, 0);
        // SAFETY: first asked how much room, then given that; the names lie in the same room.
        unsafe {
            PdhGetFormattedCounterArrayW(counter, PDH_FMT_DOUBLE, &mut size, &mut n, None);
            let words = size as usize / 8 + 1;
            if self.buf.len() < words {
                self.buf.resize(words, 0);
            }
            let at = self.buf.as_mut_ptr().cast::<PDH_FMT_COUNTERVALUE_ITEM_W>();
            if PdhGetFormattedCounterArrayW(counter, PDH_FMT_DOUBLE, &mut size, &mut n, Some(at)) != 0 {
                return Vec::new();
            }
            std::slice::from_raw_parts(at, n as usize).iter().map(|i| (i.szName.to_string().unwrap_or_default(), i.FmtValue.Anonymous.doubleValue)).collect()
        }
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
            let mut c = PDH_HCOUNTER::default();
            // SAFETY: adds one counter to our own query.
            if unsafe { PdhAddEnglishCounterW(self.query, w!(r"\GPU Process Memory(*)\Dedicated Usage"), 0, &mut c) } == 0 {
                self.proc_mem = Some(c);
            }
        }
        // SAFETY: our own query.
        unsafe { PdhCollectQueryData(self.query) };
        let mut engines: HashMap<(String, u32), f64> = HashMap::new();
        let mut processes: HashMap<u32, (f64, String)> = HashMap::new();
        let mut kinds: HashMap<(String, String), HashMap<u32, f64>> = HashMap::new();
        for (name, v) in self.items(self.engines) {
            let Some((pid, luid, engine)) = parse(&name) else { continue };
            // Idle instances still identify cards, but need no PID entry or display string.
            if !closely && v == 0.0 {
                engines.entry((luid, engine)).or_default();
                continue;
            }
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
        let memory = self.items(self.memory);
        let shared = if closely { self.items(self.shared) } else { Vec::new() };
        let mut pid_mem: HashMap<u32, u64> = HashMap::new();
        if want_mem && let Some(pm) = self.proc_mem {
            for (name, v) in self.items(pm) {
                if let Some(pid) = name.to_ascii_lowercase().strip_prefix("pid_").and_then(|r| r.split('_').next()).and_then(|s| s.parse::<u32>().ok()) {
                    *pid_mem.entry(pid).or_default() += v.max(0.0) as u64;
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
            c.used = memory.iter().filter(|m| m.0.to_ascii_lowercase().starts_with(&c.luid)).map(|m| m.1.max(0.0) as u64).sum();
            if self.read {
                c.line.push(c.busy);
            }
            if closely {
                c.shared_used = shared.iter().filter(|m| m.0.to_ascii_lowercase().starts_with(&c.luid)).map(|m| m.1.max(0.0) as u64).sum();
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

impl Drop for Gpu {
    fn drop(&mut self) {
        // SAFETY: our own query.
        unsafe { PdhCloseQuery(self.query) };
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

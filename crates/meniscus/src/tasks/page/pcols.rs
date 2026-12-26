//! Configurable columns for the Processes page: order, widths, visibility, and smooth glide.

use super::*;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
#[repr(u8)]
pub enum ProcCol {
    Cpu = 0,
    Memory = 1,
    Disk = 2,
    Gpu = 3,
    GpuEngine = 4,
    GpuMemory = 5,
    Status = 6,
    Pid = 7,
    Exe = 8,
    Publisher = 9,
    Cmdline = 10,
    Kind = 11,
    Threads = 12,
}

pub const ALL: [ProcCol; 13] = [
    ProcCol::Cpu,
    ProcCol::Memory,
    ProcCol::Disk,
    ProcCol::Gpu,
    ProcCol::GpuEngine,
    ProcCol::GpuMemory,
    ProcCol::Status,
    ProcCol::Pid,
    ProcCol::Exe,
    ProcCol::Publisher,
    ProcCol::Cmdline,
    ProcCol::Kind,
    ProcCol::Threads,
];

/// CPU, Memory, Disk, GPU.
pub const DEFAULT_MASK: u32 = 0b0000_0000_1111;
pub const COUNT: usize = ALL.len();

pub fn default_order() -> Vec<u8> {
    ALL.iter().map(|c| *c as u8).collect()
}

pub fn normalized_order(raw: &[u8]) -> Vec<ProcCol> {
    let mut out = Vec::with_capacity(COUNT);
    for &b in raw {
        if let Some(&c) = ALL.get(b as usize)
            && !out.contains(&c)
        {
            out.push(c);
        }
    }
    for c in ALL {
        if !out.contains(&c) {
            out.push(c);
        }
    }
    out
}

pub fn has(mask: u32, col: ProcCol) -> bool {
    mask & (1 << col as u8) != 0
}

pub fn want_gpu_engine(mask: u32) -> bool {
    has(mask, ProcCol::GpuEngine)
}

pub fn want_gpu_mem(mask: u32) -> bool {
    has(mask, ProcCol::GpuMemory)
}

pub fn want_publisher(mask: u32) -> bool {
    has(mask, ProcCol::Publisher)
}

pub fn want_cmdline(mask: u32) -> bool {
    has(mask, ProcCol::Cmdline)
}

impl ProcCol {
    pub fn name(self) -> &'static str {
        match self {
            ProcCol::Cpu => "CPU",
            ProcCol::Memory => "Memory",
            ProcCol::Disk => "Disk",
            ProcCol::Gpu => "GPU",
            ProcCol::GpuEngine => "GPU engine",
            ProcCol::GpuMemory => "GPU memory",
            ProcCol::Status => "Status",
            ProcCol::Pid => "PID",
            ProcCol::Exe => "Process name",
            ProcCol::Publisher => "Publisher",
            ProcCol::Cmdline => "Command line",
            ProcCol::Kind => "Type",
            ProcCol::Threads => "Threads",
        }
    }

    pub fn default_width(self) -> f32 {
        match self {
            ProcCol::Cpu => 74.0,
            ProcCol::Memory => 100.0,
            ProcCol::Disk => 100.0,
            ProcCol::Gpu => 70.0,
            ProcCol::GpuEngine => 96.0,
            ProcCol::GpuMemory => 92.0,
            ProcCol::Status => 104.0,
            ProcCol::Pid => 64.0,
            ProcCol::Exe => 136.0,
            ProcCol::Publisher => 136.0,
            ProcCol::Cmdline => 180.0,
            ProcCol::Kind => 86.0,
            ProcCol::Threads => 68.0,
        }
    }

    pub fn min_width(self) -> f32 {
        match self {
            ProcCol::Cpu | ProcCol::Gpu | ProcCol::Pid | ProcCol::Threads => 48.0,
            ProcCol::Cmdline => 80.0,
            _ => 60.0,
        }
    }

    pub fn side(self) -> Side {
        match self {
            ProcCol::Cpu | ProcCol::Memory | ProcCol::Disk | ProcCol::Gpu | ProcCol::GpuMemory | ProcCol::Pid | ProcCol::Threads => Side::Right,
            _ => Side::Left,
        }
    }

    pub fn metric(self) -> Option<Metric> {
        match self {
            ProcCol::Cpu => Some(Metric::Cpu),
            ProcCol::Memory => Some(Metric::Memory),
            ProcCol::Disk => Some(Metric::Disk),
            ProcCol::Gpu | ProcCol::GpuEngine | ProcCol::GpuMemory => Some(Metric::Gpu),
            _ => None,
        }
    }

    pub fn sort_by(self) -> Option<By> {
        match self {
            ProcCol::Cpu => Some(By::Cpu),
            ProcCol::Memory => Some(By::Memory),
            ProcCol::Disk => Some(By::Disk),
            ProcCol::Gpu => Some(By::Gpu),
            _ => None,
        }
    }

    pub fn width(self, own: &[u16]) -> f32 {
        own.get(self as usize).copied().filter(|w| *w > 0).map_or_else(|| self.default_width(), f32::from)
    }

    /// Cell text and optional 0..1 heat intensity for this column.
    pub fn cell(self, p: &Proc, cpu: f32, mem: u64, io: f32, gpu: Option<f32>, group_more: usize) -> (String, f32) {
        match self {
            ProcCol::Cpu => (percent(cpu), (cpu - 5.0) / 45.0),
            ProcCol::Memory => (size(mem as f64), (mem as f32 - 1e9) / 6e9),
            ProcCol::Disk => (rate(io), (io - 1e6) / 3e7),
            ProcCol::Gpu => (gpu.map_or_else(|| "\u{2013}".into(), percent), (gpu.unwrap_or(0.0) - 5.0) / 45.0),
            ProcCol::GpuEngine => (p.gpu_engine.clone(), 0.0),
            ProcCol::GpuMemory => (p.gpu_mem.map_or_else(|| "\u{2013}".into(), |b| if b == 0 { "0 MB".into() } else { size(b as f64) }), 0.0),
            ProcCol::Status => (p.status().into(), 0.0),
            ProcCol::Pid => (if group_more > 1 { String::new() } else { p.pid.to_string() }, 0.0),
            ProcCol::Exe => (p.known.exe.clone(), 0.0),
            ProcCol::Publisher => (p.known.publisher.get().cloned().unwrap_or_default(), 0.0),
            ProcCol::Cmdline => (p.known.cmdline.get().cloned().unwrap_or_default(), 0.0),
            ProcCol::Kind => (
                if p.window {
                    "App"
                } else if procs::windows_own(&p.known) {
                    "Windows"
                } else {
                    "Background"
                }
                .into(),
                0.0,
            ),
            ProcCol::Threads => (p.threads.to_string(), 0.0),
        }
    }
}

/// Persisted Processes column layout.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct ProcLayout {
    pub mask: u32,
    pub order: Vec<u8>,
    pub widths: Vec<u16>,
}

impl Default for ProcLayout {
    fn default() -> Self {
        Self { mask: DEFAULT_MASK, order: default_order(), widths: vec![0; COUNT] }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn order_normalizes_and_defaults_keep_four_columns() {
        assert_eq!(DEFAULT_MASK.count_ones(), 4);
        assert!(has(DEFAULT_MASK, ProcCol::Cpu) && has(DEFAULT_MASK, ProcCol::Memory) && has(DEFAULT_MASK, ProcCol::Disk) && has(DEFAULT_MASK, ProcCol::Gpu));
        assert!(!has(DEFAULT_MASK, ProcCol::Pid) && !has(DEFAULT_MASK, ProcCol::Cmdline));
        let o = normalized_order(&[3, 3, 99, 1]);
        assert_eq!(o.len(), COUNT);
        assert_eq!((o[0], o[1]), (ProcCol::Gpu, ProcCol::Memory));
    }
}

//! What runs: every process in one call of the system, what a program is called and looks like kept
//! for as long as it lives, and how they are grouped, sorted and ended.

use shelldata::Image;
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, OnceLock};
use std::time::Instant;
use windows::Win32::Foundation::*;
use windows::Win32::Security::{GetTokenInformation, LookupAccountSidW, SID_NAME_USE, TOKEN_QUERY, TOKEN_USER, TokenUser};
use windows::Win32::Storage::FileSystem::{GetFileVersionInfoSizeW, GetFileVersionInfoW, VerQueryValueW};
use windows::Win32::System::Threading::*;
use windows_core::{HSTRING, PWSTR, w};

#[link(name = "ntdll")]
unsafe extern "system" {
    fn NtQuerySystemInformation(class: i32, into: *mut core::ffi::c_void, len: u32, needed: *mut u32) -> i32;
}

const PROCESSES: i32 = 5;
const TOO_SMALL: i32 = 0xC000_0004_u32 as i32;

/// SYSTEM_PROCESS_INFORMATION of 64-bit Windows, up to where its threads begin.
#[repr(C)]
#[derive(Clone, Copy)]
struct Raw {
    next: u32,
    threads: u32,
    private_set: i64,
    hard_faults: u32,
    most_threads: u32,
    cycles: u64,
    born: i64,
    user: i64,
    kernel: i64,
    name_len: u16,
    name_max: u16,
    name: *const u16,
    priority: i32,
    pid: usize,
    parent: usize,
    handles: u32,
    session: u32,
    key: usize,
    memory: [usize; 12],
    reads: i64,
    writes: i64,
    other_ops: i64,
    read_bytes: i64,
    written_bytes: i64,
    other_bytes: i64,
}

/// SYSTEM_THREAD_INFORMATION.
#[repr(C)]
#[derive(Clone, Copy)]
struct Thread {
    times: [i64; 3],
    wait: [u32; 2],
    rest: [usize; 3],
    priorities: [i32; 2],
    switches: u32,
    state: u32,
    reason: u32,
    pad: u32,
}

/// A thread is in the state "waiting", for the reason "suspended".
const WAITING: u32 = 5;
const SUSPENDED: u32 = 5;

/// What a program is called and looks like.
pub type Face = (String, Option<Arc<Image>>);

/// What stays the same for as long as a process lives.
#[derive(Default)]
pub struct Known {
    /// The image name, as `chrome.exe`.
    pub exe: String,
    /// Empty where Windows does not tell.
    pub path: String,
    /// Read after the list is first shown: until then the file's name stands for it.
    pub face: OnceLock<Face>,
    /// Efficiency mode (EcoQoS), read once per process without slowing `sample`.
    pub saves: std::sync::atomic::AtomicBool,
    /// The account it runs as, read only where it is shown.
    pub user: OnceLock<String>,
    /// Publisher (`CompanyName`) and command line, read only while their column is shown.
    pub publisher: OnceLock<String>,
    pub cmdline: OnceLock<String>,
    /// What one of our own processes is, by the window it shows.
    pub role: OnceLock<&'static str>,
}

impl Known {
    pub fn of(exe: &str, path: &str) -> Self {
        Self { exe: exe.into(), path: path.into(), ..Default::default() }
    }

    /// What its file says it is, else the file's name.
    pub fn name(&self) -> &str {
        self.face.get().map_or_else(|| bare(&self.exe), |f| f.0.as_str())
    }

    pub fn icon(&self) -> Option<&Arc<Image>> {
        self.face.get().and_then(|f| f.1.as_ref())
    }
}

#[derive(Clone, Default)]
pub struct Proc {
    pub pid: u32,
    pub parent: u32,
    /// When it started: with the pid it names one process, however often the pid is used again.
    pub born: i64,
    /// Of all processors, in percent.
    pub cpu: f32,
    /// Private working set, as Windows' own list shows it.
    pub mem: u64,
    /// Bytes read and written in a second.
    pub io: f32,
    /// Of its busiest engine of a graphics card. None until the cards are read.
    pub gpu: Option<f32>,
    /// Name of that engine (e.g. `3D`) and dedicated GPU memory, read only while their column is shown.
    pub gpu_engine: String,
    pub gpu_mem: Option<u64>,
    /// It has a window of its own, and whether that one no longer answers.
    pub window: bool,
    /// One of its windows, the front-most.
    pub hwnd: isize,
    pub hung: bool,
    pub suspended: bool,
    pub threads: u32,
    pub handles: u32,
    pub session: u32,
    pub known: Arc<Known>,
}

impl Proc {
    pub fn key(&self) -> Key {
        (self.pid, self.born)
    }

    /// For tests and pictures.
    pub fn made(key: Key, known: Arc<Known>) -> Self {
        Self { pid: key.0, born: key.1, known, ..Default::default() }
    }

    pub fn status(&self) -> &'static str {
        if self.hung { "Not responding" } else if self.suspended { "Suspended" } else { "Running" }
    }
}

pub type Key = (u32, i64);

/// The windows programs have on the taskbar.
#[derive(Default)]
pub struct Windows {
    pub of: HashMap<u32, Vec<isize>>,
    pub hung: HashSet<u32>,
}

struct Before {
    time: i64,
    io: i64,
    known: Arc<Known>,
    /// Its first window: one of ours that waits gets another name with the window that it becomes.
    hwnd: isize,
}

/// Reads all processes, again and again, into the same room.
#[derive(Default)]
pub struct Sampler {
    /// In words of 8 bytes, as the records want to lie.
    buf: Vec<u64>,
    before: HashMap<Key, Before>,
    now: HashMap<Key, Before>,
    /// What programs were found to be, by path: the same one runs many times.
    programs: HashMap<String, Face>,
    /// A neighbour app's icon in a folder, for helpers without their own.
    folders: HashMap<String, Option<Arc<Image>>>,
    /// Those whose file was not yet asked what it is, with their key and parent pid.
    unnamed: Vec<(Arc<Known>, Key, u32)>,
    last: Option<Instant>,
}

impl Sampler {
    /// Every process but the idle one.
    pub fn sample(&mut self, windows: &Windows) -> Vec<Proc> {
        if self.buf.is_empty() {
            self.buf = vec![0; 64 * 1024];
        }
        loop {
            let mut needed = 0;
            // SAFETY: the buffer is writable for as many bytes as told.
            let status = unsafe { NtQuerySystemInformation(PROCESSES, self.buf.as_mut_ptr().cast(), (self.buf.len() * 8) as u32, &mut needed) };
            if status == TOO_SMALL {
                self.buf.resize((needed as usize + 16 * 1024).div_ceil(8), 0);
                continue;
            }
            if status < 0 {
                return Vec::new();
            }
            break;
        }
        let now = Instant::now();
        // In the system's units of 100 ns, over all processors.
        let span = self.last.map_or(0.0, |t| (now - t).as_secs_f64());
        let room = span * 1e7 * processors() as f64;
        self.last = Some(now);
        let mut all = Vec::with_capacity(self.before.len() + 16);
        let mut at = 0;
        loop {
            // SAFETY: Windows filled the buffer with records, each `next` bytes after the one before,
            // each followed by as many threads as it says.
            let (r, suspended) = unsafe {
                let at = self.buf.as_ptr().cast::<u8>().add(at);
                let r = std::ptr::read_unaligned(at.cast::<Raw>());
                let threads = at.add(size_of::<Raw>()).cast::<Thread>();
                let suspended = r.pid != 0 && r.threads > 0 && (0..r.threads as usize).all(|i| {
                    let t = std::ptr::read_unaligned(threads.add(i));
                    t.state == WAITING && t.reason == SUSPENDED
                });
                (r, suspended)
            };
            if r.pid != 0 {
                let key = (r.pid as u32, r.born);
                let (time, io) = (r.user + r.kernel, r.read_bytes + r.written_bytes);
                let was = self.before.remove(&key);
                let (cpu, rate) = was.as_ref().filter(|_| span > 0.0).map_or((0.0, 0.0), |b| {
                    (((time - b.time).max(0) as f64 * 100.0 / room) as f32, ((io - b.io).max(0) as f64 / span) as f32)
                });
                let hwnd = windows.of.get(&key.0).and_then(|w| w.first()).copied().unwrap_or(0);
                let known = match was {
                    Some(b) if b.hwnd == hwnd || !is_ours(&b.known.path) => b.known,
                    _ => self.meet(&r, hwnd),
                };
                all.push(Proc {
                    pid: key.0,
                    parent: r.parent as u32,
                    born: r.born,
                    cpu: cpu.min(100.0),
                    mem: r.private_set.max(0) as u64,
                    io: rate,
                    gpu: None,
                    gpu_engine: String::new(),
                    gpu_mem: None,
                    window: windows.of.contains_key(&key.0),
                    hwnd,
                    hung: windows.hung.contains(&key.0),
                    suspended,
                    threads: r.threads,
                    handles: r.handles,
                    session: r.session,
                    known: known.clone(),
                });
                self.now.insert(key, Before { time, io, known, hwnd });
            }
            if r.next == 0 {
                break;
            }
            at += r.next as usize;
        }
        // What is left has ended.
        std::mem::swap(&mut self.before, &mut self.now);
        self.now.clear();
        all
    }

    /// A process seen for the first time. What takes long to read of it waits for [`Sampler::faces`].
    fn meet(&mut self, r: &Raw, hwnd: isize) -> Arc<Known> {
        // SAFETY: the name lies in the same buffer, `name_len` bytes long.
        let exe = if r.name.is_null() { "System".into() } else { String::from_utf16_lossy(unsafe { std::slice::from_raw_parts(r.name, usize::from(r.name_len) / 2) }) };
        let known = Arc::new(Known::of(&exe, &path_of(r.pid as u32)));
        // Meniscus' own processes share one exe path but carry different role names via cmdline.
        if is_ours(&known.path) {
            if let Some(role) = role_of_window(hwnd) {
                let _ = known.role.set(role);
            }
            self.unnamed.push((known.clone(), (r.pid as u32, r.born), r.parent as u32));
        } else {
            match self.programs.get(&known.path) {
                Some(face) => drop(known.face.set(face.clone())),
                None if !known.path.is_empty() => self.unnamed.push((known.clone(), (r.pid as u32, r.born), r.parent as u32)),
                None => {}
            }
        }
        known
    }

    /// Reads what the files of new programs say of themselves. True when there was something to read.
    pub fn faces(&mut self) -> bool {
        let any = !self.unnamed.is_empty();
        let pending = std::mem::take(&mut self.unnamed);
        for (known, key, parent) in pending {
            let parent_icon = (!windows_own(&known)).then(|| {
                self.before.iter().find(|((pid, _), _)| *pid == parent).map(|(_, b)| &b.known).filter(|pk| !HOSTS.iter().any(|h| pk.exe.eq_ignore_ascii_case(h))).and_then(|pk| pk.icon().cloned())
            }).flatten();
            let base = if let Some(found) = self.programs.get(&known.path) {
                found.clone()
            } else {
                let face = describe_with(&known.path, &known.exe, parent_icon, &mut self.folders);
                if self.programs.len() >= 512 && !self.programs.contains_key(&known.path) {
                    self.programs.clear();
                }
                self.programs.insert(known.path.clone(), face.clone());
                face
            };
            let face = if is_ours(&known.path) {
                let cmd = cmdline_of(key.0);
                let role = known.role.get().copied().unwrap_or_else(|| role_from_cmdline(&cmd));
                let _ = known.cmdline.set(cmd);
                (role.into(), base.1)
            } else {
                base
            };
            let _ = known.face.set(face);
            known.saves.store(saves(key), std::sync::atomic::Ordering::Relaxed);
        }
        any
    }
}

/// Reads who each process runs as, where not yet known.
pub fn users(all: &[Proc]) {
    all.iter().for_each(|p| p.known.whose(p.pid));
}

impl Known {
    pub fn whose(&self, pid: u32) {
        self.user.get_or_init(|| user_of(pid));
    }
}

/// Reads `CompanyName` from PE version info only when the Publisher column is shown.
pub fn publishers(all: &[Proc]) {
    for p in all {
        p.known.publisher.get_or_init(|| version_field(&p.known.path, "CompanyName").unwrap_or_default());
    }
}

/// Reads command lines via `NtQueryInformationProcess` only when the Command line column is shown.
pub fn cmdlines(all: &[Proc]) {
    for p in all {
        p.known.cmdline.get_or_init(|| cmdline_of(p.pid));
    }
}

#[repr(C)]
struct UnicodeString {
    len: u16,
    max: u16,
    buf: *const u16,
}

#[link(name = "ntdll")]
unsafe extern "system" {
    fn NtQueryInformationProcess(process: HANDLE, class: i32, info: *mut core::ffi::c_void, len: u32, ret: *mut u32) -> i32;
}

pub fn cmdline_of(pid: u32) -> String {
    const PROCESS_COMMAND_LINE_INFORMATION: i32 = 60;
    let Ok(h) = open(pid, PROCESS_QUERY_LIMITED_INFORMATION) else { return String::new() };
    let mut buf = vec![0u64; 256];
    let mut needed = 0u32;
    // SAFETY: buffer is aligned and sized as told.
    unsafe {
        let mut status = NtQueryInformationProcess(h.0, PROCESS_COMMAND_LINE_INFORMATION, buf.as_mut_ptr().cast(), (buf.len() * 8) as u32, &mut needed);
        if status == TOO_SMALL && needed > 0 && needed < 128 * 1024 {
            buf.resize((needed as usize).div_ceil(8), 0);
            status = NtQueryInformationProcess(h.0, PROCESS_COMMAND_LINE_INFORMATION, buf.as_mut_ptr().cast(), (buf.len() * 8) as u32, &mut needed);
        }
        if status < 0 || (needed as usize) < size_of::<UnicodeString>() {
            return String::new();
        }
        let s = &*buf.as_ptr().cast::<UnicodeString>();
        if s.buf.is_null() || s.len == 0 {
            return String::new();
        }
        let byte_start = s.buf as usize;
        let buf_start = buf.as_ptr() as usize;
        let buf_end = buf_start + buf.len() * 8;
        let byte_len = usize::from(s.len);
        if byte_start < buf_start || byte_start.saturating_add(byte_len) > buf_end {
            return String::new();
        }
        String::from_utf16_lossy(std::slice::from_raw_parts(s.buf, byte_len / 2))
    }
}

fn user_of(pid: u32) -> String {
    let Ok(h) = open(pid, PROCESS_QUERY_LIMITED_INFORMATION) else { return String::new() };
    let mut token = HANDLE::default();
    // SAFETY: the token is closed below; the buffer is as long as told and aligned for TOKEN_USER.
    unsafe {
        if OpenProcessToken(h.0, TOKEN_QUERY, &mut token).is_err() {
            return String::new();
        }
        let token = Handle(token);
        let mut buf = [0u64; 32];
        let mut len = 0;
        if GetTokenInformation(token.0, TokenUser, Some(buf.as_mut_ptr().cast()), size_of_val(&buf) as u32, &mut len).is_err() {
            return String::new();
        }
        let sid = (*buf.as_ptr().cast::<TOKEN_USER>()).User.Sid;
        let (mut name, mut domain) = ([0u16; 256], [0u16; 256]);
        let (mut n, mut d, mut kind) = (name.len() as u32, domain.len() as u32, SID_NAME_USE::default());
        if LookupAccountSidW(None, sid, Some(PWSTR(name.as_mut_ptr())), &mut n, Some(PWSTR(domain.as_mut_ptr())), &mut d, &mut kind).is_err() {
            return String::new();
        }
        String::from_utf16_lossy(&name[..(n as usize).min(name.len())])
    }
}

pub fn processors() -> u32 {
    // SAFETY: a plain query.
    unsafe { GetActiveProcessorCount(0xffff) }.max(1)
}

fn bare(exe: &str) -> &str {
    exe.strip_suffix(".exe").unwrap_or(exe)
}

/// An open handle, closed with it.
pub struct Handle(pub HANDLE);

impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: a handle of our own.
        let _ = unsafe { CloseHandle(self.0) };
    }
}

fn open(pid: u32, rights: PROCESS_ACCESS_RIGHTS) -> windows_core::Result<Handle> {
    // SAFETY: the handle is owned by what is returned.
    unsafe { OpenProcess(rights, false, pid) }.map(Handle)
}

fn path_of(pid: u32) -> String {
    let Ok(h) = open(pid, PROCESS_QUERY_LIMITED_INFORMATION) else { return String::new() };
    let mut b = [0u16; 1024];
    let mut n = b.len() as u32;
    // SAFETY: the buffer is as long as told.
    let ok = unsafe { QueryFullProcessImageNameW(h.0, PROCESS_NAME_WIN32, PWSTR(b.as_mut_ptr()), &mut n) }.is_ok();
    if ok { String::from_utf16_lossy(&b[..(n as usize).min(b.len())]) } else { String::new() }
}

/// Kind of coloured Meniscus tile for a process without its own icon.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Tile {
    System,
    Security,
    Sound,
    Network,
    Fonts,
    Display,
    Console,
    Driver,
    App,
}

/// Chooses the tile kind for Windows' own parts and helpers without an embedded icon.
pub fn tile_for(exe: &str, path: &str) -> Tile {
    let low = exe.to_ascii_lowercase();
    let stem = low.strip_suffix(".exe").unwrap_or(&low);
    if matches!(stem, "lsass" | "lsaiso" | "ngciso" | "msmpeng" | "nissrv" | "securityhealthservice" | "securityhealthsystray" | "mpcmdrun" | "smartscreen" | "sgrmbroker" | "winsec")
        || stem.starts_with("defender")
        || stem.starts_with("securityhealth")
    {
        return Tile::Security;
    }
    if matches!(stem, "audiodg" | "audiosrv" | "sndvol" | "sndvol32" | "soundservice")
        || stem.starts_with("nahimic")
        || stem.starts_with("rtk")
        || stem.starts_with("realtek")
        || stem.starts_with("dolby")
        || stem.starts_with("waves")
    {
        return Tile::Sound;
    }
    if matches!(stem, "wlanext" | "dnscache" | "iphlpsvc" | "mpssvc" | "sshd" | "netcfg" | "netsh" | "netbt")
        || stem.starts_with("tailscale")
        || stem.starts_with("zerotier")
        || stem.starts_with("wireguard")
    {
        return Tile::Network;
    }
    if stem.starts_with("fontdrv") || stem.starts_with("fontcache") {
        return Tile::Fonts;
    }
    if matches!(stem, "dwm" | "dwminit" | "nightlight" | "atiesrxx" | "atieclxx")
        || stem.starts_with("nvdisplay")
        || stem.starts_with("igfx")
        || stem.starts_with("amddvr")
        || stem.starts_with("radeon")
        || stem.starts_with("display")
    {
        return Tile::Display;
    }
    if matches!(stem, "conhost" | "openconsole" | "cmd" | "powershell" | "pwsh" | "wt" | "windowsterminal") {
        return Tile::Console;
    }
    if matches!(stem, "helperservice" | "wudfhost" | "nvcontainer" | "steamservice" | "igcctray" | "igcc")
        || stem.starts_with("nvtelemetry")
        || stem.starts_with("nvwmi")
        || stem.starts_with("intc")
        || stem.starts_with("intel")
        || stem.starts_with("amd")
        || stem.starts_with("synaptics")
        || stem.starts_with("elan")
        || stem.starts_with("logi")
        || stem.starts_with("razer")
        || stem.starts_with("corsair")
        || stem.starts_with("driver")
        || stem.starts_with("drv")
    {
        return Tile::Driver;
    }
    if matches!(
        stem,
        "system" | "secure system" | "registry" | "memory compression" | "smss" | "csrss" | "wininit" | "winlogon"
            | "services" | "svchost" | "sihost" | "dllhost" | "rundll32" | "taskhostw" | "runtimebroker"
            | "spoolsv" | "searchindexer" | "searchhost" | "wmiprvse" | "dashost" | "ctfmon" | "shellexperiencehost"
            | "startmenuexperiencehost" | "textinputhost" | "lockapp" | "applicationframehost" | "compattelrunner"
            | "tiworker" | "trustedinstaller" | "msiexec" | "wuauserv" | "backgroundtaskhost" | "sdiagnhost"
            | "mousocoreworker" | "aggregatorhost" | "crossdeviceservice" | "widgetservice" | "widgets"
    ) || (!path.is_empty() && path.to_ascii_lowercase().starts_with(&windows_folder()))
    {
        return Tile::System;
    }
    Tile::App
}

/// First `.exe` in the same folder (or parent for helper subfolders) that embeds its own icon.
fn folder_icon(path: &str, cache: &mut HashMap<String, Option<Arc<Image>>>) -> Option<Arc<Image>> {
    let p = std::path::Path::new(path);
    let dir = p.parent()?;
    let key = dir.to_string_lossy().to_ascii_lowercase();
    if let Some(found) = cache.get(&key) {
        return found.clone();
    }
    let dir_name = dir.file_name().and_then(|n| n.to_str()).unwrap_or_default().to_ascii_lowercase();
    let mut dirs = vec![dir.to_path_buf()];
    if matches!(dir_name.as_str(), "bin" | "app" | "helpers" | "crashpad" | "resources" | "x64" | "x86")
        && let Some(up) = dir.parent()
    {
        dirs.push(up.to_path_buf());
    }
    let mut found = None;
    let mut checked = 0;
    'scan: for d in dirs {
        let Ok(entries) = std::fs::read_dir(&d) else { continue };
        for e in entries.flatten() {
            if checked >= 24 {
                break 'scan;
            }
            let ep = e.path();
            if !ep.extension().is_some_and(|x| x.eq_ignore_ascii_case("exe")) || ep.to_string_lossy().eq_ignore_ascii_case(path) {
                continue;
            }
            checked += 1;
            let stem = ep.file_stem().and_then(|s| s.to_str()).unwrap_or_default().to_ascii_lowercase();
            if stem.contains("crashpad") || stem.contains("update") || stem.contains("uninstall") || stem.contains("helper") {
                continue;
            }
            if let Some(img) = crate::tray::sharp::of_exe(&ep, 48) {
                found = Some(Arc::new(img));
                break 'scan;
            }
        }
    }
    if cache.len() >= 256 && !cache.contains_key(&key) {
        cache.clear();
    }
    cache.insert(key, found.clone());
    found
}

/// The friendly name of a program, and its sharp icon (own resource first, never Windows' generic
/// placeholder; non-exe files such as shortcuts ask the shell).
pub fn describe(path: &str, exe: &str) -> Face {
    let mut cache = HashMap::new();
    describe_with(path, exe, None, &mut cache)
}

/// True when `path` is our own executable.
pub fn is_ours(path: &str) -> bool {
    static OWN: std::sync::LazyLock<String> = std::sync::LazyLock::new(|| std::env::current_exe().unwrap_or_default().to_string_lossy().into_owned());
    !path.is_empty() && OWN.eq_ignore_ascii_case(path)
}

/// What one of our processes is by the window it shows: the one that waits was started as Files
/// and becomes any of them, so its command line does not tell.
fn role_of_window(hwnd: isize) -> Option<&'static str> {
    if hwnd == 0 {
        return None;
    }
    let mut name = [0u16; 64];
    // SAFETY: the buffer is ours; a window that is gone gives no name.
    let n = unsafe { windows::Win32::UI::WindowsAndMessaging::GetClassNameW(HWND(hwnd as *mut _), &mut name) };
    role_of_class(&String::from_utf16_lossy(&name[..n.max(0) as usize]))
}

fn role_of_class(class: &str) -> Option<&'static str> {
    Some(match class {
        "meniscus.Files" | "meniscus.Pick" => "Files",
        "meniscus.Settings" => "Meniscus Settings",
        "meniscus.Tasks" => "Task Manager",
        "meniscus.Note" => "Meniscus Notes",
        "meniscus.View" => "Meniscus Viewer",
        "meniscus.Play" => "Meniscus Player",
        _ => return None,
    })
}

/// Human-friendly name for each Meniscus process role based on its command line flags.
pub fn role_from_cmdline(cmd: &str) -> &'static str {
    let has = |flag: &str| cmd.split_whitespace().any(|a| a == flag);
    if has("--dock") {
        "Meniscus (dock)"
    } else if has("--index") {
        "Search index"
    } else if has("--files") || has("--select") || has("--rename") || has("--pick") {
        "Files (ready)"
    } else if has("--stay") {
        "Watchdog"
    } else if has("--tasks") {
        "Task Manager"
    } else if has("--settings") {
        "Meniscus Settings"
    } else if has("--note") {
        "Meniscus Notes"
    } else if has("--view") {
        "Meniscus Viewer"
    } else if has("--play") {
        "Meniscus Player"
    } else if has("--replay") {
        "Instant Replay"
    } else if has("--update-check") || has("--update-now") {
        "Meniscus update"
    } else if has("--snip") {
        "Meniscus Snip"
    } else if has("--toasts") {
        "Notifications"
    } else if has("--admin") {
        "Task Manager (admin)"
    } else if has("--read") {
        "Meniscus Reader"
    } else {
        "Meniscus"
    }
}

fn describe_with(path: &str, exe: &str, parent_icon: Option<Arc<Image>>, folders: &mut HashMap<String, Option<Arc<Image>>>) -> Face {
    let is_exe = std::path::Path::new(path).extension().is_some_and(|e| e.eq_ignore_ascii_case("exe"));
    // Its words and its icon out of one opening of the file.
    let (says, own) = if is_exe { crate::tray::sharp::exe_face(std::path::Path::new(path), 48) } else { (None, None) };
    let name = if is_ours(path) { Some("Meniscus".into()) } else { says.or_else(|| description(path)) };
    let icon = if is_exe {
        own.map(Arc::new)
            .or_else(|| {
                let win = !path.is_empty() && path.to_ascii_lowercase().starts_with(&windows_folder());
                if win { None } else { parent_icon.or_else(|| folder_icon(path, folders)) }
            })
    } else if !path.is_empty() {
        shelldata::icons::icon_for_path(path, 48).map(Arc::new)
    } else {
        None
    };
    (name.unwrap_or_else(|| bare(exe).into()), icon)
}

/// `FileDescription` of its version information.
fn description(path: &str) -> Option<String> {
    version_field(path, "FileDescription")
}

/// One string field of a file's version information.
fn version_field(path: &str, field: &str) -> Option<String> {
    if path.is_empty() {
        return None;
    }
    let path = HSTRING::from(path);
    // SAFETY: the block is as large as Windows told, and what is found in it lies within.
    unsafe {
        let size = GetFileVersionInfoSizeW(&path, None);
        if size == 0 {
            return None;
        }
        let mut block = vec![0u8; size as usize];
        GetFileVersionInfoW(&path, None, size, block.as_mut_ptr().cast()).ok()?;
        let (mut at, mut len) = (std::ptr::null_mut(), 0u32);
        if !VerQueryValueW(block.as_ptr().cast(), w!("\\VarFileInfo\\Translation"), &mut at, &mut len).as_bool() || len < 4 {
            return None;
        }
        let [lang, page] = std::ptr::read_unaligned(at.cast::<[u16; 2]>());
        let what = HSTRING::from(format!("\\StringFileInfo\\{lang:04x}{page:04x}\\{field}"));
        if !VerQueryValueW(block.as_ptr().cast(), &what, &mut at, &mut len).as_bool() || len == 0 {
            return None;
        }
        let words = std::slice::from_raw_parts(at.cast::<u16>(), len as usize);
        let s = String::from_utf16_lossy(words).trim_matches('\0').trim().to_string();
        (!s.is_empty()).then_some(s)
    }
}

// ---- grouping and sorting

/// An app with what it started, or a single process.
#[derive(Clone)]
pub struct Group {
    /// The one the others stand under, first of `members`.
    pub members: Vec<usize>,
    pub app: bool,
    pub cpu: f32,
    pub mem: u64,
    pub io: f32,
    pub gpu: Option<f32>,
}

impl Group {
    pub fn root<'a>(&self, all: &'a [Proc]) -> &'a Proc {
        &all[self.members[0]]
    }

    pub fn name<'a>(&self, all: &'a [Proc]) -> &'a str {
        group_name(self.root(all), self.members.len())
    }
}

/// Several of ours go by our name, not by what the first of them is there for.
pub fn group_name(root: &Proc, members: usize) -> &str {
    if members > 1 && is_ours(&root.known.path) { "Meniscus" } else { root.known.name() }
}

/// Programs that start others which are things of their own.
const HOSTS: [&str; 9] = ["explorer.exe", "svchost.exe", "services.exe", "wininit.exe", "winlogon.exe", "userinit.exe", "sihost.exe", "meniscus.exe", "system"];

/// A process stands under the one that started it when both are the same program, or when it has no
/// window and was started by an app.
pub fn groups(all: &[Proc]) -> Vec<Group> {
    let by_pid: HashMap<u32, usize> = all.iter().enumerate().map(|(i, p)| (p.pid, i)).collect();
    // The one before it, unless that pid was given to another since.
    let parents: Vec<_> = all.iter().enumerate().map(|(i, child)| {
        let parent = by_pid.get(&child.parent).copied().filter(|&p| p != i && all[p].born <= child.born);
        (parent, HOSTS.iter().any(|h| child.known.exe.eq_ignore_ascii_case(h)))
    }).collect();
    let parent = |i: usize| parents[i].0;
    let same = |a: usize, b: usize| {
        let (a, b) = (&all[a].known, &all[b].known);
        a.exe.eq_ignore_ascii_case(&b.exe) && a.path.eq_ignore_ascii_case(&b.path)
    };
    let root = |mut i: usize| {
        for _ in 0..64 {
            let Some(p) = parent(i) else { break };
            let host = parents[p].1;
            // Far enough up there is an app: helpers of helpers are its too.
            let of_an_app = || {
                let mut at = Some(p);
                (0..16).any(|_| {
                    let Some(a) = at else { return false };
                    if parents[a].1 {
                        return false;
                    }
                    at = parent(a);
                    all[a].window
                })
            };
            // svchost runs many services side by side: those stay apart.
            let twins = same(i, p) && !all[i].known.exe.eq_ignore_ascii_case("svchost.exe");
            if !(twins || !host && !all[i].window && of_an_app()) {
                break;
            }
            i = p;
        }
        i
    };
    // Roots are dense indices, so no second PID hash table is needed.
    let mut at = vec![None; all.len()];
    let mut out: Vec<Group> = Vec::with_capacity(all.len());
    for i in 0..all.len() {
        let r = root(i);
        let n = *at[r].get_or_insert_with(|| {
            out.push(Group { members: vec![r], app: false, cpu: 0.0, mem: 0, io: 0.0, gpu: None });
            out.len() - 1
        });
        let g = &mut out[n];
        if i != r {
            g.members.push(i);
        }
        let p = &all[i];
        (g.app, g.cpu, g.mem, g.io) = (g.app || p.window, g.cpu + p.cpu, g.mem + p.mem, g.io + p.io);
        if let Some(v) = p.gpu {
            g.gpu = Some((g.gpu.unwrap_or(0.0) + v).min(100.0));
        }
    }
    out
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum By {
    Name,
    Cpu,
    Memory,
    Disk,
    Gpu,
}

/// Apps before the rest; in each the largest first, or by name from A. `down` false turns it round.
pub fn sort(groups: &mut [Group], all: &[Proc], by: By, down: bool) {
    let name = |g: &Group| g.name(all).to_lowercase();
    groups.sort_by_cached_key(name);
    groups.sort_by(|a, b| {
        let o = match by {
            By::Name => std::cmp::Ordering::Equal,
            By::Cpu => b.cpu.total_cmp(&a.cpu),
            By::Memory => b.mem.cmp(&a.mem),
            By::Disk => b.io.total_cmp(&a.io),
            By::Gpu => b.gpu.unwrap_or(0.0).total_cmp(&a.gpu.unwrap_or(0.0)),
        };
        b.app.cmp(&a.app).then(if down { o } else { o.reverse() })
    });
    if by == By::Name && !down {
        groups.reverse();
        groups.sort_by_key(|g| !g.app);
    }
}

/// Keeps the order rows had; new ones come last. So nothing jumps under the pointer.
pub fn hold(groups: &mut [Group], all: &[Proc], order: &[Key]) {
    let at: HashMap<Key, usize> = order.iter().enumerate().map(|(i, k)| (*k, i)).collect();
    groups.sort_by_key(|g| (!g.app, at.get(&g.root(all).key()).copied().unwrap_or(usize::MAX)));
}

/// Whether a group is what is looked for: by the name, the file or the number of any of it.
pub fn matches(p: &Proc, words: &str) -> bool {
    let words = words.trim().to_lowercase();
    words.is_empty() || p.known.name().to_lowercase().contains(&words) || p.known.exe.to_lowercase().contains(&words) || p.pid.to_string().starts_with(&words)
}

// ---- ending

/// Windows stops without these.
const NEVER: [&str; 8] = ["system", "smss.exe", "csrss.exe", "wininit.exe", "winlogon.exe", "services.exe", "lsass.exe", "secure system"];

fn windows_folder() -> String {
    std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into()).to_lowercase()
}

/// One that is never ended, by its name where it is Windows' own or does not tell where it is.
pub fn never(pid: u32, known: &Known) -> bool {
    let exe = known.exe.to_lowercase();
    pid <= 4 || NEVER.contains(&exe.as_str()) && (known.path.is_empty() || known.path.to_lowercase().starts_with(&windows_folder()))
}

/// Windows' own: asked about before it is ended.
pub fn windows_own(known: &Known) -> bool {
    known.path.is_empty() || known.path.to_lowercase().starts_with(&windows_folder())
}

/// Windows' own shell, which draws its desktop and taskbar.
pub fn is_shell(known: &Known) -> bool {
    known.exe.eq_ignore_ascii_case("explorer.exe") && windows_own(known) && !known.path.is_empty()
}

/// Everything it started, and what that started, itself first.
pub fn tree(all: &[Proc], of: usize) -> Vec<usize> {
    let mut out = vec![of];
    let mut n = 0;
    while n < out.len() {
        let p = out[n];
        n += 1;
        for (i, c) in all.iter().enumerate() {
            if c.parent == all[p].pid && c.born >= all[p].born && !out.contains(&i) {
                out.push(i);
            }
        }
    }
    out
}

pub const NEEDS_ADMIN: &str = "Needs administrator rights.";
const ENDED: &str = "It has already ended.";
pub const NEEDED: &str = "Windows cannot run without this.";

/// The process of this key, if it is still the one.
pub fn same(key: Key, rights: PROCESS_ACCESS_RIGHTS) -> Result<Handle, &'static str> {
    let h = open(key.0, rights | PROCESS_QUERY_LIMITED_INFORMATION).map_err(|e| if e.code() == ERROR_ACCESS_DENIED.to_hresult() { NEEDS_ADMIN } else { ENDED })?;
    let (mut born, mut left, mut kernel, mut user) = Default::default();
    // SAFETY: four times into locals.
    let told = unsafe { GetProcessTimes(h.0, &mut born, &mut left, &mut kernel, &mut user) };
    let born: FILETIME = born;
    let born = i64::from(born.dwHighDateTime) << 32 | i64::from(born.dwLowDateTime);
    if told.is_err() || born != key.1 { Err(ENDED) } else { Ok(h) }
}

/// Ends one process, at once.
pub fn end(p: &Proc) -> Result<(), &'static str> {
    if never(p.pid, &p.known) {
        return Err(NEEDED);
    }
    let h = match same(p.key(), PROCESS_TERMINATE) {
        Err(ENDED) => return Ok(()),
        h => h?,
    };
    let mut critical = windows_core::BOOL(0);
    // SAFETY: a query and an end of the process of our handle.
    unsafe {
        if IsProcessCritical(h.0, &mut critical).is_ok() && critical.as_bool() {
            return Err(NEEDED);
        }
        let done = TerminateProcess(h.0, 1);
        // One that is on its way out, as children often are, refuses too.
        let mut code = 0;
        if done.is_ok() || GetExitCodeProcess(h.0, &mut code).is_ok() && code != STILL_ACTIVE.0 as u32 {
            return Ok(());
        }
        Err(if done.is_err_and(|e| e.code() == ERROR_ACCESS_DENIED.to_hresult()) { NEEDS_ADMIN } else { "It could not be ended." })
    }
}

/// Whether Windows holds it back to save power.
pub fn saves(key: Key) -> bool {
    let Ok(h) = same(key, PROCESS_QUERY_LIMITED_INFORMATION) else { return false };
    let mut s = PROCESS_POWER_THROTTLING_STATE { Version: 1, ..Default::default() };
    // SAFETY: the struct and its size.
    let told = unsafe { GetProcessInformation(h.0, ProcessPowerThrottling, (&raw mut s).cast(), size_of_val(&s) as u32) };
    told.is_ok() && s.StateMask & PROCESS_POWER_THROTTLING_EXECUTION_SPEED != 0
}

/// Efficiency mode, as Windows' own list sets it: a low priority and slower cores.
pub fn save_power(p: &Proc, on: bool) -> Result<(), &'static str> {
    if never(p.pid, &p.known) {
        return Err(NEEDED);
    }
    let h = same(p.key(), PROCESS_SET_INFORMATION)?;
    let speed = PROCESS_POWER_THROTTLING_EXECUTION_SPEED;
    let s = PROCESS_POWER_THROTTLING_STATE { Version: 1, ControlMask: speed, StateMask: if on { speed } else { 0 } };
    // SAFETY: the struct and its size; a priority for the process of our handle.
    unsafe {
        SetPriorityClass(h.0, if on { IDLE_PRIORITY_CLASS } else { NORMAL_PRIORITY_CLASS })
            .and_then(|()| SetProcessInformation(h.0, ProcessPowerThrottling, (&raw const s).cast(), size_of_val(&s) as u32))
            .map_err(|_| NEEDS_ADMIN)
    }
}

pub const PRIORITIES: [(&str, u32); 6] = [("Realtime", 0x100), ("High", 0x80), ("Above normal", 0x8000), ("Normal", 0x20), ("Below normal", 0x4000), ("Low", 0x40)];

/// The process as it is now, if it is still the one. What a face says is not read.
pub fn find(key: Key) -> Option<Proc> {
    Sampler::default().sample(&Windows::default()).into_iter().find(|p| p.key() == key)
}

pub fn find_pid(pid: u32) -> Option<Proc> {
    Sampler::default().sample(&Windows::default()).into_iter().find(|p| p.pid == pid)
}

/// Its handle to change it with, never for what Windows stands on.
fn change(p: &Proc) -> Result<Handle, &'static str> {
    if never(p.pid, &p.known) {
        return Err(NEEDED);
    }
    same(p.key(), PROCESS_SET_INFORMATION)
}

pub fn priority(key: Key) -> Option<u32> {
    let h = same(key, PROCESS_QUERY_LIMITED_INFORMATION).ok()?;
    // SAFETY: a query of the process of our handle.
    Some(unsafe { GetPriorityClass(h.0) }).filter(|c| *c != 0)
}

pub fn set_priority(p: &Proc, class: u32) -> Result<(), &'static str> {
    let h = change(p)?;
    // SAFETY: a class for the process of our handle.
    unsafe {
        SetPriorityClass(h.0, PROCESS_CREATION_FLAGS(class)).map_err(|_| NEEDS_ADMIN)?;
        // Without the right for it Windows gives High and says nothing.
        if class == PRIORITIES[0].1 && GetPriorityClass(h.0) != class {
            return Err(NEEDS_ADMIN);
        }
    }
    Ok(())
}

/// Which processors it may use, and which there are. Of the first 64.
pub fn affinity(key: Key) -> Option<(u64, u64)> {
    let h = same(key, PROCESS_QUERY_LIMITED_INFORMATION).ok()?;
    let (mut own, mut system) = (0, 0);
    // SAFETY: two masks into locals.
    unsafe { GetProcessAffinityMask(h.0, &mut own, &mut system) }.ok()?;
    Some((own as u64, system as u64))
}

pub fn set_affinity(p: &Proc, mask: u64) -> Result<(), &'static str> {
    let h = change(p)?;
    // SAFETY: a mask for the process of our handle.
    unsafe { SetProcessAffinityMask(h.0, mask as usize) }.map_err(|e| if e.code() == ERROR_ACCESS_DENIED.to_hresult() { NEEDS_ADMIN } else { "It could not be changed." })
}

#[cfg(test)]
pub mod tests {
    use super::*;

    pub fn made(pid: u32, parent: u32, exe: &str, window: bool, cpu: f32, mem: u64) -> Proc {
        let known = Arc::new(Known::of(exe, &format!(r"C:\Apps\{exe}")));
        Proc { parent, cpu, mem, window, ..Proc::made((pid, i64::from(pid)), known) }
    }

    #[test]
    fn children_stand_under_their_app_with_their_sums() {
        let all = [
            made(10, 1, "explorer.exe", true, 1.0, 10),
            made(20, 10, "chrome.exe", true, 2.0, 100),
            made(30, 20, "chrome.exe", false, 3.0, 200),
            made(40, 30, "crashpad.exe", false, 1.0, 5),
            made(50, 10, "helper.exe", false, 0.5, 7),
            made(60, 20, "notepad.exe", true, 0.0, 9),
        ];
        let g = groups(&all);
        let of = |exe: &str| g.iter().find(|g| g.root(&all).known.exe == exe).unwrap();
        assert_eq!(of("chrome.exe").members.len(), 3);
        assert_eq!((of("chrome.exe").cpu, of("chrome.exe").mem, of("chrome.exe").app), (6.0, 305, true));
        assert_eq!(of("explorer.exe").members.len(), 1, "what Windows' own shell started is its own");
        assert!(!of("helper.exe").app);
        assert_eq!(of("notepad.exe").members.len(), 1, "another app with a window");
    }

    #[test]
    fn a_pid_given_anew_is_no_parent() {
        let mut late = made(5, 1, "a.exe", true, 0.0, 0);
        late.born = 100;
        let child = made(20, 5, "a.exe", false, 0.0, 0);
        assert_eq!(groups(&[late, child]).len(), 2);
    }

    #[test]
    fn sorted_with_apps_first_and_held_still() {
        let all = [made(10, 0, "b.exe", true, 1.0, 30), made(20, 0, "a.exe", true, 5.0, 10), made(30, 0, "c.exe", false, 90.0, 99)];
        let names = |g: &[Group]| g.iter().map(|g| g.root(&all).known.name()).collect::<Vec<_>>().join("");
        let mut g = groups(&all);
        sort(&mut g, &all, By::Cpu, true);
        assert_eq!(names(&g), "abc");
        let order: Vec<Key> = g.iter().map(|g| g.root(&all).key()).collect();
        sort(&mut g, &all, By::Memory, true);
        assert_eq!(names(&g), "bac");
        hold(&mut g, &all, &order);
        assert_eq!(names(&g), "abc");
        sort(&mut g, &all, By::Name, true);
        assert_eq!(names(&g), "abc");
        sort(&mut g, &all, By::Name, false);
        assert_eq!(names(&g), "bac");
        assert!(matches(&all[0], "B") && matches(&all[0], "10") && !matches(&all[0], "zz"));
    }

    #[test]
    fn windows_is_never_ended() {
        let mut p = made(700, 1, "lsass.exe", false, 0.0, 0);
        let known = Known::of;
        let windows = windows_folder();
        for exe in ["csrss.exe", "WinInit.exe", "winlogon.exe", "services.exe", "lsass.exe", "smss.exe", "System"] {
            assert!(never(700, &known(exe, "")), "{exe}");
            assert!(never(700, &known(exe, &format!(r"{windows}\system32\{exe}"))), "{exe}");
        }
        assert!(never(4, &known("x.exe", r"C:\x.exe")));
        assert!(!never(700, &known("services.exe", r"C:\Apps\services.exe")));
        p.known = Arc::new(known("lsass.exe", ""));
        assert_eq!(end(&p), Err(NEEDED));
        assert_eq!(save_power(&p, true), Err(NEEDED));
    }

    #[test]
    fn meniscus_roles_and_own_icon_are_present() {
        assert_eq!(role_from_cmdline("Meniscus.exe --dock"), "Meniscus (dock)");
        assert_eq!(role_from_cmdline("Meniscus.exe --index"), "Search index");
        assert_eq!(role_from_cmdline("Meniscus.exe --files"), "Files (ready)");
        assert_eq!(role_from_cmdline("Meniscus.exe --stay"), "Watchdog");
        assert_eq!(role_from_cmdline("Meniscus.exe --tasks"), "Task Manager");
        assert_eq!(role_from_cmdline("Meniscus.exe --other"), "Meniscus");
        assert_eq!(role_of_class("meniscus.Note"), Some("Meniscus Notes"));
        assert_eq!(role_of_class("meniscus.Glass"), None);
    }

    #[test]
    fn system_processes_get_matching_tiles() {
        assert_eq!(tile_for("System", ""), Tile::System);
        assert_eq!(tile_for("smss.exe", r"C:\Windows\System32\smss.exe"), Tile::System);
        assert_eq!(tile_for("lsass.exe", ""), Tile::Security);
        assert_eq!(tile_for("NgcIso.exe", ""), Tile::Security);
        assert_eq!(tile_for("audiodg.exe", ""), Tile::Sound);
        assert_eq!(tile_for("wlanext.exe", ""), Tile::Network);
        assert_eq!(tile_for("fontdrvhost.exe", ""), Tile::Fonts);
        assert_eq!(tile_for("dwm.exe", ""), Tile::Display);
        assert_eq!(tile_for("conhost.exe", ""), Tile::Console);
        assert_eq!(tile_for("helperservice.exe", ""), Tile::Driver);
        assert_eq!(tile_for("customapp.exe", r"C:\Apps\customapp.exe"), Tile::App);
    }

    #[test]
    fn a_tree_is_what_was_started() {
        let all = [made(10, 0, "a.exe", true, 0.0, 0), made(20, 10, "b.exe", false, 0.0, 0), made(30, 20, "c.exe", false, 0.0, 0), made(40, 0, "d.exe", false, 0.0, 0)];
        assert_eq!(tree(&all, 0), [0, 1, 2]);
    }

    /// Ends one of its own, and finds itself in the list.
    #[test]
    fn a_process_of_our_own_is_seen_and_ended() {
        use std::os::windows::process::CommandExt;
        const NO_WINDOW: u32 = 0x0800_0000;
        let mut child = std::process::Command::new("ping").args(["-n", "30", "127.0.0.1"]).stdout(std::process::Stdio::null()).creation_flags(NO_WINDOW).spawn().unwrap();
        let mut s = Sampler::default();
        let all = s.sample(&Windows::default());
        let me = all.iter().find(|p| p.pid == std::process::id()).unwrap();
        assert!(me.mem > 100_000 && me.known.path.to_lowercase().ends_with(".exe"));
        let p = all.iter().find(|p| p.pid == child.id()).unwrap().clone();
        assert_eq!((p.parent, p.known.exe.to_lowercase()), (std::process::id(), "ping.exe".into()));
        let mut other = p.clone();
        other.born += 1;
        assert_eq!(end(&other), Ok(()));
        assert!(child.try_wait().unwrap().is_none(), "the pid of another is left alone");
        assert!(!saves(p.key()));
        save_power(&p, true).unwrap();
        assert!(saves(p.key()));
        save_power(&p, false).unwrap();
        assert!(!saves(p.key()));
        assert_eq!((p.status(), p.threads > 0, p.handles > 0), ("Running", true, true));
        users(std::slice::from_ref(&p));
        assert!(p.known.user.get().unwrap().eq_ignore_ascii_case(&std::env::var("USERNAME").unwrap()));
        set_priority(&p, 0x40).unwrap();
        assert_eq!(priority(p.key()), Some(0x40));
        let (_, system) = affinity(p.key()).unwrap();
        set_affinity(&p, system & 1).unwrap();
        assert_eq!(affinity(p.key()).unwrap().0, system & 1);
        end(&p).unwrap();
        assert!(!child.wait().unwrap().success());
        assert_eq!(end(&p), Ok(()), "one that is gone is no failure");
    }

    #[test]
    fn a_sample_is_quick() {
        use windows::Win32::System::Threading::{GetCurrentThread, GetThreadTimes};
        let mut s = Sampler::default();
        let none = Windows::default();
        let first = Instant::now();
        let n = s.sample(&none).len();
        let met = first.elapsed();
        // SAFETY: COM of this test's thread, for the icons.
        let _ = unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_APARTMENTTHREADED) };
        s.faces();
        let named = first.elapsed() - met;
        let cpu = || {
            let (mut born, mut left, mut kernel, mut user) = Default::default();
            // SAFETY: four times of this thread into locals.
            unsafe { GetThreadTimes(GetCurrentThread(), &mut born, &mut left, &mut kernel, &mut user) }.unwrap();
            let of = |t: FILETIME| i64::from(t.dwHighDateTime) << 32 | i64::from(t.dwLowDateTime);
            (of(kernel) + of(user)) as f64 / 1e4
        };
        // The best of three goes: what the other tests take of the processor meanwhile is not its own cost.
        const ROUNDS: u32 = 100;
        let mut each = f64::MAX;
        let mut wall = Instant::now();
        for _ in 0..3 {
            wall = Instant::now();
            let from = cpu();
            for _ in 0..ROUNDS {
                std::hint::black_box(groups(&s.sample(&none)));
            }
            each = each.min((cpu() - from) / f64::from(ROUNDS));
        }
        println!("{n} processes: first sample {met:?}, names and icons after it {named:?}, then {each:.3} ms CPU, {:?} wall, with grouping", wall.elapsed() / ROUNDS);
        assert!(each < 3.0, "{each}");
    }
}

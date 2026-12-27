//! The services of Windows: what they are and are doing, and starting and stopping them.

use super::procs::{self, NEEDS_ADMIN, Proc};
use std::collections::HashMap;
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{ERROR_ACCESS_DENIED, ERROR_MORE_DATA, ERROR_SERVICE_ALREADY_RUNNING, ERROR_SERVICE_NOT_ACTIVE};
use windows::Win32::System::Services::*;
use windows_core::{HSTRING, PCWSTR, PWSTR};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Verb {
    Start,
    Stop,
    Restart,
}

impl Verb {
    pub fn word(self) -> &'static str {
        match self {
            Verb::Start => "start",
            Verb::Stop => "stop",
            Verb::Restart => "restart",
        }
    }

    pub fn of(s: &str) -> Option<Self> {
        [Verb::Start, Verb::Stop, Verb::Restart].into_iter().find(|v| v.word() == s)
    }
}

/// A name a service can have.
pub fn valid(name: &str) -> Option<String> {
    (!name.is_empty() && name.len() <= 256 && !name.contains(['\\', '/', '"']) && !name.chars().any(char::is_control)).then(|| name.to_string())
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Service {
    pub name: String,
    pub title: String,
    pub about: String,
    pub state: &'static str,
    pub start: &'static str,
    pub pid: u32,
}

impl Service {
    pub fn running(&self) -> bool {
        self.state == "Running"
    }
}

struct Sc(SC_HANDLE);

impl Drop for Sc {
    fn drop(&mut self) {
        // SAFETY: a handle of our own.
        let _ = unsafe { CloseServiceHandle(self.0) };
    }
}

fn manager(rights: u32) -> Option<Sc> {
    // SAFETY: the handle is owned by what is returned.
    unsafe { OpenSCManagerW(None, None, rights).ok().map(Sc) }
}

fn open(m: &Sc, name: &str, rights: u32) -> Result<Sc, &'static str> {
    // SAFETY: as above.
    unsafe { OpenServiceW(m.0, &HSTRING::from(name), rights) }.map(Sc).map_err(|e| why(&e))
}

fn why(e: &windows_core::Error) -> &'static str {
    if e.code() == ERROR_ACCESS_DENIED.to_hresult() { NEEDS_ADMIN } else { "It could not be done." }
}

fn state(s: SERVICE_STATUS_CURRENT_STATE) -> &'static str {
    match s {
        SERVICE_RUNNING => "Running",
        SERVICE_STOPPED => "Stopped",
        SERVICE_PAUSED => "Paused",
        SERVICE_START_PENDING => "Starting",
        SERVICE_STOP_PENDING => "Stopping",
        _ => "Changing",
    }
}

/// # Safety
/// `p` is null or points to a string that ends in 0.
unsafe fn text(p: PWSTR) -> String {
    // SAFETY: as the caller says.
    if p.is_null() { String::new() } else { unsafe { p.to_string() }.unwrap_or_default() }
}

/// What does not change while the page is open, by name.
#[derive(Default)]
pub struct Reader {
    said: HashMap<String, (String, &'static str)>,
}

impl Reader {
    pub fn read(&mut self) -> Vec<Service> {
        let Some(m) = manager(SC_MANAGER_CONNECT | SC_MANAGER_ENUMERATE_SERVICE) else { return Vec::new() };
        let mut buf = vec![0u64; 32 * 1024];
        let mut out = Vec::new();
        let mut next = 0;
        loop {
            let (mut needed, mut count) = (0, 0);
            // SAFETY: the buffer is as long as told, and aligned for what Windows puts there.
            let (r, rows) = unsafe {
                let bytes = std::slice::from_raw_parts_mut(buf.as_mut_ptr().cast::<u8>(), buf.len() * 8);
                let r = EnumServicesStatusExW(m.0, SC_ENUM_PROCESS_INFO, SERVICE_WIN32, SERVICE_STATE_ALL, Some(bytes), &mut needed, &mut count, Some(&mut next), PCWSTR::null());
                (r, std::slice::from_raw_parts(buf.as_ptr().cast::<ENUM_SERVICE_STATUS_PROCESSW>(), count as usize))
            };
            for row in rows {
                // SAFETY: the names lie in the same buffer.
                let (name, title) = unsafe { (text(row.lpServiceName), text(row.lpDisplayName)) };
                let (about, start) = self.said.entry(name.clone()).or_insert_with(|| said(&m, &name)).clone();
                let s = row.ServiceStatusProcess;
                out.push(Service { name, title, about, state: state(s.dwCurrentState), start, pid: s.dwProcessId });
            }
            if !r.is_err_and(|e| e.code() == ERROR_MORE_DATA.to_hresult()) {
                break;
            }
        }
        out.sort_by_cached_key(|s| s.title.to_lowercase());
        out
    }
}

/// Its description and how it starts.
fn said(m: &Sc, name: &str) -> (String, &'static str) {
    let Ok(s) = open(m, name, SERVICE_QUERY_CONFIG) else { return (String::new(), "") };
    let mut buf = vec![0u64; 2048];
    let mut needed = 0;
    // SAFETY: buffers as long as told, aligned for the structs Windows puts there.
    unsafe {
        // Windows takes no more than 8 KB here.
        let len = 8192;
        let start = QueryServiceConfigW(s.0, Some(buf.as_mut_ptr().cast()), len, &mut needed).ok().map(|()| (*buf.as_ptr().cast::<QUERY_SERVICE_CONFIGW>()).dwStartType);
        let start = match start {
            Some(SERVICE_AUTO_START) => "Automatic",
            Some(SERVICE_DEMAND_START) => "When needed",
            Some(SERVICE_DISABLED) => "Disabled",
            Some(SERVICE_BOOT_START | SERVICE_SYSTEM_START) => "With Windows",
            _ => "",
        };
        let bytes = std::slice::from_raw_parts_mut(buf.as_mut_ptr().cast::<u8>(), len as usize);
        let about = QueryServiceConfig2W(s.0, SERVICE_CONFIG_DESCRIPTION, Some(bytes), &mut needed).ok().map(|()| text((*buf.as_ptr().cast::<SERVICE_DESCRIPTIONW>()).lpDescription));
        (about.unwrap_or_default(), start)
    }
}

/// The running services that stop with this one, by the names shown. None where Windows does not
/// tell without rights.
pub fn dependents(name: &str) -> Option<Vec<String>> {
    let m = manager(SC_MANAGER_CONNECT)?;
    let s = open(&m, name, SERVICE_ENUMERATE_DEPENDENTS).ok()?;
    let mut buf = vec![0u64; 8 * 1024];
    let (mut needed, mut count) = (0, 0);
    // SAFETY: the buffer is as long as told and aligned; the names lie in it.
    unsafe {
        let r = EnumDependentServicesW(s.0, SERVICE_ACTIVE, Some(buf.as_mut_ptr().cast()), (buf.len() * 8) as u32, &mut needed, &mut count);
        if r.is_err() {
            return None;
        }
        Some(std::slice::from_raw_parts(buf.as_ptr().cast::<ENUM_SERVICE_STATUSW>(), count as usize).iter().map(|d| text(d.lpDisplayName)).collect())
    }
}

/// One whose process Windows stands on is left alone.
pub fn refused_host(host: Option<&Proc>) -> Result<(), &'static str> {
    if host.is_some_and(|p| procs::never(p.pid, &p.known)) { Err(procs::NEEDED) } else { Ok(()) }
}

fn status(s: &Sc) -> Option<SERVICE_STATUS_PROCESS> {
    let mut out = SERVICE_STATUS_PROCESS::default();
    let mut needed = 0;
    // SAFETY: the struct and its size.
    unsafe {
        let bytes = std::slice::from_raw_parts_mut((&raw mut out).cast::<u8>(), size_of_val(&out));
        QueryServiceStatusEx(s.0, SC_STATUS_PROCESS_INFO, Some(bytes), &mut needed).ok()?;
    }
    Some(out)
}

/// Waits, not for ever, until it is as wanted.
fn until(s: &Sc, want: SERVICE_STATUS_CURRENT_STATE) -> Result<(), &'static str> {
    let from = Instant::now();
    while status(s).is_none_or(|x| x.dwCurrentState != want) {
        if from.elapsed() > Duration::from_secs(30) {
            return Err("It takes too long.");
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    Ok(())
}

fn stop(m: &Sc, name: &str) -> Result<(), &'static str> {
    let s = open(m, name, SERVICE_STOP | SERVICE_QUERY_STATUS)?;
    let host = status(&s).filter(|x| x.dwProcessId != 0).and_then(|x| procs::find_pid(x.dwProcessId));
    refused_host(host.as_ref())?;
    let mut out = SERVICE_STATUS::default();
    // SAFETY: a control without input.
    match unsafe { ControlService(s.0, SERVICE_CONTROL_STOP, &mut out) } {
        Err(e) if e.code() != ERROR_SERVICE_NOT_ACTIVE.to_hresult() => Err(why(&e)),
        _ => until(&s, SERVICE_STOPPED),
    }
}

fn start(m: &Sc, name: &str) -> Result<(), &'static str> {
    let s = open(m, name, SERVICE_START | SERVICE_QUERY_STATUS)?;
    // SAFETY: a start without arguments.
    match unsafe { StartServiceW(s.0, None) } {
        Err(e) if e.code() != ERROR_SERVICE_ALREADY_RUNNING.to_hresult() => Err(why(&e)),
        _ => Ok(()),
    }
}

/// Stops it, with those that need it first.
fn stop_all(m: &Sc, name: &str) -> Result<Vec<String>, &'static str> {
    let Ok(s) = open(m, name, SERVICE_ENUMERATE_DEPENDENTS) else { return stop(m, name).map(|()| Vec::new()) };
    let mut buf = vec![0u64; 8 * 1024];
    let (mut needed, mut count) = (0, 0);
    // SAFETY: as in `dependents`.
    let needs: Vec<String> = unsafe {
        match EnumDependentServicesW(s.0, SERVICE_ACTIVE, Some(buf.as_mut_ptr().cast()), (buf.len() * 8) as u32, &mut needed, &mut count) {
            Ok(()) => std::slice::from_raw_parts(buf.as_ptr().cast::<ENUM_SERVICE_STATUSW>(), count as usize).iter().map(|d| text(d.lpServiceName)).collect(),
            Err(_) => Vec::new(),
        }
    };
    for d in &needs {
        stop(m, d)?;
    }
    stop(m, name)?;
    Ok(needs)
}

/// How a service starts, as Windows counts it: 2 by itself, 3 when needed, 4 never. None where there is no such service.
pub fn starts_as(name: &str) -> Option<u32> {
    let s = open(&manager(SC_MANAGER_CONNECT)?, name, SERVICE_QUERY_CONFIG).ok()?;
    let (mut buf, mut needed) = (vec![0u64; 1024], 0);
    // SAFETY: a buffer as long as told and aligned for the struct Windows puts there.
    unsafe {
        QueryServiceConfigW(s.0, Some(buf.as_mut_ptr().cast()), 8192, &mut needed).ok()?;
        Some((*buf.as_ptr().cast::<QUERY_SERVICE_CONFIGW>()).dwStartType.0)
    }
}

/// Has it start so from now on. One that never starts stops too, where it can: otherwise it is gone after a restart.
pub fn starts_so(name: &str, how: u32) -> bool {
    let Some(m) = manager(SC_MANAGER_CONNECT) else { return false };
    let Ok(s) = open(&m, name, SERVICE_CHANGE_CONFIG) else { return false };
    let (same, none) = (SERVICE_NO_CHANGE, PCWSTR::null());
    // SAFETY: nothing but the start type changes.
    let done = unsafe { ChangeServiceConfigW(s.0, ENUM_SERVICE_TYPE(same), SERVICE_START_TYPE(how), SERVICE_ERROR(same), none, none, None, none, none, none, none) }.is_ok();
    if done && how == SERVICE_DISABLED.0 {
        let _ = stop(&m, name);
    }
    if done && how == SERVICE_AUTO_START.0 {
        let _ = start(&m, name);
    }
    done
}

pub fn act(verb: Verb, name: &str) -> Result<(), &'static str> {
    let m = manager(SC_MANAGER_CONNECT).ok_or(NEEDS_ADMIN)?;
    match verb {
        Verb::Start => start(&m, name),
        Verb::Stop => stop_all(&m, name).map(drop),
        Verb::Restart => {
            // What was stopped with it starts again with it.
            let needed = stop_all(&m, name)?;
            start(&m, name)?;
            needed.iter().rev().try_for_each(|d| start(&m, d))
        }
    }
}

/// The names of the services this process runs.
pub fn of_pid(pid: u32) -> Vec<String> {
    let Some(m) = manager(SC_MANAGER_ENUMERATE_SERVICE) else { return Vec::new() };
    let mut buf = vec![0u64; 32 * 1024];
    let (mut needed, mut count, mut next) = (0, 0, 0);
    // SAFETY: the buffer is as long as told and aligned; the names lie in it.
    unsafe {
        let bytes = std::slice::from_raw_parts_mut(buf.as_mut_ptr().cast::<u8>(), buf.len() * 8);
        let _ = EnumServicesStatusExW(m.0, SC_ENUM_PROCESS_INFO, SERVICE_WIN32, SERVICE_ACTIVE, Some(bytes), &mut needed, &mut count, Some(&mut next), PCWSTR::null());
        let rows = std::slice::from_raw_parts(buf.as_ptr().cast::<ENUM_SERVICE_STATUS_PROCESSW>(), count as usize);
        rows.iter().filter(|r| r.ServiceStatusProcess.dwProcessId == pid).map(|r| text(r.lpServiceName)).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Reads this PC's services: nothing is started or stopped.
    #[test]
    fn the_services_are_read() {
        let mut r = Reader::default();
        let from = Instant::now();
        let all = r.read();
        let first = from.elapsed();
        let from = Instant::now();
        let again = r.read();
        println!("{} services: first {first:?}, then {:?}", all.len(), from.elapsed());
        assert!(all.len() > 50 && again.len() >= all.len() - 5);
        assert!(all.iter().any(|s| s.running() && s.pid > 0 && !s.start.is_empty()));
        assert!(all.iter().any(|s| dependents(&s.name).is_some_and(|d| !d.is_empty())));
    }

    #[test]
    fn names_and_verbs() {
        assert!(valid("Spooler").is_some() && valid("").is_none() && valid(r"a\b").is_none() && valid("a\"b").is_none());
        assert_eq!((Verb::of("stop"), Verb::of("Stop")), (Some(Verb::Stop), None));
    }
}

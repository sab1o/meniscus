//! What currencies are worth, for the search: one list of all of them, fetched whole, so nothing of what is
//! typed leaves the PC. It comes only once a line names a currency, at most once a day, and is kept.
//! The list is that of exchangerate-api.com, free with their name shown, which the settings do.

use start::money;
use start::units::Answer;
use std::collections::HashMap;
use std::sync::Mutex;
use std::sync::atomic::{AtomicIsize, Ordering::Relaxed};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::Networking::WinHttp::*;
use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_APP};
use windows_core::{PCWSTR, w};

/// To the window given to `tell`: rates came.
pub const WM_RATES: u32 = WM_APP + 54;
const DAY: u64 = 86_400;

#[derive(Debug, Default)]
struct Rates {
    /// How many of each one US dollar is.
    each: HashMap<String, f64>,
    /// When they were made, and when there are new ones, in seconds since 1970.
    made: u64,
    next: u64,
}

struct Known {
    rates: Rates,
    /// The kept ones were read.
    read: bool,
    asked: Option<Instant>,
}

static KNOWN: Mutex<Option<Known>> = Mutex::new(None);
/// Without a window that wants them, as in tests, nothing is fetched.
static TO: AtomicIsize = AtomicIsize::new(0);

pub fn tell(to: HWND) {
    TO.store(to.0 as isize, Relaxed);
}

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

fn parse(text: &str) -> Option<Rates> {
    let all: serde_json::Value = serde_json::from_str(text).ok()?;
    if all["result"] != "success" || all["base_code"] != "USD" {
        return None;
    }
    let each: HashMap<_, _> = all["rates"].as_object()?.iter().filter_map(|(k, v)| Some((k.clone(), v.as_f64().filter(|r| r.is_finite() && *r > 0.0)?))).collect();
    let time = |name: &str| all[name].as_u64().unwrap_or(0);
    let made = time("time_last_update_unix");
    // Whatever it says, not more than once in half a day, nor less than every other day.
    let next = time("time_next_update_unix").clamp(made + DAY / 2, made + 2 * DAY);
    (each.len() > 1).then_some(Rates { each, made, next })
}

/// The answer to a line that asks for one currency in another. With no rates yet, they are fetched and the
/// window is told.
pub fn answer(q: &str) -> Option<Answer> {
    if !money::begun(q) {
        return None;
    }
    let mut slot = KNOWN.lock().ok()?;
    let known = slot.get_or_insert(Known { rates: Rates::default(), read: false, asked: None });
    let to = TO.load(Relaxed);
    if to != 0 {
        if !std::mem::replace(&mut known.read, true)
            && let Some(kept) = crate::boot::file("rates.json").and_then(|f| parse(&std::fs::read_to_string(f).ok()?))
        {
            known.rates = kept;
        }
        // One that failed is tried again, but not with every letter.
        if now() >= known.rates.next && known.asked.is_none_or(|t| t.elapsed() > Duration::from_secs(30)) {
            known.asked = Some(Instant::now());
            fetch(to);
        }
    }
    let mut a = money::answer(q, |c| known.rates.each.get(c).copied())?;
    let days = now().saturating_sub(known.rates.made) / DAY;
    if days > 3 {
        a.to = format!("{}, rate from {days} days ago", a.to);
    }
    Some(a)
}

fn fetch(to: isize) {
    let _ = std::thread::Builder::new().name("rates".into()).spawn(move || {
        let Some(text) = get(w!("open.er-api.com"), w!("/v6/latest/USD")) else { return };
        let Some(rates) = parse(&text) else { return };
        if let Some(at) = crate::boot::file("rates.json") {
            let _ = std::fs::write(at, &text);
        }
        if let Ok(mut slot) = KNOWN.lock()
            && let Some(known) = slot.as_mut()
        {
            known.rates = rates;
        }
        // SAFETY: a post without pointers.
        let _ = unsafe { PostMessageW(Some(HWND(to as _)), WM_RATES, WPARAM(0), LPARAM(0)) };
    });
}

/// Closed when dropped.
struct Handle(*mut core::ffi::c_void);

impl Handle {
    fn new(h: *mut core::ffi::c_void) -> Option<Self> {
        (!h.is_null()).then_some(Self(h))
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: a handle of ours, closed once.
        let _ = unsafe { WinHttpCloseHandle(self.0) };
    }
}

/// A small page over https.
fn get(host: PCWSTR, path: PCWSTR) -> Option<String> {
    // SAFETY: handles that live as long as what is made from them; buffers of the lengths told.
    unsafe {
        let session = Handle::new(WinHttpOpen(w!("Meniscus"), WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, PCWSTR::null(), PCWSTR::null(), 0))?;
        WinHttpSetTimeouts(session.0, 5000, 5000, 5000, 8000).ok()?;
        let server = Handle::new(WinHttpConnect(session.0, host, INTERNET_DEFAULT_HTTPS_PORT, 0))?;
        let request = Handle::new(WinHttpOpenRequest(server.0, w!("GET"), path, PCWSTR::null(), PCWSTR::null(), std::ptr::null(), WINHTTP_FLAG_SECURE))?;
        WinHttpSendRequest(request.0, None, None, 0, 0, 0).ok()?;
        WinHttpReceiveResponse(request.0, std::ptr::null_mut()).ok()?;
        let mut all = Vec::new();
        let mut part = [0u8; 8192];
        loop {
            let mut n = 0;
            WinHttpReadData(request.0, part.as_mut_ptr().cast(), part.len() as u32, &mut n).ok()?;
            if n == 0 {
                break;
            }
            all.extend_from_slice(&part[..n as usize]);
            if all.len() > 100_000 {
                return None;
            }
        }
        String::from_utf8(all).ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_came_is_read() {
        let r = parse(r#"{"result":"success","time_last_update_unix":1000000,"time_next_update_unix":1086400,"base_code":"USD","rates":{"USD":1,"CAD":1.4,"BAD":0,"ODD":"x"}}"#).unwrap();
        assert_eq!((r.each.len(), r.each["CAD"], r.made, r.next), (2, 1.4, 1_000_000, 1_086_400));
        for bad in ["", "<html>", "{}", r#"{"result":"error"}"#, r#"{"result":"success","base_code":"EUR","rates":{"USD":1,"CAD":1.4}}"#, r#"{"result":"success","base_code":"USD","rates":{}}"#] {
            assert!(parse(bad).is_none(), "{bad}");
        }
        // A list that says nothing of the next one is not fetched over and over.
        let r = parse(r#"{"result":"success","time_last_update_unix":1000000,"base_code":"USD","rates":{"USD":1,"CAD":1.4}}"#).unwrap();
        assert_eq!(r.next, 1_000_000 + DAY / 2);
    }

    #[test]
    fn without_a_window_nothing_is_fetched() {
        assert_eq!(answer("29 usd to cad"), None);
        assert!(KNOWN.lock().unwrap().as_ref().is_some_and(|k| k.asked.is_none() && !k.read));
    }

    /// Asks the real list.
    #[test]
    #[ignore = "needs the internet"]
    fn the_real_list() {
        let t = Instant::now();
        let r = parse(&get(w!("open.er-api.com"), w!("/v6/latest/USD")).unwrap()).unwrap();
        println!("{} currencies after {} ms", r.each.len(), t.elapsed().as_millis());
        for q in ["$29 to cad", "€50 to yen", "$100usd to cad", "1.5k gbp in euros"] {
            println!("{q}: {:?}", money::answer(q, |c| r.each.get(c).copied()).unwrap());
        }
        assert!(r.each.len() > 100);
        // Every one we know a name for has a rate.
        assert_eq!(money::codes().filter(|c| !r.each.contains_key(*c)).collect::<Vec<_>>(), [""; 0]);
    }
}

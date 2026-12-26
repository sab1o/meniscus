//! Fetches the files of a release from GitHub, over https alone.

use super::Wrong;
use std::time::{Duration, Instant};
use windows::Win32::Networking::WinHttp::*;
use windows_core::{HSTRING, PCWSTR, Result, w};

/// Whatever drips in slower than this is given up.
const LONGEST: Duration = Duration::from_secs(20 * 60);

/// Where the files of the newest release are.
pub struct Place {
    host: String,
    folder: String,
    /// A server of a test on this PC, by plain http. There is no way to ask for that outside of tests.
    #[cfg(test)]
    port: Option<u16>,
}

impl Place {
    /// `source`: owner and repository. None where it is not that.
    pub fn of(source: &str) -> Option<Self> {
        let (owner, repo) = source.trim().split_once('/')?;
        let plain = |s: &str| !s.is_empty() && !s.starts_with('.') && s.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b));
        (plain(owner) && plain(repo)).then(|| Self {
            host: "github.com".into(),
            folder: format!("/{owner}/{repo}/releases/latest/download/"),
            #[cfg(test)]
            port: None,
        })
    }

    #[cfg(test)]
    pub fn local(port: u16) -> Self {
        Self { host: "127.0.0.1".into(), folder: "/".into(), port: Some(port) }
    }

    fn port(&self) -> (u16, WINHTTP_OPEN_REQUEST_FLAGS) {
        #[cfg(test)]
        if let Some(port) = self.port {
            return (port, WINHTTP_OPEN_REQUEST_FLAGS(0));
        }
        (INTERNET_DEFAULT_HTTPS_PORT, WINHTTP_FLAG_SECURE)
    }
}

/// Closed when dropped.
struct Handle(*mut core::ffi::c_void);

impl Handle {
    fn new(h: *mut core::ffi::c_void) -> Result<Self> {
        if h.is_null() { Err(windows_core::Error::from_thread()) } else { Ok(Self(h)) }
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: a handle of ours, closed once.
        let _ = unsafe { WinHttpCloseHandle(self.0) };
    }
}

/// Gives what the file `name` holds to `take`, part by part, until that says no.
pub fn get(place: &Place, name: &str, take: &mut dyn FnMut(&[u8]) -> std::result::Result<(), Wrong>) -> std::result::Result<(), Wrong> {
    let (port, secure) = place.port();
    let offline = |_| Wrong::Offline;
    let began = Instant::now();
    // SAFETY: handles that live as long as what is made from them; buffers of the lengths told.
    unsafe {
        let session = Handle::new(WinHttpOpen(w!("Meniscus"), WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, PCWSTR::null(), PCWSTR::null(), 0)).map_err(offline)?;
        let option = |h: &Handle, what: u32, to: u32| WinHttpSetOption(Some(h.0), what, Some(&to.to_ne_bytes()));
        // Windows 10 does not know the newer of the two.
        if secure.0 != 0 && option(&session, WINHTTP_OPTION_SECURE_PROTOCOLS, WINHTTP_FLAG_SECURE_PROTOCOL_TLS1_2 | WINHTTP_FLAG_SECURE_PROTOCOL_TLS1_3).is_err() {
            option(&session, WINHTTP_OPTION_SECURE_PROTOCOLS, WINHTTP_FLAG_SECURE_PROTOCOL_TLS1_2).map_err(offline)?;
        }
        WinHttpSetTimeouts(session.0, 8000, 8000, 10_000, 20_000).map_err(offline)?;
        let server = Handle::new(WinHttpConnect(session.0, &HSTRING::from(&place.host), port, 0)).map_err(offline)?;
        let path = HSTRING::from(format!("{}{name}", place.folder));
        let request = Handle::new(WinHttpOpenRequest(server.0, w!("GET"), &path, PCWSTR::null(), PCWSTR::null(), std::ptr::null(), secure)).map_err(offline)?;
        option(&request, WINHTTP_OPTION_DISABLE_FEATURE, WINHTTP_DISABLE_COOKIES).map_err(offline)?;
        // GitHub sends on to where its files lie: never to a place without https.
        option(&request, WINHTTP_OPTION_REDIRECT_POLICY, WINHTTP_OPTION_REDIRECT_POLICY_DISALLOW_HTTPS_TO_HTTP).map_err(offline)?;
        WinHttpSendRequest(request.0, None, None, 0, 0, 0).map_err(offline)?;
        WinHttpReceiveResponse(request.0, std::ptr::null_mut()).map_err(offline)?;
        let (mut status, mut len) = (0u32, 4u32);
        WinHttpQueryHeaders(request.0, WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER, PCWSTR::null(), Some((&raw mut status).cast()), &mut len, std::ptr::null_mut()).map_err(offline)?;
        if status != 200 || (secure.0 != 0 && !came_by_https(&request)) {
            return Err(Wrong::Server);
        }
        let mut part = vec![0u8; 1 << 16];
        loop {
            let mut n = 0;
            WinHttpReadData(request.0, part.as_mut_ptr().cast(), part.len() as u32, &mut n).map_err(offline)?;
            if n == 0 {
                return Ok(());
            }
            take(&part[..n as usize])?;
            if began.elapsed() > LONGEST {
                return Err(Wrong::Offline);
            }
        }
    }
}

/// Whether the place it came from in the end was one with https.
fn came_by_https(request: &Handle) -> bool {
    let mut url = [0u16; 4096];
    let mut len = size_of_val(&url) as u32;
    // SAFETY: into a buffer of the length told.
    let told = unsafe { WinHttpQueryOption(request.0, WINHTTP_OPTION_URL, Some(url.as_mut_ptr().cast()), &mut len) };
    told.is_ok() && String::from_utf16_lossy(&url[..8]).eq_ignore_ascii_case("https://")
}

/// A small file, whole. More than `most` bytes are none of ours.
pub fn small(place: &Place, name: &str, most: usize) -> std::result::Result<Vec<u8>, Wrong> {
    let mut all = Vec::new();
    get(place, name, &mut |part| {
        all.extend_from_slice(part);
        if all.len() > most { Err(Wrong::Server) } else { Ok(()) }
    })?;
    Ok(all)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_source_is_an_owner_and_a_repository() {
        let p = Place::of("some-one/a.repo_1\r\n").unwrap();
        assert_eq!((p.host.as_str(), p.folder.as_str()), ("github.com", "/some-one/a.repo_1/releases/latest/download/"));
        assert!(p.port() == (443, WINHTTP_FLAG_SECURE), "never without https");
        for bad in ["", "one", "one/", "/two", "one/two/three", "one/two?x", "http://one/two", "one/..", "one two/x", "one/two#"] {
            assert!(Place::of(bad).is_none(), "{bad}");
        }
    }

    /// The way that is used outside of tests, with a page the search asks for as well.
    #[test]
    #[ignore = "needs the internet"]
    fn over_https() {
        let at = |folder: &str| Place { host: "open.er-api.com".into(), folder: folder.into(), port: None };
        assert!(small(&at("/v6/latest/"), "USD", 100_000).unwrap().starts_with(b"{"));
        assert_eq!(small(&at("/v6/latest/"), "USD", 10), Err(Wrong::Server));
        assert_eq!(small(&at("/there-is-no/"), "such-page", 100_000), Err(Wrong::Server));
    }
}

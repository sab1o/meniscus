//! Who is signed in, from Windows' list of sessions, and signing them off.

use super::procs::NEEDS_ADMIN;
use windows::Win32::Foundation::ERROR_ACCESS_DENIED;
use windows::Win32::System::RemoteDesktop::*;
use windows_core::PWSTR;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Verb {
    Disconnect,
    SignOut,
}

impl Verb {
    pub fn word(self) -> &'static str {
        match self {
            Verb::Disconnect => "disconnect",
            Verb::SignOut => "signout",
        }
    }

    pub fn of(s: &str) -> Option<Self> {
        [Verb::Disconnect, Verb::SignOut].into_iter().find(|v| v.word() == s)
    }
}

#[derive(Clone, Debug)]
pub struct Session {
    pub id: u32,
    pub name: String,
    /// At the screen now, or signed in and away.
    pub active: bool,
}

pub fn list() -> Vec<Session> {
    let (mut all, mut count) = (std::ptr::null_mut(), 0);
    let mut out = Vec::new();
    // SAFETY: Windows makes the list and the names, which are read and freed.
    unsafe {
        if WTSEnumerateSessionsW(None, 0, 1, &mut all, &mut count).is_err() {
            return out;
        }
        for s in std::slice::from_raw_parts(all, count as usize) {
            let (mut name, mut len) = (PWSTR::null(), 0);
            if WTSQuerySessionInformationW(None, s.SessionId, WTSUserName, &mut name, &mut len).is_ok() {
                let who = name.to_string().unwrap_or_default();
                WTSFreeMemory(name.0.cast());
                if !who.is_empty() {
                    out.push(Session { id: s.SessionId, name: who, active: s.State == WTSActive });
                }
            }
        }
        WTSFreeMemory(all.cast());
    }
    out
}

pub fn act(verb: Verb, id: u32) -> Result<(), &'static str> {
    // Only one that is on the list.
    if !list().iter().any(|s| s.id == id) {
        return Err("Nobody is signed in there.");
    }
    // SAFETY: a session by its number; nothing is waited for.
    let done = unsafe {
        match verb {
            Verb::Disconnect => WTSDisconnectSession(None, id, false),
            Verb::SignOut => WTSLogoffSession(None, id, false),
        }
    };
    done.map_err(|e| if e.code() == ERROR_ACCESS_DENIED.to_hresult() { NEEDS_ADMIN } else { "It could not be done." })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Reads who is signed in: nobody is signed off.
    #[test]
    fn this_account_is_signed_in() {
        let me = std::env::var("USERNAME").unwrap();
        assert!(list().iter().any(|s| s.name.eq_ignore_ascii_case(&me)));
        assert!(act(Verb::SignOut, 0xFFFF_0000).is_err(), "no such session");
        assert_eq!((Verb::of("signout"), Verb::of("kill")), (Some(Verb::SignOut), None));
    }
}

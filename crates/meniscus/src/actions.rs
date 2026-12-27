//! Things the search can do at once: the radios, the colours, the session, the VPNs set up in
//! Windows.

use ui::Icon;
use windows::Win32::NetworkManagement::Rras::{RASCONNW, RASENTRYNAMEW, RasEnumConnectionsW, RasEnumEntriesW};
use windows_core::PCWSTR;

#[derive(Clone, Debug, PartialEq)]
pub enum Action {
    /// A VPN of Windows by name: connect it, or disconnect.
    Vpn(String, bool),
    /// Of [`crate::radios`]: which, and on or off.
    Radio(usize, bool),
    Theme(bool),
    Mute,
    Lock,
    Sleep,
    Restart,
    Off,
    EmptyBin,
    Snip,
}

impl Action {
    pub fn name(&self) -> String {
        match self {
            Self::Vpn(n, true) => format!("Connect {n}"),
            Self::Vpn(n, false) => format!("Disconnect {n}"),
            Self::Radio(i, on) => format!("Turn {} {}", ["Wi-Fi", "Bluetooth"][*i], if *on { "on" } else { "off" }),
            Self::Theme(true) => "Dark mode".into(),
            Self::Theme(false) => "Light mode".into(),
            Self::Mute => "Mute or unmute".into(),
            Self::Lock => "Lock".into(),
            Self::Sleep => "Sleep".into(),
            Self::Restart => "Restart".into(),
            Self::Off => "Shut down".into(),
            Self::EmptyBin => "Empty Recycle Bin".into(),
            Self::Snip => "Take a screenshot".into(),
        }
    }

    pub fn icon(&self) -> Icon {
        match self {
            Self::Vpn(..) => Icon::Globe,
            Self::Radio(0, _) => Icon::Wifi,
            Self::Radio(..) => Icon::Bluetooth,
            Self::Theme(true) => Icon::Moon,
            Self::Theme(false) => Icon::Sun,
            Self::Mute => Icon::Mute,
            Self::Lock => Icon::Person,
            Self::Sleep => Icon::Moon,
            Self::Restart => Icon::Refresh,
            Self::Off => Icon::Power,
            Self::EmptyBin => Icon::Trash,
            Self::Snip => Icon::Marquee,
        }
    }

    /// What it is remembered by.
    pub fn key(&self) -> String {
        format!("c:{}", self.name())
    }

    /// What one types for it.
    fn words(&self) -> Vec<String> {
        let fixed: &[&str] = match self {
            Self::Vpn(n, on) => {
                let n = n.to_lowercase();
                let verb = if *on { "connect" } else { "disconnect" };
                return vec![format!("{verb} vpn"), format!("{verb} {n}"), format!("vpn {n}"), "vpn".into()];
            }
            Self::Radio(0, true) => &["wifi on", "turn on wifi", "turn wifi on"],
            Self::Radio(0, false) => &["wifi off", "turn off wifi", "turn wifi off"],
            Self::Radio(_, true) => &["bluetooth on", "turn on bluetooth", "turn bluetooth on"],
            Self::Radio(_, false) => &["bluetooth off", "turn off bluetooth", "turn bluetooth off"],
            Self::Theme(true) => &["dark mode", "dark theme", "darkmode"],
            Self::Theme(false) => &["light mode", "light theme", "lightmode"],
            Self::Mute => &["mute", "unmute", "silence", "sound off"],
            Self::Lock => &["lock", "lock screen", "lock pc"],
            Self::Sleep => &["sleep"],
            Self::Restart => &["restart", "reboot"],
            Self::Off => &["shut down", "shutdown", "power off", "turn off pc"],
            Self::EmptyBin => &["empty recycle bin", "empty bin", "empty trash", "recycle bin empty"],
            Self::Snip => &["screenshot", "screen shot", "snip", "capture screen"],
        };
        // By its name in the language in use too.
        fixed.iter().map(|s| s.to_string()).chain((ui::say::now() != 0).then(|| ui::say::say(&self.name()).into_owned())).collect()
    }
}

/// As typed and as listed: without hyphens, one blank between words.
fn plain(q: &str) -> String {
    q.to_lowercase().replace('-', "").split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Whether what is typed may be about a VPN, which is when Windows is asked for them.
pub fn about_vpn(q: &str) -> bool {
    let q = plain(q);
    q.len() >= 3 && ["vpn", "connect", "disconnect"].iter().any(|w| w.starts_with(&q) || q.starts_with(w))
}

/// The actions that what is typed asks for, each with whether it was said whole.
pub fn matching(q: &str, vpns: &[(String, bool)]) -> Vec<(Action, bool)> {
    let q = plain(q);
    if q.len() < 3 {
        return Vec::new();
    }
    use Action::*;
    let fixed = [Radio(0, true), Radio(0, false), Radio(1, true), Radio(1, false), Theme(true), Theme(false), Mute, Lock, Sleep, Restart, Off, EmptyBin, Snip];
    // A VPN is offered what it is not yet.
    let vpn = vpns.iter().map(|(n, up)| Vpn(n.clone(), !up));
    vpn.chain(fixed)
        .filter_map(|a| {
            let words = a.words();
            let words: Vec<String> = words.iter().map(|w| plain(w)).collect();
            words.iter().any(|w| w.starts_with(&q)).then(|| {
                let whole = words.contains(&q);
                (a, whole)
            })
        })
        .collect()
}

fn name(wide: &[u16]) -> String {
    String::from_utf16_lossy(&wide[..wide.iter().position(|&c| c == 0).unwrap_or(wide.len())])
}

/// The connections of Windows' phone books, each with whether it is up.
pub fn vpns() -> Vec<(String, bool)> {
    let mut up = vec![RASCONNW { dwSize: size_of::<RASCONNW>() as u32, ..Default::default() }; 16];
    let (mut bytes, mut n) = ((size_of::<RASCONNW>() * up.len()) as u32, 0u32);
    // SAFETY: a buffer of the size that is said, its first element naming the structure's size.
    let ok = unsafe { RasEnumConnectionsW(Some(up.as_mut_ptr()), &mut bytes, &mut n) } == 0;
    up.truncate(if ok { n as usize } else { 0 });
    let up: Vec<String> = up.iter().map(|c| name(&{ c.szEntryName })).collect();

    let mut all = vec![RASENTRYNAMEW { dwSize: size_of::<RASENTRYNAMEW>() as u32, ..Default::default() }; 32];
    let (mut bytes, mut n) = ((size_of::<RASENTRYNAMEW>() * all.len()) as u32, 0u32);
    // SAFETY: as above; no phone book named means all of them.
    let ok = unsafe { RasEnumEntriesW(PCWSTR::null(), PCWSTR::null(), Some(all.as_mut_ptr()), &mut bytes, &mut n) } == 0;
    all.truncate(if ok { n as usize } else { 0 });
    all.iter().map(|e| name(&{ e.szEntryName })).map(|e| (e.clone(), up.contains(&e))).collect()
}

/// Dials or hangs up, out of sight. Where that needs more than a name, Windows' page opens.
pub fn dial(entry: String, connect: bool) {
    std::thread::spawn(move || {
        use std::os::windows::process::CommandExt;
        const NO_WINDOW: u32 = 0x0800_0000;
        let mut dial = std::process::Command::new("rasdial");
        dial.arg(&entry).creation_flags(NO_WINDOW);
        if !connect {
            dial.arg("/disconnect");
        }
        if !dial.status().is_ok_and(|s| s.success()) {
            let _ = start::sources::shell_execute("ms-settings:network-vpn", None, None);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn actions_are_found_by_what_one_says() {
        let vpns = [("Work".to_string(), false), ("Home".to_string(), true)];
        let names = |q: &str| matching(q, &vpns).iter().map(|a| a.0.name()).collect::<Vec<_>>();
        assert_eq!(names("connect vpn"), ["Connect Work"]);
        assert_eq!(names("disconnect"), ["Disconnect Home"]);
        assert_eq!(names("vpn"), ["Connect Work", "Disconnect Home"]);
        assert_eq!(names("Wi-Fi off"), ["Turn Wi-Fi off"]);
        assert_eq!(names("wifi"), ["Turn Wi-Fi on", "Turn Wi-Fi off"]);
        assert_eq!(names("shutdown"), ["Shut down"]);
        assert_eq!(names("empty rec"), ["Empty Recycle Bin"]);
        assert!(names("sl").is_empty() && names("notepad").is_empty());
        assert!(matching("lock", &[])[0].1 && !matching("loc", &[])[0].1);
        assert!(about_vpn("conn") && about_vpn("vpn work") && !about_vpn("calc"));
    }
}

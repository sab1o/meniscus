//! What Windows does unasked and can be told not to: ads, data it sends, things that run unseen. Every value that is
//! changed is kept as it was, and put back when the user wants the thing again or takes Meniscus off the PC. Nothing
//! here touches Defender, updates or what Windows repairs itself with.

use crate::tasks::{starts_as, starts_so};
use windows::Win32::Foundation::ERROR_SUCCESS;
use windows::Win32::System::Registry::*;
use windows_core::HSTRING;

/// One value of the registry, or how a service starts, and what it is when the thing is off.
enum Part {
    /// Of the user alone.
    User(&'static str, &'static str, u32),
    /// Of the whole PC: only an administrator changes it.
    Pc(&'static str, &'static str, u32),
    /// A service, and how it starts on a new PC.
    Service(&'static str, u32),
}
use Part::{Pc, Service, User};

pub struct Thing {
    /// Its name between two runs of ours.
    pub key: &'static str,
    pub name: &'static str,
    pub card: usize,
    parts: &'static [Part],
}

/// The cards they stand on, and what is said below each.
pub const CARDS: [(&str, &str); 3] = [
    ("Ads", "Suggested apps, tips and offers in the Start menu, in Settings, in notifications and on the lock screen."),
    ("Sent to Microsoft", "Windows always sends the little it needs for updates and security, whatever you choose here."),
    ("In the background", "When Recall goes off, Windows deletes the pictures it has saved. Instant Replay does not need the game recorder of Windows. Without background running, Edge says that it is managed by your organization: that is how Windows marks this choice."),
];

const ADS: &str = r"Software\Microsoft\Windows\CurrentVersion\ContentDeliveryManager";
const DISABLED: u32 = 4;

pub const ALL: [Thing; 10] = [
    Thing {
        key: "ads",
        name: "Ads and tips in Windows",
        card: 0,
        parts: &[
            User(ADS, "SubscribedContent-310093Enabled", 0),
            User(ADS, "SubscribedContent-338387Enabled", 0),
            User(ADS, "SubscribedContent-338388Enabled", 0),
            User(ADS, "SubscribedContent-338389Enabled", 0),
            User(ADS, "SubscribedContent-338393Enabled", 0),
            User(ADS, "SubscribedContent-353694Enabled", 0),
            User(ADS, "SubscribedContent-353696Enabled", 0),
            User(ADS, "SilentInstalledAppsEnabled", 0),
            User(ADS, "SystemPaneSuggestionsEnabled", 0),
            User(ADS, "SoftLandingEnabled", 0),
            User(r"Software\Microsoft\Windows\CurrentVersion\Explorer\Advanced", "Start_IrisRecommendations", 0),
            User(r"Software\Microsoft\Windows\CurrentVersion\UserProfileEngagement", "ScoobeSystemSettingEnabled", 0),
        ],
    },
    Thing { key: "personal", name: "Ads based on what I do", card: 0, parts: &[User(r"Software\Microsoft\Windows\CurrentVersion\AdvertisingInfo", "Enabled", 0)] },
    Thing {
        key: "usage",
        name: "How I use this PC",
        card: 1,
        parts: &[Pc(r"SOFTWARE\Policies\Microsoft\Windows\DataCollection", "AllowTelemetry", 1), Service("DiagTrack", 2), Service("dmwappushservice", 3)],
    },
    Thing { key: "reports", name: "Error reports", card: 1, parts: &[Pc(r"SOFTWARE\Policies\Microsoft\Windows\Windows Error Reporting", "Disabled", 1), Service("WerSvc", 3)] },
    Thing {
        key: "activity",
        name: "Activity history",
        card: 1,
        parts: &[Pc(r"SOFTWARE\Policies\Microsoft\Windows\System", "PublishUserActivities", 0), Pc(r"SOFTWARE\Policies\Microsoft\Windows\System", "UploadUserActivities", 0)],
    },
    Thing { key: "feedback", name: "Questions about Windows", card: 1, parts: &[User(r"Software\Microsoft\Siuf\Rules", "NumberOfSIUFInPeriod", 0)] },
    Thing { key: "recall", name: "Recall takes pictures of the screen", card: 2, parts: &[Pc(r"SOFTWARE\Policies\Microsoft\Windows\WindowsAI", "DisableAIDataAnalysis", 1)] },
    Thing {
        key: "games",
        name: "Game recorder of Windows",
        card: 2,
        parts: &[User(r"Software\Microsoft\Windows\CurrentVersion\GameDVR", "AppCaptureEnabled", 0), User(r"System\GameConfigStore", "GameDVR_Enabled", 0)],
    },
    Thing {
        key: "edge",
        name: "Edge runs without a window",
        card: 2,
        parts: &[Pc(r"SOFTWARE\Policies\Microsoft\Edge", "StartupBoostEnabled", 0), Pc(r"SOFTWARE\Policies\Microsoft\Edge", "BackgroundModeEnabled", 0)],
    },
    Thing { key: "spare", name: "Maps, fax and store demo services", card: 2, parts: &[Service("MapsBroker", 2), Service("RetailDemo", 3), Service("Fax", 3)] },
];

/// The registry, or a corner of it in a test.
struct Place {
    root: HKEY,
    under: &'static str,
}

const MINE: Place = Place { root: HKEY_CURRENT_USER, under: "" };
/// Written only by an administrator, as what is kept there decides what one does.
const WHOLE: Place = Place { root: HKEY_LOCAL_MACHINE, under: "" };
/// Where the values are kept as they were.
const BEFORE: &str = r"Software\Meniscus\Before";

impl Place {
    fn at(&self, path: &str) -> HSTRING {
        HSTRING::from(format!("{}{path}", self.under))
    }

    fn get(&self, path: &str, name: &str) -> Option<u32> {
        let (mut v, mut len) = (0u32, 4u32);
        // SAFETY: reads one DWORD into a local.
        let r = unsafe { RegGetValueW(self.root, &self.at(path), &HSTRING::from(name), RRF_RT_REG_DWORD, None, Some((&raw mut v).cast()), Some(&mut len)) };
        (r == ERROR_SUCCESS).then_some(v)
    }

    fn set(&self, path: &str, name: &str, v: Option<u32>) -> bool {
        let (path, name) = (self.at(path), HSTRING::from(name));
        // SAFETY: strings that live through the call, and one DWORD.
        unsafe {
            match v {
                Some(v) => RegSetKeyValueW(self.root, &path, &name, REG_DWORD.0, Some((&raw const v).cast()), 4) == ERROR_SUCCESS,
                None => RegDeleteKeyValueW(self.root, &path, &name) == ERROR_SUCCESS,
            }
        }
    }

    /// What was kept of one: Some(None) where there was no value.
    fn kept(&self, what: &str) -> Option<Option<u32>> {
        if self.get(BEFORE, &format!("{what} ?")).is_some() { Some(None) } else { self.get(BEFORE, what).map(Some) }
    }

    fn keep(&self, what: &str, was: Option<u32>) -> bool {
        self.forget(what);
        match was {
            Some(v) => self.set(BEFORE, what, Some(v)),
            None => self.set(BEFORE, &format!("{what} ?"), Some(1)),
        }
    }

    fn forget(&self, what: &str) {
        self.set(BEFORE, what, None);
        self.set(BEFORE, &format!("{what} ?"), None);
    }

    /// Off keeps what was there; on puts that back, or takes the value away where nothing was kept. A value that
    /// somebody else changed since is theirs.
    fn turn(&self, path: &str, name: &str, off: u32, on: bool) -> bool {
        let (now, what) = (self.get(path, name), format!(r"{path}\{name}"));
        match (on, now == Some(off)) {
            (false, true) => true,
            (false, false) => self.keep(&what, now) && self.set(path, name, Some(off)),
            (true, false) => {
                self.forget(&what);
                true
            }
            (true, true) => {
                let done = self.set(path, name, self.kept(&what).flatten());
                if done {
                    self.forget(&what);
                }
                done
            }
        }
    }
}

impl Part {
    /// Whether it is as it is when the thing is off. None for what this PC does not have.
    fn off(&self) -> Option<bool> {
        match self {
            User(path, name, off) => Some(MINE.get(path, name) == Some(*off)),
            Pc(path, name, off) => Some(WHOLE.get(path, name) == Some(*off)),
            Service(name, _) => starts_as(name).map(|s| s == DISABLED),
        }
    }

    fn turn(&self, on: bool) -> bool {
        match self {
            User(path, name, off) => MINE.turn(path, name, *off, on),
            Pc(path, name, off) => WHOLE.turn(path, name, *off, on),
            Service(name, usual) => {
                let Some(now) = starts_as(name) else { return true };
                let what = format!("service {name}");
                match (on, now == DISABLED) {
                    (false, true) => true,
                    (false, false) => WHOLE.keep(&what, Some(now)) && starts_so(name, DISABLED),
                    (true, false) => {
                        WHOLE.forget(&what);
                        true
                    }
                    (true, true) => {
                        let was = WHOLE.kept(&what).flatten().filter(|s| (2..DISABLED).contains(s)).unwrap_or(*usual);
                        let done = starts_so(name, was);
                        if done {
                            WHOLE.forget(&what);
                        }
                        done
                    }
                }
            }
        }
    }

    fn mine(&self) -> bool {
        matches!(self, User(..))
    }
}

impl Thing {
    /// Whether Windows does it.
    pub fn on(&self) -> bool {
        self.parts.iter().any(|p| p.off() == Some(false))
    }

    /// Whether this PC has it at all.
    pub fn here(&self) -> bool {
        self.parts.iter().any(|p| p.off().is_some())
    }

    fn turn(&self, on: bool, mine: bool) -> bool {
        // All of them, also after one that failed.
        self.parts.iter().filter(|p| p.mine() == mine).fold(true, |done, p| p.turn(on) && done)
    }
}

pub fn of(key: &str) -> Option<usize> {
    ALL.iter().position(|t| t.key == key)
}

/// As an administrator: what belongs to the whole PC.
pub fn act(what: &[(usize, bool)]) -> bool {
    what.iter().fold(true, |done, (i, on)| ALL[*i].turn(*on, false) && done)
}

/// Turns these off or on. Windows asks once where the whole PC is meant; waits for the answer.
pub fn turn(what: &[(usize, bool)]) -> bool {
    let whole: Vec<_> = what.iter().copied().filter(|(i, _)| ALL[*i].parts.iter().any(|p| !p.mine())).collect();
    let done = what.iter().fold(true, |done, (i, on)| ALL[*i].turn(*on, true) && done);
    done & (whole.is_empty() || crate::tasks::tidy(Some(whole)))
}

/// Whether we turned it off, and nobody changed it since.
fn ours(p: &Part) -> bool {
    p.off() == Some(true)
        && match p {
            User(path, name, _) => MINE.kept(&format!(r"{path}\{name}")).is_some(),
            Pc(path, name, _) => WHOLE.kept(&format!(r"{path}\{name}")).is_some(),
            Service(name, _) => WHOLE.kept(&format!("service {name}")).is_some(),
        }
}

fn back(mine: bool) -> bool {
    let done = ALL.iter().flat_map(|t| t.parts).filter(|p| p.mine() == mine && ours(p)).fold(true, |done, p| p.turn(true) && done);
    if done {
        // SAFETY: a key of our own, whose values are all back.
        let _ = unsafe { RegDeleteTreeW(if mine { &MINE } else { &WHOLE }.root, &HSTRING::from(BEFORE)) };
    }
    done
}

/// As an administrator: the whole PC as it was.
pub fn act_back() -> bool {
    back(false)
}

/// All we turned off is as it was. `asks`: also what belongs to the whole PC, which Windows asks about.
pub fn give_back(asks: bool) {
    back(true);
    if asks && ALL.iter().flat_map(|t| t.parts).any(|p| !p.mine() && ours(p)) {
        crate::tasks::tidy(None);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_is_known_once() {
        for (i, t) in ALL.iter().enumerate() {
            assert_eq!(of(t.key), Some(i));
            assert!(t.card < CARDS.len() && !t.parts.is_empty());
        }
        assert!(ALL.is_sorted_by_key(|t| t.card));
        assert_eq!(of("defender"), None);
    }

    /// In a corner of the registry that nothing reads.
    #[test]
    fn what_was_there_comes_back() {
        const HERE: Place = Place { root: HKEY_CURRENT_USER, under: r"Software\MeniscusTest-tidy\" };
        let gone = || unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, &HSTRING::from(r"Software\MeniscusTest-tidy")) };
        let _ = gone();
        // A value there was, and one there was not.
        assert!(HERE.set("a", "x", Some(7)));
        for name in ["x", "y"] {
            assert!(HERE.turn("a", name, 0, false) && HERE.get("a", name) == Some(0));
            // Asked for twice, it does not take its own value for the old one.
            assert!(HERE.turn("a", name, 0, false));
        }
        assert_eq!((HERE.kept(r"a\x"), HERE.kept(r"a\y")), (Some(Some(7)), Some(None)));
        assert!(HERE.turn("a", "x", 0, true) && HERE.turn("a", "y", 0, true));
        assert_eq!((HERE.get("a", "x"), HERE.get("a", "y")), (Some(7), None));
        assert_eq!((HERE.kept(r"a\x"), HERE.kept(r"a\y")), (None, None));
        // Somebody else changed it since: theirs stays.
        assert!(HERE.turn("a", "x", 0, false) && HERE.set("a", "x", Some(3)) && HERE.turn("a", "x", 0, true));
        assert_eq!((HERE.get("a", "x"), HERE.kept(r"a\x")), (Some(3), None));
        // Off before us: nothing was kept, and on means Windows' own way.
        assert!(HERE.set("a", "z", Some(0)) && HERE.turn("a", "z", 0, false) && HERE.kept(r"a\z").is_none());
        assert!(HERE.turn("a", "z", 0, true) && HERE.get("a", "z").is_none());
        let _ = gone();
    }
}

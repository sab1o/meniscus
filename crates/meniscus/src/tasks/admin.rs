//! What needs administrator rights is done by one more run of ourselves, which Windows asks the user
//! about, does that one thing and ends. It trusts nothing it is told: the verb is one of a short
//! list, a process is named by its number and the moment it started, and what Windows stands on is
//! refused there too.

use super::procs;
use super::{quit, services, startup, users};
use crate::tidy;
use windows::Win32::Foundation::{CloseHandle, ERROR_CANCELLED, WAIT_OBJECT_0};
use windows::Win32::System::Threading::{GetExitCodeProcess, WaitForSingleObject};
use windows::Win32::UI::Shell::{SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW, ShellExecuteExW};
use windows_core::{HSTRING, PCWSTR, w};

pub const BAD: i32 = 2;
pub const REFUSED: i32 = 3;
pub const FAILED: i32 = 4;

#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Admin {
    End(Vec<(u32, i64)>),
    Priority((u32, i64), u32),
    Affinity((u32, i64), u64),
    Efficiency((u32, i64), bool),
    Service(services::Verb, String),
    Startup(startup::From, bool, String),
    Session(users::Verb, u32),
    /// What Windows does unasked: which of the list, and whether it does. See `tidy`.
    Tidy(Vec<(usize, bool)>),
    /// All of that as it was before us.
    Back,
}

impl Admin {
    /// The words for the other run.
    pub fn args(&self) -> Vec<String> {
        let one = |k: &(u32, i64)| format!("{}:{}", k.0, k.1);
        let on = |on: bool| if on { "on" } else { "off" }.to_string();
        match self {
            Admin::End(all) => std::iter::once("end".into()).chain(all.iter().map(one)).collect(),
            Admin::Priority(k, class) => vec!["priority".into(), one(k), class.to_string()],
            Admin::Affinity(k, mask) => vec!["affinity".into(), one(k), mask.to_string()],
            Admin::Efficiency(k, is) => vec!["efficiency".into(), one(k), on(*is)],
            Admin::Service(verb, name) => vec!["service".into(), verb.word().into(), name.clone()],
            Admin::Startup(from, is, value) => vec!["startup".into(), from.word().into(), on(*is), value.clone()],
            Admin::Session(verb, id) => vec!["session".into(), verb.word().into(), id.to_string()],
            Admin::Tidy(all) => std::iter::once("tidy".into()).chain(all.iter().map(|(i, is)| format!("{}:{}", tidy::ALL[*i].key, on(*is)))).collect(),
            Admin::Back => vec!["back".into()],
        }
    }

    /// Read back, and nothing that is not exactly as written.
    pub fn parse(args: &[String]) -> Option<Self> {
        let number = |s: &str| (!s.is_empty() && s.bytes().all(|c| c.is_ascii_digit())).then(|| s.parse::<u64>().ok()).flatten();
        let process = |s: &str| {
            let (pid, born) = s.split_once(':')?;
            Some((u32::try_from(number(pid)?).ok()?, i64::try_from(number(born)?).ok()?))
        };
        let on = |s: &str| match s {
            "on" => Some(true),
            "off" => Some(false),
            _ => None,
        };
        let words: Vec<&str> = args.iter().map(String::as_str).collect();
        let done = match words.as_slice() {
            ["end", all @ ..] if !all.is_empty() && all.len() <= 512 => Admin::End(all.iter().map(|s| process(s)).collect::<Option<_>>()?),
            ["priority", p, class] => Admin::Priority(process(p)?, u32::try_from(number(class)?).ok().filter(|c| procs::PRIORITIES.iter().any(|x| x.1 == *c))?),
            ["affinity", p, mask] => Admin::Affinity(process(p)?, number(mask).filter(|m| *m != 0)?),
            ["efficiency", p, is] => Admin::Efficiency(process(p)?, on(is)?),
            ["service", verb, name] => Admin::Service(services::Verb::of(verb)?, services::valid(name)?),
            ["startup", from, is, value] if !value.is_empty() => Admin::Startup(startup::From::of(from)?, on(is)?, (*value).into()),
            ["session", verb, id] => Admin::Session(users::Verb::of(verb)?, u32::try_from(number(id)?).ok()?),
            ["tidy", all @ ..] if !all.is_empty() && all.len() <= tidy::ALL.len() => Admin::Tidy(
                all.iter()
                    .map(|s| {
                        let (key, is) = s.split_once(':')?;
                        Some((tidy::of(key)?, on(is)?))
                    })
                    .collect::<Option<_>>()?,
            ),
            ["back"] => Admin::Back,
            _ => return None,
        };
        Some(done)
    }

    /// Does it, here and now.
    pub fn act(&self) -> Result<(), &'static str> {
        let proc = |key: (u32, i64)| procs::find(key);
        match self {
            Admin::End(all) => quit::end(all),
            Admin::Priority(k, class) => proc(*k).map_or(Ok(()), |p| procs::set_priority(&p, *class)),
            Admin::Affinity(k, mask) => proc(*k).map_or(Ok(()), |p| procs::set_affinity(&p, *mask)),
            Admin::Efficiency(k, on) => proc(*k).map_or(Ok(()), |p| procs::save_power(&p, *on)),
            Admin::Service(verb, name) => services::act(*verb, name),
            // Only one that is on the list is switched.
            Admin::Startup(from, on, value) => startup::list().iter().find(|e| e.from == *from && e.value == *value).map_or(Err("It is not there."), |e| startup::switch(e, *on)),
            Admin::Session(verb, id) => users::act(*verb, *id),
            Admin::Tidy(all) => if tidy::act(all) { Ok(()) } else { Err("It could not be done.") },
            Admin::Back => if tidy::act_back() { Ok(()) } else { Err("It could not be done.") },
        }
    }
}

/// The other run: what it says is its exit code.
pub fn serve(args: &[String]) -> i32 {
    let Some(what) = Admin::parse(args) else { return BAD };
    // SAFETY: COM for the icons of the startup list, for as long as this run lasts.
    let _ = unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_APARTMENTTHREADED) };
    match what.act() {
        Ok(()) => 0,
        Err(procs::NEEDED) => REFUSED,
        Err(_) => FAILED,
    }
}

/// A word of a command line, quoted so that it arrives as it is.
fn quoted(s: &str) -> String {
    let mut out = String::from('"');
    let mut slashes = 0;
    for c in s.chars() {
        match c {
            '\\' => slashes += 1,
            '"' => {
                out.extend(std::iter::repeat_n('\\', slashes + 1));
                slashes = 0;
            }
            _ => slashes = 0,
        }
        out.push(c);
    }
    out.extend(std::iter::repeat_n('\\', slashes));
    out.push('"');
    out
}

/// Asks Windows to run us with rights, and waits for the answer. Ok where the user said no:
/// nothing was wrong then.
pub fn elevated(what: &Admin) -> Result<(), &'static str> {
    let exe = std::env::current_exe().map_err(|_| "It could not be started.")?;
    let file = HSTRING::from(exe.as_os_str());
    let line = HSTRING::from(std::iter::once("--admin".to_string()).chain(what.args()).map(|a| quoted(&a)).collect::<Vec<_>>().join(" "));
    let mut info = SHELLEXECUTEINFOW { cbSize: size_of::<SHELLEXECUTEINFOW>() as u32, fMask: SEE_MASK_NOCLOSEPROCESS, lpVerb: w!("runas"), lpFile: PCWSTR(file.as_ptr()), lpParameters: PCWSTR(line.as_ptr()), ..Default::default() };
    // SAFETY: the strings outlive the call; the handle is closed below.
    unsafe {
        if let Err(e) = ShellExecuteExW(&mut info) {
            return if e.code() == ERROR_CANCELLED.to_hresult() { Ok(()) } else { Err("It could not be started.") };
        }
        let mut code = FAILED as u32;
        const MOST_WAIT_MS: u32 = 120_000;
        let waited = WaitForSingleObject(info.hProcess, MOST_WAIT_MS);
        if waited == WAIT_OBJECT_0 {
            let _ = GetExitCodeProcess(info.hProcess, &mut code);
        }
        let _ = CloseHandle(info.hProcess);
        if waited != WAIT_OBJECT_0 {
            return Err("It takes too long.");
        }
        match code as i32 {
            0 => Ok(()),
            REFUSED => Err(procs::NEEDED),
            _ => Err("It could not be done."),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tasks::procs::{Known, Proc};
    use std::sync::Arc;

    fn words(s: &[&str]) -> Vec<String> {
        s.iter().map(|s| (*s).to_string()).collect()
    }

    #[test]
    fn what_is_written_is_read_back_and_nothing_else() {
        let all = [
            Admin::End(vec![(10, 77), (20, 88)]),
            Admin::Priority((10, 77), 0x80),
            Admin::Affinity((10, 77), 5),
            Admin::Efficiency((10, 77), true),
            Admin::Service(services::Verb::Restart, "Spooler".into()),
            Admin::Startup(startup::From::All32, false, "My \"App\"".into()),
            Admin::Session(users::Verb::SignOut, 3),
            Admin::Tidy(vec![(0, true), (2, false)]),
            Admin::Back,
        ];
        for a in all {
            assert_eq!(Admin::parse(&a.args()), Some(a));
        }
        for bad in [&["end"][..], &["end", "10"], &["end", "10:-1"], &["end", "+1:2"], &["priority", "1:2", "7"], &["affinity", "1:2", "0"], &["service", "delete", "x"], &["service", "stop", r"a\b"], &["startup", "user", "maybe", "x"], &["run", "cmd"], &["session", "signout", "x"], &["tidy"], &["tidy", "defender:off"], &["tidy", "usage"], &["back", "x"], &[]] {
            assert_eq!(Admin::parse(&words(bad)), None, "{bad:?}");
        }
    }

    #[test]
    fn a_word_arrives_as_it_is() {
        assert_eq!(quoted(r#"a "b" c\"#), r#""a \"b\" c\\""#);
    }

    /// The other run refuses what Windows stands on, whatever it is told.
    #[test]
    fn the_never_list_holds_there_too() {
        let known = Arc::new(Known::of("lsass.exe", ""));
        let p = Proc::made((900, 1), known);
        assert_eq!(procs::end(&p), Err(procs::NEEDED));
        assert_eq!(procs::set_priority(&p, 0x20), Err(procs::NEEDED));
        assert_eq!(procs::set_affinity(&p, 1), Err(procs::NEEDED));
        assert_eq!(services::refused_host(Some(&p)), Err(procs::NEEDED));
        assert_eq!(serve(&words(&["end", "4:0"])), 0, "a process that is not that one is left alone");
    }
}

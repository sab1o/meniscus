//! The task that starts Meniscus the moment the user signs in. Windows starts the programs of the
//! Startup folder one after another and long after the desktop is there.

use windows::Win32::Foundation::VARIANT_TRUE;
use windows::Win32::System::Com::*;
use windows::Win32::System::TaskScheduler::*;
use windows::Win32::System::Variant::VARIANT;
use windows_core::{BSTR, Error, Result};

const NAME: &str = "Meniscus";

fn plain(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

/// For this user alone, with no more rights than they have. Priority 4 is that of any program; a
/// task has less if it does not say so.
fn task(exe: &str, dir: &str, user: &str) -> String {
    let (exe, dir, user) = (plain(exe), plain(dir), plain(user));
    format!(
        r#"<?xml version="1.0" encoding="UTF-16"?>
<Task version="1.2" xmlns="http://schemas.microsoft.com/windows/2004/02/mit/task">
<RegistrationInfo><Description>Starts the Meniscus desktop when you sign in. Switch it off in Meniscus: Settings, Look.</Description></RegistrationInfo>
<Triggers><LogonTrigger><Enabled>true</Enabled><UserId>{user}</UserId></LogonTrigger></Triggers>
<Principals><Principal id="Author"><UserId>{user}</UserId><LogonType>InteractiveToken</LogonType><RunLevel>LeastPrivilege</RunLevel></Principal></Principals>
<Settings><MultipleInstancesPolicy>IgnoreNew</MultipleInstancesPolicy><DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries><StopIfGoingOnBatteries>false</StopIfGoingOnBatteries><ExecutionTimeLimit>PT0S</ExecutionTimeLimit><Priority>4</Priority></Settings>
<Actions Context="Author"><Exec><Command>{exe}</Command><Arguments>--stay</Arguments><WorkingDirectory>{dir}</WorkingDirectory></Exec></Actions>
</Task>"#
    )
}

fn folder() -> Result<ITaskFolder> {
    // SAFETY: COM objects of this thread, which enters an apartment if it had none.
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let service: ITaskService = CoCreateInstance(&TaskScheduler, None, CLSCTX_INPROC_SERVER)?;
        let none = VARIANT::default();
        service.Connect(&none, &none, &none, &none)?;
        service.GetFolder(&BSTR::from("\\"))
    }
}

pub fn is_on() -> bool {
    // SAFETY: as above.
    unsafe { folder().and_then(|f| f.GetTask(&BSTR::from(NAME))).and_then(|t| t.Enabled()).is_ok_and(|on| on == VARIANT_TRUE) }
}

pub fn on() -> Result<()> {
    let exe = std::env::current_exe().map_err(|_| Error::from_thread())?;
    let dir = exe.parent().map(|d| d.to_string_lossy().into_owned()).unwrap_or_default();
    let of = |name| std::env::var(name).unwrap_or_default();
    let xml = task(&exe.to_string_lossy(), &dir, &format!("{}\\{}", of("USERDOMAIN"), of("USERNAME")));
    let none = VARIANT::default();
    // SAFETY: as above.
    unsafe { folder()?.RegisterTask(&BSTR::from(NAME), &BSTR::from(xml), TASK_CREATE_OR_UPDATE.0, &none, &none, TASK_LOGON_INTERACTIVE_TOKEN, &none)? };
    Ok(())
}

pub fn off() -> Result<()> {
    // SAFETY: as above.
    unsafe {
        let all = folder()?;
        let name = BSTR::from(NAME);
        if all.GetTask(&name).is_ok() { all.DeleteTask(&name, 0) } else { Ok(()) }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn names_with_signs_stay_whole() {
        let t = super::task(r"C:\Tom & Jo\Meniscus.exe", r"C:\Tom & Jo", r"PC\Tom & Jo");
        assert!(t.contains(r"<Command>C:\Tom &amp; Jo\Meniscus.exe</Command>") && t.contains(r"<UserId>PC\Tom &amp; Jo</UserId>"));
        assert!(!t.contains("& "));
    }
}

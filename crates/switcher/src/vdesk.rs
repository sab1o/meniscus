//! Windows' virtual desktops. What can do more than ask is not documented and differs from build to build:
//! a wrong place in a table of functions ends the process. So it is used only on builds where it is known.

use std::ffi::c_void;
use windows::Win32::Foundation::{E_NOTIMPL, E_POINTER, HWND};
use windows::Win32::System::Com::{CLSCTX_ALL, CLSCTX_LOCAL_SERVER, CoCreateInstance, IServiceProvider};
use windows::Win32::System::SystemInformation::OSVERSIONINFOW;
use windows::Win32::UI::Shell::Common::IObjectArray;
use windows::Win32::UI::Shell::{IVirtualDesktopManager, VirtualDesktopManager};
use windows_core::{GUID, HRESULT, HSTRING, IUnknown, IUnknown_Vtbl, Interface, Result, interface};

/// The shell's own process: it hands out what follows.
const SHELL: GUID = GUID::from_u128(0xC2F03A33_21F5_47FA_B4BB_156362A2F239);
const DESKTOPS: GUID = GUID::from_u128(0xC5E0CDCA_7B6E_41B2_9FC4_D93975CC467B);

// The order is all that counts below. `gap..` are functions nobody calls here; they only hold their place.

#[interface("53F5CA0B-158F-4124-900C-057158060B27")]
unsafe trait IDesktops: IUnknown {
    fn count(&self, n: *mut u32) -> HRESULT;
    fn move_view(&self, view: *mut c_void, desktop: *mut c_void) -> HRESULT;
    fn gap5(&self) -> HRESULT;
    fn current(&self, desktop: *mut Option<IDesktop>) -> HRESULT;
    fn all(&self, desktops: *mut Option<IObjectArray>) -> HRESULT;
    fn gap8(&self) -> HRESULT;
    fn switch(&self, desktop: *mut c_void) -> HRESULT;
    fn gap10(&self) -> HRESULT;
    fn create(&self, desktop: *mut Option<IDesktop>) -> HRESULT;
    fn gap12(&self) -> HRESULT;
    fn remove(&self, desktop: *mut c_void, fallback: *mut c_void) -> HRESULT;
    fn gap14(&self) -> HRESULT;
    fn gap15(&self) -> HRESULT;
    fn gap16(&self) -> HRESULT;
    fn gap17(&self) -> HRESULT;
    fn gap18(&self) -> HRESULT;
    fn gap19(&self) -> HRESULT;
    fn gap20(&self) -> HRESULT;
    fn gap21(&self) -> HRESULT;
    fn switch_animated(&self, desktop: *mut c_void) -> HRESULT;
}

#[interface("3F07F4BE-B107-441A-AF0F-39D82529072C")]
unsafe trait IDesktop: IUnknown {
    fn gap3(&self) -> HRESULT;
    fn id(&self, id: *mut GUID) -> HRESULT;
    fn name(&self, name: *mut HSTRING) -> HRESULT;
}

/// Its id is that of the service too.
#[interface("1841C6D7-4F9D-42C0-AF41-8747538F10E5")]
unsafe trait IViews: IUnknown {
    fn gap3(&self) -> HRESULT;
    fn gap4(&self) -> HRESULT;
    fn gap5(&self) -> HRESULT;
    fn of_window(&self, hwnd: HWND, view: *mut Option<IUnknown>) -> HRESULT;
}

/// 24H2, 25H2 and the previews after them.
fn known(build: u32) -> bool {
    (26100..26400).contains(&build)
}

/// The true build: other ways to ask lie to programs without a word about it in their manifest.
fn build() -> Option<u32> {
    windows_core::link!("ntdll.dll" "system" fn RtlGetVersion(info: *mut OSVERSIONINFOW) -> i32);
    let mut info = OSVERSIONINFOW { dwOSVersionInfoSize: size_of::<OSVERSIONINFOW>() as u32, ..Default::default() };
    // SAFETY: writes into the structure, whose size it is told.
    (unsafe { RtlGetVersion(&mut info) } == 0).then_some(info.dwBuildNumber)
}

pub fn supported() -> bool {
    build().is_some_and(known)
}

/// Lower case, with hyphens, without braces. The user's names for desktops are saved under it: it must not change.
pub fn guid_string(g: GUID) -> String {
    let [a, b, tail @ ..] = g.data4;
    let tail = u64::from_be_bytes([0, 0, tail[0], tail[1], tail[2], tail[3], tail[4], tail[5]]);
    format!("{:08x}-{:04x}-{:04x}-{a:02x}{b:02x}-{tail:012x}", g.data1, g.data2, g.data3)
}

/// Runs a call that gives an object; success without one is an error too.
fn got<T>(call: impl FnOnce(*mut Option<T>) -> HRESULT) -> Result<T> {
    let mut out = None;
    call(&mut out).ok()?;
    out.ok_or_else(|| E_POINTER.into())
}

pub struct Desk {
    pub id: GUID,
    pub name: String,
    desktop: IDesktop,
}

impl Desk {
    /// The desktop at this place, counted from 0.
    fn read(desktop: IDesktop, at: usize) -> Self {
        let mut name = HSTRING::new();
        // SAFETY: writes a text into an empty one, which then is ours.
        let named = unsafe { desktop.name(&mut name) }.is_ok() && !name.is_empty();
        let name = if named { name.to_string_lossy() } else { format!("Desktop {}", at + 1) };
        Self { id: id_of(&desktop).unwrap_or_default(), name, desktop }
    }
}

fn id_of(desktop: &IDesktop) -> Result<GUID> {
    let mut id = GUID::zeroed();
    // SAFETY: writes into a local.
    unsafe { desktop.id(&mut id) }.ok()?;
    Ok(id)
}

/// The desktops, for the thread that connected.
pub struct Vd {
    desktops: IDesktops,
    views: IViews,
    documented: Option<IVirtualDesktopManager>,
}

impl Vd {
    /// Fails on a Windows it does not know, and where no shell runs.
    pub fn connect() -> Result<Self> {
        if !supported() {
            return Err(E_NOTIMPL.into());
        }
        // SAFETY: the caller has COM; the ids and tables are those of the builds let through above.
        unsafe {
            let shell: IServiceProvider = CoCreateInstance(&SHELL, None, CLSCTX_LOCAL_SERVER)?;
            Ok(Self {
                desktops: shell.QueryService(&DESKTOPS)?,
                views: shell.QueryService(&IViews::IID)?,
                documented: CoCreateInstance(&VirtualDesktopManager, None, CLSCTX_ALL).ok(),
            })
        }
    }

    /// In the order Windows shows them.
    pub fn desktops(&self) -> Result<Vec<Desk>> {
        // SAFETY: calls on objects of this thread.
        unsafe {
            let all = got(|out| self.desktops.all(out))?;
            (0..all.GetCount()?).map(|i| Ok(Desk::read(all.GetAt(i)?, i as usize))).collect()
        }
    }

    fn current(&self) -> Result<IDesktop> {
        // SAFETY: as above.
        got(|out| unsafe { self.desktops.current(out) })
    }

    pub fn current_id(&self) -> Result<GUID> {
        id_of(&self.current()?)
    }

    pub fn current_index(&self, desks: &[Desk]) -> Option<usize> {
        let id = self.current_id().ok()?;
        desks.iter().position(|d| d.id == id)
    }

    /// A new one at the end. The user stays where they are.
    pub fn create(&self) -> Result<Desk> {
        // SAFETY: as above.
        let new = got(|out| unsafe { self.desktops.create(out) })?;
        let mut n = 0;
        // SAFETY: writes into a local.
        let _ = unsafe { self.desktops.count(&mut n) };
        Ok(Desk::read(new, n.saturating_sub(1) as usize))
    }

    pub fn switch(&self, d: &Desk) -> Result<()> {
        let to = d.desktop.as_raw();
        // SAFETY: as above; `to` lives as long as `d`.
        unsafe {
            // It can say yes and stay where it is.
            if self.desktops.switch_animated(to).is_ok() && self.current_id().is_ok_and(|id| id == d.id) {
                return Ok(());
            }
            self.desktops.switch(to).ok()
        }
    }

    /// Its windows go to `fallback`.
    pub fn remove(&self, d: &Desk, fallback: &Desk) -> Result<()> {
        // SAFETY: as above.
        unsafe { self.desktops.remove(d.desktop.as_raw(), fallback.desktop.as_raw()) }.ok()
    }

    /// Any program's window: the documented way moves only one's own.
    pub fn move_window(&self, hwnd: HWND, d: &Desk) -> Result<()> {
        // SAFETY: as above.
        unsafe {
            let view = got(|out| self.views.of_window(hwnd, out))?;
            self.desktops.move_view(view.as_raw(), d.desktop.as_raw()).ok()
        }
    }

    pub fn window_desktop(&self, hwnd: HWND) -> Option<GUID> {
        // SAFETY: a documented query.
        let id = unsafe { self.documented.as_ref()?.GetWindowDesktopId(hwnd) }.ok()?;
        (id != GUID::zeroed()).then_some(id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx};

    #[test]
    fn only_builds_with_these_tables_are_known() {
        assert!([26100, 26200, 26300, 26399].into_iter().all(known));
        assert!(![19045, 22631, 26099, 26400, 27000].into_iter().any(known));
        assert!(build().is_some_and(|b| b > 10_000));
        assert!(supported() || Vd::connect().is_err_and(|e| e.code() == E_NOTIMPL));
    }

    #[test]
    fn an_id_is_written_as_it_is_saved() {
        assert_eq!(guid_string(IDesktop::IID), "3f07f4be-b107-441a-af0f-39d82529072c");
        assert_eq!(guid_string(GUID::from_u128(0x0000000A_000B_000C_000D_00000000000E)), "0000000a-000b-000c-000d-00000000000e");
    }

    #[test]
    fn functions_lie_at_their_places() {
        use std::mem::offset_of;
        const P: usize = size_of::<usize>();
        assert_eq!(offset_of!(IDesktops_Vtbl, count), 3 * P);
        assert_eq!(offset_of!(IDesktops_Vtbl, move_view), 4 * P);
        assert_eq!(offset_of!(IDesktops_Vtbl, current), 6 * P);
        assert_eq!(offset_of!(IDesktops_Vtbl, all), 7 * P);
        assert_eq!(offset_of!(IDesktops_Vtbl, switch), 9 * P);
        assert_eq!(offset_of!(IDesktops_Vtbl, create), 11 * P);
        assert_eq!(offset_of!(IDesktops_Vtbl, remove), 13 * P);
        assert_eq!(offset_of!(IDesktops_Vtbl, switch_animated), 22 * P);
        assert_eq!((offset_of!(IDesktop_Vtbl, id), offset_of!(IDesktop_Vtbl, name)), (4 * P, 5 * P));
        assert_eq!(offset_of!(IViews_Vtbl, of_window), 6 * P);
    }

    #[test]
    #[ignore = "asks the shell of this PC; changes nothing"]
    fn desktops_here() {
        // SAFETY: COM of this test's thread.
        let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
        let vd = Vd::connect().unwrap();
        let all = vd.desktops().unwrap();
        let mut n = 0;
        // SAFETY: writes into a local.
        unsafe { vd.desktops.count(&mut n) }.unwrap();
        assert_eq!(all.len(), n as usize);
        assert!(all.iter().all(|d| d.id != GUID::zeroed() && !d.name.is_empty()));
        let at = vd.current_index(&all).unwrap();
        // SAFETY: a query.
        let front = unsafe { windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow() };
        println!("{n} desktops, on number {at}, the window in front is on it: {}", vd.window_desktop(front) == Some(all[at].id));
        assert!(vd.window_desktop(HWND::default()).is_none());
    }
}

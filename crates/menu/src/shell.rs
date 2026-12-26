//! The menus of the shell's extensions. Everything here stays on the worker's thread, and any call into an
//! extension may serve messages, and so begin the worker's next job, before it returns.

use crate::model::Entry;
use crate::read;
use windows::Win32::Foundation::{HWND, LPARAM, POINT, WPARAM};
use windows::Win32::System::Com::IBindCtx;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows_core::{HSTRING, Interface, PCSTR, PCWSTR, PSTR, Result};

/// The numbers extensions may use for their commands.
const FIRST: u32 = 1;
const LAST: u32 = 0x7FFF;

/// Where a menu comes from.
pub enum Of<'a> {
    /// The empty place of the desktop, for this window.
    Desktop(HWND),
    /// A file, a folder or an app, by its name in the shell.
    Item(&'a str),
    /// The empty place in a folder.
    Ground(&'a str),
}

/// A menu with the extensions behind it.
pub struct ShellMenu {
    menu: HMENU,
    context: IContextMenu,
}

impl Drop for ShellMenu {
    fn drop(&mut self) {
        // SAFETY: ours, and gone before the extensions whose pictures it shows.
        let _ = unsafe { DestroyMenu(self.menu) };
    }
}

impl ShellMenu {
    pub fn open(of: Of) -> Result<Self> {
        // SAFETY: documented calls on objects of this thread.
        unsafe {
            let item = |path: &str| SHCreateItemFromParsingName::<_, _, IShellItem>(&HSTRING::from(path), None::<&IBindCtx>);
            let context: IContextMenu = match of {
                Of::Desktop(owner) => SHGetDesktopFolder()?.CreateViewObject(owner)?,
                Of::Item(path) => item(path)?.BindToHandler(None::<&IBindCtx>, &BHID_SFUIObject)?,
                Of::Ground(path) => item(path)?.BindToHandler::<_, IShellFolder>(None::<&IBindCtx>, &BHID_SFObject)?.CreateViewObject(HWND::default())?,
            };
            let it = Self { menu: CreatePopupMenu()?, context };
            let filled = it.context.QueryContextMenu(it.menu, 0, FIRST, LAST, CMF_NORMAL);
            // The desktop's has rows even when one of its extensions failed.
            if !matches!(of, Of::Desktop(_)) {
                filled.ok()?;
            }
            Ok(it)
        }
    }

    pub fn entries(&self) -> Vec<Entry> {
        read::entries(self.menu, |id| self.verb(id))
    }

    /// The rows of a submenu, which stands at `index` in the menu it opens from.
    pub fn submenu(&self, menu: isize, index: u32) -> Vec<Entry> {
        let menu = HMENU(menu as _);
        // SAFETY: a query, then what Windows itself would tell the extension: many fill a submenu only now.
        unsafe {
            if !IsMenu(menu).as_bool() {
                return Vec::new();
            }
            let (which, at) = (WPARAM(menu.0 as usize), LPARAM(index as isize & 0xFFFF));
            let _ = match self.context.cast::<IContextMenu3>() {
                Ok(c) => c.HandleMenuMsg2(WM_INITMENUPOPUP, which, at, None),
                _ => self.context.cast::<IContextMenu2>().and_then(|c| c.HandleMenuMsg(WM_INITMENUPOPUP, which, at)),
            };
        }
        read::entries(menu, |id| self.verb(id))
    }

    fn verb(&self, id: u32) -> String {
        if !(FIRST..=LAST).contains(&id) {
            return String::new();
        }
        // Longer than is said: some count the zero at the end wrongly.
        let mut name = [0u16; 160];
        // SAFETY: with this flag the text is of 16 bits; `name` is longer than the 128 characters allowed.
        let done = unsafe { self.context.GetCommandString((id - FIRST) as usize, GCS_VERBW, None, PSTR(name.as_mut_ptr().cast()), 128) };
        let long = name.iter().position(|&c| c == 0).unwrap_or(0);
        if done.is_ok() { String::from_utf16_lossy(&name[..long]) } else { String::new() }
    }

    /// Runs a command, and may come back only when its window closes.
    pub fn run(&self, id: u32, owner: HWND, at: (i32, i32), shift: bool, ctrl: bool) -> Result<()> {
        if !(FIRST..=LAST).contains(&id) {
            return Ok(());
        }
        let number = (id - FIRST) as usize;
        // The keys go along: this thread has no keyboard to look at.
        let mask = SEE_MASK_UNICODE | CMIC_MASK_PTINVOKE | if shift { CMIC_MASK_SHIFT_DOWN } else { 0 } | if ctrl { CMIC_MASK_CONTROL_DOWN } else { 0 };
        let how = CMINVOKECOMMANDINFOEX {
            cbSize: size_of::<CMINVOKECOMMANDINFOEX>() as u32,
            fMask: mask,
            hwnd: owner,
            lpVerb: PCSTR(number as _),
            lpVerbW: PCWSTR(number as _),
            nShow: SW_SHOWNORMAL.0,
            ptInvoke: POINT { x: at.0, y: at.1 },
            ..Default::default()
        };
        // SAFETY: the longer structure begins with the one named, and its size says which it is.
        unsafe { self.context.InvokeCommand((&raw const how).cast()) }
    }
}

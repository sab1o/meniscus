//! Files dragged over a window of ours: Windows shows their picture under the pointer, the window
//! lights up the folder they would go to.

use crate::fileops;
use std::cell::{Cell, RefCell};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::ScreenToClient;
use windows::Win32::System::Com::*;
use windows::Win32::System::Ole::*;
use windows::Win32::System::SystemServices::{MK_CONTROL, MODIFIERKEYS_FLAGS};
use windows::Win32::UI::Shell::*;
use windows_core::{Ref, Result, implement};

/// Files are held at a pixel of the window, or no longer (None): the folder they would go to.
type Feel = fn(HWND, Option<POINT>, &[String]) -> Option<String>;

#[implement(IDropTarget)]
struct Target {
    hwnd: HWND,
    feel: Feel,
    /// Where they would go now.
    into: RefCell<Option<String>>,
    picture: Option<IDropTargetHelper>,
    files: RefCell<Vec<String>>,
    allowed: Cell<DROPEFFECT>,
}

/// Lets files be dropped on `hwnd`, whose thread has entered OLE.
pub fn accept(hwnd: HWND, feel: Feel) {
    // SAFETY: objects of this thread; the window gives its target back in `refuse`.
    unsafe {
        let picture = CoCreateInstance(&CLSID_DragDropHelper, None, CLSCTX_INPROC_SERVER).ok();
        let target: IDropTarget = Target { hwnd, feel, into: RefCell::default(), picture, files: RefCell::default(), allowed: Cell::default() }.into();
        let _ = RegisterDragDrop(hwnd, &target);
    }
}

pub fn refuse(hwnd: HWND) {
    // SAFETY: our own window.
    let _ = unsafe { RevokeDragDrop(hwnd) };
}

/// The files a drag brings.
fn brought(data: &IDataObject) -> Vec<String> {
    let format = FORMATETC { cfFormat: CF_HDROP.0, ptd: std::ptr::null_mut(), dwAspect: DVASPECT_CONTENT.0, lindex: -1, tymed: TYMED_HGLOBAL.0 as u32 };
    // SAFETY: the medium is released after its names were copied.
    unsafe {
        let Ok(mut medium) = data.GetData(&format) else { return Vec::new() };
        let drop = HDROP(medium.u.hGlobal.0);
        let files = (0..DragQueryFileW(drop, u32::MAX, None))
            .map(|i| {
                let mut name = vec![0u16; DragQueryFileW(drop, i, None) as usize + 1];
                let n = DragQueryFileW(drop, i, Some(&mut name)) as usize;
                String::from_utf16_lossy(&name[..n])
            })
            .collect();
        ReleaseStgMedium(&mut medium);
        files
    }
}

pub const DOCK: &str = "meniscus:dock-pin";

impl Target {
    /// What letting go at `at` would do there.
    fn over(&self, at: &POINTL, keys: MODIFIERKEYS_FLAGS) -> DROPEFFECT {
        let mut p = POINT { x: at.x, y: at.y };
        // SAFETY: our own window and a local.
        let _ = unsafe { ScreenToClient(self.hwnd, &mut p) };
        let into = (self.feel)(self.hwnd, Some(p), &self.files.borrow());
        *self.into.borrow_mut() = into.clone();
        let Some(into) = into else { return DROPEFFECT_NONE };
        if into == DOCK || into.starts_with(crate::files::PIN) {
            let allowed = self.allowed.get();
            return if allowed.contains(DROPEFFECT_LINK) { DROPEFFECT_LINK } else { DROPEFFECT_COPY & allowed };
        }
        let how = if fileops::moves(&self.files.borrow(), &into, keys.contains(MK_CONTROL)) { DROPEFFECT_MOVE } else { DROPEFFECT_COPY };
        // Who gives a file only to be copied has it copied.
        if self.allowed.get().contains(how) { how } else { DROPEFFECT_COPY & self.allowed.get() }
    }

    fn away(&self) {
        self.files.borrow_mut().clear();
        (self.feel)(self.hwnd, None, &[]);
    }
}

fn place(at: &POINTL) -> POINT {
    POINT { x: at.x, y: at.y }
}

impl IDropTarget_Impl for Target_Impl {
    fn DragEnter(&self, data: Ref<'_, IDataObject>, keys: MODIFIERKEYS_FLAGS, at: &POINTL, effect: *mut DROPEFFECT) -> Result<()> {
        // SAFETY: OLE hands valid pointers.
        unsafe {
            self.allowed.set(*effect);
            *self.files.borrow_mut() = data.as_ref().map(brought).unwrap_or_default();
            *effect = self.over(at, keys);
            if let (Some(p), Some(data)) = (&self.picture, data.as_ref()) {
                let _ = p.DragEnter(self.hwnd, data, &place(at), *effect);
            }
        }
        Ok(())
    }

    fn DragOver(&self, keys: MODIFIERKEYS_FLAGS, at: &POINTL, effect: *mut DROPEFFECT) -> Result<()> {
        // SAFETY: as above.
        unsafe {
            *effect = self.over(at, keys);
            if let Some(p) = &self.picture {
                let _ = p.DragOver(&place(at), *effect);
            }
        }
        Ok(())
    }

    fn DragLeave(&self) -> Result<()> {
        if let Some(p) = &self.picture {
            // SAFETY: as above.
            let _ = unsafe { p.DragLeave() };
        }
        self.away();
        Ok(())
    }

    fn Drop(&self, data: Ref<'_, IDataObject>, keys: MODIFIERKEYS_FLAGS, at: &POINTL, effect: *mut DROPEFFECT) -> Result<()> {
        // SAFETY: as above.
        unsafe {
            let how = self.over(at, keys);
            if let (Some(p), Some(data)) = (&self.picture, data.as_ref()) {
                let _ = p.Drop(data, &place(at), how);
            }
            let files = std::mem::take(&mut *self.files.borrow_mut());
            if how != DROPEFFECT_NONE
                && let Some(into) = self.into.take()
            {
                match into.strip_prefix(crate::files::PIN) {
                    Some(at) => crate::files::pin(&files, at.parse().unwrap_or(usize::MAX)),
                    None if into == DOCK => {
                        crate::config::Config::change(|c| {
                            for file in files { c.set_docked(file, true); }
                        });
                    }
                    None if into == crate::art::BIN => fileops::run(fileops::File::Delete, files),
                    None => fileops::run(fileops::File::Put(into, how == DROPEFFECT_MOVE), files),
                }
            }
            // Moved or copied by us: whoever gave them has nothing left to do.
            *effect = if how == DROPEFFECT_NONE || how == DROPEFFECT_LINK { how } else { DROPEFFECT_COPY & self.allowed.get() };
        }
        self.away();
        Ok(())
    }
}

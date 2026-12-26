//! A finished texture shown as it is: the compositor reads the very memory the glass does, where a surface of its
//! own would be a second picture of the same. Windows 11 has it; without it the caller makes a copy.

use crate::Device;
use windows::Win32::Foundation::{CloseHandle, E_NOTIMPL, HANDLE, RECT, WAIT_OBJECT_0};
use windows::Win32::Graphics::CompositionSwapchain::{IPresentationBuffer, IPresentationFactory, IPresentationManager, IPresentationSurface};
use windows::Win32::Graphics::Direct3D11::ID3D11Texture2D;
use windows::Win32::Graphics::DirectComposition::{COMPOSITIONOBJECT_READ, COMPOSITIONOBJECT_WRITE, DCompositionCreateSurfaceHandle, IDCompositionDevice};
use windows::Win32::Graphics::Dxgi::Common::DXGI_ALPHA_MODE_IGNORE;
use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
use windows::Win32::System::Threading::WaitForSingleObject;
use windows_core::{GUID, HRESULT, IUnknown, Interface, Result, s, w};

/// Closed when it goes.
struct Handle(HANDLE);

impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: our own handle, closed once.
        let _ = unsafe { CloseHandle(self.0) };
    }
}

/// For the thread it was made on. The texture is not written to while this lives.
pub(crate) struct Direct {
    pub content: IUnknown,
    lost: Handle,
    _parts: (IPresentationSurface, IPresentationBuffer, IPresentationManager, Handle),
}

/// Asked for by name: a program that is bound to it does not start on a Windows without it.
fn factory(dev: &Device) -> Result<IPresentationFactory> {
    type Create = unsafe extern "system" fn(*mut core::ffi::c_void, *const GUID, *mut *mut core::ffi::c_void) -> HRESULT;
    let mut out = std::ptr::null_mut();
    // SAFETY: the function has this shape by its documentation, and dcomp.dll is loaded as long as we run. The
    // result is an interface of the kind asked for, whose count is ours.
    unsafe {
        let create = GetProcAddress(GetModuleHandleW(w!("dcomp.dll"))?, s!("CreatePresentationFactory")).ok_or(E_NOTIMPL)?;
        let create: Create = std::mem::transmute(create);
        create(dev.d3d().as_raw(), &IPresentationFactory::IID, &mut out).ok()?;
        Ok(IPresentationFactory::from_raw(out))
    }
}

impl Direct {
    /// `texture` was made to be shown, see [`crate::glass::Canvas::draw_to_show`], and has no clear parts.
    pub fn of(dev: &Device, composition: &IDCompositionDevice, texture: &ID3D11Texture2D, (w, h): (u32, u32)) -> Result<Self> {
        // SAFETY: plain calls on objects made here. The handles are closed after all that uses them.
        unsafe {
            let factory = factory(dev)?;
            if factory.IsPresentationSupported() == 0 {
                return Err(E_NOTIMPL.into());
            }
            let manager = factory.CreatePresentationManager()?;
            let handle = Handle(DCompositionCreateSurfaceHandle((COMPOSITIONOBJECT_READ | COMPOSITIONOBJECT_WRITE) as u32, None)?);
            let surface = manager.CreatePresentationSurface(handle.0)?;
            let buffer = dev.with_dxgi(|| manager.AddBufferFromResource(texture))?;
            surface.SetBuffer(&buffer)?;
            surface.SetAlphaMode(DXGI_ALPHA_MODE_IGNORE)?;
            surface.SetSourceRect(&RECT { left: 0, top: 0, right: w as i32, bottom: h as i32 })?;
            dev.with_dxgi(|| manager.Present())?;
            let lost = Handle(manager.GetLostEvent()?);
            Ok(Self { content: composition.CreateSurfaceFromHandle(handle.0)?, lost, _parts: (surface, buffer, manager, handle) })
        }
    }

    /// Whether the compositor no longer shows it.
    pub fn is_lost(&self) -> bool {
        // SAFETY: our own handle; does not wait.
        unsafe { WaitForSingleObject(self.lost.0, 0) == WAIT_OBJECT_0 }
    }
}

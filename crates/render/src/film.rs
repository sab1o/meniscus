//! Pictures that Windows' film player writes and the window shows, on the one device of the process: nothing of a
//! film goes through memory.

use crate::Device;
use crate::glass::board::Board;
use windows::Win32::Graphics::Direct2D::Common::{D2D1_ALPHA_MODE_IGNORE, D2D1_PIXEL_FORMAT};
use windows::Win32::Graphics::Direct2D::{D2D1_BITMAP_PROPERTIES1, ID2D1Bitmap1};
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_SAMPLE_DESC};
use windows::Win32::Graphics::Dxgi::IDXGISurface;
use windows_core::{Error, Interface, Result};

/// What a film is shown from.
#[derive(Clone)]
pub struct Reel {
    pub texture: ID3D11Texture2D,
    pub size: (u32, u32),
}

// SAFETY: a texture of the free-threaded device, written and read under the device's lock only.
unsafe impl Send for Reel {}

impl Reel {
    pub fn new(dev: &Device, (w, h): (u32, u32)) -> Result<Self> {
        let desc = D3D11_TEXTURE2D_DESC {
            Width: w.max(1),
            Height: h.max(1),
            MipLevels: 1,
            ArraySize: 1,
            Format: DXGI_FORMAT_B8G8R8A8_UNORM,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Usage: D3D11_USAGE_DEFAULT,
            BindFlags: (D3D11_BIND_RENDER_TARGET.0 | D3D11_BIND_SHADER_RESOURCE.0) as u32,
            ..Default::default()
        };
        let mut out = None;
        // SAFETY: the description and the result outlive the call.
        unsafe { dev.d3d().CreateTexture2D(&desc, None, Some(&mut out)) }?;
        Ok(Self { texture: out.ok_or_else(Error::empty)?, size: (w.max(1), h.max(1)) })
    }
}

impl Device {
    /// The card itself, for what decodes films.
    pub fn card(&self) -> &ID3D11Device {
        self.d3d()
    }

    /// Runs `call` while nothing else of the process draws.
    pub fn alone<T>(&self, call: impl FnOnce() -> Result<T>) -> Result<T> {
        self.with_dxgi(call)
    }
}

impl Board {
    /// The picture as Direct2D draws it: whatever is written into it later is shown by the next frame.
    pub fn reel(&self, reel: &Reel) -> Result<ID2D1Bitmap1> {
        let props = D2D1_BITMAP_PROPERTIES1 {
            pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_IGNORE },
            dpiX: 96.0,
            dpiY: 96.0,
            ..Default::default()
        };
        // SAFETY: a texture of the same device.
        unsafe { self.ctx.CreateBitmapFromDxgiSurface(&reel.texture.cast::<IDXGISurface>()?, Some(&props)) }
    }
}

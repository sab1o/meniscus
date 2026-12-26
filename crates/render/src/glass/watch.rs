//! One screen, watched: Windows says when something on it changes and where, and hands over the picture on the
//! graphics card. Nothing is read back, and nothing runs while nothing changes.

use super::gpu::{Canvas, made};
use crate::Device;
use std::sync::Arc;
use windows::Win32::Foundation::RECT;
use windows::Win32::Graphics::Direct3D::D3D_DRIVER_TYPE_UNKNOWN;
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Graphics::Dxgi::*;
use windows_core::{Error, Interface, Result};

/// Waiting for a change locks the graphics device it is done with: watching has one of its own, on the same
/// card. Nearly all the time it takes to begin goes into this.
#[derive(Clone)]
pub struct Eyes {
    own: ID3D11Device,
    ctx: ID3D11DeviceContext,
}

// SAFETY: a free-threaded device; its context is used by one thread at a time, the one that watches.
unsafe impl Send for Eyes {}

impl Eyes {
    /// On the graphics card of `dev`.
    pub fn new(dev: &Device) -> Result<Self> {
        // SAFETY: plain creation calls.
        unsafe {
            let card = dev.d3d().cast::<IDXGIDevice>()?.GetAdapter()?;
            let (mut own, mut ctx) = (None, None);
            let flags = D3D11_CREATE_DEVICE_BGRA_SUPPORT | D3D11_CREATE_DEVICE_PREVENT_INTERNAL_THREADING_OPTIMIZATIONS;
            D3D11CreateDevice(&card, D3D_DRIVER_TYPE_UNKNOWN, Default::default(), flags, None, D3D11_SDK_VERSION, Some(&mut own), None, Some(&mut ctx))?;
            let (own, ctx) = (made(own)?, made(ctx)?);
            let _ = own.cast::<IDXGIDevice>()?.SetGPUThreadPriority(7);
            Ok(Self { own, ctx })
        }
    }

    /// Lets go of them for good. A driver keeps what a device had for the next one, until it is told to give it
    /// back: that is for the caller, with [`Device::trim`].
    pub fn end(self) {
        // SAFETY: nobody else has them any more.
        unsafe {
            self.ctx.ClearState();
            self.ctx.Flush();
            if let Ok(d) = self.own.cast::<IDXGIDevice3>() {
                d.Trim();
            }
        }
    }
}

pub struct Watch {
    dev: Device,
    own: ID3D11Device,
    ctx: ID3D11DeviceContext,
    from: IDXGIOutputDuplication,
    screen: RECT,
    /// The frame it has in hand.
    held: Option<ID3D11Texture2D>,
}

/// A frame in which something changed.
pub struct Changed {
    /// Where, in screen pixels.
    pub at: Vec<RECT>,
    /// When it was shown, by the performance counter.
    pub when: i64,
}

/// A piece of the screen on the graphics card, in memory that both devices see: one at a time has it.
pub struct Piece {
    writes: (ID3D11Texture2D, IDXGIKeyedMutex),
    reads: (ID3D11Texture2D, IDXGIKeyedMutex),
    /// Its place on the screen it is of, and its size.
    pub at: (u32, u32),
    pub size: (u32, u32),
}

// SAFETY: textures of free-threaded devices; whoever holds the mutex uses them.
unsafe impl Send for Piece {}
// SAFETY: as above.
unsafe impl Sync for Piece {}

/// Holds the piece until it goes.
struct Has<'a>(&'a IDXGIKeyedMutex);

impl<'a> Has<'a> {
    fn new(of: &'a IDXGIKeyedMutex) -> Result<Self> {
        // SAFETY: given back when this is dropped. The other side holds it for one copy.
        unsafe { of.AcquireSync(0, 100) }?;
        Ok(Self(of))
    }
}

impl Drop for Has<'_> {
    fn drop(&mut self) {
        // SAFETY: taken in `new`.
        let _ = unsafe { self.0.ReleaseSync(0) };
    }
}

impl Watch {
    /// Fails where the screen hangs on another graphics card, is turned, or may not be watched now.
    pub fn of(dev: &Device, eyes: Eyes, screen: RECT) -> Result<Self> {
        // SAFETY: plain queries and creation calls.
        unsafe {
            let card = dev.d3d().cast::<IDXGIDevice>()?.GetAdapter()?;
            let mut i = 0;
            loop {
                let output = card.EnumOutputs(i)?;
                i += 1;
                if output.GetDesc()?.DesktopCoordinates != screen {
                    continue;
                }
                let Eyes { own, ctx } = eyes;
                let from = output.cast::<IDXGIOutput1>()?.DuplicateOutput(&own)?;
                let desc = from.GetDesc();
                if desc.ModeDesc.Format != DXGI_FORMAT_B8G8R8A8_UNORM || ![DXGI_MODE_ROTATION_IDENTITY, DXGI_MODE_ROTATION_UNSPECIFIED].contains(&desc.Rotation) {
                    return Err(Error::from_hresult(DXGI_ERROR_UNSUPPORTED));
                }
                return Ok(Self { dev: dev.clone(), own, ctx, from, screen, held: None });
            }
        }
    }

    /// Waits for the next change, at most `ms`. None where only the pointer moved, or nothing.
    pub fn next(&mut self, ms: u32) -> Result<Option<Changed>> {
        self.let_go();
        let (mut info, mut frame) = (DXGI_OUTDUPL_FRAME_INFO::default(), None);
        // SAFETY: results into locals that outlive the calls; the lists are as long as is said.
        unsafe {
            match self.from.AcquireNextFrame(ms, &mut info, &mut frame) {
                Err(e) if e.code() == DXGI_ERROR_WAIT_TIMEOUT => return Ok(None),
                other => other?,
            }
            self.held = Some(frame.ok_or_else(Error::empty)?.cast()?);
            if info.LastPresentTime == 0 {
                return Ok(None);
            }
            let whole = RECT { left: 0, top: 0, right: self.screen.right - self.screen.left, bottom: self.screen.bottom - self.screen.top };
            let mut at = [RECT::default(); 64];
            let mut n = 0;
            let mut moved = [DXGI_OUTDUPL_MOVE_RECT::default(); 32];
            let mut m = 0;
            let known = self.from.GetFrameDirtyRects(size_of_val(&at) as u32, at.as_mut_ptr(), &mut n).is_ok()
                && self.from.GetFrameMoveRects(size_of_val(&moved) as u32, moved.as_mut_ptr(), &mut m).is_ok();
            let mut at = if known { at[..n as usize / size_of::<RECT>()].to_vec() } else { vec![whole] };
            at.extend(moved[..if known { m as usize / size_of::<DXGI_OUTDUPL_MOVE_RECT>() } else { 0 }].iter().map(|m| m.DestinationRect));
            for r in &mut at {
                *r = RECT { left: r.left + self.screen.left, top: r.top + self.screen.top, right: r.right + self.screen.left, bottom: r.bottom + self.screen.top };
            }
            Ok(Some(Changed { at, when: info.LastPresentTime }))
        }
    }

    /// What the frame in hand shows inside `area`, in screen pixels, written into `old` where that is of the same place.
    pub fn take(&self, area: RECT, old: Option<Arc<Piece>>) -> Result<Arc<Piece>> {
        let (held, s) = (self.held.as_ref().ok_or_else(Error::empty)?, self.screen);
        let r = RECT { left: area.left.clamp(s.left, s.right), top: area.top.clamp(s.top, s.bottom), right: area.right.clamp(s.left, s.right), bottom: area.bottom.clamp(s.top, s.bottom) };
        if r.right <= r.left || r.bottom <= r.top {
            return Err(Error::empty());
        }
        let (at, size) = (((r.left - s.left) as u32, (r.top - s.top) as u32), ((r.right - r.left) as u32, (r.bottom - r.top) as u32));
        let piece = match old {
            Some(o) if (o.at, o.size) == (at, size) => o,
            _ => Arc::new(self.piece(at, size)?),
        };
        let part = D3D11_BOX { left: at.0, top: at.1, front: 0, right: at.0 + size.0, bottom: at.1 + size.1, back: 1 };
        {
            let _has = Has::new(&piece.writes.1)?;
            // SAFETY: this thread's own context; the box was cut to the screen, and both have one format.
            unsafe { self.ctx.CopySubresourceRegion(&piece.writes.0, 0, 0, 0, 0, held, 0, Some(&part)) };
        }
        // SAFETY: as above. Else it would lie about until the next frame.
        unsafe { self.ctx.Flush() };
        Ok(piece)
    }

    fn piece(&self, at: (u32, u32), size: (u32, u32)) -> Result<Piece> {
        let desc = D3D11_TEXTURE2D_DESC {
            Width: size.0,
            Height: size.1,
            MipLevels: 1,
            ArraySize: 1,
            Format: DXGI_FORMAT_B8G8R8A8_UNORM,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Usage: D3D11_USAGE_DEFAULT,
            BindFlags: (D3D11_BIND_RENDER_TARGET.0 | D3D11_BIND_SHADER_RESOURCE.0) as u32,
            MiscFlags: D3D11_RESOURCE_MISC_SHARED_KEYEDMUTEX.0 as u32,
            ..Default::default()
        };
        // SAFETY: descriptions and results outlive the calls; the handle belongs to the texture.
        unsafe {
            let (mut mine, mut theirs) = (None, None::<ID3D11Texture2D>);
            self.own.CreateTexture2D(&desc, None, Some(&mut mine))?;
            let mine: ID3D11Texture2D = made(mine)?;
            self.dev.d3d().OpenSharedResource(mine.cast::<IDXGIResource>()?.GetSharedHandle()?, &mut theirs)?;
            let theirs = made(theirs)?;
            Ok(Piece { writes: (mine.clone(), mine.cast()?), reads: (theirs.clone(), theirs.cast()?), at, size })
        }
    }

    pub fn let_go(&mut self) {
        if self.held.take().is_some() {
            // SAFETY: the frame acquired last.
            let _ = unsafe { self.from.ReleaseFrame() };
        }
    }
}

impl Drop for Watch {
    fn drop(&mut self) {
        self.let_go();
    }
}

impl Canvas {
    /// Lays a piece of the screen over the same place of this picture of all of it.
    pub fn lay(&self, dev: &Device, piece: &Piece) -> Result<()> {
        let (size, (x, y), (w, h)) = (self.size(), piece.at, piece.size);
        if x + w > size.0 || y + h > size.1 {
            return Err(Error::empty());
        }
        dev.with_dxgi(|| {
            let _has = Has::new(&piece.reads.1)?;
            // SAFETY: under the device's lock; the piece lies inside, and both have one format.
            unsafe {
                let ctx = dev.d3d().GetImmediateContext()?;
                ctx.CopySubresourceRegion(&self.shown.view.GetResource()?, 0, x, y, 0, &piece.reads.0, 0, None);
                ctx.GenerateMips(&self.shown.view);
            }
            Ok(())
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "a measurement; watches the main screen for a moment"]
    fn how_soon() {
        use windows::Win32::UI::WindowsAndMessaging::{GetSystemMetrics, SM_CXSCREEN, SM_CYSCREEN};
        let dev = Device::new().unwrap();
        // SAFETY: plain queries.
        let screen = unsafe { RECT { left: 0, top: 0, right: GetSystemMetrics(SM_CXSCREEN), bottom: GetSystemMetrics(SM_CYSCREEN) } };
        for _ in 0..5 {
            let t = std::time::Instant::now();
            let eyes = Eyes::new(&dev).unwrap();
            let made = t.elapsed();
            let w = Watch::of(&dev, eyes, screen).unwrap();
            println!("its device {made:.1?}, watches after {:.1?}", t.elapsed());
            drop(w);
        }
    }
}

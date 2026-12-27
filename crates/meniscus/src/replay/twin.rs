//! The second copy Windows keeps of a screen for whoever asks. Nobody is told when it changed: waiting for that would
//! hold the whole graphics device, so it is asked without waiting when the next picture is due. The pointer is not in
//! it. It is drawn into the copy, and what was there is put back before the copy is.

use super::film::gone;
use super::now;
use windows::Win32::Graphics::Direct3D::D3D11_PRIMITIVE_TOPOLOGY_TRIANGLELIST;
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Graphics::Dxgi::*;
use windows::Win32::Graphics::Gdi::HMONITOR;
use windows::Win32::System::Performance::QueryPerformanceFrequency;
use windows_core::{Interface, Result};

/// So long after Windows took the copy away (a locked screen, a question of the administrator, a game that takes the
/// whole screen) it is asked for again, in Windows' 100 ns.
const AGAIN: i64 = 2_000_000;

/// The pointer as the shader wants it: twice as wide as it is, what lies over the screen beside what turns its bits.
struct Shape {
    size: (u32, u32),
    px: Vec<u8>,
}

/// `kind`, `size` and `pitch` as Windows says them with the bytes.
fn shape(kind: u32, (w, h): (u32, u32), pitch: u32, from: &[u8]) -> Option<Shape> {
    let mono = kind == DXGI_OUTDUPL_POINTER_SHAPE_TYPE_MONOCHROME.0 as u32;
    // Of one colour: two pictures of single bits, one above the other.
    let h = if mono { h / 2 } else { h };
    let rows = if mono { 2 * h } else { h } as usize;
    let least = if mono { w.div_ceil(8) } else { w * 4 };
    if w == 0 || h == 0 || w > 2048 || h > 2048 || pitch < least || from.len() < rows * pitch as usize {
        return None;
    }
    let mut px = vec![0; (w * 2 * h * 4) as usize];
    for y in 0..h as usize {
        for x in 0..w as usize {
            let (over, turns) = if mono {
                let bit = |row: usize| from[row * pitch as usize + x / 8] >> (7 - x % 8) & 1 != 0;
                match (bit(y), bit(y + h as usize)) {
                    (false, white) => (if white { [255; 4] } else { [0, 0, 0, 255] }, [0; 4]),
                    (true, turn) => ([0; 4], if turn { [255, 255, 255, 0] } else { [0; 4] }),
                }
            } else {
                let i = y * pitch as usize + x * 4;
                let [b, g, r, a] = [from[i], from[i + 1], from[i + 2], from[i + 3]];
                match kind == DXGI_OUTDUPL_POINTER_SHAPE_TYPE_MASKED_COLOR.0 as u32 {
                    true if a != 0 => ([0; 4], [b, g, r, 0]),
                    true => ([b, g, r, 255], [0; 4]),
                    false => ([b, g, r, a], [0; 4]),
                }
            };
            let to = (y * w as usize * 2 + x) * 4;
            px[to..to + 4].copy_from_slice(&over);
            let to = to + w as usize * 4;
            px[to..to + 4].copy_from_slice(&turns);
        }
    }
    Some(Shape { size: (w, h), px })
}

/// What of a pointer at `at` lies on the screen: left, top, right, bottom.
fn seen(at: (i32, i32), size: (u32, u32), screen: (u32, u32)) -> Option<(u32, u32, u32, u32)> {
    let (l, t) = (at.0.max(0), at.1.max(0));
    let (r, b) = ((at.0 + size.0 as i32).min(screen.0 as i32), (at.1 + size.1 as i32).min(screen.1 as i32));
    (l < r && t < b).then_some((l as u32, t as u32, r as u32, b as u32))
}

/// Draws the pointer.
struct Pen {
    dev: ID3D11Device,
    ctx: ID3D11DeviceContext1,
    state: ID3DDeviceContextState,
    vertex: ID3D11VertexShader,
    pixel: ID3D11PixelShader,
    place: ID3D11Buffer,
    /// The pointer as it is now, and what the screen has below it.
    now: Option<(ID3D11ShaderResourceView, ID3D11Texture2D, ID3D11ShaderResourceView, (u32, u32))>,
}

impl Pen {
    fn new(dev: &ID3D11Device) -> Result<Self> {
        // SAFETY: descriptions and results outlive the calls.
        unsafe {
            let (mut vertex, mut pixel, mut place, mut state) = (None, None, None, None);
            dev.CreateVertexShader(include_bytes!("pointer.vs.cso"), None, Some(&mut vertex))?;
            dev.CreatePixelShader(include_bytes!("pointer.ps.cso"), None, Some(&mut pixel))?;
            let desc = D3D11_BUFFER_DESC { ByteWidth: 32, Usage: D3D11_USAGE_DEFAULT, BindFlags: D3D11_BIND_CONSTANT_BUFFER.0 as u32, ..Default::default() };
            dev.CreateBuffer(&desc, None, Some(&mut place))?;
            dev.cast::<ID3D11Device1>()?.CreateDeviceContextState(0, &[dev.GetFeatureLevel()], D3D11_SDK_VERSION, &ID3D11Device::IID, None, Some(&mut state))?;
            Ok(Self {
                dev: dev.clone(),
                ctx: dev.GetImmediateContext()?.cast()?,
                state: state.ok_or_else(gone)?,
                vertex: vertex.ok_or_else(gone)?,
                pixel: pixel.ok_or_else(gone)?,
                place: place.ok_or_else(gone)?,
                now: None,
            })
        }
    }

    fn picture(&self, (w, h): (u32, u32), px: Option<&[u8]>) -> Result<(ID3D11Texture2D, ID3D11ShaderResourceView)> {
        let desc = D3D11_TEXTURE2D_DESC { Width: w, Height: h, MipLevels: 1, ArraySize: 1, Format: DXGI_FORMAT_B8G8R8A8_UNORM, SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 }, Usage: D3D11_USAGE_DEFAULT, BindFlags: D3D11_BIND_SHADER_RESOURCE.0 as u32, ..Default::default() };
        let first = px.map(|p| D3D11_SUBRESOURCE_DATA { pSysMem: p.as_ptr().cast(), SysMemPitch: w * 4, SysMemSlicePitch: 0 });
        // SAFETY: the bytes are as many as the description says (`shape`), and outlive the call.
        unsafe {
            let (mut texture, mut view) = (None, None);
            self.dev.CreateTexture2D(&desc, first.as_ref().map(|f| &raw const *f), Some(&mut texture))?;
            let texture = texture.ok_or_else(gone)?;
            self.dev.CreateShaderResourceView(&texture, None, Some(&mut view))?;
            Ok((texture, view.ok_or_else(gone)?))
        }
    }

    fn takes(&mut self, s: Option<Shape>) -> Result<()> {
        if let Some(s) = s {
            let shape = self.picture((s.size.0 * 2, s.size.1), Some(&s.px))?.1;
            // The scratch surface is overwritten before every use.
            let (below, view) = match self.now.take() {
                Some((_, below, view, size)) if size == s.size => (below, view),
                _ => self.picture(s.size, None)?,
            };
            self.now = Some((shape, below, view, s.size));
        } else {
            self.now = None;
        }
        Ok(())
    }

    /// Does `then` while the pointer is in the picture.
    fn over(&self, on: &ID3D11Texture2D, size: (u32, u32), at: (i32, i32), then: impl FnOnce() -> Result<()>) -> Result<()> {
        let Some((shape, below, view, is)) = &self.now else { return then() };
        let Some((l, t, r, b)) = seen(at, *is, size) else { return then() };
        let (w, h) = (r - l, b - t);
        // SAFETY: textures of one device, boxes that lie within both. What was set on the device is set again.
        unsafe {
            let mut target = None;
            self.dev.CreateRenderTargetView(on, None, Some(&mut target))?;
            self.ctx.CopySubresourceRegion(below, 0, 0, 0, 0, on, 0, Some(&D3D11_BOX { left: l, top: t, front: 0, right: r, bottom: b, back: 1 }));
            let place = [l as i32, t as i32, at.0, at.1, is.0 as i32, 0, 0, 0];
            self.ctx.UpdateSubresource(&self.place, 0, None, place.as_ptr().cast(), 0, 0);
            let mut was = None;
            self.ctx.SwapDeviceContextState(&self.state, Some(&mut was));
            self.ctx.IASetPrimitiveTopology(D3D11_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
            self.ctx.VSSetShader(&self.vertex, None);
            self.ctx.PSSetShader(&self.pixel, None);
            self.ctx.PSSetConstantBuffers(0, Some(&[Some(self.place.clone())]));
            self.ctx.PSSetShaderResources(0, Some(&[Some(view.clone()), Some(shape.clone())]));
            // The triangle covers the whole picture, the box is what is drawn of it.
            self.ctx.RSSetViewports(Some(&[D3D11_VIEWPORT { TopLeftX: l as f32, TopLeftY: t as f32, Width: w as f32, Height: h as f32, MinDepth: 0.0, MaxDepth: 1.0 }]));
            self.ctx.OMSetRenderTargets(Some(&[target]), None);
            self.ctx.Draw(3, 0);
            self.ctx.OMSetRenderTargets(None, None);
            self.ctx.PSSetShaderResources(0, Some(&[None, None]));
            if let Some(was) = was {
                self.ctx.SwapDeviceContextState(&was, None);
            }
            let done = then();
            self.ctx.CopySubresourceRegion(on, 0, l, t, 0, below, 0, Some(&D3D11_BOX { left: 0, top: 0, front: 0, right: w, bottom: h, back: 1 }));
            done
        }
    }
}

/// The copy while it is ours, given back whatever happens.
struct Held<'a>(&'a IDXGIOutputDuplication);

impl Drop for Held<'_> {
    fn drop(&mut self) {
        // SAFETY: made only after one was handed over.
        let _ = unsafe { self.0.ReleaseFrame() };
    }
}

pub(super) struct Twin {
    dev: ID3D11Device,
    screen: IDXGIOutput1,
    copy: Option<IDXGIOutputDuplication>,
    again: i64,
    size: (u32, u32),
    pen: Pen,
    at: Option<(i32, i32)>,
    first: bool,
    cursor: Option<Cursor>,
}

#[derive(PartialEq)]
struct Cursor {
    kind: u32,
    size: (u32, u32),
    pitch: u32,
    bytes: Vec<u8>,
}

impl Twin {
    pub fn of(dev: &ID3D11Device, card: &IDXGIAdapter, screen: HMONITOR) -> Result<Self> {
        // SAFETY: plain queries.
        let screen = unsafe { (0..).map_while(|n| card.EnumOutputs(n).ok()).find(|o| o.GetDesc().is_ok_and(|d| d.Monitor == screen)) }.ok_or_else(gone)?;
        // SAFETY: the same.
        if let Ok(desc) = screen.cast::<IDXGIOutput6>().and_then(|s| unsafe { s.GetDesc1() })
            && desc.ColorSpace != DXGI_COLOR_SPACE_RGB_FULL_G22_NONE_P709
        {
            return Err(gone());
        }
        let mut twin = Self { dev: dev.clone(), screen: screen.cast()?, copy: None, again: 0, size: (0, 0), pen: Pen::new(dev)?, at: None, first: true, cursor: None };
        twin.size = twin.open()?;
        Ok(twin)
    }

    pub fn size(&self) -> (u32, u32) {
        self.size
    }

    /// While Windows has taken the desktop away, waking before the next
    /// DuplicateOutput attempt cannot yield a picture.
    pub fn retry_at(&self) -> Option<i64> {
        self.copy.is_none().then_some(self.again)
    }

    #[cfg(test)]
    pub fn lose(&mut self) {
        self.copy = None;
    }

    /// Whether the pointer is on the screen, and how large it is.
    #[cfg(test)]
    pub fn points(&self) -> (bool, Option<(u32, u32)>) {
        (self.at.is_some(), self.pen.now.as_ref().map(|n| n.3))
    }

    fn open(&mut self) -> Result<(u32, u32)> {
        // SAFETY: plain calls.
        unsafe {
            let copy = self.screen.DuplicateOutput(&self.dev)?;
            let is = copy.GetDesc();
            if is.Rotation != DXGI_MODE_ROTATION_IDENTITY && is.Rotation != DXGI_MODE_ROTATION_UNSPECIFIED {
                return Err(gone());
            }
            self.copy = Some(copy);
            self.first = true;
            Ok((is.ModeDesc.Width, is.ModeDesc.Height))
        }
    }

    /// Hands the picture over if there is a new one, with the time at which the screen showed it.
    pub fn look(&mut self, then: impl FnOnce(&ID3D11Texture2D, i64) -> Result<()>) -> Result<Option<i64>> {
        let Some(copy) = self.copy.clone() else {
            let t = now();
            // What was filmed so far stays, unless the screen has another size now.
            if t >= self.again {
                self.again = t + AGAIN;
                if self.open().is_ok_and(|size| size != self.size) {
                    return Err(gone());
                }
            }
            return Ok(None);
        };
        let (mut is, mut got) = (DXGI_OUTDUPL_FRAME_INFO::default(), None);
        // SAFETY: results that outlive the call. Not a moment of waiting.
        match unsafe { copy.AcquireNextFrame(0, &mut is, &mut got) } {
            Err(e) if e.code() == DXGI_ERROR_WAIT_TIMEOUT => return Ok(None),
            Err(e) if e.code() == DXGI_ERROR_ACCESS_LOST => {
                (self.copy, self.again) = (None, 0);
                return Ok(None);
            }
            other => other?,
        }
        let _held = Held(&copy);
        let before = self.at;
        if is.LastMouseUpdateTime != 0 {
            self.at = is.PointerPosition.Visible.as_bool().then_some((is.PointerPosition.Position.x, is.PointerPosition.Position.y));
        }
        let mut unchanged = is.PointerShapeBufferSize == 0;
        if is.PointerShapeBufferSize > 0 {
            let mut px = vec![0u8; is.PointerShapeBufferSize as usize];
            let (mut n, mut s) = (0, DXGI_OUTDUPL_POINTER_SHAPE_INFO::default());
            // SAFETY: as much room as it asked for.
            if unsafe { copy.GetFramePointerShape(px.len() as u32, px.as_mut_ptr().cast(), &mut n, &mut s) }.is_ok() {
                let cursor = Cursor { kind: s.Type, size: (s.Width, s.Height), pitch: s.Pitch, bytes: px };
                unchanged = self.cursor.as_ref() == Some(&cursor);
                if !unchanged {
                    self.pen.takes(shape(cursor.kind, cursor.size, cursor.pitch, &cursor.bytes))?;
                    // Do not retain unusually large accessibility cursors on the CPU.
                    self.cursor = (cursor.bytes.len() <= 16384).then_some(cursor);
                }
            }
        }
        if !self.first && before == self.at && pointer_only(&is, unchanged) {
            return Ok(None);
        }
        let shown = is.LastPresentTime.max(is.LastMouseUpdateTime);
        let picture: ID3D11Texture2D = got.ok_or_else(gone)?.cast()?;
        let at = if shown == 0 { now() } else { ticks(shown) };
        match self.at {
            Some(p) => self.pen.over(&picture, self.size, p, || then(&picture, at))?,
            None => then(&picture, at)?,
        }
        self.first = false;
        Ok(Some(at))
    }
}

fn pointer_only(info: &DXGI_OUTDUPL_FRAME_INFO, unchanged: bool) -> bool {
    unchanged && info.LastMouseUpdateTime != 0 && info.LastPresentTime == 0 && info.AccumulatedFrames == 0 && info.TotalMetadataBufferSize == 0
}

/// A count of Windows' clock in 100 ns.
fn ticks(n: i64) -> i64 {
    let mut a = 1;
    // SAFETY: one number.
    let _ = unsafe { QueryPerformanceFrequency(&mut a) };
    (i128::from(n) * 10_000_000 / i128::from(a)) as i64
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::Foundation::HMODULE;
    use windows::Win32::Graphics::Direct3D::D3D_DRIVER_TYPE_WARP;

    #[test]
    fn a_mouse_notification_must_not_hide_a_new_picture_or_cursor() {
        let mut info = DXGI_OUTDUPL_FRAME_INFO { LastMouseUpdateTime: 1, ..Default::default() };
        assert!(pointer_only(&info, true));
        info.LastPresentTime = 1;
        assert!(!pointer_only(&info, true));
        info.LastPresentTime = 0;
        info.PointerShapeBufferSize = 16;
        assert!(!pointer_only(&info, false));
        assert!(pointer_only(&info, true));
        info.TotalMetadataBufferSize = 1;
        assert!(!pointer_only(&info, true));
    }

    #[test]
    fn a_pointer_of_each_kind_is_read() {
        // Eight wide, one high: black, white, clear and turned over, two of each.
        let mono = shape(1, (8, 2), 1, &[0b0000_1111, 0b0011_0011]).unwrap();
        assert_eq!(mono.size, (8, 1));
        let of = |s: &Shape, x: usize| -> [u8; 4] { s.px[x * 4..x * 4 + 4].try_into().unwrap() };
        assert_eq!([0, 2, 4, 6].map(|x| of(&mono, x)), [[0, 0, 0, 255], [255; 4], [0; 4], [0; 4]]);
        assert_eq!([0, 2, 4, 6].map(|x| of(&mono, x + 8)), [[0; 4], [0; 4], [0; 4], [255, 255, 255, 0]]);
        let colour = shape(2, (1, 1), 4, &[1, 2, 3, 128]).unwrap();
        assert_eq!((of(&colour, 0), of(&colour, 1)), ([1, 2, 3, 128], [0; 4]));
        let masked = shape(4, (2, 1), 8, &[1, 2, 3, 0, 4, 5, 6, 255]).unwrap();
        assert_eq!([0, 1, 2, 3].map(|x| of(&masked, x)), [[1, 2, 3, 255], [0; 4], [0; 4], [4, 5, 6, 0]]);
        // Fewer bytes than it says.
        assert!(shape(2, (2, 2), 8, &[0; 15]).is_none() && shape(2, (2, 2), 4, &[0; 16]).is_none() && shape(1, (8, 1), 1, &[0]).is_none());
    }

    #[test]
    fn a_pointer_ends_at_the_edge_of_the_screen() {
        assert_eq!(seen((10, 20), (32, 32), (100, 100)), Some((10, 20, 42, 52)));
        assert_eq!(seen((-10, 90), (32, 32), (100, 100)), Some((0, 90, 22, 100)));
        assert_eq!(seen((-32, 0), (32, 32), (100, 100)), None);
        assert_eq!(seen((100, 0), (32, 32), (100, 100)), None);
    }

    /// Drawn by the processor: the same on every PC.
    #[test]
    fn a_pointer_is_drawn_and_leaves_no_trace() {
        const N: u32 = 16;
        let (mut dev, mut ctx) = (None, None);
        // SAFETY: descriptions and results outlive the calls; what is read was mapped.
        unsafe {
            D3D11CreateDevice(None, D3D_DRIVER_TYPE_WARP, HMODULE::default(), D3D11_CREATE_DEVICE_BGRA_SUPPORT, None, D3D11_SDK_VERSION, Some(&mut dev), None, Some(&mut ctx)).unwrap();
            let (dev, ctx) = (dev.unwrap(), ctx.unwrap());
            let screen: Vec<u8> = (0..N * N).flat_map(|i| [(i * 7) as u8, (i * 13) as u8, (i * 29) as u8, 255]).collect();
            let desc = D3D11_TEXTURE2D_DESC { Width: N, Height: N, MipLevels: 1, ArraySize: 1, Format: DXGI_FORMAT_B8G8R8A8_UNORM, SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 }, Usage: D3D11_USAGE_DEFAULT, BindFlags: (D3D11_BIND_RENDER_TARGET.0 | D3D11_BIND_SHADER_RESOURCE.0) as u32, ..Default::default() };
            let first = D3D11_SUBRESOURCE_DATA { pSysMem: screen.as_ptr().cast(), SysMemPitch: N * 4, SysMemSlicePitch: 0 };
            let mut on = None;
            dev.CreateTexture2D(&desc, Some(&first), Some(&mut on)).unwrap();
            let on = on.unwrap();
            let near = D3D11_TEXTURE2D_DESC { Usage: D3D11_USAGE_STAGING, BindFlags: 0, CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32, ..desc };
            let read = || {
                let mut to = None;
                dev.CreateTexture2D(&near, None, Some(&mut to)).unwrap();
                let to = to.unwrap();
                ctx.CopyResource(&to, &on);
                let mut map = Default::default();
                ctx.Map(&to, 0, D3D11_MAP_READ, 0, Some(&mut map)).unwrap();
                let px: Vec<u8> = (0..N as usize).flat_map(|y| std::slice::from_raw_parts(map.pData.cast::<u8>().add(y * map.RowPitch as usize), N as usize * 4).to_vec()).collect();
                ctx.Unmap(&to, 0);
                px
            };
            let mut pen = Pen::new(&dev).unwrap();
            for (kind, alpha) in [(2, [0, 90, 255]), (4, [0, 255, 255])] {
                let px: Vec<u8> = (0..36).flat_map(|i| [i * 5, 200 - i, i * 3, alpha[i as usize % 3]]).collect();
                pen.takes(shape(kind, (6, 6), 24, &px)).unwrap();
                for at in [(4, 5), (-3, -2), (13, 14), (40, 40)] {
                    let mut drawn = Vec::new();
                    pen.over(&on, (N, N), at, || {
                        drawn = read();
                        Ok(())
                    })
                    .unwrap();
                    for y in 0..N as i32 {
                        for x in 0..N as i32 {
                            let i = ((y * N as i32 + x) * 4) as usize;
                            let (u, v) = (x - at.0, y - at.1);
                            for c in 0..3 {
                                let was = screen[i + c];
                                let wants = if (0..6).contains(&u) && (0..6).contains(&v) {
                                    let p = ((v * 6 + u) * 4) as usize;
                                    match (kind, px[p + 3]) {
                                        (4, 0) => px[p + c],
                                        (4, _) => was ^ px[p + c],
                                        (_, a) => (f32::from(was) + (f32::from(px[p + c]) - f32::from(was)) * f32::from(a) / 255.0).round() as u8,
                                    }
                                } else {
                                    was
                                };
                                assert!(drawn[i + c].abs_diff(wants) <= 1, "{kind} at {at:?}, {x} {y}: {} for {wants}", drawn[i + c]);
                            }
                        }
                    }
                    assert_eq!(read(), screen, "{kind} at {at:?} left something");
                }
            }
        }
    }
}

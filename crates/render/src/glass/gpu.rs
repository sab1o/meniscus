//! The glass shader on the process's shared Direct3D device, and the textures it reads.

use super::geometry::Rect;
use super::recipe::{Recipe, Thumb};
use crate::Device;
use std::sync::Arc;
use windows::Win32::Foundation::RECT;
use windows::Win32::Graphics::Direct2D::Common::{D2D_RECT_F, D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_PIXEL_FORMAT};
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::Direct3D::D3D11_PRIMITIVE_TOPOLOGY_TRIANGLELIST;
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Graphics::Dxgi::{IDXGIResource1, IDXGISurface};
use windows::Win32::Graphics::Gdi::*;
use windows_core::{Error, Interface, Result};

/// The shader's constants, in its order. Lengths are in DIPs.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct Frame {
    pub boxes: [[f32; 4]; 2],
    pub forms: [[f32; 4]; 2],
    pub mood: [f32; 4],
    pub tint: [f32; 4],
    pub material: [f32; 4],
    pub around: [f32; 4],
    pub behind: [f32; 4],
    pub from_map: [f32; 4],
    pub into_map: [f32; 4],
    pub fade: [f32; 4],
    pub touch: [f32; 4],
    pub flight: [f32; 4],
}

impl Frame {
    /// One or two shapes of a glass, each with its corner radius. `there`: how much of the glass is there.
    pub fn new(look: &Recipe, shapes: [Option<(Rect, f32)>; 2], merge: f32, scale: f32, there: f32, opacity: f32) -> Self {
        let (mut boxes, mut forms) = ([[0.0; 4]; 2], [[0.0; 4]; 2]);
        for (i, (r, round)) in shapes.into_iter().enumerate().filter_map(|(i, s)| Some((i, s.filter(|s| s.0.shorter() > 0.0)?))) {
            let (c, short) = (r.center(), r.shorter());
            let [bevel, bend] = look.bevel(short);
            boxes[i] = [c.x, c.y, r.w / 2.0, r.h / 2.0];
            forms[i] = [round.clamp(0.0, short / 2.0), bevel, bend, short];
        }
        let [soft, wide, share, calm] = look.blurs();
        let lens = look.lens > 0.0;
        Self {
            boxes,
            forms,
            mood: [look.regular, look.shade, look.solid, if lens { look.lens } else { there }],
            tint: look.tint,
            material: [if lens { look.frost } else { soft }, if lens { look.around() } else { wide }, look.shine, if look.thumb == Thumb::Mark { 0.0 } else { 1.0 }],
            around: [look.shadow, merge, scale, opacity],
            flight: [0.0, share, if !lens { 0.0 } else if look.thumb == Thumb::Mark { look.fringe * look.lens } else { 0.25 * look.fringe }, calm],
            ..Default::default()
        }
    }
}

pub(super) fn made<T>(made: Option<T>) -> Result<T> {
    made.ok_or_else(Error::empty)
}

pub(super) fn texture(dev: &Device, w: u32, h: u32, mips: bool) -> Result<ID3D11Texture2D> {
    texture_for(dev, w, h, mips, 0)
}

/// What the compositor needs to show a texture of ours.
const TO_SHOW: u32 = (D3D11_RESOURCE_MISC_SHARED.0 | D3D11_RESOURCE_MISC_SHARED_NTHANDLE.0) as u32;

fn texture_for(dev: &Device, w: u32, h: u32, mips: bool, more: u32) -> Result<ID3D11Texture2D> {
    let desc = D3D11_TEXTURE2D_DESC {
        Width: w.max(1),
        Height: h.max(1),
        MipLevels: if mips { 0 } else { 1 },
        ArraySize: 1,
        Format: DXGI_FORMAT_B8G8R8A8_UNORM,
        SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
        Usage: D3D11_USAGE_DEFAULT,
        BindFlags: (D3D11_BIND_RENDER_TARGET.0 | D3D11_BIND_SHADER_RESOURCE.0) as u32,
        MiscFlags: more | if mips { D3D11_RESOURCE_MISC_GENERATE_MIPS.0 as u32 } else { 0 },
        ..Default::default()
    };
    let mut out = None;
    // SAFETY: the description and the result outlive the call.
    dev.check(unsafe { dev.d3d().CreateTexture2D(&desc, None, Some(&mut out)) })?;
    made(out)
}

pub(super) fn view(dev: &Device, texture: &ID3D11Texture2D) -> Result<ID3D11ShaderResourceView> {
    let mut out = None;
    // SAFETY: a view of a texture made with the shader resource flag.
    dev.check(unsafe { dev.d3d().CreateShaderResourceView(texture, None, Some(&mut out)) })?;
    made(out)
}

/// A texture the glass can sample at any size. It is finished before it is handed over and never
/// written again.
#[derive(Clone)]
pub(super) struct Shown {
    pub view: ID3D11ShaderResourceView,
    pub size: (u32, u32),
}

// SAFETY: views of the free-threaded device's textures, used under the device's lock.
unsafe impl Send for Shown {}

/// The screen inside one box, held where GDI copied it to: no second copy of it is made.
pub struct Shot {
    section: HBITMAP,
    bits: *const u8,
    len: usize,
}

// SAFETY: a section of this process and its bits, finished when it is handed on; only read after that.
unsafe impl Send for Shot {}

impl std::ops::Deref for Shot {
    type Target = [u8];

    fn deref(&self) -> &[u8] {
        // SAFETY: the section lives as long as this does.
        unsafe { std::slice::from_raw_parts(self.bits, self.len) }
    }
}

impl Drop for Shot {
    fn drop(&mut self) {
        // SAFETY: our own section, selected into nothing.
        let _ = unsafe { DeleteObject(self.section.into()) };
    }
}

/// The screen inside `area` now, as BGRA.
pub fn shoot(area: RECT) -> Option<Shot> {
    let (w, h) = (area.right - area.left, area.bottom - area.top);
    if w <= 0 || h <= 0 {
        return None;
    }
    // SAFETY: GDI objects made, used and released here; the section goes on to the caller.
    unsafe {
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w,
                biHeight: -h,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let screen = GetDC(None);
        let memory = CreateCompatibleDC(Some(screen));
        let mut bits = std::ptr::null_mut();
        let out = CreateDIBSection(Some(screen), &info, DIB_RGB_COLORS, &mut bits, None, 0).ok().and_then(|section| {
            let shot = Shot { section, bits: bits.cast(), len: w as usize * h as usize * 4 };
            let old = SelectObject(memory, section.into());
            let copied = BitBlt(memory, 0, 0, w, h, Some(screen), area.left, area.top, SRCCOPY | CAPTUREBLT);
            let _ = GdiFlush();
            SelectObject(memory, old);
            copied.is_ok().then_some(shot)
        });
        let _ = DeleteDC(memory);
        ReleaseDC(None, screen);
        out
    }
}

/// [`shoot`] as a list of bytes of its own, to change or keep.
pub fn grab(area: RECT) -> Option<Vec<u8>> {
    shoot(area).map(|s| s.to_vec())
}

/// The screen inside `area` now, cut to its monitor.
fn of_screen(dev: &Device, area: RECT) -> Result<Shown> {
    // SAFETY: monitor queries, then GDI objects made, used and released here. The section's
    // bits are read while the section lives.
    unsafe {
        let monitor = MonitorFromRect(&area, MONITOR_DEFAULTTONEAREST);
        let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
        GetMonitorInfoW(monitor, &mut info).ok()?;
        let m = info.rcMonitor;
        let (left, top) = (area.left.clamp(m.left, m.right - 1), area.top.clamp(m.top, m.bottom - 1));
        let (w, h) = ((area.right.min(m.right) - left).max(1), (area.bottom.min(m.bottom) - top).max(1));
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w,
                biHeight: -h,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let screen = GetDC(None);
        let memory = CreateCompatibleDC(Some(screen));
        let mut bits = std::ptr::null_mut();
        let taken = CreateDIBSection(Some(screen), &info, DIB_RGB_COLORS, &mut bits, None, 0).and_then(|section| {
            let old = SelectObject(memory, section.into());
            let copied = BitBlt(memory, 0, 0, w, h, Some(screen), left, top, SRCCOPY | CAPTUREBLT);
            let _ = GdiFlush();
            let shown = copied.and_then(|()| {
                let pixels = std::slice::from_raw_parts(bits.cast::<u8>(), (w * h * 4) as usize);
                upload(dev, w as u32, h as u32, pixels)
            });
            SelectObject(memory, old);
            let _ = DeleteObject(section.into());
            shown
        });
        let _ = DeleteDC(memory);
        ReleaseDC(None, screen);
        taken
    }
}

/// Photos of the screen have so many rows more that every smaller size halves them evenly: a part of one that
/// begins at a multiple of this has the same smaller sizes as all of it. The last row fills them.
const EVEN: u32 = 64;

/// The rows of the texture of a picture, with those that only fill it.
pub(super) fn rows(shown: &Shown) -> Result<u32> {
    form(shown).map(|f| f.0)
}

/// The same, and whether it has its smaller sizes, which blurred glass reads.
pub(super) fn form(shown: &Shown) -> Result<(u32, bool)> {
    let mut desc = D3D11_TEXTURE2D_DESC::default();
    // SAFETY: a query of our own texture into a local.
    unsafe { shown.view.GetResource()?.cast::<ID3D11Texture2D>()?.GetDesc(&mut desc) };
    Ok((desc.Height, desc.MipLevels > 1))
}

fn upload(dev: &Device, w: u32, h: u32, bgra: &[u8]) -> Result<Shown> {
    assert!(bgra.len() >= (w * h * 4) as usize);
    let texture = texture(dev, w, h.next_multiple_of(EVEN), true)?;
    let view = view(dev, &texture)?;
    let shown = Shown { view, size: (w, h) };
    write(dev, &shown, (0, 0), (w, h), bgra)?;
    Ok(shown)
}

/// Writes `w` by `h` pixels at `x`, `y` and makes the smaller sizes of the picture anew. A photo of a whole
/// screen goes in parts, each one there before the next: see [`Device::landed`].
fn write(dev: &Device, shown: &Shown, (x, y): (u32, u32), (w, h): (u32, u32), bgra: &[u8]) -> Result<()> {
    const PART: u32 = 1 << 20;
    assert!(bgra.len() >= w as usize * h as usize * 4);
    // SAFETY: a plain query of our own view.
    let texture = dev.check(unsafe { shown.view.GetResource() })?;
    let spare = if y + h == shown.size.1 { self::rows(shown)? - shown.size.1 } else { 0 };
    let rows = (PART / (w * 4).max(1)).max(1);
    for top in (0..h).step_by(rows as usize) {
        let end = (top + rows).min(h);
        dev.with_dxgi(|| {
            // SAFETY: under the device's lock; the box lies in the texture and the pixels fill it.
            unsafe {
                let to = D3D11_BOX { left: x, top: y + top, front: 0, right: x + w, bottom: y + end, back: 1 };
                let from = bgra.as_ptr().add(top as usize * w as usize * 4);
                dev.d3d().GetImmediateContext()?.UpdateSubresource(&texture, 0, Some(&to), from.cast(), w * 4, 0);
            }
            Ok(())
        })?;
        if end < h {
            dev.landed();
        }
    }
    let last = &bgra[(h as usize - 1) * w as usize * 4..][..w as usize * 4];
    dev.with_dxgi(|| {
        // SAFETY: as above; the box is as large as what fills it.
        unsafe {
            let ctx = dev.d3d().GetImmediateContext()?;
            if spare > 0 {
                let to = D3D11_BOX { left: x, top: y + h, front: 0, right: x + w, bottom: y + h + spare, back: 1 };
                ctx.UpdateSubresource(&texture, 0, Some(&to), last.repeat(spare as usize).as_ptr().cast(), w * 4, 0);
            }
            ctx.GenerateMips(&shown.view);
        }
        Ok(())
    })
}

/// The contents of a pane, drawn once with Direct2D on a clear ground.
#[derive(Clone)]
pub struct Canvas {
    pub(super) shown: Shown,
    /// The row of the screen it begins with: more than 0 for the foot of a picture, see [`Low::foot`].
    pub(super) top: u32,
}

impl Canvas {
    /// Draws `w` by `h` pixels with `draw`, on a device context of the shared device. Not between
    /// the context's `BeginDraw` and `EndDraw`.
    pub fn draw(dev: &Device, ctx: &ID2D1DeviceContext, w: u32, h: u32, draw: impl FnOnce(&ID2D1DeviceContext) -> Result<()>) -> Result<Self> {
        let out = Self::draw_into(texture(dev, w, h, true)?, dev, ctx, w, h, draw)?;
        dev.with_dxgi(|| {
            // SAFETY: under the device's lock.
            unsafe { dev.d3d().GetImmediateContext()?.GenerateMips(&out.shown.view) };
            Ok(())
        })?;
        Ok(out)
    }

    /// The same for a picture without clear parts, which a desktop can show without a copy of it. It comes without its
    /// smaller sizes, a quarter of its memory: glass makes them of the part it stands on.
    pub fn draw_to_show(dev: &Device, ctx: &ID2D1DeviceContext, w: u32, h: u32, draw: impl FnOnce(&ID2D1DeviceContext) -> Result<()>) -> Result<Self> {
        let texture = texture_for(dev, w, h, false, TO_SHOW).or_else(|_| texture(dev, w, h, false))?;
        Self::draw_into(texture, dev, ctx, w, h, draw)
    }

    /// Whether it was made with [`Self::draw_to_show`], and Windows had such a texture.
    pub fn to_show(&self) -> bool {
        let mut desc = D3D11_TEXTURE2D_DESC::default();
        // SAFETY: a query of our own texture into a local.
        self.texture().map(|t| unsafe { t.GetDesc(&mut desc) }).is_ok() && desc.MiscFlags & TO_SHOW == TO_SHOW
    }

    fn draw_into(smooth: ID3D11Texture2D, dev: &Device, ctx: &ID2D1DeviceContext, w: u32, h: u32, draw: impl FnOnce(&ID2D1DeviceContext) -> Result<()>) -> Result<Self> {
        let view = view(dev, &smooth)?;
        let props = D2D1_BITMAP_PROPERTIES1 {
            pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED },
            dpiX: 96.0,
            dpiY: 96.0,
            bitmapOptions: D2D1_BITMAP_OPTIONS_TARGET | D2D1_BITMAP_OPTIONS_CANNOT_DRAW,
            ..Default::default()
        };
        // SAFETY: the context is this thread's; its own target comes back whatever happens.
        unsafe {
            // Straight into the full size of the texture: a flat one to copy from would be a second picture.
            let resource: IDXGIResource1 = smooth.cast()?;
            let surface: IDXGISurface = dev.check(resource.CreateSubresourceSurface(0))?.cast()?;
            let bitmap = dev.check(ctx.CreateBitmapFromDxgiSurface(&surface, Some(&props)))?;
            let before = ctx.GetTarget().ok();
            ctx.SetTarget(&bitmap);
            ctx.BeginDraw();
            ctx.Clear(None);
            let drawn = draw(ctx);
            ctx.SetTransform(&windows_numerics::Matrix3x2::identity());
            let ended = dev.check(ctx.EndDraw(None, None));
            ctx.SetTarget(before.as_ref());
            ended.and(drawn)?;
        }
        Ok(Self { shown: Shown { view, size: (w.max(1), h.max(1)) }, top: 0 })
    }

    /// What is on the screen inside `area` now, in screen pixels. The area lies on one monitor.
    pub fn of_screen(dev: &Device, area: RECT) -> Result<Self> {
        Ok(Self { shown: of_screen(dev, area)?, top: 0 })
    }

    /// Plain pixels, to be written over in part with [`Canvas::patch`].
    pub fn of_pixels(dev: &Device, w: u32, h: u32, bgra: &[u8]) -> Result<Self> {
        Ok(Self { shown: upload(dev, w, h, bgra)?, top: 0 })
    }

    /// Whether that box of the screen lies in it.
    pub fn holds(&self, (x, y): (u32, u32), (w, h): (u32, u32)) -> bool {
        x + w <= self.shown.size.0 && y >= self.top && y + h <= self.top + self.shown.size.1
    }

    /// Writes `w` by `h` pixels over what is at `x`, `y`.
    pub fn patch(&self, dev: &Device, (x, y): (u32, u32), (w, h): (u32, u32), bgra: &[u8]) -> Result<()> {
        assert!(bgra.len() >= (w * h * 4) as usize && self.holds((x, y), (w, h)));
        write(dev, &self.shown, (x, y - self.top), (w, h), bgra)
    }

    /// Its full-size pixels for Direct2D to draw: the same memory, not a second picture of it.
    pub fn flat(&self, ctx: &ID2D1DeviceContext) -> Result<ID2D1Bitmap1> {
        let props = D2D1_BITMAP_PROPERTIES1 {
            pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED },
            dpiX: 96.0,
            dpiY: 96.0,
            ..Default::default()
        };
        // SAFETY: a surface of the first level of our own texture, on a context of the same device.
        unsafe {
            let resource: IDXGIResource1 = self.shown.view.GetResource()?.cast()?;
            let level: IDXGISurface = resource.CreateSubresourceSurface(0)?.cast()?;
            ctx.CreateBitmapFromDxgiSurface(&level, Some(&props))
        }
    }

    /// Lets the smaller sizes of the picture go, a quarter of it, while nothing is drawn with it.
    /// [`Canvas::unfold`] before the next draw or patch.
    pub fn fold(&mut self, dev: &Device) -> Result<()> {
        self.levels(dev, false)
    }

    pub fn unfold(&mut self, dev: &Device) -> Result<()> {
        self.levels(dev, true)
    }

    /// Moves the full-size pixels to a texture with or without the smaller sizes.
    fn levels(&mut self, dev: &Device, mips: bool) -> Result<()> {
        // SAFETY: plain queries of our own view and its texture.
        let from: ID3D11Texture2D = unsafe { self.shown.view.GetResource()?.cast()? };
        let mut desc = D3D11_TEXTURE2D_DESC::default();
        // SAFETY: as above.
        unsafe { from.GetDesc(&mut desc) };
        if (desc.MipLevels > 1) == mips {
            return Ok(());
        }
        let to = texture(dev, desc.Width, desc.Height, mips)?;
        let view = view(dev, &to)?;
        dev.with_dxgi(|| {
            // SAFETY: under the device's lock; the first levels have the same size and format.
            unsafe {
                let ctx = dev.d3d().GetImmediateContext()?;
                ctx.CopySubresourceRegion(&to, 0, 0, 0, 0, &from, 0, None);
                if mips {
                    ctx.GenerateMips(&view);
                }
            }
            Ok(())
        })?;
        self.shown.view = view;
        Ok(())
    }

    pub fn size(&self) -> (u32, u32) {
        self.shown.size
    }

    /// A box of it as a picture of its own with its smaller sizes, filled up as a photo is: see [`EVEN`].
    pub(super) fn cut(&self, dev: &Device, (x, y): (u32, u32), (w, h): (u32, u32)) -> Result<Shown> {
        let rows = h.next_multiple_of(EVEN);
        let to = texture(dev, w, rows, true)?;
        let shown = Shown { view: view(dev, &to)?, size: (w, h) };
        dev.with_dxgi(|| {
            // SAFETY: under the device's lock; every box lies in the picture and fits what it goes into.
            unsafe {
                let (ctx, from) = (dev.d3d().GetImmediateContext()?, self.texture()?);
                let part = |at: u32, n: u32| D3D11_BOX { left: x, top: at, front: 0, right: x + w, bottom: at + n, back: 1 };
                ctx.CopySubresourceRegion(&to, 0, 0, 0, 0, &from, 0, Some(&part(y, h)));
                for spare in h..rows {
                    ctx.CopySubresourceRegion(&to, 0, 0, spare, 0, &from, 0, Some(&part(y + h - 1, 1)));
                }
                ctx.GenerateMips(&shown.view);
            }
            Ok(())
        })?;
        Ok(shown)
    }

    /// Its full-size pixels, for measurements and tests: slow.
    pub fn read(&self, dev: &Device) -> Result<Vec<u8>> {
        self.part(dev, (0, self.shown.size.1))
    }

    /// So many of its rows from `top` on.
    fn part(&self, dev: &Device, (top, h): (u32, u32)) -> Result<Vec<u8>> {
        let (from, w, mut out) = (self.texture()?, self.shown.size.0, Vec::with_capacity(self.shown.size.0 as usize * h as usize * 4));
        dev.with_dxgi(|| {
            // SAFETY: under the device's lock; a texture made here is mapped while its rows are read.
            unsafe {
                let ctx = dev.d3d().GetImmediateContext()?;
                let mut desc = D3D11_TEXTURE2D_DESC::default();
                from.GetDesc(&mut desc);
                let desc = D3D11_TEXTURE2D_DESC { Height: h, MipLevels: 1, Usage: D3D11_USAGE_STAGING, BindFlags: 0, CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32, MiscFlags: 0, ..desc };
                let mut near = None;
                dev.d3d().CreateTexture2D(&desc, None, Some(&mut near))?;
                let near = made(near)?;
                let rows = D3D11_BOX { left: 0, top, front: 0, right: w, bottom: top + h, back: 1 };
                ctx.CopySubresourceRegion(&near, 0, 0, 0, 0, &from, 0, Some(&rows));
                let mut map = D3D11_MAPPED_SUBRESOURCE::default();
                ctx.Map(&near, 0, D3D11_MAP_READ, 0, Some(&mut map))?;
                for row in 0..h {
                    out.extend_from_slice(std::slice::from_raw_parts(map.pData.cast::<u8>().add((row * map.RowPitch) as usize), w as usize * 4));
                }
                ctx.Unmap(&near, 0);
            }
            Ok(())
        })?;
        Ok(out)
    }

    pub(crate) fn texture(&self) -> Result<ID3D11Texture2D> {
        // SAFETY: a plain query of our own view.
        unsafe { self.shown.view.GetResource()?.cast() }
    }

    /// Which memory it is.
    pub(super) fn id(&self) -> usize {
        self.shown.view.as_raw() as usize
    }

    /// The row of the screen it begins with.
    pub(super) fn top(&self) -> u32 {
        self.top
    }

    /// Whether both are the same memory.
    pub fn same(&self, other: &Self) -> bool {
        self.shown.view == other.shown.view
    }

    /// The rows from `top` on as they are, and all of it at a quarter of its size, for as long as nothing above them
    /// is drawn with it: a sixth of the memory. `top` is a multiple of 64.
    pub fn low(&mut self, dev: &Device, top: u32) -> Result<Low> {
        const LEVEL: u32 = 2;
        self.unfold(dev)?;
        let (w, h) = (self.shown.size.0, rows(&self.shown)?);
        let small = ((w >> LEVEL).max(1), (h >> LEVEL).max(1));
        let (foot, all) = (texture(dev, w, h - top, false)?, texture(dev, small.0, small.1, false)?);
        let shown = |t, size, top| Ok::<_, Error>(Self { shown: Shown { view: view(dev, t)?, size }, top });
        let low = Low { foot: shown(&foot, (w, self.shown.size.1 - top), top)?, all: shown(&all, small, 0)?, top, rows: h, lent: false, known: false };
        dev.with_dxgi(|| {
            let part = D3D11_BOX { left: 0, top, front: 0, right: w, bottom: h, back: 1 };
            // SAFETY: under the device's lock; the box lies in the first level, and the third has the size of `all`.
            unsafe {
                let (ctx, from) = (dev.d3d().GetImmediateContext()?, self.shown.view.GetResource()?);
                ctx.CopySubresourceRegion(&foot, 0, 0, 0, 0, &from, 0, Some(&part));
                ctx.CopySubresourceRegion(&all, 0, 0, 0, 0, &from, LEVEL, None);
            }
            Ok(())
        })?;
        Ok(low)
    }
}

/// See [`Canvas::low`].
pub struct Low {
    foot: Canvas,
    all: Canvas,
    /// The first row that is there as it is.
    top: u32,
    /// Of the large one, with those that only fill it.
    rows: u32,
    /// The foot is another picture, which is not written into: see [`Low::borrow`].
    lent: bool,
    /// It was compared since it was last written into.
    known: bool,
}

impl Low {
    /// What it holds on the card, for `MENISCUS_HEAPS`.
    pub fn stands(&self) -> String {
        format!("foot {:?} all {:?} lent {}", self.foot.size(), self.all.size(), self.lent)
    }

    /// The rows that are there as they are: glass that reads no others stands on them alone.
    pub fn foot(&self) -> &Canvas {
        &self.foot
    }

    /// Whether the foot is another picture that is there anyway.
    pub fn is_lent(&self) -> bool {
        self.lent
    }

    /// Whether that box of the screen lies in the foot.
    pub fn holds(&self, at: (u32, u32), size: (u32, u32)) -> bool {
        at.1 >= self.top && self.foot.holds(at, size)
    }

    /// Where the foot shows the same as `other`, a picture of the whole screen that is there anyway, that one stands
    /// in for it: nothing lies over the wallpaper there most of the time.
    pub fn borrow(&mut self, dev: &Device, other: &Canvas) -> Result<()> {
        let (w, h) = self.foot.shown.size;
        if self.known || other.top > 0 || other.size() != (w, self.top + h) {
            return Ok(());
        }
        self.known = true;
        // The fourth byte of a photo says nothing.
        let (ours, theirs) = (self.foot.part(dev, (0, h))?, other.part(dev, (self.top, h))?);
        if ours.chunks_exact(4).zip(theirs.chunks_exact(4)).all(|(a, b)| a[..3] == b[..3]) {
            (self.foot, self.lent) = (other.clone(), true);
        }
        Ok(())
    }

    /// Lets the smaller sizes of the foot go: glass makes them of the part it stands on, as with the wallpaper.
    pub fn fold(&mut self, dev: &Device) -> Result<()> {
        if self.lent { Ok(()) } else { self.foot.fold(dev) }
    }

    /// A foot of its own again with its smaller sizes, before it is written into.
    pub fn own(&mut self, dev: &Device) -> Result<()> {
        self.known = false;
        if !self.lent {
            return self.foot.unfold(dev);
        }
        let (w, h) = self.foot.shown.size;
        let shown = self.foot.cut(dev, (0, self.top), (w, h - self.top))?;
        (self.foot, self.lent) = (Canvas { shown, top: self.top }, false);
        Ok(())
    }

    /// Large again. Not between the context's `BeginDraw` and `EndDraw`.
    pub fn whole(&mut self, dev: &Device, ctx: &ID2D1DeviceContext) -> Result<Canvas> {
        if self.lent {
            self.own(dev)?;
        }
        let (w, h) = (self.foot.shown.size.0, self.rows);
        let mut out = Canvas::draw(dev, ctx, w, h, |ctx| {
            let k = 96.0 / {
                let (mut x, mut y) = (0.0, 0.0);
                // SAFETY: a plain query.
                unsafe { ctx.GetDpi(&mut x, &mut y) };
                x
            };
            let to = D2D_RECT_F { left: 0.0, top: 0.0, right: w as f32 * k, bottom: h as f32 * k };
            // SAFETY: a bitmap of this device.
            unsafe { ctx.DrawBitmap(&self.all.flat(ctx)?, Some(&to), 1.0, D2D1_INTERPOLATION_MODE_LINEAR, None, None) };
            Ok(())
        })?;
        dev.with_dxgi(|| {
            // SAFETY: under the device's lock; the foot has the rows from its top on.
            unsafe {
                let ctx = dev.d3d().GetImmediateContext()?;
                ctx.CopySubresourceRegion(&out.shown.view.GetResource()?, 0, 0, self.top, 0, &self.foot.shown.view.GetResource()?, 0, None);
                ctx.GenerateMips(&out.shown.view);
            }
            Ok(())
        })?;
        out.shown.size.1 = self.top + self.foot.shown.size.1;
        Ok(out)
    }
}

/// The shader and its state, one for all surfaces of the device: every use is under its lock. Direct2D shares
/// the immediate context, so the glass keeps a pipeline state of its own and swaps it in for each draw.
pub(crate) struct Kit {
    ctx: ID3D11DeviceContext1,
    state: ID3DDeviceContextState,
    vertex: ID3D11VertexShader,
    pixel: ID3D11PixelShader,
    /// For a thumb in the hand.
    lens: ID3D11PixelShader,
    /// For the edge a page is scrolled under.
    edge: ID3D11PixelShader,
    constants: ID3D11Buffer,
    sampler: ID3D11SamplerState,
    /// Premultiplied glass over what the target already shows.
    blend: ID3D11BlendState,
}

pub(super) struct Gpu {
    pub dev: Device,
    kit: Arc<Kit>,
}

/// Which of the shaders.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Made {
    Glass,
    Lens,
    Edge,
}

impl Gpu {
    pub fn new(dev: &Device) -> Result<Self> {
        Ok(Self { kit: dev.kit(Kit::new)?, dev: dev.clone() })
    }
}

impl Kit {
    fn new(dev: &Device) -> Result<Self> {
        let d3d = dev.d3d();
        // SAFETY: creation calls with descriptions and results that outlive them.
        dev.check(unsafe {
            (|| {
                let (mut vertex, mut pixel, mut lens, mut edge, mut constants, mut sampler, mut state) = (None, None, None, None, None, None, None);
                let mut blend = None;
                let mut desc = D3D11_BLEND_DESC::default();
                desc.RenderTarget[0] = D3D11_RENDER_TARGET_BLEND_DESC {
                    BlendEnable: true.into(),
                    SrcBlend: D3D11_BLEND_ONE,
                    DestBlend: D3D11_BLEND_INV_SRC_ALPHA,
                    BlendOp: D3D11_BLEND_OP_ADD,
                    SrcBlendAlpha: D3D11_BLEND_ONE,
                    DestBlendAlpha: D3D11_BLEND_INV_SRC_ALPHA,
                    BlendOpAlpha: D3D11_BLEND_OP_ADD,
                    RenderTargetWriteMask: D3D11_COLOR_WRITE_ENABLE_ALL.0 as u8,
                };
                d3d.CreateBlendState(&desc, Some(&mut blend))?;
                d3d.CreateVertexShader(include_bytes!("glass.vs.cso"), None, Some(&mut vertex))?;
                d3d.CreatePixelShader(include_bytes!("glass.ps.cso"), None, Some(&mut pixel))?;
                d3d.CreatePixelShader(include_bytes!("glass.lens.cso"), None, Some(&mut lens))?;
                d3d.CreatePixelShader(include_bytes!("glass.edge.cso"), None, Some(&mut edge))?;
                let desc = D3D11_BUFFER_DESC {
                    ByteWidth: size_of::<Frame>() as u32,
                    Usage: D3D11_USAGE_DEFAULT,
                    BindFlags: D3D11_BIND_CONSTANT_BUFFER.0 as u32,
                    ..Default::default()
                };
                d3d.CreateBuffer(&desc, None, Some(&mut constants))?;
                let desc = D3D11_SAMPLER_DESC {
                    Filter: D3D11_FILTER_MIN_MAG_MIP_LINEAR,
                    AddressU: D3D11_TEXTURE_ADDRESS_CLAMP,
                    AddressV: D3D11_TEXTURE_ADDRESS_CLAMP,
                    AddressW: D3D11_TEXTURE_ADDRESS_CLAMP,
                    MaxLOD: D3D11_FLOAT32_MAX,
                    ..Default::default()
                };
                d3d.CreateSamplerState(&desc, Some(&mut sampler))?;
                // The device is protected for many threads, and so is this state.
                d3d.cast::<ID3D11Device1>()?.CreateDeviceContextState(
                    0,
                    &[d3d.GetFeatureLevel()],
                    D3D11_SDK_VERSION,
                    &ID3D11Device::IID,
                    None,
                    Some(&mut state),
                )?;
                Ok(Self {
                    ctx: d3d.GetImmediateContext()?.cast()?,
                    state: made(state)?,
                    vertex: made(vertex)?,
                    pixel: made(pixel)?,
                    lens: made(lens)?,
                    edge: made(edge)?,
                    constants: made(constants)?,
                    sampler: made(sampler)?,
                    blend: made(blend)?,
                })
            })()
        })
    }
}

impl Gpu {
    /// One frame of glass inside `room` (pixels of `target`), over what is there. `faces`: the picture behind, the
    /// button's face and the sheet's contents.
    pub fn lay(&self, target: &ID3D11Texture2D, room: Rect, frame: &Frame, kind: Made, faces: [Option<&Shown>; 3]) -> Result<()> {
        let mut rtv = None;
        // SAFETY: a view of a render target of the shared device.
        self.dev.check(unsafe { self.dev.d3d().CreateRenderTargetView(target, None, Some(&mut rtv)) })?;
        let rtv = [Some(made(rtv)?)];
        let views = faces.map(|f| f.map(|f| f.view.clone()));
        self.dev.with_dxgi(|| {
            // SAFETY: the immediate context under the device's lock, with Direct2D's state put back.
            unsafe {
                let mut before = None;
                let k = &*self.kit;
                let c = &k.ctx;
                c.SwapDeviceContextState(&k.state, Some(&mut before));
                c.UpdateSubresource(&k.constants, 0, None, (&raw const *frame).cast(), 0, 0);
                c.IASetPrimitiveTopology(D3D11_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
                c.VSSetShader(&k.vertex, None);
                c.PSSetShader(match kind { Made::Glass => &k.pixel, Made::Lens => &k.lens, Made::Edge => &k.edge }, None);
                c.PSSetConstantBuffers(0, Some(&[Some(k.constants.clone())]));
                c.PSSetSamplers(0, Some(&[Some(k.sampler.clone())]));
                c.PSSetShaderResources(0, Some(&views));
                let view = D3D11_VIEWPORT { TopLeftX: room.x, TopLeftY: room.y, Width: room.w, Height: room.h, MinDepth: 0.0, MaxDepth: 1.0 };
                c.RSSetViewports(Some(&[view]));
                c.OMSetBlendState(&k.blend, None, u32::MAX);
                c.OMSetRenderTargets(Some(&rtv), None);
                c.Draw(3, 0);
                // Nothing stays bound: the swap chain can be resized, the pictures freed.
                c.OMSetRenderTargets(None, None);
                c.PSSetShaderResources(0, Some(&[None, None, None]));
                if let Some(before) = &before {
                    c.SwapDeviceContextState(before, None);
                }
            }
            Ok(())
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::glass::board::Board;

    /// How long the card takes over one frame of a sheet that melts into its button, and over one that rests, and what
    /// they look like: with MENISCUS_GLASS naming a folder the pictures are kept there, or compared where they are.
    #[test]
    #[ignore = "a measurement"]
    fn melting() {
        const SIZE: (u32, u32) = (1100, 1000);
        let dev = Device::new().unwrap();
        let gpu = Gpu::new(&dev).unwrap();
        let px: Vec<u8> = (0..SIZE.0 * SIZE.1).flat_map(|i| { let (x, y) = (i % SIZE.0, i / SIZE.0); [(x / 5) as u8, (y / 4) as u8, if (x / 40 + y / 40) % 2 == 0 { 220 } else { 40 }, 255] }).collect();
        let behind = Canvas::of_pixels(&dev, SIZE.0, SIZE.1, &px).unwrap();
        let face = Canvas::of_pixels(&dev, 900, 800, &px[..900 * 800 * 4]).unwrap();
        let folder = std::env::var_os("MENISCUS_GLASS").map(std::path::PathBuf::from);
        for (name, merge, soft) in [("rests", 0.0, 0.0), ("melts", 20.0, 0.0), ("melts, soft contents", 20.0, 3.0)] {
            let shapes = [Some((Rect::new(110.0, 70.0, 880.0, 760.0), 28.0)), (merge > 0.0).then_some((Rect::new(240.0, 876.0, 120.0, 48.0), 24.0))];
            let frame = Frame {
                behind: [0.0, 0.0, SIZE.0 as f32, SIZE.1 as f32],
                from_map: [240.0, 876.0, 1.0, 1.0],
                into_map: [110.0, 70.0, 1.0, 1.0],
                fade: [0.0, 0.0, 0.9, soft],
                ..Frame::new(&Recipe::panel(true), shapes, merge, 1.0, 1.0, 1.0)
            };
            let target = texture(&dev, SIZE.0, SIZE.1, false).unwrap();
            let faces = [Some(&behind.shown), None, Some(&face.shown)];
            gpu.lay(&target, Rect::new(0.0, 0.0, SIZE.0 as f32, SIZE.1 as f32), &frame, Made::Glass, faces).unwrap();
            // SAFETY: queries of the device, on this thread alone.
            let mut took: Vec<f64> = unsafe {
                let ctx = dev.d3d().GetImmediateContext().unwrap();
                let query = |kind| {
                    let mut q = None;
                    dev.d3d().CreateQuery(&D3D11_QUERY_DESC { Query: kind, MiscFlags: 0 }, Some(&mut q)).unwrap();
                    q.unwrap()
                };
                let (all, a, b) = (query(D3D11_QUERY_TIMESTAMP_DISJOINT), query(D3D11_QUERY_TIMESTAMP), query(D3D11_QUERY_TIMESTAMP));
                (0..60)
                    .map(|_| {
                        ctx.Begin(&all);
                        ctx.End(&a);
                        for _ in 0..8 {
                            gpu.lay(&target, Rect::new(0.0, 0.0, SIZE.0 as f32, SIZE.1 as f32), &frame, Made::Glass, faces).unwrap();
                        }
                        ctx.End(&b);
                        ctx.End(&all);
                        let (mut from, mut to, mut rate) = (0u64, 0u64, D3D11_QUERY_DATA_TIMESTAMP_DISJOINT::default());
                        while ctx.GetData(&all, Some((&raw mut rate).cast()), size_of_val(&rate) as u32, 0).is_err() || rate.Frequency == 0 {}
                        // Some cards tell these later than the one around them.
                        while from == 0 || to == 0 {
                            let _ = ctx.GetData(&a, Some((&raw mut from).cast()), 8, 0);
                            let _ = ctx.GetData(&b, Some((&raw mut to).cast()), 8, 0);
                        }
                        (to - from) as f64 / rate.Frequency as f64 * 1e6 / 8.0
                    })
                    .collect()
            };
            took.sort_by(f64::total_cmp);
            let mut same = String::new();
            if let Some(folder) = &folder {
                let mut view = None;
                // SAFETY: a view of our own texture.
                unsafe { dev.d3d().CreateShaderResourceView(&target, None, Some(&mut view)) }.unwrap();
                let got = Canvas { shown: Shown { view: view.unwrap(), size: SIZE }, top: 0 }.read(&dev).unwrap();
                let file = folder.join(format!("{name}.raw"));
                match std::fs::read(&file) {
                    Ok(was) => {
                        let off: Vec<u8> = got.iter().zip(&was).map(|(a, b)| a.abs_diff(*b)).collect();
                        same = format!("; {} of {} values differ, by {} at most", off.iter().filter(|o| **o > 0).count(), off.len(), off.iter().max().unwrap());
                    }
                    Err(_) => std::fs::write(file, got).unwrap(),
                }
            }
            println!("{name}: median {:.0} us, 95 % {:.0}{same}", took[30], took[56]);
        }
    }

    /// At any scale of the screen the foot comes back to the last bit, and the rest as it was a quarter as large.
    #[test]
    fn what_was_kept_small_comes_back() {
        const SIZE: (u32, u32) = (640, 400);
        const TOP: u32 = 250;
        let dev = Device::new().unwrap();
        let px: Vec<u8> = (0..SIZE.0 * SIZE.1).flat_map(|i| [(i % SIZE.0 / 3) as u8, (i / SIZE.0 / 2) as u8, if i / SIZE.0 >= TOP { (i * 7) as u8 } else { 60 }, 0]).collect();
        for scale in [1.0, 1.25, 1.5] {
            let board = Board::new(&dev, SIZE, scale).unwrap();
            let mut picture = Canvas::of_pixels(&dev, SIZE.0, SIZE.1, &px).unwrap();
            let mut low = picture.low(&dev, TOP).unwrap();
            let again = low.whole(&dev, &board.ctx).unwrap();
            let got = again.read(&dev).unwrap();
            let far = |rows: std::ops::Range<u32>| {
                let box_ = (rows.start * SIZE.0 * 4) as usize..(rows.end * SIZE.0 * 4) as usize;
                got[box_.clone()].iter().zip(&px[box_]).enumerate().filter(|(i, _)| i % 4 != 3).map(|(_, (a, b))| a.abs_diff(*b)).max().unwrap()
            };
            assert_eq!(far(TOP..SIZE.1), 0);
            assert!(far(0..TOP - 8) <= 3, "{}", far(0..TOP - 8));
            // Hard edges come back with a photo of their place, and only there.
            let hard: Vec<u8> = (0..SIZE.0 * SIZE.1).flat_map(|i| [if (i % SIZE.0 + i / SIZE.0) % 2 == 0 { 255 } else { 0 }; 4]).collect();
            let mut picture = Canvas::of_pixels(&dev, SIZE.0, SIZE.1, &hard).unwrap();
            let again = picture.low(&dev, TOP).unwrap().whole(&dev, &board.ctx).unwrap();
            let piece: Vec<u8> = (0..100 * 100).flat_map(|i| [if (i % 100 + i / 100) % 2 == 0 { 255 } else { 0 }; 4]).collect();
            again.patch(&dev, (0, 0), (100, 100), &piece).unwrap();
            let off = |x: u32| {
                let got = again.read(&dev).unwrap();
                let got: Vec<u8> = (0..100).flat_map(|y| got[((y * SIZE.0 + x) * 4) as usize..][..400].to_vec()).collect();
                got.iter().zip(&piece).enumerate().filter(|(i, _)| i % 4 != 3).map(|(_, (a, b))| a.abs_diff(*b)).max().unwrap()
            };
            assert!(off(0) == 0 && off(500) > 60, "{} {}", off(0), off(500));
        }
    }
}

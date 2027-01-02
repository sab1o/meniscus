//! What one window shows: a picture with clear parts, which the compositor lays over what is behind. A window
//! as large as the screen that only has something at its bottom can rest on a strip of it.

use crate::Device;
use crate::device::SwapChain;
use crate::direct::Direct;
use crate::glass::Canvas;
use crate::glass::geometry::Rect;
use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};
use windows::Win32::Foundation::{E_FAIL, HWND};
use windows::Win32::Graphics::Direct3D11::{D3D11_BOX, ID3D11Texture2D};
use windows::Win32::Graphics::DirectComposition::{IDCompositionDevice, IDCompositionTarget, IDCompositionVisual, IDCompositionEffectGroup};
use windows::Win32::Graphics::DirectComposition::{DCOMPOSITION_BORDER_MODE_SOFT, IDCompositionSurface};
use windows::Win32::Graphics::Dxgi::Common::{DXGI_ALPHA_MODE_PREMULTIPLIED, DXGI_FORMAT_B8G8R8A8_UNORM};
use windows::Win32::Graphics::Dxgi::IDXGISurface;
use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromWindow};
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::WindowsAndMessaging::{IsWindowArranged, IsZoomed};
use windows_numerics::Matrix3x2;
use windows_core::{IUnknown, Interface, Result};

/// The rows from `top` on, in a chain of their own.
struct Strip {
    chain: SwapChain,
    size: (u32, u32),
    top: u32,
}

/// One of the two chains is always shown, but for a full one that could not be made anew.
struct Chains {
    size: (u32, u32),
    full: Option<SwapChain>,
    /// The first row the full one has: all above it was clear when it was made.
    from: u32,
    desktop: Option<IDCompositionSurface>,
    /// Shown instead of a surface of its own: what others show too, with some boxes over it.
    shared: Option<Rc<Base>>,
    /// Kept while the full one is shown, for the next time.
    strip: Option<Strip>,
    narrowed: bool,
    /// Nothing but some boxes of the last picture is up, on surfaces of their own, all below this row: see
    /// [`Surface::settle`]. Counts as narrowed.
    settled: Option<u32>,
}

/// One picture that lies under what several desktops show: the wallpaper, on the card once.
struct Base {
    picture: Canvas,
    content: IUnknown,
    /// The picture itself is what is shown. Otherwise it is a copy.
    direct: Option<Direct>,
}

/// What the desktops of one device have together. It goes with the last of them.
struct Group {
    dev: Device,
    composition: IDCompositionDevice,
    base: RefCell<Weak<Base>>,
}

thread_local! {
    static GROUP: RefCell<Weak<Group>> = const { RefCell::new(Weak::new()) };
}

impl Group {
    fn of(dev: &Device) -> Result<Rc<Self>> {
        GROUP.with_borrow_mut(|known| {
            if let Some(g) = known.upgrade().filter(|g| g.dev.d3d() == dev.d3d()) {
                return Ok(g);
            }
            let g = Rc::new(Self { dev: dev.clone(), composition: dev.create_composition_device()?, base: RefCell::default() });
            *known = Rc::downgrade(&g);
            Ok(g)
        })
    }

    fn base(&self, picture: &Canvas) -> Result<Rc<Base>> {
        if let Some(b) = self.base.borrow().upgrade().filter(|b| b.picture.same(picture) && !b.direct.as_ref().is_some_and(Direct::is_lost)) {
            return Ok(b);
        }
        let (texture, size) = (picture.texture()?, picture.size());
        let direct = picture.to_show().then(|| Direct::of(&self.dev, &self.composition, &texture, size).ok()).flatten();
        let content = match &direct {
            Some(d) => d.content.clone(),
            None => self.part(&texture, (0, 0), size)?.cast()?,
        };
        let b = Rc::new(Base { picture: picture.clone(), content, direct });
        *self.base.borrow_mut() = Rc::downgrade(&b);
        Ok(b)
    }

    /// A surface with a box of a picture.
    fn part(&self, from: &ID3D11Texture2D, at: (u32, u32), size: (u32, u32)) -> Result<IDCompositionSurface> {
        // SAFETY: a plain creation call.
        let surface = unsafe { self.composition.CreateSurface(size.0, size.1, DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_ALPHA_MODE_PREMULTIPLIED)? };
        paint(&self.dev, &surface, from, at, size)?;
        Ok(surface)
    }
}

/// Fills all of a surface with the box of a picture that begins at `at`.
fn paint(dev: &Device, surface: &IDCompositionSurface, from: &ID3D11Texture2D, at: (u32, u32), size: (u32, u32)) -> Result<()> {
    // SAFETY: the update covers the entire surface. The compositor supplies its origin in the destination
    // texture. EndDraw always balances a successful BeginDraw.
    unsafe {
        let mut origin = Default::default();
        let target: IDXGISurface = surface.BeginDraw(None, &mut origin)?;
        let drawn = dev.with_dxgi(|| {
            let to: ID3D11Texture2D = target.cast()?;
            let part = D3D11_BOX { left: at.0, top: at.1, front: 0, right: at.0 + size.0, bottom: at.1 + size.1, back: 1 };
            dev.d3d().GetImmediateContext()?.CopySubresourceRegion(&to, 0, origin.x as u32, origin.y as u32, 0, from, 0, Some(&part));
            Ok(())
        });
        drop(target);
        surface.EndDraw()?;
        drawn
    }
}

/// A finished picture of the surface, but for the rows above `first`, which are clear.
pub(crate) struct Rows<'a> {
    pub picture: &'a ID3D11Texture2D,
    /// Of the whole surface.
    pub size: (u32, u32),
    pub first: u32,
}

/// Belongs to the thread of its window. All sizes are in pixels.
pub struct Surface {
    dev: Device,
    composition: IDCompositionDevice,
    group: Option<Rc<Group>>,
    _target: IDCompositionTarget,
    visual: IDCompositionVisual,
    buffers: u32,
    chains: RefCell<Chains>,
    frame: Option<Frame>,
}

/// The corner of a window, in DIPs. What stands at its edge has one with the same middle.
pub const ROUND: f32 = 26.0;

/// The round corners of a window and the hairline at its edge, which the compositor makes: Windows' own are 8 DIPs,
/// whatever stands in them. The shadow Windows gives a window ends [`LAPS`] inside its square, so what is missing of
/// it in the corners is laid there.
struct Frame {
    hwnd: HWND,
    root: IDCompositionVisual,
    /// The box of the line, and the one dot it is made of.
    rim: IDCompositionVisual,
    dot: IDCompositionVisual,
    lined: Cell<Option<u32>>,
    corners: [IDCompositionVisual; 4],
    /// How strong the upper and the lower ones are.
    strong: [IDCompositionEffectGroup; 2],
    /// Whether the window is the active one, whose shadow is the stronger one.
    awake: Cell<bool>,
    /// Whether it had no corners when they were fitted.
    bare: Cell<bool>,
}

/// What a surface is for.
#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Bare,
    Window,
    Desktop,
}

/// Pixels across the picture of a corner's shadow.
const SHADE: u32 = 32;
/// Pixels the shadow of Windows reaches into the window.
const LAPS: f32 = 2.0;
/// How strong the shadow of a window behind others is beside the one of the active window.
const ASLEEP: f32 = 0.76;
/// How strong the shadow of a light window is beside the one of a dark one, above and below.
const LIGHT: [f32; 2] = [0.43, 0.49];

impl Frame {
    fn new(dev: &Device, composition: &IDCompositionDevice, hwnd: HWND, content: &IDCompositionVisual) -> Result<Self> {
        // As strong as it is beside a dark window there, measured: `x` and `y` are 0 at the corner of the square.
        let shade = |strong: fn(f32, f32) -> f32| {
            let chain = dev.create_swap_chain(SHADE, SHADE, 2)?;
            let at = |i: u32| (i as f32 + 0.5) / SHADE as f32;
            let dots: Vec<u8> = (0..SHADE * SHADE).flat_map(|i| [0, 0, 0, (255.0 * strong(at(i % SHADE), at(i / SHADE))) as u8]).collect();
            chain.fill(&dots)?;
            chain.content()
        };
        let (high, low) = (shade(|_, y| 0.168 + 0.035 * y)?, shade(|x, y| 0.395 + 0.06 * x * (1.0 - y))?);
        // SAFETY: visuals of this device, put together in one step by the caller's commit.
        unsafe {
            let make = || composition.CreateVisual();
            let (root, rim, dot) = (make()?, make()?, make()?);
            rim.AddVisual(&dot, true, None::<&IDCompositionVisual>)?;
            let corners = [make()?, make()?, make()?, make()?];
            let strong = [composition.CreateEffectGroup()?, composition.CreateEffectGroup()?];
            for (i, c) in corners.iter().enumerate() {
                c.SetContent(if i > 1 { &low } else { &high })?;
                c.SetEffect(&strong[i / 2])?;
                root.AddVisual(c, false, None::<&IDCompositionVisual>)?;
            }
            // Without a neighbour named, "not above" it is above all.
            root.AddVisual(&rim, false, None::<&IDCompositionVisual>)?;
            root.AddVisual(content, false, None::<&IDCompositionVisual>)?;
            for v in [&rim, content] {
                v.SetBorderMode(DCOMPOSITION_BORDER_MODE_SOFT)?;
            }
            Ok(Self { hwnd, root, rim, dot, lined: Cell::new(None), corners, strong, awake: Cell::new(true), bare: Cell::new(false) })
        }
    }

    /// Whether a window so large in pixels fills its screen or stands against others: then it has no corners.
    fn stands_bare(&self, (w, h): (u32, u32)) -> bool {
        // SAFETY: plain queries about our own window.
        unsafe {
            let mut m = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
            let _ = GetMonitorInfoW(MonitorFromWindow(self.hwnd, MONITOR_DEFAULTTONEAREST), &mut m);
            let full = w as i32 >= m.rcMonitor.right - m.rcMonitor.left && h as i32 >= m.rcMonitor.bottom - m.rcMonitor.top;
            full || IsZoomed(self.hwnd).as_bool() || IsWindowArranged(self.hwnd).as_bool()
        }
    }

    /// Fits it round a window so large in pixels.
    fn fit(&self, composition: &IDCompositionDevice, content: &IDCompositionVisual, (w, h): (u32, u32)) -> Result<()> {
        // SAFETY: plain queries about our own window, and its own visuals. The caller commits.
        unsafe {
            let bare = self.stands_bare((w, h));
            self.bare.set(bare);
            let (w, h) = (w as f32, h as f32);
            let round = if bare { 0.0 } else { (ROUND * GetDpiForWindow(self.hwnd).max(96) as f32 / 96.0).min(w.min(h) / 2.0) };
            let line = if bare || self.lined.get().is_none() { 0.0 } else { 1.0 };
            for (v, by) in [(&self.rim, 0.0), (content, line)] {
                let c = composition.CreateRectangleClip()?;
                c.SetLeft2(by)?;
                c.SetTop2(by)?;
                c.SetRight2(w - by)?;
                c.SetBottom2(h - by)?;
                let r = (round - by).max(0.0);
                c.SetTopLeftRadiusX2(r)?;
                c.SetTopLeftRadiusY2(r)?;
                c.SetTopRightRadiusX2(r)?;
                c.SetTopRightRadiusY2(r)?;
                c.SetBottomLeftRadiusX2(r)?;
                c.SetBottomLeftRadiusY2(r)?;
                c.SetBottomRightRadiusX2(r)?;
                c.SetBottomRightRadiusY2(r)?;
                v.SetClip(&c)?;
            }
            // The line is one dot, as large as the window; the shadow of a corner turned to each of them.
            self.dot.SetTransform2(&Matrix3x2 { M11: w, M12: 0.0, M21: 0.0, M22: h, M31: 0.0, M32: 0.0 })?;
            for (strong, light) in self.strong.iter().zip(LIGHT) {
                // Only a dark one has the line.
                strong.SetOpacity2(if self.awake.get() { 1.0 } else { ASLEEP } * if self.lined.get().is_some() { 1.0 } else { light })?;
            }
            let k = (round - LAPS).max(0.0) / SHADE as f32;
            for (i, c) in self.corners.iter().enumerate() {
                let (right, low) = (i % 2 == 1, i > 1);
                c.SetTransform2(&Matrix3x2 { M11: if right { -k } else { k }, M12: 0.0, M21: 0.0, M22: if low { -k } else { k }, M31: if right { w - LAPS } else { LAPS }, M32: if low { h - LAPS } else { LAPS } })?;
            }
            Ok(())
        }
    }
}

fn at_least_one((w, h): (u32, u32)) -> (u32, u32) {
    (w.max(1), h.max(1))
}

impl Surface {
    /// The window must have no surface of Windows' own (`WS_EX_NOREDIRECTIONBITMAP`).
    pub fn on(dev: &Device, hwnd: HWND, width: u32, height: u32, buffers: u32) -> Result<Self> {
        Self::make(dev, hwnd, width, height, buffers, Kind::Bare)
    }

    /// For a window with a frame: the same, with round corners and the room for a line at its edge. Its size is the
    /// window's.
    pub fn window(dev: &Device, hwnd: HWND, width: u32, height: u32) -> Result<Self> {
        Self::make(dev, hwnd, width, height, 2, Kind::Window)
    }

    /// The hairline round the window, red lowest, or none.
    pub fn rim(&self, color: Option<u32>) {
        let Some(f) = &self.frame else { return };
        if f.lined.get() == color {
            if f.bare.get() != f.stands_bare(self.chains.borrow().size) {
                let _ = self.fit();
            }
            return;
        }
        let put = || {
            let line = color.map(|c| {
                let chain = self.dev.create_swap_chain(1, 1, 2)?;
                chain.fill(&[(c >> 16) as u8, (c >> 8) as u8, c as u8, 255])?;
                chain.content()
            });
            // SAFETY: our own visual.
            unsafe { f.dot.SetContent(line.transpose()?.as_ref())? };
            f.lined.set(color);
            self.fit()
        };
        let _: Result<()> = put();
    }

    /// Tells the corners whether the window is the active one.
    pub fn awake(&self, on: bool) {
        if let Some(f) = self.frame.as_ref().filter(|f| f.awake.replace(on) != on) {
            let _ = f.fit(&self.composition, &self.visual, self.chains.borrow().size);
            // SAFETY: shows what was just set.
            let _ = unsafe { self.composition.Commit() };
        }
    }

    /// Fits the corners to how the window stands now.
    pub fn fit(&self) -> Result<()> {
        let Some(f) = &self.frame else { return Ok(()) };
        f.fit(&self.composition, &self.visual, self.chains.borrow().size)?;
        // SAFETY: shows what was just set.
        unsafe { self.composition.Commit() }
    }

    /// A mostly stationary desktop can live on one composition surface per screen.
    pub fn desktop(dev: &Device, hwnd: HWND, width: u32, height: u32) -> Result<Self> {
        Self::make(dev, hwnd, width, height, 2, Kind::Desktop)
    }

    fn make(dev: &Device, hwnd: HWND, width: u32, height: u32, buffers: u32, kind: Kind) -> Result<Self> {
        let size = at_least_one((width, height));
        let group = (kind == Kind::Desktop).then(|| Group::of(dev)).transpose()?;
        let composition = match &group {
            Some(g) => g.composition.clone(),
            None => dev.create_composition_device()?,
        };
        // SAFETY: made for a window of this thread; all of it lives as long as the surface.
        let (target, visual, frame) = unsafe {
            let target = dev.check(composition.CreateTargetForHwnd(hwnd, true))?;
            let visual = dev.check(composition.CreateVisual())?;
            let frame = (kind == Kind::Window).then(|| Frame::new(dev, &composition, hwnd, &visual)).transpose()?;
            dev.check(target.SetRoot(frame.as_ref().map_or(&visual, |f| &f.root)))?;
            (target, visual, frame)
        };
        if let Some(f) = &frame {
            dev.check(f.fit(&composition, &visual, size))?;
        }
        let chains = RefCell::new(Chains { size, full: None, from: 0, desktop: None, shared: None, strip: None, narrowed: false, settled: None });
        let surface = Self { dev: dev.clone(), composition, group, _target: target, visual, buffers, chains, frame };
        if kind == Kind::Desktop {
            return Ok(surface);
        }
        let full = dev.create_swap_chain(size.0, size.1, buffers)?;
        surface.put_up(&full, 0)?;
        surface.chains.borrow_mut().full = Some(full);
        Ok(surface)
    }

    /// Shows a chain with its first row at `top`, in one step. The card has drawn it by then: the compositor shows a
    /// new chain empty for a frame if its first picture is still on its way.
    fn put_up(&self, chain: &SwapChain, top: u32) -> Result<()> {
        self.dev.landed();
        chain.attach(&self.visual)?;
        // SAFETY: our own visual.
        self.dev.check(unsafe { self.visual.RemoveAllVisuals().and_then(|()| self.visual.SetOffsetY2(top as f32)).and_then(|()| self.composition.Commit()) })
    }

    pub fn resize(&self, width: u32, height: u32) -> Result<()> {
        let size = at_least_one((width, height));
        let c = &mut *self.chains.borrow_mut();
        if c.size == size {
            return Ok(());
        }
        if c.narrowed || c.from > 0 {
            // What is up stays up until the new chain stands in its place.
            if c.narrowed {
                c.full = None;
            }
            let full = self.dev.create_swap_chain(size.0, size.1, self.buffers)?;
            if let Err(e) = self.put_up(&full, 0) {
                self.put_back(c);
                return Err(e);
            }
            (c.full, c.from, c.narrowed, c.settled) = (Some(full), 0, false, None);
        } else if let Some(full) = &c.full {
            full.resize(size.0, size.1)?;
        }
        (c.size, c.strip, c.desktop) = (size, None, None);
        if let Some(f) = &self.frame {
            f.fit(&self.composition, &self.visual, size)?;
            // SAFETY: shows what was just set.
            unsafe { self.composition.Commit()? };
        }
        Ok(())
    }

    /// An empty frame, shown by [`Self::end`].
    pub fn begin(&self) {
        // A failure shows in `end`.
        let _ = self.shown(|chain, _, _| self.clear(chain));
    }

    pub fn end(&self) -> Result<()> {
        self.shown(|chain, _, _| chain.present())
    }

    /// Calls it with the chain that is on the screen, its size and its first row.
    fn shown(&self, call: impl FnOnce(&SwapChain, (u32, u32), u32) -> Result<()>) -> Result<()> {
        let c = self.chains.borrow();
        match (&c.strip, &c.full) {
            (Some(s), _) if c.narrowed => call(&s.chain, s.size, s.top),
            (_, Some(full)) => call(full, (c.size.0, c.size.1 - c.from), c.from),
            _ => Ok(()),
        }
    }

    fn clear(&self, chain: &SwapChain) -> Result<()> {
        self.dev.with_dxgi(|| {
            let buffer = chain.buffer()?;
            let mut view = None;
            // SAFETY: a view of the chain's own buffer, used under the lock and let go of here.
            unsafe {
                self.dev.d3d().CreateRenderTargetView(&buffer, None, Some(&mut view))?;
                if let Some(view) = &view {
                    self.dev.d3d().GetImmediateContext()?.ClearRenderTargetView(view, &[0.0; 4]);
                }
            }
            Ok(())
        })
    }

    /// Copies the rows from `top` on into the chain, and shows them.
    fn fill(&self, chain: &SwapChain, room: (u32, u32), rows: &Rows, top: u32) -> Result<()> {
        let Rows { picture, size, first } = *rows;
        // Only what both have.
        let from = top.max(first);
        let (w, h) = (size.0.min(room.0), size.1.min(top + room.1).saturating_sub(from));
        if (w, h) != room {
            self.clear(chain)?;
        }
        if h > 0 {
            self.dev.with_dxgi(|| {
                let buffer = chain.buffer()?;
                let part = D3D11_BOX { left: 0, top: from - first, front: 0, right: w, bottom: from - first + h, back: 1 };
                // SAFETY: under the lock; the box lies inside the picture and inside the buffer.
                unsafe {
                    let ctx = self.dev.d3d().GetImmediateContext()?;
                    if size == room && from == 0 {
                        ctx.CopyResource(&buffer, picture);
                    } else {
                        ctx.CopySubresourceRegion(&buffer, 0, 0, from - top, 0, picture, 0, Some(&part));
                    }
                }
                Ok(())
            })?;
        }
        chain.present()
    }

    /// Shows a finished picture.
    pub(crate) fn lay(&self, rows: &Rows) -> Result<()> {
        let mut c = self.chains.borrow_mut();
        if let Some(top) = c.settled {
            drop(c);
            return self.narrow(rows, top);
        }
        if !c.narrowed && c.full.is_none() {
            if rows.size == c.size && rows.first == 0 && self.paint_desktop(&mut c, rows.picture).is_ok() {
                return Ok(());
            }
            // Fall back to ordinary presentation if the driver refuses a composition surface.
            let full = self.dev.create_swap_chain(c.size.0, c.size.1, self.buffers)?;
            self.fill(&full, c.size, rows, 0)?;
            self.put_up(&full, 0)?;
            (c.full, c.from) = (Some(full), 0);
            c.desktop = None;
            return Ok(());
        }
        drop(c);
        self.shown(|chain, room, top| self.fill(chain, room, rows, top))
    }

    fn paint_desktop(&self, c: &mut Chains, picture: &ID3D11Texture2D) -> Result<()> {
        let Some(group) = &self.group else { return Err(E_FAIL.into()) };
        if let Some(own) = &c.desktop {
            paint(&self.dev, own, picture, (0, 0), c.size)?;
        } else {
            let own = group.part(picture, (0, 0), c.size)?;
            // SAFETY: our own visual, whose content and boxes are changed in one step.
            unsafe {
                self.visual.SetContent(&own)?;
                self.visual.RemoveAllVisuals()?;
            }
            (c.desktop, c.shared) = (Some(own), None);
        }
        // SAFETY: shows what was just painted.
        unsafe { self.composition.Commit() }
    }

    /// Shows a picture other desktops show too, with `boxes` of `frame`, in pixels, over it: together they are the
    /// frame that is shown now. The next [`Self::lay`] has a surface of its own again.
    pub(crate) fn share(&self, frame: &ID3D11Texture2D, under: &Canvas, boxes: &[Rect]) -> Result<bool> {
        let c = &mut *self.chains.borrow_mut();
        let Some(group) = self.group.as_ref().filter(|_| c.desktop.is_some() && c.full.is_none() && under.size() == c.size) else { return Ok(false) };
        let base = group.base(under)?;
        self.put_boxes(c.size, boxes, Some(&base.content), |at, size| self.still(frame, at, size))?;
        (c.desktop, c.shared) = (None, Some(base));
        Ok(true)
    }

    /// A box of a picture to show while it stands still, in a chain of its own: surfaces of the compositor lie on a
    /// sheet of 4 MB, however small.
    fn still(&self, from: &ID3D11Texture2D, at: (u32, u32), (w, h): (u32, u32)) -> Result<IUnknown> {
        let chain = self.dev.create_swap_chain(w, h, 2)?;
        self.dev.with_dxgi(|| {
            let part = D3D11_BOX { left: at.0, top: at.1, front: 0, right: at.0 + w, bottom: at.1 + h, back: 1 };
            // SAFETY: under the lock; the box lies inside the picture and is as large as the buffer.
            unsafe { self.dev.d3d().GetImmediateContext()?.CopySubresourceRegion(&chain.buffer()?, 0, 0, 0, 0, from, 0, Some(&part)) };
            Ok(())
        })?;
        chain.present()?;
        chain.content()
    }

    /// Shows `boxes`, in pixels, each with what `make` has for its place and size, over `under` or nothing.
    fn put_boxes(&self, room: (u32, u32), boxes: &[Rect], under: Option<&IUnknown>, make: impl Fn((u32, u32), (u32, u32)) -> Result<IUnknown>) -> Result<()> {
        // All of it is there before any of it is shown.
        let mut over = Vec::new();
        for b in boxes {
            let (x, y) = (b.x.floor().max(0.0) as u32, b.y.floor().max(0.0) as u32);
            let (r, l) = ((b.right().ceil() as u32).min(room.0), (b.bottom().ceil() as u32).min(room.1));
            if x >= r || y >= l {
                continue;
            }
            let part = make((x, y), (r - x, l - y))?;
            // SAFETY: a visual of the same device.
            unsafe {
                let v = self.composition.CreateVisual()?;
                v.SetOffsetX2(x as f32)?;
                v.SetOffsetY2(y as f32)?;
                v.SetContent(&part)?;
                over.push(v);
            }
        }
        self.dev.landed();
        // SAFETY: our own visuals, changed in one step.
        unsafe {
            self.visual.SetContent(under)?;
            self.visual.RemoveAllVisuals()?;
            self.visual.SetOffsetY2(0.0)?;
            for v in &over {
                self.visual.AddVisual(v, true, None::<&IDCompositionVisual>)?;
            }
            self.composition.Commit()
        }
    }

    /// Shows only `boxes` of a finished picture until the next one comes, which gets the rows from `top` on: no chain
    /// is held for a picture that stands still. All beside them must be clear. What was up before stays until
    /// [`Self::let_go`].
    pub(crate) fn settle(&self, rows: &Rows, top: u32, boxes: &[Rect]) -> Result<()> {
        let c = &mut *self.chains.borrow_mut();
        let top = top.clamp(rows.first, c.size.1 - 1);
        let below = |b: &Rect| Rect { y: b.y.max(top as f32), h: b.bottom() - b.y.max(top as f32), ..*b };
        let made = self.put_boxes(rows.size, &boxes.iter().map(below).collect::<Vec<_>>(), None, |(x, y), size| self.still(rows.picture, (x, y - rows.first), size));
        self.dev.check(made)?;
        (c.narrowed, c.settled) = (true, Some(top));
        Ok(())
    }

    /// The first row that is shown, where only a strip is.
    pub fn narrowed(&self) -> Option<u32> {
        let c = self.chains.borrow();
        c.settled.or(c.strip.as_ref().filter(|_| c.narrowed).map(|s| s.top))
    }

    /// What it holds on the card, for `MENISCUS_HEAPS`.
    pub fn holds(&self) -> String {
        let c = self.chains.borrow();
        format!("{}x{} full {} from {} strip {} settled {:?} desktop {} shared {}", c.size.0, c.size.1, c.full.is_some(), c.from, c.strip.is_some(), c.settled, c.desktop.is_some(), c.shared.is_some())
    }

    /// Whether it shows no more than boxes: see [`Board::settle`](crate::glass::Board::settle).
    pub fn settled(&self) -> bool {
        self.chains.borrow().settled.is_some()
    }

    /// From now on only the rows from `top` on are shown, out of a chain no larger than they are. All above them
    /// must be clear. The full chain stays until [`Self::let_go`].
    pub(crate) fn narrow(&self, rows: &Rows, top: u32) -> Result<()> {
        let c = &mut *self.chains.borrow_mut();
        let top = top.min(c.size.1 - 1);
        let room = (c.size.0, c.size.1 - top);
        let new = match &c.strip {
            Some(s) if (s.size, s.top) == (room, top) => None,
            _ => Some(Strip { chain: self.dev.create_swap_chain(room.0, room.1, self.buffers)?, size: room, top }),
        };
        let Some(strip) = new.as_ref().or(c.strip.as_ref()) else { return Ok(()) };
        // Filled before it is seen: no frame is empty or in the wrong place.
        self.fill(&strip.chain, room, rows, top)?;
        if let Err(e) = self.put_up(&strip.chain, top) {
            self.put_back(c);
            return Err(e);
        }
        if new.is_some() {
            c.strip = new;
        }
        (c.narrowed, c.settled) = (true, None);
        Ok(())
    }

    /// The first row there is room for on the screen.
    pub fn from(&self) -> u32 {
        self.narrowed().unwrap_or(self.chains.borrow().from)
    }

    /// Shows the rows from `top` on, or more, beginning with this picture. All above them must be clear.
    pub(crate) fn widen(&self, rows: &Rows, top: u32) -> Result<()> {
        if self.narrowed().is_none() && self.chains.borrow().from <= top {
            return self.lay(rows);
        }
        let c = &mut *self.chains.borrow_mut();
        let top = top.min(c.size.1 - 1);
        // One that was up just now does, if it has room enough.
        let (new, top) = match &c.full {
            Some(_) if c.from <= top => (None, c.from),
            _ => (Some(self.dev.create_swap_chain(c.size.0, c.size.1 - top, self.buffers)?), top),
        };
        let Some(full) = new.as_ref().or(c.full.as_ref()) else { return Ok(()) };
        self.fill(full, (c.size.0, c.size.1 - top), rows, top)?;
        if let Err(e) = self.put_up(full, top) {
            self.put_back(c);
            return Err(e);
        }
        if new.is_some() {
            c.full = new;
        }
        (c.from, c.narrowed, c.settled) = (top, false, None);
        Ok(())
    }

    /// What was up before stays up: nothing of a step that failed may come with the next one.
    fn put_back(&self, c: &Chains) {
        let _ = match (&c.strip, &c.full) {
            (Some(s), _) if c.narrowed => self.put_up(&s.chain, s.top),
            (_, Some(full)) => self.put_up(full, c.from),
            _ => Ok(()),
        };
    }

    /// Frees the full chain, once the compositor surely shows the strip.
    pub fn let_go(&self) {
        let c = &mut *self.chains.borrow_mut();
        if c.narrowed {
            c.full = None;
        }
        if c.settled.is_some() {
            c.strip = None;
        }
        if self.group.is_some() || c.settled.is_some() {
            // What is no longer shown is only given back with the steps after the one that took it away: up to three,
            // some time apart (`--shots .../mem`).
            // SAFETY: a step without a change.
            let _ = unsafe { self.composition.Commit() };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::Graphics::Direct3D11::{D3D11_BIND_RENDER_TARGET, D3D11_TEXTURE2D_DESC, D3D11_USAGE_DEFAULT};
    use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_SAMPLE_DESC};
    use windows::Win32::UI::WindowsAndMessaging::*;
    use windows_core::w;

    fn all_of(picture: &ID3D11Texture2D, size: (u32, u32)) -> Rows<'_> {
        Rows { picture, size, first: 0 }
    }

    struct Window(HWND);

    impl Window {
        fn new(more: WINDOW_EX_STYLE) -> Self {
            // SAFETY: a window of this thread, of a class Windows has.
            Self(unsafe { CreateWindowExW(WS_EX_NOREDIRECTIONBITMAP | more, w!("STATIC"), None, WS_POPUP, 0, 0, 200, 100, None, None, None, None) }.unwrap())
        }
    }

    impl Drop for Window {
        fn drop(&mut self) {
            // SAFETY: made in `new`, on this thread.
            let _ = unsafe { DestroyWindow(self.0) };
        }
    }

    fn picture(dev: &Device, w: u32, h: u32) -> ID3D11Texture2D {
        let desc = D3D11_TEXTURE2D_DESC {
            Width: w,
            Height: h,
            MipLevels: 1,
            ArraySize: 1,
            Format: DXGI_FORMAT_B8G8R8A8_UNORM,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Usage: D3D11_USAGE_DEFAULT,
            BindFlags: D3D11_BIND_RENDER_TARGET.0 as u32,
            ..Default::default()
        };
        let mut out = None;
        // SAFETY: the description and the result are locals.
        unsafe { dev.d3d().CreateTexture2D(&desc, None, Some(&mut out)) }.unwrap();
        out.unwrap()
    }

    /// The size of what is on the screen, by its buffer.
    fn room(s: &Surface) -> (u32, u32) {
        let mut desc = D3D11_TEXTURE2D_DESC::default();
        s.shown(|chain, _, _| {
            // SAFETY: the result is a local.
            unsafe { chain.buffer()?.GetDesc(&mut desc) };
            Ok(())
        })
        .unwrap();
        (desc.Width, desc.Height)
    }

    /// Shows a window of its own for a moment, over a plain one: in its corners the shadow goes on without a step,
    /// whatever the window looks like.
    #[test]
    #[ignore = "shows a window"]
    fn round_corners_as_they_look() {
        use windows::Win32::Graphics::Dwm::*;
        use windows::Win32::Graphics::Gdi::*;
        use windows::Win32::UI::Controls::MARGINS;
        const SIZE: (i32, i32) = (960, 660);
        // SAFETY: windows of this thread; the picture's buffer is as large as told.
        unsafe {
            let run = |ms: u64| {
                let end = std::time::Instant::now() + std::time::Duration::from_millis(ms);
                while std::time::Instant::now() < end {
                    let mut m = MSG::default();
                    while PeekMessageW(&mut m, None, 0, 0, PM_REMOVE).as_bool() {
                        DispatchMessageW(&m);
                    }
                    std::thread::sleep(std::time::Duration::from_millis(5));
                }
            };
            let dev = Device::new().unwrap();
            let paper = CreateWindowExW(WS_EX_TOPMOST | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW, w!("STATIC"), None, WS_POPUP, 100, 100, SIZE.0, SIZE.1, None, None, None, None).unwrap();
            let _ = ShowWindow(paper, SW_SHOWNOACTIVATE);
            use windows::Win32::Foundation as F;
            unsafe extern "system" fn frameless(h: HWND, m: u32, w: F::WPARAM, l: F::LPARAM) -> F::LRESULT {
                // SAFETY: passes the message of this window on.
                if m == WM_NCCALCSIZE { F::LRESULT(0) } else { unsafe { DefWindowProcW(h, m, w, l) } }
            }
            let class = WNDCLASSW { lpfnWndProc: Some(frameless), lpszClassName: w!("MeniscusCorners"), ..Default::default() };
            RegisterClassW(&class);
            let hwnd = CreateWindowExW(WS_EX_NOREDIRECTIONBITMAP | WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW, w!("MeniscusCorners"), None, WS_OVERLAPPEDWINDOW, 180, 160, 800, 500, None, None, None, None).unwrap();
            let _ = DwmExtendFrameIntoClientArea(hwnd, &MARGINS { cyTopHeight: 1, ..Default::default() });
            let (off, none) = (DWMWCP_DONOTROUND, DWMWA_COLOR_NONE);
            let _ = DwmSetWindowAttribute(hwnd, DWMWA_WINDOW_CORNER_PREFERENCE, (&raw const off).cast(), 4);
            let _ = DwmSetWindowAttribute(hwnd, DWMWA_BORDER_COLOR, (&raw const none).cast(), 4);
            let s = Surface::window(&dev, hwnd, 800, 500).unwrap();
            s.rim(Some(0x004E_4A4A));
            s.lay(&all_of(&picture(&dev, 800, 500), (800, 500))).unwrap();
            let _ = SetLayeredWindowAttributes(hwnd, Default::default(), 255, LWA_ALPHA);
            let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
            let screen = GetDC(None);
            let (dc, bmp) = (CreateCompatibleDC(Some(screen)), CreateCompatibleBitmap(screen, SIZE.0, SIZE.1));
            SelectObject(dc, bmp.into());
            for (dark, active) in [(true, true), (true, false), (false, true), (false, false)] {
                let on = i32::from(dark);
                let _ = DwmSetWindowAttribute(hwnd, DWMWA_USE_IMMERSIVE_DARK_MODE, (&raw const on).cast(), 4);
                s.rim(dark.then_some(0x004E_4A4A));
                // The shadow of an active window, without making it one.
                SendMessageW(hwnd, WM_NCACTIVATE, Some(F::WPARAM(usize::from(active))), Some(F::LPARAM(-1)));
                s.awake(active);
                run(900);
                BitBlt(dc, 0, 0, SIZE.0, SIZE.1, Some(screen), 100, 100, SRCCOPY).unwrap();
                let mut info = BITMAPINFO { bmiHeader: BITMAPINFOHEADER { biSize: 40, biWidth: SIZE.0, biHeight: -SIZE.1, biPlanes: 1, biBitCount: 32, ..Default::default() }, ..Default::default() };
                let mut px = vec![0u8; (SIZE.0 * SIZE.1 * 4) as usize];
                GetDIBits(dc, bmp, 0, SIZE.1 as u32, Some(px.as_mut_ptr().cast()), &mut info, DIB_RGB_COLORS);
                std::fs::write(std::env::temp_dir().join(format!("meniscus-corners-{on}{}.bgra", i32::from(active))), &px).unwrap();
                // From the paper into the window, a few pixels beside each of its corners.
                let at = |x: i32, y: i32| i32::from(px[((y * SIZE.0 + x) * 4) as usize]);
                for (x, y, dx, dy) in [(80, 60, 1, 1), (879, 60, -1, 1), (80, 559, 1, -1), (879, 559, -1, -1)] {
                    for far in [3, 5, 7] {
                        let (across, down) = (|i: i32| at(x + dx * i, y + dy * far), |i: i32| at(x + dx * far, y + dy * i));
                        let steps = (0..3).map(|i| (across(i) - across(i + 1)).abs().max((down(i) - down(i + 1)).abs())).max();
                        assert!(steps < Some(9), "{steps:?} at {x} {y}, {far} in, dark {dark}, active {active}");
                    }
                }
            }
            let _ = (DeleteDC(dc), DeleteObject(bmp.into()), ReleaseDC(None, screen), DestroyWindow(hwnd), DestroyWindow(paper));
        }
    }

    #[test]
    fn the_desktop_uses_one_surface_across_frames_and_resizes() {
        let (dev, window) = (Device::new().unwrap(), Window::new(Default::default()));
        let s = Surface::desktop(&dev, window.0, 200, 100).unwrap();
        for (w, h) in [(200, 100), (400, 300), (200, 100)] {
            s.resize(w, h).unwrap();
            let frame = picture(&dev, w, h);
            s.lay(&all_of(&frame, (w, h))).unwrap();
            let first = s.chains.borrow().desktop.clone().unwrap();
            s.lay(&all_of(&frame, (w, h))).unwrap();
            assert_eq!(s.chains.borrow().desktop.as_ref(), Some(&first));
            assert!(s.chains.borrow().full.is_none());
        }
    }

    #[test]
    fn desktops_that_look_alike_show_one_picture() {
        let dev = Device::new().unwrap();
        let (a, b) = (Window::new(Default::default()), Window::new(Default::default()));
        let (a, b) = (Surface::desktop(&dev, a.0, 200, 100).unwrap(), Surface::desktop(&dev, b.0, 200, 100).unwrap());
        let paper = |c| Canvas::of_pixels(&dev, 200, 100, &[c; 200 * 100 * 4]).unwrap();
        let (one, other, frame) = (paper(9), paper(7), picture(&dev, 200, 100));
        let base = |s: &Surface| s.chains.borrow().shared.clone();
        assert!(!a.share(&frame, &one, &[]).unwrap(), "nothing is shown yet");
        for _ in 0..2 {
            for s in [&a, &b] {
                s.lay(&all_of(&frame, (200, 100))).unwrap();
                assert!(base(s).is_none() && s.share(&frame, &one, &[Rect::new(-5.0, 10.0, 40.5, 500.0), Rect::new(300.0, 0.0, 9.0, 9.0)]).unwrap());
                assert!(s.chains.borrow().desktop.is_none());
            }
            assert!(Rc::ptr_eq(&base(&a).unwrap(), &base(&b).unwrap()));
        }
        // Another wallpaper on one of them.
        b.lay(&all_of(&frame, (200, 100))).unwrap();
        assert!(b.share(&frame, &other, &[]).unwrap() && !Rc::ptr_eq(&base(&a).unwrap(), &base(&b).unwrap()));
        // One of another size keeps what it has.
        b.resize(300, 100).unwrap();
        b.lay(&all_of(&picture(&dev, 300, 100), (300, 100))).unwrap();
        assert!(!b.share(&frame, &one, &[]).unwrap() && base(&b).is_none());
        // With the last one the picture goes.
        let left = Rc::downgrade(&base(&a).unwrap());
        a.lay(&all_of(&frame, (200, 100))).unwrap();
        assert!(left.upgrade().is_none());
    }

    #[test]
    fn a_wallpaper_made_for_it_is_shown_without_a_copy() {
        let (dev, window) = (Device::new().unwrap(), Window::new(Default::default()));
        let s = Surface::desktop(&dev, window.0, 200, 100).unwrap();
        let board = crate::glass::board::Board::new(&dev, (200, 100), 1.0).unwrap();
        let frame = picture(&dev, 200, 100);
        for _ in 0..2 {
            let paper = board.canvas_to_show(|| ()).unwrap();
            s.lay(&all_of(&frame, (200, 100))).unwrap();
            assert!(paper.to_show() && s.share(&frame, &paper, &[Rect::new(0.0, 0.0, 9.0, 9.0)]).unwrap());
            let base = s.chains.borrow().shared.clone().unwrap();
            // Only Windows 11 has it; what is there has to work.
            assert!(base.direct.as_ref().is_none_or(|d| !d.is_lost()));
            println!("shown directly: {}", base.direct.is_some());
        }
        assert!(!Canvas::of_pixels(&dev, 9, 9, &[0; 9 * 9 * 4]).unwrap().to_show());
    }

    #[test]
    fn a_surface_takes_any_size() {
        let (dev, window) = (Device::new().unwrap(), Window::new(Default::default()));
        let s = Surface::on(&dev, window.0, 0, 0, 2).unwrap();
        assert_eq!(room(&s), (1, 1));
        s.resize(0, 1).unwrap();
        assert_eq!(room(&s), (1, 1));
        s.resize(200, 100).unwrap();
        assert_eq!(room(&s), (200, 100));
        s.begin();
        s.end().unwrap();
        // Right after a frame, as a window that is being pulled larger does it.
        s.resize(210, 90).unwrap();
        assert_eq!(room(&s), (210, 90));
        for (w, h) in [(210, 90), (400, 300), (20, 10), (20, 300)] {
            s.lay(&all_of(&picture(&dev, w, h), (w, h))).unwrap();
        }
    }

    #[test]
    fn it_rests_on_a_strip() {
        let (dev, window) = (Device::new().unwrap(), Window::new(Default::default()));
        let s = Surface::on(&dev, window.0, 200, 100, 2).unwrap();
        let whole = picture(&dev, 200, 100);
        let lay = || s.lay(&all_of(&whole, (200, 100))).unwrap();
        s.let_go();
        lay();
        for _ in 0..3 {
            s.narrow(&all_of(&whole, (200, 100)), 80).unwrap();
            assert_eq!((s.narrowed(), room(&s)), (Some(80), (200, 20)));
            lay();
            s.let_go();
            assert!(s.chains.borrow().full.is_none());
            lay();
            // As much as is needed, and more once more is.
            for (top, has) in [(50, 50), (60, 50), (50, 50), (10, 10), (0, 0), (50, 0)] {
                s.widen(&all_of(&whole, (200, 100)), top).unwrap();
                assert_eq!((s.narrowed(), s.from(), room(&s)), (None, has, (200, 100 - has)));
                lay();
            }
            s.narrow(&all_of(&whole, (200, 100)), 80).unwrap();
            s.let_go();
            s.widen(&all_of(&whole, (200, 100)), 30).unwrap();
            assert_eq!((s.from(), room(&s)), (30, (200, 70)));
            // Asked for before the larger one was given back.
            s.narrow(&all_of(&whole, (200, 100)), 80).unwrap();
            s.widen(&all_of(&whole, (200, 100)), 20).unwrap();
            assert_eq!((s.from(), room(&s)), (20, (200, 80)));
        }
        s.resize(200, 90).unwrap();
        assert_eq!((s.from(), room(&s)), (0, (200, 90)));
        s.resize(200, 100).unwrap();
        lay();
        s.narrow(&all_of(&whole, (200, 100)), 80).unwrap();
        s.resize(300, 120).unwrap();
        assert_eq!((s.narrowed(), room(&s)), (None, (300, 120)));
        let larger = picture(&dev, 300, 120);
        s.lay(&all_of(&larger, (300, 120))).unwrap();
        s.narrow(&all_of(&larger, (300, 120)), 80).unwrap();
        assert_eq!((s.narrowed(), room(&s)), (Some(80), (300, 40)));
    }

    /// A window that draws all the time does not hold the others up.
    #[test]
    #[ignore = "a measurement: shows a window for two seconds"]
    fn the_lock_is_free_while_a_frame_waits() {
        use std::sync::atomic::{AtomicBool, Ordering};
        use std::time::{Duration, Instant};
        let dev = Device::new().unwrap();
        let done = AtomicBool::new(false);
        let mut waits = std::thread::scope(|threads| {
            threads.spawn(|| {
                let window = Window::new(WS_EX_TOPMOST | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW);
                // SAFETY: this thread's window.
                let _ = unsafe { ShowWindow(window.0, SW_SHOWNOACTIVATE) };
                let s = Surface::on(&dev, window.0, 200, 100, 2).unwrap();
                while !done.load(Ordering::Relaxed) {
                    s.begin();
                    s.end().unwrap();
                }
            });
            let (from, mut waits) = (Instant::now(), Vec::new());
            while from.elapsed() < Duration::from_secs(2) {
                let t = Instant::now();
                dev.with_dxgi(|| Ok(())).unwrap();
                waits.push(t.elapsed());
                std::thread::sleep(Duration::from_millis(1));
            }
            done.store(true, Ordering::Relaxed);
            waits
        });
        waits.sort();
        let most = waits[waits.len() * 95 / 100];
        println!("95 % of {} waits: {most:?} at most", waits.len());
        assert!(most < Duration::from_millis(2));
    }
}

//! A surface made of layers: Direct2D draws on it, and a pane laid over it bends whatever is there
//! already. Any number of panes, each over the ones before, and two shapes of one pane melt into
//! one another.
//!
//! The layers are drawn into a picture first, then shown: a pane must read what lies under it, which
//! a window's own buffer does not allow.

use super::geometry::{Point, Rect};
use super::gauge::Gauge;
use super::gpu::{Canvas, Frame, Gpu, Made, Shown, form, made, rows, texture, view};
use super::morph::Layer;
use super::recipe::{Recipe, Tone};
use crate::surface::Rows;
use crate::{Device, Surface};
use std::cell::{Cell, RefCell};
use windows::Win32::Graphics::Direct2D::Common::{D2D_RECT_F, D2D_RECT_U, D2D_SIZE_U, D2D1_ALPHA_MODE, D2D1_ALPHA_MODE_IGNORE, D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_PIXEL_FORMAT};
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Dxgi::IDXGISurface;
use windows_core::{Interface, Result};
use windows_numerics::Matrix3x2;

/// How far a pane reads outside its outline, in DIPs: the widest bend and the widest blur.
const READ: f32 = 64.0;
/// Copies begin on multiples of so many pixels.
const GRID: f32 = 32.0;
/// The same for the part of a picture that has no smaller sizes of its own. It begins and ends where all the sizes
/// that are read have whole points, so they are the ones all of the picture would have.
const EVEN: f32 = 64.0;
/// The copies of what lies under a pane are made at steps of this size, so a moving pane does not
/// ask for a new texture at every frame.
const STEP: f32 = 256.0;

/// A light in a glass: where it stands, how far it reaches and how bright it is there. See `Ui::light`.
#[derive(Clone, Copy, Debug)]
pub struct Light {
    pub at: Point,
    pub reach: f32,
    pub glow: f32,
}

/// One pane of glass. Every length is in DIPs.
#[derive(Clone, Copy)]
pub struct Pane<'a> {
    pub rect: Rect,
    pub radius: f32,
    /// A second drop, which merges with the first where they are closer than about `melt`.
    pub other: Option<(Rect, f32)>,
    pub melt: f32,
    pub look: Recipe,
    pub opacity: f32,
    /// What it stands on: a picture of the whole surface, or what was drawn so far.
    pub under: Option<&'a Canvas>,
    /// What it carries while it moves, the lower one first, drawn once.
    pub faces: [Option<(&'a Canvas, Layer)>; 2],
    /// How much of the glass has dissolved from around its faces, which stay.
    pub gone: f32,
    pub light: Option<Light>,
    /// How high a lens it is on its way, contents and all: see [`super::morph::Morph::lens`].
    pub lens: f32,
}

impl<'a> Pane<'a> {
    pub fn new(rect: Rect, radius: f32, tone: impl Into<Tone>) -> Self {
        Self {
            rect,
            radius,
            other: None,
            melt: 0.0,
            look: Recipe::sized(tone, rect.shorter()),
            opacity: 1.0,
            under: None,
            faces: [None; 2],
            gone: 0.0,
            light: None,
            lens: 0.0,
        }
    }

    pub fn over(self, picture: &'a Canvas) -> Self {
        Self { under: Some(picture), ..self }
    }
}

#[derive(Clone)]
struct Stage {
    /// The first row of the surface it has.
    top: u32,
    texture: ID3D11Texture2D,
    bitmap: ID2D1Bitmap1,
}

struct Copy {
    texture: ID3D11Texture2D,
    shown: Shown,
}

/// A part of a picture with its smaller sizes.
struct Part {
    of: Canvas,
    /// Where it lies in it, in pixels.
    at: Rect,
    shown: Shown,
}

pub struct Board {
    gpu: Gpu,
    /// Draw with it between [`Board::begin`] and [`Board::end`], in DIPs.
    pub ctx: ID2D1DeviceContext,
    pub scale: f32,
    size: (u32, u32),
    /// Where the layers are drawn: there from the first frame to the next [`Board::rest`].
    stage: RefCell<Option<Stage>>,
    /// Nothing is drawn above this row: see [`Board::only`].
    top: Cell<u32>,
    under: RefCell<Option<Copy>>,
    /// What glass stood on last, where that was a picture without its smaller sizes.
    part: RefCell<Option<Part>>,
    /// Left is right: see [`Board::mirror`].
    mirrored: Cell<bool>,
}

/// A part of an earlier frame, and where it was.
pub struct Print(ID2D1Bitmap1, Rect);

impl Board {
    pub fn new(dev: &Device, size: (u32, u32), scale: f32) -> Result<Self> {
        let ctx = dev.create_context()?;
        // SAFETY: plain state of a context made here.
        unsafe { ctx.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE) };
        let board = Self { gpu: Gpu::new(dev)?, ctx, scale, size, stage: RefCell::default(), top: Cell::new(0), under: RefCell::default(), part: RefCell::default(), mirrored: Cell::new(false) };
        board.aim();
        Ok(board)
    }

    fn aim(&self) {
        let dpi = 96.0 * self.scale;
        // SAFETY: our own context and bitmap.
        unsafe {
            self.ctx.SetTarget(self.stage.borrow().as_ref().and_then(|s| s.bitmap.cast::<ID2D1Image>().ok()).as_ref());
            self.ctx.SetDpi(dpi, dpi);
        }
    }

    fn stage(&self) -> Result<Stage> {
        made(self.stage.borrow().clone())
    }

    /// Nothing moves: the pictures only frames are made with go, as large as the surface each. What the
    /// window shows stays, and the next frame makes them again.
    pub fn rest(&self) {
        (self.stage.take(), self.under.take(), self.part.take());
        self.aim();
    }

    pub fn device(&self) -> &Device {
        &self.gpu.dev
    }

    pub fn size(&self) -> (u32, u32) {
        self.size
    }

    pub fn resize(&mut self, size: (u32, u32), scale: f32) -> Result<()> {
        if self.size != size {
            self.size = size;
            (self.stage.take(), self.under.take(), self.part.take());
        }
        self.scale = scale;
        self.aim();
        Ok(())
    }

    /// The surface's box in DIPs.
    pub fn bounds(&self) -> Rect {
        let (w, h) = self.size;
        Rect::new(0.0, 0.0, w as f32 / self.scale, h as f32 / self.scale)
    }

    /// The next frames draw nothing above this row of pixels: no memory is held for what is there. The place of
    /// everything stays as it is.
    pub fn only(&self, top: u32) {
        self.top.set(top.min(self.size.1.saturating_sub(1)));
    }

    /// Everything is drawn as in a mirror from the next frame on, for languages that run from the right. Whoever draws
    /// goes on counting from the left; what has to be read is turned back by who draws it. Not between `begin` and `end`.
    pub fn mirror(&self, on: bool) {
        self.mirrored.set(on);
    }

    pub fn mirrored(&self) -> bool {
        self.mirrored.get()
    }

    /// How a picture `wide` DIPs wide is drawn into.
    fn way(&self, wide: f32) -> Matrix3x2 {
        if self.mirrored.get() { Matrix3x2 { M11: -1.0, M12: 0.0, M21: 0.0, M22: 1.0, M31: wide, M32: 0.0 } } else { Matrix3x2::identity() }
    }

    /// `r` as it lies on the surface, and back.
    fn seen(&self, r: Rect) -> Rect {
        if self.mirrored.get() { Rect { x: self.size.0 as f32 / self.scale - r.right(), ..r } } else { r }
    }

    pub fn begin(&self) {
        let (want, has) = (self.top.get(), self.stage.borrow().as_ref().map(|s| s.top));
        if has.is_none_or(|has| has > want) {
            // One that grew and needs more yet gets all of it, or it would be made anew again and again. It is only
            // smaller again after a rest.
            let (w, h) = self.size;
            let top = if has.is_some_and(|has| h - has > h / 3) { 0 } else { want };
            self.stage.take();
            // Without one the frame has no target, and `end` says so.
            self.stage.replace(stage(&self.gpu.dev, &self.ctx, (w, h - top)).ok().map(|s| Stage { top, ..s }));
            self.aim();
        }
        self.clear();
        let top = self.first();
        if top > 0 || self.mirrored.get() {
            let way = Matrix3x2 { M32: -(top as f32) / self.scale, ..self.way(self.size.0 as f32 / self.scale) };
            // SAFETY: our own context; `end` puts it back.
            unsafe { self.ctx.SetTransform(&way) };
        }
    }

    /// The first row the frame that is there has.
    fn first(&self) -> u32 {
        self.stage.borrow().as_ref().map_or(0, |s| s.top)
    }

    fn clear(&self) {
        // SAFETY: balanced by `end`.
        unsafe {
            self.ctx.BeginDraw();
            self.ctx.Clear(None);
        }
    }

    pub fn end(&self) -> Result<()> {
        let _part = crate::meter::part("EndDraw");
        // SAFETY: balances `begin`.
        self.gpu.dev.check(unsafe {
            self.ctx.SetTransform(&Matrix3x2::identity());
            self.ctx.EndDraw(None, None)
        })
    }

    /// Shows the finished layers on a window's own surface of the same size: a plain copy.
    pub fn show(&self, on: &Surface) -> Result<()> {
        let _part = crate::meter::part("copy to window");
        let Ok(stage) = self.stage() else { return Ok(()) };
        on.lay(&self.rows(&stage))
    }

    /// [`Surface::narrow`] with the last frame.
    pub fn narrow(&self, on: &Surface, top: u32) -> Result<()> {
        let Ok(stage) = self.stage() else { return Ok(()) };
        on.narrow(&self.rows(&stage), top)
    }

    /// [`Surface::settle`] with the last frame. False where there is none.
    pub fn settle(&self, on: &Surface, top: u32, boxes: &[Rect]) -> Result<bool> {
        let Ok(stage) = self.stage() else { return Ok(false) };
        on.settle(&self.rows(&stage), top, boxes).map(|()| true)
    }

    /// [`Surface::share`] with the last frame. False where there is none, or the surface shows it otherwise.
    pub fn share(&self, on: &Surface, under: &Canvas, boxes: &[Rect]) -> Result<bool> {
        let Ok(stage) = self.stage() else { return Ok(false) };
        on.share(&stage.texture, under, boxes)
    }

    /// [`Surface::widen`] with the frame just drawn.
    pub fn widen(&self, on: &Surface, top: u32) -> Result<()> {
        let Ok(stage) = self.stage() else { return Ok(()) };
        on.widen(&self.rows(&stage), top)
    }

    fn rows<'a>(&self, stage: &'a Stage) -> Rows<'a> {
        Rows { picture: &stage.texture, size: self.size, first: stage.top }
    }

    /// A picture of `w` by `h` DIPs drawn with the board's context. Not between `begin` and `end`.
    pub fn canvas(&self, w: f32, h: f32, draw: impl FnOnce()) -> Result<Canvas> {
        let px = |v: f32| (v * self.scale).ceil().max(1.0) as u32;
        let drawn = Canvas::draw(&self.gpu.dev, &self.ctx, px(w), px(h), |ctx| {
            // SAFETY: our own context, put back when it is drawn.
            unsafe { ctx.SetTransform(&self.way(px(w) as f32 / self.scale)) };
            draw();
            Ok(())
        });
        self.aim();
        drawn
    }

    /// One as large as the board, without clear parts, for [`Self::share`].
    pub fn canvas_to_show(&self, draw: impl FnOnce()) -> Result<Canvas> {
        let drawn = Canvas::draw_to_show(&self.gpu.dev, &self.ctx, self.size.0, self.size.1, |_| {
            draw();
            Ok(())
        });
        self.aim();
        drawn
    }

    /// The same for Direct2D, to show as it is.
    pub fn flat(&self, w: f32, h: f32, draw: impl FnOnce()) -> Result<ID2D1Bitmap1> {
        let px = |v: f32| (v * self.scale).ceil().max(1.0) as u32;
        let stage = stage(&self.gpu.dev, &self.ctx, (px(w), px(h)))?;
        // SAFETY: a drawing of its own, balanced here, into our own bitmap.
        let drawn = unsafe {
            self.ctx.SetTarget(&stage.bitmap);
            self.clear();
            self.ctx.SetTransform(&self.way(px(w) as f32 / self.scale));
            draw();
            self.end()
        };
        self.aim();
        drawn.map(|()| stage.bitmap)
    }

    /// Keeps what was drawn in `area` so far, to lay it down in later frames with [`Self::again`].
    /// Between `begin` and `end`.
    pub fn keep(&self, area: Rect) -> Result<Print> {
        let _part = crate::meter::part("kept pictures");
        // SAFETY: between `begin` and `end`: what was drawn so far is flushed before it is read.
        unsafe { self.ctx.Flush(None, None) }?;
        self.printed(area)
    }

    /// Has `gauge` look at what was drawn so far: see [`Gauge::look`].
    pub fn look(&self, gauge: &mut Gauge, state: u64, now: bool) -> bool {
        gauge.look_at(&self.gpu.dev, (0, state), now, || {
            // SAFETY: between `begin` and `end`: what was drawn so far is flushed before it is read.
            unsafe { self.ctx.Flush(None, None) }?;
            let stage = self.stage()?;
            let mut desc = D3D11_TEXTURE2D_DESC::default();
            // SAFETY: a plain query.
            unsafe { stage.texture.GetDesc(&mut desc) };
            Ok((stage.texture, (desc.Width, desc.Height), stage.top))
        })
    }

    /// The same of the frame before, which still lies there: before `begin`, which clears it.
    pub fn before(&self, area: Rect) -> Result<Print> {
        let _part = crate::meter::part("kept pictures");
        self.printed(area)
    }

    fn printed(&self, area: Rect) -> Result<Print> {
        let s = self.scale;
        let area = self.seen(area);
        let r = self.cut(Rect::new(area.x * s, area.y * s, area.w * s, area.h * s)).unwrap_or(Rect::new(0.0, self.first() as f32, 1.0, 1.0));
        let props = D2D1_BITMAP_PROPERTIES1 {
            pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED },
            dpiX: 96.0,
            dpiY: 96.0,
            ..Default::default()
        };
        let stage = self.stage()?;
        let from = D2D_RECT_U { left: r.x as u32, top: r.y as u32 - stage.top, right: r.right() as u32, bottom: r.bottom() as u32 - stage.top };
        // SAFETY: our own bitmaps of one device.
        unsafe {
            let copy = self.ctx.CreateBitmap(D2D_SIZE_U { width: r.w as u32, height: r.h as u32 }, None, 0, &props)?;
            copy.CopyFromBitmap(None, &stage.bitmap, Some(&from))?;
            Ok(Print(copy, Rect::new(r.x / s, r.y / s, r.w / s, r.h / s)))
        }
    }

    /// A big picture, a few rows at a time.
    pub fn upload(&self, w: u32, h: u32, bgra: &[u8]) -> Result<ID2D1Bitmap1> {
        self.sent(w, h, bgra, D2D1_ALPHA_MODE_PREMULTIPLIED)
    }

    /// The same for a picture without clear parts, whatever its fourth byte says: a shot of the screen.
    pub fn upload_solid(&self, w: u32, h: u32, bgra: &[u8]) -> Result<ID2D1Bitmap1> {
        self.sent(w, h, bgra, D2D1_ALPHA_MODE_IGNORE)
    }

    /// A box of a picture that was sent with [`Board::upload_solid`], back as BGRA without clear parts.
    pub fn fetch_solid(&self, from: &ID2D1Bitmap1, (x, y, w, h): (u32, u32, u32, u32)) -> Result<Vec<u8>> {
        let props = D2D1_BITMAP_PROPERTIES1 {
            pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_IGNORE },
            dpiX: 96.0,
            dpiY: 96.0,
            bitmapOptions: D2D1_BITMAP_OPTIONS_CPU_READ | D2D1_BITMAP_OPTIONS_CANNOT_DRAW,
            ..Default::default()
        };
        // SAFETY: a bitmap of our own that can be read, mapped while its rows are copied out of it. Direct2D
        // refuses a box beyond the other one.
        unsafe {
            let near = self.ctx.CreateBitmap(D2D_SIZE_U { width: w, height: h }, None, 0, &props)?;
            near.CopyFromBitmap(None, from, Some(&D2D_RECT_U { left: x, top: y, right: x + w, bottom: y + h }))?;
            let map = near.Map(D2D1_MAP_OPTIONS_READ)?;
            let mut out = Vec::with_capacity(w as usize * h as usize * 4);
            for row in 0..h as usize {
                out.extend_from_slice(std::slice::from_raw_parts(map.bits.add(row * map.pitch as usize), w as usize * 4));
            }
            near.Unmap()?;
            out.chunks_exact_mut(4).for_each(|p| p[3] = 255);
            Ok(out)
        }
    }

    fn sent(&self, w: u32, h: u32, bgra: &[u8], alpha: D2D1_ALPHA_MODE) -> Result<ID2D1Bitmap1> {
        const PART: u32 = 2 << 20;
        let props = D2D1_BITMAP_PROPERTIES1 {
            pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: alpha },
            dpiX: 96.0,
            dpiY: 96.0,
            ..Default::default()
        };
        assert!(bgra.len() >= w as usize * h as usize * 4);
        // SAFETY: a bitmap of our own; every part lies within `bgra`.
        unsafe {
            let all = self.ctx.CreateBitmap(D2D_SIZE_U { width: w, height: h }, None, 0, &props)?;
            let rows = (PART / (w * 4).max(1)).max(1);
            for top in (0..h).step_by(rows as usize) {
                let part = D2D_RECT_U { left: 0, top, right: w, bottom: (top + rows).min(h) };
                all.CopyFromMemory(Some(&part), bgra.as_ptr().add(top as usize * w as usize * 4).cast(), w * 4)?;
                self.device().landed();
            }
            Ok(all)
        }
    }

    pub fn again(&self, print: &Print) {
        self.again_at(print, 1.0);
    }

    /// The same, so far: what was there dissolves over what came instead of it.
    pub fn again_at(&self, print: &Print, opacity: f32) {
        let _part = crate::meter::part("kept pictures");
        let r = print.1;
        let to = D2D_RECT_F { left: r.x, top: r.y, right: r.right(), bottom: r.bottom() };
        // SAFETY: a bitmap of this device, pixel on pixel; the way things are laid out is put back.
        unsafe {
            let mut was = Matrix3x2::default();
            if self.mirrored.get() {
                self.ctx.GetTransform(&mut was);
                self.ctx.SetTransform(&Matrix3x2::translation(0.0, was.M32));
            }
            self.ctx.DrawBitmap(&print.0, Some(&to), opacity, D2D1_INTERPOLATION_MODE_NEAREST_NEIGHBOR, None, None);
            if self.mirrored.get() {
                self.ctx.SetTransform(&was);
            }
        }
    }

    /// Lays a pane over what was drawn so far. Between `begin` and `end`, outside any clip or layer.
    pub fn pane(&self, pane: &Pane) -> Result<()> {
        let s = self.scale;
        let turned = self.mirrored.get().then(|| {
            let wide = self.size.0 as f32 / s;
            let mut p = *pane;
            p.rect = self.seen(p.rect);
            p.other = p.other.map(|(r, round)| (self.seen(r), round));
            p.light = p.light.map(|l| Light { at: Point { x: wide - l.at.x, y: l.at.y }, ..l });
            p.faces = p.faces.map(|f| f.map(|(c, l)| (c, Layer { origin: Point { x: wide - l.origin.x - c.shown.size.0 as f32 / s * l.scale.x, y: l.origin.y }, ..l })));
            p
        });
        let pane = turned.as_ref().unwrap_or(pane);
        let px = |r: Rect| Rect::new(r.x * s, r.y * s, r.w * s, r.h * s);
        let mut whole = pane.rect;
        if let Some((other, _)) = pane.other {
            whole = whole.union(&other);
        }
        let Some(room) = self.cut(px(whole.grown(pane.look.reach(whole.shorter()) + pane.melt + 1.0))) else { return Ok(()) };
        // The glass is drawn on the same context as Direct2D, which must have handed over what it has. Ending its
        // drawing and beginning anew does that too, at twice the cost.
        {
            let _part = crate::meter::part("D2D flush");
            // SAFETY: between `begin` and `end`.
            self.gpu.dev.check(unsafe { self.ctx.Flush(None, None) })?;
        }
        self.lay(pane, room)
    }

    fn lay(&self, pane: &Pane, room: Rect) -> Result<()> {
        let _part = crate::meter::part("glass draw");
        let s = self.scale;
        // From here on places are those in the picture that is drawn into, which may begin further down.
        let first = self.first() as f32 / s;
        let place = |(r, round): (Rect, f32)| (r.shifted(0.0, -first), round);
        let (under, behind) = match pane.under {
            Some(picture) => match form(&picture.shown)? {
                (rows, true) => (picture.shown.clone(), [0.0, picture.top as f32, picture.shown.size.0 as f32, rows as f32]),
                _ => self.part(picture, room.grown(READ * s))?,
            },
            None => self.copy(room.grown(READ * s))?,
        };
        let shapes = [Some(place((pane.rect, pane.radius))), pane.other.map(place)];
        let mut frame = Frame::new(&pane.look, shapes, pane.melt, s, pane.opacity * (1.0 - pane.gone), pane.opacity);
        let [x, y, w, h] = behind.map(|v| v / s);
        frame.behind = [x, y - first, w, h];
        let map = |l: Layer| [l.origin.x, l.origin.y - first, l.scale.x, l.scale.y];
        if let Some((_, l)) = pane.faces[0] {
            frame.from_map = map(l);
            (frame.fade[0], frame.fade[1]) = (l.opacity, l.blur);
        }
        if let Some((_, l)) = pane.faces[1] {
            frame.into_map = map(l);
            (frame.fade[2], frame.fade[3]) = (l.opacity, l.blur);
        }
        if let Some(l) = pane.light {
            frame.touch = [l.at.x, l.at.y - first, l.reach.max(1.0), l.glow];
        }
        frame.flight[0] = pane.lens;
        let [from, into] = pane.faces.map(|f| f.map(|(canvas, _)| &canvas.shown));
        self.gpu.lay(&self.stage()?.texture, room.shifted(0.0, -first * s), &frame, if pane.look.lens > 0.0 { Made::Lens } else { Made::Glass }, [Some(&under), from, into])
    }

    /// The edge `r` of a page, `above` or below: what was drawn there goes blurred into the page's colour, `solid` DIPs
    /// of it nearly wholly.
    pub fn edge(&self, r: Rect, above: bool, solid: f32, page: [f32; 4], opacity: f32) -> Result<()> {
        let (s, r) = (self.scale, self.seen(r));
        let Some(room) = self.cut(Rect::new(r.x * s, r.y * s, r.w * s, r.h * s)) else { return Ok(()) };
        {
            let _part = crate::meter::part("D2D flush");
            // SAFETY: between `begin` and `end`.
            self.gpu.dev.check(unsafe { self.ctx.Flush(None, None) })?;
        }
        let _part = crate::meter::part("edge draw");
        let first = self.first() as f32 / s;
        let (under, [x, y, w, h]) = self.copy(room.grown(READ * s))?;
        let (c, c_y) = (r.center(), r.center().y - first);
        let mut frame = Frame { tint: page, around: [0.0, 0.0, s, opacity], behind: [x / s, y / s - first, w / s, h / s], ..Default::default() };
        frame.boxes[0] = [c.x, c_y, r.w / 2.0, r.h / 2.0];
        frame.forms[0] = [if above { 1.0 } else { -1.0 }, solid, 0.0, 0.0];
        self.gpu.lay(&self.stage()?.texture, room.shifted(0.0, -first * s), &frame, Made::Edge, [Some(&under), None, None])
    }

    /// `r` on whole pixels, inside what is drawn of the surface.
    fn cut(&self, r: Rect) -> Option<Rect> {
        let (w, h) = (self.size.0 as f32, self.size.1 as f32);
        let (x0, y0) = (r.x.floor().max(0.0), r.y.floor().max(self.first() as f32));
        let (x1, y1) = (r.right().ceil().min(w), r.bottom().ceil().min(h));
        (x1 > x0 && y1 > y0).then(|| Rect::new(x0, y0, x1 - x0, y1 - y0))
    }

    /// A smooth copy of what the surface shows around `area`, and where that copy lies.
    fn copy(&self, area: Rect) -> Result<(Shown, [f32; 4])> {
        let _part = crate::meter::part("glass copy under");
        let Stage { texture: from, top: first, .. } = self.stage()?;
        let (w, h, up) = (self.size.0 as f32, self.size.1 as f32, first as f32);
        let round = |v: f32, most: f32| ((v / STEP).ceil() * STEP).min(most);
        // It begins at one of few places: its small sizes are the same then wherever the pane goes, and do not swim.
        let start = |v: f32, least: f32| ((v / GRID).floor() * GRID).max(least);
        let (x, y) = (start(area.x, 0.0), start(area.y, up));
        let (cw, ch) = (round(area.right() - x, w), round(area.bottom() - y, h - up));
        // Moved inside rather than cut: the copy never holds anything but the surface.
        let (x, y) = (x.min(w - cw), y.min(h - ch));
        let size = (cw as u32, ch as u32);
        let mut kept = self.under.borrow_mut();
        if kept.as_ref().is_none_or(|c| c.shown.size != size) {
            let texture = texture(&self.gpu.dev, size.0, size.1, true)?;
            let view = view(&self.gpu.dev, &texture)?;
            *kept = Some(Copy { texture, shown: Shown { view, size } });
        }
        let copy = made(kept.as_ref())?;
        self.gpu.dev.with_dxgi(|| {
            // SAFETY: under the device's lock; the box lies inside the surface and fits the copy.
            unsafe {
                let ctx = self.gpu.dev.d3d().GetImmediateContext()?;
                let part = D3D11_BOX {
                    left: x as u32,
                    top: y as u32 - first,
                    front: 0,
                    right: x as u32 + size.0,
                    bottom: y as u32 - first + size.1,
                    back: 1,
                };
                ctx.CopySubresourceRegion(&copy.texture, 0, 0, 0, 0, &from, 0, Some(&part));
                ctx.GenerateMips(&copy.shown.view);
            }
            Ok(())
        })?;
        Ok((copy.shown.clone(), [x, y, cw, ch]))
    }

    /// The part of a picture around `area` with its smaller sizes, and where it lies. Such a picture never changes, so
    /// the part does for as long as nothing beyond it is asked for: then it grows.
    fn part(&self, of: &Canvas, area: Rect) -> Result<(Shown, [f32; 4])> {
        let _part = crate::meter::part("glass part under");
        let (w, h, top) = (of.shown.size.0 as f32, of.shown.size.1 as f32, of.top as f32);
        let area = within(area.shifted(0.0, -top), w, h);
        let mut kept = self.part.borrow_mut();
        let old = kept.take_if(|p| !p.of.same(of) || p.at.union(&area) != p.at);
        if kept.is_none() {
            let at = old.filter(|p| p.of.same(of)).map_or(area, |p| p.at.union(&area));
            let shown = of.cut(&self.gpu.dev, (at.x as u32, at.y as u32), (at.w as u32, at.h as u32))?;
            *kept = Some(Part { of: of.clone(), at, shown });
        }
        let p = made(kept.as_ref())?;
        Ok((p.shown.clone(), [p.at.x, p.at.y + top, p.at.w, rows(&p.shown)? as f32]))
    }

    /// The finished layers as premultiplied BGRA, for a picture file or a test.
    pub fn read(&self) -> Result<Vec<u8>> {
        let (w, h) = self.size;
        let stage = self.stage()?;
        let desc = D3D11_TEXTURE2D_DESC {
            Width: w,
            Height: h - stage.top,
            MipLevels: 1,
            ArraySize: 1,
            Format: DXGI_FORMAT_B8G8R8A8_UNORM,
            SampleDesc: windows::Win32::Graphics::Dxgi::Common::DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Usage: D3D11_USAGE_STAGING,
            CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
            ..Default::default()
        };
        let dev = &self.gpu.dev;
        let mut out = None;
        // SAFETY: a staging texture of our own, mapped, read row by row and unmapped.
        dev.check(unsafe { dev.d3d().CreateTexture2D(&desc, None, Some(&mut out)) })?;
        let staging = made(out)?;
        dev.with_dxgi(|| unsafe {
            let ctx = dev.d3d().GetImmediateContext()?;
            ctx.CopyResource(&staging, &stage.texture);
            let mut map = D3D11_MAPPED_SUBRESOURCE::default();
            ctx.Map(&staging, 0, D3D11_MAP_READ, 0, Some(&mut map))?;
            let mut pixels = Vec::with_capacity((w * h * 4) as usize);
            pixels.resize((w * stage.top * 4) as usize, 0);
            for y in 0..(h - stage.top) as usize {
                let row = map.pData.cast::<u8>().add(y * map.RowPitch as usize);
                pixels.extend_from_slice(std::slice::from_raw_parts(row, w as usize * 4));
            }
            ctx.Unmap(&staging, 0);
            Ok(pixels)
        })
    }
}

/// `r` on whole points of the smaller sizes, inside a picture of `w` by `h` pixels, and never empty.
fn within(r: Rect, w: f32, h: f32) -> Rect {
    let from = |v: f32, most: f32| ((v / EVEN).floor() * EVEN).min(((most - 1.0) / EVEN).floor() * EVEN).max(0.0);
    let to = |v: f32, from: f32, most: f32| ((v / EVEN).ceil() * EVEN).max(from + EVEN).min(most);
    let (x, y) = (from(r.x, w), from(r.y, h));
    Rect::new(x, y, to(r.right(), x, w) - x, to(r.bottom(), y, h) - y)
}

fn stage(dev: &Device, ctx: &ID2D1DeviceContext, (w, h): (u32, u32)) -> Result<Stage> {
    let size = (w.max(1), h.max(1));
    let texture = texture(dev, size.0, size.1, false)?;
    let props = D2D1_BITMAP_PROPERTIES1 {
        pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED },
        dpiX: 96.0,
        dpiY: 96.0,
        bitmapOptions: D2D1_BITMAP_OPTIONS_TARGET,
        ..Default::default()
    };
    // SAFETY: a bitmap over our own texture, on a context of the same device.
    let bitmap = dev.check(unsafe { ctx.CreateBitmapFromDxgiSurface(&texture.cast::<IDXGISurface>()?, Some(&props)) })?;
    Ok(Stage { top: 0, texture, bitmap })
}

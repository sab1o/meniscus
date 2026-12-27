//! Shapes, text and pictures, in DIPs.

use crate::say;
use crate::ink::Rgba;
use crate::line::Line;
use crate::pen::{self, Icon, Nibs};
use crate::stamps::Stamps;
use render::Color;
use render::glass::geometry::{Point, Rect};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::rc::Rc;
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::DirectWrite::*;
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows_core::{HSTRING, Interface, Result, w};
use windows_numerics::{Matrix3x2, Vector2};

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Weight {
    Regular,
    Medium,
    Bold,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Side {
    Left,
    Middle,
    Right,
}

impl Side {
    fn other(self) -> Self {
        match self {
            Self::Left => Self::Right,
            Self::Middle => Self::Middle,
            Self::Right => Self::Left,
        }
    }
}

pub struct Paint {
    ctx: ID2D1DeviceContext,
    factory: ID2D1Factory,
    write: IDWriteFactory,
    brush: ID2D1SolidColorBrush,
    nibs: Nibs,
    /// The families of running text and of titles.
    faces: [HSTRING; 2],
    formats: RefCell<HashMap<(u32, Weight, Side), IDWriteTextFormat>>,
    /// Words laid out before, the frame each was last drawn in and how high it is: most stay as they are from
    /// frame to frame.
    lines: RefCell<HashMap<Key, (Rc<Line>, u64, f32)>>,
    /// How many of them are kept until those not on the screen go.
    room: Cell<usize>,
    frame: Cell<u64>,
    /// Widths of one line, and heights over as many as words need in a width.
    sizes: RefCell<HashMap<(u64, u32, Weight, Option<u32>), f32>>,
    /// Lights, by colour.
    glows: RefCell<HashMap<[u32; 3], ID2D1RadialGradientBrush>>,
    /// Vertical gradients, by top and bottom colour.
    gradients: RefCell<HashMap<([u32; 4], [u32; 4]), ID2D1LinearGradientBrush>>,
    stamps: Stamps,
    /// The font of `block`.
    mono: std::cell::OnceCell<HSTRING>,
    /// An icon was drawn in the middle of its hover animation.
    plays: Cell<bool>,
    /// The board is a mirror: see [`Paint::upright`].
    mirrored: Cell<bool>,
}

/// The words, their size, weight and side, the room they have, and whether they may take more than one line.
type Key = (u64, u32, Weight, Side, u32, u32, bool);

/// How many widths and heights are kept before all go.
const KEPT: usize = 700;
/// The least lines that are kept, of less than a KB each.
const LINES: usize = 192;

fn sum(s: &str) -> u64 {
    let mut h = std::hash::DefaultHasher::new();
    s.hash(&mut h);
    h.finish()
}

fn color(c: Rgba) -> Color {
    Color { r: c[0], g: c[1], b: c[2], a: c[3] }
}

fn corners(r: Rect) -> D2D_RECT_F {
    D2D_RECT_F { left: r.x, top: r.y, right: r.right(), bottom: r.bottom() }
}

/// The first family of each list that this PC has. Windows' own face comes last: that of Windows 11, then the
/// one Windows 10 has too. `MENISCUS_FACE` names another, to see how that looks.
pub(crate) fn faces(write: &IDWriteFactory) -> [HSTRING; 2] {
    let has = |name: &str| {
        let (mut fonts, mut at, mut found) = (None, 0, Default::default());
        // SAFETY: queries with results that outlive them.
        unsafe {
            write.GetSystemFontCollection(&mut fonts, false).ok()?;
            fonts?.FindFamilyName(&HSTRING::from(name), &mut at, &mut found).ok()?;
        }
        found.as_bool().then(|| HSTRING::from(name))
    };
    let asked = std::env::var("MENISCUS_FACE").ok();
    let pick = |names: [&str; 3]| asked.as_deref().into_iter().chain(names).find_map(has).unwrap_or(HSTRING::from("Segoe UI"));
    [pick(["SF Pro Text", "Inter", "Segoe UI Variable Text"]), pick(["SF Pro Display", "Inter", "Segoe UI Variable Display"])]
}

pub(crate) fn format(write: &IDWriteFactory, faces: &[HSTRING; 2], size: f32, weight: Weight, side: Side) -> Result<IDWriteTextFormat> {
    // SAFETY: a format of our own, set up before it is given.
    unsafe {
        let f = write.CreateTextFormat(
            &faces[usize::from(size >= 20.0)],
            None,
            match weight {
                Weight::Regular => DWRITE_FONT_WEIGHT_NORMAL,
                Weight::Medium => DWRITE_FONT_WEIGHT_MEDIUM,
                Weight::Bold => DWRITE_FONT_WEIGHT_SEMI_BOLD,
            },
            DWRITE_FONT_STYLE_NORMAL,
            DWRITE_FONT_STRETCH_NORMAL,
            size,
            w!(""),
        )?;
        f.SetTextAlignment(match side {
            Side::Left => DWRITE_TEXT_ALIGNMENT_LEADING,
            Side::Middle => DWRITE_TEXT_ALIGNMENT_CENTER,
            Side::Right => DWRITE_TEXT_ALIGNMENT_TRAILING,
        })?;
        f.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
        f.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
        let cut = write.CreateEllipsisTrimmingSign(&f)?;
        f.SetTrimming(&DWRITE_TRIMMING { granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER, ..Default::default() }, &cut)?;
        Ok(f)
    }
}

/// A piece of text laid out in letters of one width, for an editor. Places in it count UTF-16.
pub struct Block {
    layout: IDWriteTextLayout,
    pub h: f32,
}

impl Block {
    /// Where the caret stands before letter `n`: its left, its top and how high it is.
    pub fn caret(&self, n: usize) -> (f32, f32, f32) {
        let (mut x, mut y, mut m) = (0.0, 0.0, DWRITE_HIT_TEST_METRICS::default());
        // SAFETY: a query into locals.
        let _ = unsafe { self.layout.HitTestTextPosition(n as u32, false, &mut x, &mut y, &mut m) };
        (x, y, m.height)
    }

    /// The letter whose front edge is nearest.
    pub fn at(&self, x: f32, y: f32) -> usize {
        let (mut after, mut within, mut m) = (Default::default(), Default::default(), DWRITE_HIT_TEST_METRICS::default());
        // SAFETY: as above.
        let _ = unsafe { self.layout.HitTestPoint(x, y, &mut after, &mut within, &mut m) };
        m.textPosition as usize + if after.as_bool() { m.length as usize } else { 0 }
    }

    /// The boxes behind the letters from `a` to `b`.
    pub fn marks(&self, a: usize, b: usize) -> Vec<Rect> {
        let mut all = vec![DWRITE_HIT_TEST_METRICS::default(); 8];
        let mut n = 0;
        // SAFETY: a buffer of its length, once more with room for all of them.
        unsafe {
            if self.layout.HitTestTextRange(a as u32, (b - a) as u32, 0.0, 0.0, Some(&mut all), &mut n).is_err() && n as usize > all.len() {
                all.resize(n as usize, Default::default());
                let _ = self.layout.HitTestTextRange(a as u32, (b - a) as u32, 0.0, 0.0, Some(&mut all), &mut n);
            }
        }
        all.truncate(n as usize);
        all.into_iter().map(|m| Rect::new(m.left, m.top, m.width, m.height)).collect()
    }
}

/// Has the fonts loaded that a first frame is written in. For a thread of its own while the window is made:
/// what it reads is kept for the whole process.
pub fn warm() {
    // SAFETY: objects of this call; the factory is made for many threads.
    let _ = unsafe {
        (|| -> Result<()> {
            let write: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
            let words: Vec<u16> = "Files 0123456789.,:\\()-_ abcdefghijklmnopqrstuvwxyz ABCDEFGHIJKLMNOPQRSTUVWXYZ".encode_utf16().collect();
            let faces = faces(&write);
            for (face, size, weight) in [(0, 15.0, DWRITE_FONT_WEIGHT_NORMAL), (0, 13.5, DWRITE_FONT_WEIGHT_MEDIUM), (0, 14.0, DWRITE_FONT_WEIGHT_SEMI_BOLD), (1, 28.0, DWRITE_FONT_WEIGHT_SEMI_BOLD)] {
                let format = write.CreateTextFormat(&faces[face], None, weight, DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_STRETCH_NORMAL, size, w!(""))?;
                write.CreateTextLayout(&words, &format, 2000.0, 40.0)?.GetMetrics(&mut Default::default())?;
            }
            Ok(())
        })()
    };
}

impl Paint {
    /// Lays out a piece of a line. `wide`: where it breaks; None: nowhere.
    pub fn block(&self, s: &[u16], size: f32, wide: Option<f32>) -> Option<Block> {
        // SAFETY: a format and a layout of our own.
        unsafe {
            let mono = self.mono.get_or_init(|| {
                let there = |name: &str| {
                    let (mut fonts, mut at, mut found) = (None, 0, Default::default());
                    self.write.GetSystemFontCollection(&mut fonts, false).ok()?;
                    fonts?.FindFamilyName(&HSTRING::from(name), &mut at, &mut found).ok()?;
                    found.as_bool().then(|| HSTRING::from(name))
                };
                ["SF Mono", "Cascadia Mono"].into_iter().find_map(there).unwrap_or(HSTRING::from("Consolas"))
            });
            let format = self.write.CreateTextFormat(mono, None, DWRITE_FONT_WEIGHT_NORMAL, DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_STRETCH_NORMAL, size, windows_core::w!("")).ok()?;
            format.SetIncrementalTabStop(size * 2.4).ok()?;
            let layout = self.write.CreateTextLayout(s, &format, wide.unwrap_or(1.0e6), 1.0e6).ok()?;
            layout.SetWordWrapping(if wide.is_some() { DWRITE_WORD_WRAPPING_EMERGENCY_BREAK } else { DWRITE_WORD_WRAPPING_NO_WRAP }).ok()?;
            layout.SetLineSpacing(DWRITE_LINE_SPACING_METHOD_UNIFORM, (size * 1.5).round(), (size * 1.12).round()).ok()?;
            let mut m = DWRITE_TEXT_METRICS::default();
            layout.GetMetrics(&mut m).ok()?;
            Some(Block { layout, h: m.height.max((size * 1.5).round()) })
        }
    }

    /// A new frame begins.
    pub(crate) fn turn(&self) {
        self.frame.set(self.frame.get() + 1);
        self.plays.set(false);
        self.stamps.make(&self.ctx, self.frame.get());
    }

    /// Lets go of every line, for a surface that nobody uses now. To lay one out again takes 8 millionths of a second.
    pub fn rest(&self) {
        self.lines.take();
        self.room.set(LINES);
        self.stamps.clear();
    }

    /// Whether an icon played since this was last asked.
    pub(crate) fn played(&self) -> bool {
        self.plays.replace(false)
    }

    #[cfg(test)]
    pub(crate) fn holds_stamp(&self) -> bool {
        self.stamps.holds()
    }

    pub fn block_at(&self, at: Point, b: &Block, c: Rgba) {
        let _part = render::meter::part("text");
        // SAFETY: a layout of our own.
        unsafe { self.ctx.DrawTextLayout(Vector2 { X: at.x, Y: at.y }, &b.layout, self.ink(c), D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT) };
    }

    pub fn new(ctx: &ID2D1DeviceContext) -> Result<Self> {
        // SAFETY: objects made from the caller's context.
        unsafe {
            let write: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
            Ok(Self {
                ctx: ctx.clone(),
                factory: ctx.GetFactory()?,
                brush: ctx.CreateSolidColorBrush(&color([0.0; 4]), None)?,
                nibs: Nibs::new(ctx)?,
                faces: faces(&write),
                write,
                formats: RefCell::default(),
                lines: RefCell::default(),
                room: Cell::new(LINES),
                frame: Cell::new(0),
                sizes: RefCell::default(),
                glows: RefCell::default(),
                gradients: RefCell::default(),
                stamps: Stamps::default(),
                mono: Default::default(),
                plays: Cell::new(false),
                mirrored: Cell::new(false),
            })
        }
    }

    pub(crate) fn mirror(&self, on: bool) {
        self.mirrored.set(on);
    }

    /// Whether what is drawn now comes out as in a mirror.
    fn flipped(&self) -> bool {
        self.mirrored.get() && {
            let mut way = Matrix3x2::default();
            // SAFETY: a plain query.
            unsafe { self.ctx.GetTransform(&mut way) };
            way.M11 < 0.0
        }
    }

    /// Draws what has to be read where the mirror has `r`, but as it is: words, icons, pictures.
    pub fn upright<R>(&self, r: Rect, draw: impl FnOnce() -> R) -> R {
        if !self.flipped() {
            return draw();
        }
        // SAFETY: the way things are laid out is put back.
        unsafe {
            let mut was = Matrix3x2::default();
            self.ctx.GetTransform(&mut was);
            self.ctx.SetTransform(&(Matrix3x2 { M11: -1.0, M12: 0.0, M21: 0.0, M22: 1.0, M31: 2.0 * r.center().x, M32: 0.0 } * was));
            let drawn = draw();
            self.ctx.SetTransform(&was);
            drawn
        }
    }

    fn ink(&self, c: Rgba) -> &ID2D1SolidColorBrush {
        // SAFETY: our own brush; Direct2D takes its colour at each call.
        unsafe { self.brush.SetColor(&color(c)) };
        &self.brush
    }

    /// A plate with a fine rim along its outline.
    pub fn tile(&self, r: Rect, radius: f32, c: Rgba, rim: Rgba) {
        let _part = render::meter::part("shapes");
        self.plate(r, radius, c);
        if rim[3] <= 0.0 || r.w <= 1.0 || r.h <= 1.0 {
            return;
        }
        let inside = r.grown(-0.5);
        if radius * 3.0573 <= r.shorter()
            && let Ok(path) = self.plate_path(inside, radius - 0.5)
        {
            // SAFETY: as in `plate`.
            unsafe { self.ctx.DrawGeometry(&path, self.ink(rim), 1.0, None) };
        } else {
            self.ring(inside, radius, 1.0, rim);
        }
    }

    /// Rounded by `radius` with continuous corners, or a capsule when they would meet.
    pub fn plate(&self, r: Rect, radius: f32, c: Rgba) {
        let _part = render::meter::part("shapes");
        if c[3] <= 0.0 || r.w <= 0.0 || r.h <= 0.0 {
            return;
        }
        let ink = self.ink(c);
        // SAFETY: drawing calls between the caller's BeginDraw and EndDraw.
        unsafe {
            if radius * 3.0573 <= r.shorter()
                && let Ok(path) = self.plate_path(r, radius)
            {
                self.ctx.FillGeometry(&path, ink, None);
                return;
            }
            let radius = radius.min(r.shorter() / 2.0);
            self.ctx.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: corners(r), radiusX: radius, radiusY: radius }, ink);
        }
    }

    /// Apple's continuous corner, as the usual three-curve approximation.
    fn plate_path(&self, r: Rect, radius: f32) -> Result<ID2D1PathGeometry> {
        const CURVES: [[(f32, f32); 3]; 3] = [
            [(1.08849, 0.0), (0.86841, 0.0), (0.66993, 0.0655)],
            [(0.37282, 0.16906), (0.16906, 0.37282), (0.07491, 0.63149)],
            [(0.0, 0.86841), (0.0, 1.08849), (0.0, 1.52866)],
        ];
        // From the top edge down the right one; every other corner is this one turned.
        let corner = |i: usize, (x, y): (f32, f32)| {
            let (x, y) = (x * radius, y * radius);
            let (px, py) = match i {
                0 => (r.right() - x, r.y + y),
                1 => (r.right() - y, r.bottom() - x),
                2 => (r.x + x, r.bottom() - y),
                _ => (r.x + y, r.y + x),
            };
            Vector2 { X: px, Y: py }
        };
        // SAFETY: a geometry of our own, closed before use.
        unsafe {
            let path = self.factory.CreatePathGeometry()?;
            let sink = path.Open()?;
            for i in 0..4 {
                let start = corner(i, (1.52866, 0.0));
                if i == 0 {
                    sink.BeginFigure(start, D2D1_FIGURE_BEGIN_FILLED);
                } else {
                    sink.AddLine(start);
                }
                for (j, c) in CURVES.into_iter().enumerate() {
                    if j == 1 {
                        sink.AddLine(corner(i, (0.63149, 0.07491)));
                    } else if j == 2 {
                        sink.AddLine(corner(i, (0.0655, 0.66993)));
                    }
                    let [a, b, d] = c.map(|p| corner(i, p));
                    sink.AddBezier(&D2D1_BEZIER_SEGMENT { point1: a, point2: b, point3: d });
                }
            }
            sink.EndFigure(D2D1_FIGURE_END_CLOSED);
            sink.Close()?;
            Ok(path)
        }
    }

    pub fn disc(&self, at: Point, radius: f32, c: Rgba) {
        let _part = render::meter::part("shapes");
        // SAFETY: as above.
        unsafe { self.ctx.FillEllipse(&ellipse(at, radius, radius), self.ink(c)) };
    }

    pub fn ring(&self, r: Rect, radius: f32, width: f32, c: Rgba) {
        let _part = render::meter::part("shapes");
        let radius = radius.min(r.shorter() / 2.0);
        let shape = D2D1_ROUNDED_RECT { rect: corners(r), radiusX: radius, radiusY: radius };
        // SAFETY: as above.
        unsafe { self.ctx.DrawRoundedRectangle(&shape, self.ink(c), width, None) };
    }

    /// A filled outline through `points`, joined by straight lines.
    pub fn shape(&self, points: &[Point], c: Rgba) {
        let _part = render::meter::part("shapes");
        let Some((first, rest)) = points.split_first() else { return };
        let at = |p: &Point| Vector2 { X: p.x, Y: p.y };
        let rest: Vec<Vector2> = rest.iter().map(at).collect();
        // SAFETY: as above.
        unsafe {
            let Ok(path) = self.factory.CreatePathGeometry() else { return };
            let Ok(sink) = path.Open() else { return };
            sink.BeginFigure(at(first), D2D1_FIGURE_BEGIN_FILLED);
            sink.AddLines(&rest);
            sink.EndFigure(D2D1_FIGURE_END_CLOSED);
            if sink.Close().is_ok() {
                self.ctx.FillGeometry(&path, self.ink(c), None);
            }
        }
    }

    /// A line through `points`, as from a round pen.
    pub fn stroke(&self, points: &[Point], width: f32, c: Rgba) {
        let _part = render::meter::part("shapes");
        let Some((first, rest)) = points.split_first() else { return };
        if rest.is_empty() {
            return self.disc(*first, width / 2.0, c);
        }
        let at = |p: &Point| Vector2 { X: p.x, Y: p.y };
        let rest: Vec<Vector2> = rest.iter().map(at).collect();
        // SAFETY: as above.
        unsafe {
            let Ok(path) = self.factory.CreatePathGeometry() else { return };
            let Ok(sink) = path.Open() else { return };
            sink.BeginFigure(at(first), D2D1_FIGURE_BEGIN_HOLLOW);
            sink.AddLines(&rest);
            sink.EndFigure(D2D1_FIGURE_END_OPEN);
            if sink.Close().is_ok() {
                self.ctx.DrawGeometry(&path, self.ink(c), width, self.nibs.round());
            }
        }
    }

    /// A continuous-corner plate filled with a top-left to bottom-right linear gradient.
    pub fn gradient_plate(&self, r: Rect, radius: f32, top: Rgba, bottom: Rgba) {
        let _part = render::meter::part("shapes");
        if (top[3] <= 0.0 && bottom[3] <= 0.0) || r.w <= 0.0 || r.h <= 0.0 {
            return;
        }
        let key = (top.map(f32::to_bits), bottom.map(f32::to_bits));
        let known = self.gradients.borrow().get(&key).cloned();
        let brush = known.or_else(|| {
            let stops = [
                D2D1_GRADIENT_STOP { position: 0.0, color: color(top) },
                D2D1_GRADIENT_STOP { position: 1.0, color: color(bottom) },
            ];
            // SAFETY: a brush of our own made from this context.
            let brush = unsafe {
                let stops = <&ID2D1RenderTarget>::from(&self.ctx).CreateGradientStopCollection(&stops, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP).ok()?;
                self.ctx.CreateLinearGradientBrush(&D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES::default(), None, &stops).ok()?
            };
            let mut gradients = self.gradients.borrow_mut();
            if gradients.len() >= 64 {
                gradients.clear();
            }
            gradients.insert(key, brush.clone());
            Some(brush)
        });
        let Some(brush) = brush else {
            return self.plate(r, radius, top);
        };
        // SAFETY: drawing calls between the caller's BeginDraw and EndDraw.
        unsafe {
            brush.SetStartPoint(Vector2 { X: r.x, Y: r.y });
            brush.SetEndPoint(Vector2 { X: r.right(), Y: r.bottom() });
            if radius * 3.0573 <= r.shorter()
                && let Ok(path) = self.plate_path(r, radius)
            {
                self.ctx.FillGeometry(&path, &brush, None);
                return;
            }
            let radius = radius.min(r.shorter() / 2.0);
            self.ctx.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: corners(r), radiusX: radius, radiusY: radius }, &brush);
        }
    }

    /// Light that fades to nothing at its edge.
    pub fn glow(&self, at: Point, rx: f32, ry: f32, c: Rgba) {
        // SAFETY: a brush of our own, and the caller's context.
        self.glowing(at, rx, ry, c, |brush| unsafe { self.ctx.FillEllipse(&ellipse(at, rx, ry), brush) });
    }

    /// The same inside a plate, `reach` far.
    pub fn glow_in(&self, r: Rect, radius: f32, at: Point, reach: f32, c: Rgba) {
        // SAFETY: as above.
        self.glowing(at, reach, reach, c, |brush| unsafe { self.ctx.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: corners(r), radiusX: radius, radiusY: radius }, brush) });
    }

    fn glowing(&self, at: Point, rx: f32, ry: f32, c: Rgba, fill: impl FnOnce(&ID2D1RadialGradientBrush)) {
        let _part = render::meter::part("shapes");
        if c[3] <= 0.0 {
            return;
        }
        let key = [c[0], c[1], c[2]].map(f32::to_bits);
        let known = self.glows.borrow().get(&key).cloned();
        let brush = known.or_else(|| {
            let stop = |position: f32, a: f32| D2D1_GRADIENT_STOP { position, color: color([c[0], c[1], c[2], a]) };
            let stops = [stop(0.0, 1.0), stop(0.35, 0.62), stop(0.7, 0.16), stop(1.0, 0.0)];
            // SAFETY: a brush of our own.
            let brush = unsafe {
                let stops = <&ID2D1RenderTarget>::from(&self.ctx).CreateGradientStopCollection(&stops, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP).ok()?;
                self.ctx.CreateRadialGradientBrush(&D2D1_RADIAL_GRADIENT_BRUSH_PROPERTIES::default(), None, &stops).ok()?
            };
            let mut glows = self.glows.borrow_mut();
            if glows.len() >= 100 {
                glows.clear();
            }
            glows.insert(key, brush.clone());
            Some(brush)
        });
        if let Some(brush) = brush {
            // SAFETY: as above.
            unsafe {
                brush.SetCenter(Vector2 { X: at.x, Y: at.y });
                brush.SetRadiusX(rx);
                brush.SetRadiusY(ry);
                brush.SetOpacity(c[3]);
            }
            fill(&brush);
        }
    }

    pub fn hairline(&self, x0: f32, x1: f32, y: f32, c: Rgba) {
        let _part = render::meter::part("shapes");
        // SAFETY: as above.
        unsafe { self.ctx.FillRectangle(&corners(Rect::new(x0, y, x1 - x0, 1.0)), self.ink(c)) };
    }

    pub fn icon(&self, at: Point, icon: Icon, size: f32, c: Rgba, t: f32) {
        let _part = render::meter::part("line icons");
        if t > 0.0 {
            self.plays.set(true);
        }
        let ink = self.ink(c);
        let draw = || pen::draw(&self.nibs, &self.ctx, ink, (at.x, at.y), icon, size, t);
        // These say where something is, and turn with it.
        if matches!(icon, Icon::Left | Icon::Right | Icon::Rail | Icon::Beside | Icon::List) { draw() } else { self.upright(Rect::around(at, size, size), draw) }
    }

    fn format(&self, size: f32, weight: Weight, side: Side) -> Result<IDWriteTextFormat> {
        let key = ((size * 8.0).round() as u32, weight, side);
        if let Some(f) = self.formats.borrow().get(&key) {
            return Ok(f.clone());
        }
        let f = format(&self.write, &self.faces, size, weight, side)?;
        self.formats.borrow_mut().insert(key, f.clone());
        Ok(f)
    }

    /// Where a name too long for one line breaks into two: at its last space that leaves a first
    /// line which fits. None when it fits as it is, or has no such space.
    pub fn halves<'a>(&self, s: &'a str, wide: f32, size: f32, weight: Weight) -> Option<(&'a str, &'a str)> {
        if self.own_width(s, size, weight) <= wide {
            return None;
        }
        let at = s.match_indices(' ').map(|m| m.0).take_while(|i| self.own_width(&s[..*i], size, weight) <= wide).last()?;
        Some((&s[..at], &s[at + 1..]))
    }

    /// One line in the middle of `r`'s height, cut with an ellipsis when it does not fit.
    pub fn text(&self, r: Rect, s: &str, size: f32, weight: Weight, side: Side, c: Rgba) {
        let _part = render::meter::part("text");
        if s.is_empty() || c[3] <= 0.0 {
            return;
        }
        self.put(r, s, (size, weight, side), c, say::now());
    }

    /// As [`Paint::text`], for what is the user's own, such as the name of a file: it stays as it is in every language.
    pub fn own(&self, r: Rect, s: &str, size: f32, weight: Weight, side: Side, c: Rgba) {
        let _part = render::meter::part("text");
        if !s.is_empty() && c[3] > 0.0 {
            self.put(r, s, (size, weight, side), c, 0);
        }
    }

    fn put(&self, r: Rect, s: &str, (size, weight, side): (f32, Weight, Side), c: Rgba, tongue: usize) {
        let side = if self.flipped() { side.other() } else { side };
        let key = (sum(s) ^ say::mark(tongue), size.to_bits(), weight, side, r.w.to_bits(), r.h.to_bits(), false);
        let line = self.kept(key, || {
            let format = self.format(size, weight, side).ok()?;
            let said = say::in_tongue(s, tongue);
            let s: Vec<u16> = said.encode_utf16().collect();
            // SAFETY: a layout of our own.
            let line = unsafe { self.write.CreateTextLayout(&s, &format, r.w.max(0.0), r.h.max(0.0)) }.ok()?;
            if tongue != 0 {
                // What is longer than the English gets a little smaller before it is cut.
                let wide = self.measure(&said, size, weight, None, |m| m.widthIncludingTrailingWhitespace);
                if wide > r.w && r.w > 0.0 {
                    // SAFETY: over all of the layout's own words.
                    unsafe { line.SetFontSize(size * ((r.w - 0.5) / wide).max(0.78), DWRITE_TEXT_RANGE { startPosition: 0, length: s.len() as u32 }) }.ok()?;
                }
            }
            say::direct(&line, &said, side).ok()?;
            Some((Line::of(&self.write, line, &s), r.h))
        });
        if let Some((line, _)) = line {
            self.upright(r, || line.draw(&self.ctx, Vector2 { X: r.x, Y: r.y }, self.ink(c)));
        }
    }

    /// The words under `key` and their height, made with `make` when they are not kept.
    fn kept(&self, key: Key, make: impl FnOnce() -> Option<(Line, f32)>) -> Option<(Rc<Line>, f32)> {
        let frame = self.frame.get();
        if let Some(l) = self.lines.borrow_mut().get_mut(&key) {
            l.1 = frame;
            return Some((l.0.clone(), l.2));
        }
        let (line, high) = make()?;
        let line = Rc::new(line);
        let mut lines = self.lines.borrow_mut();
        if lines.len() >= self.room.get() {
            lines.retain(|_, l| l.1 + 1 >= frame);
            self.room.set((lines.len() * 2).max(LINES));
        }
        lines.insert(key, (line.clone(), frame, high));
        Some((line, high))
    }

    /// Words over as many lines as fit in `r`, from its top. Gives their height.
    pub fn lines(&self, r: Rect, s: &str, size: f32, weight: Weight, c: Rgba) -> f32 {
        let _part = render::meter::part("text");
        let side = if self.flipped() { Side::Right } else { Side::Left };
        let key = (sum(s) ^ say::mark(say::now()), size.to_bits(), weight, side, r.w.to_bits(), r.h.to_bits(), true);
        let words = self.kept(key, || {
            let format = self.format(size, weight, side).ok()?;
            let said = say::say(s);
            let s: Vec<u16> = said.encode_utf16().collect();
            let mut m = DWRITE_TEXT_METRICS::default();
            // SAFETY: a layout of our own, set up and measured here.
            let layout = unsafe {
                let l = self.write.CreateTextLayout(&s, &format, r.w, r.h).ok()?;
                l.SetWordWrapping(DWRITE_WORD_WRAPPING_WRAP).ok()?;
                l.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_NEAR).ok()?;
                say::direct(&l, &said, side).ok()?;
                l.GetMetrics(&mut m).ok()?;
                l
            };
            Some((Line::of(&self.write, layout, &s), m.height.min(r.h)))
        });
        words.map_or(0.0, |(line, high)| {
            // Nothing shows outside the room, smoothed along its edge as DirectWrite's own cut is.
            // SAFETY: popped below, in the same frame.
            unsafe { self.ctx.PushAxisAlignedClip(&corners(r), D2D1_ANTIALIAS_MODE_PER_PRIMITIVE) };
            self.upright(r, || line.draw(&self.ctx, Vector2 { X: r.x, Y: r.y }, self.ink(c)));
            // SAFETY: the clip pushed above.
            unsafe { self.ctx.PopAxisAlignedClip() };
            high
        })
    }

    /// How high words are when they wrap at `w`.
    pub fn tall(&self, w: f32, s: &str, size: f32, weight: Weight) -> f32 {
        let _part = render::meter::part("text");
        self.size(s, size, weight, Some(w), |m| m.height)
    }

    /// As [`Paint::tall`].
    pub fn high(&self, s: &str, size: f32, weight: Weight, wide: f32) -> f32 {
        self.tall(wide, s, size, weight)
    }

    pub fn width(&self, s: &str, size: f32, weight: Weight) -> f32 {
        let _part = render::meter::part("text");
        self.size(s, size, weight, None, |m| m.widthIncludingTrailingWhitespace)
    }

    /// As [`Paint::width`], of what [`Paint::own`] draws.
    pub fn own_width(&self, s: &str, size: f32, weight: Weight) -> f32 {
        let _part = render::meter::part("text");
        self.measure(s, size, weight, None, |m| m.widthIncludingTrailingWhitespace)
    }

    /// What `of` reads off words on one line, or wrapped at `wrap`. Most are asked for at every frame.
    fn size(&self, s: &str, size: f32, weight: Weight, wrap: Option<f32>, of: fn(&DWRITE_TEXT_METRICS) -> f32) -> f32 {
        let tongue = say::now();
        if tongue == 0 {
            return self.measure(s, size, weight, wrap, of);
        }
        let key = (sum(s) ^ say::mark(tongue), size.to_bits(), weight, wrap.map(f32::to_bits));
        if let Some(n) = self.sizes.borrow().get(&key) {
            return *n;
        }
        let n = self.measure(&say::in_tongue(s, tongue), size, weight, wrap, of);
        self.sizes.borrow_mut().insert(key, n);
        n
    }

    fn measure(&self, s: &str, size: f32, weight: Weight, wrap: Option<f32>, of: fn(&DWRITE_TEXT_METRICS) -> f32) -> f32 {
        let key = (sum(s), size.to_bits(), weight, wrap.map(f32::to_bits));
        if let Some(n) = self.sizes.borrow().get(&key) {
            return *n;
        }
        let s: Vec<u16> = s.encode_utf16().collect();
        let mut m = DWRITE_TEXT_METRICS::default();
        // SAFETY: a layout of our own, measured once.
        let measured = self.format(size, weight, Side::Left).and_then(|f| unsafe {
            let l = self.write.CreateTextLayout(&s, &f, wrap.unwrap_or(4096.0), 4096.0)?;
            if wrap.is_some() {
                l.SetWordWrapping(DWRITE_WORD_WRAPPING_WRAP)?;
            }
            l.GetMetrics(&mut m)
        });
        let Ok(()) = measured else { return 0.0 };
        let mut sizes = self.sizes.borrow_mut();
        if sizes.len() >= KEPT {
            sizes.clear();
        }
        sizes.insert(key, of(&m));
        of(&m)
    }

    /// A picture of premultiplied BGRA pixels.
    pub fn picture(&self, w: u32, h: u32, bgra: &[u8]) -> Result<ID2D1Bitmap1> {
        assert!(bgra.len() >= (w * h * 4) as usize);
        let props = D2D1_BITMAP_PROPERTIES1 {
            pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED },
            dpiX: 96.0,
            dpiY: 96.0,
            ..Default::default()
        };
        // SAFETY: the pixels cover the bitmap.
        unsafe { self.ctx.CreateBitmap(D2D_SIZE_U { width: w, height: h }, Some(bgra.as_ptr().cast()), w * 4, &props) }
    }

    pub fn image(&self, r: Rect, picture: &ID2D1Bitmap1, opacity: f32) {
        let _part = render::meter::part("pictures");
        // Made that small, it would take a surface without end on the way, and nothing more would be drawn.
        if r.w < 1.0 || r.h < 1.0 {
            return;
        }
        // SAFETY: as above.
        self.upright(r, || unsafe { self.ctx.DrawBitmap(picture, Some(&corners(r)), opacity, D2D1_INTERPOLATION_MODE_HIGH_QUALITY_CUBIC, None, None) });
    }

    /// As [`Paint::image`], for a picture that never changes and is drawn small, an app's icon: see `stamps`.
    pub fn small_image(&self, r: Rect, picture: &ID2D1Bitmap1) {
        let _part = render::meter::part("pictures");
        if r.w < 1.0 || r.h < 1.0 || !self.upright(r, || self.stamps.lay(&self.ctx, corners(r), picture, self.frame.get())) {
            self.image(r, picture, 1.0);
        }
    }

    /// As [`Paint::small_image`] while it changes its size, `most` at the largest.
    pub fn growing_image(&self, r: Rect, picture: &ID2D1Bitmap1, most: f32) {
        let _part = render::meter::part("pictures");
        if r.w < 1.0 || r.h < 1.0 || !self.upright(r, || self.stamps.grow(&self.ctx, corners(r), picture, most, self.frame.get())) {
            self.image(r, picture, 1.0);
        }
    }

    /// A picture `w` by `h` around a point, turned by `angle` (in radians). `sharp`: every pixel is a square.
    pub fn turned(&self, at: Point, (w, h): (f32, f32), angle: f32, picture: &ID2D1Bitmap1, sharp: bool) {
        let _part = render::meter::part("pictures");
        if w < 1.0 || h < 1.0 {
            return;
        }
        let r = D2D_RECT_F { left: at.x - w / 2.0, top: at.y - h / 2.0, right: at.x + w / 2.0, bottom: at.y + h / 2.0 };
        let how = if sharp { D2D1_INTERPOLATION_MODE_NEAREST_NEIGHBOR } else { D2D1_INTERPOLATION_MODE_HIGH_QUALITY_CUBIC };
        // SAFETY: as above; the way things are laid out is put back.
        self.upright(Rect::around(at, w, h), || unsafe {
            let mut was = windows_numerics::Matrix3x2::default();
            self.ctx.GetTransform(&mut was);
            if angle != 0.0 {
                let turn = windows_numerics::Matrix3x2::rotation_around(angle.to_degrees(), Vector2 { X: at.x, Y: at.y });
                self.ctx.SetTransform(&(turn * was));
            }
            self.ctx.DrawBitmap(picture, Some(&r), 1.0, how, None, None);
            self.ctx.SetTransform(&was);
        });
    }

    /// The part `from` of a picture, in its own pixels, over `r`.
    pub fn part(&self, r: Rect, picture: &ID2D1Bitmap1, from: Rect) {
        let _part = render::meter::part("pictures");
        if r.w < 1.0 || r.h < 1.0 || from.w <= 0.0 || from.h <= 0.0 {
            return;
        }
        // SAFETY: as above.
        self.upright(r, || unsafe { self.ctx.DrawBitmap(picture, Some(&corners(r)), 1.0, D2D1_INTERPOLATION_MODE_HIGH_QUALITY_CUBIC, Some(&corners(from)), None) });
    }

    /// Nothing painted from here to [`Paint::whole`] shows outside `r`.
    pub fn cut(&self, r: Rect) {
        // SAFETY: the caller takes it off again with `whole`, in the same frame.
        unsafe { self.ctx.PushAxisAlignedClip(&corners(r), D2D1_ANTIALIAS_MODE_ALIASED) };
    }

    pub fn whole(&self) {
        // SAFETY: as above.
        unsafe { self.ctx.PopAxisAlignedClip() };
    }

    /// Draws with nothing outside `r`. No pane inside.
    pub fn clipped(&self, r: Rect, draw: impl FnOnce()) {
        // SAFETY: balanced here.
        unsafe { self.ctx.PushAxisAlignedClip(&corners(r), D2D1_ANTIALIAS_MODE_ALIASED) };
        draw();
        // SAFETY: as above.
        unsafe { self.ctx.PopAxisAlignedClip() };
    }

    /// Draws with nothing outside a rounded `r`. No pane inside.
    pub fn rounded(&self, r: Rect, radius: f32, opacity: f32, draw: impl FnOnce()) {
        let radius = radius.min(r.shorter() / 2.0);
        // SAFETY: a creation call.
        unsafe {
            let shape = D2D1_ROUNDED_RECT { rect: corners(r), radiusX: radius, radiusY: radius };
            let Ok(mask) = self.factory.CreateRoundedRectangleGeometry(&shape) else { return };
            self.masked(r, mask.cast().ok(), opacity, draw);
        }
    }

    /// Draws what of `r` looks out from under the plate `top`, along its round corners. No pane inside.
    pub fn beneath(&self, top: Rect, radius: f32, r: Rect, draw: impl FnOnce()) {
        // SAFETY: creation calls; the mask is everything around the plate.
        unsafe {
            let Ok(plate) = self.plate_path(top, radius) else { return };
            let Ok(all) = self.factory.CreateRectangleGeometry(&corners(top.union(&r).grown(1.0))) else { return };
            let Ok(mask) = self.factory.CreateGeometryGroup(D2D1_FILL_MODE_ALTERNATE, &[all.cast().ok(), plate.cast().ok()]) else { return };
            self.masked(r, mask.cast().ok(), 1.0, draw);
        }
    }

    /// The same for something that is scrolled: what goes on `above` or `below`, in DIPs, dissolves toward that end.
    pub fn dissolved(&self, r: Rect, above: f32, below: f32, draw: impl FnOnce()) {
        /// From how far on all of it is there, and how much of it before: how far, and how much.
        const LONG: f32 = 28.0;
        const WAY: [(f32, f32); 5] = [(0.0, 0.0), (0.28, 0.025), (0.57, 0.21), (0.89, 0.91), (1.0, 1.0)];
        let [up, down] = [above, below].map(|v| (v / LONG).clamp(0.0, 1.0));
        if up + down < 0.01 || r.h < 2.0 * LONG {
            return self.clipped(r, draw);
        }
        let stop = |at: f32, seen: f32, much: f32| D2D1_GRADIENT_STOP { position: at, color: color([0.0, 0.0, 0.0, 1.0 - much * (1.0 - seen)]) };
        let top = WAY.map(|(at, seen)| stop(at * LONG / r.h, seen, up));
        let end = WAY.map(|(at, seen)| stop(1.0 - at * LONG / r.h, seen, down));
        let stops: Vec<_> = top.into_iter().chain(end.into_iter().rev()).collect();
        let along = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES { startPoint: windows_numerics::Vector2 { X: 0.0, Y: r.y }, endPoint: windows_numerics::Vector2 { X: 0.0, Y: r.bottom() } };
        // SAFETY: a brush of our own, and a layer pushed and popped here that it outlives.
        unsafe {
            let made = <&ID2D1RenderTarget>::from(&self.ctx).CreateGradientStopCollection(&stops, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP);
            let Ok(brush) = made.and_then(|s| self.ctx.CreateLinearGradientBrush(&along, None, &s)) else { return self.clipped(r, draw) };
            let mut layer = D2D1_LAYER_PARAMETERS1 {
                contentBounds: corners(r),
                maskAntialiasMode: D2D1_ANTIALIAS_MODE_ALIASED,
                maskTransform: windows_numerics::Matrix3x2::identity(),
                opacity: 1.0,
                opacityBrush: std::mem::ManuallyDrop::new(brush.cast().ok()),
                ..Default::default()
            };
            self.ctx.PushLayer(&layer, None);
            draw();
            self.ctx.PopLayer();
            std::mem::ManuallyDrop::drop(&mut layer.opacityBrush);
        }
    }

    fn masked(&self, r: Rect, mask: Option<ID2D1Geometry>, opacity: f32, draw: impl FnOnce()) {
        // SAFETY: a layer pushed and popped here, over a mask that lives until then.
        unsafe {
            let mut layer = D2D1_LAYER_PARAMETERS1 {
                contentBounds: corners(r),
                geometricMask: std::mem::ManuallyDrop::new(mask),
                maskAntialiasMode: D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
                maskTransform: windows_numerics::Matrix3x2::identity(),
                opacity,
                ..Default::default()
            };
            self.ctx.PushLayer(&layer, None);
            draw();
            self.ctx.PopLayer();
            std::mem::ManuallyDrop::drop(&mut layer.geometricMask);
        }
    }
}

fn ellipse(at: Point, rx: f32, ry: f32) -> D2D1_ELLIPSE {
    D2D1_ELLIPSE { point: Vector2 { X: at.x, Y: at.y }, radiusX: rx, radiusY: ry }
}

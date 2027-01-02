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
    /// Where the pointer lights the glass that is drawn on now, and how much. See [`crate::Ui::light`].
    pub(crate) lamp: Cell<Option<(Point, f32)>>,
    /// Vertical gradients, by top and bottom colour.
    gradients: RefCell<HashMap<Vec<u32>, ID2D1LinearGradientBrush>>,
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

/// How far the pointer's light goes along the edges, and how bright it is at most.
const LAMP: (f32, f32) = (120.0, 0.85);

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
        self.lamp.set(None);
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
                lamp: Cell::new(None),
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

    /// Draws as if all stood that much further right. No pane inside.
    pub fn aside(&self, by: f32, draw: impl FnOnce()) {
        // SAFETY: the way things are laid out is put back.
        unsafe {
            let mut was = Matrix3x2::default();
            self.ctx.GetTransform(&mut was);
            self.ctx.SetTransform(&(Matrix3x2 { M11: 1.0, M12: 0.0, M21: 0.0, M22: 1.0, M31: by, M32: 0.0 } * was));
            draw();
            self.ctx.SetTransform(&was);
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
        self.lit(r, rim, |brush, width| {
            let inside = r.grown(-0.5 * width);
            let round = (radius - 0.5 * width).clamp(0.0, inside.shorter() / 2.0);
            // SAFETY: as in `plate`, with a brush of our own.
            unsafe {
                if radius * 3.0573 <= r.shorter()
                    && let Ok(path) = self.plate_path(inside, round)
                {
                    self.ctx.DrawGeometry(&path, brush, width, None);
                } else {
                    self.ctx.DrawRoundedRectangle(&D2D1_ROUNDED_RECT { rect: corners(inside), radiusX: round, radiusY: round }, brush, width, None);
                }
            }
        });
        if rim[3] > 0.0 && r.shorter() > 2.0 {
            self.glint(r, radius, rim);
        }
    }

    /// The light on the edge of something in `r`, which `draw` goes along with a brush and a width.
    fn lit(&self, r: Rect, rim: Rgba, draw: impl Fn(&ID2D1LinearGradientBrush, f32)) {
        if rim[3] <= 0.0 || r.w <= 2.0 || r.h <= 2.0 {
            return;
        }
        // The light comes from above: bright along the top, gone at the sides, and back once more where it leaves below.
        let light = |by: f32| [rim[0], rim[1], rim[2], by];
        let Some(brush) = self.along(&[(0.0, light(1.0)), (0.3, light(0.26)), (0.62, light(0.14)), (1.0, light(0.62))]) else { return };
        let lean = (0.22 * r.h).min(0.3 * r.w);
        // SAFETY: a brush of our own.
        unsafe {
            brush.SetStartPoint(Vector2 { X: r.center().x - lean, Y: r.y });
            brush.SetEndPoint(Vector2 { X: r.center().x + lean, Y: r.bottom() });
            // A fine line, and a soft one inside of it.
            for (width, seen) in [(1.0, 1.0), (3.0, 0.2)] {
                brush.SetOpacity(seen * rim[3]);
                draw(&brush, width);
            }
            brush.SetOpacity(1.0);
        }
    }

    /// Where the pointer's light is, if it reaches what lies in `r`, and how much of it there is in that and on its edge.
    fn lamp_on(&self, r: Rect, rim: Rgba) -> Option<(Point, Rgba, Rgba)> {
        let (at, on) = self.lamp.get().filter(|_| rim[3] > 0.0)?;
        let (dx, dy) = ((r.x - at.x).max(at.x - r.right()).max(0.0), (r.y - at.y).max(at.y - r.bottom()).max(0.0));
        // White glass hardly shows a brighter edge: more of the light is in it.
        let body = if rim[3] > 0.7 { 0.3 } else { 0.06 };
        (dx.hypot(dy) < LAMP.0).then_some((at, [1.0, 1.0, 1.0, body * on], [1.0, 1.0, 1.0, LAMP.1 * on * (2.5 * rim[3]).min(1.0)]))
    }

    /// The edge of a tile near the pointer catches its light, the one of its neighbour too.
    fn glint(&self, r: Rect, radius: f32, rim: Rgba) {
        let Some((at, body, edge)) = self.lamp_on(r, rim) else { return };
        self.glow_in(r, radius.min(r.shorter() / 2.0), at, LAMP.0, body);
        let inside = r.grown(-0.6);
        let round = (radius - 0.6).clamp(0.0, inside.shorter() / 2.0);
        // SAFETY: as in `plate`, with a brush of our own.
        self.glowing(at, LAMP.0, LAMP.0, edge, |brush| unsafe {
            if radius * 3.0573 <= r.shorter()
                && let Ok(path) = self.plate_path(inside, round)
            {
                self.ctx.DrawGeometry(&path, brush, 1.2, None);
            } else {
                self.ctx.DrawRoundedRectangle(&D2D1_ROUNDED_RECT { rect: corners(inside), radiusX: round, radiusY: round }, brush, 1.2, None);
            }
        });
    }

    /// A plate with a picture on it, drawn out to fill it.
    pub fn pictured(&self, r: Rect, radius: f32, picture: &ID2D1Bitmap1, opacity: f32) {
        let _part = render::meter::part("pictures");
        if opacity <= 0.0 || r.w <= 0.0 || r.h <= 0.0 {
            return;
        }
        // SAFETY: a brush of our own, drawn with between the caller's BeginDraw and EndDraw.
        unsafe {
            let size = picture.GetSize();
            let how = D2D1_BITMAP_BRUSH_PROPERTIES1 { extendModeX: D2D1_EXTEND_MODE_CLAMP, extendModeY: D2D1_EXTEND_MODE_CLAMP, interpolationMode: D2D1_INTERPOLATION_MODE_LINEAR };
            let place = Matrix3x2 { M11: r.w / size.width.max(1.0), M12: 0.0, M21: 0.0, M22: r.h / size.height.max(1.0), M31: r.x, M32: r.y };
            let Ok(brush) = self.ctx.CreateBitmapBrush(picture, Some(&how), Some(&D2D1_BRUSH_PROPERTIES { opacity, transform: place })) else { return };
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

    /// A brush that goes through these colours, kept for the next time. Its ends are set by who uses it.
    fn along(&self, stops: &[(f32, Rgba)]) -> Option<ID2D1LinearGradientBrush> {
        let key: Vec<u32> = stops.iter().flat_map(|(at, c)| [*at, c[0], c[1], c[2], c[3]]).map(f32::to_bits).collect();
        if let Some(known) = self.gradients.borrow().get(&key) {
            return Some(known.clone());
        }
        let stops: Vec<_> = stops.iter().map(|(at, c)| D2D1_GRADIENT_STOP { position: *at, color: color(*c) }).collect();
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

    /// The same shape as [`Self::plate`] fills.
    fn outline(&self, r: Rect, radius: f32) -> Result<ID2D1Geometry> {
        if radius * 3.0573 <= r.shorter() {
            return self.plate_path(r, radius)?.cast();
        }
        let radius = radius.min(r.shorter() / 2.0);
        // SAFETY: a creation call.
        unsafe { self.factory.CreateRoundedRectangleGeometry(&D2D1_ROUNDED_RECT { rect: corners(r), radiusX: radius, radiusY: radius })?.cast() }
    }

    /// A capsule and a drop at its right end, no higher, that hang together: `waist` is half as thick as they are at
    /// their thinnest.
    pub fn joined(&self, r: Rect, drop: Rect, waist: f32, c: Rgba, rim: Rgba) {
        let _part = render::meter::part("shapes");
        let path = |inside: f32| -> Result<ID2D1PathGeometry> {
            let (big, small, y) = (r.h / 2.0, drop.h / 2.0, r.center().y);
            let (a, b) = (r.right() - big, drop.center().x);
            let far = (b - a).max(0.01);
            // The hollow is part of a circle that touches both: where its middle is from that of the capsule's end.
            let middle = |hollow: f32| {
                let x = (far * far + (big + hollow).powi(2) - (small + hollow).powi(2)) / (2.0 * far);
                (x, ((big + hollow).powi(2) - x * x).max(0.0).sqrt())
            };
            // The larger it is, the thicker they are between.
            let waist = waist.clamp(0.2, small - 0.05);
            let (mut low, mut high) = (((far - big - small) / 2.0).max(0.0), 400.0);
            for _ in 0..24 {
                let hollow = (low + high) / 2.0;
                if middle(hollow).1 - hollow < waist { low = hollow } else { high = hollow }
            }
            let (x, up) = middle(low);
            let (big, small, hollow) = (big - inside, small - inside, low + inside);
            let (on, of) = (big / (big + hollow).max(0.01), small / (small + hollow).max(0.01));
            let (dx, dy, bx, by) = (x * on, up * on, (x - far) * of, up * of);
            let at = |x: f32, y: f32| Vector2 { X: x, Y: y };
            let arc = |to: Vector2, size: f32, way: D2D1_SWEEP_DIRECTION, long: bool| D2D1_ARC_SEGMENT {
                point: to,
                size: D2D_SIZE_F { width: size, height: size },
                rotationAngle: 0.0,
                sweepDirection: way,
                arcSize: if long { D2D1_ARC_SIZE_LARGE } else { D2D1_ARC_SIZE_SMALL },
            };
            let (cw, ccw) = (D2D1_SWEEP_DIRECTION_CLOCKWISE, D2D1_SWEEP_DIRECTION_COUNTER_CLOCKWISE);
            let left = r.x + r.h / 2.0;
            // SAFETY: a geometry of our own, closed before use.
            unsafe {
                let path = self.factory.CreatePathGeometry()?;
                let sink = path.Open()?;
                sink.BeginFigure(at(left, y - big), D2D1_FIGURE_BEGIN_FILLED);
                sink.AddLine(at(a, y - big));
                sink.AddArc(&arc(at(a + dx, y - dy), big, cw, false));
                sink.AddArc(&arc(at(b + bx, y - by), hollow, ccw, false));
                sink.AddArc(&arc(at(b + bx, y + by), small, cw, bx < 0.0));
                sink.AddArc(&arc(at(a + dx, y + dy), hollow, ccw, false));
                sink.AddArc(&arc(at(a, y + big), big, cw, false));
                sink.AddLine(at(left, y + big));
                sink.AddArc(&arc(at(left, y - big), big, cw, false));
                sink.EndFigure(D2D1_FIGURE_END_CLOSED);
                sink.Close()?;
                Ok(path)
            }
        };
        // SAFETY: drawing calls between the caller's BeginDraw and EndDraw.
        unsafe {
            if let Ok(all) = path(0.0) {
                self.ctx.FillGeometry(&all, self.ink(c), None);
            }
        }
        self.lit(r.union(&drop), rim, |brush, width| {
            if let Ok(edge) = path(0.5 * width) {
                // SAFETY: as above.
                unsafe { self.ctx.DrawGeometry(&edge, brush, width, None) };
            }
        });
        // The pointer's light lies on it as on a tile, or it would go out while they hang together.
        if let Some((at, body, edge)) = self.lamp_on(r.union(&drop), rim) {
            if let Ok(all) = path(0.0) {
                // SAFETY: as above.
                self.glowing(at, LAMP.0, LAMP.0, body, |brush| unsafe { self.ctx.FillGeometry(&all, brush, None) });
            }
            if let Ok(all) = path(0.6) {
                // SAFETY: as above.
                self.glowing(at, LAMP.0, LAMP.0, edge, |brush| unsafe { self.ctx.DrawGeometry(&all, brush, 1.2, None) });
            }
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

    /// The same, of one colour at the top of `within` and another at its foot.
    pub fn shape_fading(&self, points: &[Point], within: Rect, top: Rgba, foot: Rgba) {
        let _part = render::meter::part("shapes");
        let Some((first, rest)) = points.split_first() else { return };
        let Some(brush) = self.along(&[(0.0, top), (1.0, foot)]) else { return self.shape(points, top) };
        let at = |p: &Point| Vector2 { X: p.x, Y: p.y };
        let rest: Vec<Vector2> = rest.iter().map(at).collect();
        // SAFETY: as above.
        unsafe {
            brush.SetStartPoint(Vector2 { X: within.x, Y: within.y });
            brush.SetEndPoint(Vector2 { X: within.x, Y: within.bottom() });
            let Ok(path) = self.factory.CreatePathGeometry() else { return };
            let Ok(sink) = path.Open() else { return };
            sink.BeginFigure(at(first), D2D1_FIGURE_BEGIN_FILLED);
            sink.AddLines(&rest);
            sink.EndFigure(D2D1_FIGURE_END_CLOSED);
            if sink.Close().is_ok() {
                self.ctx.FillGeometry(&path, &brush, None);
            }
        }
    }

    /// A line through `points`, as from a round pen.
    pub fn stroke(&self, points: &[Point], width: f32, c: Rgba) {
        match points {
            [one] => self.disc(*one, width / 2.0, c),
            _ => self.drawn(points, width, c, self.nibs.round()),
        }
    }

    /// The same in dashes.
    pub fn dashed(&self, points: &[Point], width: f32, c: Rgba) {
        self.drawn(points, width, c, self.nibs.dashed());
    }

    fn drawn(&self, points: &[Point], width: f32, c: Rgba, nib: &ID2D1StrokeStyle) {
        let _part = render::meter::part("shapes");
        let Some((first, rest)) = points.split_first() else { return };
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
                self.ctx.DrawGeometry(&path, self.ink(c), width, nib);
            }
        }
    }

    /// A continuous-corner plate filled with a top-left to bottom-right linear gradient.
    pub fn gradient_plate(&self, r: Rect, radius: f32, top: Rgba, bottom: Rgba) {
        let _part = render::meter::part("shapes");
        if (top[3] <= 0.0 && bottom[3] <= 0.0) || r.w <= 0.0 || r.h <= 0.0 {
            return;
        }
        let Some(brush) = self.along(&[(0.0, top), (1.0, bottom)]) else {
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
        self.sign(at, icon, size, c, t, pen::Line::Fine);
    }

    /// The same with a somewhat heavier line: beside large words.
    pub fn stout(&self, at: Point, icon: Icon, size: f32, c: Rgba, t: f32) {
        self.sign(at, icon, size, c, t, pen::Line::Stout);
    }

    /// The same with a heavier line, and filled where it is closed: what a control of its own is known by.
    pub fn bold(&self, at: Point, icon: Icon, size: f32, c: Rgba, t: f32) {
        self.sign(at, icon, size, c, t, pen::Line::Full);
    }

    fn sign(&self, at: Point, icon: Icon, size: f32, c: Rgba, t: f32, line: pen::Line) {
        let _part = render::meter::part("line icons");
        if t > 0.0 {
            self.plays.set(true);
        }
        let ink = self.ink(c);
        let draw = || pen::draw(&self.nibs, &self.ctx, ink, (at.x, at.y), icon, size, t, line);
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
            let Ok(plate) = self.outline(top, radius) else { return };
            let Ok(all) = self.factory.CreateRectangleGeometry(&corners(top.union(&r).grown(1.0))) else { return };
            let Ok(mask) = self.factory.CreateGeometryGroup(D2D1_FILL_MODE_ALTERNATE, &[all.cast().ok(), Some(plate)]) else { return };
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

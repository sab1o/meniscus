//! Text and pictures put together by the processor alone. The card's driver takes most of what a new
//! window takes to open; until it is there, a window shows a frame made with this.

use crate::ink::Rgba;
use crate::paint::{Side, Weight, faces, format};
use render::glass::geometry::Rect;
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use windows::Win32::Foundation::{COLORREF, E_FAIL};
use windows::Win32::Graphics::DirectWrite::*;
use windows::Win32::Graphics::Gdi::*;
use windows_core::{BOOL, HSTRING, IUnknown, IUnknownImpl, Interface, Ref, Result, implement};

pub struct Sketch {
    target: IDWriteBitmapRenderTarget,
    write: IDWriteFactory,
    faces: [HSTRING; 2],
    formats: RefCell<HashMap<(u32, u8, u8), IDWriteTextFormat>>,
    pen: IDWriteTextRenderer,
    size: (i32, i32),
}

#[implement(IDWriteTextRenderer)]
struct Pen {
    target: IDWriteBitmapRenderTarget,
    how: IDWriteRenderingParams,
    scale: f32,
}

thread_local! {
    static INK: Cell<u32> = const { Cell::new(0) };
}

#[allow(non_snake_case)]
impl IDWritePixelSnapping_Impl for Pen_Impl {
    fn IsPixelSnappingDisabled(&self, _: *const core::ffi::c_void) -> Result<BOOL> {
        Ok(true.into())
    }
    fn GetCurrentTransform(&self, _: *const core::ffi::c_void, to: *mut DWRITE_MATRIX) -> Result<()> {
        // SAFETY: DirectWrite gives a place to write to.
        unsafe { *to = DWRITE_MATRIX { m11: 1.0, m22: 1.0, ..Default::default() } };
        Ok(())
    }
    fn GetPixelsPerDip(&self, _: *const core::ffi::c_void) -> Result<f32> {
        Ok(self.scale)
    }
}

#[allow(non_snake_case)]
impl IDWriteTextRenderer_Impl for Pen_Impl {
    fn DrawGlyphRun(&self, _: *const core::ffi::c_void, x: f32, y: f32, mode: DWRITE_MEASURING_MODE, run: *const DWRITE_GLYPH_RUN, _: *const DWRITE_GLYPH_RUN_DESCRIPTION, _: Ref<IUnknown>) -> Result<()> {
        // SAFETY: the run is DirectWrite's own, alive for this call.
        unsafe { self.target.DrawGlyphRun(x, y, mode, run, &self.how, COLORREF(INK.get()), None) }
    }
    fn DrawUnderline(&self, _: *const core::ffi::c_void, _: f32, _: f32, _: *const DWRITE_UNDERLINE, _: Ref<IUnknown>) -> Result<()> {
        Ok(())
    }
    fn DrawStrikethrough(&self, _: *const core::ffi::c_void, _: f32, _: f32, _: *const DWRITE_STRIKETHROUGH, _: Ref<IUnknown>) -> Result<()> {
        Ok(())
    }
    fn DrawInlineObject(&self, to: *const core::ffi::c_void, x: f32, y: f32, what: Ref<IDWriteInlineObject>, sideways: BOOL, right: BOOL, _: Ref<IUnknown>) -> Result<()> {
        // The dots at the end of a line that is too long.
        let me: IDWriteTextRenderer = self.to_interface();
        // SAFETY: as above.
        unsafe { what.ok()?.Draw(Some(to), &me, x, y, sideways.as_bool(), right.as_bool(), None) }
    }
}

impl Sketch {
    pub fn new(size: (u32, u32), scale: f32) -> Result<Self> {
        // SAFETY: objects of our own.
        unsafe {
            let write: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
            let target = write.GetGdiInterop()?.CreateBitmapRenderTarget(None, size.0, size.1)?;
            target.SetPixelsPerDip(scale)?;
            // As Direct2D writes on glass: smooth, without coloured edges.
            if let Ok(t) = target.cast::<IDWriteBitmapRenderTarget1>() {
                t.SetTextAntialiasMode(DWRITE_TEXT_ANTIALIAS_MODE_GRAYSCALE)?;
            }
            let usual = write.CreateRenderingParams()?;
            let how = write.CreateCustomRenderingParams(usual.GetGamma(), usual.GetEnhancedContrast(), 0.0, DWRITE_PIXEL_GEOMETRY_FLAT, DWRITE_RENDERING_MODE_NATURAL_SYMMETRIC)?;
            let pen = Pen { target: target.clone(), how, scale }.into();
            Ok(Self { faces: faces(&write), formats: RefCell::new(HashMap::new()), target, write, pen, size: (size.0 as i32, size.1 as i32) })
        }
    }

    /// Where all of it is drawn.
    pub fn dc(&self) -> HDC {
        // SAFETY: lives as long as this.
        unsafe { self.target.GetMemoryDC() }
    }

    fn line(&self, s: &str, size: f32, weight: Weight, side: Side, w: f32, h: f32) -> Result<IDWriteTextLayout> {
        let s = crate::say::say(s);
        let s: Vec<u16> = s.encode_utf16().collect();
        let key = (size.to_bits(), weight as u8, side as u8);
        let fmt = if let Some(cached) = self.formats.borrow().get(&key).cloned() {
            cached
        } else {
            let made = format(&self.write, &self.faces, size, weight, side)?;
            self.formats.borrow_mut().insert(key, made.clone());
            made
        };
        // SAFETY: a layout of our own.
        unsafe { self.write.CreateTextLayout(&s, &fmt, w.max(0.0), h.max(0.0)) }
    }

    /// As `Paint::text`, in a colour without any see-through.
    pub fn text(&self, r: Rect, s: &str, size: f32, weight: Weight, side: Side, c: Rgba) {
        let byte = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u32;
        INK.set(byte(c[0]) | byte(c[1]) << 8 | byte(c[2]) << 16);
        if let Ok(line) = self.line(s, size, weight, side, r.w, r.h) {
            // SAFETY: draws with our own pen on this thread.
            let _ = unsafe { line.Draw(None, &self.pen, r.x, r.y) };
        }
    }

    pub fn width(&self, s: &str, size: f32, weight: Weight) -> f32 {
        let mut m = DWRITE_TEXT_METRICS::default();
        // SAFETY: a local that is filled.
        let fine = self.line(s, size, weight, Side::Left, 4096.0, 100.0).and_then(|l| unsafe { l.GetMetrics(&mut m) });
        if fine.is_ok() { m.widthIncludingTrailingWhitespace } else { 0.0 }
    }

    /// All of it as `ground` takes it.
    pub fn read(&self) -> Option<Vec<u8>> {
        let (w, h) = self.size;
        let mut head = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER { biSize: size_of::<BITMAPINFOHEADER>() as u32, biWidth: w, biHeight: -h, biPlanes: 1, biBitCount: 32, ..Default::default() },
            ..Default::default()
        };
        let mut out = vec![0; w as usize * h as usize * 4];
        // SAFETY: the target's own bitmap, into as many pixels as the head says.
        let lines = unsafe { GetDIBits(self.dc(), HBITMAP(GetCurrentObject(self.dc(), OBJ_BITMAP).0), 0, h as u32, Some(out.as_mut_ptr().cast()), &mut head, DIB_RGB_COLORS) };
        (lines == h).then_some(out)
    }

    /// Lays a picture down, whose rows go from the top, `BGRA`, nothing see-through.
    pub fn ground(&self, pixels: &[u8]) -> Result<()> {
        if put(self.dc(), pixels, self.size) { Ok(()) } else { Err(E_FAIL.into()) }
    }
}

/// Lays a picture down in any drawing: its rows go from the top, `BGRA`.
pub fn put(dc: HDC, pixels: &[u8], (w, h): (i32, i32)) -> bool {
    let head = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER { biSize: size_of::<BITMAPINFOHEADER>() as u32, biWidth: w, biHeight: -h, biPlanes: 1, biBitCount: 32, ..Default::default() },
        ..Default::default()
    };
    // SAFETY: as many pixels as the head says.
    pixels.len() == w as usize * h as usize * 4 && unsafe { SetDIBitsToDevice(dc, 0, 0, w as u32, h as u32, 0, 0, 0, h as u32, pixels.as_ptr().cast(), &head, DIB_RGB_COLORS) } != 0
}

#[cfg(test)]
mod tests {
    use super::*;

    /// How long a frame takes with the card's driver loading beside it. One process a measurement.
    #[test]
    #[ignore = "measures"]
    fn beside_the_driver() {
        let t = std::time::Instant::now();
        let dev = std::env::var_os("ALONE").is_none().then(|| std::thread::spawn(move || (render::Device::new().is_ok(), t.elapsed())));
        let s = Sketch::new((1080, 690), 1.0).unwrap();
        let made = t.elapsed();
        s.ground(&vec![30; 1080 * 690 * 4]).unwrap();
        for i in 0..18 {
            let y = 150.0 + 30.0 * i as f32;
            s.text(Rect::new(250.0, y, 300.0, 30.0), &format!("A file with number {i}.txt"), 15.0, Weight::Regular, Side::Left, [1.0; 4]);
            s.text(Rect::new(600.0, y, 200.0, 30.0), "23 December 2026, 13:20", 13.5, Weight::Regular, Side::Left, [0.6; 4]);
            s.text(Rect::new(800.0, y, 200.0, 30.0), "45.2 KB", 13.5, Weight::Regular, Side::Right, [0.6; 4]);
        }
        s.text(Rect::new(250.0, 60.0, 200.0, 30.0), "Downloads", 15.0, Weight::Bold, Side::Left, [1.0; 4]);
        println!("sketch ready after {made:?}, drawn after {:?}; card: {:?}", t.elapsed(), dev.map(|d| d.join().unwrap()));
        // SAFETY: a pixel of our own picture.
        assert!((250..300).any(|x| unsafe { GetPixel(s.dc(), x, 165) }.0 > 0x808080));
        assert!(s.width("abc", 15.0, Weight::Regular) > 10.0);
    }
}

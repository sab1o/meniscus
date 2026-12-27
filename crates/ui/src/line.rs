//! A line of words as it is drawn: which letters, and where. DirectWrite's own layout of it takes 17 KB, this a
//! few hundred bytes, and drawing it asks DirectWrite nothing.

use std::ffi::c_void;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::DirectWrite::*;
use windows_core::{BOOL, IUnknown, Interface, Ref, Result, implement};
use windows_numerics::Vector2;

/// Letters of one font that follow one another.
struct Run {
    face: IDWriteFontFace,
    size: f32,
    /// Where they begin on their base line, from the corner of the box the line was laid out in.
    at: (f32, f32),
    how: DWRITE_MEASURING_MODE,
    letters: Box<[u16]>,
    steps: Box<[f32]>,
    /// Only where one is moved.
    moved: Option<Box<[DWRITE_GLYPH_OFFSET]>>,
    sideways: BOOL,
    level: u32,
}

impl Run {
    /// What Direct2D is told of them. It borrows from this and holds no count of the font.
    fn told(&self) -> DWRITE_GLYPH_RUN {
        DWRITE_GLYPH_RUN {
            // SAFETY: the same pointer without a count of its own, and never let go of by the structure.
            fontFace: unsafe { std::mem::transmute_copy(&self.face) },
            fontEmSize: self.size,
            glyphCount: self.letters.len() as u32,
            glyphIndices: self.letters.as_ptr(),
            glyphAdvances: self.steps.as_ptr(),
            glyphOffsets: self.moved.as_ref().map_or(std::ptr::null(), |m| m.as_ptr()),
            isSideways: self.sideways,
            bidiLevel: self.level,
        }
    }
}

enum Of {
    Runs(Box<[Run]>),
    /// Letters with colours of their own stay with DirectWrite.
    Whole(IDWriteTextLayout),
}

pub struct Line(Of);

/// Takes down what a layout would draw, into the list of runs its context points to.
#[implement(IDWriteTextRenderer)]
struct Taker;

/// What is taken down, and whether all of it could be.
#[derive(Default)]
struct Taken {
    runs: Vec<Run>,
    more: bool,
}

/// SAFETY of the caller: `context` is the [`Taken`] that [`Line::of`] gave, which nothing else uses meanwhile.
unsafe fn taken<'a>(context: *const c_void) -> &'a mut Taken {
    // SAFETY: as above.
    unsafe { &mut *context.cast_mut().cast::<Taken>() }
}

impl IDWritePixelSnapping_Impl for Taker_Impl {
    // The places as they are: Direct2D draws a layout between the pixels too.
    fn IsPixelSnappingDisabled(&self, _: *const c_void) -> Result<BOOL> {
        Ok(true.into())
    }
    fn GetCurrentTransform(&self, _: *const c_void, transform: *mut DWRITE_MATRIX) -> Result<()> {
        // SAFETY: DirectWrite's own structure to fill.
        unsafe { *transform = DWRITE_MATRIX { m11: 1.0, m22: 1.0, ..Default::default() } };
        Ok(())
    }
    fn GetPixelsPerDip(&self, _: *const c_void) -> Result<f32> {
        Ok(1.0)
    }
}

impl IDWriteTextRenderer_Impl for Taker_Impl {
    fn DrawGlyphRun(&self, context: *const c_void, x: f32, y: f32, how: DWRITE_MEASURING_MODE, run: *const DWRITE_GLYPH_RUN, _: *const DWRITE_GLYPH_RUN_DESCRIPTION, _: Ref<IUnknown>) -> Result<()> {
        // SAFETY: a run of DirectWrite's, whole while this is called, with as many of each as it counts.
        unsafe {
            let run = &*run;
            let n = run.glyphCount as usize;
            let Some(face) = run.fontFace.as_ref().filter(|_| n > 0) else { return Ok(()) };
            let some = |p: *const DWRITE_GLYPH_OFFSET| (!p.is_null()).then(|| std::slice::from_raw_parts(p, n));
            if run.glyphIndices.is_null() || run.glyphAdvances.is_null() {
                taken(context).more = true;
                return Ok(());
            }
            taken(context).runs.push(Run {
                face: face.clone(),
                size: run.fontEmSize,
                at: (x, y),
                how,
                letters: std::slice::from_raw_parts(run.glyphIndices, n).into(),
                steps: std::slice::from_raw_parts(run.glyphAdvances, n).into(),
                moved: some(run.glyphOffsets).filter(|m| m.iter().any(|m| m.advanceOffset != 0.0 || m.ascenderOffset != 0.0)).map(Into::into),
                sideways: run.isSideways,
                level: run.bidiLevel,
            });
        }
        Ok(())
    }
    fn DrawUnderline(&self, context: *const c_void, _: f32, _: f32, _: *const DWRITE_UNDERLINE, _: Ref<IUnknown>) -> Result<()> {
        // SAFETY: as [`taken`] asks.
        unsafe { taken(context) }.more = true;
        Ok(())
    }
    fn DrawStrikethrough(&self, context: *const c_void, _: f32, _: f32, _: *const DWRITE_STRIKETHROUGH, _: Ref<IUnknown>) -> Result<()> {
        // SAFETY: as [`taken`] asks.
        unsafe { taken(context) }.more = true;
        Ok(())
    }
    // The ellipsis of a line that was cut: it draws itself with letters.
    fn DrawInlineObject(&self, context: *const c_void, x: f32, y: f32, it: Ref<IDWriteInlineObject>, sideways: BOOL, back: BOOL, effect: Ref<IUnknown>) -> Result<()> {
        let to: IDWriteTextRenderer = windows_core::ComObjectInterface::<IDWriteTextRenderer>::as_interface_ref(self).to_owned();
        // SAFETY: with the context this was given.
        unsafe { it.ok()?.Draw(Some(context), &to, x, y, sideways.as_bool(), back.as_bool(), effect.as_ref()) }
    }
}

thread_local!(static TAKER: IDWriteTextRenderer = Taker.into());

impl Line {
    pub fn of(write: &IDWriteFactory, layout: IDWriteTextLayout, words: &[u16]) -> Self {
        let mut all = Taken::default();
        // SAFETY: the renderer is ours, and is done with `all` when this returns.
        let took = TAKER.with(|to| unsafe { layout.Draw(Some((&raw mut all).cast_const().cast()), to, 0.0, 0.0) });
        // No letter below these has a coloured form.
        let plain = words.iter().all(|c| *c < 0x2000) || all.runs.iter().all(|r| !coloured(write, r));
        Self(if took.is_ok() && !all.more && plain { Of::Runs(all.runs.into()) } else { Of::Whole(layout) })
    }

    #[cfg(test)]
    pub fn compact(&self) -> bool {
        matches!(self.0, Of::Runs(_))
    }

    pub fn draw(&self, ctx: &ID2D1DeviceContext, at: Vector2, ink: &ID2D1Brush) {
        let runs = match &self.0 {
            // Older Windows would move it to a whole pixel, and the letters beside it are not moved.
            // SAFETY: a layout of our own.
            Of::Whole(layout) => return unsafe { ctx.DrawTextLayout(at, layout, ink, D2D1_DRAW_TEXT_OPTIONS_NO_SNAP | D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT) },
            Of::Runs(runs) => runs,
        };
        for run in runs {
            let from = Vector2 { X: at.X + run.at.0, Y: at.Y + run.at.1 };
            // SAFETY: the run lives through the call.
            unsafe { ctx.DrawGlyphRun(from, &run.told(), None, ink, run.how) };
        }
    }
}

fn coloured(write: &IDWriteFactory, run: &Run) -> bool {
    let Ok(write) = write.cast::<IDWriteFactory2>() else { return true };
    // SAFETY: a query about a run that lives through it. It fails where there is no colour.
    unsafe { write.TranslateColorGlyphRun(0.0, 0.0, &run.told(), None, run.how, None, 0) }.is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::paint::{Side, Weight, faces, format};
    use windows_numerics::Matrix3x2;

    /// How far the rows of one picture have to go down to be nearest to the other, and what is off then.
    fn lower(theirs: &[u8], ours: &[u8], wide: usize) -> String {
        let row = wide * 4;
        let off = |d: isize| {
            let (a, b) = if d < 0 { (&theirs[..theirs.len() - d.unsigned_abs() * row], &ours[d.unsigned_abs() * row..]) } else { (&theirs[d as usize * row..], &ours[..ours.len() - d as usize * row]) };
            a.iter().zip(b).map(|(a, b)| u64::from(a.abs_diff(*b))).sum::<u64>()
        };
        (-2..=2).map(|d| format!("{d}: {}", off(d))).collect::<Vec<_>>().join(", ")
    }

    /// Drawn from what is kept, a line has the very pixels DirectWrite gives it: words that fit and words that are cut,
    /// letters of other fonts, on whole pixels and between them, larger and smaller. Older Windows moves the base line of
    /// a layout to a whole pixel unless told not to; ours is never moved.
    #[test]
    fn a_kept_line_looks_as_a_laid_out_one() {
        let Ok(dev) = render::Device::new() else { return };
        let ui = std::cell::RefCell::new(crate::Ui::new(&dev, (320, 96), 1.0, true).unwrap());
        let ctx = ui.borrow().board.ctx.clone();
        // SAFETY: objects of this test.
        unsafe {
            let write: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED).unwrap();
            ctx.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
            let ink = ctx.CreateSolidColorBrush(&render::Color { r: 1.0, g: 1.0, b: 1.0, a: 0.9 }, None).unwrap();
            let faces = faces(&write);
            let (mut compact, mut n) = (0, 0);
            for (words, size, side) in [("Files 12.5 MB", 14.0, Side::Left), ("A name that is far too long for its room.txt", 13.5, Side::Left), ("Größe \u{b7} 日本語", 15.0, Side::Middle), ("مرحبا abc", 15.0, Side::Right), ("Smile \u{1F600} there", 16.0, Side::Left), ("Title", 28.0, Side::Middle)] {
                let s: Vec<u16> = words.encode_utf16().collect();
                let f = format(&write, &faces, size, Weight::Medium, side).unwrap();
                let lay = || write.CreateTextLayout(&s, &f, 150.0, 31.0).unwrap();
                let line = Line::of(&write, lay(), &s);
                compact += usize::from(line.compact());
                for dpi in [96.0, 120.0, 144.0] {
                    for (by, dx, dy) in [(1.0, 0.0, 0.0), (1.0, 3.3, 7.4), (0.93, 5.25, 2.6), (1.2, 0.5, 0.5)] {
                        for at in [(10.0, 9.0), (11.37, 8.61)] {
                            let shot = |draw: &dyn Fn(Vector2)| -> Vec<u8> {
                                let mut ui = ui.borrow_mut();
                                ui.advance(0.01);
                                ui.begin();
                                ctx.SetDpi(dpi, dpi);
                                ctx.SetTransform(&Matrix3x2 { M11: by, M12: 0.0, M21: 0.0, M22: by, M31: dx, M32: dy });
                                draw(Vector2 { X: at.0, Y: at.1 });
                                ctx.SetTransform(&Matrix3x2::identity());
                                ctx.SetDpi(96.0, 96.0);
                                ui.end().unwrap();
                                ui.board.read().unwrap()
                            };
                            let theirs = shot(&|at| ctx.DrawTextLayout(at, &lay(), &ink, D2D1_DRAW_TEXT_OPTIONS_NO_SNAP | D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT));
                            let ours = shot(&|at| line.draw(&ctx, at, &ink));
                            assert!(theirs.iter().any(|b| *b > 100), "{words}: nothing drawn");
                            let off = theirs.iter().zip(&ours).map(|(a, b)| a.abs_diff(*b)).max().unwrap();
                            assert!(off <= 1, "{words} at {at:?}, dpi {dpi}, times {by}: off by {off}; by rows {}", lower(&theirs, &ours, 320));
                            n += 1;
                        }
                    }
                }
            }
            println!("{compact} of 6 kept as letters, {n} compared");
            assert_eq!(compact, 5, "all but the one with a coloured face");
        }
    }

    /// Words over several lines, kept from frame to frame, have the pixels of a layout made and drawn at once: those
    /// that fit, and those that go on below their room.
    #[test]
    fn kept_wrapped_words_look_as_laid_out_ones() {
        let Ok(dev) = render::Device::new() else { return };
        let mut ui = crate::Ui::new(&dev, (320, 200), 1.0, true).unwrap();
        let ctx = ui.board.ctx.clone();
        // SAFETY: objects of this test.
        unsafe {
            let write: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED).unwrap();
            let ink = ctx.CreateSolidColorBrush(&render::Color { r: 1.0, g: 1.0, b: 1.0, a: 0.9 }, None).unwrap();
            let faces = faces(&write);
            let words = "Some words that need more than one line, a_name_too_long_to_break_anywhere_but_inside.txt, Größe 日本語 and \u{1F600} too";
            let s: Vec<u16> = words.encode_utf16().collect();
            let f = format(&write, &faces, 14.0, Weight::Regular, Side::Left).unwrap();
            for (w, h) in [(200.0, 180.0), (200.0, 40.3), (137.5, 200.0)] {
                let r = crate::Rect::new(11.37, 8.61, w, h);
                let lay = || {
                    let l = write.CreateTextLayout(&s, &f, r.w, r.h).unwrap();
                    l.SetWordWrapping(DWRITE_WORD_WRAPPING_WRAP).unwrap();
                    l.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_NEAR).unwrap();
                    l
                };
                let mut m = DWRITE_TEXT_METRICS::default();
                lay().GetMetrics(&mut m).unwrap();
                let shot = |ui: &mut crate::Ui, kept: bool| {
                    ui.advance(0.01);
                    ui.begin();
                    if kept {
                        assert_eq!(ui.paint.lines(r, words, 14.0, Weight::Regular, [1.0, 1.0, 1.0, 0.9]), m.height.min(r.h));
                    } else {
                        ctx.DrawTextLayout(Vector2 { X: r.x, Y: r.y }, &lay(), &ink, D2D1_DRAW_TEXT_OPTIONS_NO_SNAP | D2D1_DRAW_TEXT_OPTIONS_CLIP | D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT);
                    }
                    ui.end().unwrap();
                    ui.board.read().unwrap()
                };
                let theirs = shot(&mut ui, false);
                assert!(theirs.iter().any(|b| *b > 100), "nothing drawn");
                for _ in 0..2 {
                    let ours = shot(&mut ui, true);
                    let off = theirs.iter().zip(&ours).map(|(a, b)| a.abs_diff(*b)).max().unwrap();
                    assert!(off <= 1, "{w} by {h}: off by {off}; by rows {}", lower(&theirs, &ours, 320));
                }
            }
        }
    }
}

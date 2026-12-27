//! Icons as the fine filter made them. It prepares the whole picture anew at every draw, a dozen microseconds
//! of the processor each, while most icons stand where they stood: what it made is kept, and laid down again
//! pixel on pixel. An icon that grows and shrinks is made once at its largest, and that is drawn smaller by the
//! plain filter: so close to its own size it is as sharp.

use std::cell::RefCell;
use std::collections::HashMap;
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows_core::{Interface, Result};
use windows_numerics::Matrix3x2;

/// The picture, and where in a pixel it begins and how large it is, in pixels.
type Key = (usize, [u32; 4]);

struct Stamp {
    /// Held so that no other picture comes to have its address.
    from: ID2D1Bitmap1,
    made: Option<ID2D1Bitmap1>,
    seen: u64,
    /// Asked for two frames in a row: it stands still, and is worth keeping.
    due: bool,
}

/// A picture at the largest side it takes, in whole pixels, with a clear pixel all around.
struct Big {
    from: ID2D1Bitmap1,
    made: Option<ID2D1Bitmap1>,
    seen: u64,
}

/// The largest side kept, in pixels, and the most of them.
const LARGEST: f32 = 160.0;
const MOST: usize = 128;

#[derive(Default)]
pub(crate) struct Stamps {
    exact: RefCell<HashMap<Key, Stamp>>,
    big: RefCell<HashMap<(usize, u32), Big>>,
}

/// Where `r` lies in pixels, and how many of those a DIP has. None while things are turned; moved by whole pixels, as
/// where only the foot of a surface is drawn, they are not.
fn pixels(ctx: &ID2D1DeviceContext, r: D2D_RECT_F) -> Option<([f32; 4], f32)> {
    let (mut turn, mut dpi) = (Matrix3x2::default(), (0.0, 0.0));
    // SAFETY: plain queries.
    unsafe {
        ctx.GetTransform(&mut turn);
        ctx.GetDpi(&mut dpi.0, &mut dpi.1);
    }
    let s = dpi.0 / 96.0;
    let straight = Matrix3x2 { M31: 0.0, M32: 0.0, ..turn } == Matrix3x2::identity();
    (straight && [turn.M31 * s, turn.M32 * s].iter().all(|by| (by - by.round()).abs() < 0.002)).then_some(([r.left * s, r.top * s, (r.right - r.left) * s, (r.bottom - r.top) * s], s))
}

impl Stamps {
    #[cfg(test)]
    pub(crate) fn holds(&self) -> bool {
        self.exact.borrow().values().any(|s| s.made.is_some())
    }

    pub(crate) fn clear(&self) {
        self.exact.take();
        self.big.take();
    }

    /// Lays down `picture` over `r` from what is kept. False when it has to be drawn in full this time.
    /// `frame`: the one being drawn.
    pub(crate) fn lay(&self, ctx: &ID2D1DeviceContext, r: D2D_RECT_F, picture: &ID2D1Bitmap1, frame: u64) -> bool {
        let Some(([x, y, w, h], s)) = pixels(ctx, r) else { return false };
        if w.max(h) > LARGEST {
            return false;
        }
        let key = (picture.as_raw() as usize, [x - x.floor(), y - y.floor(), w, h].map(f32::to_bits));
        let mut all = self.exact.borrow_mut();
        if all.len() >= MOST && !all.contains_key(&key) {
            all.clear();
        }
        let stamp = all.entry(key).or_insert_with(|| Stamp { from: picture.clone(), made: None, seen: 0, due: false });
        stamp.due |= stamp.seen + 1 == frame;
        stamp.seen = frame;
        let Some(made) = &stamp.made else { return false };
        // SAFETY: a bitmap of this device, pixel on pixel.
        unsafe {
            let size = made.GetPixelSize();
            let (l, t) = (x.floor() / s, y.floor() / s);
            let to = D2D_RECT_F { left: l, top: t, right: l + size.width as f32 / s, bottom: t + size.height as f32 / s };
            ctx.DrawBitmap(made, Some(&to), 1.0, D2D1_INTERPOLATION_MODE_NEAREST_NEIGHBOR, None, None);
        }
        true
    }

    /// The same for a picture on its way between sizes, `most` DIPs at the largest.
    pub(crate) fn grow(&self, ctx: &ID2D1DeviceContext, r: D2D_RECT_F, picture: &ID2D1Bitmap1, most: f32, frame: u64) -> bool {
        let Some((_, s)) = pixels(ctx, r) else { return false };
        let side = (most * s).ceil();
        if side > LARGEST || side < 1.0 {
            return false;
        }
        let mut all = self.big.borrow_mut();
        let key = (picture.as_raw() as usize, side as u32);
        if all.len() >= MOST && !all.contains_key(&key) {
            all.clear();
        }
        let big = all.entry(key).or_insert_with(|| Big { from: picture.clone(), made: None, seen: 0 });
        big.seen = frame;
        let Some(made) = &big.made else { return false };
        // The clear pixel around comes along, as far as it reaches at this size.
        let (mx, my) = ((r.right - r.left) / side, (r.bottom - r.top) / side);
        let to = D2D_RECT_F { left: r.left - mx, top: r.top - my, right: r.right + mx, bottom: r.bottom + my };
        // SAFETY: a bitmap of this device.
        unsafe { ctx.DrawBitmap(made, Some(&to), 1.0, D2D1_INTERPOLATION_MODE_LINEAR, None, None) };
        true
    }

    /// Makes those that are due, and lets those go that nobody asked for lately. Not between `BeginDraw` and
    /// `EndDraw`.
    pub(crate) fn make(&self, ctx: &ID2D1DeviceContext, frame: u64) {
        let mut all = self.exact.borrow_mut();
        all.retain(|_, k| k.seen + 240 > frame);
        for (key, stamp) in all.iter_mut().filter(|k| k.1.due && k.1.made.is_none()) {
            let [x, y, w, h] = key.1.map(f32::from_bits);
            stamp.made = made(ctx, &stamp.from, [x, y, w, h], ((x + w).ceil(), (y + h).ceil())).ok();
        }
        let mut all = self.big.borrow_mut();
        all.retain(|_, k| k.seen + 240 > frame);
        for (key, big) in all.iter_mut().filter(|k| k.1.made.is_none()) {
            let side = key.1 as f32;
            big.made = made(ctx, &big.from, [1.0, 1.0, side, side], (side + 2.0, side + 2.0)).ok();
        }
    }
}

/// `picture` at `x`, `y`, `w` by `h` pixels, on a clear bitmap of `room` pixels.
fn made(ctx: &ID2D1DeviceContext, picture: &ID2D1Bitmap1, [x, y, w, h]: [f32; 4], room: (f32, f32)) -> Result<ID2D1Bitmap1> {
    let size = D2D_SIZE_U { width: room.0.max(1.0) as u32, height: room.1.max(1.0) as u32 };
    // SAFETY: a drawing of its own, balanced here, into our own bitmap; the target comes back.
    unsafe {
        let (mut dx, mut dy) = (0.0, 0.0);
        ctx.GetDpi(&mut dx, &mut dy);
        let props = D2D1_BITMAP_PROPERTIES1 {
            pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED },
            dpiX: dx,
            dpiY: dy,
            bitmapOptions: D2D1_BITMAP_OPTIONS_TARGET,
            ..Default::default()
        };
        let stamp = ctx.CreateBitmap(size, None, 0, &props)?;
        let s = dx / 96.0;
        let to = D2D_RECT_F { left: x / s, top: y / s, right: (x + w) / s, bottom: (y + h) / s };
        let before = ctx.GetTarget().ok();
        ctx.SetTarget(&stamp);
        ctx.BeginDraw();
        ctx.Clear(None);
        ctx.DrawBitmap(picture, Some(&to), 1.0, D2D1_INTERPOLATION_MODE_HIGH_QUALITY_CUBIC, None, None);
        let ended = ctx.EndDraw(None, None);
        ctx.SetTarget(before.as_ref());
        ended.map(|()| stamp)
    }
}

#[cfg(test)]
mod tests {
    use crate::Ui;
    use render::Device;
    use render::glass::geometry::Rect;

    /// What is kept looks as what the filter draws, at a place between pixels too. It is rounded to 8 bits once
    /// more on the way: two steps of 255 at most, in a picture half clear all over.
    #[test]
    fn a_kept_icon_looks_as_a_drawn_one() {
        let mut ui = Ui::new(&Device::new().unwrap(), (96, 96), 1.0, true).unwrap();
        let pixels: Vec<u8> = (0..128 * 128u32).flat_map(|i| [(i % 251) as u8 / 2, (i / 128) as u8 / 2, ((i / 7) % 120) as u8, 128]).collect();
        let icon = ui.paint.picture(128, 128, &pixels).unwrap();
        let at = Rect::new(20.3, 17.6, 45.4, 45.4);
        let mut frame = |small: bool| {
            ui.advance(0.01);
            ui.begin();
            ui.paint.plate(ui.board.bounds(), 0.0, [0.3, 0.5, 0.7, 1.0]);
            if small { ui.paint.small_image(at, &icon) } else { ui.paint.image(at, &icon, 1.0) }
            ui.end().unwrap();
            ui.board.read().unwrap()
        };
        let drawn = frame(false);
        // Asked for twice, it is made before the third frame.
        frame(true);
        frame(true);
        let kept = frame(true);
        assert!(ui.paint.holds_stamp());
        assert!(drawn.iter().zip(&kept).all(|(a, b)| a.abs_diff(*b) <= 2));
    }
}

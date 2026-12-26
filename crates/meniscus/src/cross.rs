//! The crosshair of a screenshot. It turns the colours behind it around, as that of Minecraft does, so it stands out
//! on anything. It is a pointer of Windows itself, so it is never behind the hand.

use std::cell::RefCell;
use windows::Win32::Graphics::Gdi::{CreateBitmap, DeleteObject};
use windows::Win32::UI::WindowsAndMessaging::{CreateIconIndirect, HCURSOR, ICONINFO};

/// What becomes of the screen under one pixel.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Dot {
    Clear,
    Black,
    Turned,
}

/// Its pixels, row by row, and how many there are in one.
fn dots(scale: f32) -> (Vec<Dot>, usize) {
    let px = |v: f32| (v * scale).round().max(1.0) as usize;
    let (thick, edge, arm) = (px(2.0), px(1.0), px(10.0));
    // Windows wants whole words in a row.
    let side = (2 * (arm + edge) + thick).next_multiple_of(16);
    let from = side / 2 - thick / 2;
    // A plus of this thickness and reach.
    let on = |x: usize, y: usize, out: usize| {
        let thin = |v: usize| v + out >= from && v < from + thick + out;
        let long = |v: usize| v + arm + out >= from && v < from + thick + arm + out;
        thin(x) && long(y) || thin(y) && long(x)
    };
    let all = (0..side * side).map(|i| {
        let (x, y) = (i % side, i / side);
        // What is half bright turns into itself: a thin dark edge keeps it apart there.
        if on(x, y, 0) { Dot::Turned } else if on(x, y, edge) { Dot::Black } else { Dot::Clear }
    });
    (all.collect(), side)
}

fn made(scale: f32) -> Option<HCURSOR> {
    let (dots, side) = dots(scale);
    // One picture says what stays of the screen, the one below it what is turned around.
    let mut bits = vec![0u8; side / 8 * side * 2];
    for (i, dot) in dots.iter().enumerate() {
        let (at, bit) = (i / 8, 0x80 >> (i % 8));
        if *dot != Dot::Black {
            bits[at] |= bit;
        }
        if *dot == Dot::Turned {
            bits[side / 8 * side + at] |= bit;
        }
    }
    let middle = (side / 2) as u32;
    // SAFETY: a bitmap over our own bits, as many as its size says, freed once the pointer has its copy.
    unsafe {
        let mask = CreateBitmap(side as i32, 2 * side as i32, 1, 1, Some(bits.as_ptr().cast()));
        let made = CreateIconIndirect(&ICONINFO { fIcon: false.into(), xHotspot: middle, yHotspot: middle, hbmMask: mask, ..Default::default() }).ok();
        let _ = DeleteObject(mask.into());
        made.map(|i| HCURSOR(i.0))
    }
}

/// The crosshair for a screen of this scale. There are as many as there are scales, kept as long as we run.
pub fn hair(scale: f32) -> Option<HCURSOR> {
    thread_local! {
        static MADE: RefCell<Vec<(u32, HCURSOR)>> = const { RefCell::new(Vec::new()) };
    }
    MADE.with_borrow_mut(|all| {
        if let Some(kept) = all.iter().find(|m| m.0 == scale.to_bits()) {
            return Some(kept.1);
        }
        let new = made(scale)?;
        all.push((scale.to_bits(), new));
        Some(new)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::Graphics::Gdi::*;
    use windows::Win32::UI::WindowsAndMessaging::{DI_NORMAL, DrawIconEx, HICON};

    /// As Windows draws it, on every grey there is.
    #[test]
    fn it_stands_out_on_anything() {
        for scale in [1.0, 1.25, 1.5, 2.0] {
            let (dots, side) = dots(scale);
            let hair = hair(scale).unwrap();
            for grey in 0..=255u8 {
                let mut px = vec![0u8; side * side * 4];
                // SAFETY: a picture of our own that is read before it goes.
                unsafe {
                    let dc = CreateCompatibleDC(None);
                    let info = BITMAPINFO { bmiHeader: BITMAPINFOHEADER { biSize: size_of::<BITMAPINFOHEADER>() as u32, biWidth: side as i32, biHeight: -(side as i32), biPlanes: 1, biBitCount: 32, ..Default::default() }, ..Default::default() };
                    let mut bits = std::ptr::null_mut();
                    let dib = CreateDIBSection(None, &info, DIB_RGB_COLORS, &mut bits, None, 0).unwrap();
                    let was = SelectObject(dc, dib.into());
                    std::ptr::write_bytes(bits.cast::<u8>(), grey, px.len());
                    DrawIconEx(dc, 0, 0, HICON(hair.0), side as i32, side as i32, 0, None, DI_NORMAL).unwrap();
                    let _ = GdiFlush();
                    std::ptr::copy_nonoverlapping(bits.cast::<u8>(), px.as_mut_ptr(), px.len());
                    SelectObject(dc, was);
                    let _ = DeleteObject(dib.into());
                    let _ = DeleteDC(dc);
                }
                let seen: Vec<u8> = px.chunks_exact(4).map(|p| p[1]).collect();
                for (dot, v) in dots.iter().zip(&seen) {
                    assert_eq!(*v, match dot { Dot::Clear => grey, Dot::Black => 0, Dot::Turned => 255 - grey }, "{dot:?} on {grey} at {scale}");
                }
                assert!(seen.iter().map(|v| v.abs_diff(grey)).max().unwrap() > 80, "lost on {grey}");
            }
        }
    }
}

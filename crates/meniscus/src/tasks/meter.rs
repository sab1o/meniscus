//! The processor as a small bar in the tray, where the user wants it.

use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Gdi::{BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CreateBitmap, CreateDIBSection, DIB_RGB_COLORS, DeleteObject};
use windows::Win32::UI::Shell::{NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NIM_MODIFY, NOTIFYICONDATAW, Shell_NotifyIconW};
use windows::Win32::UI::WindowsAndMessaging::{CreateIconIndirect, DestroyIcon, GetSystemMetrics, HICON, ICONINFO, SM_CXSMICON, WM_APP};

/// What the tray sends the window.
pub const MESSAGE: u32 = WM_APP + 2;

/// A well with a bar that stands as high as the processor is busy. Premultiplied BGRA.
fn pixels(side: usize, percent: f32, ink: [u8; 3]) -> Vec<u8> {
    let mut out = vec![0; side * side * 4];
    let (from, to) = (side / 4, side - side / 4);
    let high = ((side - 2) as f32 * percent.clamp(0.0, 100.0) / 100.0).round() as usize;
    for y in 1..side - 1 {
        for x in from..to {
            let lit = y >= side - 1 - high.max(1);
            let a: u32 = if lit { 255 } else { 70 };
            let p = &mut out[(y * side + x) * 4..][..4];
            for c in 0..3 {
                p[c] = (u32::from(ink[2 - c]) * a / 255) as u8;
            }
            p[3] = a as u8;
        }
    }
    out
}

fn icon(percent: f32, ink: [u8; 3]) -> Option<HICON> {
    // SAFETY: bitmaps of our own, sized as told and freed once the icon has its copy.
    unsafe {
        let side = GetSystemMetrics(SM_CXSMICON).max(16);
        let info = BITMAPINFO { bmiHeader: BITMAPINFOHEADER { biSize: size_of::<BITMAPINFOHEADER>() as u32, biWidth: side, biHeight: -side, biPlanes: 1, biBitCount: 32, biCompression: BI_RGB.0, ..Default::default() }, ..Default::default() };
        let mut bits = std::ptr::null_mut();
        let colour = CreateDIBSection(None, &info, DIB_RGB_COLORS, &mut bits, None, 0).ok()?;
        let drawn = pixels(side as usize, percent, ink);
        std::ptr::copy_nonoverlapping(drawn.as_ptr(), bits.cast::<u8>(), drawn.len());
        let mask = CreateBitmap(side, side, 1, 1, None);
        let made = CreateIconIndirect(&ICONINFO { fIcon: true.into(), hbmColor: colour, hbmMask: mask, ..Default::default() }).ok();
        let _ = DeleteObject(colour.into());
        let _ = DeleteObject(mask.into());
        made
    }
}

/// The icon in the tray, as long as this lives.
pub struct Meter {
    window: HWND,
    shown: Option<HICON>,
}

impl Meter {
    pub fn new(window: HWND) -> Self {
        Self { window, shown: None }
    }

    fn data(&self) -> NOTIFYICONDATAW {
        NOTIFYICONDATAW { cbSize: size_of::<NOTIFYICONDATAW>() as u32, hWnd: self.window, uID: 1, ..Default::default() }
    }

    pub fn show(&mut self, percent: f32, tip: &str, ink: [u8; 3]) {
        let Some(new) = icon(percent, ink) else { return };
        let mut d = self.data();
        d.uFlags = NIF_ICON | NIF_MESSAGE | NIF_TIP;
        (d.uCallbackMessage, d.hIcon) = (MESSAGE, new);
        for (to, c) in d.szTip.iter_mut().zip(tip.encode_utf16().take(127)) {
            *to = c;
        }
        // SAFETY: a sized struct; the old icon is ours and no longer shown.
        unsafe {
            let _ = Shell_NotifyIconW(if self.shown.is_some() { NIM_MODIFY } else { NIM_ADD }, &d);
            if let Some(old) = self.shown.replace(new) {
                let _ = DestroyIcon(old);
            }
        }
    }
}

impl Drop for Meter {
    fn drop(&mut self) {
        if let Some(old) = self.shown.take() {
            // SAFETY: our own icon, taken from the tray first.
            unsafe {
                let _ = Shell_NotifyIconW(NIM_DELETE, &self.data());
                let _ = DestroyIcon(old);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_bar_stands_as_high_as_the_figure() {
        let lit = |v| pixels(16, v, [255, 255, 255]).chunks(4).filter(|p| p[3] == 255).count();
        assert_eq!((lit(100.0), lit(50.0)), (14 * 8, 7 * 8));
        assert!(lit(0.0) > 0 && lit(0.0) < lit(50.0));
    }
}

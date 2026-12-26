//! A click handed to the program an icon belongs to, and an icon as a picture.

use crate::tray::{Event, Icon};
use shelldata::Image;
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::UI::WindowsAndMessaging::*;

/// Tells the icon's window what was done with it at this point of the screen.
pub fn forward(icon: &Icon, event: Event, x: i32, y: i32) {
    if icon.callback == 0 {
        return;
    }
    let to = HWND(icon.hwnd as _);
    // SAFETY: posts and queries with numbers only; a window that is gone fails them.
    unsafe {
        if matches!(event, Event::LeftUp | Event::RightUp) {
            // Its menu or window may come up in front of ours.
            let mut pid = 0;
            GetWindowThreadProcessId(to, Some(&mut pid));
            if pid != 0 {
                let _ = AllowSetForegroundWindow(pid);
            }
        }
        for (wparam, lparam) in icon.messages(event, x, y) {
            let _ = PostMessageW(Some(to), icon.callback, WPARAM(wparam), LPARAM(lparam));
        }
    }
}

/// A square picture GDI can draw into, 4 bytes for each pixel, all zero at first.
struct Canvas {
    dc: HDC,
    bitmap: HBITMAP,
    before: HGDIOBJ,
    bits: *const u8,
    len: usize,
}

impl Canvas {
    fn new(px: i32) -> Option<Self> {
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: px,
                biHeight: -px,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let len = usize::try_from(px).ok()?.checked_pow(2)?.checked_mul(4)?;
        let mut bits = std::ptr::null_mut();
        // SAFETY: the header describes what is asked for; what was made is freed in `drop`, or here if the rest fails.
        unsafe {
            let dc = CreateCompatibleDC(None);
            if dc.is_invalid() {
                return None;
            }
            let Ok(bitmap) = CreateDIBSection(None, &info, DIB_RGB_COLORS, &mut bits, None, 0) else {
                let _ = DeleteDC(dc);
                return None;
            };
            let before = SelectObject(dc, bitmap.into());
            Some(Self { dc, bitmap, before, bits: bits.cast(), len })
        }
    }

    fn draw(&self, icon: HICON, px: i32, how: DI_FLAGS) -> Option<Vec<u8>> {
        // SAFETY: the bitmap has `len` bytes and lives as long as `self`; GDI is done with it after the flush.
        unsafe {
            DrawIconEx(self.dc, 0, 0, icon, px, px, 0, None, how).ok()?;
            let _ = GdiFlush();
            (!self.bits.is_null()).then(|| std::slice::from_raw_parts(self.bits, self.len).to_vec())
        }
    }
}

impl Drop for Canvas {
    fn drop(&mut self) {
        // SAFETY: all three are ours, and used by nobody after this.
        unsafe {
            SelectObject(self.dc, self.before);
            let _ = DeleteObject(self.bitmap.into());
            let _ = DeleteDC(self.dc);
        }
    }
}

/// The icon drawn this large. It stays with whom it belongs to.
pub fn icon_image(hicon: isize, px: i32) -> Option<Image> {
    if hicon == 0 || px < 1 {
        return None;
    }
    let icon = HICON(hicon as _);
    let mut bgra = Canvas::new(px)?.draw(icon, px, DI_NORMAL)?;
    if bgra.chunks_exact(4).any(|p| p[3] != 0) {
        divide(&mut bgra);
    } else {
        // An icon without alpha: its mask is black where it covers.
        let mask = Canvas::new(px)?.draw(icon, px, DI_MASK)?;
        for (p, m) in bgra.chunks_exact_mut(4).zip(mask.chunks_exact(4)) {
            p[3] = if m[..3] == [0; 3] { 255 } else { 0 };
        }
    }
    Some(Image { width: px as u32, height: px as u32, bgra })
}

/// Takes the alpha out of the colours, into which GDI multiplied it.
fn divide(bgra: &mut [u8]) {
    for p in bgra.chunks_exact_mut(4) {
        let a = p[3] as u32;
        if a != 0 && a != 255 {
            for c in &mut p[..3] {
                *c = ((*c as u32 * 255 + a / 2) / a).min(255) as u8;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::System::Threading::{GR_GDIOBJECTS, GetCurrentProcess, GetGuiResources};

    /// An icon of 16 by 16 of one colour (BGRA), or of 24 bits if it has no alpha, with this mask.
    fn made(colour: [u8; 4], alpha: bool, mask: [u8; 32]) -> HICON {
        // SAFETY: bitmaps made and freed here; the icon has its own copies.
        unsafe {
            let head = BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: 16,
                biHeight: -16,
                biPlanes: 1,
                biBitCount: if alpha { 32 } else { 24 },
                ..Default::default()
            };
            let mut bits = std::ptr::null_mut();
            let info = BITMAPINFO { bmiHeader: head, ..Default::default() };
            let colours = CreateDIBSection(None, &info, DIB_RGB_COLORS, &mut bits, None, 0).unwrap();
            let size = if alpha { 4 } else { 3 };
            let all = std::slice::from_raw_parts_mut(bits.cast::<u8>(), 16 * 16 * size);
            all.chunks_exact_mut(size).for_each(|p| p.copy_from_slice(&colour[..size]));
            let covers = CreateBitmap(16, 16, 1, 1, Some(mask.as_ptr().cast()));
            let icon = CreateIconIndirect(&ICONINFO { fIcon: true.into(), xHotspot: 0, yHotspot: 0, hbmMask: covers, hbmColor: colours }).unwrap();
            let _ = DeleteObject(colours.into());
            let _ = DeleteObject(covers.into());
            icon
        }
    }

    #[test]
    fn nothing_gives_no_picture() {
        assert!(icon_image(0, 16).is_none() && icon_image(1, 0).is_none() && icon_image(1, -4).is_none());
    }

    #[test]
    fn half_clear_red_stays_a_bright_red() {
        let icon = made([0, 0, 255, 128], true, [0; 32]);
        let i = icon_image(icon.0 as isize, 16).unwrap();
        assert_eq!((i.width, i.height, i.bgra.len()), (16, 16, 1024));
        for p in i.bgra.chunks_exact(4) {
            assert!(p[0] == 0 && p[1] == 0 && p[2] >= 253 && p[3].abs_diff(128) <= 1, "{p:?}");
        }
        // SAFETY: ours.
        unsafe { DestroyIcon(icon) }.unwrap();
    }

    #[test]
    fn an_old_icon_covers_where_its_mask_is_black() {
        // The left half of every row is covered.
        let mask = std::array::from_fn(|i| if i % 2 == 0 { 0 } else { 0xFF });
        let icon = made([10, 200, 30, 0], false, mask);
        let i = icon_image(icon.0 as isize, 16).unwrap();
        for (n, p) in i.bgra.chunks_exact(4).enumerate() {
            if n % 16 < 8 {
                assert_eq!(p, [10, 200, 30, 255]);
            } else {
                assert_eq!(p[3], 0);
            }
        }
        assert_eq!(icon_image(icon.0 as isize, 40).unwrap().bgra.len(), 40 * 40 * 4);
        // SAFETY: ours.
        unsafe { DestroyIcon(icon) }.unwrap();
    }

    #[test]
    fn nothing_of_gdi_is_left_behind() {
        let icon = made([1, 2, 3, 0], false, [0; 32]);
        // SAFETY: a count of this process.
        let count = || unsafe { GetGuiResources(GetCurrentProcess(), GR_GDIOBJECTS) };
        icon_image(icon.0 as isize, 32).unwrap();
        let before = count();
        for _ in 0..500 {
            icon_image(icon.0 as isize, 32).unwrap();
            // A handle that is no icon.
            icon_image(icon.0 as isize ^ 0x7FFF_0000, 32);
        }
        // The other tests hold a few at the same time.
        assert!(count() < before + 100, "{before} then {}", count());
        // SAFETY: ours.
        unsafe { DestroyIcon(icon) }.unwrap();
    }

    #[test]
    fn a_click_goes_to_the_window_of_the_icon() {
        // SAFETY: a window of this thread that only takes messages.
        unsafe {
            let own = CreateWindowExW(WINDOW_EX_STYLE(0), windows_core::w!("Static"), None, WINDOW_STYLE(0), 0, 0, 0, 0, Some(HWND_MESSAGE), None, None, None).unwrap();
            let mut icon = Icon {
                hwnd: own.0 as isize,
                uid: 5,
                guid: None,
                callback: WM_APP + 3,
                hicon: 0,
                tip: String::new(),
                hidden: false,
                shared: false,
                show_tip: false,
                version: 3,
                promoted: false,
            };
            forward(&icon, Event::RightDown, 1, 2);
            forward(&icon, Event::RightUp, 1, 2);
            icon.callback = 0;
            forward(&icon, Event::LeftUp, 1, 2);
            let mut got = Vec::new();
            let mut m = MSG::default();
            while PeekMessageW(&mut m, Some(own), 0, 0, PM_REMOVE).as_bool() {
                got.push((m.message, m.wParam.0, m.lParam.0));
            }
            assert_eq!(got, [0x204, 0x205, 0x7B].map(|l| (WM_APP + 3, 5, l)));
            DestroyWindow(own).unwrap();
        }
    }
}

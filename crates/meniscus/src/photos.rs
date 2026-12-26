//! Pictures of windows as they look now, taken on threads of their own. A window that draws itself
//! is asked to; for a minimised one the picture comes from Windows' compositor, which still has it.

use crate::icons_kept::Packed;
use shelldata::Image;
use std::collections::HashMap;
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};
use switcher::windows_list;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::Storage::Xps::{PRINT_WINDOW_FLAGS, PrintWindow};
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows_core::w;

/// The longer side of a picture, in pixels.
const LONG: f32 = 480.0;

pub enum Ready {
    Shot(isize, Image),
    Icon(String, Image),
}

pub type Mail = (u64, Ready);

fn tell(send: &Sender<Mail>, turn: u64, ready: Ready, to: isize, msg: u32) {
    if send.send((turn, ready)).is_ok() {
        // SAFETY: a post without pointers to our own window, which may be gone.
        let _ = unsafe { PostMessageW(Some(HWND(to as _)), msg, WPARAM(0), LPARAM(0)) };
    }
}

/// Photographs `hwnd`, then posts `msg` to `to`.
pub fn shoot(hwnd: isize, turn: u64, send: Sender<Mail>, to: isize, msg: u32) {
    std::thread::spawn(move || {
        if let Some(image) = photograph(HWND(hwnd as _)) {
            tell(&send, turn, Ready::Shot(hwnd, image), to, msg);
        }
    });
}

pub fn icon(e: &windows_list::Entry, send: Sender<Mail>, to: isize, msg: u32) {
    let (key, mut aumid, mut exe) = (e.key.clone(), e.aumid.clone(), e.exe.clone());
    if let Some(own) = crate::art::face(&key) {
        (aumid, exe) = (None, own.into());
    }
    std::thread::spawn(move || {
        // SAFETY: COM for this thread only, balanced below.
        let com = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }.is_ok();
        if let Some(image) = windows_list::icon(aumid.as_deref(), &exe, 64) {
            tell(&send, 0, Ready::Icon(key, image), to, msg);
        }
        if com {
            // SAFETY: as above.
            unsafe { CoUninitialize() };
        }
    });
}

/// The box of a window without its unseen frame.
fn frame(h: HWND) -> RECT {
    let mut r = RECT::default();
    // SAFETY: queries into a sized local.
    unsafe {
        if DwmGetWindowAttribute(h, DWMWA_EXTENDED_FRAME_BOUNDS, (&raw mut r).cast(), size_of::<RECT>() as u32).is_err() {
            let _ = GetWindowRect(h, &mut r);
        }
    }
    r
}

/// Width over height, of the restored window when it is minimised.
pub fn aspect(h: HWND) -> f32 {
    // SAFETY: queries into sized locals.
    let r = unsafe {
        if IsIconic(h).as_bool() {
            let mut p = WINDOWPLACEMENT { length: size_of::<WINDOWPLACEMENT>() as u32, ..Default::default() };
            let _ = GetWindowPlacement(h, &mut p);
            if p.flags.0 & WPF_RESTORETOMAXIMIZED.0 != 0 {
                let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
                let _ = GetMonitorInfoW(MonitorFromRect(&p.rcNormalPosition, MONITOR_DEFAULTTONEAREST), &mut info);
                info.rcWork
            } else {
                p.rcNormalPosition
            }
        } else {
            frame(h)
        }
    };
    (r.right - r.left).max(1) as f32 / (r.bottom - r.top).max(1) as f32
}

/// How each window looked last, packed: half a megabyte each otherwise. Of a minimised one Windows often keeps
/// nothing but its icon.
static LAST: Mutex<Option<HashMap<isize, Arc<Packed>>>> = Mutex::new(None);

/// None for a window that does not answer or has nothing to show.
fn photograph(h: HWND) -> Option<Image> {
    // SAFETY: plain queries.
    let (small, hung) = unsafe { (IsIconic(h).as_bool(), IsHungAppWindow(h).as_bool()) };
    let key = h.0 as isize;
    if small && let Some(last) = LAST.lock().ok().and_then(|l| l.as_ref()?.get(&key).cloned()) {
        return last.image();
    }
    let own = if small || hung { None } else { printed(h) };
    let image = own.or_else(|| composed(h)).filter(|i| !stand_in(i))?;
    // SAFETY: a plain query. One that is on its way down is half a picture.
    if !small && !unsafe { IsIconic(h) }.as_bool()
        && let Some(packed) = Packed::of(&image)
        && let Ok(mut last) = LAST.lock()
    {
        let last = last.get_or_insert_default();
        last.retain(|w, _| alive(*w));
        last.insert(key, Arc::new(packed));
    }
    Some(image)
}

/// Windows' own stand-in for a window it has no picture of: an icon on grey that darkens downwards.
fn stand_in(i: &Image) -> bool {
    let (w, h) = (i.width as usize, i.height as usize);
    let at = |x: usize, y: usize| i.bgra[(y * w + x) * 4..][..3].to_vec();
    if w < 40 || h < 40 {
        return false;
    }
    let rows: Vec<_> = (1..6).map(|n| at(4, h * n / 6)).collect();
    let grey = rows.iter().all(|p| p[0].abs_diff(p[1]) < 4 && p[1].abs_diff(p[2]) < 4);
    let even = (1..6).all(|n| at(4, h * n / 6) == at(w - 5, h * n / 6));
    grey && even && rows.windows(2).all(|r| r[0][0] > r[1][0].saturating_add(6))
}

/// Keeps how a window looks now, for when it is minimised.
pub fn remember(hwnd: isize) {
    std::thread::spawn(move || drop(photograph(HWND(hwnd as _))));
}

pub fn alive(h: isize) -> bool {
    // SAFETY: a plain query.
    unsafe { IsWindow(Some(HWND(h as _))) }.as_bool()
}

fn class(h: HWND) -> String {
    let mut name = [0u16; 32];
    // SAFETY: fills a local buffer.
    let n = unsafe { GetClassNameW(h, &mut name) }.max(0) as usize;
    String::from_utf16_lossy(&name[..n])
}

/// The name in the dock of a window of our own.
pub fn own(h: HWND) -> Option<String> {
    class(h).strip_prefix("meniscus.").map(|c| format!("meniscus:{}", c.to_lowercase()))
}

/// Whether it is the ground everything stands on, or nothing.
pub fn desktop(h: isize) -> bool {
    h == 0 || matches!(class(HWND(h as _)).as_str(), "meniscus.Desktop" | "Progman" | "WorkerW")
}

/// Whether it is the layer our dock and its menus take keys with.
pub fn ours(h: isize) -> bool {
    class(HWND(h as _)) == "meniscus.Dock"
}

/// Asks the window itself.
fn printed(h: HWND) -> Option<Image> {
    let mut whole = RECT::default();
    // SAFETY: a query into a local.
    unsafe { GetWindowRect(h, &mut whole) }.ok()?;
    let seen = frame(h);
    let from = RECT { left: seen.left - whole.left, top: seen.top - whole.top, right: seen.right - whole.left, bottom: seen.bottom - whole.top };
    print(h, (whole.right - whole.left, whole.bottom - whole.top), from)
}

/// Asks the compositor, through a thumbnail on a window nobody sees.
fn composed(h: HWND) -> Option<Image> {
    // SAFETY: a hidden window and a thumbnail of this thread, both released here.
    unsafe {
        let instance = GetModuleHandleW(None).ok()?;
        let style = WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE;
        let host = CreateWindowExW(style, w!("STATIC"), w!(""), WS_POPUP, 0, 0, 8, 8, None, None, Some(instance.into()), None).ok()?;
        let on = TRUE;
        let hidden = DwmSetWindowAttribute(host, DWMWA_CLOAK, (&raw const on).cast(), 4).is_ok();
        let mut out = None;
        if hidden && let Ok(t) = DwmRegisterThumbnail(host, h) {
            if let Ok(size) = DwmQueryThumbnailSourceSize(t)
                // Of some minimised windows only their title bar is left.
                && size.cx > 0
                && size.cy > 60
            {
                let k = (LONG / size.cx.max(size.cy) as f32).min(1.0);
                let (w, h) = (((size.cx as f32 * k) as i32).max(1), ((size.cy as f32 * k) as i32).max(1));
                let _ = SetWindowPos(host, None, 0, 0, w, h, SWP_NOMOVE | SWP_NOACTIVATE | SWP_NOZORDER | SWP_SHOWWINDOW);
                let all = RECT { right: w, bottom: h, ..Default::default() };
                let how = DWM_THUMBNAIL_PROPERTIES {
                    dwFlags: DWM_TNP_RECTDESTINATION | DWM_TNP_VISIBLE | DWM_TNP_OPACITY,
                    rcDestination: all,
                    opacity: 255,
                    fVisible: TRUE,
                    ..Default::default()
                };
                if DwmUpdateThumbnailProperties(t, &how).is_ok() {
                    // The compositor shows it with its next frames.
                    for _ in 0..3 {
                        let _ = DwmFlush();
                    }
                    out = print(host, (w, h), all);
                }
            }
            let _ = DwmUnregisterThumbnail(t);
        }
        let _ = DestroyWindow(host);
        out
    }
}

/// `from` of a window of `whole` pixels, made small.
fn print(h: HWND, (w, t): (i32, i32), from: RECT) -> Option<Image> {
    const RENDERED: PRINT_WINDOW_FLAGS = PRINT_WINDOW_FLAGS(2);
    let (sw, sh) = (from.right - from.left, from.bottom - from.top);
    if w <= 0 || t <= 0 || sw <= 0 || sh <= 0 {
        return None;
    }
    let k = (LONG / sw.max(sh) as f32).min(1.0);
    let (ow, oh) = (((sw as f32 * k) as i32).max(1), ((sh as f32 * k) as i32).max(1));
    // SAFETY: GDI objects made, used and released here; the bits are read while their section lives.
    unsafe {
        let screen = GetDC(None);
        let (large, small) = (CreateCompatibleDC(Some(screen)), CreateCompatibleDC(Some(screen)));
        let picture = CreateCompatibleBitmap(screen, w, t);
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: ow,
                biHeight: -oh,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut bits = std::ptr::null_mut();
        let section = CreateDIBSection(Some(screen), &info, DIB_RGB_COLORS, &mut bits, None, 0).ok();
        let mut out = None;
        if let Some(section) = section {
            let (a, b) = (SelectObject(large, picture.into()), SelectObject(small, section.into()));
            if PrintWindow(h, large, RENDERED).as_bool() {
                SetStretchBltMode(small, HALFTONE);
                let _ = StretchBlt(small, 0, 0, ow, oh, Some(large), from.left, from.top, sw, sh, SRCCOPY);
                let _ = GdiFlush();
                let mut bgra = std::slice::from_raw_parts(bits.cast::<u8>(), (ow * oh * 4) as usize).to_vec();
                bgra.chunks_exact_mut(4).for_each(|p| p[3] = 255);
                // Some windows draw nothing when asked: their icon says more than a black box.
                let first = [bgra[0], bgra[1], bgra[2]];
                let blank = bgra.chunks_exact(4).step_by(97).all(|p| p[..3].iter().zip(first).all(|(a, b)| a.abs_diff(b) < 5));
                out = (!blank).then_some(Image { width: ow as u32, height: oh as u32, bgra });
            }
            SelectObject(large, a);
            SelectObject(small, b);
            let _ = DeleteObject(section.into());
        }
        let _ = DeleteObject(picture.into());
        let _ = DeleteDC(large);
        let _ = DeleteDC(small);
        ReleaseDC(None, screen);
        out
    }
}

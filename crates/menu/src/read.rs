//! A menu of Windows, read item by item.

use crate::model::{Entry, Kind, words};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows_core::PWSTR;

/// Characters of an item's text, with the zero at its end.
const TEXT: usize = 512;
/// The longest side of a picture beside an item.
const PICTURE: i32 = 256;

/// One entry for each item, in the menu's order: callers count them. `verb` names a command by its number.
pub fn entries(menu: HMENU, verb: impl Fn(u32) -> String) -> Vec<Entry> {
    // SAFETY: a query; a dead handle gives -1.
    let n = unsafe { GetMenuItemCount(Some(menu)) }.max(0) as u32;
    (0..n).map(|at| entry(menu, at, &verb)).collect()
}

fn entry(menu: HMENU, at: u32, verb: impl Fn(u32) -> String) -> Entry {
    let gap = Entry { kind: Kind::Separator, ..Default::default() };
    let mut text = [0u16; TEXT];
    let mut item = MENUITEMINFOW {
        cbSize: size_of::<MENUITEMINFOW>() as u32,
        fMask: MIIM_FTYPE | MIIM_STATE | MIIM_ID | MIIM_SUBMENU | MIIM_STRING | MIIM_BITMAP,
        dwTypeData: PWSTR(text.as_mut_ptr()),
        cch: TEXT as u32,
        ..Default::default()
    };
    // SAFETY: the text goes into `text`, whose length is told.
    if unsafe { GetMenuItemInfoW(menu, at, true, &mut item) }.is_err() || item.fType.contains(MFT_SEPARATOR) {
        return gap;
    }
    // What an extension draws itself has no text; the length then means nothing.
    let long = if item.fType.contains(MFT_OWNERDRAW) { 0 } else { (item.cch as usize).min(TEXT - 1) };
    let (label, shortcut) = words(&String::from_utf16_lossy(&text[..long]));
    let sub = !item.hSubMenu.is_invalid();
    Entry {
        id: if sub { 0 } else { item.wID },
        label,
        shortcut,
        verb: verb(item.wID),
        kind: if sub { Kind::Submenu } else { Kind::Command },
        // Both bits: greyed, and disabled without looking so.
        enabled: (item.fState & MFS_DISABLED).0 == 0,
        checked: item.fState.contains(MFS_CHECKED),
        submenu: item.hSubMenu.0 as isize,
        bitmap: picture(item.hbmpItem),
    }
}

/// The pixels of an item's picture, which stays the extension's.
fn picture(bitmap: HBITMAP) -> Option<(u32, u32, Vec<u8>)> {
    // These are no bitmaps but Windows' own marks: -1 "I draw it", the others close, minimise and so on.
    if (-1..=11).contains(&(bitmap.0 as isize)) {
        return None;
    }
    let mut about = BITMAP::default();
    // SAFETY: writes at most the size it is told; a handle that is no bitmap gives 0.
    if unsafe { GetObjectW(bitmap.into(), size_of::<BITMAP>() as i32, Some((&raw mut about).cast())) } == 0 {
        return None;
    }
    let (w, h) = (about.bmWidth, about.bmHeight);
    if !(1..=PICTURE).contains(&w) || !(1..=PICTURE).contains(&h) {
        return None;
    }
    let mut info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: w,
            biHeight: -h,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };
    let mut pixels = vec![0u8; w as usize * h as usize * 4];
    // SAFETY: `pixels` has room for `h` rows of 32 bits; the screen's DC is given back.
    let rows = unsafe {
        let dc = GetDC(None);
        let rows = GetDIBits(dc, bitmap, 0, h as u32, Some(pixels.as_mut_ptr().cast()), &mut info, DIB_RGB_COLORS);
        ReleaseDC(None, dc);
        rows
    };
    if rows != h {
        return None;
    }
    if about.bmBitsPixel < 32 || pixels.chunks_exact(4).all(|p| p[3] == 0) {
        pixels.chunks_exact_mut(4).for_each(|p| p[3] = 255);
    }
    Some((w as u32, h as u32, pixels))
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows_core::w;

    #[test]
    fn a_menu_is_read_in_its_order() {
        // SAFETY: menus made and destroyed here; the submenu goes with the first.
        unsafe {
            let (menu, sub) = (CreatePopupMenu().unwrap(), CreatePopupMenu().unwrap());
            AppendMenuW(sub, MF_STRING, 21, w!("One")).unwrap();
            AppendMenuW(sub, MF_STRING, 22, w!("Two")).unwrap();
            AppendMenuW(menu, MF_STRING, 1, w!("&Open\tEnter")).unwrap();
            AppendMenuW(menu, MF_SEPARATOR, 0, None).unwrap();
            AppendMenuW(menu, MF_STRING | MF_GRAYED, 2, w!("Grey")).unwrap();
            AppendMenuW(menu, MF_STRING | MF_CHECKED, 3, w!("Ticked")).unwrap();
            AppendMenuW(menu, MF_POPUP, sub.0 as usize, w!("More")).unwrap();
            AppendMenuW(menu, MF_OWNERDRAW, 4, w!("drawn")).unwrap();

            let all = entries(menu, |id| format!("v{id}"));
            let row = |id, label: &str| Entry { id, label: label.into(), verb: format!("v{id}"), enabled: true, ..Default::default() };
            assert_eq!(all[0], Entry { shortcut: "Enter".into(), ..row(1, "Open") });
            assert_eq!(all[1], Entry { kind: Kind::Separator, ..Default::default() });
            assert_eq!(all[2], Entry { enabled: false, ..row(2, "Grey") });
            assert_eq!(all[3], Entry { checked: true, ..row(3, "Ticked") });
            assert_eq!((all[4].id, all[4].kind, all[4].submenu, all[4].label.as_str()), (0, Kind::Submenu, sub.0 as isize, "More"));
            assert_eq!(all[5], row(4, ""));
            assert_eq!(all.len(), 6);

            let inner = entries(HMENU(all[4].submenu as _), |_| String::new());
            assert_eq!(inner.iter().map(|e| (e.id, e.label.as_str())).collect::<Vec<_>>(), [(21, "One"), (22, "Two")]);
            DestroyMenu(menu).unwrap();
            assert!(entries(menu, |_| String::new()).is_empty());
        }
    }

    fn made(side: i32, bits: u16, fill: u8) -> HBITMAP {
        let header = BITMAPINFOHEADER { biSize: size_of::<BITMAPINFOHEADER>() as u32, biWidth: side, biHeight: -side, biPlanes: 1, biBitCount: bits, ..Default::default() };
        let mut to = std::ptr::null_mut();
        // SAFETY: the bitmap has as many bytes as its header says, rows filled up to 4.
        unsafe {
            let b = CreateDIBSection(None, &BITMAPINFO { bmiHeader: header, ..Default::default() }, DIB_RGB_COLORS, &mut to, None, 0).unwrap();
            let row = (side as usize * bits as usize).div_ceil(32) * 4;
            std::slice::from_raw_parts_mut(to.cast::<u8>(), row * side as usize).fill(fill);
            b
        }
    }

    #[test]
    fn a_picture_without_alpha_is_opaque() {
        for (bits, fill, want) in [(24, 90, [90, 90, 90, 255]), (32, 100, [100; 4]), (32, 0, [0, 0, 0, 255])] {
            let b = made(5, bits, fill);
            let (w, h, pixels) = picture(b).unwrap();
            assert_eq!((w, h, pixels.len()), (5, 5, 100));
            assert!(pixels.chunks_exact(4).all(|p| p == want), "{bits} bits");
            // SAFETY: ours.
            unsafe { DeleteObject(b.into()) }.unwrap();
        }
    }

    #[test]
    fn marks_and_large_ones_are_no_pictures() {
        for mark in [-1isize, 0, 5, 11] {
            assert!(picture(HBITMAP(mark as _)).is_none());
        }
        let b = made(300, 32, 9);
        assert!(picture(b).is_none());
        // SAFETY: ours.
        unsafe { DeleteObject(b.into()) }.unwrap();
    }
}

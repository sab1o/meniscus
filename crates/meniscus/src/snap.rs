//! Layout previews and window placement share normalized, non-overlapping zones.
use ui::{Rect, Ui, id, point};
use windows::Win32::{Foundation::{HWND, RECT}, Graphics::{Dwm::*, Gdi::*}, UI::WindowsAndMessaging::*};

pub fn zones(layout: usize, split: u32) -> Vec<Rect> {
    let fraction = 0.25 + split.min(100) as f32 / 200.0;
    let (cols, rows) = match layout { 0 => (2, 1), 1 => (3, 1), 2 => (2, 2), _ => (1, 2) };
    let mut result = Vec::new();
    for y in 0..rows {
        for x in 0..cols {
            let edge = |i: usize, count: usize| if count == 2 && i == 1 { fraction } else { i as f32 / count as f32 };
            let (l, t) = (edge(x, cols), edge(y, rows));
            result.push(Rect::new(l, t, edge(x + 1, cols) - l, edge(y + 1, rows) - t));
        }
    }
    result
}

fn fit(area: Rect, zone: Rect, gap: f32) -> Rect {
    let x = |f: f32| (area.x + (area.w - gap) * f).round();
    let y = |f: f32| (area.y + (area.h - gap) * f).round();
    Rect::new(x(zone.x) + gap, y(zone.y) + gap, x(zone.right()) - x(zone.x) - gap, y(zone.bottom()) - y(zone.y) - gap)
}

pub fn preview(ui: &Ui, r: Rect, split: u32) -> Option<crate::menu::Pick> {
    let mut pick = None;
    for layout in 0..4 {
        let at = point(r.x + 10.0 + 143.0 * (layout % 2) as f32, r.y + 62.0 + 96.0 * (layout / 2) as f32);
        let screen = Rect::new(at.x, at.y, 137.0, 90.0);
        ui.paint.plate(screen, 11.0, ui.ink.groove);
        for (n, zone) in zones(layout, split).into_iter().enumerate() {
            let area = fit(screen, zone, 4.0);
            let key = id(("snap", layout, n));
            let touch = ui.touch(key, area);
            let t = ui.spring(key, 5, f32::from(touch.hover), 0.18, 0.85);
            ui.paint.plate(area.grown(t), 7.0, ui::ink::mixed(ui.ink.hover, ui.ink.accent, t));
            if touch.clicked { pick = Some(crate::menu::Pick::Zone(layout, n)); }
        }
    }
    pick
}

/// Puts the window of an app into a zone. On a thread of its own: a window that fills the screen takes a moment to let go.
pub fn apply(path: &str, layout: usize, index: usize, c: &crate::config::Config) {
    let Some(zone) = zones(layout, c.split).get(index).copied() else { return };
    let window = crate::open::window(path);
    let gap = [0.0, 4.0, 8.0, 16.0][c.gutter.min(3)];
    if window != 0 {
        let _ = std::thread::Builder::new().name("snap".into()).stack_size(128 << 10).spawn(move || place(HWND(window as _), zone, gap));
    }
}

fn place(hwnd: HWND, zone: Rect, gap: f32) {
    // SAFETY: queries about a window into structs of our own, sized for the API; it is moved without waiting for it.
    unsafe {
        let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
        if !GetMonitorInfoW(MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST), &mut info).as_bool() { return; }
        let away = || IsZoomed(hwnd).as_bool() || IsIconic(hwnd).as_bool();
        if away() { let _ = ShowWindowAsync(hwnd, SW_RESTORE); }
        for _ in 0..40 {
            if !away() { break; }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        let RECT { left, top, right, bottom } = info.rcWork;
        let r = fit(Rect::new(left as f32, top as f32, (right - left) as f32, (bottom - top) as f32), zone, gap);
        if r.w < 1.0 || r.h < 1.0 { return; }
        // Most windows have an edge that nobody sees: it goes beyond the zone.
        let (mut whole, mut seen) = (RECT::default(), RECT::default());
        let known = GetWindowRect(hwnd, &mut whole).is_ok() && DwmGetWindowAttribute(hwnd, DWMWA_EXTENDED_FRAME_BOUNDS, (&raw mut seen).cast(), size_of::<RECT>() as u32).is_ok();
        let hidden = |d: i32| if known { d.clamp(0, 32) } else { 0 };
        let (l, t) = (hidden(seen.left - whole.left), hidden(seen.top - whole.top));
        let (w, h) = (l + hidden(whole.right - seen.right), t + hidden(whole.bottom - seen.bottom));
        let _ = SetWindowPos(hwnd, None, r.x as i32 - l, r.y as i32 - t, r.w as i32 + w, r.h as i32 + h, SWP_NOZORDER | SWP_ASYNCWINDOWPOS);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn layouts_respect_work_area_and_gap() {
        let work = Rect::new(-1920.0, -270.0, 1840.0, 1080.0);
        for layout in 0..4 {
            for split in [0, 50, 100] {
                let areas: Vec<_> = zones(layout, split).into_iter().map(|z| fit(work, z, 8.0)).collect();
                for (i, a) in areas.iter().enumerate() {
                    assert!(a.x >= work.x + 8.0 && a.y >= work.y + 8.0 && a.right() <= work.right() - 8.0 && a.bottom() <= work.bottom() - 8.0);
                    for b in &areas[i+1..] { assert!(a.right() + 8.0 <= b.x || a.bottom() + 8.0 <= b.y); }
                }
            }
        }
    }
}

//! Virtual desktops strip for Win+Tab and the switch pill shown on Win+Ctrl+Left/Right.
//! Uses `switcher::vdesk` only on Windows builds whose undocumented vtable is known; otherwise
//! fails quietly without crashing the dock or switcher.

use crate::field::Field;
use std::collections::HashMap;
use switcher::vdesk::{self, Vd};
use ui::ink::{WHITE, black, faded, white};
use ui::{Icon, Point, Rect, Side, Ui, Weight, id, point};
use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::Graphics::Direct2D::ID2D1Bitmap1;
use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromWindow};
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize};
use windows::Win32::UI::Input::KeyboardAndMouse::{INPUT, INPUT_0, INPUT_KEYBOARD, KEYBD_EVENT_FLAGS, KEYBDINPUT, KEYEVENTF_KEYUP, SendInput, VIRTUAL_KEY, VK_CONTROL, VK_D, VK_F4, VK_LEFT, VK_LWIN, VK_RIGHT};
use windows::Win32::UI::WindowsAndMessaging::{GetWindowRect, IsIconic};

pub const STRIP_COMPACT: f32 = 38.0;
pub const STRIP_FULL: f32 = 104.0;
const CARD_W: f32 = 128.0;
const CARD_H: f32 = 68.0;
const CARD_GAP: f32 = 10.0;
const PLUS_W: f32 = 46.0;
const NAME_H: f32 = 22.0;

#[derive(Clone, Debug, PartialEq)]
pub struct DeskInfo {
    pub id: String,
    pub name: String,
    pub current: bool,
    /// Normalized window rectangles `[x, y, w, h]` in `0.0..=1.0` for the miniature plate preview.
    pub windows: Vec<[f32; 4]>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct StripLayout {
    pub height: f32,
    pub cards: Vec<Rect>,
    pub plus: Rect,
    pub compact: bool,
}

#[derive(Clone, Debug)]
pub enum Cmd {
    Refresh,
    Switch(usize),
    Create,
    Close(usize),
    Move(isize, usize),
}

#[derive(Clone, Debug, PartialEq)]
pub enum StripAct {
    Switch(usize),
    Create,
    Close(usize),
    StartRename(usize),
}

pub fn supported() -> bool {
    vdesk::supported()
}

pub fn writable() -> bool {
    std::env::var_os("MENISCUS_DESKS").is_none_or(|v| v != "0") && supported()
}

/// Computes the strip geometry at the top of the Win+Tab pane.
/// With one desktop (or none), the strip is only a quiet "+".
pub fn layout_strip(room: Rect, count: usize) -> StripLayout {
    if count <= 1 {
        let plus = Rect::new(room.right() - 36.0, room.y + 4.0, 28.0, 28.0);
        return StripLayout { height: STRIP_COMPACT, cards: Vec::new(), plus, compact: true };
    }
    let gap = CARD_GAP;
    let max_w = (room.w - PLUS_W - gap - 24.0).max(60.0);
    let card_w = ((max_w - gap * (count.saturating_sub(1) as f32)) / count as f32).clamp(64.0, CARD_W);
    let total = card_w * count as f32 + gap * count as f32 + PLUS_W;
    let start_x = room.center().x - total / 2.0;
    let y = room.y + 6.0;
    let mut cards = Vec::with_capacity(count);
    for i in 0..count {
        cards.push(Rect::new(start_x + (card_w + gap) * i as f32, y, card_w, CARD_H + NAME_H));
    }
    let plus = Rect::new(start_x + (card_w + gap) * count as f32, y, PLUS_W, CARD_H);
    StripLayout { height: STRIP_FULL, cards, plus, compact: false }
}

pub fn thumb_rect(card: Rect) -> Rect {
    Rect::new(card.x, card.y, card.w, (card.h - NAME_H).max(20.0))
}

pub fn name_rect(card: Rect) -> Rect {
    Rect::new(card.x + 2.0, card.bottom() - NAME_H + 2.0, (card.w - 4.0).max(8.0), NAME_H - 2.0)
}

pub fn close_rect(card: Rect) -> Rect {
    let t = thumb_rect(card);
    Rect::around(point(t.right() - 12.0, t.y + 12.0), 20.0, 20.0)
}

pub fn hit_card(cards: &[Rect], p: Point) -> Option<usize> {
    cards.iter().position(|r| p.x >= r.x && p.x < r.right() && p.y >= r.y && p.y < r.bottom())
}

/// Normalizes a window rectangle into `[x, y, w, h]` inside `0.0..=1.0` relative to its monitor.
pub fn normalize_window(win: [i32; 4], mon: [i32; 4]) -> Option<[f32; 4]> {
    let mw = (mon[2] - mon[0]) as f32;
    let mh = (mon[3] - mon[1]) as f32;
    if mw <= 1.0 || mh <= 1.0 {
        return None;
    }
    let l = ((win[0] - mon[0]) as f32 / mw).clamp(0.0, 1.0);
    let t = ((win[1] - mon[1]) as f32 / mh).clamp(0.0, 1.0);
    let r = ((win[2] - mon[0]) as f32 / mw).clamp(0.0, 1.0);
    let b = ((win[3] - mon[1]) as f32 / mh).clamp(0.0, 1.0);
    let (w, h) = (r - l, b - t);
    (w > 0.03 && h > 0.03).then_some([l, t, w, h])
}

pub fn resolve_name(id: &str, raw: &str, custom: &[(String, String)], index: usize) -> String {
    if let Some((_, name)) = custom.iter().find(|(k, _)| k.eq_ignore_ascii_case(id))
        && !name.trim().is_empty()
    {
        return name.trim().to_string();
    }
    if raw.trim().is_empty() { format!("Desktop {}", index + 1) } else { raw.to_string() }
}

/// Fallback keyboard shortcut when the undocumented desktop service rejects a call.
#[allow(dead_code)]
pub fn send_shortcut(vk: VIRTUAL_KEY) {
    let key = |w_vk, flags| INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: w_vk, dwFlags: flags, ..Default::default() } },
    };
    let up = KEYEVENTF_KEYUP;
    let down = KEYBD_EVENT_FLAGS(0);
    let seq = [key(VK_CONTROL, down), key(VK_LWIN, down), key(vk, down), key(vk, up), key(VK_LWIN, up), key(VK_CONTROL, up)];
    // SAFETY: complete static keyboard input sequence.
    unsafe {
        let _ = SendInput(&seq, size_of::<INPUT>() as i32);
    }
}

fn read_with(vd: &Vd, custom: &[(String, String)], me: isize) -> Option<Vec<DeskInfo>> {
    let desks = vd.desktops().ok()?;
    let cur_id = vd.current_id().ok();
    let mut per_desk: HashMap<String, Vec<[f32; 4]>> = HashMap::new();
    let snap = switcher::windows_list::snapshot(HWND(me as _));
    for e in snap {
        // SAFETY: queries on windows that may disappear between snapshot and query.
        unsafe {
            if IsIconic(e.hwnd).as_bool() {
                continue;
            }
            let Some(gid) = vd.window_desktop(e.hwnd) else { continue };
            let mut wr = RECT::default();
            let mut mi = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
            if GetWindowRect(e.hwnd, &mut wr).is_ok() && GetMonitorInfoW(MonitorFromWindow(e.hwnd, MONITOR_DEFAULTTONEAREST), &mut mi).as_bool() {
                let m = mi.rcMonitor;
                if let Some(norm) = normalize_window([wr.left, wr.top, wr.right, wr.bottom], [m.left, m.top, m.right, m.bottom]) {
                    per_desk.entry(vdesk::guid_string(gid)).or_default().push(norm);
                }
            }
        }
    }
    Some(
        desks
            .into_iter()
            .enumerate()
            .map(|(i, d)| {
                let id = vdesk::guid_string(d.id);
                let name = resolve_name(&id, &d.name, custom, i);
                let current = cur_id == Some(d.id);
                let windows = per_desk.remove(&id).unwrap_or_default();
                DeskInfo { id, name, current, windows }
            })
            .collect(),
    )
}

/// Safely reads all desktops on a caller-owned thread. Returns `None` on unknown builds or errors.
pub fn read_all(custom: &[(String, String)], me: isize) -> Option<Vec<DeskInfo>> {
    if !supported() {
        return None;
    }
    // SAFETY: balanced COM init for this worker call.
    let com = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }.is_ok();
    let out = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| Vd::connect().ok().and_then(|vd| read_with(&vd, custom, me)))).ok().flatten();
    if com {
        // SAFETY: paired with CoInitializeEx above.
        unsafe { CoUninitialize() };
    }
    out
}

/// Reads the current desktop's display name for the switch pill. Never panics.
pub fn read_current_name(custom: &[(String, String)]) -> Option<String> {
    let desks = read_all(custom, 0)?;
    desks.into_iter().find(|d| d.current).map(|d| d.name)
}

/// Executes a desktop command safely; falls back to Windows' own key combo only on explicit action failure.
pub fn run_cmd(cmd: Cmd, custom: &[(String, String)], me: isize) -> Option<Vec<DeskInfo>> {
    if !supported() {
        return None;
    }
    let can_write = writable();
    // SAFETY: balanced COM init for this worker call.
    let com = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }.is_ok();
    let out = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let vd = Vd::connect().ok()?;
        match cmd {
            Cmd::Refresh => {}
            Cmd::Switch(i) if can_write => {
                let desks = vd.desktops().ok()?;
                let cur = vd.current_index(&desks).unwrap_or(0);
                if let Some(d) = desks.get(i)
                    && vd.switch(d).is_err()
                {
                    let step = if i > cur { VK_RIGHT } else { VK_LEFT };
                    for _ in 0..i.abs_diff(cur) {
                        send_shortcut(step);
                    }
                }
            }
            Cmd::Create if can_write => {
                if vd.create().is_err() {
                    send_shortcut(VK_D);
                }
            }
            Cmd::Close(i) if can_write => {
                let desks = vd.desktops().ok()?;
                if desks.len() > 1 && i < desks.len() {
                    let cur = vd.current_index(&desks).unwrap_or(0);
                    let fallback = if i == cur { if i > 0 { i - 1 } else { 1 } } else { cur };
                    if vd.remove(&desks[i], &desks[fallback]).is_err() && i == cur {
                        send_shortcut(VK_F4);
                    }
                }
            }
            Cmd::Move(hwnd, i) if can_write => {
                if let Ok(desks) = vd.desktops()
                    && let Some(d) = desks.get(i)
                {
                    let _ = vd.move_window(HWND(hwnd as _), d);
                }
            }
            _ => {}
        }
        read_with(&vd, custom, me)
    }))
    .ok()
    .flatten();
    if com {
        // SAFETY: paired with CoInitializeEx above.
        unsafe { CoUninitialize() };
    }
    out
}

/// Draws the virtual desktop strip at the top of Win+Tab.
#[allow(clippy::too_many_arguments)]
pub fn draw_strip(
    ui: &Ui,
    lay: &StripLayout,
    desks: &[DeskInfo],
    wall: Option<&ID2D1Bitmap1>,
    dragging: bool,
    drag_over: Option<usize>,
    renaming: Option<&mut (usize, Field)>,
) -> Option<StripAct> {
    let mut act = None;
    let rename_idx = renaming.as_ref().map(|r| r.0);

    // Quiet "+" button.
    let plus_t = ui.touch(id("vdesk plus"), lay.plus);
    let plus_r = lay.plus.grown(plus_t.flex() * 1.5);
    let plus_round = if lay.compact { plus_r.h / 2.0 } else { 12.0 };
    let plus_fill = if lay.compact {
        faded(ui.ink.fill, 0.55 + 0.35 * plus_t.wash)
    } else {
        faded(ui.ink.fill, 0.75 + 0.25 * plus_t.wash)
    };
    ui.paint.plate(plus_r, plus_round, plus_fill);
    ui.paint.ring(plus_r, plus_round, 1.0, faded(if ui.white() { white(0.22) } else { black(0.14) }, 0.65 + 0.35 * plus_t.wash));
    ui.paint.icon(plus_r.center(), Icon::Add, if lay.compact { 14.0 } else { 18.0 }, faded(ui.ink.text, if lay.compact { 0.72 + 0.28 * plus_t.wash } else { 1.0 }), plus_t.t);
    ui.hint(&plus_t, "New desktop", lay.plus);
    if plus_t.clicked && !dragging {
        act = Some(StripAct::Create);
    }
    if lay.compact {
        return act;
    }

    let mut renaming = renaming;
    for (i, (desk, &card)) in desks.iter().zip(&lay.cards).enumerate() {
        let thumb = thumb_rect(card);
        let name_r = name_rect(card);
        let shut = close_rect(card);
        let key = id(("vdesk", i, &desk.id));
        let over_card = ui.over(card);
        let over_shut = desks.len() > 1 && ui.over(shut);
        let over_name = ui.over(name_r);
        let drop_target = dragging && drag_over == Some(i);
        let t = ui.touch(key, thumb);

        // Wallpaper miniature clipped to rounded card.
        let r_round = 11.0;
        let grown = thumb.grown(if drop_target { 3.0 } else { t.flex() * 1.2 });
        ui.paint.rounded(grown, r_round, 1.0, || {
            if let Some(w) = wall {
                ui.paint.image(grown, w, if desk.current { 0.96 } else { 0.72 });
            } else {
                ui.paint.plate(grown, r_round, if ui.dark() { [0.18, 0.22, 0.30, 0.92] } else { [0.68, 0.75, 0.84, 0.92] });
            }
            // Subtle dim scrim so light window plates read cleanly in both themes.
            ui.paint.plate(grown, r_round, black(if desk.current { 0.10 } else { 0.24 }));
            // Window places as light plates (no live capture).
            let inner = grown.grown(-5.0);
            for &[nx, ny, nw, nh] in &desk.windows {
                let pr = Rect::new(inner.x + inner.w * nx, inner.y + inner.h * ny, (inner.w * nw).max(6.0), (inner.h * nh).max(5.0));
                let fill = if desk.current { white(0.72) } else { white(0.46) };
                ui.paint.plate(pr, 3.0, fill);
                ui.paint.ring(pr, 3.0, 0.7, white(if desk.current { 0.92 } else { 0.55 }));
            }
        });
        // Current desktop stands out with a bold double rim (crisp white inner + accent outer).
        if desk.current || drop_target {
            ui.paint.ring(grown.grown(1.5), r_round + 1.5, 3.0, if drop_target { ui.ink.accent } else { white(0.95) });
            ui.paint.ring(grown.grown(-0.5), r_round - 0.5, 1.5, ui.ink.accent);
        } else {
            let ring_ink = if t.hover { white(0.6) } else { white(0.24) };
            ui.paint.ring(grown, r_round, 1.0, ring_ink);
        }

        // Close X on hover when more than one desktop exists.
        let near = ui.spring(key, 1, if over_card && desks.len() > 1 && !dragging { 1.0 } else { 0.0 }, 0.18, 1.0);
        if near > 0.02 {
            ui.paint.disc(shut.center(), 9.5 * (0.75 + 0.25 * near), faded(if over_shut { ui.ink.red } else { black(0.6) }, near));
            ui.paint.icon(shut.center(), Icon::Close, 9.0, faded(WHITE, near), 0.0);
            if over_shut {
                ui.hint(&t, "Close desktop", shut);
            }
        }

        // Name label or inline rename field.
        if rename_idx == Some(i)
            && let Some((_, field)) = renaming.as_deref_mut()
        {
            let box_r = name_r.grown(-1.0);
            ui.paint.plate(box_r, 6.0, ui.ink.groove);
            ui.paint.ring(box_r, 6.0, 1.0, ui.ink.accent);
            let words = Rect::new(box_r.x + 5.0, box_r.y, (box_r.w - 10.0).max(4.0), box_r.h);
            field.mouse(ui, box_r, words, 11.5, Side::Middle);
            field.draw(ui, words, 11.5, Side::Middle, "Name");
        } else {
            let name_t = ui.touch(id(("vdesk name", i)), name_r);
            if name_t.hover && !dragging {
                ui.paint.plate(name_r, 6.0, faded(ui.ink.hover, 0.7));
            }
            let weight = if desk.current { Weight::Bold } else { Weight::Medium };
            let ink = if desk.current { ui.ink.text } else { ui.ink.second };
            ui.paint.text(name_r, &desk.name, 11.5, weight, Side::Middle, ink);
            if name_t.clicked && !dragging {
                act = Some(StripAct::StartRename(i));
            } else if t.clicked && !dragging {
                if over_shut {
                    act = Some(StripAct::Close(i));
                } else if !over_name {
                    act = Some(StripAct::Switch(i));
                }
            }
        }
    }
    act
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strip_with_one_desktop_is_only_a_quiet_plus() {
        let room = Rect::new(20.0, 20.0, 900.0, 400.0);
        let one = layout_strip(room, 1);
        assert!(one.compact);
        assert!(one.cards.is_empty());
        assert_eq!(one.height, STRIP_COMPACT);
        assert!(one.plus.right() <= room.right());
    }

    #[test]
    fn strip_with_many_desktops_fits_inside_room_without_overlap() {
        let room = Rect::new(20.0, 20.0, 900.0, 400.0);
        for n in [2, 3, 5, 10] {
            let lay = layout_strip(room, n);
            assert!(!lay.compact);
            assert_eq!(lay.cards.len(), n);
            assert_eq!(lay.height, STRIP_FULL);
            for (i, c) in lay.cards.iter().enumerate() {
                assert!(c.x >= room.x - 0.5 && c.right() <= lay.plus.x + 0.5, "n={n} i={i}: {c:?}");
                if i > 0 {
                    assert!(c.x >= lay.cards[i - 1].right() - 0.5);
                }
            }
            assert!(lay.plus.right() <= room.right() + 0.5);
            assert_eq!(hit_card(&lay.cards, lay.cards[n - 1].center()), Some(n - 1));
        }
    }

    #[test]
    fn window_rects_normalize_and_reject_tiny_or_empty_monitors() {
        assert_eq!(normalize_window([0, 0, 960, 1080], [0, 0, 1920, 1080]), Some([0.0, 0.0, 0.5, 1.0]));
        assert_eq!(normalize_window([1920, 0, 2880, 540], [1920, 0, 3840, 1080]), Some([0.0, 0.0, 0.5, 0.5]));
        assert_eq!(normalize_window([0, 0, 10, 10], [0, 0, 1920, 1080]), None);
        assert_eq!(normalize_window([0, 0, 100, 100], [0, 0, 0, 0]), None);
    }

    #[test]
    fn custom_names_override_windows_names() {
        let custom = vec![("id-1".into(), "Work".into())];
        assert_eq!(resolve_name("id-1", "Desktop 1", &custom, 0), "Work");
        assert_eq!(resolve_name("id-2", "", &custom, 1), "Desktop 2");
        assert_eq!(resolve_name("id-2", "Gaming", &custom, 1), "Gaming");
    }
}

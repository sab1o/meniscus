//! The small panel of "Run new task", which grows out of the button that asked for it.

use super::*;
use crate::runline::{History, quoted};

pub struct Panel {
    field: Field,
    admin: bool,
    history: History,
    /// How many lines back the field shows, and what was typed before going back.
    back: usize,
    typed: String,
    from: Rect,
    pub open: bool,
}

impl Page {
    pub fn run_panel(&mut self, history: History, from: Rect) {
        let last = history.lines.first().cloned().unwrap_or_default();
        let mut field = Field::default();
        // The last one stands there, chosen: typing replaces it, Enter runs it again.
        field.say(&last);
        field.typed('\u{1}');
        self.panel = Some(Panel { field, admin: false, back: usize::from(!last.is_empty()), typed: String::new(), history, from, open: true });
        self.popup.close();
        self.asks = false;
        ui::sheet::anew(&self.ui, id("run"));
    }

    pub fn running(&self) -> bool {
        self.panel.as_ref().is_some_and(|p| p.open)
    }

    /// What Browse found.
    pub fn picked(&mut self, path: &str) {
        if let Some(p) = &mut self.panel {
            p.field.say(&quoted(path));
        }
    }

    pub(super) fn panel_typed(&mut self, c: char) {
        if let Some(p) = &mut self.panel {
            p.field.typed(c);
        }
    }

    pub(super) fn panel_key(&mut self, k: VIRTUAL_KEY, ctrl: bool, shift: bool) {
        let Some(p) = &mut self.panel else { return };
        match k {
            VK_ESCAPE => p.open = false,
            VK_RETURN => self.run_now(),
            VK_UP | VK_DOWN => {
                let to = p.history.back(p.back, k == VK_UP);
                if to != p.back {
                    if p.back == 0 {
                        p.typed = p.field.words();
                    }
                    p.back = to;
                    let line = if to == 0 { p.typed.clone() } else { p.history.lines[to - 1].clone() };
                    p.field.say(&line);
                }
            }
            _ => {
                p.field.key(k, ctrl, shift);
            }
        }
    }

    fn run_now(&mut self) {
        let Some(p) = &mut self.panel else { return };
        let line = p.field.words().trim().to_string();
        if line.is_empty() {
            return;
        }
        p.open = false;
        p.history.add(&line);
        self.act.push(Do::Ran(line, p.admin, p.history.lines.clone()));
    }

    pub(super) fn draw_run(&mut self, b: Rect) {
        let Some(p) = &mut self.panel else { return };
        let ui = &self.ui;
        let full = Rect::around(point(b.w / 2.0, b.h / 2.0), 460.0_f32.min(b.w - 40.0), 208.0);
        let Some(s) = ui::sheet::sheet(ui, id("run"), p.from, full, 30.0, p.open, Some((b, 0.0))) else {
            self.panel = None;
            return;
        };
        let (mut done, mut browse) = (None, false);
        s.show(ui, |c| {
            ui.paint.text(Rect::new(c.x + 24.0, c.y + 18.0, c.w - 48.0, 22.0), "Run new task", 17.0, Weight::Bold, Side::Left, ui.ink.text);
            p.field.well(ui, Rect::new(c.x + 16.0, c.y + 52.0, c.w - 32.0, 42.0), 15.0, true, "A program, folder, file or address");
            ui.paint.text(Rect::new(c.x + 24.0, c.y + 104.0, 200.0, 34.0), "As administrator", 14.0, Weight::Regular, Side::Left, ui.ink.text);
            let middle = point(c.right() - 52.0, c.y + 121.0);
            if switch(ui, id("run-admin"), middle, p.admin, Rect::new(c.x + 16.0, c.y + 104.0, c.w - 32.0, 34.0)) {
                p.admin = !p.admin;
            }
            let low = c.bottom() - 56.0;
            browse = button(ui, id("run-browse"), Rect::new(c.x + 16.0, low, 110.0, 40.0), "Browse\u{2026}", false);
            if button(ui, id("run-no"), Rect::new(c.right() - 224.0, low, 100.0, 40.0), "Cancel", false) {
                done = Some(false);
            }
            if button(ui, id("run-yes"), Rect::new(c.right() - 116.0, low, 100.0, 40.0), "Run", true) {
                done = Some(true);
            }
        });
        let outside = ui.pointer.pressed && !ui.over(s.r) && s.words > 0.9;
        if !p.open {
            return;
        }
        if browse {
            self.act.push(Do::Browse);
        }
        match done {
            Some(true) => self.run_now(),
            Some(false) => p.open = false,
            None if outside => p.open = false,
            None => return,
        }
        self.ui.go_on(true);
    }
}

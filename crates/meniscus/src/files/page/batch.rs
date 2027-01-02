//! The glass sheet for renaming several items at once.

use super::*;
use crate::files::batch;

/// How high one name is in the list.
const LINE: f32 = 28.0;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Focus {
    Pattern,
    Start,
    Find,
    With,
}

pub struct Sheet {
    pub open: bool,
    from: Rect,
    items: Vec<(String, String, bool)>,
    existing: Vec<String>,
    mode: batch::Mode,
    focus: Focus,
    pattern: Field,
    start: Field,
    find: Field,
    with: Field,
    scroll: f32,
    since: u64,
    plans: Vec<batch::Plan>,
}

impl Sheet {
    pub fn new(from: Rect, items: Vec<(String, String, bool)>, existing: Vec<String>, frame: u64) -> Self {
        let mut s = Self {
            open: true,
            from,
            items,
            existing,
            mode: batch::Mode::Pattern,
            focus: Focus::Pattern,
            pattern: Field::new("Item ##", 4),
            start: Field::new("1", 1),
            find: Field::new("", 0),
            with: Field::new("", 0),
            scroll: 0.0,
            since: frame,
            plans: Vec::new(),
        };
        s.refresh();
        s
    }

    fn start_num(&self) -> u64 {
        self.start.words().trim().parse::<u64>().unwrap_or(1)
    }

    fn refresh(&mut self) {
        self.plans = batch::preview(
            &self.items,
            &self.existing,
            self.mode,
            &self.pattern.words(),
            self.start_num(),
            &self.find.words(),
            &self.with.words(),
        );
    }

    fn can_apply(&self) -> bool {
        !self.items.is_empty() && !batch::has_errors(&self.plans) && batch::has_changes(&self.plans)
    }

    fn pairs(&self) -> Vec<(String, String)> {
        self.plans
            .iter()
            .filter(|p| p.old_name != p.new_name)
            .map(|p| (p.old_path.clone(), p.new_name.clone()))
            .collect()
    }

    fn field_mut(&mut self) -> &mut Field {
        match self.focus {
            Focus::Pattern => &mut self.pattern,
            Focus::Start => &mut self.start,
            Focus::Find => &mut self.find,
            Focus::With => &mut self.with,
        }
    }

    pub fn typed(&mut self, c: char) {
        if self.focus == Focus::Start && !c.is_ascii_digit() && !c.is_control() {
            return;
        }
        self.field_mut().typed(c);
        self.refresh();
    }

    /// Returns `Some(pairs)` to commit, or `None` otherwise.
    pub fn key(&mut self, vk: windows::Win32::UI::Input::KeyboardAndMouse::VIRTUAL_KEY, ctrl: bool, shift: bool) -> Option<Vec<(String, String)>> {
        use windows::Win32::UI::Input::KeyboardAndMouse::*;
        match vk {
            VK_ESCAPE => {
                self.open = false;
                None
            }
            VK_RETURN => {
                if self.can_apply() {
                    self.open = false;
                    Some(self.pairs())
                } else {
                    None
                }
            }
            VK_TAB => {
                self.focus = match (self.mode, self.focus) {
                    (batch::Mode::Pattern, Focus::Pattern) => Focus::Start,
                    (batch::Mode::Pattern, _) => Focus::Pattern,
                    (batch::Mode::Replace, Focus::Find) => Focus::With,
                    (batch::Mode::Replace, _) => Focus::Find,
                };
                None
            }
            _ => {
                self.field_mut().key(vk, ctrl, shift);
                self.refresh();
                None
            }
        }
    }

    pub fn wheel(&mut self, by: f32) {
        let whole = self.plans.len() as f32 * LINE;
        self.scroll = (self.scroll - by * 2.0 * LINE).clamp(0.0, (whole - 8.0 * LINE).max(0.0));
    }

    pub fn draw(&mut self, ui: &Ui, region: Rect, frame: u64, gone: &mut bool) -> Option<Vec<(String, String)>> {
        let key = id("files-batch");
        let (pad, high) = (20.0, 40.0);
        let whole = self.plans.len() as f32 * LINE;
        let list_h = whole.clamp(LINE, 8.0 * LINE);
        let full = Rect::around(region.center(), 500.0_f32.min((region.w - 32.0).max(320.0)), pad + 36.0 + 46.0 + 20.0 + 40.0 + 16.0 + list_h + 16.0 + high + pad);
        let Some(s) = ui::sheet::sheet(ui, key, self.from, full, 34.0, self.open, Some((ui.board.bounds(), 0.0))) else {
            *gone = true;
            return None;
        };
        let (mut apply, mut cancel, mut changed_mode) = (false, false, None);
        let can = self.can_apply();
        let errors = self.plans.iter().filter(|p| p.error.is_some()).count();
        s.show(ui, |full| {
            let (x, inner) = (full.x + pad, full.w - 2.0 * pad);
            let mut y = full.y + pad;
            ui.paint.text(Rect::new(x + 4.0, y, inner, 24.0), &format!("Rename {} items", self.items.len()), 17.0, Weight::Bold, Side::Left, ui.ink.text);
            y += 36.0;
            let mode = usize::from(self.mode == batch::Mode::Replace);
            if let Some(next) = ui::controls::segmented(ui, key.with("mode"), Rect::new(x, y, inner, 36.0), &["Pattern", "Replace"], mode) {
                changed_mode = Some(if next == 0 { batch::Mode::Pattern } else { batch::Mode::Replace });
            }
            y += 46.0;
            let on = self.focus;
            let mut pressed = None;
            let mut ask = |f: &mut Field, x: f32, w: f32, me: Focus, name: &str, none: &str| {
                ui.paint.text(Rect::new(x + 16.0, y, w - 20.0, 18.0), name, 12.5, Weight::Medium, Side::Left, ui.ink.second);
                if f.well(ui, Rect::new(x, y + 20.0, w, 40.0), 15.0, on == me, none) {
                    pressed = Some(me);
                }
            };
            if self.mode == batch::Mode::Pattern {
                ask(&mut self.pattern, x, inner - 100.0, Focus::Pattern, "New name (# is the number)", "Trip ##");
                ask(&mut self.start, x + inner - 90.0, 90.0, Focus::Start, "Start at", "1");
            } else {
                let half = (inner - 10.0) / 2.0;
                ask(&mut self.find, x, half, Focus::Find, "Replace", "What to find");
                ask(&mut self.with, x + half + 10.0, half, Focus::With, "With", "Nothing");
            }
            self.focus = pressed.unwrap_or(on);
            y += 76.0;

            // What every name becomes.
            let list = Rect::new(x, y, inner, list_h);
            self.scroll = self.scroll.clamp(0.0, (whole - list_h).max(0.0));
            let off = ui.spring(key.with("scroll"), 0, self.scroll, 0.16, 1.0);
            ui.paint.dissolved(list, off, whole - list_h - off, || {
                let half = (inner - 60.0) / 2.0;
                for (i, p) in self.plans.iter().enumerate() {
                    let row = Rect::new(x + 16.0, y + i as f32 * LINE - off, half, LINE);
                    if row.bottom() < list.y || row.y > list.bottom() {
                        continue;
                    }
                    ui.paint.own(row, &p.old_name, 13.5, Weight::Regular, Side::Left, ui.ink.second);
                    ui.paint.icon(point(row.right() + 12.0, row.center().y), Icon::Right, 11.0, ui.ink.third, 0.0);
                    let new = Rect::new(row.right() + 26.0, row.y, half, LINE);
                    match p.error {
                        Some(why) => ui.paint.text(new, &format!("{} \u{b7} {why}", p.new_name), 13.5, Weight::Medium, Side::Left, ui.ink.warn),
                        None => ui.paint.own(new, &p.new_name, 13.5, Weight::Medium, Side::Left, if p.old_name == p.new_name { ui.ink.second } else { ui.ink.text }),
                    }
                }
            });
            ui::controls::scrolled(ui, list, whole, off);

            let low = full.bottom() - pad - high;
            if errors > 0 {
                let words = if errors == 1 { "1 name cannot be used".into() } else { format!("{errors} names cannot be used") };
                ui.paint.text(Rect::new(x + 4.0, low, inner - 214.0, high), &words, 13.5, Weight::Medium, Side::Left, ui.ink.warn);
            }
            cancel = ui::controls::button(ui, key.with("cancel"), Rect::new(x + inner - 208.0, low, 100.0, high), "Cancel", false);
            apply = ui::controls::button_if(ui, key.with("ok"), Rect::new(x + inner - 100.0, low, 100.0, high), "Rename", can);
        });

        if let Some(m) = changed_mode {
            self.mode = m;
            self.focus = if m == batch::Mode::Pattern { Focus::Pattern } else { Focus::Find };
            self.refresh();
        }
        let away = self.open && self.since != frame && (ui.pointer.pressed || ui.pointer.menu) && !ui.over(s.r) && s.words > 0.9;
        if cancel || away {
            self.open = false;
            return None;
        }
        if apply && can {
            self.open = false;
            return Some(self.pairs());
        }
        None
    }
}

impl Files {
    /// Opens the batch-rename sheet for all currently chosen items.
    pub(super) fn batch_rename(&mut self) {
        if self.path() == BIN || folder::gathered(&self.path()) || self.archive.is_some() || !self.changeable() {
            return;
        }
        let items: Vec<(String, String, bool)> = self
            .shown
            .iter()
            .map(|i| &self.rows[*i])
            .filter(|r| self.chosen.contains(r.path()) && r.ext() != "drive")
            .map(|r| (r.path().to_string(), r.name().to_string(), r.dir))
            .collect();
        if items.len() <= 1 {
            return self.name();
        }
        let existing: Vec<String> = self.rows.iter().map(|r| r.name().to_string()).collect();
        let mut from = Rect::default();
        for (idx, r_idx) in self.shown.iter().enumerate() {
            if self.chosen.contains(self.rows[*r_idx].path()) {
                let p = self.place(idx);
                if p.bottom() < 0.0 || p.y > self.ui.board.bounds().h {
                    continue;
                }
                if from.w == 0.0 {
                    from = p;
                } else {
                    let l = from.x.min(p.x);
                    let t = from.y.min(p.y);
                    from = Rect::new(l, t, from.right().max(p.right()) - l, from.bottom().max(p.bottom()) - t);
                }
            }
        }
        self.batch = Some(Sheet::new(from, items, existing, self.frame));
    }

    pub(super) fn draw_batch(&mut self) {
        let region = self.full_area();
        let Some(sheet) = &mut self.batch else { return };
        let mut gone = false;
        let commit = sheet.draw(&self.ui, region, self.frame, &mut gone);
        if gone {
            self.batch = None;
        }
        if let Some(pairs) = commit {
            fileops::run(File::RenameMany(pairs), Vec::new());
        }
    }
}

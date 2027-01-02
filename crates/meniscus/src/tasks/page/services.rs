//! The services of Windows as a list, with what can be done with the chosen one.

use super::*;
use crate::tasks::services::Verb;

const LINE: f32 = 48.0;
const PID: f32 = 60.0;
const START: f32 = 106.0;

impl Page {
    pub(super) fn found_services(&self) -> Vec<usize> {
        let words = self.search.words().trim().to_lowercase();
        let all = self.services.as_deref().unwrap_or_default();
        (0..all.len()).filter(|&i| words.is_empty() || all[i].title.to_lowercase().contains(&words) || all[i].name.to_lowercase().contains(&words) || all[i].pid.to_string() == words).collect()
    }

    pub(super) fn services_page(&mut self, r: Rect) {
        let list = Rect::new(r.x + 12.0, TOP - 12.0, r.w - 24.0, r.h - TOP + 4.0);
        self.room = list;
        let found = self.found_services();
        let chosen: Vec<bool> = found.iter().map(|&i| self.services.as_ref().map(|s| &s[i].name) == self.service_chosen.as_ref()).collect();
        self.seek_row(&chosen, LINE);
        let off = self.scrolled(list.h);
        let mut y = list.y - off;
        let mut menu = None;
        let right = list.right() - 12.0;
        // As wide as the longest of its words, which differ by language.
        let state_wide = ["Running", "Stopped", "Starting", "Stopping"].iter().map(|s| self.ui.paint.width(s, 13.0, Weight::Regular)).fold(0.0, f32::max).clamp(56.0, 130.0) + 27.0;
        let show_status = self.service_cols & 1 != 0;
        let show_pid = self.service_cols & 2 != 0;
        let show_start = self.service_cols & 4 != 0;
        let mut cx = right;
        let start_x = if show_start { cx -= START; cx } else { cx };
        let pid_x = if show_pid { cx -= PID; cx } else { cx };
        let state_x = if show_status { cx -= state_wide; cx } else { cx };
        let name_right = cx;
        for &i in &found {
            let at = Rect::new(list.x, y, list.w, LINE);
            y += LINE;
            if at.bottom() <= list.y || at.y >= list.bottom() {
                continue;
            }
            let Some(s) = self.services.as_ref().and_then(|a| a.get(i)) else { break };
            let ui = &self.ui;
            let seen = Rect::new(at.x, at.y.max(list.y), at.w, (at.bottom().min(list.bottom()) - at.y.max(list.y)).max(0.0));
            let t = ui.touch(id(("service", &s.name)), seen);
            if t.hover && (ui.pointer.pressed || ui.pointer.menu) {
                self.service_chosen = Some(s.name.clone());
                self.asks = false;
            }
            if t.hover && ui.pointer.menu {
                menu = ui.pointer.at.map(|p| (s.name.clone(), p));
            }
            ui.paint.plate(apart(at), 14.0, if self.service_chosen.as_ref() == Some(&s.name) { ui.ink.pick } else { faded(ui.ink.hover, t.wash) });
            let w = (name_right - at.x - 24.0).max(80.0);
            ui.paint.text(Rect::new(at.x + 12.0, at.y + 6.0, w, 20.0), &s.title, 14.0, Weight::Regular, Side::Left, ui.ink.text);
            let below = if s.about.is_empty() { s.name.clone() } else { format!("{}  \u{00b7}  {}", s.name, s.about) };
            ui.paint.text(Rect::new(at.x + 12.0, at.y + 26.0, w, 16.0), &below, 11.5, Weight::Regular, Side::Left, ui.ink.second);
            let cell = |x: f32, w: f32| Rect::new(x, at.y, w - 8.0, at.h);
            if show_status {
                let sc = cell(state_x, state_wide);
                let dot = if s.running() {
                    metric_color(Metric::Disk, ui.dark())
                } else if matches!(s.state, "Starting" | "Stopping" | "Changing") {
                    metric_color(Metric::Network, ui.dark())
                } else {
                    ui.ink.third
                };
                ui.paint.disc(point(sc.x + 4.0, sc.center().y), 3.5, dot);
                ui.paint.text(Rect::new(sc.x + 13.0, sc.y, sc.w - 13.0, sc.h), s.state, 13.0, Weight::Regular, Side::Left, if s.running() { ui.ink.text } else { ui.ink.third });
            }
            if show_pid {
                let pid = if s.pid == 0 { String::new() } else { s.pid.to_string() };
                ui.paint.text(cell(pid_x, PID), &pid, 13.0, Weight::Regular, Side::Right, ui.ink.second);
            }
            if show_start {
                ui.paint.text(cell(start_x + 8.0, START), s.start, 12.5, Weight::Regular, Side::Left, ui.ink.second);
            }
        }
        self.tall = y + off - list.y + 8.0;
        let ui = &self.ui;
        if found.is_empty() {
            if self.services.is_none() {
                placeholders(ui, list, LINE, 8, false);
            } else {
                ui.paint.text(Rect::new(list.x, list.y + 40.0, list.w, 24.0), "Nothing found", 15.0, Weight::Regular, Side::Middle, ui.ink.second);
            }
        }
        ui.paint.plate(Rect::new(r.x, 0.0, r.w, list.y), 0.0, ui.ink.page);
        self.edges(list, off);
        ui.paint.text(self.title_at(r), "Services", NAME, Weight::Bold, Side::Left, ui.ink.text);
        let head_band = Rect::new(list.x, list.y - 30.0, list.w, 30.0);
        let open_cols = (ui.over(head_band) && ui.pointer.menu).then_some(ui.pointer.at).flatten();
        ui.paint.text(Rect::new(list.x + 12.0, list.y - 28.0, 80.0, 24.0), "Name", 12.5, Weight::Bold, Side::Left, ui.ink.second);
        if show_status {
            ui.paint.text(Rect::new(state_x, list.y - 28.0, state_wide - 8.0, 24.0), "Status", 12.5, Weight::Bold, Side::Left, ui.ink.second);
        }
        if show_pid {
            ui.paint.text(Rect::new(pid_x, list.y - 28.0, PID - 8.0, 24.0), "PID", 12.5, Weight::Bold, Side::Right, ui.ink.second);
        }
        if show_start {
            ui.paint.text(Rect::new(start_x + 8.0, list.y - 28.0, START - 8.0, 24.0), "Starts", 12.5, Weight::Bold, Side::Left, ui.ink.second);
        }
        ui.paint.hairline(list.x + 8.0, list.right() - 8.0, list.y - 1.0, ui.ink.line);
        if let Some(at) = open_cols {
            self.ask_menu(menu::Of::ServiceColumns, at);
        } else if let Some((name, at)) = menu {
            self.ask_menu(menu::Of::Service(name), at);
        }
    }

    /// Start, or Stop and Restart, of the chosen one, left of the window's buttons. Gives how far left
    /// they reach.
    pub(super) fn service_buttons(&mut self, right: f32) -> f32 {
        let Some(s) = self.services.iter().flatten().find(|s| Some(&s.name) == self.service_chosen.as_ref()) else { return right };
        let (name, running) = (s.name.clone(), s.running());
        let mut x = right;
        let verbs: &[(Verb, &str)] = if running { &[(Verb::Restart, "Restart"), (Verb::Stop, "Stop")] } else { &[(Verb::Start, "Start")] };
        for &(verb, words) in verbs {
            let wide = (self.ui.paint.width(words, 15.0, Weight::Medium) + 36.0).max(80.0);
            x -= wide + 8.0;
            let at = Rect::new(x, 18.0, wide, 44.0);
            if ui::controls::glass(&self.ui, id(("service-do", words)), at, words, 1.0) {
                self.service(verb, name.clone(), at);
            }
        }
        x
    }
}

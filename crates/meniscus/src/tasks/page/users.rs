//! Who is signed in, what all of theirs takes, and their processes.

use super::*;
use crate::tasks::users::Verb;

const CARD: f32 = 60.0;

impl Page {
    pub(super) fn users_page(&mut self, r: Rect) {
        let page = Rect::new(r.x + 20.0, NAV + 36.0, r.w - 40.0, r.h - NAV - 36.0);
        self.room = page;
        let off = self.scrolled(page.h);
        let words = self.search.words();
        let sessions = self.sessions.take();
        let mut y = page.y - off;
        let (mut fold, mut asked) = (None, None);
        for s in sessions.iter().flatten() {
            let mut own: Vec<usize> = (0..self.all.len()).filter(|&i| self.all[i].session == s.id && procs::matches(&self.all[i], &words)).collect();
            let (cpu, mem) = own.iter().fold((0.0, 0), |a, &i| (a.0 + self.all[i].cpu, a.1 + self.all[i].mem));
            own.sort_by_key(|&i| std::cmp::Reverse(self.all[i].mem));
            let goal = if self.users_open.contains(&s.id) { 1.0 } else { 0.0 };
            let open = self.ui.spring(id(("user-open", s.id)), 0, goal, 0.3, 1.0).clamp(0.0, 1.0);
            let rows = if open > 0.002 { own.len() } else { 0 };
            // As much of them as has come out from under the name.
            let out = own.len() as f32 * ROW * open;
            let ui = &self.ui;
            ui::controls::tile(ui, Rect::new(page.x, y, page.w, CARD + out + 8.0 * open), 22.0, ui.ink.card, 1.0);
            let head = Rect::new(page.x, y, page.w, CARD);
            // The buttons first: a press on them is theirs.
            let mut x = head.right() - 12.0;
            for (verb, name, wide) in [(Verb::SignOut, "Sign out", 92.0), (Verb::Disconnect, "Disconnect", 108.0)] {
                x -= wide;
                let at = Rect::new(x, y + 13.0, wide - 8.0, 34.0);
                if button(ui, id(("session", s.id, name)), at, name, false) {
                    asked = Some((verb, s.id, s.name.clone(), at));
                }
            }
            let t = ui.touch(id(("user", s.id)), head);
            if t.clicked {
                fold = Some(s.id);
            }
            chevron_at(ui, point(head.x + 22.0, head.center().y), open, if t.hover { ui.ink.accent } else { ui.ink.second });
            let w = x - head.x - 52.0;
            ui.paint.text(Rect::new(head.x + 42.0, y + 10.0, w, 22.0), &s.name, 16.0, Weight::Bold, Side::Left, ui.ink.text);
            let sums = format!("{}  \u{00b7}  {} processes  \u{00b7}  CPU {}  \u{00b7}  {}", if s.active { "Here now" } else { "Away" }, own.len(), percent(cpu.min(100.0)), size(mem as f64));
            ui.paint.text(Rect::new(head.x + 42.0, y + 32.0, w, 18.0), &sums, 12.5, Weight::Regular, Side::Left, ui.ink.second);
            y += CARD;
            let under = Rect::new(page.x, y, page.w, out);
            let clip_top = under.y.max(page.y);
            let clip = Rect::new(under.x, clip_top, under.w, (under.bottom().min(page.bottom()) - clip_top).max(0.0));
            if clip.h > 0.0 {
                self.ui.paint.cut(clip);
                for (n, &i) in own.iter().take(rows).enumerate() {
                    let at = Rect::new(page.x, y + n as f32 * ROW, page.w, ROW);
                    if at.bottom() <= clip.y || at.y >= clip.bottom() {
                        continue;
                    }
                    let seen = open * ((at.bottom().min(clip.bottom()) - at.y) / at.h).clamp(0.0, 1.0);
                    let p = self.all[i].clone();
                    self.picture(p.known.icon(), procs::tile_for(&p.known.exe, &p.known.path), Rect::new(at.x + 42.0, at.center().y - 9.0, 18.0, 18.0), seen);
                    let ui = &self.ui;
                    ui.paint.text(Rect::new(at.x + 70.0, at.y, at.w - 300.0, at.h), p.known.name(), 13.5, Weight::Regular, Side::Left, faded(ui.ink.text, seen));
                    ui.paint.text(Rect::new(at.right() - 220.0, at.y, 80.0, at.h), &percent(p.cpu), 13.0, Weight::Regular, Side::Right, faded(ui.ink.second, seen));
                    ui.paint.text(Rect::new(at.right() - 130.0, at.y, 110.0, at.h), &size(p.mem as f64), 13.0, Weight::Regular, Side::Right, faded(ui.ink.second, seen));
                }
                self.ui.paint.whole();
            }
            y += out + 14.0 + 8.0 * open;
        }
        self.tall = y + off - page.y + 8.0;
        let ui = &self.ui;
        if sessions.is_none() {
            placeholders(ui, page, CARD, 2, true);
        }
        ui.paint.plate(Rect::new(r.x, 0.0, r.w, page.y), 0.0, ui.ink.page);
        self.edges(page, off);
        ui.paint.text(self.title_at(r), "Users", NAME, Weight::Bold, Side::Left, ui.ink.text);
        self.sessions = sessions;
        if let Some(id) = fold
            && !self.users_open.remove(&id)
        {
            self.users_open.insert(id);
        }
        if let Some((verb, id, name, from)) = asked {
            let (title, about, yes) = match verb {
                Verb::SignOut => (format!("Sign out {name}?"), "Their apps close. What is not saved is lost.", "Sign out"),
                Verb::Disconnect => (format!("Disconnect {name}?"), "Their apps stay open until they are back.", "Disconnect"),
            };
            self.ask(menu::Asked::Session(verb, id), from, title, about, yes);
        }
    }
}

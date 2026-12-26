//! The pane beside the files: the chosen one's picture or first lines, and what is known about it.

use super::*;

pub const WIDE: f32 = 312.0;
/// The files keep at least this much of the window.
const REST: f32 = 380.0;

/// What the pane shows.
#[derive(Default)]
pub struct Pane {
    /// Read for this one; empty for none.
    of: String,
    picture: Option<ID2D1Bitmap1>,
    words: Option<Vec<String>>,
    holds: Option<(u64, u64, u64, bool)>,
    facts: Vec<(&'static str, String)>,
    /// Asked for, and what came of it.
    sum: Option<Option<String>>,
    /// Which reading is the latest.
    turn: Arc<AtomicU64>,
    /// The one it is about, or what is said of several: still there while the pane goes away.
    row: Option<Row>,
    said: (String, String),
}

pub fn fits(c: &Config, w: f32) -> bool {
    c.pane && w >= SIDE + REST + WIDE
}

impl Files {
    /// How far it is open: the files make room by as much.
    pub(super) fn open_by(&self) -> f32 {
        self.ui.spring_now(id("files-pane"), 0).clamp(0.0, 1.0)
    }

    /// It is there while something is chosen. What stands under the pointer stays there until the
    /// button is up and the menus are closed.
    pub(super) fn pane_turns(&mut self) {
        let room = fits(&self.conf, self.ui.board.bounds().w);
        let busy = self.ui.pointer.down || self.hand.is_some() || self.band.is_some() || self.menu.shown() || self.extra.shown();
        let on = room && if busy { self.paned } else { !self.chosen.is_empty() && !self.asked_for };
        if on != self.paned {
            // What one looks at stays at its height while the others move around it.
            let (was, h) = (self.layout(), self.ui.board.bounds().h);
            self.paned = on;
            let (is, off, top, n) = (self.layout(), self.off(), self.top(), self.shown.len());
            let seen = |i: &usize| *i < n && { let r = was.place(*i); r.bottom() - off > top && r.y - off < h };
            let stays = self.cursor.filter(seen).or_else(|| (0..n).find(seen)).filter(|_| !self.fresh);
            // The file the page is on its way to, or that is selected in a folder that just opened: it is in sight
            // beside the pane as well.
            let goal = self.tabs[self.now].scroll;
            let on_way = |i: &usize| { let r = was.place(*i); r.bottom() - goal > top && r.y - goal < h };
            let aimed = self.cursor.filter(|i| *i < n && !seen(i) && on_way(i) || *i < n && self.fresh);
            self.slip = 0.0;
            if let Some(i) = stays {
                let s = &mut self.tabs[self.now].scroll;
                let most = (is.end(n) + 64.0 - h).max(0.0);
                let to = (*s + is.place(i).y - was.place(i).y).clamp(0.0, most);
                self.slip = to - *s;
                *s = to;
                self.ui.put(id("files-scroll"), 0, self.ui.spring_now(id("files-scroll"), 0) + self.slip);
            }
            if let Some(i) = aimed {
                self.reveal(i);
            }
        }
        self.ui.spring(id("files-pane"), 0, if on { 1.0 } else { 0.0 }, 0.3, 1.0);
    }

    pub(super) fn pane_got(&mut self, seen: Seen) {
        let pic = |i: shelldata::Image| self.ui.paint.picture(i.width, i.height, &i.to_premultiplied_bgra()).ok();
        match seen {
            Seen::Picture(i) => self.pane.picture = pic(i),
            Seen::Face(i) => self.pane.picture = i.and_then(pic),
            Seen::Words(w) => self.pane.words = Some(w),
            Seen::Holds(a, b, c, d) => self.pane.holds = Some((a, b, c, d)),
        }
    }

    pub(super) fn pane_turn(&self, turn: u64) -> bool {
        self.pane.turn.load(Relaxed) == turn
    }

    pub(super) fn pane_facts(&mut self, facts: Vec<(&'static str, String)>) {
        self.pane.facts = facts;
    }

    pub(super) fn pane_sum(&mut self, sum: String) {
        self.pane.sum = Some(Some(sum));
    }

    /// For the pictures: the folder `path`, with the pane.
    pub fn pane_film(&mut self, path: &str) {
        (self.conf.pane, self.conf.enter) = (true, false);
        self.go(path);
    }

    /// The long menu opened, gone back from and opened again: how high it was each time.
    pub fn more_film(&mut self, step: f32, keep: impl Fn(&mut Self, usize) -> Result<()>) -> Result<(f32, f32)> {
        use ::menu::model::{Entry, Kind};
        let run = |f: &mut Self, n: usize| (0..n).try_for_each(|_| f.frame(step).map(drop));
        self.ui.pointer = ui::touch::Pointer { at: Some(point(SIDE + 90.0, 200.0)), menu: true, ..Default::default() };
        run(self, 60)?;
        let entries = ["Open", "Scan with something", "Send to", "Create shortcut"].map(|n| Entry { label: n.into(), id: 1, enabled: true, kind: Kind::Command, ..Default::default() });
        self.more(self.asks, entries.to_vec());
        let mut high = [0.0; 2];
        for n in 0..2 {
            self.act(Pick::More);
            run(self, 5)?;
            keep(self, 2 * n)?;
            run(self, 80)?;
            keep(self, 2 * n + 1)?;
            high[n] = self.extra.rects().first().map_or(0.0, |r| r.h);
            self.extra.back();
            run(self, 60)?;
        }
        self.shut();
        self.ui.pointer = Default::default();
        run(self, 60)?;
        Ok((high[0], high[1]))
    }

    /// The bin's own page over made-up things: nothing, then one chosen, and what restoring all asks.
    pub fn bin_film(&mut self, step: f32, keep: impl Fn(&mut Self, &str) -> Result<()>) -> Result<()> {
        let run = |f: &mut Self, n: usize| (0..n).try_for_each(|_| f.frame(step).map(drop));
        let was = (self.tabs[self.now].path.clone(), std::mem::take(&mut self.rows));
        self.tabs[self.now].path = BIN.into();
        self.chosen.clear();
        run(self, 60)?;
        keep(self, "0")?;
        self.rows = (1..8).map(|n| Row { name: format!("Letter {n}.txt"), path: format!("C:\\nowhere\\{n}.txt"), dir: false, size: 900 * n, date: 0, ext: "txt".into() }).collect();
        self.arrange();
        run(self, 60)?;
        keep(self, "1")?;
        self.choose_only(2);
        run(self, 60)?;
        keep(self, "2")?;
        self.chosen.clear();
        self.act(Pick::AskAll);
        run(self, 80)?;
        keep(self, "3")?;
        self.act(Pick::Keep);
        self.alert = None;
        (self.tabs[self.now].path, self.rows) = was;
        self.arrange();
        run(self, 60)
    }

    /// Questions over the page, and cards of what takes a while.
    pub fn ask_film(&mut self, step: f32, keep: impl Fn(&mut Self, &str) -> Result<()>) -> Result<()> {
        use windows::Win32::UI::Input::KeyboardAndMouse::*;
        let run = |f: &mut Self, n: usize| (0..n).try_for_each(|_| f.frame(step).map(drop));
        self.sure("Delete \u{201c}Holiday.png\u{201d}?".into(), "It will be gone for good. You can\u{2019}t undo this.", "Delete", Pick::Keep);
        run(self, 5)?;
        keep(self, "0")?;
        run(self, 80)?;
        keep(self, "1")?;
        self.key(VK_ESCAPE.0, false);
        run(self, 60)?;
        self.clash(File::Put("C:\\Pictures".into(), false), vec!["a.png".into(), "b.png".into()], &["C:\\a.png".into()], false);
        run(self, 80)?;
        keep(self, "2")?;
        self.key(VK_ESCAPE.0, false);
        run(self, 60)?;
        self.tell("That did not work", "Could not extract this");
        run(self, 80)?;
        keep(self, "3")?;
        self.key(VK_RETURN.0, false);
        run(self, 60)?;
        let (one, two) = (Job::start("Copying 12 items".into(), &self.post), Job::start("Extracting A picture with a long name.7z".into(), &self.post));
        std::thread::sleep(std::time::Duration::from_millis(1700));
        one.0.set(1_300_000_000, 3_400_000_000);
        self.ready();
        run(self, 80)?;
        keep(self, "4")?;
        drop((one, two));
        self.ready();
        run(self, 80)
    }

    /// And without it, as a list.
    pub fn look_film(&mut self) {
        (self.conf.pane, self.grid, self.fresh) = (false, false, true);
        self.chosen.clear();
    }

    /// The one it is about: the only one chosen.
    fn paned_row(&self) -> Option<Row> {
        let path = self.chosen.iter().next().filter(|_| self.chosen.len() == 1)?;
        self.rows.iter().find(|r| r.path == *path).cloned()
    }

    pub(super) fn draw_pane(&mut self) {
        let key = id("files-pane");
        let seen = self.open_by();
        if seen < 0.004 {
            // Nothing is held on to while it is away.
            if !self.pane.of.is_empty() {
                let turn = self.pane.turn.clone();
                turn.fetch_add(1, Relaxed);
                self.pane = Pane { turn, ..Default::default() };
            }
            return;
        }
        if self.paned && !self.chosen.is_empty() {
            self.pane.row = self.paned_row();
            let all = self.rows.iter().filter(|r| self.chosen.contains(&r.path));
            self.pane.said = (format!("{} items", self.chosen.len()), folder::bytes(all.map(Row::bytes).sum()));
        }
        let (row, said) = (self.pane.row.clone(), self.pane.said.clone());
        let of = row.as_ref().map(|r| format!("{}|{}", r.path, r.date)).unwrap_or_default();
        if of != self.pane.of {
            let now = self.pane.turn.clone();
            let turn = now.fetch_add(1, Relaxed) + 1;
            self.pane = Pane { of, turn: now.clone(), row: row.clone(), said: said.clone(), ..Default::default() };
            self.ui.put(key, 1, 0.0);
            if let Some(row) = &row {
                look::beside(row.clone(), self.archive.is_none(), turn, now, self.post.clone());
            }
        }
        let small = row.as_ref().and_then(|r| self.faces.get(&folder::face(r)).and_then(|f| f.0.clone()));
        let foot = self.foot();
        let (ui, p) = (&self.ui, &mut self.pane);
        let b = ui.board.bounds();
        let r = Rect::new(b.right() - (WIDE + 14.0) * seen, TOP + 4.0, WIDE, (b.h - TOP - 18.0 - foot).max(80.0));
        let _ = ui.board.pane(&render::glass::board::Pane { opacity: seen, ..render::glass::board::Pane::new(r, 24.0, ui.tone()) });
        let (text, second) = (faded(ui.ink.text, seen), faded(ui.ink.second, seen));
        let inner = r.w - 32.0;
        let left = r.x + 16.0;
        let Some(row) = row else {
            let (head, note) = said;
            let c = r.center();
            ui.paint.text(Rect::around(point(c.x, c.y - 12.0), inner, 26.0), &head, 17.0, Weight::Bold, Side::Middle, text);
            ui.paint.text(Rect::around(point(c.x, c.y + 13.0), inner, 22.0), &note, 13.5, Weight::Regular, Side::Middle, second);
            return;
        };
        let mut copy = None;
        let mut open = false;
        ui.paint.clipped(r, || {
            // The picture. It takes no more than the words below leave.
            let high = (r.h - 330.0).clamp(90.0, 230.0);
            let frame = Rect::new(r.x + 12.0, r.y + 12.0, r.w - 24.0, high);
            let t = ui.touch(key.with("open"), frame);
            ui.paint.plate(frame, 16.0, faded(ui.ink.page, 0.5 * seen));
            if let Some(lines) = &p.words {
                ui.paint.rounded(frame, 16.0, seen, || {
                    for (n, words) in lines.iter().take((high / 15.0) as usize).enumerate() {
                        ui.paint.text(Rect::new(frame.x + 12.0, frame.y + 10.0 + 15.0 * n as f32, frame.w - 16.0, 15.0), words, 10.5, Weight::Regular, Side::Left, ui.ink.text);
                    }
                });
            } else if let Some(pic) = p.picture.as_ref().or(small.as_ref()) {
                // SAFETY: a plain query of our own bitmap.
                let size = unsafe { pic.GetPixelSize() };
                let (pw, ph) = (size.width.max(1) as f32, size.height.max(1) as f32);
                let photo = !row.dir && !look::plain(&row.ext) && folder::face(&row) == row.path;
                let most = if photo { (frame.w - 12.0, frame.h - 12.0) } else { (112.0_f32.min(high - 16.0), 112.0_f32.min(high - 16.0)) };
                let fit = (most.0 / pw).min(most.1 / ph).min(if photo { 4.0 / ui.board.scale } else { 9.0 });
                let at = Rect::around(frame.center(), pw * fit, ph * fit);
                let sharp = ui.spring_from(key.with(&p.of), 2, 0.0, if p.picture.is_some() { 1.0 } else { 0.0 }, 0.16, 1.0).clamp(0.0, 1.0);
                ui.paint.rounded(at, if photo { 11.0 } else { 0.0 }, seen, || {
                    if let Some(s) = small.as_ref().filter(|_| sharp < 1.0) {
                        ui.paint.image(at, s, 1.0);
                    }
                    ui.paint.image(at, pic, if p.picture.is_some() { sharp } else { 1.0 });
                });
            }
            ui.paint.plate(frame, 16.0, faded(ui.ink.hover, 0.5 * t.wash * seen));
            open = t.clicked;

            let mut y = frame.bottom() + 14.0;
            let tall = ui.paint.tall(inner, &row.name, 16.0, Weight::Bold).min(64.0);
            ui.paint.clipped(Rect::new(left, y, inner, tall), || {
                ui.paint.lines(Rect::new(left, y, inner, tall), &row.name, 16.0, Weight::Bold, text);
            });
            y += tall + 12.0;
            ui.paint.hairline(left, left + inner, y, faded(ui.ink.line, seen));
            y += 9.0;
            let holds = p.holds.map(|(files, folders, bytes, all)| {
                let s = |n: u64| if n == 1 { "" } else { "s" };
                let more = if all { "" } else { "More than " };
                [("Size", format!("{more}{}", folder::bytes(bytes))), ("Contains", format!("{files} file{}, {folders} folder{}", s(files), s(folders)))]
            });
            let own = if row.dir || row.ext == "drive" { None } else { Some(("Size", folder::bytes(row.size))) };
            let changed = (row.date != 0).then(|| ("Modified", folder::stamp(row.date)));
            for (name, value) in own.into_iter().chain(holds.into_iter().flatten()).chain(changed).chain(p.facts.iter().cloned()) {
                if y + 24.0 > r.bottom() - 60.0 {
                    break;
                }
                let line = Rect::new(left, y, inner, 24.0);
                let t = ui.touch(key.with(name), line);
                ui.paint.plate(Rect::new(left - 7.0, y, inner + 14.0, 24.0), 8.0, faded(ui.ink.hover, t.wash * seen));
                ui.paint.text(Rect { w: 82.0, ..line }, name, 13.0, Weight::Regular, Side::Left, second);
                let words = Rect::new(left + 86.0, y, inner - 86.0, 24.0);
                if !ui::list::slide(ui, key.with((name, "words")), words, &value, 13.0, Weight::Medium, text, t.hover) {
                    ui.paint.text(words, &value, 13.0, Weight::Medium, Side::Left, text);
                }
                ui.hint(&t, "Click to copy", line);
                if t.clicked {
                    copy = Some(value);
                }
                y += 24.0;
            }
            // Its fingerprint, to compare it with what a download should be.
            if !row.dir && row.ext != "drive" && self.archive.is_none() {
                let c = Rect::new(r.x + 12.0, r.bottom() - 50.0, r.w - 24.0, 38.0);
                let t = ui.touch(key.with("sum"), c);
                ui.paint.plate(c, 19.0, faded(ui.ink.fill, seen));
                ui.paint.plate(c, 19.0, faded(ui.ink.hover, t.wash * seen));
                let inside = Rect::new(c.x + 16.0, c.y, c.w - 32.0, c.h);
                match &p.sum {
                    Some(None) => {
                        let wait = ui::controls::wait_seen(ui, key.with("sum-wait"));
                        if wait > 0.01 {
                            ui.paint.plate(Rect::around(c.center(), (c.w * 0.45).min(96.0), 8.0), 4.0, faded(ui.ink.hover, wait * seen));
                        }
                    }
                    None => ui.paint.text(inside, "Calculate SHA-256", 14.0, Weight::Medium, Side::Middle, text),
                    Some(Some(sum)) => {
                        ui.paint.text(inside, sum, 12.0, Weight::Medium, Side::Left, text);
                        ui.hint(&t, "Click to copy", c);
                    }
                }
                if t.clicked {
                    match &p.sum {
                        None => {
                            p.sum = Some(None);
                            look::sum(row.path.clone(), p.turn.load(Relaxed), p.turn.clone(), self.post.clone());
                        }
                        Some(Some(sum)) => copy = Some(sum.clone()),
                        Some(None) => {}
                    }
                }
            }
        });
        if let Some(words) = copy {
            fileops::run(File::Words(words), Vec::new());
            self.note = Some("Copied");
        }
        if open {
            self.look();
        }
    }
}

#[cfg(test)]
mod tests {
    /// The pane opens next to what was selected and leaves room for fewer in a row: it is still in sight.
    #[test]
    fn what_was_selected_stays_in_sight() {
        let at = std::env::temp_dir().join(format!("meniscus-pane-{}", std::process::id()));
        std::fs::create_dir_all(&at).unwrap();
        (0..60).for_each(|n| std::fs::write(at.join(format!("{n:02}.txt")), "x").unwrap());
        let mut f = crate::files::film_of(&render::Device::new().unwrap(), (1080, 690), true, &at.to_string_lossy()).unwrap();
        f.conf.pane = true;
        for _ in 0..400 {
            f.ready();
            if f.shown.len() == 60 {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        // In a folder that just opened, and in one that was on show at its top.
        for frames in [0, 200] {
            f.chosen.clear();
            (f.cursor, f.tabs[f.now].scroll, f.fresh) = (None, 0.0, frames == 0);
            (0..frames).for_each(|_| drop(f.frame(0.016).unwrap()));
            assert!(!f.paned);
            f.choose_only(50);
            f.frame(0.016).unwrap();
            assert!(f.paned);
            let r = f.layout().place(50).shifted(0.0, -f.tabs[f.now].scroll);
            assert!(r.y >= f.top() && r.bottom() <= f.ui.board.bounds().h, "{frames}: {r:?}");
        }
        drop(f);
        std::thread::sleep(std::time::Duration::from_millis(60));
        let _ = std::fs::remove_dir_all(at);
    }
}

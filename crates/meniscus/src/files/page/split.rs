//! Dual-pane split view: two folders side by side with independent folder, history,
//! sorting, view, and selection. Allocated only when split is open so one pane costs nothing.

use super::*;

pub const DIVIDER: f32 = 12.0;
/// Space reserved for each pane's small folder heading when split view is open.
pub const SPLIT_HEAD: f32 = 34.0;
/// Horizontal outer gap matching the rest of the window.
const GAP: f32 = 12.0;
const MIN_RATIO: f32 = 0.25;
const MAX_RATIO: f32 = 0.75;

/// State of the inactive pane while split view is active.
pub struct Mate {
    pub path: String,
    pub back: Vec<String>,
    pub next: Vec<String>,
    pub scroll: f32,
    pub rows: Vec<Row>,
    pub shown: Vec<usize>,
    pub parts: Rc<[Part]>,
    pub folded: HashSet<&'static str>,
    pub trouble: Option<String>,
    pub chosen: HashSet<String>,
    pub anchor: usize,
    pub cursor: Option<usize>,
    pub grid: bool,
    pub sort: (usize, bool),
    pub query: String,
    pub left: Option<search::Left>,
    pub archive: Option<(String, String)>,
    pub turn: Arc<AtomicU64>,
    pub watch: Option<Watch>,
    pub post: Post,
    pub get: Receiver<Got>,
}

pub struct Split {
    pub open: bool,
    /// Fraction of the available width given to the LEFT pane.
    pub ratio: f32,
    /// True when the RIGHT pane is currently the active one (hosted in `Files`).
    pub right_active: bool,
    /// Dragging the divider.
    pub dragging: bool,
    /// Last click time on the divider for double-click reset to 0.5.
    pub last_click: Option<Instant>,
    pub mate: Mate,
}

/// Returns the nearest existing ancestor folder for local `path`, falling back to `HOME`.
/// Virtual locations (`HOME`, `BIN`, network shares `\\...`, archive internals) are kept as-is
/// so slow or offline network paths never stall the UI thread.
pub fn existing_ancestor(path: &str) -> String {
    if folder::gathered(path) || path == BIN || path == beyond::NET || path.starts_with(r"\\") || inside::split(path).is_some() {
        return path.to_string();
    }
    let mut cur = path.to_string();
    loop {
        if std::path::Path::new(&cur).is_dir() {
            return cur;
        }
        match parent(&cur) {
            Some(up) if up != cur && up != HOME => cur = up,
            _ => return HOME.to_string(),
        }
    }
}

/// Computes `(left_rect, divider_rect, right_rect)` for the file area `area`.
pub fn geometry(area: Rect, ratio: f32, k: f32) -> (Rect, Rect, Rect) {
    let k = k.clamp(0.0, 1.0);
    if k <= 0.001 {
        return (area, Rect::new(area.right(), area.y, 0.0, area.h), Rect::new(area.right(), area.y, 0.0, area.h));
    }
    let ratio = ratio.clamp(MIN_RATIO, MAX_RATIO);
    let usable = (area.w - DIVIDER * k).max(0.0);
    let full_left = usable * ratio;
    let left_w = area.w + (full_left - area.w) * k;
    let div_x = area.x + left_w;
    let right_x = div_x + DIVIDER * k;
    let right_w = (area.right() - right_x).max(0.0);
    (
        Rect::new(area.x, area.y, left_w.max(0.0), area.h),
        Rect::new(div_x, area.y, DIVIDER * k, area.h),
        Rect::new(right_x, area.y, right_w, area.h),
    )
}

impl Split {
    pub fn new(hwnd: isize, path: &str, conf: &Config, ratio: f32) -> Self {
        let (send, get) = channel();
        let post = Post { to: hwnd, send };
        let v = view(path, conf);
        let turn = Arc::default();
        let mut mate = Mate {
            path: path.to_string(),
            back: Vec::new(),
            next: Vec::new(),
            scroll: 0.0,
            rows: Vec::new(),
            shown: Vec::new(),
            parts: Rc::new([]),
            folded: HashSet::new(),
            trouble: None,
            chosen: HashSet::new(),
            anchor: 0,
            cursor: None,
            grid: !v.list,
            sort: (v.by, v.down),
            query: String::new(),
            left: None,
            archive: inside::split(&path),
            turn,
            watch: None,
            post,
            get,
        };
        mate.read();
        Self {
            open: true,
            ratio: ratio.clamp(MIN_RATIO, MAX_RATIO),
            right_active: false,
            dragging: false,
            last_click: None,
            mate,
        }
    }
}

impl Mate {
    pub fn read(&mut self) {
        let turn = self.turn.fetch_add(1, Relaxed) + 1;
        self.archive = inside::split(&self.path);
        let watch_path = self.archive.as_ref().and_then(|a| parent(&a.0)).unwrap_or_else(|| self.path.clone());
        self.watch = Watch::new(&watch_path, self.post.to);
        folder::read(self.path.clone(), flag("Hidden"), self.sort, turn, self.turn.clone(), self.post.clone());
    }

    pub fn arrange(&mut self, conf: &Config) {
        self.arrange_from(None, conf);
    }

    /// `lie`: how the rows are sorted already, where that is known.
    fn arrange_from(&mut self, lie: Option<folder::Order>, conf: &Config) {
        if self.path != HOME && lie != Some((self.sort.0, self.sort.1, conf.folders_first)) {
            folder::sort(&mut self.rows, self.sort.0, self.sort.1, conf.folders_first);
        }
        let words = seek::Query::new(&self.query, seek::Clock::now());
        let order = if !words.terms.is_empty() && self.sort == (0, false) { folder::nearest(&self.rows, &self.query) } else { (0..self.rows.len()).collect() };
        let all = folder::asked_for(&self.rows, order, &words, &self.path).into_iter();
        (self.shown, self.parts) = parts(&self.rows, all, &self.path, self.sort.0, &self.folded);
    }

    pub fn poll(&mut self, conf: &Config) {
        let turn = self.turn.load(Relaxed);
        while let Ok(got) = self.get.try_recv() {
            match got {
                Got::Rows(t, (rows, order)) if t == turn => {
                    if rows.is_err() {
                        let up = existing_ancestor(&self.path);
                        if !up.eq_ignore_ascii_case(&self.path) {
                            self.path = up;
                            self.read();
                            continue;
                        }
                    }
                    self.trouble = rows.as_ref().err().cloned();
                    self.rows = rows.unwrap_or_default();
                    if !self.chosen.is_empty() {
                        let there: HashSet<&str> = self.rows.iter().map(|r| r.path()).collect();
                        self.chosen.retain(|c| there.contains(c.as_str()));
                    }
                    self.arrange_from(Some(order), conf);
                }
                Got::Found(t, rows) if t == turn => {
                    if folder::join(&mut self.rows, rows) {
                        self.arrange(conf);
                    }
                }
                Got::Weight(t, path, n) if t == turn => {
                    if let Some(r) = self.rows.iter_mut().find(|r| r.path() == path) {
                        r.size = n;
                    }
                    if self.sort.0 == 3 {
                        self.arrange(conf);
                    }
                }
                _ => {}
            }
        }
    }
}

impl Files {
    /// How far split view is open (0 = single pane, 1 = fully split).
    pub(super) fn split_k(&self) -> f32 {
        self.ui.spring_now(id("files-split"), 0).clamp(0.0, 1.0)
    }

    /// Extra top offset for the per-pane heading while split view is open or gliding.
    pub(super) fn split_head(&self) -> f32 {
        if self.split.is_some() { SPLIT_HEAD * self.split_k() } else { 0.0 }
    }

    pub(super) fn is_split(&self) -> bool {
        self.split.as_ref().is_some_and(|s| s.open)
    }

    pub(super) fn split_state(&self) -> Option<(bool, f32)> {
        self.split.as_ref().map(|s| (s.open, s.ratio))
    }

    /// Toggles split view on or off, animating smoothly via one spring.
    /// Closing drops the second pane's folder watcher immediately.
    pub(super) fn toggle_split(&mut self) {
        if let Some(s) = &mut self.split {
            s.open = !s.open;
            if s.open {
                s.mate.read();
            } else {
                s.mate.watch = None;
            }
            self.ui.go_on(true);
            return;
        }
        let ratio = views::split().unwrap_or(0.5);
        let path = self.path();
        self.split = Some(Box::new(Split::new(self.post.to, &path, &self.conf, ratio)));
        self.ui.put(id("files-split"), 0, 0.0);
        self.ui.go_on(true);
    }

    /// Opens split view directly to `path` on the right (for screenshots/tests).
    pub fn split_film(&mut self, path: &str, ratio: f32) {
        let mut s = Split::new(self.post.to, path, &self.conf, ratio);
        s.open = true;
        self.split = Some(Box::new(s));
        self.ui.put(id("files-split"), 0, 1.0);
        self.fresh = true;
    }

    /// Starts opening or closing split view with the spring (for motion strip shots).
    pub fn split_toggle_film(&mut self, other_path: Option<&str>) {
        if let Some(path) = other_path {
            let s = Split::new(self.post.to, path, &self.conf, 0.5);
            self.split = Some(Box::new(s));
            self.ui.put(id("files-split"), 0, 0.0);
            self.ui.go_on(true);
        } else {
            self.toggle_split();
        }
    }

    /// Swaps which pane is active (left <-> right).
    pub(super) fn swap_panes(&mut self) {
        let Some(split) = self.split.as_deref_mut() else { return };
        if !split.open {
            return;
        }
        let m = &mut split.mate;
        let t = &mut self.tabs[self.now];
        std::mem::swap(&mut t.path, &mut m.path);
        std::mem::swap(&mut t.back, &mut m.back);
        std::mem::swap(&mut t.next, &mut m.next);
        std::mem::swap(&mut t.scroll, &mut m.scroll);
        std::mem::swap(&mut self.rows, &mut m.rows);
        std::mem::swap(&mut self.shown, &mut m.shown);
        std::mem::swap(&mut self.parts, &mut m.parts);
        std::mem::swap(&mut self.folded, &mut m.folded);
        std::mem::swap(&mut self.trouble, &mut m.trouble);
        std::mem::swap(&mut self.chosen, &mut m.chosen);
        std::mem::swap(&mut self.anchor, &mut m.anchor);
        std::mem::swap(&mut self.cursor, &mut m.cursor);
        std::mem::swap(&mut self.grid, &mut m.grid);
        std::mem::swap(&mut self.sort, &mut m.sort);
        std::mem::swap(&mut self.query, &mut m.query);
        std::mem::swap(&mut self.left, &mut m.left);
        std::mem::swap(&mut self.archive, &mut m.archive);
        std::mem::swap(&mut self.turn, &mut m.turn);
        std::mem::swap(&mut self.watch, &mut m.watch);
        std::mem::swap(&mut self.post, &mut m.post);
        std::mem::swap(&mut self.get, &mut m.get);
        split.right_active = !split.right_active;
        self.typing = None;
        self.band = None;
        self.hand = None;
        self.fresh = true;
        self.ui.put(id("files-scroll"), 0, self.tabs[self.now].scroll);
        self.ui.go_on(true);
    }

    /// Moves or copies selected files from the active pane to the other pane.
    pub(super) fn send_to_other(&mut self, move_them: bool) {
        let Some(target) = self.split.as_ref().filter(|s| s.open).map(|s| s.mate.path.clone()) else { return };
        let files = self.picked();
        if files.is_empty() || folder::gathered(&target) || target == BIN || target.eq_ignore_ascii_case(&self.path()) {
            return;
        }
        if !self.changeable() {
            return;
        }
        fileops::run(File::Put(target, move_them), files);
    }

    /// Rect of the full content area beside the sidebar (before split, after preview).
    pub(super) fn full_area(&self) -> Rect {
        let b = self.ui.board.bounds();
        let left = self.side_end();
        Rect::new(left, 0.0, b.w - left - pane::WIDE * self.open_by(), b.h - self.foot())
    }

    /// Rect of the active pane's area (same as `full_area()` when not split).
    pub(super) fn active_rect(&self) -> Rect {
        let full = self.full_area();
        let Some(split) = &self.split else { return full };
        let k = self.split_k();
        if k <= 0.001 {
            return full;
        }
        let (left, _, right) = geometry(full, split.ratio, k);
        if split.right_active { right } else { left }
    }

    /// Rect of the inactive pane, if split is visible.
    pub(super) fn mate_rect(&self) -> Option<Rect> {
        let split = self.split.as_ref()?;
        let k = self.split_k();
        if k <= 0.01 {
            return None;
        }
        let (left, _, right) = geometry(self.full_area(), split.ratio, k);
        Some(if split.right_active { left } else { right })
    }

    /// Returns the drop target path inside the inactive pane if `at` lies inside it.
    pub(super) fn mate_aim(&self, at: Point, files: &[String]) -> Option<String> {
        let r = self.mate_rect()?;
        let head = self.split_head();
        if !inside(r, at) || at.y < TOP {
            return None;
        }
        let split = self.split.as_ref()?;
        let m = &split.mate;
        if folder::gathered(&m.path) {
            return None;
        }
        let layout = Layout::new(r.w, m.grid, m.parts.clone(), &self.conf);
        let row = (0..m.shown.len()).find(|i| {
            let p = layout.place(*i).shifted(r.x - SIDE, head - m.scroll);
            inside(p, at)
        }).and_then(|i| m.rows.get(m.shown[i]));
        let into = row
            .filter(|row| (row.dir || m.archive.is_none() && row.ext() == "zip") && !files.iter().any(|f| f == row.path()))
            .map_or_else(|| m.path.clone(), |row| row.path().to_string());
        let there = |f: &String| std::path::Path::new(f).parent().is_some_and(|p| p.to_string_lossy().trim_end_matches('\\').eq_ignore_ascii_case(into.trim_end_matches('\\')));
        let within = |f: &String| into.to_lowercase().starts_with(&(f.to_lowercase() + "\\")) || into.eq_ignore_ascii_case(f);
        (!files.is_empty() && !files.iter().any(within) && !files.iter().all(there)).then_some(into)
    }

    fn pane_heading(&self, r: Rect, path: &str, active: bool, k: f32) {
        let name = title(path);
        let ui = &self.ui;
        let max_w = (r.w - 2.0 * GAP).max(40.0);
        let pill_w = (ui.paint.width(&name, 13.5, Weight::Bold) + 26.0).min(max_w);
        let pill = Rect::new(r.x + GAP + 10.0, TOP + 4.0, pill_w, 26.0);
        let bg = if active { faded(ui.ink.accent, 0.16 * k) } else { faded(ui.ink.hover, 0.7 * k) };
        let fg = if active { faded(ui.ink.text, k) } else { faded(ui.ink.second, k) };
        ui.paint.plate(pill, 13.0, bg);
        ui.paint.text(Rect::new(pill.x + 12.0, pill.y, (pill.w - 24.0).max(0.0), pill.h), &name, 13.5, if active { Weight::Bold } else { Weight::Medium }, Side::Left, fg);
    }

    /// Advances the split spring, polls the inactive pane, handles divider dragging,
    /// and draws the inactive pane with real icons, thumbnails, sizes, sorting, and view.
    pub(super) fn draw_split(&mut self) {
        let Some(goal) = self.split.as_ref().map(|s| if s.open { 1.0 } else { 0.0 }) else { return };
        let k = self.ui.spring(id("files-split"), 0, goal, 0.28, 1.0).clamp(0.0, 1.0);
        if goal == 0.0 && k < 0.005 {
            self.split = None;
            return;
        }
        if let Some(split) = self.split.as_deref_mut() && split.open {
            split.mate.poll(&self.conf);
        }
        if k < 0.02 {
            return;
        }
        let full = self.full_area();
        let (left, div, right) = geometry(full, self.split.as_ref().map_or(0.5, |s| s.ratio), k);
        let right_active = self.split.as_ref().is_some_and(|s| s.right_active);
        let (active_r, mate_r) = if right_active { (right, left) } else { (left, right) };

        // Same small heading at the exact same height and place in both panes. No frame.
        let fade = ((k - 0.15) / 0.85).clamp(0.0, 1.0);
        let active_path = self.path();
        self.pane_heading(active_r, &active_path, true, fade);
        let mate_path = self.split.as_ref().map(|s| s.mate.path.clone()).unwrap_or_default();
        if fade > 0.02 {
            self.pane_heading(mate_r, &mate_path, false, fade);
        }

        // Divider drag & double-click reset.
        let mut click_mate = false;
        let mut hovered_div = false;
        let mut dragging = false;
        if let Some(split) = self.split.as_deref_mut() {
            let dt = self.ui.touch(id("files-split-div"), div);
            hovered_div = dt.hover;
            if dt.held && self.ui.pointer.pressed {
                let dbl = split.last_click.is_some_and(|t| t.elapsed().as_secs_f32() < TWICE);
                if dbl {
                    split.ratio = 0.5;
                    split.last_click = None;
                    split.dragging = false;
                } else {
                    split.last_click = Some(Instant::now());
                    split.dragging = true;
                }
            }
            if split.dragging {
                if self.ui.pointer.down && let Some(at) = self.ui.pointer.at {
                    split.ratio = ((at.x - full.x) / full.w.max(1.0)).clamp(MIN_RATIO, MAX_RATIO);
                } else {
                    split.dragging = false;
                }
            }
            dragging = split.dragging;
            let over_mate = self.ui.pointer.at.is_some_and(|p| inside(mate_r, p) && p.y >= TOP);
            if self.ui.pointer.pressed && over_mate && !hovered_div && !dragging && !self.asking() && !self.menu.is_open() && !self.extra.is_open() {
                click_mate = true;
            }
        }
        let line_x = div.center().x;
        let bar_w = if hovered_div || dragging { 3.0 } else { 1.0 };
        let bar_ink = if hovered_div || dragging { faded(self.ui.ink.accent, 0.75 * k) } else { faded(self.ui.ink.line, k) };
        self.ui.paint.plate(Rect::new(line_x - bar_w / 2.0, TOP + 10.0, bar_w, (full.h - TOP - 24.0).max(0.0)), bar_w / 2.0, bar_ink);

        // Fetch icons/thumbnails for visible rows in the inactive pane using the shared cache.
        let head = SPLIT_HEAD * k;
        let body_top = TOP + head;
        let mate_rows: Vec<(usize, Row, bool, Option<ID2D1Bitmap1>)> = {
            let Some(split) = self.split.as_ref() else { return };
            let m = &split.mate;
            let layout = Layout::new(mate_r.w, m.grid, m.parts.clone(), &self.conf);
            let mut visible = Vec::new();
            for i in 0..m.shown.len() {
                let row = &m.rows[m.shown[i]];
                let pr = layout.place(i).shifted(mate_r.x - SIDE, head - m.scroll);
                if pr.bottom() < body_top || pr.y > mate_r.bottom() {
                    continue;
                }
                visible.push((i, row.clone(), m.archive.is_some()));
            }
            visible
        }
        .into_iter()
        .map(|(i, row, zipped)| {
            let pic = self.face_for(&row, zipped);
            (i, row, zipped, pic)
        })
        .collect();

        // Draw inactive pane contents with real icons, thumbnails, sizes, sorting, and view.
        if let Some(split) = self.split.as_deref_mut() {
            let m = &mut split.mate;
            let layout = Layout::new(mate_r.w, m.grid, m.parts.clone(), &self.conf);
            let tall = layout.end(m.shown.len()) + 64.0;
            let most = (tall - mate_r.h).max(0.0);
            m.scroll = m.scroll.clamp(0.0, most);
            let bare = crate::settings::number(crate::settings::ADVANCED, "HideFileExt") != Some(0);
            let ui = &self.ui;

            ui.paint.clipped(Rect::new(mate_r.x, body_top, mate_r.w, (mate_r.h - body_top).max(0.0)), || {
                // List column headers when the inactive pane is in list view.
                if !m.grid {
                    let r = Rect::new(mate_r.x + PAD, body_top + 2.0, (mate_r.w - 2.0 * PAD).max(0.0), HEAD);
                    for (ci, (name, from, to)) in [("Name", 0.0, 0.52), ("Date", 0.52, 0.76), ("Kind", 0.76, 0.88), ("Size", 0.88, 1.0)].into_iter().enumerate() {
                        let c = Rect::new(r.x + r.w * from, r.y, r.w * (to - from) - 14.0, r.h);
                        let c = if ci == 0 { Rect::new(c.x + 14.0, c.y, c.w, c.h) } else { c };
                        let words = if m.sort.0 == ci { format!("{name} {}", if m.sort.1 { "↓" } else { "↑" }) } else { name.to_string() };
                        let side = if ci == 3 { Side::Right } else { Side::Left };
                        ui.paint.text(c, &words, 13.0, Weight::Bold, side, faded(ui.ink.third, k));
                    }
                }
                let offset_x = mate_r.x - SIDE;
                let offset_y = head - m.scroll;
                for (i, row, zipped, pic) in &mate_rows {
                    let pr = layout.place(*i).shifted(offset_x, offset_y);
                    let on = m.chosen.contains(row.path());
                    let plate = if m.grid { pr.grown(-3.0) } else { Rect::new(pr.x, pr.y + 1.0, pr.w, pr.h - 2.0) };
                    let round = if m.grid { 20.0 } else { plate.h / 2.0 };
                    if on {
                        ui.paint.plate(plate, round, faded(ui.ink.accent, 0.16 * fade));
                    }
                    let aimed = self.over.is_some() && self.aimed.as_deref() == Some(row.path());
                    if aimed {
                        ui.paint.plate(plate, round, faded(ui.ink.accent, 0.3 * fade));
                        ui.paint.ring(plate, round, 1.5, faded(ui.ink.accent, fade));
                    }
                    let icon = layout.icon(pr);
                    if let Some(pic) = pic {
                        // SAFETY: plain query on our own D2D bitmap.
                        let s = unsafe { pic.GetPixelSize() };
                        let fit = (icon.w / s.width.max(1) as f32).min(icon.h / s.height.max(1) as f32).min(if m.grid { 1.0 } else { 9.0 } / 1.0_f32.min(ui.board.scale));
                        let box_ = Rect::around(icon.center(), s.width as f32 * fit, s.height as f32 * fit);
                        let photo = !row.dir && !matches!(row.ext(), "exe" | "lnk" | "url" | "ico" | "msi") && !zipped && folder::face(row) == row.path();
                        if photo {
                            ui.paint.rounded(box_, 7.0_f32.min(box_.shorter() / 5.0), fade, || ui.paint.image(box_, pic, 1.0));
                        } else {
                            ui.paint.image(box_, pic, fade);
                        }
                    } else {
                        ui.paint.icon(icon.center(), if row.dir { Icon::Folder } else { Icon::List }, icon.w * 0.5, faded(ui.ink.third, fade), 0.0);
                    }
                    let written = layout.words(pr, row, bare, self.conf.facts);
                    for (idx, (at, words, size, weight, side, _)) in written.iter().enumerate() {
                        // Quiet difference: inactive pane names sit at `ink.second`.
                        let ink = if idx == 0 { faded(ui.ink.second, fade) } else { faded(ui.ink.third, fade) };
                        ui.paint.text(*at, words, *size, *weight, *side, ink);
                    }
                }
                if m.shown.is_empty() && fade > 0.02 {
                    let words = m.trouble.as_deref().unwrap_or("This folder is empty");
                    ui.paint.text(Rect::new(mate_r.x, body_top + 60.0, mate_r.w, 32.0), words, 14.0, Weight::Medium, Side::Middle, faded(ui.ink.third, fade));
                }
            });

            // Highlight inactive pane when files are dragged onto its empty area.
            let drop_here = self.over.is_some() && self.aimed.as_deref() == Some(&m.path) && ui.pointer.at.is_some_and(|p| inside(mate_r, p));
            if drop_here {
                ui.paint.ring(Rect::new(mate_r.x + 6.0, TOP + 2.0, (mate_r.w - 12.0).max(0.0), (mate_r.h - TOP - GAP).max(0.0)), 14.0, 2.0, faded(ui.ink.accent, 0.75 * k));
            }
        }
        if click_mate {
            self.swap_panes();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn split_geometry_divides_cleanly_and_animates() {
        let area = Rect::new(228.0, 0.0, 852.0, 690.0);
        let (l0, _, r0) = geometry(area, 0.5, 0.0);
        assert_eq!(l0.w, area.w);
        assert_eq!(r0.w, 0.0);

        let (l, d, r) = geometry(area, 0.5, 1.0);
        assert!((l.w - r.w).abs() < 1.0);
        assert_eq!(d.w, DIVIDER);
        assert!((l.w + d.w + r.w - area.w).abs() < 0.01);

        // Ratio clamped safely
        let (l_min, _, _) = geometry(area, 0.05, 1.0);
        assert!((l_min.w - (area.w - DIVIDER) * MIN_RATIO).abs() < 0.5);
        let (l_max, _, _) = geometry(area, 0.99, 1.0);
        assert!((l_max.w - (area.w - DIVIDER) * MAX_RATIO).abs() < 0.5);
    }

    #[test]
    fn split_ratio_persists_round_trip() {
        views::keep_split(true, 0.42);
        let r = views::split().unwrap();
        assert!((r - 0.42).abs() < 0.001);
        views::keep_split(false, 0.5);
        assert_eq!(views::split(), None);
    }

    #[test]
    fn deleted_folder_falls_back_to_nearest_existing_ancestor() {
        let base = std::env::temp_dir().join(format!("meniscus-ancestor-{}", std::process::id()));
        let deep = base.join("a").join("b").join("c");
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(&base).unwrap();
        // base exists, a/b/c does not
        assert_eq!(existing_ancestor(&deep.to_string_lossy()), base.to_string_lossy());
        assert_eq!(existing_ancestor(HOME), HOME);
        assert_eq!(existing_ancestor(BIN), BIN);
        std::fs::remove_dir_all(&base).unwrap();
        // Now base is gone too -> falls back to temp_dir
        assert_eq!(existing_ancestor(&deep.to_string_lossy()), std::env::temp_dir().to_string_lossy().trim_end_matches('\\'));
    }

    #[test]
    fn split_pane_routing_and_drag_targets() {
        let dev = render::Device::new().unwrap();
        let dir_a = std::env::temp_dir().join(format!("meniscus-split-a-{}", std::process::id()));
        let dir_b = std::env::temp_dir().join(format!("meniscus-split-b-{}", std::process::id()));
        let sub_b = dir_b.join("sub");
        let _ = std::fs::remove_dir_all(&dir_a);
        let _ = std::fs::remove_dir_all(&dir_b);
        std::fs::create_dir_all(&dir_a).unwrap();
        std::fs::create_dir_all(&sub_b).unwrap();
        let file_a = dir_a.join("from_a.txt");
        let file_b = dir_b.join("from_b.txt");
        std::fs::write(&file_a, "A").unwrap();
        std::fs::write(&file_b, "B").unwrap();

        let a_s = dir_a.to_string_lossy().into_owned();
        let b_s = dir_b.to_string_lossy().into_owned();
        let mut f = crate::files::film_of(&dev, (1080, 690), true, &a_s).unwrap();
        f.rows = vec![Row::new("from_a.txt", &file_a.to_string_lossy(), false, 1, 0)];
        f.arrange();
        f.chosen.insert(file_a.to_string_lossy().into_owned());
        f.query = "from".into();

        // Open split pointing right pane at dir_b
        f.split_film(&b_s, 0.5);
        if let Some(s) = f.split.as_deref_mut() {
            s.mate.rows = vec![
                Row::new("sub", &sub_b.to_string_lossy(), true, 0, 0),
                Row::new("from_b.txt", &file_b.to_string_lossy(), false, 1, 0),
            ];
            s.mate.arrange(&f.conf);
        }

        // Active pane is dir_a -> picked(), query, path(), preview all see dir_a
        assert_eq!(f.path(), a_s);
        assert_eq!(f.picked(), vec![file_a.to_string_lossy().into_owned()]);
        assert_eq!(f.query, "from");

        // Dragging file_a over empty space of right pane targets dir_b
        let mr = f.mate_rect().unwrap();
        assert_eq!(f.mate_aim(point(mr.right() - 20.0, mr.bottom() - 30.0), &[file_a.to_string_lossy().into_owned()]), Some(b_s.clone()));

        // Swap panes -> active pane becomes dir_b with its own empty query and selection
        f.swap_panes();
        assert_eq!(f.path(), b_s);
        assert!(f.picked().is_empty());
        assert!(f.query.is_empty());
        // Dragging file_b over left pane targets dir_a
        let lr = f.mate_rect().unwrap();
        assert_eq!(f.mate_aim(point(lr.right() - 20.0, lr.bottom() - 30.0), &[file_b.to_string_lossy().into_owned()]), Some(a_s.clone()));

        // Swap back -> dir_a selection and query are fully preserved
        f.swap_panes();
        assert_eq!(f.path(), a_s);
        assert_eq!(f.picked(), vec![file_a.to_string_lossy().into_owned()]);
        assert_eq!(f.query, "from");

        let _ = std::fs::remove_dir_all(&dir_a);
        let _ = std::fs::remove_dir_all(&dir_b);
    }

    #[test]
    fn closing_split_drops_watcher_and_rests_idle() {
        let dev = render::Device::new().unwrap();
        let dir_a = std::env::temp_dir().join(format!("meniscus-idle-a-{}", std::process::id()));
        let dir_b = std::env::temp_dir().join(format!("meniscus-idle-b-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir_a);
        let _ = std::fs::remove_dir_all(&dir_b);
        std::fs::create_dir_all(&dir_a).unwrap();
        std::fs::create_dir_all(&dir_b).unwrap();

        let mut f = crate::files::film_of(&dev, (1080, 690), true, &dir_a.to_string_lossy()).unwrap();
        f.split_film(&dir_b.to_string_lossy(), 0.5);
        // Settle split view: frame() must eventually return moving == false (0 % CPU at rest).
        let mut moving = true;
        for _ in 0..80 {
            moving = f.frame(1.0 / 60.0).unwrap().0;
        }
        assert!(!moving, "split view must settle to idle (0% CPU)");

        // Closing drops the second pane's watcher immediately.
        f.toggle_split();
        assert!(f.split.as_ref().is_some_and(|s| !s.open && s.mate.watch.is_none()));
        // After closing animation settles, Split box is freed completely.
        for _ in 0..120 {
            moving = f.frame(1.0 / 60.0).unwrap().0;
        }
        assert!(f.split.is_none());
        assert!(!moving);

        let _ = std::fs::remove_dir_all(&dir_a);
        let _ = std::fs::remove_dir_all(&dir_b);
    }
}

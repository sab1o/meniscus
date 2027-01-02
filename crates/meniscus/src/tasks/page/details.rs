//! Every process as a line of a table, with the columns the user chose.

use super::*;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Col {
    Name,
    Pid,
    Status,
    User,
    Cpu,
    Memory,
    Threads,
    Handles,
    Description,
}

/// Those that can be left out, in their order, by the bit that says they are shown.
pub const OPTIONAL: [Col; 8] = [Col::Pid, Col::Status, Col::User, Col::Cpu, Col::Memory, Col::Threads, Col::Handles, Col::Description];
/// PID, status, user, CPU and memory.
pub const SHOWN: u32 = 0b0001_1111;
/// The name and those.
pub const COLS: usize = 1 + OPTIONAL.len();
/// How wide the name grows by itself, and any column by hand.
const NAME_MOST: f32 = 300.0;
const MOST: f32 = 600.0;
const DESCRIBED: f32 = 130.0;
/// Around the words of a cell, and before those of the name.
const PAD: f32 = 14.0;
const ICON: f32 = 24.0;

impl Col {
    pub fn name(self) -> &'static str {
        match self {
            Col::Name => "Name",
            Col::Pid => "PID",
            Col::Status => "Status",
            Col::User => "User",
            Col::Cpu => "CPU",
            Col::Memory => "Memory",
            Col::Threads => "Threads",
            Col::Handles => "Handles",
            Col::Description => "Description",
        }
    }

    /// As narrow as it starts, however short what is in it.
    fn wide(self) -> f32 {
        match self {
            Col::Pid => 52.0,
            Col::Status => 84.0,
            Col::User => 74.0,
            Col::Cpu => 52.0,
            Col::Memory => 76.0,
            Col::Threads => 68.0,
            Col::Handles => 64.0,
            Col::Name => 120.0,
            Col::Description => 0.0,
        }
    }

    /// Numbers stand to the right.
    fn side(self) -> Side {
        match self {
            Col::Name | Col::Status | Col::User | Col::Description => Side::Left,
            _ => Side::Right,
        }
    }

    fn says(self, p: &Proc) -> String {
        match self {
            Col::Name => p.known.exe.clone(),
            Col::Pid => p.pid.to_string(),
            Col::Status => p.status().into(),
            Col::User => p.known.user.get().cloned().unwrap_or_default(),
            Col::Cpu => percent(p.cpu),
            Col::Memory => size(p.mem as f64),
            Col::Threads => p.threads.to_string(),
            Col::Handles => p.handles.to_string(),
            Col::Description => p.known.name().into(),
        }
    }

    fn order(self, a: &Proc, b: &Proc) -> std::cmp::Ordering {
        let low = |s: &str| s.to_lowercase();
        match self {
            Col::Pid => a.pid.cmp(&b.pid),
            Col::Cpu => a.cpu.total_cmp(&b.cpu),
            Col::Memory => a.mem.cmp(&b.mem),
            Col::Threads => a.threads.cmp(&b.threads),
            Col::Handles => a.handles.cmp(&b.handles),
            _ => low(&self.says(a)).cmp(&low(&self.says(b))),
        }
    }
}

/// First click: largest first for numbers (PID smallest first), A-Z for text.
/// Second click: turned round. Third click: back to usual order (CPU, largest first).
fn next_sort(cur: (Col, bool), clicked: Col) -> (Col, bool) {
    let usual = matches!(clicked.side(), Side::Right) && clicked != Col::Pid;
    if cur.0 != clicked {
        (clicked, usual)
    } else if cur.1 == usual {
        (clicked, !usual)
    } else {
        (Col::Cpu, true)
    }
}

/// The lines in their order. `held`: they keep the places they had.
pub fn order(all: &[Proc], by: Col, down: bool, held: Option<&[Key]>) -> Vec<usize> {
    let mut out: Vec<usize> = (0..all.len()).collect();
    match held {
        Some(order) => {
            let at: HashMap<Key, usize> = order.iter().enumerate().map(|(i, k)| (*k, i)).collect();
            out.sort_by_key(|&i| at.get(&all[i].key()).copied().unwrap_or(usize::MAX));
        }
        None => out.sort_by(|&a, &b| {
            let o = by.order(&all[a], &all[b]);
            (if down { o.reverse() } else { o }).then(all[a].pid.cmp(&all[b].pid))
        }),
    }
    out
}

/// The columns on show with their places in a line of this width. `fits`: how wide each must be for
/// nothing in it to be cut; `own`: the widths the user dragged them to, 0 where none. The
/// description takes what is left and is the first to give way, then the name.
fn places(columns: u32, fits: &[f32; COLS], own: &[u16; COLS], width: f32) -> Vec<(Col, f32, f32)> {
    let shown: Vec<Col> = std::iter::once(Col::Name).chain(OPTIONAL.iter().enumerate().filter(|c| columns & 1 << c.0 != 0).map(|c| *c.1)).collect();
    let wide = |c: Col| match own[c as usize] {
        0 if c == Col::Name => fits[0].min(NAME_MOST),
        0 => fits[c as usize],
        w => f32::from(w),
    };
    let mut widths: Vec<f32> = shown.iter().map(|&c| if c == Col::Description { 0.0 } else { wide(c) }).collect();
    let used: f32 = widths.iter().sum();
    let described = shown.last() == Some(&Col::Description);
    if used > width {
        widths[0] = (widths[0] - (used - width)).max(Col::Name.wide());
    }
    let left = (width - widths.iter().sum::<f32>()).max(0.0);
    // Less than this says nothing, and its heading is never cut.
    if described && left >= fits[Col::Description as usize].max(DESCRIBED) {
        let last = widths.len() - 1;
        widths[last] = if own[Col::Description as usize] > 0 { wide(Col::Description).min(left) } else { left };
    } else if own[0] == 0 {
        widths[0] += left;
    }
    let mut x = 0.0;
    shown.into_iter().zip(widths).filter_map(|(c, w)| {
        let at = x;
        x += w;
        // One that does not fit at all is left out.
        (w > 0.0 && x <= width + 0.5).then_some((c, at, w))
    })
    .collect()
}

impl Page {
    pub(super) fn details(&mut self, r: Rect) {
        let list = Rect::new(r.x + 12.0, TOP - 12.0, r.w - 24.0, r.h - TOP + 4.0);
        self.room = list;
        self.seek_row(&self.lines.iter().map(|&i| Some(self.all[i].key()) == self.chosen.map(|c| c.0)).collect::<Vec<_>>(), ROW);
        let off = self.scrolled(list.h);
        let fits = self.fits();
        let places = places(self.columns, &fits, &self.widths, list.w - 8.0);
        // The lines are those the search found. They stay in place while drawn: a press looks
        // through them.
        let mut y = list.y - off;
        for n in 0..self.lines.len() {
            if y + ROW > list.y && y < list.bottom() {
                self.line(self.lines[n], Rect::new(list.x, y, list.w, ROW), list, &places);
            }
            y += ROW;
        }
        self.tall = y + off - list.y + 8.0;
        let ui = &self.ui;
        ui.paint.plate(Rect::new(r.x, 0.0, r.w, list.y), 0.0, ui.ink.page);
        self.edges(list, off);
        ui.paint.text(self.title_at(r), "Details", NAME, Weight::Bold, Side::Left, ui.ink.text);
        let (mut sort, mut columns) = (None, None);
        // The edges first: a press on one is not a press on its heading.
        let mut over = self.sizing.is_some();
        let mut fit = None;
        for &(c, x, w) in places.iter().take(places.len().saturating_sub(1)) {
            let edge = Rect::new(list.x + 4.0 + x + w - 5.0, list.y - 30.0, 10.0, 28.0);
            let t = ui.touch(id(("edge", c.name())), edge);
            over |= t.hover;
            if t.hover || t.held {
                ui.paint.plate(Rect::new(edge.x + 4.0, edge.y + 5.0, 2.0, 18.0), 1.0, ui.ink.second);
            }
            let Some(at) = ui.pointer.at else { continue };
            if t.held && self.sizing.is_none_or(|s| s.0 != c) {
                self.sizing = Some((c, at.x, w));
            }
            if t.clicked && self.sizing.is_some_and(|s| (at.x - s.1).abs() < 2.0) {
                let twice = self.edged.is_some_and(|e| e.0 == c && e.1.elapsed().as_secs_f32() < 0.5);
                self.edged = (!twice).then(|| (c, Instant::now()));
                fit = twice.then_some(c);
            }
        }
        if let Some((c, from, was)) = self.sizing {
            if let Some(at) = ui.pointer.at
                && (at.x - from).abs() >= 2.0
            {
                let least = ui.paint.width(c.name(), 12.5, Weight::Bold) + PAD;
                self.widths[c as usize] = (was + at.x - from).clamp(least.ceil(), MOST) as u16;
                ui.go_on(true);
            }
            if ui.pointer.released || !ui.pointer.down {
                self.sizing = None;
                self.act.push(Do::Widths(self.widths));
            }
        }
        if let Some(c) = fit {
            self.widths[c as usize] = 0;
            self.act.push(Do::Widths(self.widths));
            ui.go_on(true);
        }
        self.edge = over;
        if ui.over(Rect::new(list.x, list.y - 32.0, list.w, 32.0)) && ui.pointer.menu {
            columns = ui.pointer.at;
        }
        for (c, x, w) in places {
            let h = Rect::new(list.x + 4.0 + x, list.y - 30.0, w, 28.0);
            let t = ui.touch(id(("column", c.name())), h);
            ui.paint.plate(h.grown(-1.0), 9.0, faded(ui.ink.hover, t.wash));
            let on = self.dsort.0 == c;
            let inner = Rect::new(h.x + 6.0, h.y, h.w - 12.0, h.h);
            ui.paint.text(inner, c.name(), 12.5, Weight::Bold, c.side(), if on { ui.ink.accent } else { ui.ink.second });
            if on {
                let tw = ui.paint.width(c.name(), 12.5, Weight::Bold);
                let ax = if matches!(c.side(), Side::Right) { inner.right() - tw - 9.0 } else { inner.x + tw + 9.0 };
                let ac = point(ax, inner.center().y);
                let largest_first = if matches!(c.side(), Side::Right) { self.dsort.1 } else { !self.dsort.1 };
                let way = if largest_first { 2.2 } else { -2.2 };
                ui.paint.stroke(&[point(ac.x - 3.5, ac.y - way), point(ac.x, ac.y + way), point(ac.x + 3.5, ac.y - way)], 1.5, ui.ink.accent);
            }
            if t.clicked {
                sort = Some(c);
            }
            if t.hover && ui.pointer.menu {
                columns = ui.pointer.at;
            }
        }
        ui.paint.hairline(list.x + 8.0, list.right() - 8.0, list.y - 1.0, ui.ink.line);
        if let Some(c) = sort {
            self.dsort = next_sort(self.dsort, c);
            self.lines = order(&self.all, self.dsort.0, self.dsort.1, None);
        }
        if let Some(at) = columns {
            self.ask_menu(menu::Of::Columns, at);
        }
    }

    /// How wide each column must be to hold all it lists, its heading included. Kept until the list
    /// is another.
    fn fits(&mut self) -> [f32; COLS] {
        if let Some(fits) = self.fitted {
            return fits;
        }
        let mut fits = [0.0; COLS];
        for c in std::iter::once(Col::Name).chain(OPTIONAL) {
            let more = if c == Col::Name { ICON + PAD } else { PAD };
            let mut wide = self.ui.paint.width(c.name(), 12.5, Weight::Bold) + PAD;
            // The description takes what is left and is not measured.
            for &i in self.lines.iter().filter(|_| c != Col::Description) {
                let words = c.says(&self.all[i]);
                let w = match self.measured.get(&words) {
                    Some(w) => *w,
                    None => {
                        let w = self.ui.paint.width(&words, 13.0, Weight::Regular);
                        self.measured.insert(words, w);
                        w
                    }
                };
                wide = wide.max(w + more);
            }
            fits[c as usize] = wide.max(c.wide()).ceil();
        }
        // Figures come and go; what was measured is not kept for ever.
        if self.measured.len() > 4000 {
            self.measured.clear();
        }
        self.fitted = (!self.lines.is_empty()).then_some(fits);
        fits
    }

    /// A press on a line: Ctrl adds or takes one, Shift takes all from the chosen one to it.
    fn press(&mut self, what: (Key, bool), menu: bool) {
        let key = what.0;
        let (ctrl, shift) = self.mods;
        self.asks = false;
        if menu {
            // A menu of several stays that where it is asked on one of them.
            if !self.picked.contains(&key) {
                self.picked.clear();
                self.chosen = Some(what);
            }
        } else if ctrl {
            if self.picked.is_empty() {
                self.picked.extend(self.chosen.map(|c| c.0));
            }
            if !self.picked.remove(&key) {
                self.picked.insert(key);
            }
            self.chosen = Some(what);
        } else if shift && let Some(from) = self.chosen {
            let at = |k: Key| self.lines.iter().position(|&i| self.all[i].key() == k);
            if let (Some(a), Some(b)) = (at(from.0), at(key)) {
                self.picked = self.lines[a.min(b)..=a.max(b)].iter().map(|&i| self.all[i].key()).collect();
            }
        } else {
            self.picked.clear();
            self.chosen = Some(what);
        }
    }

    fn line(&mut self, i: usize, at: Rect, list: Rect, places: &[(Col, f32, f32)]) {
        let p = self.all[i].clone();
        let what = (p.key(), false);
        let seen = Rect::new(at.x, at.y.max(list.y), at.w, (at.bottom().min(list.bottom()) - at.y.max(list.y)).max(0.0));
        let t = self.ui.touch(id(("detail", p.pid)), seen);
        if t.hover && (self.ui.pointer.pressed || self.ui.pointer.menu) {
            self.press(what, self.ui.pointer.menu);
        }
        if t.hover
            && self.ui.pointer.menu
            && let Some(at) = self.ui.pointer.at
        {
            self.ask_menu(menu::Of::Proc(what.0), at);
        }
        let ui = &self.ui;
        let lit = if self.picked.is_empty() { self.chosen == Some(what) } else { self.picked.contains(&what.0) };
        ui.paint.plate(apart(at), 12.0, if lit { ui.ink.pick } else { faded(ui.ink.hover, t.wash) });
        for &(c, x, w) in places {
            let mut cell = Rect::new(at.x + 4.0 + x + 6.0, at.y, w - 12.0, at.h);
            if c == Col::Name {
                let icon = p.known.icon().cloned();
                self.picture(icon.as_ref(), procs::tile_for(&p.known.exe, &p.known.path), Rect::new(cell.x, at.center().y - 8.0, 16.0, 16.0), 1.0);
                cell = Rect::new(cell.x + 24.0, cell.y, cell.w - 24.0, cell.h);
            }
            let ui = &self.ui;
            let ink = match c {
                Col::Status if p.hung => ui.ink.warn,
                Col::Status if p.suspended => ui.ink.third,
                Col::Name | Col::Cpu | Col::Memory => ui.ink.text,
                _ => ui.ink.second,
            };
            if c == Col::Status && !p.hung && !p.suspended {
                ui.paint.disc(point(cell.x + 4.0, cell.center().y), 3.0, metric_color(Metric::Disk, ui.dark()));
                cell = Rect::new(cell.x + 12.0, cell.y, cell.w - 12.0, cell.h);
            }
            ui.paint.text(cell, &c.says(&p), 13.0, Weight::Regular, c.side(), ink);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tasks::procs::Known;

    #[test]
    fn a_table_is_sorted_and_held_and_its_columns_fit() {
        let made = |pid: u32, exe: &str, mem| Proc { mem, ..Proc::made((pid, 1), Arc::new(Known::of(exe, ""))) };
        let all = [made(30, "b.exe", 5), made(10, "c.exe", 9), made(20, "A.exe", 1)];
        let pids = |v: Vec<usize>| v.iter().map(|&i| all[i].pid).collect::<Vec<_>>();
        assert_eq!(pids(order(&all, Col::Name, false, None)), [20, 30, 10]);
        assert_eq!(pids(order(&all, Col::Memory, true, None)), [10, 30, 20]);
        assert_eq!(pids(order(&all, Col::Pid, false, None)), [10, 20, 30]);
        assert_eq!(pids(order(&all, Col::Pid, false, Some(&[(20, 1), (30, 1)]))), [20, 30, 10]);
        let mut fits = [70.0; COLS];
        fits[0] = 150.0;
        let none = [0; COLS];
        for columns in [0, SHOWN, 0xff] {
            let p = places(columns, &fits, &none, 900.0);
            assert_eq!(p.len(), 1 + columns.count_ones() as usize);
            assert!(p.windows(2).all(|w| (w[0].1 + w[0].2 - w[1].1).abs() < 0.01));
            assert!(p.iter().all(|c| c.0 == Col::Description || c.2 >= fits[c.0 as usize]), "nothing is cut");
        }
        // Too little room: the description gives way first, then the name.
        let tight = places(0xff, &fits, &none, 750.0);
        assert!(tight.iter().all(|c| c.0 != Col::Description));
        assert_eq!(tight[0].2, 150.0 + (750.0 - 640.0));
        // One dragged keeps its width.
        let mut own = none;
        own[Col::Pid as usize] = 200;
        assert_eq!(places(SHOWN, &fits, &own, 800.0)[1].2, 200.0);
        // Three-click sort cycle: largest first -> smallest first -> CPU largest first.
        let s1 = next_sort((Col::Cpu, true), Col::Memory);
        assert_eq!(s1, (Col::Memory, true));
        let s2 = next_sort(s1, Col::Memory);
        assert_eq!(s2, (Col::Memory, false));
        let s3 = next_sort(s2, Col::Memory);
        assert_eq!(s3, (Col::Cpu, true));
    }
}

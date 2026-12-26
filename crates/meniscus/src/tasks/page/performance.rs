//! The last minute of the PC: a list of what it is made of, each with a small graph, and the chosen
//! one large, with all Windows tells of it. The large graph grows out of the small one. The same
//! chosen one can stand in a small window of its own.

use super::*;
use crate::tasks::perf::{Line, Part};

const LIST: f32 = 196.0;
const ENTRY_HIGH: f32 = 54.0;
const BIG: f32 = 180.0;
const FACT: f32 = 46.0;

/// One thing the page can show large.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Item {
    #[default]
    Cpu,
    Memory,
    Disk(u64),
    Net(u64),
    Card(usize),
}

/// What is drawn of one: its name, what it is, what it is at, its line and the line's top, and a
/// second line.
struct Shown<'a> {
    name: String,
    what: String,
    value: String,
    line: &'a Line,
    most: f32,
    second: Option<&'a Line>,
}

fn metric_of(item: Item) -> Metric {
    match item {
        Item::Cpu => Metric::Cpu,
        Item::Memory => Metric::Memory,
        Item::Disk(_) => Metric::Disk,
        Item::Net(_) => Metric::Network,
        Item::Card(_) => Metric::Gpu,
    }
}

impl Page {
    fn items(&self) -> Vec<Item> {
        let p = &self.perf;
        let mut out = vec![Item::Cpu, Item::Memory];
        out.extend(p.disks.iter().map(|d| Item::Disk(d.id)));
        out.extend(p.nets.iter().map(|n| Item::Net(n.id)));
        out.extend((0..p.cards.len()).map(Item::Card));
        out
    }

    fn shown(&self, item: Item) -> Option<Shown<'_>> {
        let p = &self.perf;
        let part = |all: &'_ [Part], id: u64| all.iter().position(|x| x.id == id);
        Some(match item {
            Item::Cpu => Shown { name: "Processor".into(), what: p.cpu_is.name.clone(), value: format!("{:.0}%", p.cpu.last()), line: &p.cpu, most: 100.0, second: None },
            Item::Memory => Shown { name: "Memory".into(), what: size(p.total as f64), value: format!("{:.0}%", p.memory.last()), line: &p.memory, most: 100.0, second: None },
            Item::Disk(id) => {
                let d = &p.disks[part(&p.disks, id)?];
                Shown { name: d.name.clone(), what: d.drive.model.clone(), value: format!("{:.0}% busy", d.line.last()), line: &d.line, most: 100.0, second: None }
            }
            Item::Net(id) => {
                let n = &p.nets[part(&p.nets, id)?];
                let most = n.line.most().max(n.out_line.most()).max(128.0 * 1024.0);
                Shown { name: n.name.clone(), what: n.device.clone(), value: rate(n.line.last()), line: &n.line, most, second: Some(&n.out_line) }
            }
            Item::Card(i) => {
                let c = p.cards.get(i)?;
                let name = if p.cards.len() > 1 { format!("Graphics {}", i + 1) } else { "Graphics".into() };
                Shown { name, what: c.name.clone(), value: format!("{:.0}%", c.busy), line: &c.line, most: 100.0, second: None }
            }
        })
    }

    /// Everything Windows tells of the chosen one, as names and values.
    fn facts(&self, item: Item) -> Vec<(&'static str, String)> {
        let p = &self.perf;
        let of = |used: u64, all: u64| format!("{} of {}", size(used as f64), size(all as f64));
        let known = |v: String| if v.is_empty() { "\u{2013}".into() } else { v };
        match item {
            Item::Cpu => {
                let (c, n) = (&p.cpu_is, p.counts);
                let base = c.base_mhz as f32 / 1000.0;
                vec![
                    ("Speed", if p.speed > 0.0 { format!("{:.2} GHz", base * p.speed / 100.0) } else { "\u{2013}".into() }),
                    ("Base speed", format!("{base:.2} GHz")),
                    ("Up for", up(p.up)),
                    ("Processes", n.processes.to_string()),
                    ("Threads running", n.threads.to_string()),
                    ("Handles", n.handles.to_string()),
                    ("Cores / threads", format!("{} / {}", c.cores, p.cores.len())),
                    ("Sockets", c.sockets.to_string()),
                    ("Virtualisation", if c.virtualisation { "On" } else { "Off" }.into()),
                    ("Level 1 cache", size(c.cache[0] as f64)),
                    ("Level 2 cache", size(c.cache[1] as f64)),
                    ("Level 3 cache", size(c.cache[2] as f64)),
                ]
            }
            Item::Memory => {
                let (m, n) = (&p.memory_is, p.counts);
                vec![
                    ("In use", size(p.used as f64)),
                    ("Available", size(p.total.saturating_sub(p.used) as f64)),
                    ("Committed", of(p.committed, n.limit)),
                    ("Cached", size(n.cached as f64)),
                    ("Paged pool", size(n.paged as f64)),
                    ("Non-paged pool", size(n.nonpaged as f64)),
                    ("Speed", known(if m.speed > 0 { format!("{} MT/s", m.speed) } else { String::new() })),
                    ("Slots used", known(if m.slots > 0 { format!("{} of {}", m.used_slots, m.slots) } else { String::new() })),
                    ("Kept by hardware", size(m.installed.saturating_sub(p.total) as f64)),
                ]
            }
            Item::Disk(id) => p.disks.iter().find(|d| d.id == id).map_or_else(Vec::new, |d| {
                vec![
                    ("Active time", format!("{:.0}%", d.line.last())),
                    ("Average response", format!("{:.1} ms", d.response)),
                    ("Kind", d.drive.kind.into()),
                    ("Read", rate(d.read)),
                    ("Write", rate(d.out)),
                    ("Capacity", size(d.drive.size as f64)),
                ]
            }),
            Item::Net(id) => p.nets.iter().find(|n| n.id == id).map_or_else(Vec::new, |n| {
                let v4 = n.addresses.iter().find(|a| a.contains('.')).cloned();
                let v6 = n.addresses.iter().find(|a| a.contains(':')).cloned();
                vec![
                    ("Receiving", rate(n.line.last())),
                    ("Sending", rate(n.out)),
                    ("Link speed", link(n.link)),
                    ("Kind", n.kind.into()),
                    ("IPv4 address", known(v4.unwrap_or_default())),
                    ("IPv6 address", known(v6.unwrap_or_default())),
                ]
            }),
            Item::Card(i) => p.cards.get(i).map_or_else(Vec::new, |c| {
                vec![
                    ("Busy", format!("{:.0}%", c.busy)),
                    ("Own memory", of(c.used, c.total)),
                    ("Shared memory", of(c.shared_used, c.shared_total)),
                    ("Temperature", known(c.heat.map_or_else(String::new, |t| format!("{t:.0} \u{00b0}C")))),
                ]
            }),
        }
    }

    pub fn choose(&mut self, item: Item) {
        if item == self.item {
            return;
        }
        self.item = item;
        self.scroll[self.tab as usize] = 0.0;
        self.ui.put(id("perf-big"), 0, 0.0);
    }

    pub(super) fn performance(&mut self, r: Rect) {
        let items = self.items();
        if !items.contains(&self.item) {
            self.item = Item::Cpu;
        }
        let top = NAV + 36.0;
        let detail = Rect::new(r.x + 16.0 + LIST + 16.0, top, r.w - LIST - 48.0, r.h - top);
        self.room = detail;
        self.large(detail);
        // The list at the left.
        let ui = &self.ui;
        ui.paint.plate(Rect::new(r.x, 0.0, r.w, top), 0.0, ui.ink.page);
        ui.paint.text(Rect::new(r.x + 20.0, NAV - 22.0, 200.0, 36.0), "Performance", 17.0, Weight::Bold, Side::Left, ui.ink.text);
        let high = (ENTRY_HIGH).min((r.h - top - 8.0) / items.len().max(1) as f32);
        let spot = |i: usize| Rect::new(r.x + 16.0, top + high * i as f32, LIST, high);
        let now = items.iter().position(|i| *i == self.item).unwrap_or(0);
        let at = ui.length(id("perf-pick"), 0, spot(now).y, 0.34, 0.85);
        ui.paint.plate(apart(Rect { y: at, ..spot(now) }), 14.0, ui.ink.pick);
        let mut go = None;
        self.stops.extend((0..items.len()).map(spot));
        for (i, &item) in items.iter().enumerate() {
            let Some(s) = self.shown(item) else { continue };
            let a = spot(i);
            let t = ui.touch(id(("perf", i)), a);
            if i != now {
                ui.paint.plate(apart(a), 14.0, faded(ui.ink.hover, t.wash));
            }
            let tint = metric_color(metric_of(item), ui.dark());
            graph(ui, small_graph(a), s.line, s.most, tint);
            let words = a.x + 72.0;
            ui.paint.text(Rect::new(words, a.center().y - 18.0, a.right() - words - 6.0, 18.0), &s.name, 13.5, Weight::Bold, Side::Left, ui.ink.text);
            ui.paint.text(Rect::new(words, a.center().y + 1.0, a.right() - words - 6.0, 16.0), &s.value, 12.0, Weight::Regular, Side::Left, tint);
            if t.clicked {
                go = Some((item, small_graph(a)));
            }
        }
        if let Some((item, from)) = go {
            self.grew = from;
            self.choose(item);
        }
    }

    /// The chosen one: its graph, what else is drawn of it, and its facts.
    fn large(&mut self, r: Rect) {
        let off = self.scrolled(r.h);
        let item = self.item;
        let k = self.ui.spring_from(id("perf-big"), 0, 0.0, 1.0, 0.36, 0.9).clamp(0.0, 1.0);
        let facts = self.facts(item);
        let Some(s) = self.shown(item) else { return };
        let ui = &self.ui;
        let tint = metric_color(metric_of(item), ui.dark());
        let mut y = r.y - off;
        ui.paint.text(Rect::new(r.x, y, r.w * 0.5, 30.0), &s.name, 22.0, Weight::Bold, Side::Left, ui.ink.text);
        ui.paint.text(Rect::new(r.x + r.w * 0.5, y, r.w * 0.5, 30.0), &s.value, 22.0, Weight::Bold, Side::Right, tint);
        ui.paint.text(Rect::new(r.x, y + 30.0, r.w, 20.0), &s.what, 13.0, Weight::Regular, Side::Left, ui.ink.second);
        y += 58.0;
        let card = Rect::new(r.x, y, r.w, BIG);
        // It grows out of the small one in the list.
        let full = card.grown(-14.0);
        let from = if self.grew.w > 0.0 { self.grew } else { full };
        let mix = |a: f32, b: f32| a + (b - a) * k;
        let at = Rect::new(mix(from.x, full.x), mix(from.y, full.y), mix(from.w, full.w), mix(from.h, full.h));
        ui.paint.plate(card, 22.0, faded(ui.ink.card, k));
        graph(ui, at, s.line, s.most, tint);
        if let Some(second) = s.second {
            trace(ui, at, second, s.most, faded(tint, 0.55));
        }
        if ui.touch(id("perf-open"), card).clicked && self.double((u32::MAX, 0)) {
            self.act.push(Do::Mini(true));
        }
        let ui = &self.ui;
        let perf = &self.perf;
        y += BIG + 10.0;
        if item == Item::Cpu {
            y = figures(ui, r, y, &facts, k);
        }
        match item {
            Item::Cpu if !perf.cores.is_empty() => {
                let n = perf.cores.len();
                // Full rows, where the number of them can be split so.
                let most = ((r.w - 24.0) / 80.0).floor().max(1.0) as usize;
                let across = (4..=most.min(n)).rev().find(|a| n % a == 0).unwrap_or(most.min(n));
                let each = (r.w - 24.0 - 8.0 * (across - 1) as f32) / across as f32;
                let high = 14.0 + 50.0 * n.div_ceil(across) as f32;
                ui.paint.plate(Rect::new(r.x, y, r.w, high), 22.0, ui.ink.card);
                for (i, core) in perf.cores.iter().enumerate() {
                    let at = Rect::new(r.x + 12.0 + (each + 8.0) * (i % across) as f32, y + 10.0 + 50.0 * (i / across) as f32, each, 44.0);
                    ui.paint.text(Rect::new(at.x, at.y, at.w, 14.0), &format!("{}", i + 1), 10.5, Weight::Regular, Side::Left, ui.ink.third);
                    ui.paint.text(Rect::new(at.x, at.y, at.w, 14.0), &format!("{:.0}%", core.last()), 10.5, Weight::Bold, Side::Right, ui.ink.second);
                    graph(ui, Rect::new(at.x, at.y + 16.0, at.w, 26.0), core, 100.0, tint);
                }
                y += high + 10.0;
            }
            Item::Memory if perf.total > 0 => {
                // What is in use, what is kept ready to give back, and what is free.
                let bar = Rect::new(r.x, y, r.w, 18.0);
                let share = |v: u64| bar.w * (v as f32 / perf.total as f32).clamp(0.0, 1.0);
                let used = share(perf.used);
                let cached = share(perf.counts.cached).min(bar.w - used);
                ui.paint.plate(bar, 9.0, ui.ink.fill);
                ui.paint.plate(Rect::new(bar.x, bar.y, used + cached, bar.h), 9.0, faded(tint, 0.35));
                ui.paint.plate(Rect::new(bar.x, bar.y, used, bar.h), 9.0, tint);
                y += 28.0;
            }
            Item::Disk(n) => {
                if let Some(d) = perf.disks.iter().find(|d| d.id == n) {
                    let most = d.read_line.most().max(d.out_line.most()).max(1024.0 * 1024.0);
                    let card = Rect::new(r.x, y, r.w, 100.0);
                    ui.paint.plate(card, 22.0, ui.ink.card);
                    let words = format!("Reading and writing, up to {}", rate(most));
                    ui.paint.text(Rect::new(card.x + 14.0, card.y + 8.0, card.w - 28.0, 16.0), &words, 11.5, Weight::Regular, Side::Left, ui.ink.second);
                    let at = Rect::new(card.x + 14.0, card.y + 30.0, card.w - 28.0, 58.0);
                    graph(ui, at, &d.read_line, most, tint);
                    trace(ui, at, &d.out_line, most, faded(tint, 0.55));
                    y += 110.0;
                }
            }
            Item::Card(i) => {
                if let Some(c) = perf.cards.get(i) {
                    let each = (r.w - 10.0) / 2.0;
                    for (n, (kind, line)) in c.engines.iter().take(4).enumerate() {
                        let card = Rect::new(r.x + (each + 10.0) * (n % 2) as f32, y + 90.0 * (n / 2) as f32, each, 80.0);
                        ui.paint.plate(card, 18.0, ui.ink.card);
                        ui.paint.text(Rect::new(card.x + 14.0, card.y + 8.0, card.w - 28.0, 16.0), kind, 12.0, Weight::Regular, Side::Left, ui.ink.second);
                        ui.paint.text(Rect::new(card.x + 14.0, card.y + 8.0, card.w - 28.0, 16.0), &format!("{:.0}%", line.last()), 12.0, Weight::Bold, Side::Right, tint);
                        graph(ui, Rect::new(card.x + 14.0, card.y + 30.0, card.w - 28.0, 40.0), line, 100.0, tint);
                    }
                    y += 90.0 * c.engines.len().min(4).div_ceil(2) as f32;
                }
            }
            _ => {}
        }
        // The processor's figures stand before its many small graphs, which are long.
        if item != Item::Cpu {
            y = figures(ui, r, y, &facts, k);
        }
        self.tall = y + off - r.y;
    }

    /// The chosen one alone, in its small window.
    pub(super) fn small(&mut self, b: Rect) {
        let Some(s) = self.shown(self.item) else {
            self.item = Item::Cpu;
            return;
        };
        let ui = &self.ui;
        let tint = metric_color(metric_of(self.item), ui.dark());
        ui.paint.text(Rect::new(14.0, 8.0, b.w - 130.0, 22.0), &s.name, 14.0, Weight::Bold, Side::Left, ui.ink.text);
        ui.paint.text(Rect::new(b.w - 150.0, 8.0, 108.0, 22.0), &s.value, 14.0, Weight::Bold, Side::Right, tint);
        graph(ui, Rect::new(14.0, 36.0, b.w - 28.0, b.h - 66.0), s.line, s.most, tint);
        if let Some(second) = s.second {
            trace(ui, Rect::new(14.0, 36.0, b.w - 28.0, b.h - 66.0), second, s.most, faded(tint, 0.55));
        }
        let p = &self.perf;
        // Each in a column of its own, so that one that grows by a digit moves nothing.
        let card = p.cards.first().map(|c| ("GPU", c.busy));
        let all = [Some(("CPU", p.cpu.last())), Some(("Memory", p.memory.last())), card];
        let each = (b.w - 28.0) / 3.0;
        for (i, (name, value)) in all.into_iter().flatten().enumerate() {
            ui.paint.text(Rect::new(14.0 + each * i as f32, b.h - 26.0, each, 18.0), &format!("{name} {value:.0}%"), 11.5, Weight::Regular, Side::Left, ui.ink.second);
        }
        let close = Rect::new(b.w - 36.0, 6.0, 28.0, 28.0);
        let t = ui.touch(id("mini-close"), close);
        ui.paint.plate(close, 14.0, faded(ui.ink.hover, t.wash));
        ui.paint.icon(close.center(), Icon::Close, 10.0, ui.ink.second, t.t);
        if t.clicked {
            self.act.push(Do::Mini(false));
        }
    }
}

/// Three to a row; a long one has two places. Gives where they end.
fn figures(ui: &Ui, r: Rect, y: f32, facts: &[(&str, String)], k: f32) -> f32 {
    let each = r.w / 3.0;
    let mut place = 0_usize;
    for (name, value) in facts {
        let wide = if ui.paint.width(value, 16.0, Weight::Bold) > each - 8.0 { 2 } else { 1 };
        if place % 3 + wide > 3 {
            place += 3 - place % 3;
        }
        let at = Rect::new(r.x + each * (place % 3) as f32 + 4.0, y + 6.0 + FACT * (place / 3) as f32, each * wide as f32 - 8.0, FACT);
        place += wide;
        ui.paint.text(Rect::new(at.x, at.y, at.w, 16.0), name, 11.5, Weight::Regular, Side::Left, faded(ui.ink.second, k));
        let long = ui.paint.width(value, 16.0, Weight::Bold) > at.w;
        ui.paint.text(Rect::new(at.x, at.y + 17.0, at.w, 22.0), value, if long { 12.0 } else { 16.0 }, Weight::Bold, Side::Left, faded(ui.ink.text, k));
    }
    y + 14.0 + FACT * place.div_ceil(3) as f32
}

/// Where the small graph stands in a line of the list.
fn small_graph(a: Rect) -> Rect {
    Rect::new(a.x + 8.0, a.center().y - 16.0, 54.0, 32.0)
}

/// Days, hours, minutes and seconds.
fn up(seconds: u64) -> String {
    let (d, h, m, s) = (seconds / 86400, seconds / 3600 % 24, seconds / 60 % 60, seconds % 60);
    if d > 0 { format!("{d}:{h:02}:{m:02}:{s:02}") } else { format!("{h}:{m:02}:{s:02}") }
}

/// A link's speed, which is counted in bits.
fn link(bits: u64) -> String {
    match bits {
        0 | u64::MAX => "\u{2013}".into(),
        b if b >= 1_000_000_000 => format!("{} Gbit/s", (b as f64 / 1e8).round() / 10.0),
        b => format!("{} Mbit/s", (b as f64 / 1e5).round() / 10.0),
    }
}

fn points(r: Rect, line: &Line, most: f32) -> Vec<Point> {
    let n = line.0.len();
    let step = r.w / (n.max(8) - 1) as f32;
    line.0.iter().enumerate().map(|(i, v)| point(r.right() - step * (n - 1 - i) as f32, r.bottom() - 1.0 - (r.h - 2.0) * (v / most.max(1.0)).clamp(0.0, 1.0))).collect()
}

/// A line alone, for a second figure in the same graph.
fn trace(ui: &Ui, r: Rect, line: &Line, most: f32, ink: ui::ink::Rgba) {
    if line.0.len() > 1 {
        ui.paint.stroke(&points(r, line, most), 1.4, ink);
    }
}

/// The last minute as a line with its ground filled, the newest at the right.
fn graph(ui: &Ui, r: Rect, line: &Line, most: f32, tint: ui::ink::Rgba) {
    ui.paint.hairline(r.x, r.right(), r.bottom() - 0.5, ui.ink.line);
    ui.paint.hairline(r.x, r.right(), r.y + r.h / 2.0, faded(ui.ink.line, 0.5));
    let n = line.0.len();
    if n < 2 {
        return;
    }
    let mut shape = points(r, line, most);
    let (from, to) = (shape[0].x, shape[n - 1].x);
    shape.push(point(to, r.bottom()));
    shape.push(point(from, r.bottom()));
    ui.paint.shape(&shape, faded(tint, 0.18));
    shape.truncate(n);
    ui.paint.stroke(&shape, 1.6, tint);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times_and_speeds_in_words() {
        assert_eq!((up(59), up(3_723), up(90_061)), ("0:00:59".into(), "1:02:03".into(), "1:01:01:01".into()));
        assert_eq!((link(0), link(2_500_000_000), link(866_700_000)), ("\u{2013}".into(), "2.5 Gbit/s".into(), "866.7 Mbit/s".into()));
    }

    #[test]
    fn early_charts_fill_width_and_anchor_right() {
        let r = Rect::new(10.0, 20.0, 140.0, 100.0);
        let mut line = Line::default();
        for v in [10.0, 20.0, 30.0, 40.0] {
            line.push(v);
        }
        let pts = points(r, &line, 100.0);
        assert_eq!(pts.len(), 4);
        assert!((pts[3].x - r.right()).abs() < 0.01, "anchored right");
        assert!((pts[0].x - (r.right() - 140.0 * 3.0 / 7.0)).abs() < 0.01);
        for v in 0..8 {
            line.push(v as f32);
        }
        let full = points(r, &line, 100.0);
        assert!((full[0].x - r.x).abs() < 0.01, "fills width from 8 samples on");
        assert!((full.last().unwrap().x - r.right()).abs() < 0.01);
    }
}

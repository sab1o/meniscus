//! The last minute of the PC: a list of what it is made of, each with a small graph, and the chosen
//! one large, with all Windows tells of it. The large graph bends from one into the next. The same
//! chosen one can stand in a small window of its own.

use super::*;
use crate::tasks::perf::{Line, Part};

const LIST: f32 = 204.0;
/// How much stands above the large graph.
pub(super) const HEAD: f32 = 66.0;
const ENTRY_HIGH: f32 = 66.0;
/// A large number with its name, and a line of the list beside them.
const FIGURE: f32 = 58.0;
const FACT: f32 = 25.0;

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

/// What is drawn of one: its name, what it is, what the list tells of it, its line, what that is and its top, and a
/// second line with its name.
struct Shown<'a> {
    name: String,
    what: String,
    tells: [String; 2],
    line: &'a Line,
    of: &'static str,
    most: f32,
    second: Option<(&'static str, &'a Line)>,
}

/// The lines in the large graph as they stand there: of 1, in their colour, and how much of a second one there is.
#[derive(Clone, Default)]
pub(super) struct Curve {
    first: Line,
    second: Line,
    seen: f32,
    tint: ui::ink::Rgba,
}

impl Curve {
    fn of(s: &Shown, tint: ui::ink::Rgba) -> Self {
        let part = |l: &Line| Line(l.0.iter().map(|v| (v / s.most.max(1.0)).clamp(0.0, 1.0)).collect());
        let second = s.second.map(|l| part(l.1));
        Self { first: part(s.line), seen: if second.is_some() { 1.0 } else { 0.0 }, second: second.unwrap_or_default(), tint }
    }

    /// So far on its way to another one: every point of it goes straight up or down.
    fn toward(&self, to: &Self, k: f32) -> Self {
        let mix = |a: f32, b: f32| a + (b - a) * k;
        let line = |a: &Line, b: &Line| {
            let early = b.0.len() as isize - a.0.len() as isize;
            let was = |i: usize| a.0.get(usize::try_from(i as isize - early).ok()?).copied();
            Line(b.0.iter().enumerate().map(|(i, v)| mix(was(i).unwrap_or(0.0), *v)).collect())
        };
        let second = match (self.seen > 0.0, to.seen > 0.0) {
            (true, true) => line(&self.second, &to.second),
            (true, false) => self.second.clone(),
            _ => to.second.clone(),
        };
        let tint = if self.first.0.is_empty() { to.tint } else { ui::ink::mixed(self.tint, to.tint, k) };
        Self { first: line(&self.first, &to.first), second, seen: mix(self.seen, to.seen), tint }
    }
}

/// Large numbers, and smaller ones in a list, each with its name.
struct Facts {
    large: Vec<(&'static str, String)>,
    small: Vec<(&'static str, String)>,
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
            Item::Cpu => Shown {
                name: "Processor".into(),
                what: p.cpu_is.name.clone(),
                tells: [format!("{:.0}%", p.cpu.last()), self.speed().unwrap_or_default()],
                line: &p.cpu,
                of: "Busy",
                most: 100.0,
                second: Some(("Kernel", &p.kernel)),
            },
            Item::Memory => Shown {
                name: "Memory".into(),
                what: size(p.total as f64),
                tells: [of(p.used, p.total), format!("{:.0}%", p.memory.last())],
                line: &p.memory,
                of: "In use",
                most: 100.0,
                second: None,
            },
            Item::Disk(id) => {
                let d = &p.disks[part(&p.disks, id)?];
                Shown {
                    name: d.name.clone(),
                    what: d.drive.model.clone(),
                    tells: [format!("{:.0}% busy", d.line.last()), d.drive.kind.into()],
                    line: &d.line,
                    of: "Active time",
                    most: 100.0,
                    second: None,
                }
            }
            Item::Net(id) => {
                let n = &p.nets[part(&p.nets, id)?];
                let most = n.line.most().max(n.out_line.most()).max(128.0 * 1024.0);
                let tells = [format!("\u{2193} {}", rate(n.line.last())), format!("\u{2191} {}", rate(n.out))];
                Shown { name: n.name.clone(), what: n.device.clone(), tells, line: &n.line, of: "Receiving", most, second: Some(("Sending", &n.out_line)) }
            }
            Item::Card(i) => {
                let c = p.cards.get(i)?;
                let name = if p.cards.len() > 1 { format!("Graphics {}", i + 1) } else { "Graphics".into() };
                Shown { name, what: c.name.clone(), tells: [format!("{:.0}%", c.busy), heat(c.heat)], line: &c.line, of: "Busy", most: 100.0, second: None }
            }
        })
    }

    /// How fast the processors run, once that is known.
    fn speed(&self) -> Option<String> {
        let p = &self.perf;
        (p.speed > 0.0).then(|| format!("{:.2} GHz", p.cpu_is.base_mhz as f32 / 1000.0 * p.speed / 100.0))
    }

    /// Everything Windows tells of the chosen one, as names and values.
    fn facts(&self, item: Item) -> Facts {
        let p = &self.perf;
        let known = |v: String| if v.is_empty() { "\u{2013}".into() } else { v };
        let none = || Facts { large: Vec::new(), small: Vec::new() };
        match item {
            Item::Cpu => {
                let (c, n) = (&p.cpu_is, p.counts);
                Facts {
                    large: vec![
                        ("Busy", format!("{:.0}%", p.cpu.last())),
                        ("Speed", known(self.speed().unwrap_or_default())),
                        ("Processes", n.processes.to_string()),
                        ("Threads running", n.threads.to_string()),
                        ("Handles", n.handles.to_string()),
                        ("Up for", up(p.up)),
                    ],
                    small: vec![
                        ("Kernel", format!("{:.0}%", p.kernel.last())),
                        ("Base speed", format!("{:.2} GHz", c.base_mhz as f32 / 1000.0)),
                        ("Cores / threads", format!("{} / {}", c.cores, p.cores.len())),
                        ("Sockets", c.sockets.to_string()),
                        ("Virtualisation", if c.virtualisation { "On" } else { "Off" }.into()),
                        ("Level 1 cache", size(c.cache[0] as f64)),
                        ("Level 2 cache", size(c.cache[1] as f64)),
                        ("Level 3 cache", size(c.cache[2] as f64)),
                    ],
                }
            }
            Item::Memory => {
                let (m, n) = (&p.memory_is, p.counts);
                Facts {
                    large: vec![
                        ("In use", size(p.used as f64)),
                        ("Available", size(p.total.saturating_sub(p.used) as f64)),
                        ("Cached", size(n.cached as f64)),
                        ("Speed", known(if m.speed > 0 { format!("{} MT/s", m.speed) } else { String::new() })),
                    ],
                    small: vec![
                        ("Committed", of(p.committed, n.limit)),
                        ("Paged pool", size(n.paged as f64)),
                        ("Non-paged pool", size(n.nonpaged as f64)),
                        ("Slots used", known(if m.slots > 0 { format!("{} of {}", m.used_slots, m.slots) } else { String::new() })),
                        ("Kept by hardware", size(m.installed.saturating_sub(p.total) as f64)),
                    ],
                }
            }
            Item::Disk(id) => p.disks.iter().find(|d| d.id == id).map_or_else(none, |d| Facts {
                large: vec![
                    ("Active time", format!("{:.0}%", d.line.last())),
                    ("Average response", format!("{:.1} ms", d.response)),
                    ("Read", rate(d.read)),
                    ("Write", rate(d.out)),
                ],
                small: vec![("Kind", known(d.drive.kind.into())), ("Capacity", size(d.drive.size as f64))],
            }),
            Item::Net(id) => p.nets.iter().find(|n| n.id == id).map_or_else(none, |n| {
                let v4 = n.addresses.iter().find(|a| a.contains('.')).cloned();
                let v6 = n.addresses.iter().find(|a| a.contains(':')).cloned();
                Facts {
                    large: vec![("Receiving", rate(n.line.last())), ("Sending", rate(n.out))],
                    small: vec![
                        ("Link speed", link(n.link)),
                        ("Kind", n.kind.into()),
                        ("IPv4 address", known(v4.unwrap_or_default())),
                        ("IPv6 address", known(v6.unwrap_or_default())),
                    ],
                }
            }),
            Item::Card(i) => p.cards.get(i).map_or_else(none, |c| Facts {
                large: vec![("Busy", format!("{:.0}%", c.busy)), ("Temperature", known(heat(c.heat)))],
                small: vec![("Own memory", of(c.used, c.total)), ("Shared memory", of(c.shared_used, c.shared_total))],
            }),
        }
    }

    pub fn choose(&mut self, item: Item) {
        if item == self.item {
            return;
        }
        self.item = item;
        self.before = self.curve.clone();
        self.scroll[self.tab as usize] = 0.0;
        self.ui.put(id("perf-big"), 0, 0.0);
    }

    pub(super) fn performance(&mut self, r: Rect) {
        let items = self.items();
        if !items.contains(&self.item) {
            self.choose(Item::Cpu);
        }
        let top = NAV + 36.0;
        self.ui.paint.plate(Rect::new(r.x + 16.0 + LIST + 15.0, top, 1.0, r.bottom() - top), 0.0, faded(self.ui.ink.line, 0.8));
        let detail = Rect::new(r.x + 16.0 + LIST + 34.0, top, r.w - LIST - 66.0, r.h - top);
        self.room = detail;
        self.large(detail);
        // The list at the left.
        let ui = &self.ui;
        ui.paint.plate(Rect::new(r.x, 0.0, r.w, top), 0.0, ui.ink.page);
        self.edges(detail, self.ui.spring_now(id(("scroll", self.tab as u8)), 0));
        ui.paint.text(self.title_at(r), "Performance", NAME, Weight::Bold, Side::Left, ui.ink.text);
        let high = (ENTRY_HIGH).min((r.h - top - 8.0) / items.len().max(1) as f32);
        let spot = |i: usize| Rect::new(r.x + 16.0, top + high * i as f32, LIST, high);
        let now = items.iter().position(|i| *i == self.item).unwrap_or(0);
        let at = ui.length(id("perf-pick"), 0, spot(now).y, 0.34, 0.85);
        ui.paint.plate(apart(Rect { y: at, ..spot(now) }), 16.0, ui.ink.pick);
        let mut go = None;
        self.stops.extend((0..items.len()).map(spot));
        for (i, &item) in items.iter().enumerate() {
            let Some(s) = self.shown(item) else { continue };
            let a = spot(i);
            let t = ui.touch(id(("perf", i)), a);
            if i != now {
                ui.paint.plate(apart(a), 16.0, faded(ui.ink.hover, t.wash));
            }
            let tint = metric_color(metric_of(item), ui.dark());
            let small = small_graph(a);
            frame(ui, small, 8.0, None, 1.0);
            graph(ui, inside(small), s.line, s.most, tint);
            let x = small.right() + 11.0;
            let line = |y: f32, h: f32| Rect::new(x, y, a.right() - x - 6.0, h);
            // Where there are so many that each is low, its first figure is enough.
            let tells = s.tells.iter().filter(|t| !t.is_empty()).take(if a.h > 56.0 { 2 } else { 1 });
            let mut y = a.center().y - 9.5 - 8.0 * tells.clone().count() as f32;
            ui.paint.text(line(y, 19.0), &s.name, 14.0, Weight::Bold, Side::Left, ui.ink.text);
            y += 19.0;
            for words in tells {
                ui.paint.text(line(y, 16.0), words, 12.0, Weight::Regular, Side::Left, ui.ink.second);
                y += 16.0;
            }
            if t.clicked {
                go = Some(item);
            }
        }
        if let Some(item) = go {
            self.choose(item);
        }
    }

    /// The chosen one: its graph, what else is drawn of it, and its facts.
    fn large(&mut self, r: Rect) {
        let off = self.scrolled(r.h);
        let item = self.item;
        let k = self.ui.spring_from(id("perf-big"), 0, 0.0, 1.0, 0.34, 1.0).clamp(0.0, 1.0);
        let facts = self.facts(item);
        let Some(s) = self.shown(item) else { return };
        let ui = &self.ui;
        let tint = metric_color(metric_of(item), ui.dark());
        // Its words come once those that stood there are gone.
        let late = ((k - 0.5) / 0.5).clamp(0.0, 1.0);
        let mut y = r.y - off;
        ui.paint.text(Rect::new(r.x, y, r.w, 36.0), &s.name, 28.0, Weight::Bold, Side::Left, faded(ui.ink.text, late));
        let named = ui.paint.width(&s.name, 28.0, Weight::Bold) + 20.0;
        ui.paint.text(Rect::new(r.x + named, y + 9.0, r.w - named, 20.0), &s.what, 14.0, Weight::Regular, Side::Right, faded(ui.ink.second, late));
        y += 42.0;
        // What the lines are, and how high the top is.
        let key = |x: f32, words: &str, second: bool| {
            let line = [point(x, y + 9.0), point(x + 16.0, y + 9.0)];
            if second { ui.paint.dashed(&line, 1.5, faded(tint, late)) } else { ui.paint.stroke(&line, 2.0, faded(tint, late)) };
            ui.paint.text(Rect::new(x + 22.0, y, r.w / 2.0, 18.0), words, 12.0, Weight::Regular, Side::Left, faded(ui.ink.second, late));
            x + 22.0 + ui.paint.width(words, 12.0, Weight::Regular) + 16.0
        };
        let x = key(r.x + 1.0, s.of, false);
        if let Some((words, _)) = s.second {
            key(x, words, true);
        }
        let most = if s.most == 100.0 { "100%".into() } else { rate(s.most) };
        ui.paint.text(Rect::new(r.x, y, r.w, 18.0), &most, 12.0, Weight::Regular, Side::Right, faded(ui.ink.second, late));
        y += 24.0;
        let card = Rect::new(r.x, y, r.w, (0.44 * r.h).clamp(190.0, 400.0).round());
        frame(ui, card, ROUND, Some(GRID), 1.0);
        // It stays in its frame and bends into the next one.
        let now = Curve::of(&s, tint);
        let curve = if k < 0.999 { self.before.toward(&now, k) } else { now };
        ui.paint.rounded(card, ROUND, 1.0, || {
            graph(ui, card, &curve.first, 1.0, curve.tint);
            if curve.seen > 0.01 {
                trace(ui, card, &curve.second, 1.0, faded(curve.tint, curve.seen));
            }
        });
        let top = card;
        y += card.h + 6.0;
        ui.paint.text(Rect::new(r.x + 2.0, y, 100.0, 16.0), "60 s", 11.5, Weight::Regular, Side::Left, ui.ink.third);
        ui.paint.text(Rect::new(r.right() - 102.0, y, 100.0, 16.0), "0", 11.5, Weight::Regular, Side::Right, ui.ink.third);
        if ui.touch(id("perf-open"), card).clicked && self.double((u32::MAX, 0)) {
            self.act.push(Do::Mini(true));
        }
        let ui = &self.ui;
        let perf = &self.perf;
        y = figures(ui, r, y + 30.0, &facts, late);
        match item {
            Item::Cpu if !perf.cores.is_empty() => {
                let n = perf.cores.len();
                // Full rows, where the number of them can be split so.
                let most = ((r.w + 10.0) / 84.0).floor().max(1.0) as usize;
                let across = (4..=most.min(n)).rev().find(|a| n % a == 0).unwrap_or(most.min(n));
                let each = (r.w - 10.0 * (across - 1) as f32) / across as f32;
                for (i, core) in perf.cores.iter().enumerate() {
                    let at = Rect::new(r.x + (each + 10.0) * (i % across) as f32, y + 66.0 * (i / across) as f32, each, 38.0);
                    frame(ui, at, 8.0, None, 1.0);
                    graph(ui, inside(at), core, 100.0, tint);
                    let words = Rect::new(at.x + 2.0, at.bottom() + 3.0, at.w - 4.0, 15.0);
                    ui.paint.text(words, &format!("{}", i + 1), 11.0, Weight::Regular, Side::Left, ui.ink.third);
                    ui.paint.text(words, &format!("{:.0}%", core.last()), 11.0, Weight::Medium, Side::Right, ui.ink.second);
                }
                y += 66.0 * n.div_ceil(across) as f32;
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
                    let words = format!("Reading and writing, up to {}", rate(most));
                    ui.paint.text(Rect::new(r.x + 1.0, y, r.w, 18.0), &words, 12.0, Weight::Regular, Side::Left, ui.ink.second);
                    let card = Rect::new(r.x, y + 24.0, r.w, 110.0);
                    frame(ui, card, ROUND, Some((GRID.0, 3)), 1.0);
                    ui.paint.rounded(card, ROUND, 1.0, || {
                        graph(ui, card, &d.read_line, most, tint);
                        trace(ui, card, &d.out_line, most, tint);
                    });
                    y += 146.0;
                }
            }
            Item::Card(i) => {
                if let Some(c) = perf.cards.get(i) {
                    let each = (r.w - 10.0) / 2.0;
                    for (n, (kind, line)) in c.engines.iter().take(4).enumerate() {
                        let at = Rect::new(r.x + (each + 10.0) * (n % 2) as f32, y + 92.0 * (n / 2) as f32, each, 54.0);
                        frame(ui, at, 10.0, None, 1.0);
                        graph(ui, inside(at), line, 100.0, tint);
                        let words = Rect::new(at.x + 2.0, at.bottom() + 4.0, at.w - 4.0, 16.0);
                        ui.paint.text(words, kind, 12.0, Weight::Regular, Side::Left, ui.ink.second);
                        ui.paint.text(words, &format!("{:.0}%", line.last()), 12.0, Weight::Medium, Side::Right, ui.ink.text);
                    }
                    y += 92.0 * c.engines.len().min(4).div_ceil(2) as f32;
                }
            }
            _ => {}
        }
        self.tall = y + off - r.y;
        (self.curve, self.card) = (curve, top);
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
        ui.paint.text(Rect::new(b.w - 150.0, 8.0, 108.0, 22.0), &if s.most == 100.0 { format!("{:.0}%", s.line.last()) } else { rate(s.line.last()) }, 14.0, Weight::Bold, Side::Right, tint);
        let card = Rect::new(14.0, 36.0, b.w - 28.0, b.h - 66.0);
        frame(ui, card, ROUND, Some((6, 4)), 1.0);
        ui.paint.rounded(card, ROUND, 1.0, || {
            graph(ui, card, s.line, s.most, tint);
            if let Some((_, second)) = s.second {
                trace(ui, card, second, s.most, tint);
            }
        });
        let p = &self.perf;
        // Each in a column of its own, so that one that grows by a digit moves nothing.
        let card = p.cards.first().map(|c| ("GPU", c.busy));
        let all = [Some(("CPU", p.cpu.last())), Some(("Memory", p.memory.last())), card];
        let each = (b.w - 28.0) / 3.0;
        for (i, (name, value)) in all.into_iter().flatten().enumerate() {
            ui.paint.text(Rect::new(14.0 + each * i as f32, b.h - 26.0, each, 18.0), &format!("{name} {value:.0}%"), 11.5, Weight::Regular, Side::Left, ui.ink.second);
        }
        let close = Rect::new(b.w - 36.0, 6.0, 28.0, 28.0);
        if ui::controls::round(ui, id("mini-close"), close, (Icon::Close, 10.5), ui::ink::white(0.0), 1.0).clicked {
            self.act.push(Do::Mini(false));
        }
    }
}

/// The large ones two or three to a row, and the list beside them, or under them where there is no room. Gives where they end.
fn figures(ui: &Ui, r: Rect, y: f32, facts: &Facts, k: f32) -> f32 {
    let beside = r.w >= 480.0;
    let numbers = if beside { (0.5 * r.w).max(r.w - 300.0) } else { r.w };
    let across = if numbers >= 390.0 { 3 } else { 2 };
    let each = numbers / across as f32;
    for (i, (name, value)) in facts.large.iter().enumerate() {
        let at = Rect::new(r.x + each * (i % across) as f32, y + FIGURE * (i / across) as f32, each - 12.0, FIGURE);
        ui.paint.text(Rect::new(at.x, at.y, at.w, 17.0), name, 12.0, Weight::Regular, Side::Left, faded(ui.ink.second, k));
        let px = (24.0 * (at.w - 6.0) / ui.paint.width(value, 24.0, Weight::Medium).max(1.0)).clamp(13.0, 24.0);
        ui.paint.text(Rect::new(at.x, at.y + 17.0, at.w, 30.0), value, px, Weight::Medium, Side::Left, faded(ui.ink.text, k));
    }
    let high = FIGURE * facts.large.len().div_ceil(across) as f32;
    let list = if beside { Rect::new(r.x + numbers + 12.0, y, r.w - numbers - 12.0, 0.0) } else { Rect::new(r.x, y + high + 4.0, r.w, 0.0) };
    for (i, (name, value)) in facts.small.iter().enumerate() {
        let at = Rect::new(list.x, list.y + FACT * i as f32, list.w, FACT);
        ui.paint.text(at, name, 13.0, Weight::Regular, Side::Left, faded(ui.ink.second, k));
        let room = at.w - ui.paint.width(name, 13.0, Weight::Regular) - 12.0;
        ui.paint.text(Rect::new(at.right() - room, at.y, room, at.h), value, 13.0, Weight::Medium, Side::Right, faded(ui.ink.text, k));
    }
    (y + high).max(list.y + FACT * facts.small.len() as f32) + 18.0
}

/// So much of so much.
fn of(used: u64, all: u64) -> String {
    format!("{} of {}", size(used as f64), size(all as f64))
}

fn heat(v: Option<f32>) -> String {
    v.map_or_else(String::new, |t| format!("{t:.0} \u{00b0}C"))
}

/// Where the small graph stands in a line of the list.
fn small_graph(a: Rect) -> Rect {
    let high = (a.h - 20.0).clamp(20.0, 46.0);
    Rect::new(a.x + 10.0, (a.center().y - high / 2.0).round(), 64.0, high)
}

/// The room for the line in a small frame: clear of its corners.
fn inside(r: Rect) -> Rect {
    Rect::new(r.x + 4.0, r.y + 4.0, r.w - 8.0, r.h - 7.0)
}

/// The ground a graph stands on, in a thin edge. `grid`: into how many parts thin lines split it, across
/// and down.
fn frame(ui: &Ui, r: Rect, radius: f32, grid: Option<(usize, usize)>, seen: f32) {
    ui.paint.plate(r, radius, faded(ui.ink.card, seen));
    if let Some((across, down)) = grid {
        let ink = faded(ui.ink.line, 0.6 * seen);
        for i in 1..across {
            ui.paint.plate(Rect::new((r.x + r.w * i as f32 / across as f32).round(), r.y, 1.0, r.h), 0.0, ink);
        }
        for i in 1..down {
            ui.paint.hairline(r.x, r.right(), (r.y + r.h * i as f32 / down as f32).round(), ink);
        }
    }
    ui.paint.ring(r.grown(-0.5), radius, 1.0, faded(ui.ink.line, seen));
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

/// From here on a graph is drawn as a curve.
const LARGE: f32 = 50.0;
/// Into how many parts a large one is split, across and down.
const GRID: (usize, usize) = (15, 8);
/// The corners of a large one.
const ROUND: f32 = 12.0;

/// A curve through all of these in a large graph. Between two of them it never goes beyond either: nothing is shown
/// that was not measured.
fn smooth(all: Vec<Point>, r: Rect) -> Vec<Point> {
    const PARTS: usize = 6;
    if r.h <= LARGE || all.len() < 3 {
        return all;
    }
    let rise: Vec<f32> = all.windows(2).map(|p| p[1].y - p[0].y).collect();
    // How steep it is at each: level at every top and foot, else no steeper than either side allows.
    let steep: Vec<f32> = (0..all.len())
        .map(|i| match (i.checked_sub(1).map(|b| rise[b]), rise.get(i)) {
            (Some(a), Some(&b)) if a * b > 0.0 => 2.0 * a * b / (a + b),
            _ => 0.0,
        })
        .collect();
    let mut out = Vec::with_capacity(all.len() * PARTS);
    for (i, p) in all.windows(2).enumerate() {
        for n in 0..PARTS {
            let t = n as f32 / PARTS as f32;
            let (t2, t3) = (t * t, t * t * t);
            let y = (2.0 * t3 - 3.0 * t2 + 1.0) * p[0].y + (t3 - 2.0 * t2 + t) * steep[i] + (3.0 * t2 - 2.0 * t3) * p[1].y + (t3 - t2) * steep[i + 1];
            out.push(point(p[0].x + (p[1].x - p[0].x) * t, y));
        }
    }
    out.extend(all.last());
    out
}

/// A line alone, for a second figure in the same graph.
fn trace(ui: &Ui, r: Rect, line: &Line, most: f32, ink: ui::ink::Rgba) {
    if line.0.len() > 1 {
        ui.paint.dashed(&smooth(points(r, line, most), r), 1.4, ink);
    }
}

/// The last minute as a line with its ground filled, the newest at the right.
fn graph(ui: &Ui, r: Rect, line: &Line, most: f32, tint: ui::ink::Rgba) {
    if line.0.len() < 2 {
        return;
    }
    let mut shape = smooth(points(r, line, most), r);
    let n = shape.len();
    let (from, to) = (shape[0].x, shape[n - 1].x);
    shape.push(point(to, r.bottom()));
    shape.push(point(from, r.bottom()));
    ui.paint.shape_fading(&shape, r, faded(tint, 0.3), faded(tint, 0.05));
    shape.truncate(n);
    ui.paint.stroke(&shape, if r.h > LARGE { 1.8 } else { 1.4 }, tint);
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
    fn a_curve_shows_nothing_that_was_not_measured() {
        let r = Rect::new(0.0, 0.0, 400.0, 200.0);
        let all: Vec<Point> = [90.0, 90.0, 10.0, 12.0, 180.0, 180.0, 60.0].iter().enumerate().map(|(i, y)| point(i as f32 * 60.0, *y)).collect();
        let curve = smooth(all.clone(), r);
        for p in all.windows(2) {
            let (least, most) = (p[0].y.min(p[1].y), p[0].y.max(p[1].y));
            assert!(curve.iter().filter(|c| c.x >= p[0].x && c.x <= p[1].x).all(|c| c.y >= least - 0.01 && c.y <= most + 0.01));
        }
        assert!(all.iter().all(|p| curve.iter().any(|c| (c.x - p.x).abs() < 0.01 && (c.y - p.y).abs() < 0.01)));
    }

    #[test]
    fn a_graph_bends_into_the_next() {
        let line = |v: &[f32]| Line(v.iter().copied().collect());
        let a = Curve { first: line(&[0.2, 0.4]), tint: [1.0; 4], ..Default::default() };
        let b = Curve { first: line(&[0.0, 1.0, 0.0]), second: line(&[0.5]), seen: 1.0, tint: [0.0; 4] };
        assert_eq!(a.toward(&b, 1.0).first.0, b.first.0);
        let half = a.toward(&b, 0.5);
        assert_eq!((half.first.0, half.seen, half.tint), (line(&[0.0, 0.6, 0.2]).0, 0.5, [0.5; 4]));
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

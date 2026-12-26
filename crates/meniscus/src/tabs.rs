//! The row of tabs at the top of a window: it is dragged, closed and added to the same way in all
//! of them.

use ui::ink::faded;
use ui::{Icon, Point, Rect, Side, Ui, Weight, id, point};

/// One tab as it is drawn. `n` stays its own for as long as it lives.
pub struct Look<'a> {
    pub n: u64,
    pub icon: Icon,
    pub name: String,
    /// Said in a hint when the name does not fit.
    pub full: &'a str,
    /// Something in it is not saved.
    pub dot: bool,
    /// What is held over it would go into it.
    pub aimed: bool,
}

pub enum Act {
    Show(usize),
    Shut(usize),
    Move(usize, usize),
    Add,
}

#[derive(Default)]
pub struct Strip {
    pub at: Vec<Rect>,
    /// The one in the hand: its number, where it was taken, how far from its left, and whether it moved.
    held: Option<(u64, Point, f32, bool)>,
    /// Those drawn last: their number, icon, name, place and width.
    was: Vec<(u64, Icon, String, f32, f32)>,
    /// Closed ones, still drawing in where they stood.
    gone: Vec<(u64, Icon, String, f32, f32)>,
}

impl Strip {
    /// Where the tabs and the button for one more end.
    pub fn end(&self) -> Option<f32> {
        self.at.last().map(|r| r.right() + 38.0)
    }

    /// A closed tab draws in where it stood while the others close up over it.
    fn closing(&mut self, ui: &Ui, r: Rect, tabs: &[Look]) {
        let gone = &mut self.gone;
        self.was.retain(|w| {
            let stays = tabs.iter().any(|t| t.n == w.0);
            if !stays {
                gone.push(w.clone());
            }
            stays
        });
        gone.retain(|(n, icon, name, x, wide)| {
            let k = ui.spring_from(id(("tab", *n)), 16, 1.0, 0.0, 0.2, 1.0).clamp(0.0, 1.0);
            if k < 0.02 {
                return false;
            }
            let c = Rect::new(r.x + x, r.y, wide * (0.6 + 0.4 * k), r.h);
            ui.paint.plate(c, c.h / 2.0, faded(ui.ink.hover, 0.45 * k));
            ui.paint.icon(point(c.x + 20.0, c.center().y), *icon, 14.0, faded(ui.ink.accent, k), 0.0);
            let words = Rect::new(c.x + 35.0, c.y, (c.w - 68.0).max(0.0), c.h);
            if words.w > 12.0 {
                ui.paint.text(words, name, 14.0, Weight::Medium, Side::Left, faded(ui.ink.second, k));
            }
            true
        });
    }

    pub fn draw(&mut self, ui: &Ui, r: Rect, tabs: &[Look], now: usize) -> Option<Act> {
        let n = tabs.len();
        let w = ((r.w - 44.0) / n.max(1) as f32).min(216.0);
        let p = ui.pointer;
        let mut act = None;
        // The one in the hand changes places with those it passes.
        if let Some((held, from, grab, live)) = self.held {
            match (tabs.iter().position(|t| t.n == held), p.at) {
                (Some(i), Some(at)) if p.down => {
                    let live = live || (at.x - from.x).abs() > 6.0;
                    self.held = Some((held, from, grab, live));
                    let to = (((at.x - grab - r.x) / w).round().max(0.0) as usize).min(n - 1);
                    if live && to != i {
                        act = Some(Act::Move(i, to));
                        ui.go_on(true);
                    }
                }
                _ => self.held = None,
            }
        }
        let carried = self.held.filter(|h| h.3).map(|h| h.0);
        self.closing(ui, r, tabs);
        // The one in the hand lies above the others.
        let mut turns: Vec<usize> = (0..n).collect();
        turns.sort_by_key(|i| Some(tabs[*i].n) == carried);
        let mut spots = vec![Rect::default(); n];
        for i in turns {
            let tab = &tabs[i];
            let key = id(("tab", tab.n));
            let goal = w * i as f32;
            let x = match (carried == Some(tab.n), self.held, p.at) {
                (true, Some(h), Some(at)) => {
                    let x = (at.x - h.2 - r.x).clamp(0.0, w * (n - 1) as f32);
                    ui.put(key, 10, x);
                    x
                }
                _ => ui.spring_from(key, 10, goal, goal, 0.3, 0.86),
            };
            let wide = ui.spring_from(key, 11, 40.0_f32.min(w), w, 0.3, 0.9);
            let seen = ui.spring_from(key, 12, 0.0, 1.0, 0.2, 1.0).clamp(0.0, 1.0);
            let c = Rect::new(r.x + x, r.y, (wide - 6.0).max(20.0), r.h);
            spots[i] = c;
            match self.was.iter_mut().find(|w| w.0 == tab.n) {
                Some(w) => {
                    (w.1, w.3, w.4) = (tab.icon, x, c.w);
                    if w.2 != tab.name {
                        w.2.clone_from(&tab.name);
                    }
                }
                None => self.was.push((tab.n, tab.icon, tab.name.clone(), x, c.w)),
            }
            let on = ui.spring_from(key, 13, 0.0, if i == now { 1.0 } else { 0.0 }, 0.2, 1.0).clamp(0.0, 1.0);
            let shut = Rect::around(point(c.right() - 19.0, c.center().y), 24.0, 24.0);
            let over_shut = ui.over(shut);
            let t = ui.touch(key, c);
            let aimed = ui.spring(key, 14, if tab.aimed { 1.0 } else { 0.0 }, 0.16, 1.0).clamp(0.0, 1.0);
            let round = c.h / 2.0;
            ui.paint.plate(c, round, faded(ui.ink.hover, (0.45 + 0.55 * t.wash) * (1.0 - on) * seen));
            ui.paint.plate(c, round, faded(ui.ink.pick, on * seen));
            ui.paint.plate(c, round, faded(ui.ink.accent, 0.4 * aimed));
            let ink = if i == now { ui.ink.text } else { ui.ink.second };
            ui.paint.icon(point(c.x + 20.0, c.center().y), tab.icon, 14.0, faded(ui.ink.accent, seen), t.t);
            let words = Rect::new(c.x + 35.0, c.y, (c.w - 68.0).max(0.0), c.h);
            if words.w > 12.0 {
                ui.paint.text(words, &tab.name, 14.0, Weight::Medium, Side::Left, faded(ink, seen));
            }
            if !over_shut && ui.paint.width(&tab.name, 14.0, Weight::Medium) > words.w {
                ui.hint(&t, tab.full, c);
            }
            // The dot of what is not saved makes room for the cross.
            let dot = ui.spring(key, 15, if tab.dot { 1.0 } else { 0.0 }, 0.2, 1.0).clamp(0.0, 1.0) * (1.0 - t.wash);
            ui.paint.disc(shut.center(), 4.0 * dot, faded(ui.ink.accent, dot * seen));
            ui.paint.disc(shut.center(), 11.0, faded(ui.ink.hover, if over_shut { 1.6 } else { 0.0 }));
            ui.paint.icon(shut.center(), Icon::Close, 9.0, faded(ui.ink.text, t.wash.max(0.6 * on) * (1.0 - dot) * seen), 0.0);
            if p.pressed && t.hover && !over_shut {
                // It comes forward as the button goes down: nothing waits for a click to end.
                self.held = Some((tab.n, p.at.unwrap_or_default(), p.at.map_or(0.0, |a| a.x - c.x), false));
                act = Some(Act::Show(i));
            }
            if t.clicked && over_shut {
                act = Some(Act::Shut(i));
            }
        }
        let end = spots.last().map_or(r.x, Rect::right);
        self.at = spots;
        let add = Rect::around(point(end + 22.0, r.center().y), 32.0, 32.0);
        let t = ui.touch(id("tab-add"), add);
        ui.hint(&t, "New tab", add);
        ui.paint.disc(add.center(), 16.0, faded(ui.ink.hover, t.wash));
        ui.paint.icon(add.center(), Icon::Add, 14.0, ui.ink.text, t.t);
        if t.clicked { Some(Act::Add) } else { act }
    }
}

//! Writing on a picture: pen, marker, eraser and cutting to size. Nothing touches the file until it
//! is saved.

use std::rc::Rc;
use ui::ink::Rgba;
use ui::{Point, Rect, Ui, id, point};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Tool {
    /// The words of the picture, to take.
    Text,
    Pen,
    Marker,
    Eraser,
    Crop,
}

pub const COLOURS: [Rgba; 6] = [[1.0, 0.23, 0.19, 1.0], [1.0, 0.8, 0.0, 1.0], [0.2, 0.78, 0.35, 1.0], [0.0, 0.53, 1.0, 1.0], [0.0, 0.0, 0.0, 1.0], [1.0, 1.0, 1.0, 1.0]];

/// All in pixels of the picture as it lies on the disk.
#[derive(Clone, PartialEq, Debug)]
pub struct Stroke {
    pub points: Vec<Point>,
    pub width: f32,
    pub ink: Rgba,
}

#[derive(Clone, Default)]
struct State {
    strokes: Vec<Rc<Stroke>>,
    crop: Option<Rect>,
}

/// What is burned into the picture, for another thread.
pub struct Burn {
    pub strokes: Vec<Stroke>,
    pub crop: Option<Rect>,
    pub turns: i32,
}

/// Where the picture is in the window.
#[derive(Clone, Copy)]
pub struct Map {
    /// Its middle, DIPs for each of its pixels, quarter turns, and its size.
    pub mid: Point,
    pub z: f32,
    pub turns: i32,
    pub size: (f32, f32),
}

fn quarter(p: Point, turns: i32) -> Point {
    match turns.rem_euclid(4) {
        0 => p,
        1 => point(-p.y, p.x),
        2 => point(-p.x, -p.y),
        _ => point(p.y, -p.x),
    }
}

impl Map {
    pub fn out(&self, p: Point) -> Point {
        let q = quarter(point((p.x - self.size.0 / 2.0) * self.z, (p.y - self.size.1 / 2.0) * self.z), self.turns);
        point(q.x + self.mid.x, q.y + self.mid.y)
    }

    pub fn back(&self, p: Point) -> Point {
        let z = self.z.max(1e-6);
        let q = quarter(point((p.x - self.mid.x) / z, (p.y - self.mid.y) / z), -self.turns);
        point(q.x + self.size.0 / 2.0, q.y + self.size.1 / 2.0)
    }

    pub fn rect(&self, r: Rect) -> Rect {
        let (a, b) = (self.out(point(r.x, r.y)), self.out(point(r.right(), r.bottom())));
        Rect::new(a.x.min(b.x), a.y.min(b.y), (a.x - b.x).abs(), (a.y - b.y).abs())
    }
}

pub struct Marks {
    pub tool: Tool,
    /// Of the pen and of the marker.
    colours: [usize; 2],
    now: State,
    /// What was before, and what was taken back.
    past: Vec<State>,
    ahead: Vec<State>,
    live: Option<Stroke>,
    /// Pulled at the frame: which sides move, where the hand was, and the frame then.
    pull: Option<([bool; 4], Point, Rect)>,
}

impl Marks {
    pub fn new(tool: Tool) -> Self {
        Self { tool, colours: [0, 1], now: State::default(), past: Vec::new(), ahead: Vec::new(), live: None, pull: None }
    }

    pub fn changed(&self) -> bool {
        !self.past.is_empty()
    }

    pub fn can(&self) -> (bool, bool) {
        (!self.past.is_empty(), !self.ahead.is_empty())
    }

    pub fn colour(&self) -> usize {
        self.colours[usize::from(self.tool == Tool::Marker)]
    }

    pub fn set_colour(&mut self, i: usize) {
        self.colours[usize::from(self.tool == Tool::Marker)] = i;
    }

    fn step(&mut self) {
        self.past.push(self.now.clone());
        self.ahead.clear();
    }

    pub fn undo(&mut self) {
        if let Some(s) = self.past.pop() {
            self.ahead.push(std::mem::replace(&mut self.now, s));
        }
    }

    pub fn redo(&mut self) {
        if let Some(s) = self.ahead.pop() {
            self.past.push(std::mem::replace(&mut self.now, s));
        }
    }

    pub fn burn(&self, turns: i32) -> Burn {
        Burn { strokes: self.now.strokes.iter().map(|s| (**s).clone()).collect(), crop: self.now.crop, turns: turns.rem_euclid(4) }
    }

    /// What the hand does. `free`: it is not on the glass.
    pub fn hand(&mut self, ui: &Ui, map: &Map, free: bool) {
        let p = ui.pointer;
        let Some(at) = p.at else { return };
        let on = map.back(at);
        let press = p.pressed && free;
        match self.tool {
            Tool::Text => {}
            Tool::Pen | Tool::Marker => {
                if press {
                    // As thick on the screen at any size of the picture.
                    let (wide, mut ink) = (if self.tool == Tool::Pen { 4.0 } else { 20.0 }, COLOURS[self.colour()]);
                    ink[3] = if self.tool == Tool::Pen { 1.0 } else { 0.4 };
                    self.live = Some(Stroke { points: vec![on], width: wide / map.z.max(1e-6), ink });
                } else if let Some(s) = &mut self.live
                    && s.points.last().is_some_and(|l| (l.x - on.x).abs() + (l.y - on.y).abs() > 1.2 / map.z.max(1e-6))
                {
                    s.points.push(on);
                }
                if !p.down && let Some(s) = self.live.take() {
                    self.step();
                    self.now.strokes.push(Rc::new(s));
                }
            }
            Tool::Eraser => {
                if p.down && free {
                    let near = 9.0 / map.z.max(1e-6);
                    let hit = |s: &Rc<Stroke>| {
                        let reach = near + s.width / 2.0;
                        s.points.len() == 1 && apart(on, s.points[0], s.points[0]) < reach || s.points.windows(2).any(|w| apart(on, w[0], w[1]) < reach)
                    };
                    if self.now.strokes.iter().any(hit) {
                        self.step();
                        self.now.strokes.retain(|s| !hit(s));
                    }
                }
            }
            Tool::Crop => self.pull(p.down, press, at, on, map),
        }
    }

    fn whole(map: &Map) -> Rect {
        Rect::new(0.0, 0.0, map.size.0, map.size.1)
    }

    /// Which sides of the frame a point of the window is on: left, top, right, bottom.
    fn sides(&self, at: Point, map: &Map) -> [bool; 4] {
        const NEAR: f32 = 14.0;
        let r = map.rect(self.now.crop.unwrap_or(Self::whole(map)));
        let inside = at.x > r.x - NEAR && at.x < r.right() + NEAR && at.y > r.y - NEAR && at.y < r.bottom() + NEAR;
        [(at.x - r.x).abs() < NEAR, (at.y - r.y).abs() < NEAR, (at.x - r.right()).abs() < NEAR, (at.y - r.bottom()).abs() < NEAR].map(|s| s && inside)
    }

    /// The frame is moved in the window, where left is left however the picture is turned.
    fn pull(&mut self, down: bool, press: bool, at: Point, on: Point, map: &Map) {
        let whole = Self::whole(map);
        let frame = self.now.crop.unwrap_or(whole);
        if press {
            let mut sides = self.sides(at, map);
            let within = on.x > frame.x && on.x < frame.right() && on.y > frame.y && on.y < frame.bottom();
            let mut from = map.rect(frame);
            if sides == [false; 4] && (!within || frame == whole) {
                // A new one is drawn from here.
                from = Rect::new(at.x, at.y, 0.0, 0.0);
                sides = [false, false, true, true];
            }
            self.pull = Some((sides, at, from));
            self.step();
        }
        let Some((sides, was, f)) = self.pull else { return };
        let (dx, dy) = (at.x - was.x, at.y - was.y);
        if (dx, dy) != (0.0, 0.0) {
            let all = sides == [false; 4];
            let by = |on: bool, d: f32| if on || all { d } else { 0.0 };
            let limit = map.rect(whole);
            let (mut l, mut t, mut r, mut b) = (f.x + by(sides[0], dx), f.y + by(sides[1], dy), f.right() + by(sides[2], dx), f.bottom() + by(sides[3], dy));
            if all {
                let (sx, sy) = ((limit.x - l).max(0.0) + (limit.right() - r).min(0.0), (limit.y - t).max(0.0) + (limit.bottom() - b).min(0.0));
                (l, r, t, b) = (l + sx, r + sx, t + sy, b + sy);
            }
            let (l, r) = (l.min(r).max(limit.x), l.max(r).min(limit.right()));
            let (t, b) = (t.min(b).max(limit.y), t.max(b).min(limit.bottom()));
            if r - l > 6.0 && b - t > 6.0 {
                let (p, q) = (map.back(point(l, t)), map.back(point(r, b)));
                let (x, y) = (p.x.min(q.x).round(), p.y.min(q.y).round());
                self.now.crop = Some(Rect::new(x, y, (p.x.max(q.x).round() - x).max(1.0), (p.y.max(q.y).round() - y).max(1.0)));
            }
        }
        if !down {
            self.pull = None;
            if self.past.last().is_some_and(|s| s.crop == self.now.crop) {
                self.past.pop();
            }
        }
    }

    pub fn draw(&self, ui: &Ui, map: &Map) {
        for s in self.now.strokes.iter().map(Rc::as_ref).chain(&self.live) {
            let points: Vec<Point> = s.points.iter().map(|p| map.out(*p)).collect();
            ui.paint.stroke(&points, s.width * map.z, s.ink);
        }
        // Cutting comes and goes like the rest: the dim deepens and the corners grow.
        let k = ui.spring(id("view-crop"), 0, if self.tool == Tool::Crop { 1.0 } else { 0.0 }, 0.26, 1.0).clamp(0.0, 1.0);
        let crop = self.now.crop;
        if crop.is_none() && k < 0.004 {
            return;
        }
        let (all, r) = (map.rect(Self::whole(map)), map.rect(crop.unwrap_or(Self::whole(map))));
        let dim = if crop.is_some() { 0.8 } else { 0.0 };
        let shade = [0.0, 0.0, 0.0, dim + (0.55 - dim) * k];
        for side in [
            Rect::new(all.x, all.y, all.w, r.y - all.y),
            Rect::new(all.x, r.bottom(), all.w, all.bottom() - r.bottom()),
            Rect::new(all.x, r.y, r.x - all.x, r.h),
            Rect::new(r.right(), r.y, all.right() - r.right(), r.h),
        ] {
            ui.paint.plate(side, 0.0, shade);
        }
        if k > 0.004 {
            let white = ui::ink::faded(ui::ink::WHITE, k);
            ui.paint.ring(r, 0.0, 1.5, white);
            let (l, w) = (22.0_f32.min(r.shorter() / 3.0) * (0.5 + 0.5 * k), 4.0);
            for (x, y, dx, dy) in [(r.x, r.y, 1.0, 1.0), (r.right(), r.y, -1.0, 1.0), (r.right(), r.bottom(), -1.0, -1.0), (r.x, r.bottom(), 1.0, -1.0)] {
                ui.paint.stroke(&[point(x + dx * l, y), point(x, y), point(x, y + dy * l)], w, white);
            }
        }
    }
}

/// How far a point is from the line between two others.
fn apart(p: Point, a: Point, b: Point) -> f32 {
    let (dx, dy) = (b.x - a.x, b.y - a.y);
    let long = dx * dx + dy * dy;
    let t = if long > 0.0 { (((p.x - a.x) * dx + (p.y - a.y) * dy) / long).clamp(0.0, 1.0) } else { 0.0 };
    ((p.x - a.x - dx * t).powi(2) + (p.y - a.y - dy * t).powi(2)).sqrt()
}

impl Burn {
    /// The picture with all of it, cut and turned. For any thread with COM.
    pub fn over(&self, px: &[u8], w: u32, h: u32) -> windows_core::Result<(Vec<u8>, u32, u32)> {
        let mut out = if self.strokes.is_empty() {
            px.to_vec()
        } else {
            let mut ui = Ui::new(&render::Device::new()?, (w, h), 1.0, true)?;
            let picture = ui.board.upload(w, h, px)?;
            ui.advance(0.0);
            ui.begin();
            ui.paint.turned(ui.board.bounds().center(), (w as f32, h as f32), 0.0, &picture, true);
            for s in &self.strokes {
                ui.paint.stroke(&s.points, s.width, s.ink);
            }
            ui.end()?;
            ui.board.read()?
        };
        let (mut w, mut h) = (w, h);
        if let Some(c) = self.crop
            && let Some(p) = crate::snip::picture::Picture::cut((w, h), (c.x, c.y, c.w, c.h), &[], |b| crate::snip::picture::part_of(&out, w, b))
        {
            (out, w, h) = (p.px, p.w, p.h);
        }
        // Files hold colours that are not multiplied by how clear they are.
        for p in out.chunks_exact_mut(4).filter(|p| p[3] != 255 && p[3] != 0) {
            let a = u32::from(p[3]);
            (0..3).for_each(|i| p[i] = (u32::from(p[i]) * 255 / a).min(255) as u8);
        }
        for _ in 0..self.turns {
            let (ow, oh) = (w as usize, h as usize);
            let mut to = vec![0u8; out.len()];
            for y in 0..oh {
                for x in 0..ow {
                    let (nx, ny) = (oh - 1 - y, x);
                    to[(ny * oh + nx) * 4..][..4].copy_from_slice(&out[(y * ow + x) * 4..][..4]);
                }
            }
            (out, w, h) = (to, h, w);
        }
        Ok((out, w, h))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn there_and_back_in_every_turn() {
        for turns in 0..4 {
            let m = Map { mid: point(400.0, 300.0), z: 0.5, turns, size: (800.0, 600.0) };
            let p = point(123.0, 456.0);
            let q = m.back(m.out(p));
            assert!((p.x - q.x).abs() < 0.01 && (p.y - q.y).abs() < 0.01);
        }
        // A quarter to the right: what was at the top left is at the top right.
        let m = Map { mid: point(0.0, 0.0), z: 1.0, turns: 1, size: (80.0, 60.0) };
        assert_eq!((m.out(point(0.0, 0.0)).x, m.out(point(0.0, 0.0)).y), (30.0, -40.0));
    }

    #[test]
    fn burned_cut_and_turned() {
        let (w, h) = (60u32, 40u32);
        let px: Vec<u8> = (0..w * h).flat_map(|i| [(i % w) as u8, (i / w) as u8, 0, 255]).collect();
        let none = Burn { strokes: vec![], crop: None, turns: 0 };
        assert_eq!(none.over(&px, w, h).unwrap(), (px.clone(), w, h));
        let b = Burn { strokes: vec![Stroke { points: vec![point(0.0, 20.0), point(60.0, 20.0)], width: 6.0, ink: [1.0, 0.0, 0.0, 1.0] }], crop: Some(Rect::new(10.0, 5.0, 40.0, 30.0)), turns: 1 };
        let (out, nw, nh) = b.over(&px, w, h).unwrap();
        assert_eq!((nw, nh), (30, 40));
        let at = |x: usize, y: usize| &out[(y * 30 + x) * 4..][..4];
        // The top left corner of the part is at the top right now.
        assert_eq!(at(29, 0), &[10, 5, 0, 255]);
        // The line stands upright: 15 rows down from the top of the part, so 15 in from the right.
        assert_eq!(at(14, 20), &[0, 0, 255, 255]);
    }

    #[test]
    fn steps_back_and_ahead() {
        let mut m = Marks::new(Tool::Pen);
        let one = Rc::new(Stroke { points: vec![point(1.0, 1.0)], width: 2.0, ink: [1.0; 4] });
        m.step();
        m.now.strokes.push(one);
        assert!(m.changed() && m.can() == (true, false));
        m.undo();
        assert!(!m.changed() && m.can() == (false, true) && m.burn(0).strokes.is_empty());
        m.redo();
        assert_eq!(m.burn(5).strokes.len(), 1);
    }
}

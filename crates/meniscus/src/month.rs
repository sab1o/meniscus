//! The calendar of the panel of now. A day is picked with a click, several with a drag; the wheel and
//! the arrows go through the months; a click on the title goes out to months, then to years.

use ui::ink::faded;
use ui::{Icon, Rect, Side, Ui, Weight, id, point};
use windows::Win32::System::SystemInformation::GetLocalTime;

/// Year, month from 1, day.
type Day = (i32, i32, i32);

const MONTHS: [&str; 12] =
    ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];
const WEEK: [&str; 7] = ["Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday", "Sunday"];

/// Year and month, `by` months after `(y, m)`; m from 1.
fn moved((y, m): (i32, i32), by: i32) -> (i32, i32) {
    let n = y * 12 + m - 1 + by;
    (n.div_euclid(12), n.rem_euclid(12) + 1)
}

fn days((y, m): (i32, i32)) -> i32 {
    let (a, b) = (moved((y, m), 1), (y, m));
    number((a.0, a.1, 1)) - number((b.0, b.1, 1))
}

/// Days counted from a Monday, the first of January 1900 being 0.
fn number((y, m, d): Day) -> i32 {
    // The year starts in March, so that a leap day is its last.
    let y = if m < 3 { y - 1 } else { y };
    let of_year = (153 * ((m + 9) % 12) + 2) / 5 + d - 1;
    365 * y + y.div_euclid(4) - y.div_euclid(100) + y.div_euclid(400) + of_year - 693_901
}

/// The weekday, Monday 0.
fn weekday(d: Day) -> i32 {
    number(d).rem_euclid(7)
}

/// The week of the year by ISO 8601: the one that holds its Thursday.
fn week(d: Day) -> i32 {
    let thursday = number(d) - weekday(d) + 3;
    let year = if thursday < number((d.0, 1, 1)) {
        d.0 - 1
    } else if thursday >= number((d.0 + 1, 1, 1)) {
        d.0 + 1
    } else {
        d.0
    };
    (thursday - number((year, 1, 1))) / 7 + 1
}

fn today() -> Day {
    // SAFETY: a plain query.
    let t = unsafe { GetLocalTime() };
    (i32::from(t.wYear), i32::from(t.wMonth), i32::from(t.wDay))
}

/// How far away a day is.
fn away(n: i32) -> String {
    match n {
        0 => "Today".into(),
        1 => "Tomorrow".into(),
        -1 => "Yesterday".into(),
        n if n > 0 => format!("In {n} days"),
        n => format!("{} days ago", -n),
    }
}

/// What the head of the panel says about the days from `a` to `b`.
fn said(a: Day, b: Day, now: Day) -> (String, String) {
    let date = |d: Day| if d.0 == now.0 { format!("{} {}", d.2, MONTHS[(d.1 - 1) as usize]) } else { format!("{} {} {}", d.2, MONTHS[(d.1 - 1) as usize], d.0) };
    if a == b {
        let far = away(number(a) - number(now));
        return (WEEK[weekday(a) as usize].into(), format!("{}  \u{b7}  {far}  \u{b7}  Week {}", date(a), week(a)));
    }
    let n = number(b) - number(a) + 1;
    (format!("{n} days"), format!("{} \u{2013} {}", date(a), date(b)))
}

#[derive(Default)]
pub struct Month {
    /// Months away from this one.
    by: i32,
    /// Days, months or years.
    out: u8,
    /// Where the last change came from: -1 the past, 1 the future, 0 out or in.
    from: f32,
    changed: bool,
    /// Picked, from where to where; and whether the button is still down.
    picked: Option<(Day, Day)>,
    drags: bool,
    /// Pressed on what was the only one picked: let go of there, it is given up.
    again: bool,
    at: Rect,
}

impl Month {
    /// What is picked, for the head of the panel.
    pub fn told(&self) -> Option<(String, String)> {
        self.picked.map(|(a, b)| said(a.min(b), a.max(b), today()))
    }

    fn go(&mut self, by: i32) {
        self.by += by * [1, 12, 144][usize::from(self.out.min(2))];
        // Before the first year there is nothing.
        let (y, m, _) = today();
        self.by = self.by.clamp(-(y * 12 + m - 1) + 12 * 100, 12 * 2000);
        (self.from, self.changed) = (by.signum() as f32, true);
    }

    fn zoom(&mut self, out: u8) {
        (self.out, self.from, self.changed) = (out, 0.0, true);
    }

    pub fn wheel(&mut self, ui: &Ui, notches: f32) {
        if ui.over(self.at) && notches != 0.0 {
            self.go(if notches > 0.0 { -1 } else { 1 });
        }
    }

    pub fn draw(&mut self, ui: &Ui, r: Rect) {
        self.at = r;
        let now = today();
        let this = (now.0, now.1);
        let shown = moved(this, self.by);
        ui::controls::tile(ui, r, 26.0, ui.ink.card, 1.0);
        let head = Rect::new(r.x + 20.0, r.y + 10.0, r.w - 40.0, 34.0);
        // Twelve at a time, this year in the second row.
        let since = this.0 + (shown.0 - this.0 + 4).div_euclid(12) * 12 - 4;
        let title = match self.out {
            0 if shown.0 == this.0 => MONTHS[(shown.1 - 1) as usize].to_string(),
            0 => format!("{} {}", MONTHS[(shown.1 - 1) as usize], shown.0),
            1 => shown.0.to_string(),
            _ => format!("{since} \u{2013} {}", since + 11),
        };
        let wide = ui.paint.width(&title, 16.0, Weight::Bold);
        let name = Rect::new(head.x - 10.0, head.y + 2.0, wide + 20.0, head.h - 4.0);
        let touch = ui.touch(id("month title"), name);
        if self.out < 2 {
            ui.paint.plate(name, name.h / 2.0, faded(ui.ink.pick, touch.wash));
        }
        ui.paint.text(head, &title, 16.0, Weight::Bold, Side::Left, ui.ink.text);
        if touch.clicked && self.out < 2 {
            self.zoom(self.out + 1);
        }
        for (i, (icon, by)) in [(Icon::Left, -1), (Icon::Right, 1)].into_iter().enumerate() {
            let at = point(head.right() - 44.0 + 36.0 * i as f32, head.center().y);
            let touch = ui.touch(id(("month", i)), Rect::around(at, 34.0, 34.0));
            ui.hint(&touch, if by < 0 { "Back" } else { "Forward" }, Rect::around(at, 34.0, 34.0));
            ui.paint.disc(at, 16.0, faded(ui.ink.pick, touch.wash));
            ui.paint.icon(at, icon, 15.0 + touch.flex(), ui.ink.text, touch.t);
            if touch.clicked {
                self.go(by);
            }
        }
        // The way back to today, while something else is on show.
        let off = self.by != 0 || self.out > 0 || self.picked.is_some();
        let seen = ui.spring(id("month today"), 0, if off { 1.0 } else { 0.0 }, 0.18, 1.0).clamp(0.0, 1.0);
        if seen > 0.01 {
            let b = Rect::new(head.right() - 64.0 - 62.0, head.y + 3.0, 58.0, 28.0);
            let touch = ui.touch(id("month back"), b);
            ui.paint.plate(b, 14.0, faded(ui.ink.hover, (0.6 + touch.wash) * seen));
            let ink = if ui.dark() { ui::ink::mixed(ui.ink.link, ui::ink::WHITE, 0.42) } else { ui.ink.link };
            ui.paint.text(b, "Today", 13.0, Weight::Bold, Side::Middle, faded(ink, seen));
            if touch.clicked {
                let from = -self.by.signum();
                *self = Self { from: from as f32, changed: true, at: r, ..Self::default() };
            }
        }
        let key = id("month page");
        if std::mem::take(&mut self.changed) {
            ui.put(key, 0, 0.0);
        }
        let seen = ui.spring_from(key, 0, 1.0, 1.0, 0.22, 1.0).clamp(0.0, 1.0);
        let slide = self.from * 22.0 * (1.0 - seen);
        // What was changed just now is drawn by the next frame.
        let shown = moved(this, self.by);
        match self.out {
            0 => self.days(ui, r, shown, now, (seen, slide)),
            1 => {
                let all: Vec<(String, bool, bool)> = (1..=12).map(|m| (MONTHS[(m - 1) as usize][..3].to_string(), (shown.0, m) == this, m == shown.1)).collect();
                if let Some(i) = self.grid(ui, r, &all, (seen, slide)) {
                    self.by += i as i32 + 1 - shown.1;
                    self.zoom(0);
                }
            }
            _ => {
                let since = this.0 + (shown.0 - this.0 + 4).div_euclid(12) * 12 - 4;
                let all: Vec<(String, bool, bool)> = (0..12).map(|i| ((since + i).to_string(), since + i == this.0, since + i == shown.0)).collect();
                if let Some(i) = self.grid(ui, r, &all, (seen, slide)) {
                    self.by += (since + i as i32 - shown.0) * 12;
                    self.zoom(1);
                }
            }
        }
    }

    /// Twelve to choose from: a name, whether it is now, and whether it was on show.
    fn grid(&self, ui: &Ui, r: Rect, all: &[(String, bool, bool)], (seen, slide): (f32, f32)) -> Option<usize> {
        let (w, h) = ((r.w - 28.0) / 4.0, 74.0);
        let mut did = None;
        for (i, (name, now, on)) in all.iter().enumerate() {
            let c = Rect::new(r.x + 14.0 + w * (i % 4) as f32 + slide, r.y + 58.0 + h * (i / 4) as f32, w, h);
            let touch = ui.touch(id(("month cell", i)), c);
            let plate = Rect::around(c.center(), w - 8.0, 44.0);
            if *now {
                ui.paint.plate(plate, 22.0, faded(ui.ink.lit, seen));
            } else if *on {
                ui.paint.plate(plate, 22.0, faded(ui.ink.fill, seen));
            }
            ui.paint.plate(plate, 22.0, faded(ui.ink.pick, touch.wash * seen));
            ui.paint.text(c, name, 15.0, Weight::Bold, Side::Middle, faded(if *now { ui.ink.on_lit } else { ui.ink.text }, seen));
            if touch.clicked {
                did = Some(i);
            }
        }
        did
    }

    fn days(&mut self, ui: &Ui, r: Rect, shown: (i32, i32), now: Day, (seen, slide): (f32, f32)) {
        let step = (r.w - 28.0) / 7.0;
        let row_h = ((r.h - 52.0) / 7.0).clamp(24.0, 34.0);
        let top = r.y + (r.h - 7.0 * row_h - 6.0).clamp(38.0, 50.0);
        let rad = (row_h / 2.0 - 1.0).min(16.0);
        let cell = |col: i32, row: i32, by: f32| Rect::new(r.x + 14.0 + step * col as f32 + by, top + row_h * row as f32, step, row_h);
        for (i, name) in ["M", "T", "W", "T", "F", "S", "S"].into_iter().enumerate() {
            ui.paint.text(cell(i as i32, 0, 0.0), name, 12.0, Weight::Bold, Side::Middle, ui.ink.third);
        }
        let start = weekday((shown.0, shown.1, 1));
        let (before, after) = (moved(shown, -1), moved(shown, 1));
        let (n, last) = (days(shown), days(before));
        let p = ui.pointer;
        let range = self.picked.map(|(a, b)| (a.min(b), a.max(b)));
        // Several stand on one band, a week each.
        if let Some((a, b)) = range.filter(|(a, b)| a != b) {
            let zero = number((shown.0, shown.1, 1)) - start;
            let (a, b) = (number(a) - zero, number(b) - zero);
            for w in 0..6 {
                let (from, to) = (a.max(w * 7), b.min(w * 7 + 6));
                if from <= to {
                    let (x, end) = (cell(from % 7, w + 1, slide), cell(to % 7, w + 1, slide));
                    let x = Rect::new(x.center().x - rad, x.y + 1.0, end.center().x - x.center().x + 2.0 * rad, 2.0 * rad);
                    ui.paint.plate(x, rad, faded(ui.ink.lit, 0.22 * seen));
                }
            }
        }
        let mut go = 0;
        for i in 0..42 {
            let d = i - start + 1;
            let (day, own) = match d {
                d if d < 1 => ((before.0, before.1, last + d), false),
                d if d > n => ((after.0, after.1, d - n), false),
                d => ((shown.0, shown.1, d), true),
            };
            let at = cell(i % 7, i / 7 + 1, slide);
            let touch = ui.touch(id(("day", i)), at);
            let today = day == now;
            if today {
                ui.paint.disc(at.center(), rad, faded(ui.ink.lit, seen));
            }
            ui.paint.disc(at.center(), rad, faded(ui.ink.pick, touch.wash * seen));
            let end = range.is_some_and(|(a, b)| day == a || day == b);
            let ring = ui.spring(id(("day", i)), 6, if end { 1.0 } else { 0.0 }, 0.16, 1.0).clamp(0.0, 1.0);
            if ring > 0.01 {
                let r = (rad - 3.0) + 3.0 * ring;
                ui.paint.disc(at.center(), r, faded(ui.ink.lit, if today { 0.0 } else { 0.35 * ring * seen }));
                ui.paint.ring(Rect::around(at.center(), 2.0 * r, 2.0 * r), r, 1.5, faded(if today { ui.ink.on_lit } else { ui.ink.lit }, ring * seen));
            }
            let ink = if today { ui.ink.on_lit } else if !own { ui.ink.third } else if i % 7 > 4 { ui.ink.second } else { ui.ink.text };
            ui.paint.text(at, &day.2.to_string(), 14.0, if today || end { Weight::Bold } else { Weight::Medium }, Side::Middle, faded(ink, seen * if own { 1.0 } else { 0.7 }));
            if touch.hover && p.pressed {
                self.again = self.picked == Some((day, day));
                (self.picked, self.drags) = (Some((day, day)), true);
            } else if self.drags && p.down && ui.over(at)
                && let Some((a, b)) = self.picked
                && b != day
            {
                self.picked = Some((a, day));
                self.again = false;
                ui.go_on(true);
            }
            if self.drags && p.released && ui.over(at) && !own && self.picked == Some((day, day)) {
                go = if d < 1 { -1 } else { 1 };
            }
        }
        if self.drags && !p.down {
            self.drags = false;
            if std::mem::take(&mut self.again) {
                self.picked = None;
                go = 0;
            }
        }
        if go != 0 {
            self.go(go);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_calendar_knows_its_days() {
        assert_eq!([(2026, 12, 1), (2024, 2, 1), (2000, 1, 1), (1900, 1, 1)].map(weekday), [1, 3, 5, 0]);
        assert_eq!([days((2024, 2)), days((2100, 2)), days((2026, 4)), days((2026, 12))], [29, 28, 30, 31]);
        assert_eq!([moved((2026, 12), 1), moved((2026, 1), -1), moved((2026, 5), -29)], [(2027, 1), (2025, 12), (2023, 12)]);
        assert_eq!([(2026, 12, 23), (2027, 1, 1), (2024, 12, 30), (2021, 1, 3), (2026, 1, 1)].map(week), [52, 53, 1, 53, 1]);
    }

    #[test]
    fn a_day_is_told_of() {
        let now = (2026, 12, 23);
        assert_eq!(said((2026, 12, 24), (2026, 12, 24), now), ("Thursday".into(), "24 December  \u{b7}  Tomorrow  \u{b7}  Week 52".into()));
        assert_eq!(said((2026, 12, 30), (2027, 1, 2), now), ("4 days".into(), "30 December \u{2013} 2 January 2027".into()));
        assert_eq!([away(-1), away(-4), away(3)], ["Yesterday", "4 days ago", "In 3 days"]);
    }
}

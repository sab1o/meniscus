//! The small round arrows on the buttons of the panel, each with a list behind it: drops of glass that lie on
//! their button. As the lists they are a layer of their own over the panel: a panel that moves carries its
//! contents as a picture, and that has no room for glass.

use super::Now;
use ui::controls::bead;
use ui::panel::Panel;
use ui::{Icon, Rect, Touch, Ui, point};

/// How large one is, and where its middle lies, seen from the middle of its button.
const SIZE: f32 = 24.0;
const BESIDE: (f32, f32) = (24.0, 18.0);

/// One arrow as the contents were drawn with it: where it lies in the panel, and what the pointer does to it.
pub(super) struct Arrow {
    at: Rect,
    touch: Touch,
    pub seen: f32,
}

impl Arrow {
    /// Where the arrow of the button around `middle` lies.
    pub fn place(middle: ui::Point) -> Rect {
        Rect::around(point(middle.x + BESIDE.0, middle.y + BESIDE.1), SIZE, SIZE)
    }
}

/// How much of an arrow shows at `r` on the glass of its panel: it is whole once that glass is all around it,
/// and nothing of it lies beside it.
fn on_glass(r: Rect, glass: Rect) -> f32 {
    let room = (r.x - glass.x).min(glass.right() - r.right()).min(r.y - glass.y).min(glass.bottom() - r.bottom());
    (room / 8.0).clamp(0.0, 1.0)
}

impl Now {
    /// Lays an arrow on the button that was just drawn. `at`: its place as the contents are drawn.
    pub(super) fn lay_arrow(&mut self, ui: &Ui, at: Rect, touch: Touch, hint: &str) {
        ui.hint(&touch, hint, at);
        self.arrows.push(Arrow { at: self.more.in_panel(at), touch, seen: 1.0 });
    }

    /// Where the middle of the `n`th arrow is, in a panel at `r`: for the test pictures.
    pub fn arrow_at(&self, n: usize, r: Rect) -> ui::Point {
        self.arrows.get(n).map_or_else(Default::default, |a| a.at.shifted(r.x, r.y).center())
    }

    /// The arrows over their panel, below its lists.
    pub(super) fn arrows(&self, ui: &Ui, panel: &Panel<impl Copy>) {
        for a in &self.arrows {
            let r = panel.outward(a.at);
            let seen = a.seen * panel.sharp() * on_glass(r, panel.cover());
            let touch = if panel.is_open() { a.touch } else { Touch::default() };
            if seen > 0.004 {
                bead(ui, &touch, r, Icon::Down, seen);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_arrow_shows_on_the_glass_and_never_beside_it() {
        let glass = Rect::new(100.0, 100.0, 200.0, 300.0);
        let at = |x: f32, y: f32| on_glass(Rect::new(x, y, SIZE, SIZE), glass);
        assert_eq!(at(150.0, 150.0), 1.0);
        // On its edge, half beside it, and far away.
        assert_eq!([at(100.0, 150.0), at(290.0, 150.0), at(150.0, 390.0), at(0.0, 0.0)], [0.0; 4]);
        let near = at(103.0, 150.0);
        assert!(near > 0.0 && near < 1.0);
    }

    /// It lies on its own button, and leaves the button's icon free.
    #[test]
    fn an_arrow_lies_on_the_edge_of_its_button() {
        let (middle, radius) = (point(50.0, 50.0), 26.0);
        let c = Arrow::place(middle).center();
        let away = (c.x - middle.x).hypot(c.y - middle.y);
        assert!(away > radius && away < radius + SIZE / 2.0, "{away}");
        assert!(away - SIZE / 2.0 > 22.0 / 2.0, "over the icon: {away}");
    }
}

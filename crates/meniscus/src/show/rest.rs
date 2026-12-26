//! When what lies over a picture or a film goes: the hand rests, and nothing needs it.

use std::time::Duration;

/// How long the hand rests before it goes.
pub const STAYS: Duration = Duration::from_secs(2);

/// What keeps it there however long the hand rests.
#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub struct Holds {
    /// The pointer is on a control.
    pub on: bool,
    /// A button is down: a stroke is drawn, or something is dragged.
    pub down: bool,
    /// The frame of a cut is up.
    pub crop: bool,
    /// The colours are out of their dot.
    pub palette: bool,
    pub menu: bool,
    /// A question is open.
    pub asks: bool,
    /// Words of the picture are selected.
    pub words: bool,
    /// It is loading, saving or paused, or something failed and says so.
    pub busy: bool,
}

/// How long until it goes: no time once it may, and none at all while something holds it. `rested`: since the
/// hand last did anything; none once it left the window.
pub fn goes_in(rested: Option<Duration>, holds: Holds) -> Option<Duration> {
    (holds == Holds::default()).then(|| rested.map_or(Duration::ZERO, |r| STAYS.saturating_sub(r)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_goes_once_the_hand_rests_or_leaves() {
        let after = |s: f32| goes_in(Some(Duration::from_secs_f32(s)), Holds::default());
        assert_eq!(after(0.0), Some(STAYS));
        assert_eq!(after(0.5), Some(Duration::from_millis(1500)));
        assert_eq!(after(2.0), Some(Duration::ZERO));
        assert_eq!(after(60.0), Some(Duration::ZERO));
        assert_eq!(goes_in(None, Holds::default()), Some(Duration::ZERO), "it left the window");
    }

    #[test]
    fn it_never_goes_while_it_is_needed() {
        let none = Holds::default();
        let all = [
            Holds { on: true, ..none },
            Holds { down: true, ..none },
            Holds { crop: true, ..none },
            Holds { palette: true, ..none },
            Holds { menu: true, ..none },
            Holds { asks: true, ..none },
            Holds { words: true, ..none },
            Holds { busy: true, ..none },
        ];
        for holds in all {
            for rested in [Some(Duration::ZERO), Some(STAYS * 10), None] {
                assert_eq!(goes_in(rested, holds), None, "{holds:?} {rested:?}");
            }
        }
    }
}

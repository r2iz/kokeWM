// SPDX-License-Identifier: GPL-3.0-or-later
//! What the fingers do in a mouse's stead (ADR-050), where nobody takes the fingers
//! themselves: a tap clicks, a finger that stays clicks right, one that moves drags, and two
//! scroll.
//!
//! Which it is shows only after the finger came down, so nothing is pressed until then: a
//! scroll must not click first.

use koke_geom::{GlobalLogical, Point};

/// How long a finger stays to click right.
const STAYS_US: u64 = 500_000;
/// How far a finger that stays may go, in logical pixels: a finger is never quite still.
const WAVERS: f64 = 10.0;

type At = Point<f64, GlobalLogical>;

/// What the pointer does for the fingers, in order.
#[derive(Copy, Clone, Debug, PartialEq)]
pub(crate) enum Deed {
    /// The left button goes down at the place.
    Press(At),
    /// The pointer goes there with it.
    Drag(At),
    /// It goes up where the pointer is.
    Release,
    /// It goes up, and clicks nothing.
    TakeBack,
    /// The left button goes down and up at the place.
    Click(At),
    RightClick(At),
    /// The pointer goes to the place, to scroll what is there.
    Aim(At),
    /// What is under the pointer goes along with the fingers, by so much across and down.
    Scroll([f64; 2]),
    ScrollEnds,
}

/// One of the two fingers that count.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum Which {
    First,
    Second,
}

/// The fingers since the first came down.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct StandIn {
    began: At,
    began_us: u64,
    doing: Doing,
}

#[derive(Clone, Debug, PartialEq)]
enum Doing {
    /// Nothing yet: it may become anything.
    Waits,
    Drags,
    /// The first and the second finger's places.
    Scrolls {
        at: [At; 2],
        moved: bool,
    },
    /// It is over, though a finger is still down.
    Over,
}

impl StandIn {
    /// A finger came down at `at`.
    pub(crate) fn new(at: At, time_us: u64) -> Self {
        Self {
            began: at,
            began_us: time_us,
            doing: Doing::Waits,
        }
    }

    /// Whether the pointer is the fingers' now: they drag, or scroll what it is on.
    pub(crate) fn holds(&self) -> bool {
        matches!(
            self.doing,
            Doing::Drags | Doing::Scrolls { moved: true, .. }
        )
    }

    /// Whether the left button is down for the first finger.
    pub(crate) fn drags(&self) -> bool {
        self.doing == Doing::Drags
    }

    /// When the finger has stayed long enough, if it may still.
    pub(crate) fn stays_until_us(&self) -> Option<u64> {
        (self.doing == Doing::Waits).then(|| self.began_us.saturating_add(STAYS_US))
    }

    /// It is `now_us`, and the finger did nothing.
    pub(crate) fn passes(&mut self, now_us: u64) -> Option<Deed> {
        if self.stays_until_us()? > now_us {
            return None;
        }
        self.doing = Doing::Over;
        Some(Deed::RightClick(self.began))
    }

    /// Another finger came down at `at`, the first being at `first`: whether it counts.
    pub(crate) fn second(&mut self, first: At, at: At) -> bool {
        let counts = self.doing == Doing::Waits;
        if counts {
            self.doing = Doing::Scrolls {
                at: [first, at],
                moved: false,
            };
        }
        counts
    }

    pub(crate) fn moved(&mut self, which: Which, to: At) -> Vec<Deed> {
        match &mut self.doing {
            Doing::Waits if which == Which::First => {
                if distance(self.began, to) <= WAVERS {
                    return Vec::new();
                }
                self.doing = Doing::Drags;
                vec![Deed::Press(self.began), Deed::Drag(to)]
            }
            Doing::Drags if which == Which::First => vec![Deed::Drag(to)],
            Doing::Scrolls { at, moved } => {
                let from = std::mem::replace(&mut at[usize::from(which == Which::Second)], to);
                // Half of it: the other finger tells the other half.
                let by = [(to.x() - from.x()) / 2.0, (to.y() - from.y()) / 2.0];
                let starts = !std::mem::replace(moved, true);
                let aim = starts.then_some(Deed::Aim(self.began));
                aim.into_iter().chain([Deed::Scroll(by)]).collect()
            }
            Doing::Waits | Doing::Drags | Doing::Over => Vec::new(),
        }
    }

    pub(crate) fn lifted(&mut self, which: Which, time_us: u64) -> Option<Deed> {
        // The timer may come after the finger that went up in time, and before one that did not.
        if which == Which::First
            && let Some(stayed) = self.passes(time_us)
        {
            return Some(stayed);
        }
        let first = which == Which::First;
        match self.doing {
            Doing::Waits if first => {
                self.doing = Doing::Over;
                Some(Deed::Click(self.began))
            }
            Doing::Drags if first => {
                self.doing = Doing::Over;
                Some(Deed::Release)
            }
            Doing::Scrolls { moved, .. } => {
                self.doing = Doing::Over;
                moved.then_some(Deed::ScrollEnds)
            }
            Doing::Waits | Doing::Drags | Doing::Over => None,
        }
    }

    /// The fingers are taken back: what has to be undone.
    pub(crate) fn cancelled(self) -> Option<Deed> {
        match self.doing {
            Doing::Drags => Some(Deed::TakeBack),
            Doing::Scrolls { moved: true, .. } => Some(Deed::ScrollEnds),
            Doing::Waits | Doing::Scrolls { .. } | Doing::Over => None,
        }
    }
}

fn distance(a: At, b: At) -> f64 {
    (a.x() - b.x()).hypot(a.y() - b.y())
}

#[cfg(test)]
mod tests {
    use super::Which::{First, Second};
    use super::*;

    fn at(x: f64, y: f64) -> At {
        Point::new(x, y)
    }

    fn down() -> StandIn {
        StandIn::new(at(100.0, 100.0), 1_000_000)
    }

    #[test]
    fn a_tap_clicks_where_it_came_down() {
        let mut fingers = down();
        assert_eq!(fingers.moved(First, at(104.0, 97.0)), []);
        assert_eq!(fingers.passes(1_400_000), None);
        let click = Deed::Click(at(100.0, 100.0));
        assert_eq!(fingers.lifted(First, 1_499_999), Some(click));
        assert_eq!(fingers.stays_until_us(), None);
    }

    #[test]
    fn a_finger_that_moves_drags_from_where_it_came_down() {
        let mut fingers = down();
        let deeds = fingers.moved(First, at(111.0, 100.0));
        let expected = [Deed::Press(at(100.0, 100.0)), Deed::Drag(at(111.0, 100.0))];
        assert_eq!(deeds, expected);
        assert_eq!(fingers.stays_until_us(), None, "no right click from there");
        assert!(!fingers.second(at(111.0, 100.0), at(0.0, 0.0)));
        assert_eq!(fingers.moved(Second, at(5.0, 5.0)), []);
        assert_eq!(fingers.lifted(Second, 0), None);
        let back = fingers.moved(First, at(100.0, 100.0));
        assert_eq!(back, [Deed::Drag(at(100.0, 100.0))]);
        assert_eq!(fingers.lifted(First, 9_000_000), Some(Deed::Release));
    }

    #[test]
    fn a_finger_that_stays_clicks_right_once() {
        let mut fingers = down();
        assert_eq!(fingers.stays_until_us(), Some(1_500_000));
        assert_eq!(fingers.moved(First, at(100.0, 109.0)), []);
        let right = Deed::RightClick(at(100.0, 100.0));
        assert_eq!(fingers.passes(1_500_000), Some(right));
        assert_eq!(fingers.passes(1_600_000), None);
        assert_eq!(fingers.moved(First, at(200.0, 100.0)), []);
        assert!(!fingers.second(at(200.0, 100.0), at(0.0, 0.0)));
        assert_eq!(fingers.lifted(First, 1_700_000), None);

        // The finger went up before anybody looked at the clock.
        let mut late = down();
        assert_eq!(late.lifted(First, 1_500_000), Some(right));
    }

    #[test]
    fn two_fingers_scroll_and_never_click() {
        let mut fingers = down();
        assert!(fingers.second(at(100.0, 100.0), at(140.0, 100.0)));
        assert_eq!(fingers.passes(9_000_000), None);
        assert!(!fingers.second(at(0.0, 0.0), at(0.0, 0.0)), "a third");
        let deeds = fingers.moved(First, at(100.0, 90.0));
        let aim = Deed::Aim(at(100.0, 100.0));
        assert_eq!(deeds, [aim, Deed::Scroll([0.0, -5.0])]);
        let deeds = fingers.moved(Second, at(144.0, 90.0));
        assert_eq!(deeds, [Deed::Scroll([2.0, -5.0])]);
        assert_eq!(fingers.lifted(Second, 0), Some(Deed::ScrollEnds));
        assert_eq!(fingers.moved(First, at(0.0, 0.0)), []);
        assert_eq!(fingers.lifted(First, 0), None);
    }

    #[test]
    fn two_fingers_that_do_not_move_do_nothing() {
        let mut fingers = down();
        assert!(fingers.second(at(100.0, 100.0), at(140.0, 100.0)));
        assert_eq!(fingers.lifted(First, 0), None);
        assert_eq!(fingers.lifted(Second, 0), None);
    }

    #[test]
    fn fingers_taken_back_undo_what_they_did() {
        assert_eq!(down().cancelled(), None);
        let mut drags = down();
        drags.moved(First, at(150.0, 100.0));
        assert_eq!(drags.cancelled(), Some(Deed::TakeBack));
        let mut fingers = down();
        fingers.second(at(100.0, 100.0), at(140.0, 100.0));
        assert_eq!(fingers.clone().cancelled(), None);
        fingers.moved(First, at(100.0, 90.0));
        assert_eq!(fingers.cancelled(), Some(Deed::ScrollEnds));
    }
}

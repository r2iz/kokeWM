// SPDX-License-Identifier: GPL-3.0-or-later
//! The gestures of three fingers and more on a screen (`[input.touch.gestures]`).
//!
//! The fingers are their clients' until they went far enough together to tell which gesture it
//! is. If that one is bound they are taken back from everybody, and the desktop has them until
//! one goes up; if not, they are the clients' to the end. One finger more or fewer before that
//! begins anew.

use koke_geom::{GlobalLogical, Point};

use super::{Landing, Touches, hand};
use crate::app::State;
use crate::app::input::TOUCH;
use crate::app::input::gestures::{self, Kind, Motion};
use crate::config::gestures::{Binding, Gesture};
use crate::input::DeviceId;

/// How far the fingers go together to tell a swipe, of one step of it.
const SWIPES: f64 = 0.1;
/// How far they part or close to tell a pinch, in doublings: a fifth. Fingers that swipe
/// waver by less.
const PINCHES: f64 = 0.25;

type At = Point<f64, GlobalLogical>;

/// What the fingers on one screen make together.
pub(super) enum Together {
    /// It may become a gesture.
    Watched(Fingers),
    /// None that is bound.
    Clients(Fingers),
    /// The desktop has it.
    Desktop(Fingers),
}

impl Together {
    fn fingers(&self) -> &Fingers {
        match self {
            Self::Watched(fingers) | Self::Clients(fingers) | Self::Desktop(fingers) => fingers,
        }
    }
}

/// Fingers on one screen since the last of them came down.
pub(super) struct Fingers {
    screen: DeviceId,
    /// Another finger in the slot of one that went up is none of them.
    landings: Vec<Landing>,
    began: Shape,
    began_us: u64,
}

/// Where some fingers are together.
#[derive(Copy, Clone, Debug, PartialEq)]
struct Shape {
    middle: [f64; 2],
    /// How far they are from it, on average.
    reach: f64,
}

impl Shape {
    fn of(places: &[At]) -> Self {
        let mean = |of: &dyn Fn(&At) -> f64| {
            places.iter().map(of).sum::<f64>() / places.len().max(1) as f64
        };
        let middle = [mean(&|at| at.x()), mean(&|at| at.y())];
        let reach = mean(&|at| (at.x() - middle[0]).hypot(at.y() - middle[1]));
        Self { middle, reach }
    }

    /// How far it is from here to `now`, `distance` being one step.
    fn to(self, now: Self, distance: f64) -> Motion {
        // Fingers are never nearer to each other than this.
        let reach = |shape: Self| shape.reach.max(1.0);
        Motion {
            x: (now.middle[0] - self.middle[0]) / distance,
            y: (now.middle[1] - self.middle[1]) / distance,
            spread: (reach(now) / reach(self)).log2(),
        }
    }
}

/// The gesture that `motion` tells, once it does.
fn told(motion: &Motion) -> Option<Gesture> {
    let way = motion.x.hypot(motion.y) / SWIPES;
    let spread = motion.spread.abs() / PINCHES;
    let kind = if way >= spread {
        Kind::Swipe
    } else {
        Kind::Pinch
    };
    (way.max(spread) >= 1.0)
        .then(|| motion.direction(kind))
        .flatten()
}

impl Touches {
    /// Whether the fingers may yet become a gesture.
    pub(super) fn are_watched(&self) -> bool {
        matches!(self.together, Some(Together::Watched(_)))
    }

    /// Whether the desktop has the fingers: one that comes down meanwhile is nobody's.
    pub(super) fn desktop_has_them(&self) -> bool {
        matches!(self.together, Some(Together::Desktop(_)))
    }

    /// Where the fingers of `landings` are, if all are down still.
    fn places(&self, landings: &[Landing]) -> Option<Vec<At>> {
        let place = |landing: &Landing| {
            let mut fingers = self.fingers.iter();
            fingers.find(|f| f.landing == *landing).map(|f| f.at)
        };
        landings.iter().map(place).collect()
    }

    /// The fingers on `screen` that were not taken back.
    fn on(&self, screen: DeviceId) -> Vec<Landing> {
        let fingers = self.fingers.iter();
        fingers
            .filter(|finger| finger.name.screen == screen && !finger.over)
            .map(|finger| finger.landing)
            .collect()
    }
}

/// The fingers on `screen` did what one frame of it told.
pub(super) fn follow(state: &mut State, screen: DeviceId, time_us: u64) {
    let another = |together: &Together| together.fingers().screen != screen;
    let touches = &mut state.input.touches;
    if touches.together.as_ref().is_some_and(another) {
        return;
    }
    let before = touches.together.take();
    if let Some(Together::Desktop(fingers)) = before {
        let motion = went(state, &fingers);
        let goes_on = motion.is_some();
        gestures::go_on_on_screen(state, screen, motion, time_us);
        if goes_on {
            state.input.touches.together = Some(Together::Desktop(fingers));
        }
        return;
    }
    let gestures = state.input.touches.gestures(screen);
    if gestures.is_none_or(|gestures| gestures.bindings.is_empty()) {
        return;
    }
    let now = state.input.touches.on(screen);
    let same = before.filter(|before| before.fingers().landings == now);
    state.input.touches.together = match same {
        None => watch(state, screen, now, time_us),
        Some(Together::Watched(fingers)) => Some(tell(state, fingers, time_us)),
        told => told,
    };
}

/// Watches the fingers of `landings` from now on, if a gesture of so many is bound.
fn watch(
    state: &State,
    screen: DeviceId,
    landings: Vec<Landing>,
    time_us: u64,
) -> Option<Together> {
    let bindings = &state.input.touches.gestures(screen)?.bindings;
    if !(bindings.iter()).any(|binding| counts(&landings) == binding.fingers) {
        return None;
    }
    let began = Shape::of(&state.input.touches.places(&landings)?);
    Some(Together::Watched(Fingers {
        screen,
        landings,
        began,
        began_us: time_us,
    }))
}

fn counts(landings: &[Landing]) -> u32 {
    u32::try_from(landings.len()).unwrap_or(u32::MAX)
}

/// How far `fingers` went since they began, while all are down.
fn went(state: &State, fingers: &Fingers) -> Option<Motion> {
    let now = Shape::of(&state.input.touches.places(&fingers.landings)?);
    let gestures = state.input.touches.gestures(fingers.screen)?;
    let distance = f64::from(gestures.distance);
    Some(fingers.began.to(now, distance))
}

/// Looks at whether `fingers` tell a gesture by now, which the desktop then takes if it is
/// bound.
fn tell(state: &mut State, fingers: Fingers, time_us: u64) -> Together {
    let Some(motion) = went(state, &fingers) else {
        return Together::Watched(fingers);
    };
    let Some(gesture) = told(&motion) else {
        return Together::Watched(fingers);
    };
    let Some(config) = state.input.touches.gestures(fingers.screen) else {
        return Together::Clients(fingers);
    };
    let inertia_ms = config.inertia_ms;
    let is_it = |binding: &&Binding| {
        binding.gesture == gesture
            && binding.fingers == counts(&fingers.landings)
            && gestures::is_allowed(state, binding)
    };
    let Some(binding) = config.bindings.iter().find(is_it).cloned() else {
        return Together::Clients(fingers);
    };
    let mut down = state.input.touches.fingers.iter();
    let first = down.find(|finger| fingers.landings.first() == Some(&finger.landing));
    let first = first.map(|finger| (finger.at, finger.laid.desk));
    let Some((at, desk)) = first.filter(|_| desktop_may(state)) else {
        return Together::Clients(fingers);
    };
    let output = state.output_at(desk, at);
    if !output.is_some_and(|on| gestures::could_begin_on_screen(state, &binding, on)) {
        // The fingers go on with what they do.
        return Together::Clients(fingers);
    }
    hand::taken_back(state, time_us);
    // What the gesture does is for the output it is made on.
    hand::rests_at(state, (at, desk), time_us);
    let does = (binding, inertia_ms);
    let times = (fingers.began_us, time_us);
    if !gestures::begin_on_screen(state, fingers.screen, does, motion, times) {
        return Together::Clients(fingers);
    }
    super::cancel(state);
    Together::Desktop(fingers)
}

/// Whether the desktop may take the fingers: they move no window and drag nothing, no other
/// button is down, and nothing but the clients has the screen.
fn desktop_may(state: &State) -> bool {
    let mut buttons = state.input.button_sources.iter();
    buttons.all(|&(source, _)| source == TOUCH)
        && !hand::another_holds(state)
        && !hand::drags(state)
        && !state.session_locked()
        && !state.mode_owns_pointer()
        && !state.pointer_constrained()
        && !state.pointer_blocked()
        && state.popup_grab_focus().is_none()
}

/// The fingers are taken back: a gesture the desktop has ends without what it does.
pub(super) fn taken_back(state: &mut State) {
    let together = state.input.touches.together.take();
    if let Some(Together::Desktop(fingers)) = together {
        gestures::cancel_on_screen(state, fingers.screen);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shape(places: &[(f64, f64)]) -> Shape {
        let places: Vec<_> = places.iter().map(|&(x, y)| Point::new(x, y)).collect();
        Shape::of(&places)
    }

    #[test]
    fn fingers_that_go_one_way_swipe_and_ones_that_part_or_close_pinch() {
        let began = shape(&[(100.0, 100.0), (200.0, 100.0), (150.0, 200.0)]);
        let to = |places: &[(f64, f64)]| told(&began.to(shape(places), 240.0));
        let still = [(104.0, 96.0), (206.0, 100.0), (150.0, 210.0)];
        assert_eq!(to(&still), None, "fingers waver");
        let left = [(60.0, 104.0), (165.0, 108.0), (110.0, 207.0)];
        assert_eq!(to(&left), Some(Gesture::SwipeLeft));
        let down = [(100.0, 150.0), (200.0, 160.0), (150.0, 250.0)];
        assert_eq!(to(&down), Some(Gesture::SwipeDown));
        let closed = [(120.0, 120.0), (180.0, 120.0), (150.0, 170.0)];
        assert_eq!(to(&closed), Some(Gesture::PinchIn));
        let open = [(60.0, 80.0), (240.0, 80.0), (150.0, 260.0)];
        assert_eq!(to(&open), Some(Gesture::PinchOut));
    }

    #[test]
    fn a_pinch_goes_a_step_with_each_doubling() {
        let began = shape(&[(100.0, 100.0), (200.0, 100.0)]);
        let now = shape(&[(50.0, 100.0), (250.0, 100.0)]);
        let motion = began.to(now, 240.0);
        assert_eq!((motion.x, motion.y, motion.spread), (0.0, 0.0, 1.0));
    }
}

// SPDX-License-Identifier: GPL-3.0-or-later
//! Actions of several events, delivered whole or not at all: everything that can refuse
//! them is asked before the first event, and nothing else runs until the last.

use super::{Action, Delivery, Devices, KEY_MAX, Position, State, existing::Existing, valid_delta};

const BUTTONS: std::ops::RangeInclusive<u32> = 0x110..=0x11f;
const MAX_CLICKS: u32 = 3;
const MAX_CHORD: usize = 8;
/// Fits a client's fixed-point numbers at any scale, so the second event cannot fail.
const MAX_SCROLL: f64 = 65_536.;

/// The devices of one grant, whichever seat they belong to.
pub(super) trait Route {
    fn holds_buttons(&self) -> bool;
    fn holds_keys(&self) -> bool;
    /// Whether the pointer could be at `position` now. Sends nothing.
    fn can_point(&mut self, state: &State, position: Position) -> Delivery;
    /// Whether a key could be pressed now. Sends nothing.
    fn can_type(&mut self, state: &State) -> Delivery;
    fn send(&mut self, state: &mut State, action: Action) -> Delivery;
    fn cancel(&mut self, state: &mut State);
}

pub(super) fn deliver(route: &mut impl Route, state: &mut State, action: Action) -> Delivery {
    let steps = match action {
        Action::Click {
            x,
            y,
            button,
            count,
        } => {
            if !BUTTONS.contains(&button) || !(1..=MAX_CLICKS).contains(&count) {
                return Err("invalid click");
            }
            if route.holds_buttons() || route.holds_keys() {
                return Err("input held");
            }
            point(route, state, x, y)?;
            let mut steps = vec![Action::Move { x, y }];
            for _ in 0..count {
                steps.extend([true, false].map(|pressed| Action::Button { button, pressed }));
            }
            steps
        }
        Action::ScrollAt { x, y, dx, dy } => {
            let fits = |v: f64| v.abs() <= MAX_SCROLL;
            if !fits(dx) || !fits(dy) || (dx == 0. && dy == 0.) {
                return Err("invalid scroll");
            }
            point(route, state, x, y)?;
            vec![Action::Move { x, y }, Action::Scroll { x: dx, y: dy }]
        }
        Action::Chord(codes) => {
            let repeated = |(i, code)| codes[..i].contains(code);
            if codes.is_empty()
                || codes.len() > MAX_CHORD
                || !codes.iter().all(|code| (1..=KEY_MAX).contains(code))
                || codes.iter().enumerate().any(repeated)
            {
                return Err("invalid chord");
            }
            if route.holds_buttons() || route.holds_keys() {
                return Err("input held");
            }
            route.can_type(state)?;
            let key = |pressed| move |&code: &u32| Action::Key { code, pressed };
            (codes.iter().map(key(true)))
                .chain(codes.iter().rev().map(key(false)))
                .collect()
        }
        single => return route.send(state, single),
    };
    for step in steps {
        if let Err(error) = route.send(state, step) {
            tracing::warn!(error, "a checked agent action stopped halfway");
            route.cancel(state);
            return Err(error);
        }
    }
    Ok(())
}

fn point(route: &mut impl Route, state: &State, x: f64, y: f64) -> Delivery {
    if !valid_delta(x, y) {
        return Err("invalid coordinates");
    }
    route.can_point(state, Position::new(x, y))
}

impl Route for Devices {
    fn holds_buttons(&self) -> bool {
        !self.buttons.is_empty()
    }

    fn holds_keys(&self) -> bool {
        !self.keyboard.pressed_keys().is_empty()
    }

    fn can_point(&mut self, state: &State, position: Position) -> Delivery {
        let hit = self.pointer_target(state, Some(position))?;
        self.can_reach(&hit.surface)
    }

    fn can_type(&mut self, state: &State) -> Delivery {
        let (_, surface) = self.keyboard_target(state)?;
        self.can_reach(&surface)
    }

    fn send(&mut self, state: &mut State, action: Action) -> Delivery {
        self.deliver(state, action)
    }

    fn cancel(&mut self, state: &mut State) {
        self.clear(state);
    }
}

impl Route for Existing {
    fn holds_buttons(&self) -> bool {
        self.holds_buttons()
    }

    fn holds_keys(&self) -> bool {
        self.holds_keys()
    }

    fn can_point(&mut self, state: &State, position: Position) -> Delivery {
        self.can_point(state, position)
    }

    fn can_type(&mut self, state: &State) -> Delivery {
        self.keyboard_target(state).map(drop)
    }

    fn send(&mut self, state: &mut State, action: Action) -> Delivery {
        self.deliver(state, action)
    }

    fn cancel(&mut self, _: &mut State) {
        self.clear();
    }
}

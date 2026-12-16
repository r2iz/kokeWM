// SPDX-License-Identifier: GPL-3.0-or-later
//! A node's drawn box when its layout box changes within one window size ([`FlipBox`]).

use koke_time::MonoTime;

use super::transition::Transition;
use super::values::{Precision, Values};
use crate::layout::UiRect;
use crate::motion::Animation;

/// A node's drawn box and its fade (m6-plan 4.3a's FLIP): the layout and the hits take the
/// new box at once, the drawing follows. Not used when the window's size changes (the app
/// puts the node [`at`](Self::at) its new box then).
#[derive(Clone, Debug, PartialEq)]
pub struct FlipBox {
    frame: Transition<Values<4>>,
    opacity: Transition<f64>,
    leaving: bool,
}

impl FlipBox {
    /// At rest in `frame`.
    pub fn at(frame: UiRect) -> Self {
        Self {
            frame: Transition::still(Values::of_rect(frame)),
            opacity: Transition::still(1.0),
            leaving: false,
        }
    }

    /// A node that appears in `frame` at `start`: it fades in from 0 as `animation` has it.
    pub fn appearing(frame: UiRect, start: MonoTime, animation: &Animation) -> Self {
        Self {
            opacity: Transition::new(animation, 0.0, 0.0, 1.0, start, Precision::Fraction),
            ..Self::at(frame)
        }
    }

    /// The node's layout box is `to` from `t` on: the drawn box moves there from where it is
    /// drawn at `t`, with its velocity, as `animation` has it (and a leaving node comes
    /// back).
    pub fn move_to(&mut self, to: UiRect, t: MonoTime, animation: &Animation) {
        self.frame
            .retarget(animation, Values::of_rect(to), t, Precision::Px);
        if self.leaving {
            self.opacity
                .retarget(animation, 1.0, t, Precision::Fraction);
            self.leaving = false;
        }
    }

    /// The node is laid out no more from `t` on: it stays in the box drawn at `t` and fades
    /// out as `animation` has it.
    pub fn leave(&mut self, t: MonoTime, animation: &Animation) {
        self.frame = Transition::still(self.frame.sample(t));
        self.opacity
            .retarget(animation, 0.0, t, Precision::Fraction);
        self.leaving = true;
    }

    /// The box drawn at `t`: its SDF's (the box between; never of a negative size).
    pub fn frame(&self, t: MonoTime) -> UiRect {
        self.frame.sample(t).rect()
    }

    /// The node's opacity at `t` from its fade, `0..=1`.
    pub fn opacity(&self, t: MonoTime) -> f64 {
        self.opacity.sample(t).clamp(0.0, 1.0)
    }

    /// Whether the box and the fade are at rest at simulation time `sim_now`.
    pub fn is_done(&self, sim_now: MonoTime) -> bool {
        self.frame.is_done(sim_now) && self.opacity.is_done(sim_now)
    }

    /// Whether a leaving node has faded out at simulation time `sim_now` (the app drops
    /// it).
    pub fn is_gone(&self, sim_now: MonoTime) -> bool {
        self.leaving && self.opacity.is_done(sim_now)
    }
}

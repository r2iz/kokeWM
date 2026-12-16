// SPDX-License-Identifier: GPL-3.0-or-later
//! How a binding's drawn value moves (the table of [`super`]): chasing the value driven while
//! its source is on, going back once it is off (m8-stage5-freeze 1.4, judgment-log 132.3).
//!
//! | Binding | While its source is on | Once it is off |
//! |---|---|---|
//! | no chase, no spin back | the value driven is drawn | from the turn nearest the declared value on the spring given, with the rate at a release and still at a cancel ([`Binding::return_from`]) |
//! | a chase | each start from the value drawn then (an angle's moved by whole turns to the turn nearest the value driven): a timed one along its curve from its start with no velocity, a spring with the velocity drawn | as above, from the value drawn and its rate |
//! | a spin back | as above | from the value drawn with all its turns along its curve, with no rate, over its duration and its milliseconds for each degree (at most [`MAX_SEGMENT_MS`]); a release and a cancel alike |
//!
//! When to start a chase again, and what was drawn, is the app's: these are functions of what
//! it hands in.
//!
//! [`MAX_SEGMENT_MS`]: crate::limits::MAX_SEGMENT_MS

use koke_time::MonoTime;

use super::interaction::Reading;
use super::transition::Transition;
use crate::motion::{Animation, Binding, InputComponent, SpinBack, SpringSpec};

/// How a binding's source went off (what its way back starts with, without a spin back).
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Ending {
    /// A release, the pointer leaving, a move's end: the spring takes the rate on.
    Release,
    /// A cancel (the grab cancelled, a lock, the VT left, an unmap, the binding taken away):
    /// the spring starts still.
    Cancel,
}

impl Binding {
    /// Whether its drawn value chases the value driven (a chase of [`Animation::None`] does
    /// not).
    pub fn chases(&self) -> bool {
        self.chase != Animation::None
    }

    /// Whether its source coming on again lets its way back go on until the source reads (an
    /// angle's first angle; [`Binding::chase`] then starts from the way back's value): with a
    /// chase or a spin back.
    pub fn takes_over(&self) -> bool {
        self.chases() || self.spin_back.is_some()
    }

    /// The chase of `driven` started at `t` from `drawn` (the value drawn then and its rate;
    /// the table of [`self`](self)). One that starts at `driven` and still stays still.
    pub fn chase(&self, drawn: Reading, driven: f64, t: MonoTime) -> Transition<f64> {
        let from = match self.component {
            InputComponent::Angle => drawn.nearest_turn(driven),
            _ => drawn,
        };
        let rate = match self.chase {
            Animation::Spring(_) if from.rate.is_finite() => from.rate,
            _ => 0.0,
        };
        if from.value == driven && rate == 0.0 {
            return Transition::still(driven);
        }
        Transition::new(
            &self.chase,
            from.value,
            rate,
            driven,
            t,
            self.target.precision(),
        )
    }

    /// The way back to `to` started at `t` from `drawn` (the value drawn then and its rate) as
    /// `ending` ended its source: by its spin back, else on `spring` (the table of
    /// [`self`](self)).
    pub fn going_back(
        &self,
        drawn: Reading,
        to: f64,
        t: MonoTime,
        ending: Ending,
        spring: SpringSpec,
    ) -> Transition<f64> {
        let precision = self.target.precision();
        match &self.spin_back {
            Some(spin) => Transition::new(
                &Animation::Timed {
                    duration_ms: lasting(spin, drawn.value - to),
                    curve: spin.curve.clone(),
                },
                drawn.value,
                0.0,
                to,
                t,
                precision,
            ),
            None => {
                let from = self.return_from(drawn, to);
                match ending {
                    Ending::Release => from.release(to, t, spring, precision),
                    Ending::Cancel => from.cancel(to, t, spring, precision),
                }
            }
        }
    }
}

/// How long `spin` takes back over `degrees`: its duration and its milliseconds for each
/// degree, rounded (a timed transition holds it to
/// [`MAX_SEGMENT_MS`](crate::limits::MAX_SEGMENT_MS)).
fn lasting(spin: &SpinBack, degrees: f64) -> u32 {
    let per_degree = f64::from(spin.ms_per_degree.max(0.0));
    (f64::from(spin.duration_ms) + per_degree * degrees.abs()).round() as u32
}

#[cfg(test)]
mod tests;

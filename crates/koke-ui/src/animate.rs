// SPDX-License-Identifier: GPL-3.0-or-later
//! How a decoration's drawn values move over time (m6-plan 3.61, 4.3a; ADR-031 decisions
//! 14-16, 34-37): the pure models the app plays a window's springs, timed animations, FLIP
//! boxes, tracks and interaction values with, each a function of the times it is given (a
//! frame's target presentation time to sample, the simulation clock's to judge the end).
//! Nothing here reads a clock, keeps a window or asks for a frame: that is the app's
//! (m6-plan U5), which hands the values to [`crate::UiScene`] through [`crate::Animator`].
//!
//! | Model | Rule |
//! |---|---|
//! | [`Transition`] | an implicit animation of a value: still ([`Animation::None`]), a spring (`ω = 2π / response`, `ζ` = damping fraction, mass 1; [`SpringSpec`]'s ranges clamped) or timed (at most 5000 ms, along its curve) |
//! | landing | a spring lands exactly on its target, with no velocity, once its distance and speed stay under its [`Precision`]'s step (and per second); one that has not landed by [`MAX_SPRING`] jumps there ([`Transition::capped`]) |
//! | interruption | a new target starts from the value and the velocity at that time (`Anim::continuing` for a timed one, where its curve allows) |
//! | [`FlipBox`] | a node's drawn box moves from its last box to its new one (its SDF the box between; its content keeps its laid-out size, [`crate::UiScene`]); appearing fades in from 0, leaving fades out in the last box |
//! | [`TrackPlay`] | a track's segments after its trigger: each waits its delay, then moves from the value before along its curve; the first takes over the value and the velocity the property had (when it waits no delay); later rounds of `repeat` start again from the value at the trigger; the end value is kept; values are clamped to the property's range |
//! | layering | [`MotionValue::overlay`]: a track's offset and rotation add to the value under it, its scale, opacity and tint multiply; the sum is clamped to the style's ranges |
//! | interaction | [`InputComponent::read`] gives a [`Reading`] (a value and its rate per second); [`Reading::through`] its stages (a [`Stage`]'s slope: `Map`'s ratio, 1 inside `Clamp` and 0 outside, `Rubber`'s `1 / (1 + d / range)²` past an end); [`Reading::release`] hands the rate to a spring, [`Reading::cancel`] starts it still |
//! | input velocity | [`Velocity`]: the least squares slope of the samples of the last [`VELOCITY_WINDOW`], each axis clamped to ±[`MAX_INPUT_SPEED`] px/s; 0 with fewer than 2 samples, and 0 exactly once the input's last move left the window ([`Velocity::still_from`]: samples of the same position do not keep it moving) |
//! | angle | [`Heading`]: the pointer's velocity's or the press's offset's direction (degrees clockwise from +X) with a dead zone that keeps the angle before, still; [`Binding::drive`] unwinds it after its stages to the turn nearest the value it drove before and winds it back by whole turns past ±[`MAX_UNWOUND_ANGLE`]; [`Binding::return_from`] returns from the turn nearest the declared value (m8-stage5-freeze 1.4) |
//! | chase and way back | [`Binding::chase`]: a binding's drawn value chases the value driven, each start from the value drawn (a timed one with no velocity, a spring with the velocity drawn, an angle's from the turn nearest the value driven); [`Binding::going_back`]: by its spin back from the value drawn with all its turns, with no rate, over its duration and its milliseconds per degree, else as [`Binding::return_from`] and the release or the cancel ([`Ending`]) have it (m8-stage5-freeze 1.4, judgment-log 132.3) |
//!
//! [`Animation::None`]: crate::Animation::None
//! [`SpringSpec`]: crate::SpringSpec
//! [`Stage`]: crate::Stage
//! [`MotionValue::overlay`]: crate::MotionValue::overlay
//! [`InputComponent::read`]: crate::InputComponent::read
//! [`MAX_SPRING`]: crate::limits::MAX_SPRING
//! [`VELOCITY_WINDOW`]: crate::limits::VELOCITY_WINDOW
//! [`MAX_INPUT_SPEED`]: crate::limits::MAX_INPUT_SPEED
//! [`MAX_UNWOUND_ANGLE`]: crate::limits::MAX_UNWOUND_ANGLE
//! [`Binding::drive`]: crate::Binding::drive
//! [`Binding::return_from`]: crate::Binding::return_from
//! [`Binding::chase`]: crate::Binding::chase
//! [`Binding::going_back`]: crate::Binding::going_back

mod bound;
mod flip;
mod heading;
mod interaction;
mod track;
mod transition;
mod values;

#[cfg(test)]
mod tests;

pub use bound::Ending;
pub use flip::FlipBox;
pub use heading::Heading;
pub use interaction::{Input, Reading, Velocity};
pub use track::{MotionKind, TrackPlay};
pub use transition::Transition;
pub use values::{Precision, Values};

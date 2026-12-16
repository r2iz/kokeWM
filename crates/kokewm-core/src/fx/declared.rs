// SPDX-License-Identifier: GPL-3.0-or-later
//! The effects the policy declared, as fx evaluates them (m7-plan 4.4; ADR-032 decisions 3,
//! 4): C# declares, Rust evaluates, with no round trip a frame.
//!
//! | Step | What fx does |
//! |---|---|
//! | compile | [`DeclaredEffect::compile`] checks each case's two programs with koke-ir against what fx will feed them (the start entry watched on the driven values' places only: J-5650) |
//! | start | a [`StartContext`] (the trigger, its direction, the resolved duration, curve and params, the rectangles, the origin) picks the case of the atoms that hold and runs its start program once |
//! | drive | each driven value moves on its channel with koke-ui's models: Fresh, or Carry from the transition it interrupts (same channel and precision only), a spring, a timed curve or segments; a bound channel is Held while the interaction holds it, then Returning to its rest value |
//! | frame | the frame program gives the look each frame: the drawn rectangle's edges (finite, right ≥ left, bottom ≥ top, or the window is back at its rest at once), clamped to the hull of the rectangles kokeWM holds grown by the reach; alpha, rotation, squeeze, crossfade |
//! | end | every channel landed and none held: the identity, exactly |
//! | follow | a window that moves or resizes while it runs: the frame's edges are mapped from the rest it started at to the rest it has now (J-6173) |
//! | settle | the copy's default tier holds an effect whose cases land within 10 s ([`settles`]) |

mod channel;
mod program;
mod run;
mod settle;
mod start;

/// The E0/E1 join's grid of the SDK's samples (koke-ir's reader), for fx's and the app's
/// tests.
#[cfg(test)]
#[path = "../../../koke-ir/tests/effects_grid/mod.rs"]
pub(crate) mod effects_grid;
#[cfg(test)]
pub(crate) mod kir;
#[cfg(test)]
pub(crate) mod tests;

pub(crate) use channel::Taken;
pub(crate) use program::{
    Atom, BindingParts, CaseParts, Channel, ConfigTable, DeclaredEffect, DeclaredError,
    EffectParts, FrameSymbol, Kind, LookChannel, Motion, Output, ProgramParts, SegmentParts,
    ShaderParts, Source, ValueParts,
};
pub(crate) use run::{Evaluated, Run};
pub(crate) use settle::settles;
pub(crate) use start::{Facts, Origin, StartContext, StartSymbol, Timing};

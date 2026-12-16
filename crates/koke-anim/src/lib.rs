// SPDX-License-Identifier: GPL-3.0-or-later
//! Animation math as pure functions of time: easing curves, duration animations, analytic
//! springs, the wobbly window model on the 1/240 s grid (ADR-006 decisions 6–8, ADR-027
//! decision 8), and the policy's declared simulations run by the same rules (koke-ir's
//! programs; ADR-032 decision 14, m7-plan 4.5).
//!
//! Nothing here reads a clock. Every operation takes the times it needs: a frame's target
//! presentation time to sample, and the simulation clock's time to step, change or judge
//! completion. A jump of the simulation clock puts every animation in its end state
//! (`jump`).
//!
//! ```
//! use std::time::Duration;
//! use koke_anim::{Anim, Curve};
//! use koke_time::MonoTime;
//!
//! let start = MonoTime::from_since_origin(Duration::from_secs(1));
//! let fade = Anim::new(0.0, 1.0, start, Duration::from_millis(250), Curve::wf_linear());
//! let halfway = start.checked_add(Duration::from_millis(125)).unwrap();
//! assert_eq!(fade.sample(halfway), 0.5);
//! assert!(fade.is_done(start.checked_add(Duration::from_millis(250)).unwrap()));
//! ```
#![warn(missing_docs)]

mod anim;
mod curve;
mod declared_simulation;
mod grid;
mod ir_simulation;
mod mesh_simulation;
mod spring;
#[cfg(test)]
mod test_programs;
mod time;
mod vector;
pub mod wobbly;

pub use anim::Anim;
pub use curve::{CubicBezier, Curve, CurveError, Lut};
pub use declared_simulation::{
    DeclaredSimulation, EVENT_COST, EntryProgram, MAX_REACH, MAX_SETTLE_MS, MAX_SLOTS, MeshLayout,
    STEP_COST, SimEntry, SimInput, SimSymbol, SimulationError, SimulationParts,
};
pub use ir_simulation::IrSimulation;
pub use mesh_simulation::MeshSimulation;
pub use spring::{Spring, SpringError, SpringParams};
pub use vector::VectorSpace;
pub use wobbly::{Wobbly, WobblyError, WobblyMesh, WobblyParams};

// SPDX-License-Identifier: GPL-3.0-or-later
//! The overview parity tool (O4; m7-plan 7's gate table, the O row): one world driven through
//! today's Rust mode and through a declared mode (a tier-4 fixture's, through the app's
//! mapping) at the same fixed times and inputs, their scenes copied into one shape and
//! compared node by node. L2: two fixtures, each with a host of the fourth stage the tool
//! plays; the clock of the test's thread is pinned, so both worlds see the same times.
//!
//! | Part | |
//! |---|---|
//! | [`world`] | a world (outputs with scales, groups on a grid, windows shown, minimized and hidden, config.toml's values) built twice, and the steps both sides take: keys, the pointer, buttons, the wheel, the policy's answers, the clock, samples |
//! | [`copy`] | what an output shows of a mode, in one shape for both: the parts nearest first (a window's thumbnail, a face, the panels) with their homographies and tints, the background, fx's windows in place (their names, alphas and front), what the pointer does at chosen points, the mode's phase and what was asked of the policy |
//! | [`diff`] | the comparison within the gate's tolerances (a homography's entries 1e-6, a tint 1e-9; the parts, their order where they overlap and the hits equal; each side shows its own kind of mode) and its table: step, node, field, Rust, declared, delta |
//!
//! Each side's mode is whatever the scene shows: today's expo and switcher (`SceneOverview`),
//! today's cube (`SceneCube`), today's fast switcher (fx's windows in place alone) and a declared mode
//! (`SceneDeclared`); the hits are read through the modes' own read-only accessors (the expo's
//! `expo_under`, a declared mode's `declared_hovered` and `declared_clicked`).

pub(crate) mod copy;
pub(crate) mod diff;
pub(crate) mod world;

#[cfg(feature = "gpu-tests")]
pub(in crate::app::overview) mod cube_gpu_tests;
#[cfg(test)]
mod cube_tests;
#[cfg(test)]
mod expo_tests;
#[cfg(test)]
mod fast_switcher_tests;
#[cfg(feature = "gpu-tests")]
mod grid_gpu_tests;
#[cfg(test)]
mod scenario;
#[cfg(test)]
mod switcher_tests;
#[cfg(test)]
mod tests;

use koke_policy::contract::{Command, DeclareOverview};
use koke_time::Clock as _;

use self::diff::{Report, Tolerances};
use self::world::{Side, Step, World};
use crate::app::clock::{MonotonicClock, pinned::Pin};

/// Drives `world` through today's Rust modes and through `declared` (as a host of the fourth
/// stage declares them: a reset, then each) by `script`, comparing the two at each sample
/// within `tolerances`.
pub(crate) fn run(
    world: &World,
    script: &[Step],
    declared: Vec<DeclareOverview>,
    tolerances: Tolerances,
) -> Report {
    let start = MonotonicClock.now();
    let pin = Pin::at(start);
    let mut batch = vec![Command::ResetDeclarations];
    batch.extend(
        declared
            .into_iter()
            .map(|m| Command::DeclareOverview(Box::new(m))),
    );
    let mut rust = Side::new(world, Vec::new(), start);
    let mut declared = Side::new(world, batch, start);
    let mut report = Report::default();
    for step in script {
        if let Step::At(ms) = step {
            pin.set(world::after(start, *ms));
        }
        rust.step(step);
        declared.step(step);
        if let Step::Sample { name, probes } = step {
            let (a, b) = (rust.copy(probes), declared.copy(probes));
            report.compare(name, &a, &b, tolerances);
        }
    }
    report
}

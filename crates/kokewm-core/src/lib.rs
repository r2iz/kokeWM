// SPDX-License-Identifier: GPL-3.0-or-later
//! Compositor core: Smithay integration, domain modules and the composition root.
// `unsafe` is denied (workspace lints) except on the shm copy of `vk_smithay` (ADR-014),
// which is held to koke-gpu's audit rules.
#![deny(
    clippy::undocumented_unsafe_blocks,
    clippy::multiple_unsafe_ops_per_block
)]

pub mod app;
mod backend;
mod capture;
mod config;
mod cursor;
mod decor;
mod defaults;
mod drm_modifiers;
mod ei;
mod elements;
mod fx;
mod geom_bridge;
mod icons;
mod ime;
mod input;
mod output;
mod protocols;
pub mod reap;
mod vk_smithay;
pub mod wm;

#[cfg(feature = "testkit")]
pub mod testkit;

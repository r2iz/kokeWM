// SPDX-License-Identifier: GPL-3.0-or-later
//! The overview modes the policy declares (m7-plan 4.6; ADR-032 decision 15;
//! m7-stage4-freeze 1.4): C# declares, Rust evaluates each frame, with no round trip. Pure:
//! no wire type, no GPU, no app state; the app maps the contract onto [`mode::ModeParts`] and wires
//! the result to the state machine, the drawing and the input (O2, O3).
//!
//! | Part | What it does |
//! |---|---|
//! | [`mode`] | the declaration in kokeWM's terms: the fixed properties (source, closing, the held modifiers, the group switch), templates, programs and where their inputs come from, driven values, the drag, the wheel, the inputs and their actions |
//! | [`check`] | [`check::DeclaredMode::check`]: what the freeze table refuses, typed ([`check::ModeError`]): a program koke-ir refuses, one over 8,192 units, the wrong interface, and the expanded worst-case cost over 65,536 units |
//! | [`scene`] | [`scene::Scene`]: one open mode's frames: the templates over the items to nodes far to near, the hits near to far from the same frame, the share's cut |
//! | [`values`] | the driven values: value and velocity, retargeted, kept by the items' stable IDs |
//! | [`choice`] | how the choice moves: steps, numbers, directions (corners step diagonally: U6) |
//! | [`rules`] | the input rules: paging snap, hover, the click under the pointer, wheel notches, the drag's axes |
//! | [`facts`] | what the app derives: whether an output change ends the mode, the draw paths it uses |
//! | [`watch`] | the CPU watch of the modes |
//! | [`sound`] | the copy's default tier's condition on a mode: finite and projecting at fixed states (m7-plan 4.8) |

pub(crate) mod check;
pub(crate) mod choice;
pub(crate) mod facts;
pub(crate) mod mode;
pub(crate) mod rules;
pub(crate) mod scene;
pub(crate) mod sound;
pub(crate) mod values;
pub(crate) mod watch;

#[cfg(test)]
mod measure;
#[cfg(test)]
mod tests;

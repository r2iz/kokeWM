// SPDX-License-Identifier: GPL-3.0-or-later
//! Uninhabited marker types naming a coordinate space (unit + origin + orientation).

/// Logical coordinates of the whole desktop, with all outputs laid out side by side.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum GlobalLogical {}

/// Logical coordinates of one output, with the origin at the output's top-left.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum OutputLogical {}

/// Physical pixels of one output after its transform is applied
/// (the meaning of Smithay's `Physical`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum OutputPhysical {}

/// Physical pixels in the orientation of the mode / scanout buffer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Framebuffer {}

/// Coordinates of a client buffer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Buffer {}

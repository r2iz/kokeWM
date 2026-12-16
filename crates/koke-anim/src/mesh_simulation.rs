// SPDX-License-Identifier: GPL-3.0-or-later
//! The one surface a window's mesh simulation is driven through: the built-in
//! [`Wobbly`](crate::Wobbly) (the reference) and a declared [`IrSimulation`](crate::IrSimulation)
//! alike (m7-plan 4.5), so that the caller holds either without knowing which.

use koke_geom::{GlobalLogical, Point, Rect, Scale120};
use koke_time::MonoTime;

use crate::WobblyMesh;

/// A window's mesh on the 1/240 s grid from its grab until it rests. A change steps to its
/// time first and acts on the steps after it (ADR-006 decision 8); sampling is a pure
/// function of the time asked.
pub trait MeshSimulation: std::fmt::Debug {
    /// The pointer grabs the window at `p`.
    fn grab(&mut self, p: Point<f64, GlobalLogical>, now: MonoTime);
    /// The window's rectangle moved to `origin` (its top-left).
    fn drag_to(&mut self, origin: Point<f64, GlobalLogical>, now: MonoTime);
    /// The pointer lets go.
    fn release(&mut self, now: MonoTime);
    /// The window's rectangle changed size (and maybe place).
    fn resize(&mut self, rect: Rect<f64, GlobalLogical>, now: MonoTime);
    /// The scale whose physical pixels judge rest.
    fn set_scale(&mut self, scale: Scale120);
    /// Steps up to the first grid point at or after `until` (a capped number of steps).
    fn step(&mut self, until: MonoTime);
    /// The mesh at `t`.
    fn sample(&self, t: MonoTime) -> WobblyMesh;
    /// Whether the latest state is at rest.
    fn is_settled(&self) -> bool;
    /// Whether the mesh at `t` is exactly the rectangle.
    fn rests_at(&self, t: MonoTime) -> bool;
    /// Whether the mesh rests at `t` and every time after it, and nothing holds it.
    fn rests_since(&self, t: MonoTime) -> bool;
    /// Whether the mesh is off its rest at `t` or some time after it.
    fn moves_after(&self, t: MonoTime) -> bool;
    /// Whether the pointer holds the window.
    fn is_grabbed(&self) -> bool;
    /// The rectangle the mesh rests on.
    fn rect(&self) -> Rect<f64, GlobalLogical>;
    /// Puts the mesh at rest at the grid point at or after `to` (a jump of the clock).
    fn jump(&mut self, to: MonoTime);
}

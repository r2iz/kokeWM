// SPDX-License-Identifier: GPL-3.0-or-later AND HPND-sell-variant
//
// The spring model (the 4×4 grid of objects joined by springs, its forces, the friction,
// the mass, the nearest object as the anchor of a grab and the grab's kick) is ported from
// Compiz's wobbly.c, as carried by Wayfire's plugins/wobbly/wobbly.c (commit 4c34a7bf),
// under this notice:
//
// Copyright © 2005 Novell, Inc.
// Copyright © 2014 Scott Moreau
//
// Permission to use, copy, modify, distribute, and sell this software
// and its documentation for any purpose is hereby granted without
// fee, provided that the above copyright notice appear in all copies
// and that both that copyright notice and this permission notice
// appear in supporting documentation, and that the name of
// Novell, Inc. not be used in advertising or publicity pertaining to
// distribution of the software without specific, written prior permission.
// Novell, Inc. makes no representations about the suitability of this
// software for any purpose. It is provided "as is" without express or
// implied warranty.
//
// NOVELL, INC. DISCLAIMS ALL WARRANTIES WITH REGARD TO THIS SOFTWARE,
// INCLUDING ALL IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS, IN
// NO EVENT SHALL NOVELL, INC. BE LIABLE FOR ANY SPECIAL, INDIRECT OR
// CONSEQUENTIAL DAMAGES OR ANY DAMAGES WHATSOEVER RESULTING FROM LOSS
// OF USE, DATA OR PROFITS, WHETHER IN AN ACTION OF CONTRACT,
// NEGLIGENCE OR OTHER TORTIOUS ACTION, ARISING OUT OF OR IN CONNECTION
// WITH THE USE OR PERFORMANCE OF THIS SOFTWARE.
//
// Author: David Reveman <davidr@novell.com>
//         Scott Moreau <oreaus@gmail.com>
//
// Spring model implemented by Kristian Hogsberg.
//
// kokeWM's changes: the integration runs on the global 1/240 s grid instead of 15 ms steps,
// keeps the states of the last 250 ms for pure sampling, caps the steps per call, snaps to
// the exact rest when settled, and keeps the anchor pinned after a release so that the mesh
// settles on the window's logical rectangle (ADR-006 decisions 6 and 7, ADR-027 decision 8).
//! The wobbly window model: a 4×4 grid of control points joined by springs, integrated on
//! the global 1/240 s grid (ADR-006 decision 7).
//!
//! The grid is the window's logical rectangle in global logical coordinates; one point, the
//! anchor, is pinned to its place on the rectangle and the others follow it on springs. The
//! window's logical rectangle stays the truth: the mesh is drawn, never hit-tested, and it
//! settles back on the rectangle exactly.

use std::collections::VecDeque;

use koke_geom::{GlobalLogical, Point, Rect, Scale120, Size};
use koke_time::MonoTime;

use crate::grid;

/// Control points per row and per column.
const GRID: usize = 4;
const POINTS: usize = GRID * GRID;
/// Wayfire's (and Compiz's) mass of a control point.
const MASS: f64 = 15.0;
/// The model's unit of time: Compiz's step of 15 ms. Velocities are in pixels per step.
const MODEL_STEP_SECS: f64 = 0.015;
/// One grid step (1/240 s) in model steps.
const H: f64 = 1.0 / (240.0 * MODEL_STEP_SECS);
/// The velocity Compiz's grab gives the anchor's neighbours, per pixel of spring length.
const GRAB_KICK: f64 = 0.05;
/// The control point Compiz anchors before the first grab: the middle of the grid.
const MIDDLE_ANCHOR: usize = GRID * ((GRID - 1) / 2) + (GRID - 1) / 2;
/// Rest: within this many physical pixels of the place on the rectangle...
const REST_DISTANCE_PX: f64 = 0.25;
/// ...at no more than this many physical pixels per second.
const REST_SPEED_PX: f64 = 1.0;
/// The states the mesh holds for sampling: the 60 steps of 250 ms (koke-timing's
/// `MAX_SIM_ADVANCE`, the farthest a frame's target is behind the simulation) and the one
/// at or after the simulation's time.
const HELD_STATES: usize = 62;

/// Why wobbly parameters were refused.
#[derive(Debug, Clone, Copy, PartialEq, thiserror::Error)]
pub enum WobblyError {
    /// A parameter is not a finite number in `(0, 50]`, the range the integration is stable
    /// in.
    #[error("wobbly {name} {value} is outside (0, 50]")]
    OutOfRange {
        /// The parameter's name.
        name: &'static str,
        /// The rejected value.
        value: f64,
    },
}

/// The physics of the springs, in Wayfire's units.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WobblyParams {
    friction: f64,
    spring_k: f64,
}

impl WobblyParams {
    /// Wayfire's defaults (and the user's configuration): friction 3.0, spring_k 8.0.
    pub const WAYFIRE: WobblyParams = WobblyParams {
        friction: 3.0,
        spring_k: 8.0,
    };

    /// `friction` and `spring_k` as Wayfire's options of those names.
    pub fn new(friction: f64, spring_k: f64) -> Result<Self, WobblyError> {
        let in_range = |name, value: f64| {
            if value > 0.0 && value <= 50.0 {
                Ok(value)
            } else {
                Err(WobblyError::OutOfRange { name, value })
            }
        };
        Ok(WobblyParams {
            friction: in_range("friction", friction)?,
            spring_k: in_range("spring_k", spring_k)?,
        })
    }
}

/// The 16 control points of the bicubic Bézier patch that draws the window, row by row from
/// the top-left, in global logical coordinates.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WobblyMesh {
    points: [Point<f64, GlobalLogical>; 16],
}

impl WobblyMesh {
    /// The mesh of these control points, row by row from the top-left.
    pub(crate) fn of(points: [Point<f64, GlobalLogical>; 16]) -> Self {
        Self { points }
    }

    /// The control points, row by row from the top-left.
    pub fn points(&self) -> &[Point<f64, GlobalLogical>; 16] {
        &self.points
    }

    /// The mesh of a window whose rectangle `from` moved to `to` without the springs being
    /// told: each point keeps its place relative to the rectangle, scaled with its size (an
    /// empty edge keeps its scale). The same mesh if `to` is `from`.
    pub fn carried(&self, from: Rect<f64, GlobalLogical>, to: Rect<f64, GlobalLogical>) -> Self {
        if from == to {
            return *self;
        }
        let ratio = |to: f64, from: f64| if from > 0.0 { to / from } else { 1.0 };
        let (kx, ky) = (
            ratio(to.width(), from.width()),
            ratio(to.height(), from.height()),
        );
        Self {
            points: self.points.map(|p| {
                Point::new(
                    to.left() + (p.x() - from.left()) * kx,
                    to.top() + (p.y() - from.top()) * ky,
                )
            }),
        }
    }

    /// The smallest rectangle holding every control point, and so the patch.
    pub fn bounds(&self) -> Rect<f64, GlobalLogical> {
        let xs = self.points.iter().map(|p| p.x());
        let ys = self.points.iter().map(|p| p.y());
        let (left, right) = xs.fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), x| {
            (lo.min(x), hi.max(x))
        });
        let (top, bottom) = ys.fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), y| {
            (lo.min(y), hi.max(y))
        });
        Rect::from_edges(left, top, right, bottom)
            .expect("the mesh of a stable integration is finite")
    }
}

/// One window's wobbly mesh from its grab until it settles.
///
/// The state advances only by [`Wobbly::step`], on the grid point at or after the time
/// asked; [`Wobbly::sample`] interpolates the states held, so the order in which outputs
/// sample does not matter. A change ([`Wobbly::grab`], [`Wobbly::drag_to`],
/// [`Wobbly::release`], [`Wobbly::resize`]) first steps to its time and acts on the steps
/// after it (ADR-006 decision 8).
#[derive(Debug, Clone, PartialEq)]
pub struct Wobbly {
    params: WobblyParams,
    scale: Scale120,
    /// The window's logical rectangle: where the mesh comes to rest.
    rect: Rect<f64, GlobalLogical>,
    /// The control point pinned to its place on the rectangle.
    anchor: usize,
    grabbed: bool,
    /// The state at grid point `tick`, the latest.
    nodes: [Node; POINTS],
    tick: u128,
    /// The positions at consecutive grid points up to `tick`, oldest first.
    held: VecDeque<(u128, [[f64; 2]; POINTS])>,
}

/// One control point: position in global logical pixels, velocity in pixels per model step.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Node {
    position: [f64; 2],
    velocity: [f64; 2],
}

impl Wobbly {
    /// The most grid steps one [`Wobbly::step`] integrates; a longer one jumps
    /// ([`Wobbly::jump`]). 250 ms is 60 steps, and the first point may need one more.
    pub const MAX_STEPS_PER_CALL: u64 = 61;

    /// A mesh at rest on `rect` at `now`, with the threshold of rest in physical pixels of
    /// `scale`.
    pub fn new(
        rect: Rect<f64, GlobalLogical>,
        scale: Scale120,
        params: WobblyParams,
        now: MonoTime,
    ) -> Self {
        let mut wobbly = Wobbly {
            params,
            scale,
            rect,
            anchor: MIDDLE_ANCHOR,
            grabbed: false,
            nodes: [Node {
                position: [0.0; 2],
                velocity: [0.0; 2],
            }; POINTS],
            tick: grid::ceil(now),
            held: VecDeque::with_capacity(HELD_STATES),
        };
        wobbly.rest();
        wobbly
    }

    /// The pointer grabs the window at `p`: the nearest control point becomes the anchor,
    /// and its neighbours get Compiz's kick.
    pub fn grab(&mut self, p: Point<f64, GlobalLogical>, now: MonoTime) {
        self.step(now);
        let distance = |node: &Node| (node.position[0] - p.x()).hypot(node.position[1] - p.y());
        let mut nearest = 0;
        for (i, node) in self.nodes.iter().enumerate() {
            if distance(node) < distance(&self.nodes[nearest]) {
                nearest = i;
            }
        }
        self.anchor = nearest;
        self.grabbed = true;
        let rest = self.rest_offsets();
        for (a, b) in SPRINGS {
            let offset = [rest[b][0] - rest[a][0], rest[b][1] - rest[a][1]];
            let (kicked, sign) = if a == nearest {
                (b, -1.0)
            } else if b == nearest {
                (a, 1.0)
            } else {
                continue;
            };
            for (velocity, length) in self.nodes[kicked].velocity.iter_mut().zip(offset) {
                *velocity += sign * length * GRAB_KICK;
            }
        }
    }

    /// The window's logical rectangle moved to `origin` (its top-left); the anchor follows.
    ///
    /// # Panics
    /// If `origin` is not finite.
    pub fn drag_to(&mut self, origin: Point<f64, GlobalLogical>, now: MonoTime) {
        self.step(now);
        self.rect = Rect::new(origin, self.rect.size())
            .expect("a moved rectangle of finite origin and size is valid");
    }

    /// The pointer lets go. The anchor stays where the rectangle puts it.
    pub fn release(&mut self, now: MonoTime) {
        self.step(now);
        self.grabbed = false;
    }

    /// The window's logical rectangle changed size (and maybe place): the springs take the
    /// new size and the mesh wobbles into it.
    pub fn resize(&mut self, rect: Rect<f64, GlobalLogical>, now: MonoTime) {
        self.step(now);
        self.rect = rect;
    }

    /// The scale whose physical pixels judge rest (the largest of the outputs the window is
    /// on).
    pub fn set_scale(&mut self, scale: Scale120) {
        self.scale = scale;
    }

    /// Integrates up to the first grid point at or after `until`. Monotonic: a time not
    /// after the state's does nothing. More than [`Wobbly::MAX_STEPS_PER_CALL`] steps jump.
    pub fn step(&mut self, until: MonoTime) {
        let target = grid::ceil(until);
        let Some(steps) = target.checked_sub(self.tick).filter(|&n| n > 0) else {
            return;
        };
        if steps > u128::from(Self::MAX_STEPS_PER_CALL) {
            self.tick = target;
            self.rest();
            return;
        }
        for _ in 0..steps {
            self.integrate();
            self.tick += 1;
            if self.is_settled() {
                self.nodes = self.rest_nodes();
            }
            self.hold();
        }
    }

    /// The mesh at `t`, interpolated linearly between the held grid states: the oldest held
    /// state before them, the latest after it.
    pub fn sample(&self, t: MonoTime) -> WobblyMesh {
        let (k, fraction) = grid::floor(t);
        let (oldest, _) = self.held[0];
        let positions = if k >= self.tick {
            self.held[self.held.len() - 1].1
        } else if k < oldest {
            self.held[0].1
        } else {
            let i = usize::try_from(k - oldest).expect("held states are few");
            let (a, b) = (&self.held[i].1, &self.held[i + 1].1);
            std::array::from_fn(|n| {
                std::array::from_fn(|axis| a[n][axis] + (b[n][axis] - a[n][axis]) * fraction)
            })
        };
        WobblyMesh {
            points: positions.map(|[x, y]| Point::new(x, y)),
        }
    }

    /// Whether every control point is within 0.25 physical pixels of its place on the
    /// rectangle and moves at no more than 1 physical pixel per second. A settled mesh is
    /// exactly the rectangle.
    pub fn is_settled(&self) -> bool {
        let scale = self.scale.as_f64();
        let distance = REST_DISTANCE_PX / scale;
        let speed = REST_SPEED_PX / scale * MODEL_STEP_SECS;
        self.nodes
            .iter()
            .zip(self.rest_nodes())
            .all(|(node, rest)| {
                let [dx, dy] = [
                    node.position[0] - rest.position[0],
                    node.position[1] - rest.position[1],
                ];
                dx.hypot(dy) <= distance && node.velocity[0].hypot(node.velocity[1]) <= speed
            })
    }

    /// Whether the mesh at `t` ([`Wobbly::sample`]) is exactly at rest on the rectangle: a
    /// pure function of `t`, as the sample is (CP-M4-2's K2-2), unlike [`Wobbly::is_settled`],
    /// which judges the latest state.
    pub fn rests_at(&self, t: MonoTime) -> bool {
        let rest = self.rest_nodes().map(|node| node.position);
        self.sample(t)
            .points
            .iter()
            .zip(rest)
            .all(|(p, [x, y])| p.x() == x && p.y() == y)
    }

    /// Whether the mesh rests at `t` and at every time after it ([`Wobbly::rests_at`]): the
    /// pointer does not hold it, its latest state is settled, and every state held from the
    /// one a sample at `t` sees on rests. A mesh that rests since `t` can be dropped once
    /// no frame samples before `t`.
    pub fn rests_since(&self, t: MonoTime) -> bool {
        !self.grabbed && !self.moves_after(t)
    }

    /// Whether the mesh is off its rest at `t` or at some time after it: its latest state
    /// has not settled, or a state held from the one a sample at `t` sees on is not at rest.
    /// A grab's kick shows only from the next point of the grid on: a sample before it rests
    /// ([`Wobbly::rests_at`]), yet the mesh moves after it (CP-M4-4 R1-3).
    pub fn moves_after(&self, t: MonoTime) -> bool {
        if !self.is_settled() {
            return true;
        }
        let (k, _) = grid::floor(t);
        let rest = self.rest_nodes().map(|node| node.position);
        let first = self
            .held
            .partition_point(|(tick, _)| *tick < k)
            .saturating_sub(1);
        self.held
            .iter()
            .skip(first)
            .any(|(_, positions)| *positions != rest)
    }

    /// Whether the pointer holds the window.
    pub fn is_grabbed(&self) -> bool {
        self.grabbed
    }

    /// The window's logical rectangle, which the mesh settles on.
    pub fn rect(&self) -> Rect<f64, GlobalLogical> {
        self.rect
    }

    /// Puts the mesh at rest on its rectangle at the grid point at or after `to` (a jump of
    /// the simulation clock). A grab goes on.
    pub fn jump(&mut self, to: MonoTime) {
        self.tick = self.tick.max(grid::ceil(to));
        self.rest();
    }

    /// Rest on the rectangle at `tick`, holding only that state: every earlier sample sees
    /// it too.
    fn rest(&mut self) {
        self.nodes = self.rest_nodes();
        self.held.clear();
        self.hold();
    }

    fn hold(&mut self) {
        if self.held.len() == HELD_STATES {
            self.held.pop_front();
        }
        self.held
            .push_back((self.tick, self.nodes.map(|node| node.position)));
    }

    /// Each control point's place relative to the rectangle's top-left: thirds of its size.
    fn rest_offsets(&self) -> [[f64; 2]; POINTS] {
        let size: Size<f64, GlobalLogical> = self.rect.size();
        let last = (GRID - 1) as f64;
        std::array::from_fn(|i| {
            let (col, row) = ((i % GRID) as f64, (i / GRID) as f64);
            [col * size.w() / last, row * size.h() / last]
        })
    }

    fn rest_nodes(&self) -> [Node; POINTS] {
        let (left, top) = (self.rect.left(), self.rect.top());
        self.rest_offsets().map(|[dx, dy]| Node {
            position: [left + dx, top + dy],
            velocity: [0.0; 2],
        })
    }

    /// One grid step of Compiz's model in model time `H`: the springs pull each pair of
    /// neighbours towards their rest offset with half of `spring_k` each, friction slows
    /// every point, and the anchor stays on its place on the rectangle.
    fn integrate(&mut self) {
        let rest = self.rest_offsets();
        let mut force = [[0.0f64; 2]; POINTS];
        for (a, b) in SPRINGS {
            for axis in 0..2 {
                let stretch = self.nodes[b].position[axis]
                    - self.nodes[a].position[axis]
                    - (rest[b][axis] - rest[a][axis]);
                let pull = self.params.spring_k * 0.5 * stretch;
                force[a][axis] += pull;
                force[b][axis] -= pull;
            }
        }
        let anchor_place = [
            self.rect.left() + rest[self.anchor][0],
            self.rect.top() + rest[self.anchor][1],
        ];
        for (i, (node, force)) in self.nodes.iter_mut().zip(force).enumerate() {
            if i == self.anchor {
                *node = Node {
                    position: anchor_place,
                    velocity: [0.0; 2],
                };
                continue;
            }
            let Node { position, velocity } = node;
            for ((x, v), f) in position.iter_mut().zip(velocity.iter_mut()).zip(force) {
                *v += H * (f - self.params.friction * *v) / MASS;
                *x += H * *v;
            }
        }
    }
}

/// The springs: each control point to its right and to its lower neighbour.
const SPRINGS: [(usize, usize); 2 * GRID * (GRID - 1)] = {
    let mut springs = [(0, 0); 2 * GRID * (GRID - 1)];
    let (mut i, mut n) = (0, 0);
    while i < POINTS {
        if i % GRID + 1 < GRID {
            springs[n] = (i, i + 1);
            n += 1;
        }
        if i + GRID < POINTS {
            springs[n] = (i, i + GRID);
            n += 1;
        }
        i += 1;
    }
    springs
};

impl crate::MeshSimulation for Wobbly {
    fn grab(&mut self, p: Point<f64, GlobalLogical>, now: MonoTime) {
        Wobbly::grab(self, p, now);
    }
    fn drag_to(&mut self, origin: Point<f64, GlobalLogical>, now: MonoTime) {
        Wobbly::drag_to(self, origin, now);
    }
    fn release(&mut self, now: MonoTime) {
        Wobbly::release(self, now);
    }
    fn resize(&mut self, rect: Rect<f64, GlobalLogical>, now: MonoTime) {
        Wobbly::resize(self, rect, now);
    }
    fn set_scale(&mut self, scale: Scale120) {
        Wobbly::set_scale(self, scale);
    }
    fn step(&mut self, until: MonoTime) {
        Wobbly::step(self, until);
    }
    fn sample(&self, t: MonoTime) -> WobblyMesh {
        Wobbly::sample(self, t)
    }
    fn is_settled(&self) -> bool {
        Wobbly::is_settled(self)
    }
    fn rests_at(&self, t: MonoTime) -> bool {
        Wobbly::rests_at(self, t)
    }
    fn rests_since(&self, t: MonoTime) -> bool {
        Wobbly::rests_since(self, t)
    }
    fn moves_after(&self, t: MonoTime) -> bool {
        Wobbly::moves_after(self, t)
    }
    fn is_grabbed(&self) -> bool {
        Wobbly::is_grabbed(self)
    }
    fn rect(&self) -> Rect<f64, GlobalLogical> {
        Wobbly::rect(self)
    }
    fn jump(&mut self, to: MonoTime) {
        Wobbly::jump(self, to);
    }
}

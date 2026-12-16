// SPDX-License-Identifier: GPL-3.0-or-later
//! A window's declared simulation, run by kokeWM's rules (ADR-032 decision 14; m7-plan 4.5;
//! the stage-4 freeze table 1.3): the policy's programs say how the state moves, kokeWM
//! says when they run and when the mesh rests.
//!
//! | Rule | |
//! |---|---|
//! | grid | the state advances only on the 1/240 s grid ([`crate::grid`]), at most [`IrSimulation::MAX_STEPS_PER_CALL`] steps a call; more is a forced rest |
//! | events | a change steps to its time first, then runs its entry; `drag`, `resize` and `scale` left out only update their inputs |
//! | rest | every control point within 0.25 physical px of its place on the rest rectangle (its thirds) and at no more than 1 physical px/s, the threshold put in the velocity slots' unit through the mesh's velocity unit: the mesh is then exactly the rectangle, its position slots put at their places and its velocity slots at 0 (the other slots kept: a held mesh's anchor), and a mesh the pointer does not hold rests through `init` |
//! | settle | the declaration's settle time after a release, the mesh rests (forced) |
//! | not finite | an entry that would store NaN or an infinity: the mesh rests (forced) and the simulation reports the fault once ([`IrSimulation::take_fault`]) |
//! | reach | the mesh's control points are clamped to the rest rectangle grown by the declaration's reach (the state keeps its own values) |
//! | forced rest | the whole state anew: `jump` (or `init` without one) for a jump of the clock or a catch-up over the cap, `init` for the others; a mesh the pointer holds keeps its grab after `jump` (the anchor, the pointer and when it last moved; `grab` does not run: U1, J-6550) and is grabbed again where the pointer is after `init`; the first two are reported once for a mesh that moved ([`IrSimulation::take_forced_rest`]) |
//! | output | the 16 control points of the mesh, row by row ([`WobblyMesh`]), sampled as the built-in wobbly's are |

use std::collections::VecDeque;
use std::sync::Arc;

use koke_geom::{GlobalLogical, Point, Rect, Scale120};
use koke_ir::Solver;
use koke_time::MonoTime;

use crate::declared_simulation::{DeclaredSimulation, MESH_POINTS, SimEntry, SimInput, SimSymbol};
use crate::{MeshSimulation, WobblyMesh, grid};

/// Rest: within this many physical pixels of the place on the rectangle...
const REST_DISTANCE_PX: f64 = 0.25;
/// ...at no more than this many physical pixels per second.
const REST_SPEED_PX: f64 = 1.0;
/// The states held for sampling: the 60 steps of 250 ms and the one at or after the time.
const HELD_STATES: usize = 62;
/// A pointer that has not moved for this many grid points (50 ms) is still.
const STILL_TICKS: u128 = 12;

/// One window's declared simulation, from its grab until it rests (the module's table).
#[derive(Debug)]
pub struct IrSimulation {
    body: Arc<DeclaredSimulation>,
    /// Each entry's inputs, its named values resolved.
    feeds: [Vec<Feed>; 8],
    state: Vec<f64>,
    solver: Solver,
    inputs: Vec<f64>,
    scale: Scale120,
    rect: Rect<f64, GlobalLogical>,
    anchor: [f64; 2],
    /// The rectangle's origin at the grab: the pointer is the anchor carried by its move.
    grab_origin: [f64; 2],
    pointer: [f64; 2],
    velocity: [f64; 2],
    /// The latest grid point the pointer moved at and where it is, and the same of the
    /// latest earlier point it moved at: the velocity is over the points between them.
    moved: (u128, [f64; 2]),
    moved_before: (u128, [f64; 2]),
    grabbed: bool,
    /// The state is `init`'s on the rectangle and nothing holds it: no step runs.
    resting: bool,
    /// The latest state is within the rest's thresholds.
    settled: bool,
    released: Option<u128>,
    tick: u128,
    held: VecDeque<(u128, [[f64; 2]; MESH_POINTS])>,
    fault: bool,
    /// A jump of the clock or a catch-up over the cap rested the mesh while it moved.
    forced_rest: bool,
}

/// Where one input's value comes from.
#[derive(Copy, Clone, Debug)]
enum Feed {
    Symbol(SimSymbol),
    Value(f64),
}

/// How a rest renews the state.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum Renew {
    /// `init`.
    Init,
    /// `jump`, or `init` without one (a jump of the clock).
    Jump,
}

/// What a run of an entry did.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum Ran {
    Done,
    LeftOut,
    Fault,
}

impl IrSimulation {
    /// The most grid steps one [`IrSimulation::step`] integrates; a longer one is a forced
    /// rest. 250 ms is 60 steps, and the first point may need one more.
    pub const MAX_STEPS_PER_CALL: u64 = 61;

    /// A mesh at rest on `rect` at `now` (its state `init`'s), with the threshold of rest in
    /// physical pixels of `scale`; the programs' named values are `named`'s.
    pub fn new(
        rect: Rect<f64, GlobalLogical>,
        scale: Scale120,
        body: Arc<DeclaredSimulation>,
        named: &dyn Fn(&str) -> f64,
        now: MonoTime,
    ) -> Self {
        let feeds = SimEntry::ALL.map(|entry| {
            body.entry(entry).map_or_else(Vec::new, |checked| {
                checked
                    .inputs
                    .iter()
                    .map(|input| match input {
                        SimInput::Symbol(symbol) => Feed::Symbol(*symbol),
                        SimInput::Named(name) => Feed::Value(named(name)),
                    })
                    .collect()
            })
        });
        let origin = [rect.left(), rect.top()];
        let tick = grid::ceil(now);
        let mut simulation = IrSimulation {
            state: vec![0.0; body.slots()],
            body,
            feeds,
            solver: Solver::default(),
            inputs: Vec::new(),
            scale,
            rect,
            anchor: origin,
            grab_origin: origin,
            pointer: origin,
            velocity: [0.0; 2],
            moved: (tick, origin),
            moved_before: (tick, origin),
            grabbed: false,
            resting: true,
            settled: true,
            released: None,
            tick,
            held: VecDeque::with_capacity(HELD_STATES),
            fault: false,
            forced_rest: false,
        };
        simulation.rest(Renew::Init);
        simulation
    }

    /// Whether an entry stored a value that is not finite since the last call (the mesh
    /// rested then); the caller stops the declaration.
    pub fn take_fault(&mut self) -> bool {
        std::mem::take(&mut self.fault)
    }

    /// Whether a jump of the clock or a catch-up over the cap rested the mesh since the last
    /// call, while it moved: off its rest and not settled (a mesh that rested already, or a
    /// held one that settled, is not counted).
    pub fn take_forced_rest(&mut self) -> bool {
        std::mem::take(&mut self.forced_rest)
    }

    /// The pointer grabs the window at `p`: the anchor and the pointer are there, and `grab`
    /// runs.
    pub fn grab(&mut self, p: Point<f64, GlobalLogical>, now: MonoTime) {
        self.step(now);
        self.hold_at([p.x(), p.y()]);
    }

    /// The window's rectangle moved to `origin` (its top-left): the pointer moves with it,
    /// and `drag` runs.
    pub fn drag_to(&mut self, origin: Point<f64, GlobalLogical>, now: MonoTime) {
        self.step(now);
        let rect = Rect::new(origin, self.rect.size())
            .expect("a moved rectangle of finite origin and size is valid");
        self.moved_to(rect);
        self.event(SimEntry::Drag);
    }

    /// The pointer lets go: `release` runs, and the settle time starts.
    pub fn release(&mut self, now: MonoTime) {
        self.step(now);
        self.grabbed = false;
        self.released = Some(self.tick);
        self.event(SimEntry::Release);
    }

    /// The window's rectangle changed size (and maybe place): `resize` runs.
    pub fn resize(&mut self, rect: Rect<f64, GlobalLogical>, now: MonoTime) {
        self.step(now);
        self.moved_to(rect);
        self.event(SimEntry::Resize);
    }

    /// The scale whose physical pixels judge rest: `scale` runs if it changed.
    pub fn set_scale(&mut self, scale: Scale120) {
        if scale != self.scale {
            self.scale = scale;
            self.event(SimEntry::Scale);
        }
    }

    /// How many `step` programs a [`IrSimulation::step`] to `until` would run (0 at rest,
    /// or past the cap): the caller's estimate of a catch-up before it starts.
    pub fn steps_until(&self, until: MonoTime) -> u64 {
        let steps = grid::ceil(until).saturating_sub(self.tick);
        if self.resting || steps > u128::from(Self::MAX_STEPS_PER_CALL) {
            0
        } else {
            steps as u64
        }
    }

    /// Steps up to the first grid point at or after `until`. Monotonic: a time not after the
    /// state's does nothing. More than [`IrSimulation::MAX_STEPS_PER_CALL`] steps rest.
    pub fn step(&mut self, until: MonoTime) {
        let target = grid::ceil(until);
        let Some(steps) = target.checked_sub(self.tick).filter(|&n| n > 0) else {
            return;
        };
        if self.resting {
            self.tick = target;
            self.hold_rest();
            return;
        }
        if steps > u128::from(Self::MAX_STEPS_PER_CALL) {
            self.tick = target;
            self.forced_jump();
            return;
        }
        let settle = u128::from(self.body.settle_ms()) * grid::HZ;
        for _ in 0..steps {
            let ran = self.run(SimEntry::Step);
            self.tick += 1;
            if ran == Ran::Fault {
                self.faulted(target);
                return;
            }
            self.settled = self.mesh_settled();
            if self.settled {
                self.snap();
            }
            let settled_out = self
                .released
                .is_some_and(|at| (self.tick - at) * 1000 >= settle);
            if !self.grabbed && (self.settled || settled_out) {
                self.tick = target;
                self.rest(Renew::Init);
                return;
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
        WobblyMesh::of(positions.map(|[x, y]| Point::new(x, y)))
    }

    /// Whether the latest state is within the rest's thresholds (the module's table).
    pub fn is_settled(&self) -> bool {
        self.settled
    }

    /// Whether the mesh at `t` is exactly at rest on the rectangle.
    pub fn rests_at(&self, t: MonoTime) -> bool {
        let rest = self.rest_positions();
        self.sample(t)
            .points()
            .iter()
            .zip(rest)
            .all(|(p, [x, y])| p.x() == x && p.y() == y)
    }

    /// Whether the mesh rests at `t` and at every time after it: the pointer does not hold
    /// it and it does not move after `t`.
    pub fn rests_since(&self, t: MonoTime) -> bool {
        !self.grabbed && !self.moves_after(t)
    }

    /// Whether the mesh is off its rest at `t` or at some time after it.
    pub fn moves_after(&self, t: MonoTime) -> bool {
        if !self.settled {
            return true;
        }
        let (k, _) = grid::floor(t);
        let rest = self.rest_positions();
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

    /// The rest rectangle.
    pub fn rect(&self) -> Rect<f64, GlobalLogical> {
        self.rect
    }

    /// A forced rest at the grid point at or after `to` (a jump of the simulation clock):
    /// `jump`, or `init` without one. A grab goes on (the module's table).
    pub fn jump(&mut self, to: MonoTime) {
        self.tick = self.tick.max(grid::ceil(to));
        self.forced_jump();
    }

    /// A rest of a jump of the clock: a mesh the pointer holds steps on, its grab kept as it
    /// was after `jump`, grabbed again where the pointer is after `init`.
    fn forced_jump(&mut self) {
        self.forced_rest |= !self.resting && !self.settled;
        let renewed = self.rest(Renew::Jump);
        if self.grabbed && !self.fault {
            match renewed {
                SimEntry::Jump => self.resting = false,
                _ => self.hold_at(self.pointer),
            }
        }
    }

    fn hold_at(&mut self, at: [f64; 2]) {
        self.anchor = at;
        self.pointer = at;
        self.grab_origin = [self.rect.left(), self.rect.top()];
        self.velocity = [0.0; 2];
        self.moved = (self.tick, at);
        self.moved_before = self.moved;
        self.grabbed = true;
        self.released = None;
        self.resting = false;
        self.event(SimEntry::Grab);
    }

    /// The rectangle is `rect` now: the pointer follows its origin.
    fn moved_to(&mut self, rect: Rect<f64, GlobalLogical>) {
        let delta = [rect.left() - self.rect.left(), rect.top() - self.rect.top()];
        self.rect = rect;
        self.pointer = [self.pointer[0] + delta[0], self.pointer[1] + delta[1]];
        if self.tick > self.moved.0 {
            self.moved_before = self.moved;
        }
        self.moved = (self.tick, self.pointer);
        let (at, from) = self.moved_before;
        if self.tick > at {
            let dt = (self.tick - at) as f64 / grid::HZ as f64;
            self.velocity = [
                (self.pointer[0] - from[0]) / dt,
                (self.pointer[1] - from[1]) / dt,
            ];
        }
    }

    /// An event's entry runs (left out: its inputs alone changed).
    fn event(&mut self, entry: SimEntry) {
        if self.resting && !self.body.has(entry) {
            if entry != SimEntry::Scale {
                self.resting = false;
            }
            return;
        }
        match self.run(entry) {
            Ran::Fault => self.faulted(self.tick),
            Ran::LeftOut => {}
            Ran::Done => {
                self.resting = false;
                self.settled = self.mesh_settled();
            }
        }
    }

    /// Runs `entry` on the state with the inputs of now.
    fn run(&mut self, entry: SimEntry) -> Ran {
        let Some(checked) = self.body.entry(entry) else {
            return Ran::LeftOut;
        };
        let symbols = self.symbols();
        self.inputs.clear();
        self.inputs
            .extend(self.feeds[entry as usize].iter().map(|feed| match feed {
                Feed::Symbol(symbol) => symbols[symbol.index()],
                Feed::Value(value) => *value,
            }));
        match self.solver.run(
            &checked.program,
            checked.entry,
            &mut self.state,
            &self.inputs,
        ) {
            Ok(()) => Ran::Done,
            Err(_) => Ran::Fault,
        }
    }

    /// The symbols' values now, in [`SimSymbol::ALL`]'s order.
    fn symbols(&self) -> [f64; 12] {
        let still = self.tick.saturating_sub(self.moved.0) >= STILL_TICKS;
        let velocity = if still { [0.0; 2] } else { self.velocity };
        [
            self.rect.left(),
            self.rect.top(),
            self.rect.right(),
            self.rect.bottom(),
            self.anchor[0],
            self.anchor[1],
            self.pointer[0],
            self.pointer[1],
            velocity[0],
            velocity[1],
            1.0 / grid::HZ as f64,
            self.scale.as_f64(),
        ]
    }

    /// An entry faulted: the mesh rests at `at` and the fault waits for the caller.
    fn faulted(&mut self, at: u128) {
        self.fault = true;
        self.tick = at;
        self.rest(Renew::Init);
    }

    /// A rest: the state anew (`init`'s runs on zeros, as a new simulation's does, so that no
    /// slot it leaves keeps an earlier value), the mesh exactly the rectangle from `tick` on
    /// (every earlier sample sees it too). Gives the entry that renewed it.
    fn rest(&mut self, renew: Renew) -> SimEntry {
        let entry = if renew == Renew::Jump && self.body.has(SimEntry::Jump) {
            SimEntry::Jump
        } else {
            SimEntry::Init
        };
        if entry == SimEntry::Init {
            self.state.fill(0.0);
        }
        if self.run(entry) == Ran::Fault {
            self.fault = true;
            self.state.fill(0.0);
        }
        self.resting = true;
        self.settled = true;
        self.released = None;
        self.hold_rest();
        entry
    }

    fn hold_rest(&mut self) {
        self.held.clear();
        let rest = self.rest_positions();
        self.held.push_back((self.tick, rest));
    }

    /// Holds the latest state's mesh (exactly the rectangle when it is settled), clamped to
    /// the reach.
    fn hold(&mut self) {
        let positions = if self.settled {
            self.rest_positions()
        } else {
            let reach = self.body.reach();
            let (l, t) = (self.rect.left() - reach, self.rect.top() - reach);
            let (r, b) = (self.rect.right() + reach, self.rect.bottom() + reach);
            let slots = self.body.position_slots();
            std::array::from_fn(|i| {
                let [x, y] = [self.state[slots[2 * i]], self.state[slots[2 * i + 1]]];
                [x.clamp(l, r), y.clamp(t, b)]
            })
        };
        if self.held.len() == HELD_STATES {
            self.held.pop_front();
        }
        self.held.push_back((self.tick, positions));
    }

    /// Each control point's place on the rectangle: its thirds, row by row.
    fn rest_positions(&self) -> [[f64; 2]; MESH_POINTS] {
        let (w, h) = (self.rect.width(), self.rect.height());
        let (left, top) = (self.rect.left(), self.rect.top());
        std::array::from_fn(|i| {
            let (col, row) = ((i % 4) as f64, (i / 4) as f64);
            [left + col * w / 3.0, top + row * h / 3.0]
        })
    }

    /// Puts the mesh's slots of the state at rest: each control point at its place on the
    /// rectangle with no velocity (the other slots as they are).
    fn snap(&mut self) {
        let rest = self.rest_positions();
        let (position, velocity) = (self.body.position_slots(), self.body.velocity_slots());
        for (i, [x, y]) in rest.into_iter().enumerate() {
            self.state[position[2 * i]] = x;
            self.state[position[2 * i + 1]] = y;
            self.state[velocity[2 * i]] = 0.0;
            self.state[velocity[2 * i + 1]] = 0.0;
        }
    }

    /// Whether the state's mesh is within the rest's thresholds (the speed's put in the
    /// velocity slots' unit, as the built-in model judges its own: bit for bit the same
    /// comparison for Compiz's unit). A unit so small that the threshold in it is not finite
    /// (at the scale) judges the speeds in px/s instead.
    fn mesh_settled(&self) -> bool {
        let scale = self.scale.as_f64();
        let distance = REST_DISTANCE_PX / scale;
        let unit = self.body.velocity_unit();
        let speed = REST_SPEED_PX / scale * (1.0 / unit);
        let slow = |vx: f64, vy: f64| {
            if speed.is_finite() {
                vx.hypot(vy) <= speed
            } else {
                (vx * unit).hypot(vy * unit) <= REST_SPEED_PX / scale
            }
        };
        let (position, velocity) = (self.body.position_slots(), self.body.velocity_slots());
        self.rest_positions().iter().enumerate().all(|(i, [x, y])| {
            let dx = self.state[position[2 * i]] - x;
            let dy = self.state[position[2 * i + 1]] - y;
            let vx = self.state[velocity[2 * i]];
            let vy = self.state[velocity[2 * i + 1]];
            dx.hypot(dy) <= distance && slow(vx, vy)
        })
    }
}

impl MeshSimulation for IrSimulation {
    fn grab(&mut self, p: Point<f64, GlobalLogical>, now: MonoTime) {
        IrSimulation::grab(self, p, now);
    }
    fn drag_to(&mut self, origin: Point<f64, GlobalLogical>, now: MonoTime) {
        IrSimulation::drag_to(self, origin, now);
    }
    fn release(&mut self, now: MonoTime) {
        IrSimulation::release(self, now);
    }
    fn resize(&mut self, rect: Rect<f64, GlobalLogical>, now: MonoTime) {
        IrSimulation::resize(self, rect, now);
    }
    fn set_scale(&mut self, scale: Scale120) {
        IrSimulation::set_scale(self, scale);
    }
    fn step(&mut self, until: MonoTime) {
        IrSimulation::step(self, until);
    }
    fn sample(&self, t: MonoTime) -> WobblyMesh {
        IrSimulation::sample(self, t)
    }
    fn is_settled(&self) -> bool {
        IrSimulation::is_settled(self)
    }
    fn rests_at(&self, t: MonoTime) -> bool {
        IrSimulation::rests_at(self, t)
    }
    fn rests_since(&self, t: MonoTime) -> bool {
        IrSimulation::rests_since(self, t)
    }
    fn moves_after(&self, t: MonoTime) -> bool {
        IrSimulation::moves_after(self, t)
    }
    fn is_grabbed(&self) -> bool {
        IrSimulation::is_grabbed(self)
    }
    fn rect(&self) -> Rect<f64, GlobalLogical> {
        IrSimulation::rect(self)
    }
    fn jump(&mut self, to: MonoTime) {
        IrSimulation::jump(self, to);
    }
}

#[cfg(test)]
mod tests;

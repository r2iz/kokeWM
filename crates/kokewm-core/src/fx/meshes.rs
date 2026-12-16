// SPDX-License-Identifier: GPL-3.0-or-later
//! The windows' wobbly meshes (m7-plan 4.5, 4.11): each window the pointer moves or resizes
//! runs what it was handed when the move started — nothing, the built-in
//! [`koke_anim::Wobbly`] (the tests' reference: the product path hands declared simulations
//! alone since S3's JOIN), or a declared simulation ([`koke_anim::IrSimulation`]) — and the
//! declared ones share the frame.
//!
//! | Rule | |
//! |---|---|
//! | choice | per window, at its grab ([`SimulationChoice`]); a window that still wobbles keeps its mesh for a choice of the same simulation (any built-in, the same declaration), and rests for another (the replaced simulation's forced rest) |
//! | stopped | a declaration the CPU watch stopped, or one whose values went not finite, is chosen as none; its windows rest at once ([`Meshes::stop`]) |
//! | measured | the declared windows' catch-up steps and event entries, per declaration, on the main thread's CPU time; one evaluation is one window's work of the frame, so that the CPU watch's per-window line reads a window ([`Meshes::take_costs`]) |
//! | one catch-up | a window's catch-up whose steps at its declaration's latest time a step would alone be over the share jumps to rest without running (J-5439: an 8×8 mesh after a long stall); a time that rested windows lasts the frame, so that the next catch-up runs and measures again (one slow catch-up does not rest every later one), and the reset forgets the times |
//! | catch-up cap | once a frame's catch-up of the declared windows (since the previous frame's: the events' and the frame's own) is over the simulations' share, the windows left jump to rest: the grabbed windows step first, then front to back, so the back windows jump first; a grabbed window is not rested by the frame's sum (only by its own catch-up's, the row above), and a window that rests already is not rested again |
//! | forced rests | [`Meshes::forced_rests`] counts the declared meshes rested while they moved, by [`ForcedRest`]: the share's (the two rows above), a catch-up over the 61-step cap, a jump of the simulation clock |
//! | built-in | steps as before: no share, no watch |

use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use std::time::Duration;

use koke_anim::{DeclaredSimulation, IrSimulation, MeshSimulation, Wobbly, WobblyParams};
use koke_geom::{GlobalLogical, Point, Rect, Scale120};
use koke_time::MonoTime;

use super::CpuMeter;
use super::cpu_watch::{Declaration, FrameCost, WatchKind};
use crate::wm::WindowId;

/// What a window does while it is moved or resized.
#[derive(Clone, Debug)]
pub(crate) enum SimulationChoice {
    /// It moves without wobbling.
    None,
    /// The built-in wobbly on these springs (the tests' reference: J-6472).
    #[cfg_attr(
        not(test),
        expect(
            dead_code,
            reason = "the product path runs declared simulations alone (S3's JOIN)"
        )
    )]
    BuiltIn(WobblyParams),
    /// A declared simulation.
    Declared(DeclaredSim),
}

impl SimulationChoice {
    /// Whether the window wobbles when the pointer grabs it (a stopped declaration aside).
    pub(crate) fn wobbles(&self) -> bool {
        !matches!(self, SimulationChoice::None)
    }
}

/// A declared simulation fx may run: its ID, kokeWM's revision of it and its checked body.
#[derive(Clone, Debug)]
pub(crate) struct DeclaredSim {
    pub(crate) id: u32,
    pub(crate) revision: u64,
    pub(crate) body: Arc<DeclaredSimulation>,
}

impl DeclaredSim {
    /// The declaration the CPU watch knows it by.
    pub(crate) fn declaration(&self) -> Declaration {
        Declaration {
            kind: WatchKind::Simulation,
            id: self.id,
            revision: self.revision,
        }
    }
}

/// One window's mesh.
#[derive(Debug)]
enum Mesh {
    BuiltIn(Wobbly),
    Declared(IrSimulation, Declaration),
}

impl Mesh {
    fn sim(&self) -> &dyn MeshSimulation {
        match self {
            Mesh::BuiltIn(wobbly) => wobbly,
            Mesh::Declared(sim, _) => sim,
        }
    }

    fn declaration(&self) -> Option<Declaration> {
        match self {
            Mesh::BuiltIn(_) => None,
            Mesh::Declared(_, declaration) => Some(*declaration),
        }
    }

    fn runs(&self, choice: &SimulationChoice) -> bool {
        match (self, choice) {
            (Mesh::BuiltIn(_), SimulationChoice::BuiltIn(_)) => true,
            (Mesh::Declared(_, declaration), SimulationChoice::Declared(sim)) => {
                *declaration == sim.declaration()
            }
            _ => false,
        }
    }
}

/// The windows' meshes (the module's table).
#[derive(Debug, Default)]
pub(super) struct Meshes {
    meshes: BTreeMap<WindowId, Mesh>,
    /// The windows front to back, as the app last told.
    stacking: Vec<WindowId>,
    /// The frame's catch-up of the declared windows so far.
    spent: Duration,
    /// The frame's work of each declaration's windows.
    costs: BTreeMap<Declaration, BTreeMap<WindowId, Duration>>,
    /// The declarations whose values went not finite.
    broken: BTreeSet<Declaration>,
    /// Each declaration's time a step of its latest catch-up of more than one step.
    per_step: BTreeMap<Declaration, Duration>,
    /// The declarations whose time a step rested windows this frame: it is forgotten at the
    /// frame's end.
    estimated: BTreeSet<Declaration>,
    /// The forced rests, by [`ForcedRest`].
    forced: [u64; 3],
}

/// Why a declared mesh was rested before its time (m7-plan 4.5's forced rests, which 4.11's
/// measurement counts).
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(super) enum ForcedRest {
    /// The frame's catch-up was over the simulations' share, or the window's alone would be.
    CatchUpShare,
    /// A catch-up of more steps than one call integrates.
    StepCap,
    /// A jump of the simulation clock.
    ClockJump,
}

/// What a call into a declared mesh is: a step of the catch-up, an event's entry, or a rest
/// forced for a reason (a catch-up over the cap inside the others counts as
/// [`ForcedRest::StepCap`]).
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum Work {
    CatchUp,
    Event,
    Rest(ForcedRest),
}

/// What a measured call into a declared mesh did.
#[derive(Copy, Clone, Debug)]
struct Worked {
    spent: Duration,
    faulted: bool,
    forced_rest: bool,
}

impl Worked {
    /// What `sim` reports after a call that took `spent`.
    fn of(sim: &mut IrSimulation, spent: Duration) -> Self {
        Worked {
            spent,
            faulted: sim.take_fault(),
            forced_rest: sim.take_forced_rest(),
        }
    }
}

impl Meshes {
    /// Window `id`'s mesh, if it wobbles.
    pub(super) fn get(&self, id: WindowId) -> Option<&dyn MeshSimulation> {
        self.meshes.get(&id).map(Mesh::sim)
    }

    pub(super) fn values(&self) -> impl Iterator<Item = &dyn MeshSimulation> {
        self.meshes.values().map(Mesh::sim)
    }

    /// The meshes that run a declared simulation (tests only).
    #[cfg(all(test, feature = "gpu-tests"))]
    pub(super) fn declared_values(&self) -> impl Iterator<Item = &dyn MeshSimulation> {
        (self.meshes.values())
            .filter(|mesh| mesh.declaration().is_some())
            .map(Mesh::sim)
    }

    pub(super) fn forget(&mut self, id: WindowId) {
        self.meshes.remove(&id);
    }

    /// Whether `declaration`'s values went not finite (it is stopped for the session).
    pub(super) fn broken(&self, declaration: Declaration) -> bool {
        self.broken.contains(&declaration)
    }

    /// The declarations the windows' meshes run now.
    pub(super) fn running_declarations(&self) -> impl Iterator<Item = Declaration> + '_ {
        self.meshes.values().filter_map(Mesh::declaration)
    }

    /// The declarations whose values went not finite.
    pub(super) fn broken_declarations(&self) -> impl Iterator<Item = Declaration> + '_ {
        self.broken.iter().copied()
    }

    /// The configuration was read again, or `kokectl effects reset`: the broken
    /// declarations come back, and the frame's costs are not handed on.
    pub(super) fn reset(&mut self) {
        self.broken.clear();
        self.costs.clear();
        self.per_step.clear();
        self.estimated.clear();
    }

    /// The windows front to back from now on (those it leaves out come after them, the
    /// newest first).
    pub(super) fn set_stacking(&mut self, front_to_back: Vec<WindowId>) {
        self.stacking = front_to_back;
    }

    /// Whether a window wobbles on a declared simulation.
    pub(super) fn has_declared(&self) -> bool {
        self.meshes
            .values()
            .any(|mesh| mesh.declaration().is_some())
    }

    /// The windows that run a declaration `held` does not hold rest (their meshes go).
    pub(super) fn keep(&mut self, held: &BTreeSet<Declaration>) {
        self.meshes
            .retain(|_, mesh| mesh.declaration().is_none_or(|d| held.contains(&d)));
    }

    /// How many declared meshes were rested before their time while they moved, for any
    /// [`ForcedRest`].
    pub(super) fn forced_rests(&self) -> u64 {
        self.forced.iter().sum()
    }

    /// How many declared meshes were rested while they moved for `reason`.
    #[cfg_attr(
        not(test),
        expect(dead_code, reason = "the tests and the measurement read it")
    )]
    pub(super) fn forced_rests_for(&self, reason: ForcedRest) -> u64 {
        self.forced[reason as usize]
    }

    /// The pointer grabs window `id` resting at `rect`, at `at`, with `choice` (a
    /// declaration `stopped` says is stopped is none). Values the declared programs name
    /// come from `named`.
    #[expect(
        clippy::too_many_arguments,
        reason = "a grab's facts, as fx's own grab has them"
    )]
    pub(super) fn grab(
        &mut self,
        id: WindowId,
        choice: &SimulationChoice,
        rect: Rect<f64, GlobalLogical>,
        scale: Scale120,
        at: Point<f64, GlobalLogical>,
        now: MonoTime,
        named: &dyn Fn(&str) -> f64,
        stopped: &dyn Fn(Declaration) -> bool,
        cpu: &dyn CpuMeter,
    ) {
        if let SimulationChoice::Declared(sim) = choice
            && (stopped(sim.declaration()) || self.broken(sim.declaration()))
        {
            return;
        }
        if self.meshes.get(&id).is_some_and(|mesh| !mesh.runs(choice)) {
            self.meshes.remove(&id);
        }
        let sim = match choice {
            SimulationChoice::None => return,
            SimulationChoice::BuiltIn(params) => {
                let mesh = self
                    .meshes
                    .entry(id)
                    .or_insert_with(|| Mesh::BuiltIn(Wobbly::new(rect, scale, *params, now)));
                if let Mesh::BuiltIn(wobbly) = mesh {
                    wobbly.set_scale(scale);
                    wobbly.grab(at, now);
                }
                return;
            }
            SimulationChoice::Declared(sim) => sim,
        };
        let grab = |sim: &mut dyn MeshSimulation| {
            sim.set_scale(scale);
            sim.grab(at, now);
        };
        if self.meshes.contains_key(&id) {
            self.declared(id, Work::Event, cpu, grab);
            return;
        }
        // A new mesh's first `init` is measured with its grab.
        let before = cpu.taken();
        let mut started = IrSimulation::new(rect, scale, Arc::clone(&sim.body), named, now);
        grab(&mut started);
        let worked = Worked::of(&mut started, cpu.taken().saturating_sub(before));
        let declaration = sim.declaration();
        self.meshes.insert(id, Mesh::Declared(started, declaration));
        self.record(id, declaration, Work::Event, worked);
    }

    /// Window `id`'s rectangle is `rect` now (a move, or a resize).
    pub(super) fn drag_to(
        &mut self,
        id: WindowId,
        rect: Rect<f64, GlobalLogical>,
        scale: Scale120,
        now: MonoTime,
        cpu: &dyn CpuMeter,
    ) {
        let follow = |sim: &mut dyn MeshSimulation| {
            sim.set_scale(scale);
            if sim.rect().size() == rect.size() {
                sim.drag_to(rect.origin(), now);
            } else {
                sim.resize(rect, now);
            }
        };
        match self.meshes.get_mut(&id) {
            Some(Mesh::BuiltIn(wobbly)) => follow(wobbly),
            Some(Mesh::Declared(..)) => {
                self.declared(id, Work::Event, cpu, |sim| follow(sim));
            }
            None => {}
        }
    }

    /// The pointer lets window `id` go.
    pub(super) fn release(&mut self, id: WindowId, now: MonoTime, cpu: &dyn CpuMeter) {
        match self.meshes.get_mut(&id) {
            Some(Mesh::BuiltIn(wobbly)) => wobbly.release(now),
            Some(Mesh::Declared(..)) => {
                self.declared(id, Work::Event, cpu, |sim| sim.release(now));
            }
            None => {}
        }
    }

    /// The frame's catch-up is done: the next one's starts.
    pub(super) fn end_catch_up(&mut self) {
        self.spent = Duration::ZERO;
        for declaration in std::mem::take(&mut self.estimated) {
            self.per_step.remove(&declaration);
        }
    }

    /// Every mesh steps to `to`: the built-in ones as before, the declared ones in the
    /// cap's order while the frame's share lasts, the rest jumping to rest.
    pub(super) fn step(&mut self, to: MonoTime, cpu: &dyn CpuMeter) {
        let mut declared = Vec::new();
        for (&id, mesh) in &mut self.meshes {
            match mesh {
                Mesh::BuiltIn(wobbly) => wobbly.step(to),
                Mesh::Declared(sim, _) => declared.push((id, sim.is_grabbed())),
            }
        }
        let place = |id: WindowId| self.stacking.iter().position(|&s| s == id);
        declared
            .sort_by_key(|&(id, grabbed)| (!grabbed, place(id).unwrap_or(usize::MAX), Reverse(id)));
        let share = WatchKind::Simulation.share();
        for (id, _) in declared {
            let Some(Mesh::Declared(sim, declaration)) = self.meshes.get(&id) else {
                continue;
            };
            let steps = sim.steps_until(to);
            let alone = self.per_step.get(declaration).copied().unwrap_or_default()
                * u32::try_from(steps).unwrap_or(u32::MAX);
            let past_the_sum = steps > 0 && !sim.is_grabbed() && self.spent > share;
            if past_the_sum || alone > share {
                if alone > share {
                    self.estimated.insert(*declaration);
                }
                let rest = Work::Rest(ForcedRest::CatchUpShare);
                self.declared(id, rest, cpu, |sim| sim.jump(to));
            } else {
                let spent = self.declared(id, Work::CatchUp, cpu, |sim| sim.step(to));
                if let (Some(spent), Some(Mesh::Declared(_, declaration))) =
                    (spent, self.meshes.get(&id))
                    && steps > 1
                {
                    self.per_step
                        .insert(*declaration, spent / u32::try_from(steps).unwrap_or(1));
                }
            }
        }
    }

    /// Every mesh jumps to rest at `to` (a jump of the simulation clock).
    pub(super) fn jump(&mut self, to: MonoTime, cpu: &dyn CpuMeter) {
        let mut declared = Vec::new();
        for (&id, mesh) in &mut self.meshes {
            match mesh {
                Mesh::BuiltIn(wobbly) => wobbly.jump(to),
                Mesh::Declared(..) => declared.push(id),
            }
        }
        for id in declared {
            let rest = Work::Rest(ForcedRest::ClockJump);
            self.declared(id, rest, cpu, |sim| sim.jump(to));
        }
    }

    /// The meshes that rest since `earliest` are dropped.
    pub(super) fn drop_rested(&mut self, earliest: Option<MonoTime>) {
        self.meshes
            .retain(|_, mesh| earliest.is_none_or(|earliest| !mesh.sim().rests_since(earliest)));
    }

    /// `declaration` is stopped: its windows rest (their meshes go).
    pub(super) fn stop(&mut self, declaration: Declaration) {
        self.meshes
            .retain(|_, mesh| mesh.declaration() != Some(declaration));
    }

    /// The frame's costs of the declared windows, for the CPU watch: one evaluation a
    /// window.
    pub(super) fn take_costs(&mut self) -> impl Iterator<Item = FrameCost> + use<> {
        std::mem::take(&mut self.costs)
            .into_iter()
            .map(|(declaration, windows)| FrameCost {
                declaration,
                sum: windows.values().sum(),
                longest: windows.values().max().copied().unwrap_or_default(),
                evaluations: u32::try_from(windows.len()).unwrap_or(u32::MAX),
            })
    }

    /// Runs `run` on window `id`'s declared mesh, measured and recorded ([`Meshes::record`]);
    /// gives what it took.
    fn declared(
        &mut self,
        id: WindowId,
        work: Work,
        cpu: &dyn CpuMeter,
        run: impl FnOnce(&mut dyn MeshSimulation),
    ) -> Option<Duration> {
        let Some(Mesh::Declared(sim, declaration)) = self.meshes.get_mut(&id) else {
            return None;
        };
        let declaration = *declaration;
        let before = cpu.taken();
        run(sim);
        let worked = Worked::of(sim, cpu.taken().saturating_sub(before));
        self.record(id, declaration, work, worked);
        Some(worked.spent)
    }

    /// Window `id`'s `work` on `declaration` did `worked`: it is charged (a catch-up's to the
    /// frame's sum too), its forced rest counted, and a value that went not finite stops the
    /// declaration (said once).
    fn record(&mut self, id: WindowId, declaration: Declaration, work: Work, worked: Worked) {
        if work == Work::CatchUp {
            self.spent += worked.spent;
        }
        if worked.forced_rest {
            let reason = match work {
                Work::Rest(reason) => reason,
                Work::CatchUp | Work::Event => ForcedRest::StepCap,
            };
            self.forced[reason as usize] += 1;
        }
        *self
            .costs
            .entry(declaration)
            .or_default()
            .entry(id)
            .or_default() += worked.spent;
        if worked.faulted && self.broken.insert(declaration) {
            tracing::warn!(
                kind = declaration.kind.name(),
                id = declaration.id,
                revision = declaration.revision,
                reason = "not finite",
                "a declared simulation's value went not finite: its windows rest and it is \
                 stopped for the session (said once)"
            );
            self.stop(declaration);
        }
    }
}

#[cfg(test)]
mod measure;
/// koke-anim's test programs (`test_programs.rs`), included once for the crate's tests.
#[cfg(test)]
#[path = "../../../koke-anim/src/test_programs.rs"]
pub(crate) mod programs;
#[cfg(test)]
mod tests;
// The names the included test programs read through `super`.
#[cfg(test)]
use koke_anim::{EntryProgram, MeshLayout, SimEntry, SimInput, SimSymbol, SimulationParts};

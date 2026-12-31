// SPDX-License-Identifier: GPL-3.0-or-later
//! fx: how each window looks on each output's frame ([`VisualState`]) and which outputs need
//! another frame, from the changes it is told of and the simulation clock (ADR-027
//! decision 1, ADR-006 decisions 5–8).
//!
//! The window manager stays the one truth of the windows (where they are, which are shown):
//! fx only draws them on the way, and goes on drawing a window the window manager already
//! hid until its transition ends. It holds no GPU object.
//!
//! Time: fx reads no clock. A change ([`Fx::show`], [`Fx::hide`], a wobbly grab, drag or
//! release) advances the simulation clock to the change's time first and takes effect at
//! the simulation's time after it (decision 8): on a quiet desktop an animation starts now,
//! not at the last frame. Each output's frame advances the simulation to its target
//! ([`Fx::begin_frame`]) and samples there ([`Fx::sample`]): sampling is a pure function of
//! the target, so the order the outputs draw in does not matter. A jump of the simulation
//! (a gap longer than `MAX_SIM_ADVANCE`, a wake) puts every animation at its end
//! (decision 6).
//!
//! Frames: an output whose last frame drew a window in motion needs another
//! ([`Fx::needs_frame`]); the frame that draws every window at its end is the last one
//! (ADR-027 decision 7). So does an output that awaits a window in motion which may come to it
//! ([`Fx::awaits`]), one whose last frame was for a target before a change took effect, which
//! that frame draws nothing of, and one that still shows a ghost that ended (`fx::ghost`): the
//! frame that erases it is its last.
//!
//! Images: a window that closes is drawn on as a ghost of its last contents (`fx::ghost`),
//! so is an overlay panel that unmaps, and a window grid puts elsewhere cross-fades from its
//! old contents (`fx::crossfade`), from images the app gives (`G`: handles that hold no GPU
//! object).
//!
//! Besides the transitions and the wobbly meshes, fx keeps the looks that are states, not
//! motions (m4-plan E14–E16): a window's own opacity ([`Fx::set_opacity`]) and rotation
//! ([`Fx::set_rotation`]), and the windows an overview mode draws in place at alphas of their
//! own ([`InPlace`]: the fast switcher's, a declared mode's; K6 of judgment-log 142); and the fades of what
//! is no window (m4-plan E4): the overlay panels' ([`Fx::fade_in`], by [`SurfaceKey`]) and
//! kokeWM's start's black cover ([`Fx::set_startup`]).

#[cfg(test)]
pub(crate) mod both_paths;
pub(crate) mod cpu_watch;
mod crossfade;
pub(crate) mod declared;
mod ghost;
mod look;
mod meshes;
mod reach;
#[cfg(test)]
pub(crate) use meshes::programs as sim_programs;
mod slide;
mod transition;

#[cfg(test)]
mod tests;

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::rc::Rc;
use std::time::Duration;

use koke_anim::{Anim, MeshSimulation, VectorSpace, WobblyMesh};
use koke_geom::{GlobalLogical, Point, Rect, Scale120};
use koke_time::MonoTime;
use koke_timing::{MAX_SIM_ADVANCE, SimAdvance, SimClock};
use koke_ui::animate::Precision;

pub(crate) use crate::wm::turn::Tilt;
use crate::wm::turn::WindowTurn;
pub(crate) use crossfade::CrossfadeId;
pub(crate) use ghost::{GhostId, GhostLook, GhostPlace, ImageAtRest};
pub(crate) use look::{ShaderDrawn, ShaderLook, ShaderSecond, Squeeze, VisualState};
pub(crate) use meshes::DeclaredSim;
pub(crate) use meshes::SimulationChoice;
pub(crate) use reach::{before_placement, part_of};
pub(crate) use slide::{GroupSwitch, slide_step};
pub(crate) use transition::{DeclaredChoice, EffectKind, EffectParams, Said, TransitionSpec};
pub(crate) use transition::{TransitionChoice, TransitionDefaults, Trigger};

use crate::input::OutputId;
use crate::wm::WindowId;
use cpu_watch::{CpuWatch, Declaration, FrameCost, Stop, WatchKind};
use declared::{Channel, ConfigTable, DeclaredEffect, Evaluated, LookChannel, Run, Taken, Timing};
use ghost::Ghost;
use look::Look;

/// The main thread's CPU time, as the CPU watch and the effects' share read it (the app
/// gives the thread's clock; fx reads none of its own).
pub(crate) trait CpuMeter: std::fmt::Debug {
    /// The CPU time the thread has taken, increasing.
    fn taken(&self) -> Duration;
}

/// No meter: every evaluation takes no time (fx's own tests and a kokeWM before the app
/// gives its clock).
#[derive(Debug)]
pub(crate) struct NoCpu;

impl CpuMeter for NoCpu {
    fn taken(&self) -> Duration {
        Duration::ZERO
    }
}

/// The looks of the windows, the ghosts of closed ones (with images of type `G`) and the
/// simulation clock they move on.
#[derive(Debug)]
pub(crate) struct Fx<G = ()> {
    sim: SimClock,
    transitions: BTreeMap<WindowId, Transition>,
    /// The default package's crossfades and slides, beside the windows' transitions as the
    /// built-in crossfades and walls are (J-6307): of runs and their ends at once.
    placed: BTreeMap<(WindowId, Place), Transition>,
    /// The windows' wobbly meshes, each running what it was handed at its grab.
    meshes: meshes::Meshes,
    /// The switches of the outputs' groups that slide.
    slides: slide::Slides,
    /// The windows' own opacities other than 1.
    opacity: BTreeMap<WindowId, f64>,
    /// The windows' own rotations other than 0, in radians.
    rotation: BTreeMap<WindowId, f64>,
    tilt: BTreeMap<WindowId, Tilt>,
    /// The windows an open overview mode draws in place at alphas of their own.
    in_place: Option<InPlace>,
    /// The fades of the surfaces that are no windows.
    fades: BTreeMap<SurfaceKey, Fade>,
    startup: Startup,
    /// The outputs' levels other than their rests (their screen zooms and lenses).
    levels: BTreeMap<(OutputId, OutputLevel), Level>,
    /// The outputs whose latest frame drew something in motion (a window, a ghost, a surface
    /// in its fade, the start's cover, an output level on its way), awaited a window in
    /// motion that rests on it ([`Fx::awaits`]), or came before a change
    /// ([`Fx::comes_before_a_change`]).
    moving: BTreeSet<OutputId>,
    /// Closed windows drawn on, the oldest first.
    ghosts: Vec<Ghost<G>>,
    /// grid's crossfades, seeded and running.
    crossfades: crossfade::Crossfades<G>,
    next_ghost: u64,
    /// Where outputs still show ghosts that ended, until their next frames.
    leftovers: BTreeMap<OutputId, Vec<Rect<f64, GlobalLogical>>>,
    /// The policy's declared effects fx may run, by their IDs.
    declared: BTreeMap<u32, Rc<DeclaredEffect>>,
    /// The declared effects' CPU watch (m7-plan 4.11).
    watch: CpuWatch,
    cpu: Rc<dyn CpuMeter>,
    /// The declared effects' share of the current frame. In a cell: the outputs' picking
    /// ([`Fx::drawn_bounds`]) evaluates through it as the frame's samples do.
    share: RefCell<EffectShare>,
    /// The config.toml values the declared effects may name.
    config: ConfigTable,
    solver: RefCell<koke_ir::Solver>,
    /// How many times the simulation jumped.
    #[cfg(all(test, feature = "gpu-tests"))]
    jumps: u64,
}

/// What the declared effects took of a frame (m7-plan 4.11's share and the CPU watch): a
/// frame evaluates each window's effect while the share lasts; a window past it draws its
/// latest look, unless it did so the frame before (no window waits two frames running).
#[derive(Debug, Default)]
struct EffectShare {
    /// The frame's target time; `None` before the first frame.
    at: Option<MonoTime>,
    spent: Duration,
    costs: BTreeMap<Declaration, FrameCost>,
    skipped: BTreeSet<RunKey>,
    skipped_before: BTreeSet<RunKey>,
    /// The looks the frame gave the windows' declared effects (evaluated or kept), so that
    /// the outputs' picking and the drawing see one look, evaluated and counted once.
    looks: BTreeMap<RunKey, FrameLook>,
}

/// A window's declared run: of its transition (`None`), or its default crossfade or slide.
type RunKey = (WindowId, Option<Place>);

/// What the default package places a window by beside its transition, as the built-ins do
/// (J-6307).
#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
enum Place {
    /// Its crossfade of a size state: the frame drawn on its way, with the mix.
    Crossfade,
    /// Its slide of a group switch: the frame moved with its group.
    Slide,
}

/// A window's declared look of a frame.
#[derive(Debug)]
struct FrameLook {
    target: MonoTime,
    rest: Rect<f64, GlobalLogical>,
    /// `None`: past the share, with no look of its own yet (not seen: none was kept).
    evaluated: Option<Evaluated>,
}

impl EffectShare {
    /// Whether run `key` evaluates its effect now (`fresh`: it has no look to draw yet).
    fn may_evaluate(&mut self, key: RunKey, fresh: bool) -> bool {
        self.spent < WatchKind::Effect.share() || fresh || self.skipped_before.contains(&key)
    }

    /// An evaluation of `effect` took `spent`.
    fn charge(&mut self, effect: &DeclaredEffect, spent: Duration) {
        self.spent += spent;
        let declaration = Declaration {
            kind: WatchKind::Effect,
            id: effect.id,
            revision: effect.revision,
        };
        let cost = self.costs.entry(declaration).or_insert(FrameCost {
            declaration,
            sum: Duration::ZERO,
            longest: Duration::ZERO,
            evaluations: 0,
        });
        cost.sum += spent;
        cost.longest = cost.longest.max(spent);
        cost.evaluations += 1;
    }
}

/// A surface's fade in.
#[derive(Debug)]
struct Fade {
    alpha: Anim<f64>,
    /// When it ends; `None` past the end of time.
    end: Option<MonoTime>,
}

/// Where the start's fade from black is.
#[derive(Debug)]
enum Startup {
    /// No frame was drawn yet: the first starts this fade, if any.
    Pending(Option<TransitionSpec>),
    /// The cover's opacity, from 1 to 0.
    Running(Anim<f64>),
    Done,
}

/// A level of a whole output's look (m4-plan E17, E18), eased to where it is set.
#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) enum OutputLevel {
    /// Its screen zoom's magnification: 1 at rest.
    Zoom,
    /// How far its fisheye lens is on: 0 at rest, 1 whole.
    Lens,
}

impl OutputLevel {
    /// The level at rest.
    fn rest(self) -> f64 {
        match self {
            Self::Zoom => 1.0,
            Self::Lens => 0.0,
        }
    }
}

/// An output level on its way.
#[derive(Debug)]
struct Level {
    value: Anim<f64>,
    /// When it gets there; `None` past the end of time.
    end: Option<MonoTime>,
}

impl Level {
    /// At `value` from `now` on.
    fn at(value: f64, now: MonoTime) -> Self {
        Self {
            value: Anim::new(
                value,
                value,
                now,
                std::time::Duration::ZERO,
                koke_anim::Curve::wf_linear(),
            ),
            end: Some(now),
        }
    }
}

/// A surface that is no window but fades (an overlay panel: m4-plan E4), as the app names
/// it.
#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) struct SurfaceKey(pub(crate) u64);

/// The windows an open overview mode draws in place at alphas of their own (its
/// WINDOWS_IN_PLACE nodes, the fast switcher's: m4-plan E14; K6 of judgment-log 142): each
/// window it names at its alpha, every other window as it is, and `front` drawn in front of
/// the windows.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct InPlace {
    /// The windows' alphas in place, each in [0, 1); a window not named shows whole.
    pub(crate) alphas: BTreeMap<WindowId, f64>,
    /// The window drawn in front of the others (the fast switcher's chosen one), if one is.
    pub(crate) front: Option<WindowId>,
}

impl InPlace {
    /// Window `id`'s alpha in place: the one named for it, else 1.
    pub(crate) fn alpha(&self, id: WindowId) -> f64 {
        self.alphas
            .get(&id)
            .map_or(1.0, |alpha| alpha.clamp(0.0, 1.0))
    }
}

/// A window's transition: the changes it went through, oldest first, each from the
/// simulation's time it took effect at. A frame whose target is before a change sees the
/// one before it (ADR-006 decision 8).
#[derive(Debug)]
struct Transition {
    /// Never empty; their times do not decrease.
    steps: VecDeque<Step>,
}

/// One change of a window's transition.
#[derive(Debug)]
struct Step {
    /// The simulation's time the change took effect at.
    effective_at: MonoTime,
    /// Whether the change showed the window or hid it.
    shows: bool,
    motion: Motion,
}

#[derive(Debug)]
#[expect(
    clippy::large_enum_variant,
    reason = "a window keeps a few steps, most of them animated: boxing would only add allocations"
)]
enum Motion {
    /// The window animates to shown or hidden; `end` is `None` past the end of time. A
    /// squeeze in its look squeezes the frame `into` there (none without a squeeze).
    Animated {
        look: Anim<Look>,
        end: Option<MonoTime>,
        into: Option<Rect<f64, GlobalLogical>>,
    },
    /// The window is shown as it is, or hidden (no longer drawn), at once.
    AtOnce,
    /// A declared effect runs (m7-plan 4.4).
    Declared(Box<Run>),
}

/// What a frame sees of a window's transition.
enum Seen<'a> {
    /// A built-in look, where a squeeze goes, and whether it moves.
    Look(Look, Option<Rect<f64, GlobalLogical>>, bool),
    /// A declared effect's run, and whether its step shows the window.
    Declared(&'a Run, bool),
}

impl Transition {
    /// The step a frame for `target` sees: the latest that took effect at or before it
    /// (the first, before them all); and whether a later step took its place.
    fn at(&self, target: MonoTime) -> (&Step, bool) {
        let seen = self
            .steps
            .partition_point(|step| step.effective_at <= target)
            .max(1);
        (&self.steps[seen - 1], seen < self.steps.len())
    }

    /// The step a frame for `target` sees, to change.
    fn at_mut(&mut self, target: MonoTime) -> &mut Step {
        let seen = self
            .steps
            .partition_point(|step| step.effective_at <= target)
            .max(1);
        &mut self.steps[seen - 1]
    }

    /// Whether a frame for `target` sees the window as it was before its latest change.
    fn changes_after(&self, target: MonoTime) -> bool {
        let (_, replaced) = self.at(target);
        replaced
    }

    /// What a frame sees at `target`: the look and whether the window is in motion there,
    /// or the declared effect that gives it. A hide at once that a later change took the
    /// place of is not seen there; the latest one leaves the window as it is, for a show fx
    /// is not told of.
    fn sample(&self, target: MonoTime) -> Seen<'_> {
        let (step, replaced) = self.at(target);
        match &step.motion {
            Motion::Animated { look, into, .. } => {
                Seen::Look(look.sample(target), *into, !look.is_done(target))
            }
            Motion::Declared(run) => Seen::Declared(run, step.shows),
            Motion::AtOnce if replaced && !step.shows => Seen::Look(Look::UNSEEN, None, false),
            Motion::AtOnce => Seen::Look(Look::IDENTITY, None, false),
        }
    }

    /// Whether the window is drawn at `target` while the window manager hides it: fx was
    /// told of the hide last, and the window was shown there or is animating out there.
    fn vanishing(&self, target: MonoTime) -> bool {
        let hidden_last = self.steps.back().is_some_and(|last| !last.shows);
        let (step, _) = self.at(target);
        hidden_last
            && (step.shows
                || match &step.motion {
                    Motion::Animated { look, .. } => !look.is_done(target),
                    Motion::Declared(run) => !run.is_done(target),
                    Motion::AtOnce => false,
                })
    }

    /// The look and its velocity at `sim_now` (at or after every step) to go on from: none
    /// after a change at once.
    fn motion_at(&self, sim_now: MonoTime) -> Option<GoingOn> {
        let (look, into) = match &self.steps.back()?.motion {
            Motion::Animated { look, into, .. } => (look, into),
            // A broken run left the window at its rest at once: nothing goes on from it.
            Motion::Declared(run) if run.is_broken() => return None,
            Motion::Declared(run) => return Some(run_going_on(run, sim_now)),
            Motion::AtOnce => return None,
        };
        let velocity = look.velocity(sim_now);
        let velocity = if velocity.is_finite() {
            velocity
        } else {
            Look::ZERO
        };
        Some(GoingOn {
            look: look.sample(sim_now),
            velocity,
            into: *into,
        })
    }

    /// Adds `step`, which took effect at or after every step: one that took effect at the
    /// same time no frame can see any more.
    fn push(&mut self, step: Step) {
        if self
            .steps
            .back()
            .is_some_and(|last| last.effective_at == step.effective_at)
        {
            self.steps.pop_back();
        }
        self.steps.push_back(step);
    }

    /// Drops the steps no frame can see any more with the simulation at `sim_now`: those
    /// over (replaced, or at their ends) `MAX_SIM_ADVANCE` before it, since every frame
    /// samples after that. Whether any is left.
    fn keep_visible(&mut self, sim_now: MonoTime) -> bool {
        let earliest =
            MonoTime::from_since_origin(sim_now.since_origin().saturating_sub(MAX_SIM_ADVANCE));
        while let Some(first) = self.steps.front() {
            let over = match (self.steps.get(1), &first.motion) {
                (Some(next), _) => Some(next.effective_at),
                (None, Motion::Animated { end, .. }) => *end,
                (None, Motion::AtOnce) => Some(first.effective_at),
                // A declared effect's end is when its values land (a spring's is not known
                // ahead, a held one's never).
                (None, Motion::Declared(run)) => {
                    run.is_done(earliest).then_some(first.effective_at)
                }
            };
            let seen = over
                .and_then(|over| over.checked_add(MAX_SIM_ADVANCE))
                .is_none_or(|kept| sim_now < kept);
            if seen {
                break;
            }
            self.steps.pop_front();
        }
        !self.steps.is_empty()
    }
}

/// Where a transition is at a time, to go on from: its look, the look's velocity, and the
/// target a squeeze in it squeezes into.
struct GoingOn {
    look: Look,
    velocity: Look,
    into: Option<Rect<f64, GlobalLogical>>,
}

impl GoingOn {
    /// Its value of `channel` with `precision`, for a declared effect that takes it over: a
    /// look channel in the built-in transitions' unit only.
    fn taken(&self, channel: Channel, precision: koke_ui::animate::Precision) -> Option<Taken> {
        let Channel::Look(look) = channel else {
            return None;
        };
        (look.precision() == precision).then(|| Taken {
            value: self.look.channel(look),
            velocity: self.velocity.channel(look),
        })
    }
}

/// Where declared run `run` is at `sim_now`, for a built-in transition that takes it over:
/// its look channels (the identity's where it has none).
fn run_going_on(run: &Run, sim_now: MonoTime) -> GoingOn {
    let channel = |look: LookChannel| run.look_channel(look, sim_now);
    let value =
        |look: LookChannel| channel(look).map_or(Look::IDENTITY.channel(look), |taken| taken.value);
    let velocity = |look: LookChannel| channel(look).map_or(0.0, |taken| taken.velocity);
    GoingOn {
        look: Look::of_channels(value),
        velocity: Look::of_channels(velocity),
        into: channel(LookChannel::Squeeze).map(|_| run.target()),
    }
}

impl<G> Default for Fx<G> {
    fn default() -> Self {
        Self::new()
    }
}

/// What a window's latest change started ([`Fx::started`]).
#[cfg(test)]
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum Started {
    /// Nothing moves: the change was at once (or there was none).
    AtOnce,
    /// A built-in effect.
    BuiltIn,
    /// The declared effect `effect` of fx's `revision`.
    Declared { effect: u32, revision: u64 },
}

/// What fx has under way that a device loss interrupts or outlives: the ghosts of closed
/// windows, the windows that cross-fade (seeded or running) and the windows that wobble
/// (held, or not at rest at the simulation's time, as the latest frame drew them; a mesh
/// that came to rest is kept until a later frame, and does not count).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct UnderWay {
    pub(crate) ghosts: usize,
    pub(crate) crossfades: usize,
    pub(crate) wobbling: usize,
}

impl<G> Fx<G> {
    /// No window animates, and none wobbles until a grab hands it a simulation.
    pub(crate) fn new() -> Self {
        Self {
            sim: SimClock::default(),
            transitions: BTreeMap::new(),
            placed: BTreeMap::new(),
            meshes: meshes::Meshes::default(),
            slides: slide::Slides::default(),
            opacity: BTreeMap::new(),
            rotation: BTreeMap::new(),
            tilt: BTreeMap::new(),
            in_place: None,
            fades: BTreeMap::new(),
            startup: Startup::Pending(None),
            levels: BTreeMap::new(),
            moving: BTreeSet::new(),
            ghosts: Vec::new(),
            crossfades: crossfade::Crossfades::default(),
            next_ghost: 0,
            leftovers: BTreeMap::new(),
            declared: BTreeMap::new(),
            watch: CpuWatch::default(),
            cpu: Rc::new(NoCpu),
            share: RefCell::default(),
            config: ConfigTable::default(),
            solver: RefCell::default(),
            #[cfg(all(test, feature = "gpu-tests"))]
            jumps: 0,
        }
    }

    /// The declared effects' CPU watch and share read `cpu` from now on.
    pub(crate) fn set_cpu_meter(&mut self, cpu: Rc<dyn CpuMeter>) {
        self.cpu = cpu;
    }

    /// `effect` may run from the next transition that names its ID (it replaces the one of
    /// the same ID; the running ones go on with theirs: m7-plan 4.9).
    pub(crate) fn declare_effect(&mut self, effect: DeclaredEffect) {
        self.declared.insert(effect.id, Rc::new(effect));
    }

    /// The declared effects that start from now on read config.toml's values from `config`
    /// (the running ones keep theirs).
    pub(crate) fn set_config_table(&mut self, config: ConfigTable) {
        self.config = config;
    }

    /// Whether a start of the declared effect `id` on a change of `kind` runs a declared
    /// effect, or the change at once: not when fx has no such effect, nor when the CPU watch
    /// stopped a default package's effect with no fallback (the built-in it stands for runs).
    /// The user shaders do not change it: a start whose shader cannot draw runs the fallback
    /// or the change at once (A11), never what the rules chose without the effect.
    pub(crate) fn runs_declared(&self, id: u32, kind: declared::Kind) -> bool {
        !matches!(
            self.effect_to_run(id, kind, &BTreeSet::new()),
            Err(Instead::Otherwise)
        )
    }

    /// Whether a start of the declared effect `id` on a change of `kind` runs one: the effect,
    /// or its fallback (not the change at once): a simulation rule's continuing effect. The
    /// effects in `shaders_off` cannot draw their user shaders now (A11: [`Fx::start_shaders`]).
    pub(crate) fn starts_declared(
        &self,
        id: u32,
        kind: declared::Kind,
        shaders_off: &BTreeSet<u32>,
    ) -> bool {
        self.effect_to_run(id, kind, shaders_off).is_ok()
    }

    /// The user shaders a start of the declared effect `id` may draw with, each with the id of
    /// the effect that names it: the effect's and its fallback's. The app tells which of them
    /// cannot draw now (the start context's `shaders_off`; A11).
    pub(crate) fn start_shaders(&self, id: u32) -> Vec<(u32, [u8; 32])> {
        let Some(effect) = self.declared.get(&id) else {
            return Vec::new();
        };
        let fallback = effect.fallback.and_then(|id| self.declared.get(&id));
        std::iter::once(effect)
            .chain(fallback)
            .filter_map(|effect| Some((effect.id, effect.shader.as_ref()?.key)))
            .collect()
    }

    /// The declared effect a start of `id` on a change of `kind` runs: the effect, or its
    /// fallback once the CPU watch stopped it or its user shader cannot draw at the start (it
    /// is in `shaders_off`: A11); else what runs instead (m7-plan 4.11's table: a stopped
    /// default package's effect with no fallback gives way to the built-in it stands for,
    /// AU-1; any other at once). The choice holds for the whole run: a shader that cannot draw
    /// later on draws the same effect without it.
    fn effect_to_run(
        &self,
        id: u32,
        kind: declared::Kind,
        shaders_off: &BTreeSet<u32>,
    ) -> Result<Rc<DeclaredEffect>, Instead> {
        let runnable = |effect: &&Rc<DeclaredEffect>| effect.runs_on(kind);
        let effect = self
            .declared
            .get(&id)
            .filter(runnable)
            .ok_or(Instead::Otherwise)?;
        let stopped = |effect: &&Rc<DeclaredEffect>| {
            self.watch.stopped(Declaration {
                kind: WatchKind::Effect,
                id: effect.id,
                revision: effect.revision,
            })
        };
        let off = |effect: &&Rc<DeclaredEffect>| shaders_off.contains(&effect.id);
        if !stopped(&effect) && !off(&effect) {
            return Ok(Rc::clone(effect));
        }
        let fallback = effect
            .fallback
            .and_then(|fallback| self.declared.get(&fallback))
            .filter(|e| runnable(e) && !stopped(e) && !off(e));
        match fallback {
            Some(fallback) => Ok(Rc::clone(fallback)),
            None if effect.stands_for.is_some() && stopped(&effect) => Err(Instead::Otherwise),
            None => Err(Instead::AtOnce),
        }
    }

    /// The IDs of the declared effects fx has.
    pub(crate) fn declared_ids(&self) -> Vec<u32> {
        self.declared.keys().copied().collect()
    }

    /// The declared effect `id` is gone: the transitions that name it take what they say
    /// without it.
    pub(crate) fn forget_effect(&mut self, id: u32) {
        self.declared.remove(&id);
    }

    /// The declared effect `id`'s revision, if fx has it.
    pub(crate) fn declared_revision(&self, id: u32) -> Option<u64> {
        self.declared.get(&id).map(|effect| effect.revision)
    }

    /// The built-in the declared effect `id` stands for, if fx has it and it stands for one.
    #[cfg(test)]
    pub(crate) fn declared_stands_for(&self, id: u32) -> Option<EffectKind> {
        self.declared.get(&id).and_then(|effect| effect.stands_for)
    }

    /// The (effect id, shader key) of every declared run under way that draws with a user's
    /// shader: the windows' transitions (their latest steps, a move's and a group switch's
    /// among them; a step a later change replaced is not under way), their crossfades and
    /// slides, and the closing ghosts. Each draws with the shader its effect named when it
    /// started, whatever is declared after it (m7-plan 4.9; CXR2-2): the app keeps those
    /// pipelines wanted until the runs are replaced or go.
    /// Whether any declared run under way draws with a user's shader.
    pub(crate) fn has_running_shaders(&self) -> bool {
        let steps = (self.transitions.values())
            .chain(self.placed.values())
            .filter_map(|transition| transition.steps.back())
            .filter_map(|step| match &step.motion {
                Motion::Declared(run) => Some(&**run),
                Motion::Animated { .. } | Motion::AtOnce => None,
            });
        let ghosts = self.ghosts.iter().filter_map(Ghost::declared_run);
        steps.chain(ghosts).any(|run| run.effect().shader.is_some())
    }

    pub(crate) fn running_shader_keys(&self) -> BTreeSet<(u32, [u8; 32])> {
        let steps = (self.transitions.values())
            .chain(self.placed.values())
            .filter_map(|transition| transition.steps.back())
            .filter_map(|step| match &step.motion {
                Motion::Declared(run) => Some(&**run),
                Motion::Animated { .. } | Motion::AtOnce => None,
            });
        let ghosts = self.ghosts.iter().filter_map(Ghost::declared_run);
        steps
            .chain(ghosts)
            .filter_map(|run| {
                let effect = run.effect();
                Some((effect.id, effect.shader.as_ref()?.key))
            })
            .collect()
    }

    /// What window `id`'s latest change started, for the tests that tell the paths apart.
    #[cfg(test)]
    pub(crate) fn started(&self, id: WindowId) -> Started {
        let latest = self.transitions.get(&id).and_then(|t| t.steps.back());
        match latest.map(|step| &step.motion) {
            None | Some(Motion::AtOnce) => Started::AtOnce,
            Some(Motion::Animated { .. }) => Started::BuiltIn,
            Some(Motion::Declared(run)) => Started::Declared {
                effect: run.effect().id,
                revision: run.effect().revision,
            },
        }
    }

    /// The built-in effect `declaration` stands for, if it is a default package's effect fx
    /// has (that revision of it).
    pub(crate) fn stands_for(&self, declaration: Declaration) -> Option<EffectKind> {
        let effect = self.declared.get(&declaration.id)?;
        (declaration.kind == WatchKind::Effect && effect.revision == declaration.revision)
            .then_some(effect.stands_for)
            .flatten()
    }

    /// The declared effects' CPU watch.
    pub(crate) fn cpu_watch(&self) -> &CpuWatch {
        &self.watch
    }

    /// The configuration was read again, or `kokectl effects reset`: the declarations the
    /// CPU watch stopped come back, and the costs of the frame under way are not handed to it.
    pub(crate) fn reset_cpu_watch(&mut self) {
        self.watch.reset();
        self.share.get_mut().costs.clear();
        self.meshes.reset();
    }

    /// The interaction `source` (a window's drag or resize) holding window `id` is at
    /// `input`: the bindings of its declared effect hold their channels there.
    pub(crate) fn hold_effect(
        &mut self,
        id: WindowId,
        source: koke_ui::BindingSource,
        input: koke_ui::animate::Input,
        now: MonoTime,
    ) {
        self.change(now);
        if let Some(run) = self.latest_run(id) {
            run.hold(source, input);
        }
    }

    /// The interaction `source` let window `id` go (`cancel`: a lock, the VT left, the grab
    /// taken, the window gone): its held channels return to their rest values, at the
    /// reading's rate (still for a cancel).
    pub(crate) fn release_effect(
        &mut self,
        id: WindowId,
        source: koke_ui::BindingSource,
        cancel: bool,
        now: MonoTime,
    ) {
        let now = self.change(now);
        if let Some(run) = self.latest_run(id) {
            run.release(source, now, cancel);
        }
    }

    /// The declared effect window `id`'s latest change runs, if one does (to change: the
    /// frame's look of it is evaluated again).
    fn latest_run(&mut self, id: WindowId) -> Option<&mut Run> {
        self.share.get_mut().looks.remove(&(id, None));
        match &mut self.transitions.get_mut(&id)?.steps.back_mut()?.motion {
            Motion::Declared(run) => Some(run),
            _ => None,
        }
    }

    /// How many times the simulation jumped (its first advance, a gap longer than
    /// `MAX_SIM_ADVANCE`, a wake): the tests tell an effect a jump ended from one that
    /// ended otherwise.
    #[cfg(all(test, feature = "gpu-tests"))]
    pub(crate) fn sim_jumps(&self) -> u64 {
        self.jumps
    }

    /// Window `id` was shown at `now` (it opened, or was restored): it animates in as
    /// `choice` says, going on from the motion of a transition it is in.
    pub(crate) fn show(&mut self, id: WindowId, choice: &TransitionChoice, now: MonoTime) {
        self.transition(id, choice, now, true);
    }

    /// Window `id` was hidden at `now` (minimized): it is drawn on, animating out as
    /// `choice` says, until the transition ends.
    pub(crate) fn hide(&mut self, id: WindowId, choice: &TransitionChoice, now: MonoTime) {
        self.transition(id, choice, now, false);
    }

    /// Window `id` shows at `opacity` (clamped to [0, 1]) from now on, multiplying its look
    /// (alpha's: m4-plan E15); 1 is the window as it is.
    pub(crate) fn set_opacity(&mut self, id: WindowId, opacity: f64) {
        let opacity = if opacity.is_nan() {
            1.0
        } else {
            opacity.clamp(0.0, 1.0)
        };
        if opacity == 1.0 {
            self.opacity.remove(&id);
        } else {
            self.opacity.insert(id, opacity);
        }
    }

    /// Window `id`'s own opacity.
    pub(crate) fn opacity(&self, id: WindowId) -> f64 {
        self.opacity.get(&id).copied().unwrap_or(1.0)
    }

    /// Window `id`'s alpha apart from its motion: its own opacity times its alpha in place.
    pub(crate) fn standing_alpha(&self, id: WindowId) -> f64 {
        self.opacity(id) * self.in_place_alpha(id)
    }

    /// Window `id`'s alpha in place ([`InPlace`]; 1 while no mode names one).
    pub(crate) fn in_place_alpha(&self, id: WindowId) -> f64 {
        self.in_place
            .as_ref()
            .map_or(1.0, |in_place| in_place.alpha(id))
    }

    /// Window `id` is turned by `radians` about its middle from now on, clockwise (wrot's:
    /// m4-plan E16), kept in (−π, π]; 0 (a whole turn, or no angle) is the window as it is.
    pub(crate) fn set_rotation(&mut self, id: WindowId, radians: f64) {
        let turns = radians / std::f64::consts::TAU;
        let mut kept = (turns - turns.round()) * std::f64::consts::TAU;
        if kept <= -std::f64::consts::PI {
            kept += std::f64::consts::TAU;
        }
        if !kept.is_finite() || kept == 0.0 {
            self.rotation.remove(&id);
        } else {
            self.rotation.insert(id, kept);
        }
    }

    /// Window `id`'s own rotation.
    pub(crate) fn rotation(&self, id: WindowId) -> f64 {
        self.rotation.get(&id).copied().unwrap_or(0.0)
    }

    pub(crate) fn tilt(&self, id: WindowId) -> Tilt {
        self.tilt.get(&id).copied().unwrap_or_default()
    }

    pub(crate) fn has_any_window_turn(&self) -> bool {
        !self.rotation.is_empty() || !self.tilt.is_empty()
    }

    pub(crate) fn window_turn(&self, id: WindowId) -> WindowTurn {
        WindowTurn {
            rotation: self.rotation(id),
            tilt: self.tilt(id),
        }
    }

    pub(crate) fn set_tilt(&mut self, id: WindowId, tilt: Tilt) {
        if tilt.is_flat() {
            self.tilt.remove(&id);
        } else {
            self.meshes.forget(id);
            self.tilt.insert(id, tilt);
        }
    }

    pub(crate) fn straighten(&mut self, id: WindowId) {
        self.rotation.remove(&id);
        self.tilt.remove(&id);
    }

    /// The windows that are turned.
    pub(crate) fn turned(&self) -> BTreeSet<WindowId> {
        (self.rotation.keys().chain(self.tilt.keys()).copied()).collect()
    }

    /// The windows an open overview mode draws in place at alphas of their own, if it does.
    pub(crate) fn in_place(&self) -> Option<&InPlace> {
        self.in_place.as_ref()
    }

    /// `in_place` from now on (`None`: every window as it is).
    pub(crate) fn set_in_place(&mut self, in_place: Option<InPlace>) {
        self.in_place = in_place;
    }

    /// Window `id` shows whole in place from now on, until the alphas in place are set again
    /// (K6's picture gate: its card lost its picture); with no window left to dim, none goes in
    /// front either.
    pub(crate) fn whole_in_place(&mut self, id: WindowId) {
        let Some(in_place) = &mut self.in_place else {
            return;
        };
        in_place.alphas.remove(&id);
        if in_place.alphas.is_empty() {
            self.in_place = None;
        }
    }

    /// Surface `key` mapped at `now`: it fades in as `choice` says (whatever its effect, a
    /// fade).
    pub(crate) fn fade_in(&mut self, key: SurfaceKey, choice: &TransitionChoice, now: MonoTime) {
        let now = self.change(now);
        let TransitionChoice::Animate(spec) = choice else {
            self.fades.remove(&key);
            return;
        };
        let alpha = Anim::new(0.0, 1.0, now, spec.duration, spec.curve.clone());
        let end = now.checked_add(spec.duration);
        self.fades.insert(key, Fade { alpha, end });
    }

    /// Surface `key`'s alpha on `output`'s frame for `target` (after [`Fx::begin_frame`]); a
    /// surface in its fade makes the output need another frame.
    pub(crate) fn surface_alpha(
        &mut self,
        output: OutputId,
        key: SurfaceKey,
        target: MonoTime,
    ) -> f64 {
        let Some(fade) = self.fades.get(&key) else {
            return 1.0;
        };
        if !fade.alpha.is_done(target) {
            self.moving.insert(output);
        }
        fade.alpha.sample(target).clamp(0.0, 1.0)
    }

    /// Surface `key` is gone.
    pub(crate) fn forget_surface(&mut self, key: SurfaceKey) {
        self.fades.remove(&key);
    }

    /// The outputs fade in from black as `spec` says, from the first frame drawn; nothing
    /// once a frame was drawn.
    pub(crate) fn set_startup(&mut self, spec: Option<TransitionSpec>) {
        if let Startup::Pending(pending) = &mut self.startup {
            *pending = spec;
        }
    }

    /// How opaque the black cover of the start is on `output`'s frame for `target` (after
    /// [`Fx::begin_frame`]); `None` once the start has faded in. A cover not faded yet makes
    /// the output need another frame.
    pub(crate) fn startup_cover(&mut self, output: OutputId, target: MonoTime) -> Option<f64> {
        let Startup::Running(cover) = &self.startup else {
            return None;
        };
        if cover.is_done(target) {
            return None;
        }
        self.moving.insert(output);
        Some(cover.sample(target).clamp(0.0, 1.0))
    }

    /// Output `output`'s `level` eases to `to` from now on as `spec` says (from wherever it
    /// is, going on with its motion), or goes there at once without one.
    pub(crate) fn set_level(
        &mut self,
        output: OutputId,
        level: OutputLevel,
        to: f64,
        spec: Option<&TransitionSpec>,
        now: MonoTime,
    ) {
        let now = self.change(now);
        let key = (output, level);
        let Some(spec) = spec else {
            self.levels.insert(key, Level::at(to, now));
            return;
        };
        let value = match self.levels.get(&key) {
            Some(on) => {
                let velocity = on.value.velocity(now);
                let velocity = if velocity.is_finite() { velocity } else { 0.0 };
                Anim::continuing(
                    on.value.sample(now),
                    velocity,
                    to,
                    now,
                    spec.duration,
                    spec.curve.clone(),
                )
            }
            None => Anim::new(level.rest(), to, now, spec.duration, spec.curve.clone()),
        };
        let end = now.checked_add(spec.duration);
        self.levels.insert(key, Level { value, end });
    }

    /// Where output `output`'s `level` is going.
    pub(crate) fn level_target(&self, output: OutputId, level: OutputLevel) -> f64 {
        self.levels
            .get(&(output, level))
            .map_or(level.rest(), |on| on.value.target())
    }

    /// Output `output`'s `level` on its frame for `target` (after [`Fx::begin_frame`]); a
    /// level on its way makes the output need another frame.
    pub(crate) fn level(&mut self, output: OutputId, level: OutputLevel, target: MonoTime) -> f64 {
        let Some(on) = self.levels.get(&(output, level)) else {
            return level.rest();
        };
        if !on.value.is_done(target) {
            self.moving.insert(output);
        }
        on.value.sample(target)
    }

    /// Output `output` went: its levels and its slide with it.
    pub(crate) fn output_gone(&mut self, output: OutputId) {
        self.levels.retain(|&(on, _), _| on != output);
        self.slides.output_gone(output);
    }

    /// Window `id` is gone: nothing of it is drawn any more.
    pub(crate) fn forget(&mut self, id: WindowId) {
        self.transitions.remove(&id);
        self.placed.retain(|&(placed, _), _| placed != id);
        self.share
            .get_mut()
            .looks
            .retain(|&(looked, _), _| looked != id);
        self.meshes.forget(id);
        self.slides.forget(id);
        self.opacity.remove(&id);
        self.crossfades.forget(id);
        self.straighten(id);
    }

    /// Window `id` moves without wobbling: a mesh it still has from the move before (dropped,
    /// not yet at rest) rests, so that the rest of that wobble is not carried onto this move.
    pub(crate) fn rest_mesh(&mut self, id: WindowId) {
        self.meshes.forget(id);
    }

    /// The pointer grabs window `id`, whose frame rests at `rect`, at `at`: it wobbles as
    /// `choice` says while it is dragged (none for a declaration that is stopped), its rest
    /// judged in the physical pixels of `scale`. It holds the point of the frame drawn under
    /// the pointer (a turned window's too). A window that still wobbles keeps its mesh for a
    /// choice of the same simulation and rests for another.
    pub(crate) fn grab(
        &mut self,
        id: WindowId,
        choice: &SimulationChoice,
        rect: Rect<f64, GlobalLogical>,
        scale: Scale120,
        at: Point<f64, GlobalLogical>,
        now: MonoTime,
    ) {
        let now = self.change(now);
        if !choice.wobbles() || !self.tilt(id).is_flat() {
            self.meshes.forget(id);
            return;
        }
        let (visual, _) = self.look(id, rect, now);
        let at = match visual.placement().inverse() {
            Some(unplaced) => unplaced.map(at),
            None => at,
        };
        let (config, watch) = (&self.config, &self.watch);
        self.meshes.grab(
            id,
            choice,
            rect,
            scale,
            at,
            now,
            &|path| config.number(path),
            &|declaration| watch.stopped(declaration),
            self.cpu.as_ref(),
        );
    }

    /// Whether the simulation `id` of `revision` is stopped for the session (the CPU watch
    /// stopped it, or its values went not finite): a choice of it wobbles as none, and the
    /// rules that name it read as none.
    pub(crate) fn simulation_stopped(&self, id: u32, revision: u64) -> bool {
        self.simulation_stop_reason(id, revision).is_some()
    }

    /// Why the simulation `id` of `revision` is stopped for the session, as `kokectl
    /// effects status` tells it: `cpu` (the CPU watch) or `not finite`; `None`: it runs.
    pub(crate) fn simulation_stop_reason(&self, id: u32, revision: u64) -> Option<&'static str> {
        let declaration = Declaration {
            kind: WatchKind::Simulation,
            id,
            revision,
        };
        if self.watch.stopped(declaration) {
            Some("cpu")
        } else if self.meshes.broken(declaration) {
            Some("not finite")
        } else {
            None
        }
    }

    /// The declared simulations the app holds now are `held`: a window that runs another (one
    /// forgotten, or of an earlier revision) rests at once.
    pub(crate) fn keep_simulations(&mut self, held: &BTreeSet<Declaration>) {
        self.meshes.keep(held);
    }

    /// The ids of the declared simulations the CPU watch stopped or watches, whose values
    /// went not finite, or that a window runs: their revisions are kept, so that the same body
    /// stays stopped (or goes on) and another is not taken for it (J-6354; CX8-3).
    pub(crate) fn watched_simulations(&self) -> BTreeSet<u32> {
        let watch = &self.watch;
        watch
            .stops()
            .iter()
            .map(|stop| stop.declaration)
            .chain(watch.windows().iter().map(|window| window.declaration))
            .filter(|declaration| declaration.kind == WatchKind::Simulation)
            .chain(self.meshes.broken_declarations())
            .chain(self.meshes.running_declarations())
            .map(|declaration| declaration.id)
            .collect()
    }

    /// Whether a window wobbles on a declared simulation.
    pub(crate) fn has_declared_meshes(&self) -> bool {
        self.meshes.has_declared()
    }

    /// The number at `path` of config.toml's values the declarations name (NaN for a path the
    /// table lacks): a simulation rule's `enabled_by_config` reads it.
    pub(crate) fn config_number(&self, path: &str) -> f64 {
        self.config.number(path)
    }

    /// The windows are stacked `front_to_back`: past the simulations' share of a frame, the
    /// back windows' meshes rest first (m7-plan 4.11).
    pub(crate) fn set_stacking(&mut self, front_to_back: Vec<WindowId>) {
        self.meshes.set_stacking(front_to_back);
    }

    /// How many declared meshes the catch-up cap put to rest.
    pub(crate) fn forced_rests(&self) -> u64 {
        self.meshes.forced_rests()
    }

    /// What is under way now (`kokewm` logs it as a device is lost).
    pub(crate) fn under_way(&self) -> UnderWay {
        UnderWay {
            ghosts: self.ghosts.len(),
            crossfades: self.crossfades.len(),
            wobbling: self
                .meshes
                .values()
                .filter(|w| w.is_grabbed() || self.sim.now().is_none_or(|now| !w.rests_at(now)))
                .count(),
        }
    }

    /// What of [`Self::under_way`] runs a declared effect or simulation (tests only: the
    /// losses' tests tell the default package's path from the built-ins'): the ghosts of a
    /// declared close effect, the windows a declared state effect cross-fades, and the
    /// wobbling windows whose meshes run a declared simulation.
    #[cfg(all(test, feature = "gpu-tests"))]
    pub(crate) fn declared_under_way(&self) -> UnderWay {
        let now = self.sim.now();
        UnderWay {
            ghosts: self.ghosts.iter().filter(|g| g.is_declared()).count(),
            crossfades: self.crossfades.declared_len(),
            wobbling: self
                .meshes
                .declared_values()
                .filter(|w| w.is_grabbed() || now.is_none_or(|now| !w.rests_at(now)))
                .count(),
        }
    }

    /// How many windows' transitions run a declared effect now (tests only: the losses' tests
    /// tell the default package's path from the built-ins').
    #[cfg(test)]
    pub(crate) fn declared_transitions(&self) -> usize {
        (self.transitions.values())
            .filter(|t| (t.steps.back()).is_some_and(|s| matches!(s.motion, Motion::Declared(_))))
            .count()
    }

    /// How many windows run a declared effect now, as their transition or beside it (the
    /// default package's crossfade and slide); tests only: the measurements tell the default
    /// package's path from the built-ins'.
    #[cfg(test)]
    pub(crate) fn declared_runs(&self) -> usize {
        let declared = |t: &Transition| {
            (t.steps.back()).is_some_and(|s| matches!(s.motion, Motion::Declared(_)))
        };
        let transitions = (self.transitions.iter())
            .filter(|(_, t)| declared(t))
            .map(|(&id, _)| id);
        let placed = (self.placed.iter())
            .filter(|(_, t)| declared(t))
            .map(|(&(id, _), _)| id);
        transitions.chain(placed).collect::<BTreeSet<_>>().len()
    }

    /// Whether window `id` wobbles: the pointer holds it, or it has not come to rest.
    pub(crate) fn wobbles(&self, id: WindowId) -> bool {
        self.meshes.get(id).is_some()
    }

    /// Whether the pointer holds window `id`'s wobbly mesh.
    pub(crate) fn holds(&self, id: WindowId) -> bool {
        self.meshes.get(id).is_some_and(|mesh| mesh.is_grabbed())
    }

    /// Window `id`'s frame, which wobbles, was moved to `rect` (by the pointer that holds
    /// it, or elsewhere once let go; its size may change: a maximized window leaving its
    /// maximize), its rest judged in the physical pixels of `scale`: the mesh springs after
    /// it.
    pub(crate) fn drag_to(
        &mut self,
        id: WindowId,
        rect: Rect<f64, GlobalLogical>,
        scale: Scale120,
        now: MonoTime,
    ) {
        let now = self.change(now);
        self.meshes.drag_to(id, rect, scale, now, self.cpu.as_ref());
    }

    /// The rectangle window `id`'s mesh rests on, if it wobbles (tests only).
    #[cfg(test)]
    pub(crate) fn mesh_rect(&self, id: WindowId) -> Option<Rect<f64, GlobalLogical>> {
        Some(self.meshes.get(id)?.rect())
    }

    /// Window `id`'s mesh at `t`, if it wobbles (tests only).
    #[cfg(test)]
    pub(crate) fn mesh_at(&self, id: WindowId, t: MonoTime) -> Option<WobblyMesh> {
        Some(self.meshes.get(id)?.sample(t))
    }

    /// The bounds of where the mesh window `id`, whose frame rests at `rest`, wobbles on at
    /// `target` is drawn for an output to pick the window by ([`Fx::drawn_bounds`]: under
    /// its [`VisualState::placement`], turned, scaled, on a crossfade's way, but not slid
    /// with its group); `None` if it does not wobble there (tests only: the outputs pick by
    /// [`Fx::drawn_bounds`]).
    #[cfg(test)]
    pub(crate) fn mesh_bounds(
        &self,
        id: WindowId,
        rest: Rect<f64, GlobalLogical>,
        target: MonoTime,
    ) -> Option<Rect<f64, GlobalLogical>> {
        self.meshes.get(id)?;
        let (visual, _) = self.look_with(id, rest, target, false);
        Some(
            visual
                .projection()
                .project(visual.mesh.as_ref()?.bounds())
                .ok()?
                .bounds(),
        )
    }

    /// Whether fx holds nothing for window `id` but a static opacity at `at`: no transition
    /// or declared place of it, no wobbly mesh, no crossfade (running or waiting for its
    /// transaction), no slide, no rotation. Judged by what fx holds, without evaluating a
    /// look (a declared run's frame budget is not charged; judgment-log 146.5).
    pub(crate) fn rests(&self, id: WindowId, at: MonoTime) -> bool {
        !self.transitions.contains_key(&id)
            && !self.placed.keys().any(|(window, _)| *window == id)
            && self.meshes.get(id).is_none()
            && !self.crossfades.holds(id)
            && self.slides.offset(id, at).is_none()
            && !self.rotation.contains_key(&id)
            && !self.tilt.contains_key(&id)
    }

    /// Where window `id`, whose frame rests at `rest`, is drawn at `target`, for an output to
    /// pick the windows it draws: the bounds of `parts` (where its frame, shadow and surfaces
    /// are at rest) under its [`VisualState::projection`] (turned, scaled, on a crossfade's way:
    /// J-1222), and on the mesh that bends it ([`VisualState::on_the_mesh`]), but not slid with
    /// its group: a slide is its output's view of the group, drawn on that output alone.
    pub(crate) fn drawn_bounds(
        &self,
        id: WindowId,
        rest: Rect<f64, GlobalLogical>,
        parts: &[Rect<f64, GlobalLogical>],
        target: MonoTime,
    ) -> Vec<Rect<f64, GlobalLogical>> {
        let (visual, _) = self.look_with(id, rest, target, false);
        let placement = visual.projection();
        let on_the_plane = |part| Some(placement.project(part).ok()?.bounds());
        parts
            .iter()
            .flat_map(|&part| [on_the_plane(part), visual.on_the_mesh(part)])
            .flatten()
            .collect()
    }

    /// The pointer lets window `id` go: it wobbles until it rests.
    pub(crate) fn release(&mut self, id: WindowId, now: MonoTime) {
        let now = self.change(now);
        self.meshes.release(id, now, self.cpu.as_ref());
    }

    /// The system woke from a sleep: the next advance of the simulation jumps (ADR-006
    /// decision 5).
    pub(crate) fn woke(&mut self) {
        self.sim.interrupt();
    }

    /// A frame of `output` is drawn for `target`: the simulation advances there (a jump
    /// ends every animation), and the windows the frame draws are sampled there next. The
    /// frame erases what the output showed of ghosts that ended.
    pub(crate) fn begin_frame(&mut self, output: OutputId, target: MonoTime) {
        self.advance(target);
        self.meshes.end_catch_up();
        self.end_effect_frame(target);
        self.moving.remove(&output);
        self.leftovers.remove(&output);
        if let Startup::Pending(pending) = &mut self.startup {
            self.startup = match pending.take() {
                Some(spec) => {
                    let start = self.sim.now().unwrap_or(target).min(target);
                    Startup::Running(Anim::new(1.0, 0.0, start, spec.duration, spec.curve))
                }
                None => Startup::Done,
            };
        }
        if self.comes_before_a_change(output, target) {
            self.moving.insert(output);
        }
    }

    /// Whether `output`'s frame for `target` sees a window, or the output's slide, as it was
    /// before a change that takes effect later: at the target of another output's frame, which
    /// had the simulation past this one's. The output may draw nothing in motion there, and yet
    /// have the change to draw. Which of the outputs do is not asked: the frames up to the
    /// change are few.
    fn comes_before_a_change(&self, output: OutputId, target: MonoTime) -> bool {
        let mut windows = self.transitions.values().chain(self.placed.values());
        windows.any(|t| t.changes_after(target)) || self.slides.changes_after(output, target)
    }

    /// How window `id`, whose frame rests at `rest`, looks on `output`'s frame for
    /// `target` (after [`Fx::begin_frame`]): the identity unless it animates. A window in
    /// motion there makes the output need another frame.
    pub(crate) fn sample(
        &mut self,
        output: OutputId,
        id: WindowId,
        rest: Rect<f64, GlobalLogical>,
        target: MonoTime,
    ) -> VisualState {
        let (visual, moving) = self.look_with(id, rest, target, true);
        self.keep_declared(id, target);
        if moving {
            self.moving.insert(output);
        }
        visual
    }

    /// Whether the change of window `id` that a frame for `target` sees may draw it off where it
    /// rests, as is told ahead: squeezed into its target or out of it, or by a policy's own
    /// effect that gives where it is drawn ([`Run::stays`]). Where it goes is not told.
    pub(crate) fn leaves_its_rest(&self, id: WindowId, target: MonoTime) -> bool {
        self.transitions
            .get(&id)
            .is_some_and(|t| match &t.at(target).0.motion {
                Motion::Animated { into, .. } => into.is_some(),
                Motion::Declared(run) => !run.stays(),
                Motion::AtOnce => false,
            })
    }

    /// Window `id`, whose frame rests at `rest`, is not drawn on `output`'s frame for `target`
    /// (after [`Fx::begin_frame`]), and may come there: it rests on the output (a crossfade
    /// brings it in from another: judgment-log 146.7), or its change may take it anywhere
    /// ([`Self::leaves_its_rest`]). If its look at `target` is in motion, the output needs
    /// another frame, as it would drawing it. Its look is the one the picking judged for the
    /// same frame: a declared run is not evaluated again.
    pub(crate) fn awaits(
        &mut self,
        output: OutputId,
        id: WindowId,
        rest: Rect<f64, GlobalLogical>,
        target: MonoTime,
    ) {
        let (_, moving) = self.look_with(id, rest, target, false);
        if moving {
            self.moving.insert(output);
        }
    }

    /// Declared run `run` (`key`)'s look on its window at `target`: evaluated while the
    /// frame's share lasts (the CPU watch counts it), else its latest look; once a frame,
    /// whoever asks first (the outputs' picking or the drawing).
    fn declared_look(
        &self,
        key: RunKey,
        run: &Run,
        rest: Rect<f64, GlobalLogical>,
        target: MonoTime,
    ) -> Option<Evaluated> {
        if run.is_done(target) {
            return Some(Evaluated::Done);
        }
        let mut share = self.share.borrow_mut();
        if let Some(look) = share.looks.get(&key)
            && look.target == target
            && look.rest == rest
        {
            return look.evaluated.clone();
        }
        // A kept look of another rest is no look to draw: past the share it would put the
        // window one frame where it was (CX4-2).
        let fresh = match run.last() {
            None => true,
            Some(Evaluated::Look(kept)) => kept.rest != rest,
            Some(Evaluated::Done | Evaluated::Broken) => false,
        };
        let evaluated = if share.may_evaluate(key, fresh) {
            let before = self.cpu.taken();
            let evaluated = run.evaluate(rest, target, &mut self.solver.borrow_mut());
            let spent = self.cpu.taken().saturating_sub(before);
            share.charge(run.effect(), spent);
            Some(evaluated)
        } else {
            share.skipped.insert(key);
            run.last().cloned()
        };
        share.looks.insert(
            key,
            FrameLook {
                target,
                rest,
                evaluated: evaluated.clone(),
            },
        );
        evaluated
    }

    /// The looks the frame for `target` gave window `id`'s declared runs, kept by the runs
    /// (a later frame past the share draws them; a broken one breaks its run).
    fn keep_declared(&mut self, id: WindowId, target: MonoTime) {
        let looks = &self.share.get_mut().looks;
        let kept: Vec<(Option<Place>, Evaluated)> = looks
            .range((id, None)..)
            .take_while(|((looked, _), _)| *looked == id)
            .filter(|(_, look)| look.target == target)
            .filter_map(|(&(_, place), look)| Some((place, look.evaluated.clone()?)))
            .collect();
        for (place, evaluated) in kept {
            let timeline = match place {
                None => self.transitions.get_mut(&id),
                Some(place) => self.placed.get_mut(&(id, place)),
            };
            if let Some(timeline) = timeline
                && let Motion::Declared(run) = &mut timeline.at_mut(target).motion
            {
                run.keep(evaluated);
            }
        }
    }

    /// The frame for `target` begins: the frame before's costs go to the CPU watch (a
    /// declaration it stops ends its running effects at their end looks), and the share
    /// starts again.
    fn end_effect_frame(&mut self, target: MonoTime) {
        let share = std::mem::take(self.share.get_mut());
        let simulations = self.meshes.take_costs();
        if let Some(at) = share.at {
            for stop in self
                .watch
                .frame(at, share.costs.into_values().chain(simulations))
            {
                match stop.declaration.kind {
                    WatchKind::Simulation => self.stop_simulation(stop),
                    WatchKind::Effect | WatchKind::Overview => self.stop_effect(stop),
                }
            }
        }
        *self.share.get_mut() = EffectShare {
            at: Some(target),
            skipped_before: share.skipped,
            ..EffectShare::default()
        };
    }

    /// The CPU watch stopped `stop`'s simulation: its windows rest, and new grabs and the
    /// rules that name it take none (said once a stop).
    fn stop_simulation(&mut self, stop: Stop) {
        let Declaration { id, revision, .. } = stop.declaration;
        tracing::warn!(
            kind = stop.declaration.kind.name(),
            id,
            revision,
            reason = "cpu",
            median_us = stop.median.as_micros() as u64,
            longest_us = stop.longest.as_micros() as u64,
            "the CPU watch stopped a declared simulation for the session: its windows rest \
             and the rules that name it read as none (said once a stop)"
        );
        self.meshes.stop(stop.declaration);
    }

    /// The CPU watch stopped `stop`'s declaration: its running effects jump to their end
    /// looks (said once a stop).
    fn stop_effect(&mut self, stop: Stop) {
        let Declaration { id, revision, .. } = stop.declaration;
        tracing::warn!(
            kind = stop.declaration.kind.name(),
            id,
            revision,
            reason = "cpu",
            median_us = stop.median.as_micros() as u64,
            longest_us = stop.longest.as_micros() as u64,
            "the CPU watch stopped a declared effect for the session: its running effects end, \
             new starts take its fallback, a default effect's built-in, or none (said once a stop)"
        );
        for transition in self
            .transitions
            .values_mut()
            .chain(self.placed.values_mut())
        {
            for step in &mut transition.steps {
                if let Motion::Declared(run) = &step.motion
                    && run.effect().id == id
                    && run.effect().revision == revision
                {
                    step.motion = Motion::AtOnce;
                }
            }
        }
        self.end_ghosts_running(id, revision);
    }

    /// How window `id`, whose frame rests at `rest`, looks at `target`, and whether it is in
    /// motion there.
    fn look(
        &self,
        id: WindowId,
        rest: Rect<f64, GlobalLogical>,
        target: MonoTime,
    ) -> (VisualState, bool) {
        self.look_with(id, rest, target, true)
    }

    /// [`Self::look`], slid with a group switch on its way if `slid`.
    fn look_with(
        &self,
        id: WindowId,
        rest: Rect<f64, GlobalLogical>,
        target: MonoTime,
        slid: bool,
    ) -> (VisualState, bool) {
        let mut moving = false;
        let mut visual = match self.transitions.get(&id).map(|t| t.sample(target)) {
            Some(Seen::Look(look, into, in_motion)) => {
                moving |= in_motion;
                look.visual(rest, into)
            }
            Some(Seen::Declared(run, shows)) => {
                match self.declared_look((id, None), run, rest, target) {
                    Some(Evaluated::Look(visual)) => {
                        moving = true;
                        visual
                    }
                    // Past the share before its first look: as it starts, in motion.
                    None => {
                        moving = true;
                        VisualState::identity(rest)
                    }
                    // Broken or done, it is where the change at once leaves it: hidden by a hide.
                    Some(Evaluated::Done | Evaluated::Broken) if !shows => {
                        Look::UNSEEN.visual(rest, None)
                    }
                    Some(Evaluated::Done | Evaluated::Broken) => VisualState::identity(rest),
                }
            }
            None => VisualState::identity(rest),
        };
        if let Some(wobbly) = self.meshes.get(id) {
            // A mesh at rest at `target` that moves after it (a grab's kick, which shows from
            // the next point of the wobbly grid) asks for the next frame too (CP-M4-4 R1-3).
            moving |= wobbly.moves_after(target);
            if let Some(mesh) = wobbling_mesh(wobbly, rest, target) {
                moving = true;
                visual.mesh = Some(mesh);
            }
        }
        if let Some(mix) = visual.crossfade {
            visual.crossfade = Some(self.crossfades.declared_mix(id, mix));
        }
        if let Some((drawn, progress)) = self.crossfades.sample(id, rest, target) {
            moving = true;
            visual.drawn = drawn;
            visual.crossfade = Some(progress);
        }
        moving |= self.place_declared(id, Place::Crossfade, rest, target, &mut visual);
        if let Some((offset, sliding)) = self.slides.offset(id, target).filter(|_| slid) {
            moving |= sliding;
            visual.drawn = slide::moved(visual.drawn, offset);
        }
        if slid {
            moving |= self.place_declared(id, Place::Slide, rest, target, &mut visual);
        }
        let in_place = self.in_place_alpha(id);
        visual.alpha *= self.opacity(id) * in_place;
        visual.in_place = in_place;
        (visual.turned_by(self.window_turn(id)), moving)
    }

    /// Where the default package's crossfade or slide (`place`) of window `id`, resting at
    /// `rest`, puts `visual` at `target`, beside its transition as the built-in crossfade and
    /// wall do (J-6307): the crossfade draws the frame on its way with its mix, the slide
    /// moves it with its group. Whether it is in motion there.
    fn place_declared(
        &self,
        id: WindowId,
        place: Place,
        rest: Rect<f64, GlobalLogical>,
        target: MonoTime,
        visual: &mut VisualState,
    ) -> bool {
        let Some(Seen::Declared(run, _)) = self.placed.get(&(id, place)).map(|t| t.sample(target))
        else {
            return false;
        };
        // A slide moves the frame by its view whatever the rest: it is read about the rest it
        // started from, not carried onto the rest now (J-6243 would scale the move).
        let about = match place {
            Place::Crossfade => rest,
            Place::Slide => run.rest(),
        };
        let placed = match self.declared_look((id, Some(place)), run, about, target) {
            Some(Evaluated::Look(placed)) => placed,
            // Past the share before its first look: as it starts, in motion.
            None => return true,
            Some(Evaluated::Done | Evaluated::Broken) => return false,
        };
        match place {
            Place::Crossfade => {
                // A later place of its release (grid's slot after a maximize's restore) moves
                // the rest: the frame goes from its old place to the rest now, as grid's does,
                // by the progress (the convention's user value 3), not carried with the rest.
                let progress = run.taken(Channel::User(3), Precision::Fraction, target);
                visual.drawn = match progress {
                    Some(p) if rest != run.rest() => {
                        crossfade::between(run.old(), rest, p.value.clamp(0.0, 1.0))
                    }
                    _ => placed.drawn,
                };
                visual.crossfade = placed
                    .crossfade
                    .map(|mix| self.crossfades.declared_mix(id, mix));
            }
            // A window drawn at the rest it slides from is drawn where the slide draws it, bit
            // for bit.
            Place::Slide if visual.drawn == about => visual.drawn = placed.drawn,
            Place::Slide => {
                let offset = Point::new(
                    placed.drawn.left() - about.left(),
                    placed.drawn.top() - about.top(),
                );
                visual.drawn = slide::moved(visual.drawn, offset);
            }
        }
        true
    }

    /// Whether window `id`, which the window manager hides, is still drawn at `target`:
    /// its transition out has not ended there, or it was hidden after `target`.
    pub(crate) fn vanishing(&self, id: WindowId, target: MonoTime) -> bool {
        self.transitions
            .get(&id)
            .is_some_and(|t| t.vanishing(target))
            || self.slides.vanishing(id, target)
            || self
                .placed
                .get(&(id, Place::Slide))
                .is_some_and(|t| t.vanishing(target))
    }

    /// Whether `output` needs another frame: its latest frame drew something in motion (a
    /// window, a ghost, a surface in its fade, the start's cover, an output level on its way),
    /// awaited a window in motion that may come to it ([`Fx::awaits`]) or came before a change
    /// took effect, or it still shows a ghost that ended.
    pub(crate) fn needs_frame(&self, output: OutputId) -> bool {
        self.moving.contains(&output) || self.leftovers.contains_key(&output)
    }

    /// Starts window `id`'s transition to shown or hidden at `now`. The frames before it
    /// takes effect see the transition before; a change at once with none before needs no
    /// step.
    fn transition(&mut self, id: WindowId, choice: &TransitionChoice, now: MonoTime, show: bool) {
        let now = self.change(now);
        if let TransitionChoice::Declared(declared) = choice {
            match self.start_declared(id, declared, now) {
                Ok(run) => self.push_run(id, now, show, run),
                Err(Instead::Otherwise) => self.transition(id, &declared.otherwise, now, show),
                Err(Instead::AtOnce) => self.transition(id, &TransitionChoice::AtOnce, now, show),
            }
            return;
        }
        let before = self.transitions.get(&id);
        let motion = match choice {
            TransitionChoice::Declared(_) => unreachable!("started above"),
            TransitionChoice::AtOnce if before.is_none() => return,
            TransitionChoice::AtOnce => Motion::AtOnce,
            TransitionChoice::Animate(spec) => {
                let hidden = Look::hidden(spec);
                let (from, to) = if show {
                    (hidden, Look::IDENTITY)
                } else {
                    (Look::IDENTITY, hidden)
                };
                let (duration, curve) = (spec.duration, spec.curve.clone());
                let going_on = before.and_then(|t| t.motion_at(now));
                // A squeeze squeezes into its own target; a transition that goes on from one
                // undoes it out of the same.
                let into = spec
                    .squeeze_target()
                    .or_else(|| going_on.as_ref().and_then(|m| m.into));
                let look = match going_on {
                    Some(m) => Anim::continuing(m.look, m.velocity, to, now, duration, curve),
                    None => Anim::new(from, to, now, duration, curve),
                };
                Motion::Animated {
                    look,
                    end: now.checked_add(duration),
                    into,
                }
            }
        };
        self.push_step(id, now, show, motion);
    }

    /// Adds window `id`'s step that took effect at `now`.
    fn push_step(&mut self, id: WindowId, now: MonoTime, shows: bool, motion: Motion) {
        self.share.get_mut().looks.remove(&(id, None));
        let step = Step {
            effective_at: now,
            shows,
            motion,
        };
        self.transitions
            .entry(id)
            .or_insert_with(|| Transition {
                steps: VecDeque::new(),
            })
            .push(step);
    }

    /// Adds window `id`'s change of its default crossfade or slide (`place`) that took effect
    /// at `now`.
    fn push_placed(
        &mut self,
        id: WindowId,
        place: Place,
        now: MonoTime,
        shows: bool,
        motion: Motion,
    ) {
        self.share.get_mut().looks.remove(&(id, Some(place)));
        let step = Step {
            effective_at: now,
            shows,
            motion,
        };
        self.placed
            .entry((id, place))
            .or_insert_with(|| Transition {
                steps: VecDeque::new(),
            })
            .push(step);
    }

    /// Declared run `run` took effect on window `id` at `now`: as its transition, or beside
    /// it if it is the default package's crossfade or slide. A group switch that does not
    /// slide ends the default slides on its output, as the built-in wall ends then (a rule's
    /// or a command's fade during a slide): a window one was taking out of view, hidden by
    /// it, goes at once.
    fn push_run(&mut self, id: WindowId, now: MonoTime, shows: bool, run: Run) {
        if let Some(place) = Place::of(&run) {
            self.push_placed(id, place, now, shows, Motion::Declared(Box::new(run)));
            return;
        }
        if run.kind() == declared::Kind::GroupSwitch {
            let ended = self.end_placed_slides(run.output(), now);
            if !shows && ended.contains(&(id, false)) {
                self.push_step(id, now, false, Motion::AtOnce);
                return;
            }
        }
        self.push_step(id, now, shows, Motion::Declared(Box::new(run)));
    }

    /// Starts the declared effect `choice` names on window `id` at `now`, carrying the
    /// values of the transition it interrupts on their channels; or what runs instead: the
    /// choice without it (fx has no such effect of the trigger's kind, or no context), the
    /// effect's fallback, the built-in a default effect stands for or none (the CPU watch
    /// stopped it, or its user shader cannot draw at the start: [`Fx::effect_to_run`]), none
    /// (its start faulted).
    fn start_declared(
        &mut self,
        id: WindowId,
        choice: &DeclaredChoice,
        now: MonoTime,
    ) -> Result<Run, Instead> {
        let Some(mut context) = choice.context.as_deref().cloned() else {
            return Err(Instead::Otherwise);
        };
        let effect = self.effect_to_run(choice.effect, context.kind, &context.shaders_off)?;
        context.timing = choice.timing.as_ref().map(timing_of);
        let convention = Convention::of(&effect, &context);
        // The default crossfade and slide go on from their own, beside the transition.
        let timeline = match convention.place() {
            Some(place) => self.placed.get(&(id, place)),
            None => self.transitions.get(&id),
        };
        let before = timeline.and_then(|t| t.steps.back());
        let going_on = timeline.and_then(|t| t.motion_at(now));
        let interrupted = match before.map(|step| &step.motion) {
            Some(Motion::Declared(run)) if !run.is_broken() => Interrupted::Run(run),
            _ => match &going_on {
                Some(going_on) => Interrupted::Look(going_on),
                None => Interrupted::Nothing,
            },
        };
        let view = match convention {
            Convention::Slide => self.output_view(context.output, now),
            Convention::Crossfade | Convention::None => None,
        };
        let step = context.switch;
        if convention == Convention::Slide
            && let Some([wx, wy]) = before.and_then(|latest| wall_of(latest, context.output, now))
            && !context.showing
        {
            // A window an earlier switch hid is still on the wall: it goes on from its
            // group's place there, the new step further, as the built-in wall moves it.
            context.switch = [wx + step[0], wy + step[1]];
        }
        let shifted = view.map(|[x, y]| {
            [
                Taken {
                    value: x.value - step[0],
                    ..x
                },
                Taken {
                    value: y.value - step[1],
                    ..y
                },
            ]
        });
        context.view_from = shifted.map(|[x, y]| [x.value, y.value]);
        let taken = |channel: Channel, precision| match (convention, channel) {
            (Convention::Slide, Channel::User(key @ (1 | 2))) if precision == Precision::Px => {
                shifted.map(|view| view[key as usize - 1])
            }
            (Convention::Crossfade, Channel::User(_)) => None,
            _ => match &interrupted {
                // The default crossfade or slide holds the look still where nothing went on
                // under it: as after the built-in's, which is no transition, it starts afresh.
                Interrupted::Run(run) if places(run) && matches!(channel, Channel::Look(_)) => run
                    .taken(channel, precision, now)
                    .filter(|taken| taken.velocity != 0.0),
                Interrupted::Run(run) => run.taken(channel, precision, now),
                Interrupted::Look(going_on) => going_on.taken(channel, precision),
                Interrupted::Nothing => None,
            },
        };
        let squeezed_into = going_on.as_ref().and_then(|going_on| going_on.into);
        let cpu = Rc::clone(&self.cpu);
        let spent_from = cpu.taken();
        let started = Run::start(
            Rc::clone(&effect),
            &context,
            &self.config,
            taken,
            squeezed_into,
            now,
            self.solver.get_mut(),
        );
        self.share
            .get_mut()
            .charge(&effect, cpu.taken().saturating_sub(spent_from));
        started.map_err(|error| {
            tracing::debug!(%error, effect = effect.id, "a declared effect did not start: at once");
            Instead::AtOnce
        })
    }

    /// Where the view of the slide under way on the output at `output` is at `now`, across
    /// and down: the view channels of a window's run of the default slide that started
    /// before now and has not landed (all of a switch's windows move on one view).
    fn output_view(&self, output: Rect<f64, GlobalLogical>, now: MonoTime) -> Option<[Taken; 2]> {
        let latest = self
            .placed
            .values()
            .filter_map(|transition| match &transition.steps.back()?.motion {
                Motion::Declared(run) if slides_on(run, output, now) => Some(run),
                _ => None,
            })
            .max_by_key(|run| run.started())?;
        let view = |key| latest.taken(Channel::User(key), Precision::Px, now);
        Some([view(1)?, view(2)?])
    }

    /// The windows an earlier switch's default slide on the output at `output` hid that are
    /// still on its wall at `now` (their slides have not landed): a switch that slides on
    /// takes them along, as the built-in wall takes its windows (`Fx::start_declared`).
    pub(crate) fn declared_slides_left(
        &mut self,
        output: Rect<f64, GlobalLogical>,
        now: MonoTime,
    ) -> Vec<WindowId> {
        let now = self.change(now);
        self.placed
            .iter()
            .filter(|((_, place), transition)| {
                *place == Place::Slide
                    && transition
                        .steps
                        .back()
                        .is_some_and(|step| wall_of(step, output, now).is_some())
            })
            .map(|(&(id, _), _)| id)
            .collect()
    }

    /// Advances the simulation to `now` for a change, and gives the simulation's time the
    /// change takes effect at.
    fn change(&mut self, now: MonoTime) -> MonoTime {
        self.advance(now);
        self.sim.now().unwrap_or(now)
    }

    /// Advances the simulation to `to`: the wobbly meshes step there, or everything jumps
    /// to its end. The steps of transitions are kept a while past their ends (or the
    /// changes after them), and the wobbly meshes past their rest, for the outputs whose
    /// frames sample before the simulation's time.
    fn advance(&mut self, to: MonoTime) {
        match self.sim.advance(to) {
            SimAdvance::Stay => return,
            SimAdvance::Step { to, .. } => {
                self.meshes.step(to, self.cpu.as_ref());
                let kept = |end: Option<MonoTime>| {
                    end.and_then(|end| end.checked_add(MAX_SIM_ADVANCE))
                        .is_none_or(|kept| to < kept)
                };
                self.transitions.retain(|_, t| t.keep_visible(to));
                self.placed.retain(|_, t| t.keep_visible(to));
                let (transitions, placed) = (&self.transitions, &self.placed);
                self.crossfades.keep_declared(|id| {
                    transitions.contains_key(&id) || placed.contains_key(&(id, Place::Crossfade))
                });
                self.fades.retain(|_, f| kept(f.end));
                self.levels
                    .retain(|&(_, level), l| kept(l.end) || l.value.target() != level.rest());
                self.slides.step(to);
                self.crossfades.step(to);
                self.end_ghosts_over(to);
            }
            SimAdvance::Jump { to } => {
                #[cfg(all(test, feature = "gpu-tests"))]
                {
                    self.jumps += 1;
                }
                self.meshes.jump(to, self.cpu.as_ref());
                self.transitions.clear();
                self.placed.clear();
                self.slides.jump();
                self.end_images();
                self.fades.clear();
                for level in self.levels.values_mut() {
                    *level = Level::at(level.value.target(), to);
                }
                if let Startup::Running(_) = self.startup {
                    self.startup = Startup::Done;
                }
            }
        }
        // A mesh is kept while a frame may still see it in motion: every frame samples at
        // or after `MAX_SIM_ADVANCE` before the simulation's time (CP-M4-2's K2-2).
        let earliest = self.sim.now().map(|now| {
            MonoTime::from_since_origin(now.since_origin().saturating_sub(MAX_SIM_ADVANCE))
        });
        self.meshes.drop_rested(earliest);
    }
}

/// The built-in look of the channels' values (the tests hold a declared effect that mirrors
/// a built-in one to it).
#[cfg(test)]
pub(crate) fn look_of_channels(
    scale: f64,
    alpha: f64,
    squeeze: f64,
    zap: f64,
    rest: Rect<f64, GlobalLogical>,
    into: Option<Rect<f64, GlobalLogical>>,
) -> VisualState {
    Look::of_channels(|channel| match channel {
        LookChannel::Scale => scale,
        LookChannel::Alpha => alpha,
        LookChannel::Squeeze => squeeze,
        LookChannel::Zap => zap,
    })
    .visual(rest, into)
}

/// What runs instead of a declared effect that does not start.
enum Instead {
    /// What the rules chose without it.
    Otherwise,
    /// Nothing: the change shows at once.
    AtOnce,
}

/// The default package's conventions a start of its effect follows (m7-stage4-freeze 1.2's
/// notes; the built-in walls and crossfades stay Rust's): a slide's view (its user values 1
/// and 2, px) goes on from the view of the slide under way on its output, moved by the new
/// switch's step, as the built-in wall's does (J-6222); a crossfade's progress (its user
/// value 3) starts again from where the window is drawn, as the built-in's does (J-6207).
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum Convention {
    Slide,
    Crossfade,
    None,
}

impl Convention {
    fn of(effect: &DeclaredEffect, context: &declared::StartContext) -> Self {
        match (effect.stands_for, context.kind) {
            (Some(EffectKind::Slide), declared::Kind::GroupSwitch) => Self::Slide,
            (Some(EffectKind::Crossfade), declared::Kind::State) => Self::Crossfade,
            _ => Self::None,
        }
    }

    /// What its effect places the window by beside its transition.
    fn place(self) -> Option<Place> {
        match self {
            Self::Slide => Some(Place::Slide),
            Self::Crossfade => Some(Place::Crossfade),
            Self::None => None,
        }
    }
}

impl Place {
    /// What `run` places its window by: the default package's crossfade of a size state or
    /// slide of a group switch, which the built-ins keep beside the window's transition.
    fn of(run: &Run) -> Option<Self> {
        match (run.effect().stands_for, run.kind()) {
            (Some(EffectKind::Crossfade), declared::Kind::State) => Some(Self::Crossfade),
            (Some(EffectKind::Slide), declared::Kind::GroupSwitch) => Some(Self::Slide),
            _ => None,
        }
    }
}

/// Whether `run` is the default package's crossfade or slide (see [`Place::of`]).
fn places(run: &Run) -> bool {
    Place::of(run).is_some()
}

/// Whether `run` is the default package's slide of a group switch on the output at `output`
/// that started before `now` and has not landed.
fn slides_on(run: &Run, output: Rect<f64, GlobalLogical>, now: MonoTime) -> bool {
    run.effect().stands_for == Some(EffectKind::Slide)
        && run.kind() == declared::Kind::GroupSwitch
        && run.output() == output
        && run.started() < now
        && !run.is_done(now)
}

/// Where the group of a window that `step` hid by the default package's slide on the output
/// at `output` lies on the wall, from the group shown last (`SWITCH_DX`, `SWITCH_DY` it hid
/// by), while that slide has not landed at `now`.
fn wall_of(step: &Step, output: Rect<f64, GlobalLogical>, now: MonoTime) -> Option<[f64; 2]> {
    match &step.motion {
        Motion::Declared(run) if !run.showing() && slides_on(run, output, now) => {
            Some(run.switch())
        }
        _ => None,
    }
}

/// What a declared effect interrupts.
enum Interrupted<'a> {
    Run(&'a Run),
    Look(&'a GoingOn),
    Nothing,
}

/// A transition spec's timing, as a declared effect's start reads it.
fn timing_of(spec: &TransitionSpec) -> Timing {
    Timing {
        duration: spec.duration,
        curve: spec.curve.clone(),
        zoom_from: match spec.params {
            Some(EffectParams::Zoom { from_scale }) => Some(from_scale),
            _ => None,
        },
        slide_gap: match spec.params {
            Some(EffectParams::Slide { gap_px }) => Some(f64::from(gap_px)),
            _ => None,
        },
    }
}

/// The mesh `wobbly` draws its window on at `target`, the window's frame resting at `rest`:
/// carried from the rectangle the springs pull to onto `rest` (a place fx was not told of: a
/// resize by the pointer, an output gone). `None` if the mesh rests there.
fn wobbling_mesh(
    wobbly: &dyn MeshSimulation,
    rest: Rect<f64, GlobalLogical>,
    target: MonoTime,
) -> Option<WobblyMesh> {
    (!wobbly.rests_at(target)).then(|| wobbly.sample(target).carried(wobbly.rect(), rest))
}

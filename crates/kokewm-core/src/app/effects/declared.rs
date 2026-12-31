// SPDX-License-Identifier: GPL-3.0-or-later
//! The policy's declared effects in the app (m7-plan 4.4, E2): the contract's declarations in
//! fx's terms ([`compile`]), the set fx may run kept as the policy's current declarations
//! ([`State::follow_declared_effects`] hands it E5's set as it changes),
//! kokeWM's revisions of them ([`Revisions`]), config.toml's values the declarations name
//! ([`config_table`]), the start context a change gathers ([`State::with_start_context`]),
//! and the CPU watch's clock, reset and status.
//!
//! Until E4 declares the default package, a transition that names no declared effect (or one
//! fx does not have) takes kokeWM's built-in effects as before.

use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;
use std::time::Duration;

use koke_policy::contract::ui::UiInputComponent;
use koke_policy::contract::{
    Command, DeclareEffect, EffectAtom, EffectBody, EffectChannel, EffectId,
    EffectKind as ContractKind, EffectLook, EffectMotion, EffectOutput, EffectPrecision,
    EffectSymbol, FrameSymbol as ContractFrame, FromPolicy, IrProgram, IrSymbol,
};
use koke_policy::wire::Encoder;
use koke_ui::Animation;
use koke_ui::animate::Precision;
use sha2::{Digest as _, Sha256};

use super::animations::curve as easing_curve;
use crate::app::State;
use crate::app::declared_copy::tier::DefaultCondition;
use crate::app::policy::declarations::effects::{ProgramCheck, ProgramRefusal};
use crate::app::ui::convert;
use crate::app::ui::ui_clock::{CpuTime, ThreadCpu};
use crate::config::{AnimationsConfig, Config, Timing, WindowAnimation};
use koke_ipc::reply;

use crate::fx::ShaderSecond;
use crate::fx::cpu_watch::{Declaration, Stop, WindowStatus};
use crate::fx::declared::{
    Atom, BindingParts, CaseParts, Channel, ConfigTable, DeclaredEffect, DeclaredError,
    EffectParts, Facts, FrameSymbol, Kind, LookChannel, Motion, Origin, Output, ProgramParts,
    SegmentParts, ShaderParts, Source, StartContext, StartSymbol, ValueParts, settles,
};
use crate::fx::{CpuMeter, EffectKind, Fx, TransitionChoice, Trigger};
use crate::wm::WindowId;
use crate::wm::ops::WindowMode;

/// Declaration `id`'s `body` of `revision` in fx's terms, its programs checked by koke-ir (E5
/// may refuse a declaration by its ID with the error).
pub(crate) fn compile(
    id: EffectId,
    revision: u64,
    body: &EffectBody,
) -> Result<DeclaredEffect, DeclaredError> {
    let cases = body
        .cases
        .iter()
        .enumerate()
        .map(|(at, case)| {
            let at = u32::try_from(at).unwrap_or(u32::MAX);
            Ok(CaseParts {
                mask: case.mask,
                start: program(&case.start, at)?,
                values: case
                    .values
                    .iter()
                    .map(|v| ValueParts {
                        channel: channel(v.channel),
                        precision: precision(v.precision),
                        from: v.from as usize,
                        to: v.to as usize,
                        velocity: v.velocity.map(|p| p as usize),
                        motion: motion(&v.motion),
                    })
                    .collect(),
                frame: program(&case.frame, at)?,
                outputs: case.outputs.iter().map(|o| output(*o)).collect(),
            })
        })
        .collect::<Result<_, DeclaredError>>()?;
    let parts = EffectParts {
        kinds: body.kinds.iter().map(|k| kind(*k)).collect(),
        atoms: body.atoms.iter().map(|a| atom(*a)).collect(),
        cases,
        reach: f64::from(body.reach),
        fallback: body.fallback.map(|f| f.0),
        // koke-policy refuses an effect's binding of the angle (`InvalidUi::Angle`).
        bindings: body
            .bindings
            .iter()
            .filter(|b| b.component != UiInputComponent::Angle)
            .map(|b| BindingParts {
                channel: channel(b.channel),
                source: convert::source(b.source),
                component: convert::component(b.component),
                stages: b.stages.iter().map(convert::stage).collect(),
            })
            .collect(),
        shader: body.shader.as_ref().and_then(shader_parts),
    };
    DeclaredEffect::compile(id.0, revision, parts)
}

/// An effect's shader in fx's terms (koke-policy checked its key's length first; one of
/// another length draws the built-in paths).
fn shader_parts(shader: &koke_policy::contract::EffectShader) -> Option<ShaderParts> {
    Some(ShaderParts {
        key: shader.key.as_slice().try_into().ok()?,
        params: shader.params.clone(),
        second: shader.second.map(|second| match second {
            koke_policy::contract::EffectSecond::Old => ShaderSecond::Old,
            koke_policy::contract::EffectSecond::Backdrop => ShaderSecond::Backdrop,
        }),
    })
}

/// Case `case`'s program `p`; a simulation's symbol among its inputs (koke-policy refuses it
/// in an effect first) is a place of another kind.
fn program(p: &IrProgram, case: u32) -> Result<ProgramParts, DeclaredError> {
    let inputs = p
        .inputs
        .iter()
        .map(|symbol| {
            source(symbol).ok_or_else(|| DeclaredError::Place {
                case,
                what: format!("an effect reads the simulation's {symbol:?}"),
            })
        })
        .collect::<Result<_, _>>()?;
    Ok(ProgramParts {
        code: p.code.clone(),
        inputs,
    })
}

fn source(symbol: &IrSymbol) -> Option<Source> {
    Some(match symbol {
        IrSymbol::Start(s) => Source::Start(start_symbol(*s)),
        IrSymbol::Frame(f) => Source::Frame(match f {
            ContractFrame::Time => FrameSymbol::Time,
            ContractFrame::DragX => FrameSymbol::DragX,
            ContractFrame::DragY => FrameSymbol::DragY,
            ContractFrame::DragVelocityX => FrameSymbol::DragVelocityX,
            ContractFrame::DragVelocityY => FrameSymbol::DragVelocityY,
        }),
        IrSymbol::Driven(i) => Source::Driven(*i as usize),
        IrSymbol::Config(path) => Source::Config(path.clone()),
        IrSymbol::StartOutput(i) => Source::StartOutput(*i as usize),
        IrSymbol::Simulation(_) | IrSymbol::Overview(_) | IrSymbol::OverviewValue(_) => {
            return None;
        }
    })
}

fn start_symbol(s: EffectSymbol) -> StartSymbol {
    use EffectSymbol as E;
    use StartSymbol as S;
    match s {
        E::RestLeft => S::RestLeft,
        E::RestTop => S::RestTop,
        E::RestRight => S::RestRight,
        E::RestBottom => S::RestBottom,
        E::OutputLeft => S::OutputLeft,
        E::OutputTop => S::OutputTop,
        E::OutputRight => S::OutputRight,
        E::OutputBottom => S::OutputBottom,
        E::OriginX => S::OriginX,
        E::OriginY => S::OriginY,
        E::OriginVelocityX => S::OriginVelocityX,
        E::OriginVelocityY => S::OriginVelocityY,
        E::PointerX => S::PointerX,
        E::PointerY => S::PointerY,
        E::TargetLeft => S::TargetLeft,
        E::TargetTop => S::TargetTop,
        E::TargetRight => S::TargetRight,
        E::TargetBottom => S::TargetBottom,
        E::SwitchDx => S::SwitchDx,
        E::SwitchDy => S::SwitchDy,
        E::Scale => S::Scale,
        E::Showing => S::Showing,
        E::Duration => S::Duration,
        E::ZoomFrom => S::ZoomFrom,
        E::SlideGap => S::SlideGap,
        E::OldLeft => S::OldLeft,
        E::OldTop => S::OldTop,
        E::OldRight => S::OldRight,
        E::OldBottom => S::OldBottom,
    }
}

fn kind(k: ContractKind) -> Kind {
    match k {
        ContractKind::Open => Kind::Open,
        ContractKind::Close => Kind::Close,
        ContractKind::Minimize => Kind::Minimize,
        ContractKind::Restore => Kind::Restore,
        ContractKind::State => Kind::State,
        ContractKind::GroupSwitch => Kind::GroupSwitch,
        ContractKind::Move => Kind::Move,
    }
}

fn atom(a: EffectAtom) -> Atom {
    match a {
        EffectAtom::HasTarget => Atom::HasTarget,
        EffectAtom::Maximized => Atom::Maximized,
        EffectAtom::Fullscreen => Atom::Fullscreen,
        EffectAtom::Dialog => Atom::Dialog,
    }
}

fn output(o: EffectOutput) -> Output {
    match o {
        EffectOutput::DrawnLeft => Output::DrawnLeft,
        EffectOutput::DrawnTop => Output::DrawnTop,
        EffectOutput::DrawnRight => Output::DrawnRight,
        EffectOutput::DrawnBottom => Output::DrawnBottom,
        EffectOutput::Alpha => Output::Alpha,
        EffectOutput::Rotation => Output::Rotation,
        EffectOutput::Squeeze => Output::Squeeze,
        EffectOutput::Crossfade => Output::Crossfade,
        EffectOutput::ShaderParam => Output::ShaderParam,
    }
}

fn channel(c: EffectChannel) -> Channel {
    match c {
        EffectChannel::Look(look) => Channel::Look(match look {
            EffectLook::Scale => LookChannel::Scale,
            EffectLook::Alpha => LookChannel::Alpha,
            EffectLook::Squeeze => LookChannel::Squeeze,
            EffectLook::Zap => LookChannel::Zap,
        }),
        EffectChannel::User(key) => Channel::User(key),
    }
}

fn precision(p: EffectPrecision) -> Precision {
    match p {
        EffectPrecision::Px => Precision::Px,
        EffectPrecision::Fraction => Precision::Fraction,
        EffectPrecision::Degrees => Precision::Degrees,
        EffectPrecision::Scale => Precision::Scale,
    }
}

fn motion(m: &EffectMotion) -> Motion {
    match m {
        EffectMotion::Animation(a) => Motion::Animation(convert::animation(a)),
        EffectMotion::FromConfig(path) => Motion::FromConfig(path.clone()),
        EffectMotion::FromTrigger(a) => Motion::FromTrigger(convert::animation(a)),
        EffectMotion::Segments(segments) => Motion::Segments(
            segments
                .iter()
                .map(|s| SegmentParts {
                    delay: Duration::from_millis(u64::from(s.delay_ms)),
                    duration: Duration::from_millis(u64::from(s.duration_ms)),
                    to: s.to as usize,
                    curve: s
                        .curve
                        .as_ref()
                        .map_or(koke_anim::Curve::Linear, convert::curve),
                })
                .collect(),
        ),
    }
}

/// config.toml's values a declaration may name (koke-policy's `config_symbols`), from
/// `config`: numbers, bools (1 or 0) and animations ("none": at once).
pub(crate) fn config_table(config: &Config) -> ConfigTable {
    let mut table = ConfigTable::default();
    let AnimationsConfig {
        open,
        close,
        minimize,
        group_switch,
        ..
    } = &config.animations;
    for (name, animation) in [
        ("open", open),
        ("close", close),
        ("minimize", minimize),
        ("group_switch", group_switch),
    ] {
        let path = format!("animations.{name}");
        let timing = animation.map(|WindowAnimation { timing, .. }| timing);
        table.set_number(
            &format!("{path}.duration_ms"),
            timing.map_or(0.0, |t| t.duration.as_millis() as f64),
        );
        table.set_animation(&path, timing.map_or(Animation::None, timed));
    }
    let wobbly = &config.effects.wobbly;
    table.set_number(
        "effects.wobbly.enabled",
        f64::from(u8::from(wobbly.enabled)),
    );
    table.set_number("effects.wobbly.friction", wobbly.friction);
    table.set_number("effects.wobbly.spring_k", wobbly.spring_k);
    let cube = &config.effects.cube;
    table.set_number("effects.cube.zoom", cube.zoom);
    table.set_number("effects.cube.light", f64::from(u8::from(cube.light)));
    table.set_animation("effects.cube.opening", timed(cube.opening));
    table.set_number(
        "effects.cube.opening.duration_ms",
        cube.opening.duration.as_millis() as f64,
    );
    table.set_number("effects.cube.speed_spin_horiz", cube.speed_spin_horiz);
    table.set_number("effects.cube.speed_spin_vert", cube.speed_spin_vert);
    table.set_number("effects.cube.speed_zoom", cube.speed_zoom);
    table
}

fn timed(timing: Timing) -> Animation {
    Animation::Timed {
        duration_ms: u32::try_from(timing.duration.as_millis()).unwrap_or(u32::MAX),
        curve: Some(easing_curve(timing.curve)),
    }
}

/// The check of a declaration's programs as fx compiles them (koke-ir's types, slots and
/// weighted cost: [`compile`]): the policy's batches, those held while it is handed over and
/// the copy's tiers take only what fx runs (CX5-2; a refusal keeps the id's declaration before).
#[derive(Copy, Clone, Debug, Default)]
pub(crate) struct FxCompiles;

impl ProgramCheck for FxCompiles {
    fn check(&self, declare: &DeclareEffect) -> Result<(), ProgramRefusal> {
        let body = declare.body.as_ref().ok_or("no body")?;
        compile(declare.id, 1, body)
            .map(drop)
            .map_err(|error| error.to_string().into())
    }
}

/// The condition of the copy's default tier past the mark and the snapshot (m7-plan 4.8):
/// fx takes the effect (koke-ir checks its programs) and each of its cases comes to rest with
/// config.toml's values as they were when the copy was opened (`fx::declared::settles`).
pub(crate) struct FxSettles {
    config: ConfigTable,
}

impl FxSettles {
    /// The condition, the effects reading `config`.
    pub(crate) fn new(config: ConfigTable) -> Self {
        Self { config }
    }
}

impl DefaultCondition for FxSettles {
    fn effect(&self, effect: &DeclareEffect) -> Result<(), String> {
        let body = effect.body.as_ref().ok_or("no body")?;
        let compiled = compile(effect.id, 1, body).map_err(|error| error.to_string())?;
        settles(&Rc::new(compiled), &self.config).map_err(|unsettled| unsettled.to_string())
    }
}

/// The main thread's CPU clock as the CPU watch reads it.
#[derive(Debug)]
pub(crate) struct ThreadMeter;

impl CpuMeter for ThreadMeter {
    fn taken(&self) -> Duration {
        ThreadCpu.taken()
    }
}

/// fx for a running kokeWM: its declared effects measured on the main thread's CPU clock.
pub(crate) fn metered_fx<G>() -> Fx<G> {
    let mut fx = Fx::new();
    fx.set_cpu_meter(Rc::new(ThreadMeter));
    fx
}

/// kokeWM's revisions of the policy's declared effects (the wire carries none: J-5633), by
/// their IDs: an ID's first body is its revision 1, and a body other than the ID's last one
/// its next revision, after a forget too. The same body again is the same revision: the CPU
/// watch keeps a stopped one stopped (m7-plan 4.11). Each ID keeps a digest of its last body,
/// not the body; past [`REVISIONS_CAP`] IDs the ones seen longest ago that nothing keeps are
/// forgotten ([`Self::prune`]; CX5-1), and such an ID declared again starts at 1.
#[derive(Debug, Default)]
pub(crate) struct Revisions {
    ids: BTreeMap<u32, Revision>,
    /// The generation of the policy's declarations fx last took the set of (0: kokeWM's
    /// first, empty one), and which set it was (`State::transition_set_key`).
    followed: (u64, usize),
    /// How many sets were handed over ([`Self::begin`]).
    sets: u64,
}

#[derive(Debug)]
struct Revision {
    count: u64,
    /// The digest of its last body (`None`: one that could not be encoded, never the same).
    digest: Option<[u8; 32]>,
    /// fx could not take it (warned once).
    refused: bool,
    /// The built-in fx's effect of this revision stands for, as it was last given to fx
    /// (CX5-5: a mark changed on the same body reaches fx without a new revision).
    given: Option<EffectKind>,
    /// The latest set it was in ([`Revisions::sets`]).
    seen: u64,
}

impl Revisions {
    /// The revision of `id`'s `body`, and whether fx refused it before.
    fn of(&mut self, id: EffectId, body: &EffectBody) -> (u64, bool) {
        let digest = digest(body);
        let seen = self.sets;
        let revision = self.ids.entry(id.0).or_insert(Revision {
            count: 0,
            digest: None,
            refused: false,
            given: None,
            seen,
        });
        revision.seen = seen;
        if revision.count == 0 || digest.is_none() || revision.digest != digest {
            revision.count += 1;
            revision.digest = digest;
            revision.refused = false;
            revision.given = None;
        }
        (revision.count, revision.refused)
    }

    /// Whether fx's effect `id` of `revision` stands for `stands_for` as it was given.
    fn given(&self, id: EffectId, revision: u64, stands_for: Option<EffectKind>) -> bool {
        self.ids
            .get(&id.0)
            .is_some_and(|r| r.count == revision && r.given == stands_for)
    }

    /// fx was given `id`'s latest revision standing for `stands_for`.
    fn give(&mut self, id: EffectId, stands_for: Option<EffectKind>) {
        if let Some(revision) = self.ids.get_mut(&id.0) {
            revision.given = stands_for;
        }
    }

    /// Whether the declarations' `generation` and the set the choice reads (`set`: the
    /// policy's or the copy's default tier's) are not the ones fx took last (they are from
    /// now on).
    fn follows(&mut self, generation: u64, set: usize) -> bool {
        std::mem::replace(&mut self.followed, (generation, set)) != (generation, set)
    }

    /// fx refused `id`'s latest revision.
    fn refuse(&mut self, id: EffectId) {
        if let Some(revision) = self.ids.get_mut(&id.0) {
            revision.refused = true;
        }
    }

    /// A set of the policy's declarations is handed over: the ids [`Self::of`] sees from now
    /// on are its.
    fn begin(&mut self) {
        self.sets += 1;
    }

    /// Past [`REVISIONS_CAP`] ids, forgets the ids seen longest ago that `keep` does not keep,
    /// until the cap holds or only kept ones are left.
    fn prune(&mut self, keep: impl Fn(u32) -> bool) {
        let over = self.ids.len().saturating_sub(REVISIONS_CAP);
        if over == 0 {
            return;
        }
        let mut oldest: Vec<(u64, u32)> = self
            .ids
            .iter()
            .filter(|&(&id, _)| !keep(id))
            .map(|(&id, revision)| (revision.seen, id))
            .collect();
        oldest.sort_unstable();
        for (_, id) in oldest.into_iter().take(over) {
            self.ids.remove(&id);
        }
    }

    #[cfg(test)]
    fn len(&self) -> usize {
        self.ids.len()
    }

    #[cfg(test)]
    fn contains(&self, id: u32) -> bool {
        self.ids.contains_key(&id)
    }
}

/// How many ids' revisions kokeWM remembers at most, past those it must keep (CX5-1): far more
/// than a policy's set ([`koke_policy::limits::MAX_EFFECTS`]) and its default tier hold.
const REVISIONS_CAP: usize = 1024;

/// The digest of `body` as the wire frames it (`None`: it does not frame).
fn digest(body: &EffectBody) -> Option<[u8; 32]> {
    let declare = DeclareEffect {
        id: EffectId(0),
        body: Some(body.clone()),
        default_package: false,
        stands_for: None,
    };
    let frame = Encoder::default()
        .encode(FromPolicy::Commands(vec![Command::DeclareEffect(
            Box::new(declare),
        )]))
        .ok()?;
    Some(Sha256::digest(&frame).into())
}

/// The declared effect kind of a change of `trigger` toward shown or hidden.
fn kind_of(trigger: Trigger, showing: bool) -> Kind {
    match (trigger, showing) {
        (Trigger::Open, _) => Kind::Open,
        (Trigger::Close, _) => Kind::Close,
        (Trigger::Minimize, false) => Kind::Minimize,
        (Trigger::Minimize, true) => Kind::Restore,
        (Trigger::State | Trigger::Snap, _) => Kind::State,
        (Trigger::GroupSwitch, _) => Kind::GroupSwitch,
    }
}

impl State {
    /// The policy's current declared effects are `current` (each ID with its body; E5's
    /// set): kokeWM counts their revisions ([`Revisions`]), fx compiles the new ones and
    /// forgets the IDs gone. A declaration fx cannot take is warned of once a revision and
    /// runs as if not declared.
    pub(crate) fn declared_effects_changed<'a>(
        &mut self,
        current: impl IntoIterator<Item = &'a DeclareEffect>,
    ) {
        let mut kept = BTreeSet::new();
        self.declared_revisions.begin();
        for declare in current {
            let (id, Some(body)) = (declare.id, declare.body.as_ref()) else {
                continue;
            };
            kept.insert(id.0);
            let (revision, refused) = self.declared_revisions.of(id, body);
            let stands_for = declare
                .stands_for
                .filter(|_| declare.default_package)
                .and_then(super::stand_in::built_in);
            let held = self.fx.declared_revision(id.0) == Some(revision)
                && self.declared_revisions.given(id, revision, stands_for);
            if refused || held {
                continue;
            }
            match compile(id, revision, body) {
                Ok(effect) => {
                    self.fx.declare_effect(match stands_for {
                        Some(built_in) => effect.standing_for(built_in),
                        None => effect,
                    });
                    self.declared_revisions.give(id, stands_for);
                }
                Err(error) => {
                    tracing::warn!(
                        id = id.0,
                        revision,
                        %error,
                        "a declared effect kokeWM cannot run: transitions that name it take \
                         their own effect"
                    );
                    self.declared_revisions.refuse(id);
                    self.fx.forget_effect(id.0);
                }
            }
        }
        for id in self.fx.declared_ids() {
            if !kept.contains(&id) {
                self.fx.forget_effect(id);
            }
        }
        // The default tier's ids are fx's again once no host speaks; a stopped or watched
        // declaration keeps its revision so that the same body stays stopped (J-6179).
        let default_tier: BTreeSet<u32> = self
            .policy
            .declared_copy
            .as_ref()
            .and_then(|copy| copy.default_tier())
            .map(|tier| tier.effects.iter().map(|e| e.id.0).collect())
            .unwrap_or_default();
        let watched: BTreeSet<u32> = self
            .fx
            .cpu_watch()
            .stops()
            .iter()
            .map(|stop| stop.declaration.id)
            .chain(
                self.fx
                    .cpu_watch()
                    .windows()
                    .iter()
                    .map(|window| window.declaration.id),
            )
            .collect();
        self.declared_revisions
            .prune(|id| kept.contains(&id) || default_tier.contains(&id) || watched.contains(&id));
    }

    /// fx takes the effects a transition is chosen with (E5's set, or the copy's default
    /// tier's while no host speaks: `State::transition_declarations`) if they changed since
    /// it took them last: after a batch, a hand-over or hand-back, a give-up, the copy read
    /// at the start, and each loop the policy's work runs in. The switcher's default keys
    /// follow the source of the effects first (the emergency path's Alt+Tab is the policy's).
    pub(crate) fn follow_declared_effects(&mut self) {
        self.follow_switcher_keys();
        let generation = self.policy.declarations().generation();
        let key = self.transition_set_key();
        if !self.declared_revisions.follows(generation, key) {
            return;
        }
        let set = self.transition_declarations().1.clone();
        self.declared_effects_changed(set.iter());
    }

    /// The declared effects among `effect` and its fallback whose user shader cannot draw now
    /// (A11, decided once at the start): not ready, no pipeline built in this generation,
    /// refused, quarantined, sent back by the user watch, or its trial would not let it draw.
    /// fx starts the fallback instead, or the change at once; an effect that names no shader
    /// (the default package's) is never among them.
    pub(crate) fn shaders_off(&self, effect: u32) -> BTreeSet<u32> {
        (self.fx.start_shaders(effect).into_iter())
            .filter(|&(id, key)| !self.user_shader_draws_now(id, key))
            .map(|(id, _)| id)
            .collect()
    }

    /// `choice` for window `id`'s change of `trigger` toward shown or hidden: a declared
    /// effect fx has for the change, with what it starts from (the user shaders among its and
    /// its fallback's that cannot draw now among it: [`Self::shaders_off`]); one fx does not
    /// have, what the rules chose without it.
    pub(crate) fn with_start_context(
        &self,
        id: WindowId,
        trigger: Trigger,
        showing: bool,
        choice: TransitionChoice,
    ) -> TransitionChoice {
        self.with_kind_context(id, kind_of(trigger, showing), showing, choice)
    }

    /// [`Self::with_start_context`] for a change of the declared effect kind `kind` (a
    /// move's continuing effect is of kind MOVE, toward shown: `app::effects::simulations`).
    pub(crate) fn with_kind_context(
        &self,
        id: WindowId,
        kind: Kind,
        showing: bool,
        choice: TransitionChoice,
    ) -> TransitionChoice {
        let TransitionChoice::Declared(mut declared) = choice else {
            return choice;
        };
        let Some(rest) = self.windows.rect(id) else {
            return *declared.otherwise;
        };
        if !self.fx.runs_declared(declared.effect, kind) {
            return *declared.otherwise;
        }
        let frame = self
            .windows
            .output_of(id)
            .and_then(|output| self.output_frame(output));
        let (output, scale) = frame.map_or((rest, 1.0), |frame| {
            (frame.logical_rect().to_f64(), frame.scale().as_f64())
        });
        let mode = self.windows.mode(id);
        let mut context = StartContext::new(kind, showing, rest, output);
        context.scale = scale;
        context.pointer = self.pointer_location();
        context.target_hint = declared
            .timing
            .as_ref()
            .and_then(|spec| spec.squeeze_target())
            .or_else(|| self.taskbar_target(id));
        if kind == Kind::Open {
            context.origin = self.launch_origin(id).map(|launch| Origin {
                at: launch.at,
                velocity: launch.velocity,
            });
        }
        context.facts = Facts {
            maximized: mode == Some(WindowMode::Maximized),
            fullscreen: mode == Some(WindowMode::Fullscreen),
            dialog: self.windows.parent(id).is_some(),
        };
        context.shaders_off = self.shaders_off(declared.effect);
        declared.context = Some(Box::new(context));
        TransitionChoice::Declared(declared)
    }

    /// [`Self::with_start_context`] for window `id` of a group switch toward shown or
    /// hidden, the step Rust's wall gives (`fx::slide_step`: cells times the output's size
    /// and the gap) its `SWITCH_DX` and `SWITCH_DY`.
    pub(crate) fn with_switch_context(
        &self,
        id: WindowId,
        showing: bool,
        choice: TransitionChoice,
        step: [f64; 2],
    ) -> TransitionChoice {
        let mut choice = self.with_start_context(id, Trigger::GroupSwitch, showing, choice);
        if let TransitionChoice::Declared(declared) = &mut choice
            && let Some(context) = declared.context.as_deref_mut()
        {
            context.switch = step;
        }
        choice
    }

    /// config.toml was applied (at the start and on each reload): the declared effects that
    /// start from now on read its values.
    pub(crate) fn declared_config_applied(&mut self) {
        let table = config_table(self.config());
        self.fx.set_config_table(table);
    }

    /// The configuration was read again, or `kokectl effects reset` named no effect: the
    /// declarations the CPU watch stopped come back (fx's effects and simulations, and the
    /// overview modes: `app::overview::modes`).
    pub(crate) fn reset_cpu_watch(&mut self) {
        self.fx.reset_cpu_watch();
        self.reset_overview_watch();
    }

    /// The CPU watch stops nothing from now on, until a test gives it a clock of its own.
    #[cfg(all(test, debug_assertions))]
    pub(crate) fn leave_cpu_watch_out(&mut self) {
        let still: Rc<dyn CpuMeter> = Rc::new(crate::fx::NoCpu);
        self.fx.set_cpu_meter(Rc::clone(&still));
        self.declared_overviews.set_meter(still);
    }

    /// The declarations the CPU watch stopped, as `kokectl effects status` tells them.
    pub(crate) fn cpu_stops(&self) -> Vec<Stop> {
        let mut stops = self.fx.cpu_watch().stops();
        stops.extend(self.overview_cpu_stops());
        stops
    }

    /// The CPU watch's windows that hold frames now.
    pub(crate) fn cpu_windows(&self) -> Vec<WindowStatus> {
        let mut windows = self.fx.cpu_watch().windows();
        windows.extend(self.overview_cpu_windows());
        windows
    }

    /// The built-in effect `declaration` stands for, if it is a default package's effect.
    pub(crate) fn declared_stands_for(
        &self,
        declaration: Declaration,
    ) -> Option<crate::fx::EffectKind> {
        self.fx.stands_for(declaration)
    }
}

/// The stops of the CPU watch, as `kokectl effects status` tells them, each with the built-in
/// effect it stands for (`stands_for`: a default package's effect).
pub(crate) fn stopped_reply(
    stops: &[Stop],
    stands_for: impl Fn(Declaration) -> Option<crate::fx::EffectKind>,
) -> Vec<reply::StoppedDeclaration> {
    stops
        .iter()
        .map(|stop| reply::StoppedDeclaration {
            kind: stop.declaration.kind.name().into(),
            id: stop.declaration.id,
            revision: stop.declaration.revision,
            reason: "cpu".into(),
            median_ns: nanos(stop.median),
            longest_ns: nanos(stop.longest),
            stands_for: stands_for(stop.declaration).map(|built_in| built_in.name().into()),
        })
        .collect()
}

/// The CPU watch's windows, as `kokectl effects status` tells them (pass `cpu`).
pub(crate) fn cpu_windows_reply(windows: &[WindowStatus]) -> Vec<reply::BudgetWindow> {
    windows
        .iter()
        .map(|window| {
            let Declaration { kind, id, revision } = window.declaration;
            reply::BudgetWindow {
                pass: "cpu".into(),
                output: String::new(),
                declaration: format!("{} {id} r{revision}", kind.name()),
                budget_ns: nanos(kind.share()),
                submissions: window.frames as u64,
                over: window.over as u64,
            }
        })
        .collect()
}

fn nanos(d: Duration) -> u64 {
    u64::try_from(d.as_nanos()).unwrap_or(u64::MAX)
}

#[cfg(test)]
pub(crate) mod default_package;
#[cfg(test)]
mod measure;
#[cfg(test)]
mod parity_tests;
#[cfg(test)]
mod tests;

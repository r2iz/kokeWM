// SPDX-License-Identifier: GPL-3.0-or-later
//! Whether a heavy effect may run now (ADR-027 decisions 12 and 13; m4-plan 4.1's
//! `app::effects`, G7, G8): the effects that draw offscreen (snapshots, layers, mips, post-
//! processing) or with a mesh or perspective pipeline, gated by their trial markers
//! (`app::trial`) and by the GPU time budget of the kinds of pass they use (`budget`).
//!
//! An effect that may not run falls back to its default (ADR-027 decision 12's table: an
//! instant transition, a window that moves without wobbling, a mode that does not open).
//! Whoever starts an effect asks [`Effects::admit`] first and reports the submission that
//! used it ([`Effects::used`]); the backends report the submissions' times as they settle
//! ([`State::effects_frame_settled`]), what completed and showed, and the losses.
//!
//! The vocabulary of the effects here ([`Effect`]) is the one the user sees
//! (`kokectl effects`, the trial directory's file names): the heavy ones of ADR-027
//! decision 13.
//!
//! The decorations' backdrop blur (M6; m6-plan 4.3a "ぼかしの落とし") is watched apart, per
//! output, by the budget's [`BlurGuard`]: a frame asks whether its glasses blur
//! ([`State::glass_frame`]), its settled times feed the watch with the others', and
//! `kokectl effects status` reads each output's state and its glasses' counts
//! ([`Effects::blur_status`]). After each output frame the render path hands its scene's
//! glasses and the frame's failure to [`State::aero_frame_done`]: the glasses of the windows
//! that went are forgotten, the counts told, the stale kept blurs of the glasses past the
//! output's blur area followed (`kept`: they blur again in turn, and the output draws again
//! while one can; judgment-log 134), and a failed allocation of the blur's images falls the
//! output's blur back to the tint.
//!
//! The users' shaders (M7, G5; m7-plan 4.7) are gated alike by their original keys: a trial
//! of each ([`Effects::admit_shader`]: its marker `user-<hex>` is written before its first
//! draw with this build; a loss during it quarantines it, and only `kokectl effects reset`
//! brings it back) and the user watch ([`budget::user::UserWatch`]: the frames of an output
//! that overran the user draws' 2 ms send the shaders they drew back to their fallbacks until a
//! reload or a reset).

pub(crate) mod animations;
mod annotate;
mod budget;
pub(crate) mod declared;
mod drag;
mod fisheye;
#[cfg(all(test, feature = "testkit"))]
mod gate_tests;
#[cfg(all(test, feature = "gpu-tests"))]
mod glass_gpu_tests;
mod glass_log;
#[cfg(all(test, feature = "testkit"))]
pub(crate) mod glass_tests;
mod glasses;
#[cfg(all(test, feature = "gpu-tests"))]
mod gpu_tests;
pub(crate) mod kept;
#[cfg(all(test, feature = "gpu-tests"))]
mod mesh_gpu_tests;
mod opacity;
mod post;
pub(crate) mod simulations;
pub(crate) mod stand_in;
mod uses;
mod wrot;
mod zoom;

use std::collections::BTreeSet;
use std::fmt;

use koke_render::ops::GlassId;
use koke_render::{FrameTimes, GlassStats};
use koke_resource::retire::GpuPoint;
use koke_time::MonoTime;

pub(crate) use annotate::Sketches;
// What `kokectl effects status` tells of each output's blur watch (I3).
pub(crate) use budget::blur::FallbackReason;
pub(crate) use budget::blur::{BlurChange, BlurGuard, BlurState};
pub(crate) use budget::user::ShaderKey;
pub(crate) use budget::{
    BudgetMonitor, PassEffects, PassKind, Scope, Submission, Trip, WindowReport,
};
pub(crate) use drag::EffectDrags;
pub(crate) use post::Posts;
pub(crate) use uses::EffectUses;

use self::budget::user::UserWatch;
use self::glass_log::GlassLog;
use self::glasses::WindowGlasses;
use self::kept::KeptGlasses;
use super::State;
use super::cli::LaunchConfig;
use super::frame_times::SettledWork;
use super::overview::End;
use super::trial::{
    Admission, BuildId, BuiltinEffect, ExeStamp, Markers, MarkersOff, TrialKey, TrialPlace,
    TrialState, Trials,
};
use crate::elements::ui::aero::{AeroFrame, BackdropTable, ClientBlur};
use crate::input::OutputId;
use crate::output::render_state::FrameError;
use crate::vk_smithay::OutputScene;
use crate::wm::WindowId;

/// The heavy built-in paths a declared effect of `body` draws with, whose trial markers and
/// budgets it shares (ADR-027 decision 13; m7-plan 4.1): a snapshot is the zap's path, the old
/// and new contents the crossfade's, a squeeze output the squeezimize's mesh. A live window
/// moved, scaled, faded or turned uses none.
pub(crate) fn heavy_paths(body: &koke_policy::contract::EffectBody) -> BTreeSet<Effect> {
    use koke_policy::contract::{EffectInput, EffectOutput};
    let mut paths = BTreeSet::new();
    match body.input {
        EffectInput::Window => {}
        EffectInput::Snapshot => {
            paths.insert(Effect::Zap);
        }
        EffectInput::OldAndNew => {
            paths.insert(Effect::Crossfade);
        }
    }
    let squeezes = body
        .cases
        .iter()
        .any(|case| case.outputs.contains(&EffectOutput::Squeeze));
    if squeezes {
        paths.insert(Effect::Squeezimize);
    }
    paths
}

/// The heavy built-in paths declared effect `declare` draws with: the default package's
/// effect, those of the built-in it stands for as that one draws (a squeezimize's mesh, a
/// crossfade's old and new contents; a zoom, zap, fade or slide of a window's own look none:
/// the default effects all declare a snapshot input and a squeeze output so that they go on
/// from any interrupted look, J-6170, which [`heavy_paths`] would count; J-6203, J-6224);
/// any other's, those of its body.
pub(crate) fn heavy_paths_of(declare: &koke_policy::contract::DeclareEffect) -> BTreeSet<Effect> {
    use koke_policy::contract::Effect as BuiltIn;
    match declare.stands_for.filter(|_| declare.default_package) {
        Some(BuiltIn::Squeezimize) => BTreeSet::from([Effect::Squeezimize]),
        Some(BuiltIn::Crossfade) => BTreeSet::from([Effect::Crossfade]),
        Some(_) => BTreeSet::new(),
        None => declare.body.as_ref().map(heavy_paths).unwrap_or_default(),
    }
}

/// An output's glasses as a frame draws them: the table their blurs are kept in (another, once
/// the scene is replaced, the device rebuilt or the render epoch moved on). Only an output's
/// render state is one (J-7250 as choice (d) settled it); the scene's own glasses are
/// [`SceneGlasses`].
pub(crate) trait OutputGlasses {
    /// The table the output's next frame draws its glasses with.
    fn backdrop_table(&self) -> BackdropTable;
}

/// The glasses an output's scene keeps (koke-render's `Backdrops` of the scene): its own table
/// (of the scene's generation alone), their counts, the stale ones (within those its output's
/// latest frame made and those it keeps a blur of), and forgetting one. A
/// frame reads them
/// through the output's render state alone ([`OutputGlasses`]), which adds its render epoch:
/// a scene is no [`OutputGlasses`], so no path can draw its glasses with a table without the
/// epoch (J-7250 as choice (d) settled it).
pub(crate) trait SceneGlasses {
    /// The table of the scene's generation.
    fn backdrop_table(&self) -> BackdropTable;
    /// How often its glasses were blurred and reused.
    fn glass_stats(&self) -> GlassStats;
    /// The glasses whose kept blur is stale (something below changed since it was blurred, or
    /// none is kept), each with how often it was marked so since its last blur
    /// (judgment-log 134).
    fn stale_glasses(&self) -> Vec<(GlassId, u64)>;
    /// The output's latest frame made the glasses `made` names: the stale marks of the others
    /// whose blur it does not keep go (judgment-log 145).
    fn retain_stale(&mut self, made: &dyn Fn(GlassId) -> bool);
    /// Forgets `glass`'s blur.
    fn forget_glass(&mut self, glass: GlassId);
}

/// An output's render state tells its scene's table at its render epoch (J-5335) and its blur
/// epoch (judgment-log 134, J-10098): the backends
/// draw a frame's glasses with the table of the render state that draws the frame
/// (`Runtime::scene_at`, J-5350), so that no path can pass another output's or a stale one.
impl<S, P> OutputGlasses for crate::output::render_state::OutputRenderState<S, P>
where
    S: SceneGlasses + crate::output::OutputSceneOps,
    P: crate::output::OutputPresenter,
{
    fn backdrop_table(&self) -> BackdropTable {
        self.scene()
            .backdrop_table()
            .at_epochs(self.epoch().get(), self.blur_epoch().get())
    }
}

impl SceneGlasses for OutputScene {
    fn backdrop_table(&self) -> BackdropTable {
        BackdropTable::new(self.backdrops().generation())
    }

    fn glass_stats(&self) -> GlassStats {
        self.backdrops().glass_stats()
    }

    fn stale_glasses(&self) -> Vec<(GlassId, u64)> {
        self.backdrops().stale_glasses()
    }

    fn retain_stale(&mut self, made: &dyn Fn(GlassId) -> bool) {
        self.backdrops_mut().retain_stale(made);
    }

    fn forget_glass(&mut self, glass: GlassId) {
        self.backdrops_mut().forget_glass(glass);
    }
}

/// The heavy effects (ADR-027 decision 13): those the trial markers guard and the budget
/// monitor can send back to their defaults.
#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) enum Effect {
    /// Closing with a snapshot (animate's zap).
    Zap,
    /// Minimizing along a mesh (animate's squeezimize).
    Squeezimize,
    /// Wobbly windows (a mesh, and a layer for a window of several surfaces).
    Wobbly,
    /// The workspace overview (layers and their mips).
    Expo,
    /// grid's crossfade from a snapshot of the old content.
    Crossfade,
    /// The desktop cube (layers in perspective).
    Cube,
    /// The window switcher (mips, and perspective for its 3D look).
    Switcher,
    /// The fisheye post-processing.
    Fisheye,
    /// The screen zoom post-processing (WF's `zoom`, not the opening's zoom).
    ScreenZoom,
}

impl BuiltinEffect for Effect {
    const ALL: &'static [Self] = &[
        Self::Zap,
        Self::Squeezimize,
        Self::Wobbly,
        Self::Expo,
        Self::Crossfade,
        Self::Cube,
        Self::Switcher,
        Self::Fisheye,
        Self::ScreenZoom,
    ];

    fn name(self) -> &'static str {
        match self {
            Self::Zap => "zap",
            Self::Squeezimize => "squeezimize",
            Self::Wobbly => "wobbly",
            Self::Expo => "expo",
            Self::Crossfade => "crossfade",
            Self::Cube => "cube",
            Self::Switcher => "switcher",
            Self::Fisheye => "fisheye",
            Self::ScreenZoom => "screen-zoom",
        }
    }
}

impl fmt::Display for Effect {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

/// What `kokectl effects status` shows of one effect.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) struct EffectStatus {
    pub(crate) effect: Effect,
    pub(crate) trial: TrialState,
    /// The kind of pass whose budget sent it back to its default, if one did.
    pub(crate) reverted: Option<PassKind>,
}

/// What `kokectl effects status` shows of one output's backdrop blur (m6-plan U8 and I3; the
/// agreed shape: one row an output, its watch's state and its glasses' counts).
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) struct BlurStatus {
    pub(crate) output: OutputId,
    /// Blurring, fallen back to the tint (until when, and why), or probing (since when).
    pub(crate) state: BlurState,
    /// The cooling its next fallback would have.
    pub(crate) cooling: std::time::Duration,
    /// Its glasses' blurs computed, kept blurs drawn again, and the batches of the computed
    /// ones, as of the output's latest frame that drew a glass (`None` before one).
    pub(crate) glass: Option<GlassStats>,
    /// Its glasses past its blur area: those that draw their tint alone, and those that draw
    /// the blur it kept (zero before its first frame that made glasses).
    pub(crate) past_area: PastAreaCounts,
    /// Its glasses that its frames let blur where fx draws their windows mapped (zero before
    /// its first frame that made glasses).
    pub(crate) mapped: MappedCounts,
}

/// An output's glasses past its blur area (m6-plan 4.11; judgment-log 131, 134): those that
/// drew their tint alone (their kept blur stale for too long: KEPT_FOR), and apart from them
/// those that drew the blur the output kept of them (J-10057). They are counted where the
/// frame admits its glasses, so a loss of the device does not forget them (unlike the
/// glasses' blurs and reuses).
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct PastAreaCounts {
    /// Those that drew their tint alone in its latest frame that made its glasses.
    pub(crate) latest: u64,
    /// Those in all its frames of the session, each glass once a frame.
    pub(crate) session: u64,
    /// Those that drew the blur it kept (or nothing, while one has none) in its latest frame
    /// that made its glasses.
    pub(crate) kept: u64,
}

/// An output's glasses made mapped with their windows that its frames let blur, where fx draws
/// the windows scaled and moved, at their alpha (judgment-log 136): each blurs anew in a frame
/// its map, its alpha or what lies under it changed, and draws the blur it made while still (a
/// window kept translucent counts in every frame; J-10266). Counted where the frame admits its
/// glasses, as [`PastAreaCounts`] are, so a loss of the device does not forget them.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct MappedCounts {
    /// Those of its latest frame that made its glasses.
    pub(crate) latest: u64,
    /// Those of all its frames of the session, each glass once a frame.
    pub(crate) session: u64,
}

/// The gate of the heavy effects: their trial markers and their budget monitor.
#[derive(Debug)]
pub(crate) struct Effects {
    trials: Trials<Effect>,
    budget: BudgetMonitor<Effect>,
    /// The decorations' backdrop blur, per output.
    blur: BlurGuard,
    /// Each output's glasses' counts, as of its latest frame that drew one.
    glass: std::collections::BTreeMap<OutputId, GlassStats>,
    /// The glasses each window blurred on each output, and those to forget.
    glasses: WindowGlasses,
    /// Each window's glass on each output as the log told it.
    glass_log: GlassLog,
    /// Each output's glasses past its blur area.
    past_area: std::collections::BTreeMap<OutputId, PastAreaCounts>,
    /// Each output's glasses that blurred mapped with their windows.
    mapped: std::collections::BTreeMap<OutputId, MappedCounts>,
    /// Each output's stale kept blurs and its glasses' refresh generations.
    kept: KeptGlasses,
    /// The effects whose refusal (quarantined, sent back) was warned of: once each, until
    /// they come back.
    told: BTreeSet<Effect>,
    /// The GPU time watch of the users' shaders, per output.
    user_watch: UserWatch,
}

impl Default for Effects {
    /// Until the session starts them, the markers are off (no state directory known).
    fn default() -> Self {
        Self::new(Trials::open(TrialPlace {
            state: None,
            bypass: false,
            build: None,
        }))
    }
}

impl Effects {
    /// The gate with `trials`.
    pub(crate) fn new(trials: Trials<Effect>) -> Self {
        Self {
            trials,
            budget: BudgetMonitor::default(),
            blur: BlurGuard::default(),
            glass: std::collections::BTreeMap::new(),
            glasses: WindowGlasses::default(),
            glass_log: GlassLog::default(),
            past_area: std::collections::BTreeMap::new(),
            mapped: std::collections::BTreeMap::new(),
            kept: KeptGlasses::default(),
            told: BTreeSet::new(),
            user_watch: UserWatch::default(),
        }
    }

    /// Whether `effect` may run at `now`: its budget did not send it back, and its trial markers
    /// let it (its first use writes its marker). A refusal is warned of once (ADR-027 decision
    /// 12: a mode's key does nothing else); the markers' being off is warned of by them.
    pub(crate) fn admit(&mut self, effect: Effect, now: MonoTime) -> bool {
        let why = if self.budget.reverted(effect).is_some() {
            "its GPU time budget sent it back to its default"
        } else {
            match self.trials.admit(effect, now) {
                Admission::Allowed => return true,
                Admission::Unavailable => return false,
                Admission::Quarantined => {
                    "it is quarantined (kokectl effects reset tries it again)"
                }
            }
        };
        if self.told.insert(effect) {
            tracing::warn!(effect = effect.name(), why, "a heavy effect does not run");
        }
        false
    }

    /// Whether `effect` may run, as far as is known before its first use: its budget did not
    /// send it back, and its trial markers would let it.
    pub(crate) fn may_run(&self, effect: Effect) -> bool {
        self.budget.reverted(effect).is_none() && self.trials.may_admit(effect)
    }

    /// Whether the gate took `effect` back after it started: its budget sent it back to
    /// its default, or a device loss during its trial quarantined it (ADR-027 decisions 12
    /// and 13).
    pub(crate) fn is_withdrawn(&self, effect: Effect) -> bool {
        self.budget.reverted(effect).is_some()
            || self.trials.state_of(effect) == TrialState::Quarantined
    }

    /// `effect` was used by the submission `point`.
    pub(crate) fn used(&mut self, effect: Effect, point: GpuPoint) {
        self.trials.used(effect, point);
    }

    /// The session ends in order: the trials no shown frame used end ([`Trials::end_in_order`]).
    pub(crate) fn end_in_order(&mut self) {
        self.trials.end_in_order();
    }

    /// Whether the user's shader `key` may draw at `now`: the user watch did not send it back,
    /// and its trial markers let it (its first draw with this build writes its marker; without
    /// the markers no user's shader draws, as no heavy effect runs).
    pub(crate) fn admit_shader(&mut self, key: ShaderKey, now: MonoTime) -> bool {
        !self.user_watch.sent_back(&key)
            && self.trials.admit(TrialKey::User(key), now) == Admission::Allowed
    }

    /// Whether [`Self::admit_shader`] would let the user's shader `key` draw now, without
    /// writing its marker: what an effect's start reads (A11).
    pub(crate) fn may_admit_shader(&self, key: ShaderKey) -> bool {
        !self.user_watch.sent_back(&key) && self.trials.may_admit(TrialKey::User(key))
    }

    /// The user's shader `key` drew in the submission `point`.
    pub(crate) fn shader_used(&mut self, key: ShaderKey, point: GpuPoint) {
        self.trials.used(TrialKey::User(key), point);
    }

    /// What the trial markers know of the user's shader `key` with this build.
    pub(crate) fn shader_trial(&self, key: ShaderKey) -> TrialState {
        self.trials.state_of(TrialKey::User(key))
    }

    /// Whether the user watch sent the user's shader `key` back to its fallback.
    pub(crate) fn shader_sent_back(&self, key: ShaderKey) -> bool {
        self.user_watch.sent_back(&key)
    }

    /// The users' shaders the user watch sent back to their fallbacks.
    pub(crate) fn sent_back_shaders(&self) -> impl Iterator<Item = ShaderKey> + '_ {
        self.user_watch.sent_back_shaders()
    }

    /// The frame of `output` that began rendering `at` settled with `times`, having drawn the
    /// users' shaders `shaders`: the shaders the user watch sent back now (warned of).
    pub(crate) fn shaders_settled(
        &mut self,
        output: OutputId,
        at: MonoTime,
        times: FrameTimes,
        shaders: &BTreeSet<ShaderKey>,
    ) -> Vec<ShaderKey> {
        if shaders.is_empty() {
            return Vec::new();
        }
        let mut sent = Vec::new();
        for trip in self.user_watch.settled(output, at, times, shaders) {
            if let Scope::Output(_, output) = trip.scope {
                tracing::warn!(
                    shaders = trip.reverted.len(),
                    output = output.0,
                    submissions = trip.submissions,
                    over = trip.over,
                    "users' shaders overran twice their GPU time budget in at least half of \
                     the latest frames: they draw their fallbacks for the session (kokectl \
                     effects reset, or a reload of the configuration, brings them back)"
                );
            }
            sent.extend(trip.reverted);
        }
        sent
    }

    /// G6: whether a UI fill may draw with the user's shader `key` (its original key), without
    /// writing its marker: the user watch did not send it back and its trial markers would let
    /// it ([`Self::admit_shader`] admits it once a frame draws it).
    pub(crate) fn may_draw_fill_shader(&self, key: ShaderKey) -> bool {
        !self.user_watch.sent_back(&key) && self.trials.may_admit(TrialKey::User(key))
    }

    /// The GPU completed every submission up to `point`, as known at `now`; the trials due
    /// by `now` are proven.
    pub(crate) fn completed(&mut self, point: GpuPoint, now: MonoTime) {
        self.trials.completed(point, now);
        self.trials.tick(now);
    }

    /// The frame of submission `point` showed at `now`.
    pub(crate) fn presented(&mut self, point: GpuPoint, now: MonoTime) {
        self.trials.presented(point, now);
    }

    /// The submission of `output`'s frame that began rendering `at` settled with `times`;
    /// `effects` says what each kind of its passes drew for. A window that trips is warned
    /// of; the effects it sent back to their defaults now are returned.
    pub(crate) fn settled(
        &mut self,
        output: OutputId,
        at: MonoTime,
        times: FrameTimes,
        effects: &PassEffects<Effect>,
    ) -> Vec<Effect> {
        let submission = Submission {
            output,
            at,
            times,
            effects,
        };
        let mut reverted = Vec::new();
        for trip in self.budget.submitted(submission) {
            warn_of(&trip);
            reverted.extend_from_slice(&trip.reverted);
        }
        if let Some(change) = self.blur.settled(output, at, times) {
            tell_blur(&change);
        }
        reverted
    }

    /// The device was lost: the trials fail, the budget's windows and the blur's runs and
    /// probes start again, and the glasses' counts (the lost device's) are forgotten until
    /// the new device's frames blur.
    pub(crate) fn device_lost(&mut self) {
        self.trials.device_lost();
        self.budget.generation_changed();
        self.user_watch.generation_changed();
        self.blur.generation_changed();
        self.glass.clear();
    }

    /// `output`'s mode or size changed.
    pub(crate) fn output_changed(&mut self, output: OutputId) {
        self.budget.output_changed(output);
        self.user_watch.output_changed(output);
        self.blur.output_changed(output);
    }

    /// `output` went.
    pub(crate) fn output_gone(&mut self, output: OutputId) {
        self.budget.output_gone(output);
        self.user_watch.output_gone(output);
        self.blur.output_gone(output);
        self.glass.remove(&output);
        self.glasses.output_gone(output);
        self.glass_log.output_gone(output);
        self.past_area.remove(&output);
        self.mapped.remove(&output);
        self.kept.output_gone(output);
    }

    /// `output`'s frame made its glasses as `frame` admitted them, before it is drawn: those
    /// admitted (to blur, or to draw the blur the output kept) are kept
    /// ([`WindowGlasses::blurred`]) and their refresh generations followed ([`KeptGlasses`]),
    /// each window's glass made and admitted to blur is logged as it starts and changes (S11's
    /// s11-glass), whether the frame then draws it or not (J-5056), and of those past the
    /// output's blur area each window's first that draws its kept blur and first that draws
    /// its tint alone are logged, and both are counted (judgment-log 131, 134), as are those
    /// made mapped with their windows that blur (judgment-log 136). The clients' glasses
    /// (ADR-040) are counted with them, and kept while the output's frames admit them.
    pub(crate) fn glasses_made(&mut self, output: OutputId, mut frame: AeroFrame) {
        self.glass_log.frame(output, &frame.areas());
        let past = frame.past_area();
        self.glass_log.past_area(output, past, frame.blur_area());
        let clients = frame.clients_past();
        let kept = past.iter().filter(|glass| glass.kept).count();
        let unblurred = past.len() - kept + clients.unblurred;
        let kept = kept + clients.kept;
        let counts = self.past_area.entry(output).or_default();
        counts.latest = u64::try_from(unblurred).unwrap_or(u64::MAX);
        counts.session = counts.session.saturating_add(counts.latest);
        counts.kept = u64::try_from(kept).unwrap_or(u64::MAX);
        let mapped = self.mapped.entry(output).or_default();
        mapped.latest = frame.mapped_blurs();
        mapped.session = mapped.session.saturating_add(mapped.latest);
        self.kept.made(output, frame.kept_report());
        self.glasses
            .clients_blurred(output, frame.take_clients_blurred());
        self.glasses.blurred(output, frame.into_blurred());
    }

    /// `output`'s frame drew the closed windows' ghosts `ghosts` (each by its image's key, with
    /// the ids of the glasses it admitted of it): those of the ghosts it no longer draws are
    /// forgotten at its next frame ([`WindowGlasses::ghosts_drawn`]; judgment-log 145).
    pub(crate) fn ghosts_drawn(
        &mut self,
        output: OutputId,
        ghosts: Vec<(crate::elements::effect::SnapshotKey, Vec<u64>)>,
    ) {
        self.glasses.ghosts_drawn(output, ghosts);
    }

    /// How many glasses of windows that went `output`'s next frame forgets.
    #[cfg(all(test, feature = "gpu-tests"))]
    pub(crate) fn glasses_to_forget(&self, output: OutputId) -> usize {
        self.glasses.gone(output)
    }

    /// The windows there are now (once a loop, before the frames): the glasses of the others
    /// are forgotten at each output's next frame.
    pub(crate) fn follow_windows(&mut self, windows: &[WindowId]) {
        self.glasses.follow_windows(windows);
        self.glass_log.follow_windows(windows);
    }

    /// Whether `output`'s frame that begins at `now` blurs its glasses, else draws their tint
    /// alone (its [`BlurGuard`]; a cooling that ended starts a probe here).
    pub(crate) fn glass_blurs(&mut self, output: OutputId, now: MonoTime) -> bool {
        self.blur.blurs(output, now)
    }

    /// The images of `output`'s blur could not be allocated at `now`: its glasses draw their
    /// tint alone for a cooling (warned).
    pub(crate) fn blur_allocation_failed(&mut self, output: OutputId, now: MonoTime) {
        let change = self.blur.allocation_failed(output, now);
        tell_blur(&change);
    }

    /// `output`'s frame drew its glasses, whose counts are now `stats` (the renderer's
    /// `Backdrops::glass_stats`).
    pub(crate) fn glass_drawn(&mut self, output: OutputId, stats: GlassStats) {
        self.glass.insert(output, stats);
    }

    /// What `kokectl effects status` shows of the outputs' backdrop blur: every output whose
    /// blur was asked of, that drew a glass, whose glasses past its blur area drew their tint
    /// alone (in the session) or their kept blur (in its latest frame), or whose glasses blurred
    /// mapped with their windows (in the session), in the outputs' order.
    pub(crate) fn blur_status(&self) -> Vec<BlurStatus> {
        let mut outputs: Vec<OutputId> = self.blur.watched().collect();
        outputs.extend(self.glass.keys().copied());
        outputs.extend(
            self.past_area
                .iter()
                .filter(|(_, counts)| counts.session > 0 || counts.kept > 0)
                .map(|(output, _)| *output),
        );
        outputs.extend(
            self.mapped
                .iter()
                .filter(|(_, counts)| counts.session > 0)
                .map(|(output, _)| *output),
        );
        outputs.sort();
        outputs.dedup();
        outputs
            .into_iter()
            .map(|output| BlurStatus {
                output,
                state: self.blur.state(output),
                cooling: self.blur.cooling(output),
                glass: self.glass.get(&output).copied(),
                past_area: self.past_area.get(&output).copied().unwrap_or_default(),
                mapped: self.mapped.get(&output).copied().unwrap_or_default(),
            })
            .collect()
    }

    /// The configuration was read again: the effects the budget sent back come back, and the
    /// users' shaders the user watch sent back (not the quarantined ones, J-653).
    pub(crate) fn config_reloaded(&mut self) {
        self.budget.restore(None);
        self.user_watch.restore(None);
        self.told.clear();
    }

    /// `kokectl effects reset [EFFECT]`: `effect` (every effect and every user's shader for
    /// `None`) comes back from its quarantine and from its budget's revert.
    pub(crate) fn reset(&mut self, effect: Option<Effect>) {
        if effect.is_none() {
            self.user_watch.restore(None);
        }
        let released = self.trials.reset(effect.map(TrialKey::Builtin));
        if !released.is_empty() {
            let released: Vec<String> = released.iter().map(ToString::to_string).collect();
            tracing::info!(effects = ?released, "out of their quarantine");
        }
        self.budget.restore(effect);
        match effect {
            Some(effect) => {
                self.told.remove(&effect);
            }
            None => self.told.clear(),
        }
    }

    /// How the trial markers are kept, and the build they are kept for.
    pub(crate) fn markers(&self) -> (Markers, Option<&str>) {
        (
            self.trials.markers(),
            self.trials.build().map(|b| b.as_str()),
        )
    }

    /// What is known of every effect.
    pub(crate) fn status(&self) -> Vec<EffectStatus> {
        Effect::ALL
            .iter()
            .map(|&effect| EffectStatus {
                effect,
                trial: self.trials.state_of(effect),
                reverted: self.budget.reverted(effect),
            })
            .collect()
    }

    /// The user shaders quarantined with this build (G5: what `effects status` tells of them
    /// before a declaration names them).
    pub(crate) fn quarantined_shaders(&self) -> Vec<[u8; 32]> {
        self.trials.quarantined_users()
    }

    /// The effects the budget sent back to their defaults, with the kinds of pass that
    /// overran.
    pub(crate) fn reverted(&self) -> impl Iterator<Item = (Effect, PassKind)> + '_ {
        self.budget.reverted_effects()
    }

    /// What each budget window holds at `now` (its last two seconds), the user watch's too.
    pub(crate) fn windows(&self, now: MonoTime) -> Vec<WindowReport> {
        let mut windows = self.budget.windows(now);
        windows.extend(self.user_watch.windows(now));
        windows
    }

    /// When the next trial is due to be proven.
    #[cfg_attr(
        not(test),
        expect(
            dead_code,
            reason = "the idle maintenance's look at the GPU (every second) proves the trials"
        )
    )]
    pub(crate) fn deadline(&self) -> Option<MonoTime> {
        self.trials.deadline()
    }
}

/// Whether `failed` failed because the images of its blur could not be allocated.
pub(in crate::app) fn out_of_blur_images(failed: &FrameError) -> bool {
    match &failed.error {
        crate::output::PresentError::Render(e) => {
            crate::vk_smithay::frame::is_blur_allocation_failure(&**e)
        }
        _ => false,
    }
}

/// Tells of `change` of an output's blur: a fallback is warned of, a restore logged.
fn tell_blur(change: &BlurChange) {
    match change {
        BlurChange::FellBack {
            output,
            reason,
            cooling,
            frames,
            over,
        } => tracing::warn!(
            output = output.0,
            ?reason,
            cooling_s = cooling.as_secs(),
            frames,
            over,
            "the decorations' backdrop blur overran its GPU time budget or could not get its \
             images: the glasses draw their tint alone, and the blur is tried again after the \
             cooling"
        ),
        BlurChange::Restored {
            output,
            frames,
            over,
        } => tracing::info!(
            output = output.0,
            frames,
            over,
            "the decorations' backdrop blur is within its GPU time budget again"
        ),
    }
}

/// The names of `effects`, for the log.
fn names(effects: &[Effect]) -> Vec<&'static str> {
    effects.iter().map(|e| e.name()).collect()
}

/// Warns of `trip` (ADR-027 decision 12): the effects it sent back, or that the overruns
/// were no effect's.
fn warn_of(trip: &Trip<Effect>) {
    let output = match trip.scope {
        Scope::Device(_) => None,
        Scope::Output(_, output) => Some(output.0),
    };
    let pass = trip.scope.kind().name();
    if trip.reverted.is_empty() {
        tracing::warn!(
            pass,
            output,
            submissions = trip.submissions,
            over = trip.over,
            "at least half of the latest submissions took more than twice the GPU time \
             budget of a kind of pass; no effect drew them"
        );
    } else {
        tracing::warn!(
            effects = ?names(&trip.reverted),
            pass,
            output,
            submissions = trip.submissions,
            over = trip.over,
            "effects overran twice their GPU time budget in at least half of the latest \
             submissions: they fall back to their defaults for the session (kokectl effects \
             reset, or a reload of the configuration, brings them back)"
        );
    }
}

/// The trial markers of the session `cfg` launches: in its state directory, for its build,
/// unless `--debug-no-trial-markers` bypasses them. Logged.
pub(crate) fn session_trials(cfg: &LaunchConfig) -> Trials<Effect> {
    let trials = Trials::open(TrialPlace {
        state: cfg.dirs.state.as_deref(),
        bypass: cfg.no_trial_markers,
        build: BuildId::of(&cfg.build_id, ExeStamp::of_self),
    });
    match trials.markers() {
        Markers::On => tracing::info!(
            build = trials.build().map(BuildId::as_str),
            "the heavy effects' trial markers are kept"
        ),
        Markers::Bypassed => {
            tracing::warn!("--debug-no-trial-markers: the heavy effects run without trial markers");
        }
        // A session without a state directory (`--config-dir` alone: a test's) keeps them
        // off as it should; anything else is a fault.
        Markers::Off(why @ MarkersOff::NoStateDir) => {
            tracing::info!(%why, "no heavy effect runs this session");
        }
        Markers::Off(why) => tracing::warn!(%why, "no heavy effect runs this session"),
    }
    trials
}

impl State {
    /// What the glasses of `output`'s decorations may do in its frame that begins now, an
    /// output of `size` (physical px, as it is shown) whose scene keeps their blurs in
    /// `backdrops` ([`OutputGlasses::backdrop_table`]): blur, as its [`BlurGuard`] says, within
    /// twice its pixels, the stale ones whose wait is over in turn ([`KeptGlasses::view`]).
    /// What clients ask to be blurred is, as `[effects.client_blur]` tells (ADR-040).
    /// The render path makes one for each frame of an output and tells it each window's cover
    /// in the windows' drawing order ([`AeroFrame::window`]).
    pub(crate) fn glass_frame(
        &mut self,
        output: OutputId,
        size: smithay::utils::Size<i32, smithay::utils::Physical>,
        backdrops: BackdropTable,
    ) -> AeroFrame {
        let now = koke_time::Clock::now(&self.clock);
        AeroFrame::new(size, self.effects.glass_blurs(output, now))
            .drawn_with(backdrops)
            .with_kept(self.effects.kept.view(output, now))
            .with_client_blur(
                self.background_effects
                    .asked()
                    .then(|| self.client_blur_settings())
                    .flatten()
                    .map(|client| ClientBlur {
                        radius: client.radius,
                        saturation: client.saturation as f32,
                    }),
            )
    }

    /// After output `output`'s frame (drawn, skipped or failed: `failed`), its scene's
    /// glasses (`glasses`): the glasses of the windows that went are forgotten, those its
    /// latest frame made are told (the stale marks of the others that keep no blur go:
    /// [`SceneGlasses::retain_stale`], judgment-log 145), the glasses'
    /// counts are told for `kokectl effects status` once any blurred, the stale ones are
    /// followed ([`KeptGlasses::frame_done`]; judgment-log 134: while one of them can blur, the
    /// output asks for its next frame, [`Self::kept_glasses_need_frame`]), and a frame that
    /// failed for its blur's images falls the output's blur back to the tint (m6-plan 4.3a
    /// "ぼかしの落とし"; its next frame draws without it). The backends call it before they
    /// tell the redraw (`State::output_redrawn`).
    pub(crate) fn aero_frame_done(
        &mut self,
        output: OutputId,
        glasses: &mut dyn SceneGlasses,
        failed: Option<&FrameError>,
    ) {
        for glass in self.effects.glasses.take_gone(output) {
            glasses.forget_glass(GlassId(glass));
        }
        let kept = &self.effects.kept;
        glasses.retain_stale(&|glass| kept.in_latest_frame(output, glass.0));
        let stats = glasses.glass_stats();
        if stats != GlassStats::default() {
            self.effects.glass_drawn(output, stats);
        }
        let now = koke_time::Clock::now(&self.clock);
        let stale = glasses
            .stale_glasses()
            .into_iter()
            .map(|(id, marks)| (id.0, marks));
        self.effects.kept.frame_done(output, stale, now);
        if failed.is_some_and(out_of_blur_images) {
            self.effects.blur_allocation_failed(output, now);
        }
    }

    /// Whether mirror `id` (a reserved id: ADR-041) blurs the glasses of the scene it composes
    /// now; their tint alone shows else, for a while after its blur's images could not be
    /// allocated ([`Self::mirror_blur_failed`]).
    pub(crate) fn mirror_blurs(&mut self, id: OutputId) -> bool {
        let now = koke_time::Clock::now(&self.clock);
        self.effects.glass_blurs(id, now)
    }

    /// Mirror `id` could not compose a scene (`failed`). If its blur's images could not be
    /// allocated, its blur falls back to the tint, as an output's does; returns whether.
    pub(crate) fn mirror_blur_failed(&mut self, id: OutputId, failed: &FrameError) -> bool {
        let fell_back = out_of_blur_images(failed);
        if fell_back {
            let now = koke_time::Clock::now(&self.clock);
            self.effects.blur_allocation_failed(id, now);
        }
        fell_back
    }

    /// Whether output `output`'s latest frame attempt left a glass past its blur area stale
    /// that can blur again (judgment-log 134, J-10050, J-10094): the output asks for its next
    /// frame as a window in motion does (`State::output_animating`), so that the attempts a
    /// stale glass waits come at the output's refreshes, not at once after one that showed
    /// nothing new (J-865).
    pub(crate) fn kept_glasses_need_frame(&self, output: OutputId) -> bool {
        self.effects.kept.wants_frame(output)
    }

    /// The session ends in order, its GPU done: the trials of the heavy effects and the users'
    /// shaders that no shown frame used end without a quarantine (`Runtime::stops_in_order`).
    pub(crate) fn effects_end_in_order(&mut self) {
        self.effects.end_in_order();
    }

    /// Gates the heavy effects with `trials` from now on (the users' shaders they quarantined
    /// are refused from now on: `QUARANTINED`).
    pub(crate) fn start_effects(&mut self, trials: Trials<Effect>) {
        self.effects = Effects::new(trials);
        self.follow_switcher_keys();
        self.follow_shader_quarantine();
    }

    /// Whether heavy `effect` may start at `now` ([`Effects::admit`]; its first use writes its
    /// trial marker). A refusal may have turned the markers off: the switcher's keys follow.
    pub(in crate::app) fn admit_heavy(&mut self, effect: Effect, now: MonoTime) -> bool {
        let admitted = self.effects.admit(effect, now);
        if !admitted {
            self.follow_switcher_keys();
        }
        admitted
    }

    /// Whether declared effect `declare` may start at `now`: every heavy built-in path it
    /// draws with ([`heavy_paths_of`]) is admitted, each writing its own trial marker on its first
    /// use as the built-in effect does (the markers' names stay: m7-plan 4.1's
    /// `app::effects`). One refused path sends the change to what the rules chose without the
    /// effect (`app::windows::visual`).
    pub(in crate::app) fn admit_declared(
        &mut self,
        declare: &koke_policy::contract::DeclareEffect,
        now: MonoTime,
    ) -> bool {
        let paths = heavy_paths_of(declare);
        paths.iter().all(|&effect| self.effects.may_run(effect))
            && paths
                .into_iter()
                .all(|effect| self.admit_heavy(effect, now))
    }

    /// `kokectl effects reset [EFFECT]`: `effect` (every effect for `None`) comes back from
    /// its quarantine and from its budget's revert (the switcher's keys with it).
    pub(crate) fn reset_effects(&mut self, effect: Option<Effect>) {
        self.effects.reset(effect);
        self.follow_switcher_keys();
        if effect.is_none() {
            self.follow_shader_quarantine();
            // AU-3: the next start tries the shaders past the pipeline helper's budget again.
            self.forget_shader_compile_budget();
            self.redraw_moved();
        }
    }

    /// The heavy effects run without trial markers from now on (`--debug-no-trial-markers`;
    /// the tests' way).
    #[cfg(test)]
    pub(crate) fn bypass_trial_markers(&mut self) {
        self.start_effects(Trials::open(TrialPlace {
            state: None,
            bypass: true,
            build: None,
        }));
    }

    /// The device was lost (detected or injected; the backends call it as the recovery
    /// records the loss): what was under way is logged (`effects at the loss`: the ghosts,
    /// crossfades and wobbles of fx, and the overview mode shown), the trials on their way
    /// fail, the budget's windows start again, and an overview mode ends (ADR-027 decisions
    /// 9, 12, 13). A post-processing whose trial failed stops at the output's next frame
    /// (`scene_post`).
    pub(crate) fn effects_device_lost(&mut self) {
        let under_way = self.fx_under_way();
        let overview = self.overview_shown().map(|(mode, _)| mode);
        tracing::info!(
            ghosts = under_way.ghosts,
            crossfades = under_way.crossfades,
            wobbling = under_way.wobbling,
            overview = ?overview,
            "effects at the loss"
        );
        self.effects.device_lost();
        self.end_overview(End::Rebuilt);
        self.declared_draw_lost();
        self.let_go_of_sky();
        self.shader_draws_lost();
        self.follow_switcher_keys();
    }

    /// The idle maintenance's look at the GPU: every submission up to `completed` is done
    /// as of `now`; the trials due are proven.
    pub(crate) fn effects_completed(&mut self, completed: GpuPoint, now: MonoTime) {
        self.effects.completed(completed, now);
    }

    /// The heavy effects' gate.
    pub(crate) fn effects(&self) -> &Effects {
        &self.effects
    }

    /// The heavy effects' gate, to change (tests only: the session changes it through the
    /// state, which the switcher's keys follow).
    #[cfg(test)]
    pub(crate) fn effects_mut(&mut self) -> &mut Effects {
        &mut self.effects
    }

    /// The times of `output`'s GPU work `settled` were read (the backends hand them over as
    /// their frames flip, or show; a frame without GPU work has none), for the GPU time budget with what each kind of their
    /// passes drew for (their submissions' scenes said: `EffectUses`); and the frames showed,
    /// for the trials. An effect the budget sent back to its default ends the overview mode
    /// shown that draws with it and asks for a frame without it (CP-M4-R1 S2-2, S2-3), and
    /// may take the switcher's keys with it.
    pub(crate) fn effects_frames_settled(&mut self, output: OutputId, settled: &[SettledWork]) {
        let now = koke_time::Clock::now(&self.clock);
        let mut reverted = Vec::new();
        let mut sent_back = false;
        for frame in settled {
            let uses = self.effect_uses.take(output, frame.point);
            reverted.extend(self.effects.settled(
                output,
                frame.t_render,
                frame.times,
                &uses.passes,
            ));
            let sent =
                self.effects
                    .shaders_settled(output, frame.t_render, frame.times, &uses.shaders);
            // Their fills' caches go, and with them their queued redraws, which another
            // output's next submission would draw otherwise (CX15-4).
            for &key in &sent {
                self.ui_paint.forget_fill_shader(key);
            }
            sent_back |= !sent.is_empty();
            // A frame settles once done on the GPU, at its flip or its frame done: it was
            // shown, and the trials its submission used are proven (ADR-027 decision 13).
            self.effects.presented(frame.point, now);
            self.effects.completed(frame.point, now);
        }
        if !reverted.is_empty() {
            self.overview_effects_withdrawn(&reverted);
            // A post-processing goes at the output's next frame (`scene_post`), which a still
            // screen would not ask for.
            self.redraw_moved();
        } else if sent_back {
            self.redraw_moved();
        }
        self.follow_switcher_keys();
    }

    /// `output`'s latest scene was submitted as `point` (the backends call it as they
    /// submit), drawing the users' pipelines `user_drawn` (koke-render's verdict: the draws
    /// its common budget let through): the trials of the heavy effects it used learn of it
    /// (J-1210: every heavy effect, the cube's scene and the post-processing too, counts at its
    /// submission), and those of the users' shaders it drew (J-7397: one the budget refused is
    /// not used).
    pub(crate) fn effects_submitted(
        &mut self,
        output: OutputId,
        point: GpuPoint,
        user_drawn: &[koke_render::UserDrawKey],
    ) {
        let used = self.effect_uses.submitted(output, point, user_drawn);
        for effect in used.effects {
            self.effects.used(effect, point);
        }
        for shader in used.shaders {
            self.effects.shader_used(shader, point);
        }
    }

    /// A submission other than an output's frame, `point`, recorded the snapshot copies
    /// queued before it (a capture's, timed with `timed_by`'s frames; a flush of the
    /// uploads): the trials of their effects learn of it, and the next frame does not take
    /// them (CP-M4-4 R2-6).
    pub(crate) fn effects_snapshots_recorded(
        &mut self,
        point: GpuPoint,
        timed_by: Option<OutputId>,
    ) {
        for effect in self.effect_uses.snapshots_recorded(point, timed_by) {
            self.effects.used(effect, point);
        }
    }

    /// The copy of a snapshot for `effect` is queued for the next submission.
    pub(in crate::app) fn effect_snapshot_queued(&mut self, effect: Effect) {
        self.effect_uses.snapshot_queued(effect);
    }

    /// `output`'s scene draws with `effect`.
    pub(in crate::app) fn effect_drawn(&mut self, output: OutputId, effect: Effect) {
        self.effect_uses.drawn(output, effect);
    }

    /// Whether `output`'s scene that is being made may draw with the user's shader `key` at
    /// `now` ([`Effects::admit_shader`]; its first draw writes its trial marker, before the
    /// submission); if it may, the scene's submission uses it once it draws `pipeline`.
    pub(in crate::app) fn admit_shader_drawn(
        &mut self,
        output: OutputId,
        key: ShaderKey,
        pipeline: koke_render::UserDrawKey,
        now: MonoTime,
    ) -> bool {
        let admitted = self.effects.admit_shader(key, now);
        if admitted {
            self.effect_uses.shader_drawn(output, key, pipeline);
        }
        admitted
    }

    /// `output`'s scene ran a pass of `kind` for `effect`.
    pub(crate) fn effect_pass_used(&mut self, output: OutputId, kind: PassKind, effect: Effect) {
        self.effect_uses.pass(output, kind, effect);
    }

    /// `output`'s scene samples a layer for `effect`.
    pub(crate) fn effect_layer_used(&mut self, output: OutputId, effect: Effect) {
        self.effect_pass_used(output, PassKind::Layer, effect);
    }
}

#[cfg(test)]
mod tests;

#[cfg(all(test, feature = "testkit"))]
mod declared_tests {
    use koke_policy::contract::{
        EffectBody, EffectCase, EffectInput, EffectKind, EffectOutput, IrProgram,
    };
    use koke_time::Clock as _;

    use super::{Effect, heavy_paths, heavy_paths_of};
    use crate::app::clock::MonotonicClock;
    use crate::app::trial::{BuildId, TrialPlace, TrialState, Trials};
    use crate::testkit::fixture::Fixture;

    fn body(input: EffectInput, outputs: Vec<EffectOutput>) -> EffectBody {
        let program = || IrProgram {
            code: Vec::new(),
            inputs: Vec::new(),
        };
        EffectBody {
            kinds: vec![EffectKind::Close],
            atoms: Vec::new(),
            cases: vec![EffectCase {
                mask: 0,
                start: program(),
                values: Vec::new(),
                frame: program(),
                outputs,
            }],
            input,
            reach: 0.0,
            fallback: None,
            shader: None,
            bindings: Vec::new(),
        }
    }

    /// A declared effect shares the trial markers of the built-in paths it draws with: a
    /// snapshot's (zap), the old and new contents' (crossfade), a squeeze's mesh; a live window
    /// faded or moved uses none.
    #[test]
    fn a_declared_effect_takes_the_trial_paths_it_draws_with() {
        let paths = |input, outputs| {
            heavy_paths(&body(input, outputs))
                .into_iter()
                .collect::<Vec<_>>()
        };
        assert_eq!(paths(EffectInput::Window, vec![EffectOutput::Alpha]), []);
        assert_eq!(
            paths(EffectInput::Snapshot, vec![EffectOutput::Alpha]),
            [Effect::Zap]
        );
        assert_eq!(
            paths(EffectInput::OldAndNew, vec![EffectOutput::Crossfade]),
            [Effect::Crossfade]
        );
        assert_eq!(
            paths(EffectInput::Snapshot, vec![EffectOutput::Squeeze]),
            [Effect::Zap, Effect::Squeezimize]
        );
    }

    /// The default package's effect takes the paths of the built-in it stands for as that one
    /// draws (J-6203, J-6224): a zoom, fade or zap of a window's own look none (whatever its
    /// snapshot input and squeeze output, which every default effect declares), the
    /// squeezimize its mesh's, the crossfade the old and new contents'.
    #[test]
    fn a_default_effect_takes_the_paths_of_the_built_in_it_stands_for() {
        let declared = |stands_for| koke_policy::contract::DeclareEffect {
            id: koke_policy::contract::EffectId(1),
            body: Some(body(
                EffectInput::Snapshot,
                vec![EffectOutput::Squeeze, EffectOutput::Crossfade],
            )),
            default_package: true,
            stands_for: Some(stands_for),
        };
        let paths = |stands_for| {
            heavy_paths_of(&declared(stands_for))
                .into_iter()
                .collect::<Vec<_>>()
        };
        use koke_policy::contract::Effect as BuiltIn;
        for light in [BuiltIn::Zoom, BuiltIn::Zap, BuiltIn::Fade, BuiltIn::Slide] {
            assert_eq!(paths(light), [], "{light:?}");
        }
        assert_eq!(paths(BuiltIn::Squeezimize), [Effect::Squeezimize]);
        assert_eq!(paths(BuiltIn::Crossfade), [Effect::Crossfade]);
        let mut own = declared(BuiltIn::Zoom);
        own.default_package = false;
        own.stands_for = None;
        assert_eq!(
            heavy_paths_of(&own).into_iter().collect::<Vec<_>>(),
            [Effect::Zap, Effect::Squeezimize]
        );
    }

    /// Admitting a declared effect writes the trial markers of its paths, as the built-in
    /// effects' first uses do; a live fade writes none.
    #[test]
    fn admitting_a_declared_effect_puts_its_paths_on_trial() {
        let mut fixture = Fixture::new().expect("a fixture");
        let dir = tempfile::tempdir().expect("a directory");
        fixture.state_mut().start_effects(Trials::open(TrialPlace {
            state: Some(dir.path()),
            bypass: false,
            build: BuildId::of("a1b2c3d4e5f6-000000000000-111111111111", || {
                Err(std::io::ErrorKind::NotFound.into())
            }),
        }));
        let trial = |fixture: &Fixture, effect| {
            fixture
                .state()
                .effects()
                .status()
                .iter()
                .find(|s| s.effect == effect)
                .map(|s| s.trial)
                .expect("the effect's status")
        };
        let now = MonotonicClock.now();
        let state = fixture.state_mut();
        let own = |body| koke_policy::contract::DeclareEffect {
            id: koke_policy::contract::EffectId(1),
            body: Some(body),
            default_package: false,
            stands_for: None,
        };
        assert!(state.admit_declared(
            &own(body(EffectInput::Window, vec![EffectOutput::Alpha])),
            now
        ));
        assert_eq!(trial(&fixture, Effect::Zap), TrialState::Untried);
        let state = fixture.state_mut();
        assert!(state.admit_declared(
            &own(body(EffectInput::Snapshot, vec![EffectOutput::Squeeze])),
            now
        ));
        assert_eq!(trial(&fixture, Effect::Zap), TrialState::Trying);
        assert_eq!(trial(&fixture, Effect::Squeezimize), TrialState::Trying);
        assert_eq!(trial(&fixture, Effect::Crossfade), TrialState::Untried);
    }
}

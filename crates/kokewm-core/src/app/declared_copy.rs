// SPDX-License-Identifier: GPL-3.0-or-later
//! The declared copy (m7-plan 4.8, E5; ADR-032 decision 13): kokeWM keeps, in its state
//! directory, the declarations of the contract's fourth stage it last applied (the **now
//! tier**: the animation rules, the declared effects, simulations and overview modes) and the
//! default package's last ones
//! that hold the default tier's condition (the **default tier**), in a file of its own,
//! `<state>/declared/last-good.bin` (`format`; ADR-031 decision 42's way of writing).
//!
//! | The copy | |
//! |---|---|
//! | when it is written | a batch that changed the rules or the effects, or the handback of the policy (what the host declared meanwhile applies), starts a second ([`Limits::coalesce`]); then ([`DeclaredCopy::poll`]) the policy's tiers go to the writer as one numbered job of the declarations' generation, unless they are the ones sent last; one job at a time |
//! | the default tier of the second | the one the latest batch of it made that held one ([`DeclaredCopy::see`]): a batch that leaves no part of it (the default package declared by the launcher's own policy, then a policy without it, within the second) keeps that part, as a write keeps the written tier's (J-6365 (a)) |
//! | what it is not | kokeWM's own declarations: a handover, GiveUp or a welcome of a host before the fourth stage freezes the due write's tiers as the host declared them last ([`DeclaredCopy::freeze`]); nor a host's before the fourth stage: while one speaks, nothing changes the copy, which keeps what the last host of the fourth stage left ([`DeclaredCopy::hold`], J-7744) |
//! | where it is written | off the main loop (`writer`): the default tier first, the file of at most [`Limits::file_bytes`] replaced durably (`last_good::file`); a tier that does not fit is not written and the file keeps the one before, warned once a (tier, generation) ([`DeclaredCopy::poll`]) |
//! | how it is read | at the start ([`DeclaredCopy::open`]): the header, length and digest, then each tier checked as a host's batch (`tier`); a copy or tier that does not check is not used (WARN once) |
//! | each tier | a unit that restores on its own: every effect its rules and fallbacks name is in it (`tier`, CX3-4) |
//!
//! M6's copy of the UI (`<state>/ui/last-good.bin`, the contract's stage 3) is written as M6
//! writes it, and read first for the decorations: the frozen M6 tree and an M7 build may share
//! one state directory, each reading its own copy (`app::ui::last_good`). The order at the
//! start is this copy, then M6's (the decorations alone), then the emergency path
//! (`source`).
//!
//! A batch of a host of the fourth stage that leaves no effect, or no overview mode, of the
//! default package's mark, while the copy holds no default tier, is warned of once a kokeWM
//! ([`DeclaredCopy::warn_no_default_tier`]; 12 の 16's (a), J-5685): the policy declares the
//! default package (the SDK's `PolicyBuilder` does unless the policy opts out).

mod app;
pub(crate) mod format;
pub(crate) mod shaders;
pub(crate) mod source;
pub(crate) mod tier;
pub(crate) mod writer;

use std::collections::{BTreeSet, HashSet};
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use koke_policy::contract::{AnimationRule, DeclareEffect, DeclareOverview};
use koke_time::MonoTime;

use self::tier::{DefaultCondition, Tier, TierKind};
use self::writer::{Done, Job, Kept, Thread, TierOutcome, Writer, Writes};
use crate::app::policy::declarations::effects::{EffectSet, ProgramCheck};
use crate::app::policy::declarations::overviews::{OverviewCheck, OverviewSet};
use crate::app::policy::declarations::simulations::{SimulationCheck, SimulationSet};
use crate::app::ui::last_good::file::{CopyFile, CopyPlace};

/// Where the declared copy is in the state directory.
pub(crate) const PLACE: CopyPlace = CopyPlace {
    dir: "declared",
    name: "last-good.bin",
};

/// The id of the default tier's effect of the default package's mark that stands for the
/// built-in `effect`, in the declared copy of the state directory `state` (the e2e's look at
/// what a session left: `testkit::declared_copy`); `None` when there is no such copy or effect.
#[cfg(feature = "testkit")]
pub(crate) fn default_effect_standing_for(
    state: &Path,
    effect: koke_policy::contract::Effect,
) -> Option<u32> {
    let bytes = std::fs::read(state.join(PLACE.dir).join(PLACE.name)).ok()?;
    let default = format::tiers(&bytes).ok()?.default?;
    format::decode_tier(default)
        .ok()?
        .effects
        .into_iter()
        .find(|declare| declare.default_package && declare.stands_for == Some(effect))
        .map(|declare| declare.id.0)
}

/// The contract's stage the declared copy of the state directory `state` is of (its header's:
/// the fourth, or the fifth when a tier holds declarations of it; the e2e's look at what a
/// session left: `testkit::declared_copy`); `None` when there is no such copy or it does not
/// check.
#[cfg(feature = "testkit")]
pub(crate) fn copy_stage(state: &Path) -> Option<u32> {
    let bytes = std::fs::read(state.join(PLACE.dir).join(PLACE.name)).ok()?;
    format::tiers(&bytes).ok().map(|tiers| tiers.stage)
}

/// How large the copy is and how long its writes wait.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) struct Limits {
    /// The file's cap, in bytes.
    pub(crate) file_bytes: u64,
    /// From a change to its write.
    pub(crate) coalesce: Duration,
}

impl Limits {
    /// 4.8's: 32 MiB (programs, and later SPIR-V and images), written a second after a change
    /// (both inferred).
    pub(crate) const PLAN: Self = Self {
        file_bytes: 32 << 20,
        coalesce: Duration::from_secs(1),
    };
}

/// What the copy is made of: the policy's rules, effects, simulations and overview modes, and
/// its generation.
#[derive(Copy, Clone)]
pub(crate) struct DeclaredSource<'a> {
    /// The animation rules.
    pub(crate) rules: &'a [AnimationRule],
    /// The declared effects.
    pub(crate) effects: &'a EffectSet,
    /// The declared simulations and their rules.
    pub(crate) simulations: &'a SimulationSet,
    /// The declared overview modes.
    pub(crate) overviews: &'a OverviewSet,
    /// The declarations' generation (`Declarations::generation`).
    pub(crate) generation: u64,
    /// The checked form of the shaders the effects name that are ready (m7-plan 4.7, J-7227).
    pub(crate) shaders: &'a [crate::app::shaders::copy::ShaderCopy],
    /// The keys of the shaders the policy's UI fills name (G6, CX3-4), asked for when a write
    /// is due: kept with the tiers' effects' so that the copied UI draws them.
    pub(crate) ui_shaders: &'a dyn FillShaderKeys,
}

/// The default tier's condition with m7-plan 4.8's for shaders: an effect that names a shader
/// holds it only while the copy holds the shader (`shaders`: those whose check passed and whose
/// pipeline was built once on this machine), so that the tier's references close.
struct HeldShaders<'a> {
    condition: &'a dyn DefaultCondition,
    shaders: &'a [crate::app::shaders::copy::ShaderCopy],
}

impl DefaultCondition for HeldShaders<'_> {
    fn effect(&self, effect: &DeclareEffect) -> Result<(), String> {
        let named = effect.body.as_ref().and_then(|body| body.shader.as_ref());
        if let Some(shader) = named
            && !self
                .shaders
                .iter()
                .any(|held| held.key.0.as_slice() == shader.key.as_slice())
        {
            return Err("its shader's pipeline was not built once on this machine".to_owned());
        }
        self.condition.effect(effect)
    }

    fn overview(&self, mode: &DeclareOverview) -> Result<(), String> {
        self.condition.overview(mode)
    }
}

/// The keys of the shaders a UI's fills name, found when asked (a walk of its trees).
pub(crate) trait FillShaderKeys {
    /// The keys, each once.
    fn fill_shader_keys(&self) -> Vec<[u8; 32]>;
}

impl FillShaderKeys for Vec<[u8; 32]> {
    fn fill_shader_keys(&self) -> Vec<[u8; 32]> {
        self.clone()
    }
}

/// The policy's UI declarations: the keys its slots' trees fill with.
impl FillShaderKeys for koke_policy::ui::UiDeclarations {
    fn fill_shader_keys(&self) -> Vec<[u8; 32]> {
        let mut keys: Vec<[u8; 32]> = self
            .shared_slots()
            .flat_map(|(_, _, decoration)| {
                crate::app::policy::declarations::ui::fill_keys(decoration)
            })
            .filter_map(|key| key.as_slice().try_into().ok())
            .collect();
        keys.sort_unstable();
        keys.dedup();
        keys
    }
}

impl std::fmt::Debug for DeclaredSource<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DeclaredSource")
            .field("generation", &self.generation)
            .field("shaders", &self.shaders.len())
            .finish_non_exhaustive()
    }
}

/// What kokeWM read of the copy at its start.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct RestoredTiers {
    /// The now tier: the policy's rules and effects until a host declares.
    pub(crate) now: Option<Tier>,
    /// The default tier.
    pub(crate) default: Option<Arc<Tier>>,
    /// The shaders the tiers' effects named when they were written (their re-read is the
    /// checker's: J-7227).
    pub(crate) shaders: Vec<crate::app::shaders::copy::ShaderCopy>,
}

impl RestoredTiers {
    /// Where the effects come from at the start (`source`'s names).
    pub(crate) fn start(&self) -> &'static str {
        if self.now.as_ref().is_some_and(|t| !t.effects.is_empty()) {
            "declared"
        } else if self.default.is_some() {
            "default"
        } else {
            "emergency"
        }
    }
}

/// The copy's counts, for the tests and `kokectl`.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct CopyCounts {
    /// No writable state directory: no copy.
    pub(crate) disabled: bool,
    /// The file's bytes.
    pub(crate) bytes: u64,
    /// The writes done.
    pub(crate) writes: u64,
    /// The copies (or tiers of one) read and not used.
    pub(crate) unusable: u64,
    /// The tiers past the cap, kept as they were.
    pub(crate) too_large: u64,
    /// The writes that failed.
    pub(crate) failed: u64,
}

/// What kokeWM checks of a tier's simulations and overview modes as it reads them back.
#[derive(Copy, Clone)]
pub(crate) struct Checks<'a> {
    /// The simulations'.
    pub(crate) simulations: &'a dyn SimulationCheck,
    /// The overview modes'.
    pub(crate) overviews: &'a dyn OverviewCheck,
}

/// The tiers of one moment and the shaders they name (the job holds them too).
type Sent = (
    Arc<Tier>,
    Option<Arc<Tier>>,
    Arc<[crate::app::shaders::copy::ShaderCopy]>,
);

/// The declared copy: see the module documentation.
pub(crate) struct DeclaredCopy {
    writes: Option<Box<dyn Writes>>,
    coalesce: Duration,
    due: Option<MonoTime>,
    frozen: Option<(Sent, u64)>,
    /// A host before the fourth stage speaks: nothing changes the copy (J-7744).
    held: bool,
    in_flight: Option<(u64, MonoTime)>,
    numbered: u64,
    sent: Option<Sent>,
    default: Option<Arc<Tier>>,
    /// The default tier a batch of the batching window made, and the generation it saw last
    /// (J-6365 (a)).
    seen: Option<Arc<Tier>>,
    seen_generation: Option<u64>,
    condition: Box<dyn DefaultCondition>,
    /// The (tier, generation) overflows warned of.
    overflows: BTreeSet<(TierKind, u64)>,
    warned_failed: bool,
    warned_no_default: bool,
    /// The default package's overview modes (id, host revision) that did not hold the
    /// condition, warned of.
    warned_overviews: BTreeSet<(u32, u32)>,
    counts: CopyCounts,
}

impl std::fmt::Debug for DeclaredCopy {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DeclaredCopy")
            .field("counts", &self.counts)
            .field("due", &self.due)
            .field("in_flight", &self.in_flight)
            .finish_non_exhaustive()
    }
}

impl DeclaredCopy {
    /// The copy of `state` (`None`: there is none), its writes on a thread of their own, and
    /// what kokeWM reads of it; the effects' programs checked by `programs`, the simulations'
    /// by `checks.simulations`, the overview modes' by `checks.overviews`, and the default
    /// tier held to `condition`.
    pub(crate) fn open(
        state: Option<&Path>,
        limits: Limits,
        programs: &dyn ProgramCheck,
        checks: Checks<'_>,
        condition: Box<dyn DefaultCondition>,
    ) -> (Self, RestoredTiers) {
        let mut spawned = true;
        let (mut copy, restored) = Self::open_with(
            state,
            limits,
            programs,
            checks,
            condition,
            |writer| match Thread::spawn(writer) {
                Ok(thread) => Box::new(thread),
                Err(e) => {
                    tracing::warn!(%e, "cannot start the declared copy's writer: kokeWM writes no copy");
                    spawned = false;
                    Box::new(Gone)
                }
            },
        );
        if !spawned {
            copy.disable();
        }
        (copy, restored)
    }

    /// [`Self::open`], its writes run by what `run` makes of the writer (the tests').
    pub(crate) fn open_with(
        state: Option<&Path>,
        limits: Limits,
        programs: &dyn ProgramCheck,
        checks: Checks<'_>,
        condition: Box<dyn DefaultCondition>,
        run: impl FnOnce(Writer) -> Box<dyn Writes>,
    ) -> (Self, RestoredTiers) {
        let mut copy = Self {
            writes: None,
            coalesce: limits.coalesce,
            due: None,
            frozen: None,
            held: false,
            in_flight: None,
            numbered: 0,
            sent: None,
            default: None,
            seen: None,
            seen_generation: None,
            condition,
            overflows: BTreeSet::new(),
            warned_failed: false,
            warned_no_default: false,
            warned_overviews: BTreeSet::new(),
            counts: CopyCounts {
                disabled: true,
                ..CopyCounts::default()
            },
        };
        let Some(state) = state else {
            return (copy, RestoredTiers::default());
        };
        let file = match CopyFile::open_at(state, PLACE) {
            Ok(file) => file,
            Err(e) => {
                tracing::warn!(
                    %e,
                    "the state directory is not writable: kokeWM keeps no copy of the policy's declarations"
                );
                return (copy, RestoredTiers::default());
            }
        };
        let (mut restored, now, default) = copy.read(&file, limits.file_bytes, programs, checks);
        let shaders = CopyFile::open_at(state, shaders::PLACE);
        restored.shaders = shaders
            .as_ref()
            .ok()
            .and_then(|file| copy.read_shaders(file))
            .unwrap_or_default();
        tracing::info!(
            effects = restored.start(),
            default = restored.default.is_some(),
            "kokeWM starts on a tier of its copy of the policy's declarations"
        );
        copy.default.clone_from(&restored.default);
        copy.counts.disabled = false;
        let writer = Writer::new(file, limits.file_bytes, now, default);
        let writer = match shaders {
            Ok(file) => writer.with_shaders(file, &restored.shaders),
            Err(_) => writer,
        };
        copy.writes = Some(run(writer));
        (copy, restored)
    }

    /// Reads the copy's shaders at the start (`shaders`' table): none if there is no such file
    /// or it does not read (WARN once).
    fn read_shaders(
        &mut self,
        file: &CopyFile,
    ) -> Option<Vec<crate::app::shaders::copy::ShaderCopy>> {
        let bytes = match file.read(shaders::MAX_FILE) {
            Ok(bytes) => bytes?,
            Err(e) => {
                tracing::warn!(%e, "kokeWM cannot read its copy's shaders: their effects fall back");
                return None;
            }
        };
        match shaders::decode(&bytes) {
            Ok(shaders) => Some(shaders),
            Err(e) => {
                tracing::warn!(%e, "kokeWM's copy's shaders are not used: their effects fall back");
                None
            }
        }
    }

    /// Reads the copy at the start: what kokeWM restores, and the tiers the writer keeps.
    fn read(
        &mut self,
        file: &CopyFile,
        cap: u64,
        programs: &dyn ProgramCheck,
        checks: Checks<'_>,
    ) -> (RestoredTiers, Option<Kept>, Option<Kept>) {
        let mut restored = RestoredTiers::default();
        let bytes = match file.read(cap) {
            Ok(None) => return (restored, None, None),
            Ok(Some(bytes)) => bytes,
            Err(e) => {
                self.counts.unusable += 1;
                tracing::warn!(%e, "kokeWM cannot read its copy of the policy's declarations: not used");
                return (restored, None, None);
            }
        };
        self.counts.bytes = bytes.len() as u64;
        let tiers = match format::tiers(&bytes) {
            Ok(tiers) => tiers,
            Err(e) => {
                self.counts.unusable += 1;
                tracing::warn!(%e, "kokeWM's copy of the policy's declarations is not used");
                return (restored, None, None);
            }
        };
        let mut problems = Vec::new();
        let mut kept = [None, None];
        for (kind, frames) in [
            (TierKind::Now, tiers.now),
            (TierKind::Default, tiers.default),
        ] {
            let Some(frames) = frames else {
                continue;
            };
            let tier = format::decode_tier(frames)
                .map_err(|e| e.to_string())
                .and_then(|commands| {
                    Tier::check(
                        commands,
                        kind,
                        tiers.stage,
                        programs,
                        checks.simulations,
                        checks.overviews,
                        self.condition.as_ref(),
                    )
                    .map_err(|e| e.to_string())
                });
            match tier {
                Ok(tier) => {
                    let tier = Arc::new(tier);
                    match kind {
                        TierKind::Now => restored.now = Some(Tier::clone(&tier)),
                        TierKind::Default => restored.default = Some(Arc::clone(&tier)),
                    }
                    kept[usize::from(kind == TierKind::Default)] =
                        Some(Kept::new(tier, frames.to_vec()));
                }
                Err(e) => problems.push(format!("the {kind} tier: {e}")),
            }
        }
        if !problems.is_empty() {
            self.counts.unusable += 1;
            tracing::warn!(
                problems = problems.join("; "),
                "kokeWM does not use tiers of its copy of the policy's declarations"
            );
        }
        let [now, default] = kept;
        (restored, now, default)
    }

    /// A batch changed the rules or the effects at `now`: the copy is written a second later.
    pub(crate) fn changed(&mut self, now: MonoTime) {
        if self.writes.is_none() || self.held {
            return;
        }
        self.frozen = None;
        if self.due.is_none() {
            self.due = now.checked_add(self.coalesce).or(Some(now));
        }
    }

    /// Whether [`Self::see`] would look at declarations of `generation`: a write is due and
    /// they are not the ones it saw last (else the source's shaders need not be gathered).
    pub(crate) fn sees(&self, generation: u64) -> bool {
        self.writes.is_some()
            && !self.held
            && self.due.is_some()
            && self.seen_generation != Some(generation)
    }

    /// A batch of the batching window left the declarations `source`: the default tier they
    /// make is written by the window's write though a later batch of it leaves none (the
    /// default package declared by the launcher's own policy, then a policy without it:
    /// J-6365 (a), J-6296), each part of it as [`Self::poll`] keeps one from before.
    pub(crate) fn see(&mut self, source: DeclaredSource<'_>) {
        if !self.sees(source.generation) {
            return;
        }
        self.seen_generation = Some(source.generation);
        let before = self.seen.clone().or_else(|| self.default.clone());
        if let Some(tier) = self.default_of(source, before.as_deref()) {
            self.seen = Some(tier);
        }
    }

    /// The declarations are about to become kokeWM's own without a batch of the host's: a
    /// write that is due takes the tiers of `source` as they are now (the host's last).
    pub(crate) fn freeze(&mut self, source: DeclaredSource<'_>) {
        if self.due.is_some() && self.frozen.is_none() {
            self.frozen = Some((self.tiers_of(source), source.generation));
        }
    }

    /// Whether a host before the fourth stage speaks for the policy from now on (`held`), or
    /// one of the fourth stage does: while one before it speaks, [`Self::changed`] changes
    /// nothing (its batches declare nothing of the fourth stage, its reset leaves no tier), so
    /// that the copy keeps what the last host of the fourth stage left; a write due at its
    /// welcome goes with the tiers [`Self::freeze`] took (J-7744).
    pub(crate) fn hold(&mut self, held: bool) {
        self.held = held;
    }

    /// Whether [`Self::poll`] at `now` reads its source's tiers (a write due and not frozen):
    /// else the source's shaders need not be gathered (AU-6).
    pub(crate) fn reads_source(&self, now: MonoTime) -> bool {
        self.writes.is_some() && self.frozen.is_none() && self.due.is_some_and(|due| due <= now)
    }

    /// When [`Self::poll`] has work next (`None`: none).
    pub(crate) fn deadline(&self) -> Option<MonoTime> {
        self.writes.as_ref()?;
        match self.in_flight {
            None => self.due,
            Some((_, looked)) => {
                let next = looked.checked_add(self.coalesce).unwrap_or(looked);
                Some(self.due.map_or(next, |due| due.max(next)))
            }
        }
    }

    /// One loop's work at `now`: takes the writes that ended (the new default tier, if one
    /// was written), then sends the tiers of `source` (or the frozen ones) when they are due
    /// and no write is in flight.
    pub(crate) fn poll(&mut self, now: MonoTime, source: DeclaredSource<'_>) -> Option<Arc<Tier>> {
        let mut taken = None;
        while let Some(done) = self.writes.as_mut()?.done() {
            self.in_flight = None;
            if let Some(tier) = self.ended(done) {
                taken = Some(tier);
            }
        }
        if let Some((_, looked)) = &mut self.in_flight {
            *looked = now;
        } else if self.due.is_some_and(|due| due <= now) {
            self.due = None;
            let (tiers, generation) = match self.frozen.take() {
                Some(frozen) => frozen,
                None => (self.tiers_of(source), source.generation),
            };
            // The window closes: its tiers hold what it saw.
            self.seen = None;
            let same = self.sent.as_ref().is_some_and(|sent| *sent == tiers);
            if !same {
                self.send(now, tiers, generation);
            }
        }
        taken
    }

    /// The default tier: what kokeWM's own declarations fall back to.
    pub(crate) fn default_tier(&self) -> Option<&Arc<Tier>> {
        self.default.as_ref()
    }

    /// The keys of the shaders the copy's tiers name (CXM1-1): the default tier on disk (a
    /// failed write leaves it there), the one the batching window saw, and the tiers sent last
    /// or frozen for the due write, with the UI fills' keys they hold. The shaders' holder
    /// keeps these, so that each of those tiers draws and writes its shaders.
    pub(crate) fn shader_keys(&self) -> HashSet<[u8; 32]> {
        let sent = (self.sent.iter()).chain(self.frozen.as_ref().map(|(sent, _)| sent));
        let tiers = (self.default.iter().chain(&self.seen)).chain(
            sent.clone()
                .flat_map(|(now, default, _)| std::iter::once(now).chain(default)),
        );
        let mut keys: HashSet<[u8; 32]> = tiers.flat_map(|tier| tier.shader_keys()).collect();
        keys.extend(sent.flat_map(|(_, _, shaders)| shaders.iter().map(|shader| shader.key.0)));
        keys
    }

    /// A batch of a host of the fourth stage left `effects` and `overviews`: warned once a
    /// kokeWM when the copy holds no default tier (written, in flight, or seen by the due write:
    /// J-6310) and they hold no effect, or no overview mode, of the default package's mark
    /// (J-6911: its modes would not open without a host). Returns whether it warned.
    pub(crate) fn warn_no_default_tier(
        &mut self,
        effects: &EffectSet,
        overviews: &OverviewSet,
    ) -> bool {
        let on_its_way = self.in_flight.is_some()
            && self
                .sent
                .as_ref()
                .is_some_and(|(_, default, _)| default.is_some());
        if self.default.is_some() || self.seen.is_some() || on_its_way || self.warned_no_default {
            return false;
        }
        if !effects.has_default_package() {
            tracing::warn!(
                "the policy declares no default package and kokeWM's copy holds no default \
                 tier: without a host, kokeWM's effects run at once (declare the default \
                 package; warned once)"
            );
        } else if !overviews.has_default_package() {
            tracing::warn!(
                "the policy declares no overview mode of the default package and kokeWM's \
                 copy holds no default tier: without a host, no overview mode opens (declare \
                 the default package; warned once)"
            );
        } else {
            return false;
        }
        self.warned_no_default = true;
        true
    }

    fn tiers_of(&mut self, source: DeclaredSource<'_>) -> Sent {
        let now = Arc::new(
            Tier::now_of(source.rules, source.effects)
                .with_simulations(source.simulations.clone())
                .with_overviews(source.overviews.clone()),
        );
        // The default tier seen within the batching window comes before the one written
        // (J-6365 (a)).
        let before = self.seen.clone().or_else(|| self.default.clone());
        let default = self.default_of(source, before.as_deref());
        let mut keys: Vec<[u8; 32]> = now.shader_keys().collect();
        keys.extend(default.iter().flat_map(|tier| tier.shader_keys()));
        keys.extend(source.ui_shaders.fill_shader_keys());

        let shaders: Arc<[crate::app::shaders::copy::ShaderCopy]> = source
            .shaders
            .iter()
            .filter(|shader| keys.contains(&shader.key.0))
            .cloned()
            .collect();
        (now, default, shaders)
    }

    /// The default tier of `source`, each part of it the policy's leaves none of kept from
    /// `before`.
    fn default_of(
        &mut self,
        source: DeclaredSource<'_>,
        before: Option<&Tier>,
    ) -> Option<Arc<Tier>> {
        let sound_modes = self.sound_overviews(source.overviews);
        let condition = HeldShaders {
            condition: self.condition.as_ref(),
            shaders: source.shaders,
        };
        let effects = Tier::default_of(source.rules, source.effects, &condition).map(
            |(tier, refused)| {
                for (id, why) in &refused {
                    tracing::debug!(id, %why, "a default package's effect is not kept in the default tier");
                }
                tier
            },
        );
        // Each part keeps the default tier's before when the policy's leaves none of it (an
        // empty one would put its windows on its emergency path: at once, no wobble).
        let effects_part = effects.or_else(|| {
            before.map(|tier| Tier {
                simulations: SimulationSet::default(),
                overviews: OverviewSet::default(),
                ..tier.clone()
            })
        });
        let no_effects = EffectSet::default();
        let tier_effects = effects_part
            .as_ref()
            .map_or(&no_effects, |tier| &tier.effects);
        let simulations = Tier::default_simulations(source.simulations, tier_effects);
        // The part kept from before keeps only the rules the tier holds (CX8-6): a rule of an
        // effect the new effects part dropped is not written.
        let simulations = if simulations.has_default_package() {
            simulations
        } else {
            before.map_or_else(SimulationSet::default, |tier| {
                Tier::default_simulations(&tier.simulations, tier_effects)
            })
        };
        let modes = sound_modes;
        let modes = if modes.is_empty() {
            before.map_or_else(OverviewSet::default, |tier| tier.overviews.clone())
        } else {
            modes
        };
        let default = match effects_part {
            Some(tier) => Some(tier.with_simulations(simulations)),
            None if simulations.has_default_package() || !modes.is_empty() => {
                Some(Tier::default().with_simulations(simulations))
            }
            None => None,
        };
        default.map(|tier| Arc::new(tier.with_overviews(modes)))
    }

    /// The modes of `overviews` of the default package's mark that hold the condition; one
    /// that does not is warned of once its id and revision (the host's).
    fn sound_overviews(&mut self, overviews: &OverviewSet) -> OverviewSet {
        let marked = overviews.default_package();
        let mut kept = Vec::new();
        for mode in marked.shared() {
            match self.condition.overview(mode) {
                Ok(()) => kept.push(Arc::clone(mode)),
                Err(why) => {
                    if self.warned_overviews.insert((mode.id.0, mode.revision)) {
                        tracing::warn!(
                            id = mode.id.0,
                            revision = mode.revision,
                            %why,
                            "a default package's overview mode does not hold the default tier's \
                             condition: kokeWM's copy does not keep it"
                        );
                    }
                }
            }
        }
        OverviewSet::of(kept)
    }

    fn send(&mut self, now: MonoTime, tiers: Sent, generation: u64) {
        self.numbered += 1;
        let job = Job {
            number: self.numbered,
            generation,
            now: Arc::clone(&tiers.0),
            default: tiers.1.clone(),
            shaders: Arc::clone(&tiers.2),
        };
        let Some(writes) = self.writes.as_mut() else {
            return;
        };
        if writes.send(job) {
            self.in_flight = Some((self.numbered, now));
            self.sent = Some(tiers);
        } else {
            tracing::warn!("the declared copy's writer is gone: kokeWM writes no copy");
            self.disable();
        }
    }

    /// Takes a write that ended; the default tier it wrote, if one.
    fn ended(&mut self, done: Done) -> Option<Arc<Tier>> {
        match &done.written {
            None => {}
            Some(Ok(bytes)) => {
                self.counts.writes += 1;
                self.counts.bytes = *bytes;
            }
            Some(Err(e)) => {
                self.counts.failed += 1;
                self.sent = None;
                if !std::mem::replace(&mut self.warned_failed, true) {
                    tracing::warn!(%e, number = done.number, "kokeWM cannot write its copy of the policy's declarations");
                }
            }
        }
        for (kind, outcome) in [
            (TierKind::Now, &done.now),
            (TierKind::Default, &done.default),
        ] {
            match outcome {
                TierOutcome::TooLarge => {
                    self.counts.too_large += 1;
                    if self.overflows.insert((kind, done.generation)) {
                        tracing::warn!(
                            tier = %kind,
                            generation = done.generation,
                            "a tier of the policy's declarations is past the copy's cap: the copy keeps the one before"
                        );
                    }
                }
                TierOutcome::Unframed(why) => {
                    tracing::warn!(tier = %kind, %why, "a tier cannot be framed: the copy keeps the one before");
                }
                TierOutcome::Written | TierOutcome::Unchanged => {}
            }
        }
        if done.default == TierOutcome::Written {
            let written = self
                .sent
                .as_ref()
                .and_then(|(_, default, _)| default.clone());
            if let Some(tier) = &written {
                self.default = Some(Arc::clone(tier));
            }
            return written;
        }
        None
    }

    fn disable(&mut self) {
        self.writes = None;
        self.due = None;
        self.seen = None;
        self.frozen = None;
        self.in_flight = None;
        self.counts.disabled = true;
    }

    /// The counts (`kokectl effects status` shows them).
    pub(crate) fn counts(&self) -> CopyCounts {
        self.counts
    }
}

/// The writes of a writer that could not start: none ends.
struct Gone;

impl Writes for Gone {
    fn send(&mut self, _: Job) -> bool {
        false
    }

    fn done(&mut self) -> Option<Done> {
        None
    }
}

#[cfg(test)]
pub(crate) mod tests;

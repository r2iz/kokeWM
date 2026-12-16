// SPDX-License-Identifier: GPL-3.0-or-later
//! The policy's declared overview modes in the app (O1; m7-plan 4.6, 4.8, 4.11;
//! m7-stage4-freeze 1.4, 3): the contract's declarations in the scene model's terms
//! ([`contract`]), the set the modes come from ([`State::overview_declarations`]), kokeWM's
//! revisions of them and their checked copies with the CPU watch ([`OverviewModes`]), a mode's
//! frame on an output from the world as it is ([`world`]), and what `kokectl effects status`
//! tells of them. No mode opens yet and nothing draws one (O2, O3: today's four Rust modes are
//! the product's path until O4).
//!
//! | Where the modes come from | When |
//! |---|---|
//! | the policy's set (`declared`) | it holds a mode, or a host of the fourth stage speaks or declared it (its set: none declared, no mode). The set the host declared last stays while it is away and restarts, an empty one too (as the simulations', J-6485) |
//! | the copy's default tier (`default`) | the policy's set holds none and no host of the fourth stage speaks: a host of the second or third stage, none yet, GiveUp, the policy handed over (12 の 15 (a)) |
//! | none (`none`) | neither: no declared mode opens |
//!
//! kokeWM's revision of an id is as the effects' and the simulations' (J-6354): its first body
//! is revision 1, a body other than its last one the next (after a forget too), the same body
//! the same revision (a hot reload that declares it again). A batch's refusal of an id is kept
//! for `kokectl` until a later declaration of it is taken, it is forgotten, a reset forgets
//! everything or the set becomes kokeWM's own (a give-up, a host before the fourth stage), and
//! told only while the modes come from the policy's set (not while it is handed over; the set
//! keeps the body before the batch, J-6351). At most `REFUSALS_CAP` refusals stay, the oldest
//! of ids outside the set let go first (a host that refuses under fresh ids does not grow
//! them), each detail cut to `REFUSAL_DETAIL_BYTES` (CX10-1).

use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

use koke_ipc::reply;
use koke_policy::contract::{
    Command, DeclareOverview, FromPolicy, OverviewBody, OverviewModeId, RefusedDeclaration,
};
use koke_policy::overview::OverviewChange;
use koke_policy::wire::Encoder;
use sha2::{Digest as _, Sha256};

use super::declared::check::DeclaredMode;
use super::declared::facts::{DrawPath, draw_paths};
use super::declared::mode::Source;
use super::declared::watch::OverviewWatch;
use crate::app::State;
use crate::app::declared_copy::DeclaredCopy;
use crate::app::policy::declarations::overviews::OverviewSet;
use crate::fx::CpuMeter;
use crate::fx::cpu_watch::{Stop, WindowStatus};

pub(crate) mod contract;
#[cfg(test)]
pub(crate) mod sample;
mod world;

#[cfg(test)]
pub(crate) use super::declared::mode::{ItemId, View};
#[cfg(test)]
pub(crate) use world::FrameReads;
pub(crate) use world::{ItemOrder, ModeFrame, OpenState};

/// Where the modes come from (the module's table).
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum ModeSource {
    /// The policy's set.
    Declared,
    /// The copy's default tier.
    Default,
    /// Neither: no declared mode opens.
    None,
}

impl ModeSource {
    /// Its name, as `kokectl effects status` tells it.
    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::Declared => "declared",
            Self::Default => "default",
            Self::None => "none",
        }
    }
}

/// kokeWM's revisions of the declared modes, their checked copies of the set the modes come
/// from, the batches' refusals and the CPU watch of the modes.
#[derive(Debug)]
pub(crate) struct OverviewModes {
    revisions: BTreeMap<u32, Revision>,
    held: BTreeMap<u32, Rc<DeclaredMode>>,
    followed: Option<Followed>,
    /// The last refusal of each id's declaration still standing: the batch it came in and
    /// its detail.
    refused: BTreeMap<u32, (u64, String)>,
    batches: u64,
    watch: OverviewWatch,
    meter: Rc<dyn CpuMeter>,
    sets: u64,
}

impl Default for OverviewModes {
    fn default() -> Self {
        Self {
            revisions: BTreeMap::new(),
            held: BTreeMap::new(),
            followed: None,
            refused: BTreeMap::new(),
            batches: 0,
            watch: OverviewWatch::default(),
            meter: Rc::new(crate::app::effects::declared::ThreadMeter),
            sets: 0,
        }
    }
}

/// The generation of the policy's declarations, the set the modes come from and where it
/// came from, as they were taken.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
struct Followed {
    generation: u64,
    /// The default tier's address (0: the policy's set, or none).
    key: usize,
    source: ModeSource,
}

#[derive(Debug)]
struct Revision {
    count: u64,
    /// The digest of its last body (`None`: one that could not be framed, never the same).
    digest: Option<[u8; 32]>,
    /// It could not be checked (warned once a revision).
    refused: bool,
    /// The latest set it was in.
    seen: u64,
}

/// How many ids' revisions kokeWM remembers at most, past those it holds.
const REVISIONS_CAP: usize = 1024;

/// How many ids' refusals kokeWM keeps for `kokectl` at most (the set's own ids' are never let
/// go: at most 16).
const REFUSALS_CAP: usize = 1024;

/// The bytes of a refusal's detail kokeWM keeps for `kokectl` at most.
const REFUSAL_DETAIL_BYTES: usize = 512;

impl OverviewModes {
    /// The checked mode `id` of the set taken last, if it holds it.
    pub(crate) fn held(&self, id: OverviewModeId) -> Option<&Rc<DeclaredMode>> {
        self.held.get(&id.0)
    }

    /// The ids of the modes it holds.
    pub(crate) fn held_ids(&self) -> Vec<OverviewModeId> {
        self.held.keys().map(|&id| OverviewModeId(id)).collect()
    }

    /// Whether `mode` (its revision) may open: the CPU watch has not stopped it.
    pub(crate) fn may_open(&self, mode: &DeclaredMode) -> bool {
        self.watch.may_open(mode)
    }

    /// The meter the modes' evaluations are timed on (the main thread's CPU clock; the tests'
    /// own).
    #[cfg(test)]
    pub(crate) fn set_meter(&mut self, meter: Rc<dyn CpuMeter>) {
        self.meter = meter;
    }

    /// A batch's overview `changes` were taken, with the app's `refused` among them: the
    /// refusals standing for `kokectl` (the module's last paragraph), those of ids outside
    /// the set (`in_set`) kept up to [`REFUSALS_CAP`].
    fn batch(
        &mut self,
        changes: &[OverviewChange],
        refused: &[RefusedDeclaration],
        in_set: impl Fn(u32) -> bool,
    ) {
        self.batches += 1;
        for change in changes {
            match change {
                OverviewChange::Reset => self.refused.clear(),
                OverviewChange::Declare { declare, .. } => {
                    self.refused.remove(&declare.id.0);
                }
                OverviewChange::Refused { id, why, .. } => {
                    self.remember_refusal(id.0, why.to_string());
                }
            }
        }
        for refusal in refused {
            if let Some(id) = refusal.declared_id {
                self.remember_refusal(id, refusal.detail.clone());
            }
        }
        let over = self.refused.len().saturating_sub(REFUSALS_CAP);
        if over > 0 {
            let mut oldest: Vec<(u64, u32)> = (self.refused.iter())
                .filter(|&(&id, _)| !in_set(id))
                .map(|(&id, &(batch, _))| (batch, id))
                .collect();
            oldest.sort_unstable();
            for (_, id) in oldest.into_iter().take(over) {
                self.refused.remove(&id);
            }
        }
    }

    /// The last refusal of `id`'s declaration is `detail` (cut to [`REFUSAL_DETAIL_BYTES`]),
    /// in this batch.
    fn remember_refusal(&mut self, id: u32, mut detail: String) {
        if detail.len() > REFUSAL_DETAIL_BYTES {
            let mut end = REFUSAL_DETAIL_BYTES;
            while !detail.is_char_boundary(end) {
                end -= 1;
            }
            detail.truncate(end);
        }
        self.refused.insert(id, (self.batches, detail));
    }

    /// Takes `set` (its modes checked once a revision; one that does not check warned of once
    /// a revision and left out), keeping the revisions of the ids `keep` keeps.
    fn take(&mut self, set: &OverviewSet, keep: impl Fn(u32) -> bool) {
        self.sets += 1;
        let mut held = BTreeMap::new();
        for declare in set.iter() {
            let Some(body) = &declare.body else {
                continue;
            };
            let id = declare.id.0;
            let (revision, refused) = self.revision_of(id, body);
            if let Some(mode) = self.held.remove(&id).filter(|m| m.revision == revision) {
                held.insert(id, mode);
                continue;
            }
            if refused {
                continue;
            }
            match contract::checked(declare, revision) {
                Ok(mode) => {
                    if keys_alone(body) {
                        tracing::warn!(
                            id,
                            revision,
                            "a declared overview mode's key entry names no config action: no key \
                             opens it (kokeWM opens a mode by the config.toml [bindings] name its \
                             config_action gives)"
                        );
                    }
                    held.insert(id, Rc::new(mode));
                }
                Err(error) => {
                    tracing::warn!(
                        id,
                        revision,
                        %error,
                        "a declared overview mode kokeWM cannot run: it does not open"
                    );
                    if let Some(r) = self.revisions.get_mut(&id) {
                        r.refused = true;
                    }
                }
            }
        }
        self.held = held;
        let over = self.revisions.len().saturating_sub(REVISIONS_CAP);
        if over > 0 {
            let mut oldest: Vec<(u64, u32)> = (self.revisions.iter())
                .filter(|&(&id, _)| !self.held.contains_key(&id) && !keep(id))
                .map(|(&id, r)| (r.seen, id))
                .collect();
            oldest.sort_unstable();
            for (_, id) in oldest.into_iter().take(over) {
                self.revisions.remove(&id);
            }
        }
    }

    /// The revision of `id`'s `body`, and whether it was refused before.
    fn revision_of(&mut self, id: u32, body: &OverviewBody) -> (u64, bool) {
        let digest = digest(body);
        let seen = self.sets;
        let revision = self.revisions.entry(id).or_insert(Revision {
            count: 0,
            digest: None,
            refused: false,
            seen,
        });
        revision.seen = seen;
        if revision.count == 0 || digest.is_none() || revision.digest != digest {
            revision.count += 1;
            revision.digest = digest;
            revision.refused = false;
        }
        (revision.count, revision.refused)
    }
}

/// Whether `body` opens by keys with no config.toml action naming it: nothing opens it then
/// (`open::chain`'s rule; J-6796).
fn keys_alone(body: &OverviewBody) -> bool {
    body.entry.as_ref().is_some_and(|entry| {
        matches!(entry.kind, koke_policy::contract::OverviewOpener::Key(_))
            && entry.config_action.is_none()
    })
}

/// The digest of `body` as the wire frames it (`None`: it does not frame). The host's
/// revision and the mark are not the body's.
fn digest(body: &OverviewBody) -> Option<[u8; 32]> {
    let declare = DeclareOverview {
        id: OverviewModeId(0),
        body: Some(body.clone()),
        default_package: false,
        revision: 1,
    };
    let frame = Encoder::default()
        .encode(FromPolicy::Commands(vec![Command::DeclareOverview(
            Box::new(declare),
        )]))
        .ok()?;
    Some(Sha256::digest(&frame).into())
}

/// Whether `declare` may be in the copy's default tier past its mark (m7-plan 4.8; J-6684):
/// it maps and checks as the policy's set takes it, and holds the condition
/// (`declared::sound`) with config.toml's defaults (the copy is the same whatever the user's
/// configuration). Else why not.
pub(crate) fn sound_for_default_tier(declare: &DeclareOverview) -> Result<(), String> {
    let mode = contract::checked(declare, 1).map_err(|refusal| refusal.to_string())?;
    let config = world::ConfigNow::of(&crate::config::Config::default());
    super::declared::sound::sound(&Rc::new(mode), &config).map_err(|why| why.to_string())
}

/// The name of `source` as `kokectl` tells it.
fn source_name(source: Source) -> &'static str {
    match source {
        Source::GroupGrid => "group_grid",
        Source::GroupRow => "group_row",
        Source::OutputWindows => "output_windows",
        Source::ShownOutputWindows => "shown_output_windows",
    }
}

/// The name of `path` as `kokectl` tells it (the heavy effect whose trial and budget it
/// passes).
fn path_name(path: DrawPath) -> &'static str {
    match path {
        DrawPath::Expo => "expo",
        DrawPath::Cube => "cube",
        DrawPath::Switcher => "switcher",
    }
}

impl State {
    /// The set the modes come from now, and where it comes from (the module's table).
    pub(crate) fn overview_declarations(&self) -> (&OverviewSet, ModeSource) {
        let policy = self.policy.declarations().overviews();
        let speaks_fourth = self
            .policy_host_version()
            .is_some_and(|version| version >= 4);
        let declared = self.policy.declarations().fourth_stage_declared_overviews();
        if !policy.is_empty() || speaks_fourth || declared {
            return (policy, ModeSource::Declared);
        }
        match (self.policy.declared_copy.as_ref())
            .and_then(DeclaredCopy::default_tier)
            .filter(|tier| !tier.overviews.is_empty())
        {
            Some(tier) => (&tier.overviews, ModeSource::Default),
            None => (policy, ModeSource::None),
        }
    }

    /// The declared modes, if they changed since they were taken last (a batch, a hand-over or
    /// hand-back, a give-up, a welcome, the copy read at the start, a new default tier):
    /// kokeWM counts their revisions and checks the new ones.
    pub(crate) fn follow_declared_overviews(&mut self) {
        let generation = self.policy.declarations().generation();
        let (set, source) = self.overview_declarations();
        let key = match source {
            ModeSource::Default => std::ptr::from_ref(set).addr(),
            ModeSource::Declared | ModeSource::None => 0,
        };
        let followed = Followed {
            generation,
            key,
            source,
        };
        if self.declared_overviews.followed == Some(followed) {
            return;
        }
        let set = set.clone();
        // The default tier's ids and the ones the watch stopped or watches keep their
        // revisions (J-6354).
        let mut kept: BTreeSet<u32> = (self.policy.declared_copy.as_ref())
            .and_then(DeclaredCopy::default_tier)
            .map(|tier| tier.overviews.iter().map(|m| m.id.0).collect())
            .unwrap_or_default();
        kept.extend(self.declared_overviews.watch.watched());
        let modes = &mut self.declared_overviews;
        modes.followed = Some(followed);
        modes.take(&set, |id| kept.contains(&id));
        self.overview_declared_set_changed();
        self.follow_switcher_keys();
    }

    /// The policy's set is kokeWM's own now (a give-up, a host before the fourth stage): the
    /// refusals of its declarations are no longer told.
    pub(crate) fn forget_overview_refusals(&mut self) {
        self.declared_overviews.refused.clear();
    }

    /// A batch of the policy's took `changes` (koke-policy's), the app refusing `refused`
    /// among them.
    pub(crate) fn overviews_batch(
        &mut self,
        changes: &[OverviewChange],
        refused: &[RefusedDeclaration],
    ) {
        let set = self.policy.declarations().overviews();
        let in_set = |id: u32| set.mode(OverviewModeId(id)).is_some();
        self.declared_overviews.batch(changes, refused, in_set);
    }

    /// The declared modes kokeWM holds now and the refusals standing (those of the policy's
    /// set, while the modes come from it), as `kokectl effects status` tells them, by id.
    pub(crate) fn overview_modes_status(&self) -> Vec<reply::OverviewModeState> {
        let (set, source) = self.overview_declarations();
        let modes = &self.declared_overviews;
        let policy_s = source == ModeSource::Declared;
        let refused = |id: u32| {
            (modes.refused.get(&id))
                .filter(|_| policy_s)
                .map(|(_, detail)| detail.clone())
        };
        let mut ids: BTreeSet<u32> = set.iter().map(|d| d.id.0).collect();
        if policy_s {
            ids.extend(modes.refused.keys().copied());
        }
        ids.into_iter()
            .map(|id| {
                let declare = set.mode(OverviewModeId(id));
                let mode = modes.held.get(&id);
                reply::OverviewModeState {
                    id,
                    revision: mode.map(|m| m.revision),
                    default_package: declare.is_some_and(|d| d.default_package),
                    source: mode
                        .map(|m| source_name(m.properties.source).to_owned())
                        .unwrap_or_default(),
                    draw_paths: mode
                        .map(|m| {
                            draw_paths(m.properties.source, &m.templates)
                                .into_iter()
                                .map(|p| path_name(p).to_owned())
                                .collect()
                        })
                        .unwrap_or_default(),
                    refused: refused(id),
                    stopped: mode
                        .filter(|m| !modes.watch.may_open(m))
                        .map(|_| "cpu".to_owned()),
                    open: self.declared_open_status(id),
                }
            })
            .collect()
    }

    /// Where mode `id` is open, as `kokectl effects status` tells it (its output's name and
    /// phase), if it is.
    fn declared_open_status(&self, id: u32) -> Option<reply::OverviewModeOpen> {
        let (mode, output) = self.overview_shown()?;
        if mode != super::Mode::Declared(id) {
            return None;
        }
        let phase = match self.overview_phase() {
            super::Phase::Inactive => return None,
            super::Phase::Opening => "opening",
            super::Phase::Active => "active",
            super::Phase::Closing(_) => "closing",
        };
        Some(reply::OverviewModeOpen {
            output: self
                .outputs
                .get(output)
                .map(|entry| entry.output.name())
                .unwrap_or_default(),
            phase: phase.to_owned(),
        })
    }

    /// Where the modes come from now: `declared`, `default`, `emergency` (neither, kokeWM's
    /// built-ins retired: no overview mode opens, m7-plan 4.8) or `none` (neither, today's
    /// Rust modes standing in: the tests' fixtures). A stage-4 host's welcome alone declares
    /// nothing: until a batch of its declares modes, its empty set is told as neither, as the
    /// keys act (J-7033).
    pub(crate) fn overview_source_name(&self) -> &'static str {
        let (set, declared) = self.overview_declarations();
        let welcomed_only = declared == ModeSource::Declared
            && set.is_empty()
            && !self.policy.declarations().fourth_stage_declared_overviews();
        let source = if welcomed_only {
            ModeSource::None
        } else {
            declared
        };
        match source {
            ModeSource::None if !self.built_in_modes_stand_in() => "emergency",
            source => source.name(),
        }
    }

    /// The modes the CPU watch stopped, as `kokectl effects status` tells them.
    pub(crate) fn overview_cpu_stops(&self) -> Vec<Stop> {
        self.declared_overviews.watch.stops()
    }

    /// The modes' CPU watch's windows that hold frames now.
    pub(crate) fn overview_cpu_windows(&self) -> Vec<WindowStatus> {
        self.declared_overviews.watch.windows()
    }

    /// The configuration was read again, or `kokectl effects reset` named no effect: the modes
    /// the CPU watch stopped may open again.
    pub(crate) fn reset_overview_watch(&mut self) {
        self.declared_overviews.watch.reset();
        self.follow_switcher_keys();
    }
}

/// The GPU tests' own modes.
#[cfg(all(test, feature = "gpu-tests"))]
impl State {
    /// Holds `mode` (built in the app's model by a test) as one of the set the modes come
    /// from: it opens as a declared one does, until the policy's declarations change.
    pub(crate) fn hold_declared_overview(&mut self, mode: Rc<DeclaredMode>) {
        self.follow_declared_overviews();
        self.declared_overviews.held.insert(mode.id, mode);
    }
}

#[cfg(test)]
mod tests;

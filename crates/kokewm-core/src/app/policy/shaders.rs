// SPDX-License-Identifier: GPL-3.0-or-later
//! The shaders the policy declares (version 4; m7-plan 4.7, G3; freeze table 1.5): each
//! `DeclareShader` goes to the connection's table (`app::shaders::declared`), which refuses it
//! at once (`DeclarationsRefused(SHADER, …)`, a refusal remembered for its key:
//! `ShaderRejected`) or has it checked; the checks' refusals are told once a loop
//! ([`State::follow_policy_shaders`]). The effects that name a shader are checked against the
//! table ([`KnownShaders`]). A host's reset of its declarations makes the table forget the keys
//! they no longer draw with ([`State::forget_unnamed_policy_shaders`]).
//!
//! The declared effects draw their shaders (wave G's JOIN): once a loop
//! ([`State::follow_shader_pipelines`]) the ready shaders the effects name (each effect's own,
//! or until it is ready the one it named before: J-7229) are the pipelines wanted; the
//! pipelines' refusals reach the host as `ShaderRejected` by the original key (J-7273); and
//! whenever a pipeline lands or leaves, the renderer's frames get the generation's lookup
//! anew and the outputs are damaged. A window an effect draws with a shader gets its
//! [`ShaderDrawn`] ([`State::user_shader_drawn`]): the pipeline and the user values.
//!
//! G5 wires the trials and the watch into that draw: a shader
//! draws once its pipeline is built, the user watch did not send it back, and its trial lets it
//! (its first draw with this build writes its marker first; without the trial directory no
//! user's shader draws). The trial records' quarantine is the table's whenever it changes
//! ([`State::follow_shader_quarantine`]: at the start, after a loss, after `kokectl effects
//! reset`), so a quarantined shader is refused `QUARANTINED` and draws its fallback, and a
//! loss during a trial tells the host so. `kokectl effects status` reads each shader's live
//! state here ([`State::shader_rows`]).

use std::collections::{BTreeMap, HashSet};
use std::rc::Rc;

use koke_policy::contract::{DeclareShader, Event, ShaderKind as WireKind};
use koke_render::ops::UserValues;
use koke_render::{UserDrawKey, UserPipelineLookup};
use koke_time::Clock as _;

use super::declarations::effects::KnownShaders;
use crate::app::State;
use crate::app::declared_copy::FillShaderKeys as _;
use crate::app::ipc::shaders::{Pipeline, ShaderRow, ShaderStatus, rejection_name};
use crate::app::shaders::copy::ShaderCopy;
use crate::app::shaders::declared::{DeclaredShaders, DrawnShader, Readout, Told, Wake};
use crate::app::shaders::lookup::ReadyPipelines;
use crate::app::shaders::pipelines::{MakerFor, MakerPlace, Need};
use crate::app::shaders::source::{ShaderKey, ShaderKind};
use crate::fx::{ShaderDrawn, ShaderLook};
use crate::input::OutputId;
use crate::vk_smithay::VkRenderer;

/// The pipeline a ready shader draws with: its checked words' and its kind's vertex stage.
fn draw_key(drawn: &DrawnShader) -> UserDrawKey {
    UserDrawKey {
        shader: drawn.shader.output_sha256,
        vertex: drawn.kind.vertex(),
    }
}

/// The pipeline a copy's shader draws with: its checked words' and its kind's vertex stage.
fn copy_draw_key(shader: &ShaderCopy) -> UserDrawKey {
    UserDrawKey {
        shader: shader.words_sha256,
        vertex: shader.kind.vertex(),
    }
}

/// The shader each declared effect names, by the effect's id, and the one it named before:
/// what draws until the new one is ready (m7-plan 4.9; J-7229).
#[derive(Debug, Default)]
pub(crate) struct NamedShaders {
    current: BTreeMap<u32, ShaderKey>,
    previous: BTreeMap<u32, ShaderKey>,
}

impl NamedShaders {
    /// The effects name `named` now (by id): a key that changed keeps the one before.
    fn follow(&mut self, named: BTreeMap<u32, ShaderKey>) {
        for (id, key) in &named {
            if let Some(before) = self.current.get(id).filter(|before| *before != key) {
                self.previous.insert(*id, *before);
            }
        }
        self.previous.retain(|id, _| named.contains_key(id));
        self.current = named;
    }

    /// The key effect `id` named before its current one, if any.
    fn previous(&self, id: u32) -> Option<&ShaderKey> {
        self.previous.get(&id)
    }

    /// The keys the effects name now and those they named before.
    fn keys(&self) -> impl Iterator<Item = ShaderKey> + '_ {
        self.current.values().chain(self.previous.values()).copied()
    }
}

impl KnownShaders for DeclaredShaders {
    fn kind_of(&self, key: &[u8]) -> Option<WireKind> {
        let key = ShaderKey(key.try_into().ok()?);
        self.kind(&key).map(|kind| match kind {
            ShaderKind::WindowPlane => WireKind::WindowPlane,
            ShaderKind::WindowMesh => WireKind::WindowMesh,
            ShaderKind::UiFill => WireKind::UiFill,
        })
    }
}

impl State {
    /// The policy host declared `shader`: the table takes it, or the host is told why not.
    pub(super) fn policy_shader_declared(&mut self, shader: DeclareShader) {
        match self.policy.shaders.declare(shader) {
            None => {}
            Some(Told::Refused(refused)) => {
                tracing::debug!(
                    detail = refused.detail,
                    "refusing a shader the policy declared"
                );
                self.tell_policy_event(Event::DeclarationsRefused(vec![refused]));
            }
            Some(Told::Rejected(rejected)) => {
                self.tell_policy_event(Event::ShaderRejected(rejected));
            }
        }
    }

    /// Once a loop: the host is told of each shader the checks refused since the last time.
    pub(crate) fn follow_policy_shaders(&mut self) {
        for rejected in self.policy.shaders.follow() {
            self.tell_policy_event(Event::ShaderRejected(rejected));
        }
        // A shader the effects may name became ready: the copy keeps it (J-7227), written
        // only while a host speaks; kokeWM's own declarations never replace the host's tiers
        // (CX17-2: the hand-back writes again).
        let readied = self.policy.shaders.take_readied();
        if readied && self.policy_host_speaks() {
            self.declared_copy_changed();
        }
    }

    /// Wakes the loop with `wake` once a shader's check answered or a pipeline's blob came.
    pub(crate) fn set_policy_shader_wake(&mut self, wake: Wake) {
        self.policy.pipelines.set_wake(Wake::clone(&wake));
        self.policy.shaders.set_wake(wake);
    }

    /// The pipeline helper keeps its blobs and records in the state directory of the session
    /// `cfg` launches, for its build (m7-plan 4.7; the trial markers' build id).
    pub(crate) fn place_shader_pipelines(&mut self, cfg: &crate::app::cli::LaunchConfig) {
        use crate::app::trial::{BuildId, ExeStamp};
        let build = BuildId::of(&cfg.build_id, ExeStamp::of_self).map_or_else(
            || crate::app::trial::UNKNOWN.to_owned(),
            |b| b.as_str().to_owned(),
        );
        self.policy.pipelines.set_place(MakerPlace {
            state: cfg.dirs.state.clone(),
            build,
        });
    }

    /// `kokectl effects reset` (no name): the records of the shaders past the pipeline helper's
    /// budget are forgotten, so that the next start tries them again (AU-3).
    pub(crate) fn forget_shader_compile_budget(&self) {
        let _ = self.policy.pipelines.forget_compile_budget();
    }

    /// Once a loop, with the renderer `vk`: the pipelines the declared effects want, the
    /// helper's and the worker's results, the refusals told, and the frames' lookup anew when
    /// a pipeline landed or left (the module documentation).
    pub(crate) fn follow_shader_pipelines(&mut self, vk: &mut VkRenderer) {
        let has_running = self.fx.has_running_shaders();
        if self.policy.shaders.is_empty()
            && self.policy.pipelines.wanted_keys().next().is_none()
            && !has_running
        {
            return;
        }
        let maker = MakerFor {
            driver: vk.gpu().cache_identity(),
            node: vk.main_device(),
        };
        let generation = vk.gpu().epoch().get();
        let key = (
            self.policy.shaders.change_generation(),
            self.transition_set_key(),
            self.policy.declarations().generation(),
            self.ui_paint.fill_shaders_generation(),
            generation,
            maker.node,
        );
        if !has_running
            && self.policy.running.is_empty()
            && self.policy.last_pipelines_key == Some(key)
            && self
                .policy
                .pipelines
                .is_settled(vk.user_pipelines(), generation, maker)
        {
            return;
        }
        let mut needs = self.shader_needs();
        // G6: the decorations' shader fills want their pipelines too (the same lookup).
        needs.extend(self.fill_shader_needs());
        self.policy.pipelines.set_wanted(needs);
        let followed = self
            .policy
            .pipelines
            .follow(vk.user_pipelines_mut(), generation, maker);
        for (key, rejected) in followed.refused {
            if let Some(told) = self.policy.shaders.refuse_pipeline(key, rejected) {
                self.tell_policy_event(Event::ShaderRejected(told));
            }
        }
        if followed.changed {
            let table = vk.user_pipelines();
            let ready = ReadyPipelines::of(&self.policy.pipelines, |key| table.get(key).cloned());
            self.set_built_pipelines(ready.keys().copied().collect());
            let lookup = (!ready.is_empty()).then(|| Rc::new(ready) as Rc<dyn UserPipelineLookup>);
            vk.set_user_pipelines(lookup);
            self.redraw_moved();
        }
        self.policy.last_pipelines_key = if !has_running && self.policy.running.is_empty() {
            Some(key)
        } else {
            None
        };
    }

    /// The ready shaders the declared effects (the set the transitions choose from) and the
    /// effects under way draw with: each one's own, and the one it named before until its own
    /// pipeline is built (m7-plan 4.9: until the pipeline is ready, the previous generation;
    /// CXR2-1); an effect under way keeps the shader it started with until it ends, whatever
    /// is declared after it (CXR2-2, CXR3-2).
    pub(in crate::app::policy) fn shader_needs(&mut self) -> Vec<Need> {
        let named = self.effect_shaders();
        // The keys before are taken first: an effect that names a new key draws its old one.
        self.policy.named.follow(named.clone());
        self.policy.running = (self.fx.running_shader_keys().into_iter())
            .map(|(id, key)| (id, ShaderKey(key)))
            .collect();
        let declared = named.iter().map(|(id, key)| (*id, *key, false));
        let running = (self.policy.running.iter()).map(|(id, key)| (*id, *key, true));
        declared
            .chain(running)
            .flat_map(|(id, key, started)| self.shader_candidates(id, &key, started))
            .map(|drawn| Need {
                key: drawn.key,
                kind: drawn.kind,
                shader: drawn.shader,
            })
            .collect()
    }

    /// The shader each effect of the set the transitions choose from names, by the effect's id.
    fn effect_shaders(&self) -> BTreeMap<u32, ShaderKey> {
        (self.transition_declarations().1.iter())
            .filter_map(|declare| {
                let shader = declare.body.as_ref()?.shader.as_ref()?;
                Some((
                    declare.id.0,
                    ShaderKey(shader.key.as_slice().try_into().ok()?),
                ))
            })
            .collect()
    }

    /// The host's batch reset its declarations (the final freeze's A2, J-7498): the
    /// connection's shaders keep the keys the declarations draw with (the effects' own and,
    /// for one whose key changed, the one it named before: m7-plan 4.9, J-7229; the UI's fills;
    /// the effects under way: CXR2-2) and those being checked; the others are forgotten, so a
    /// hot reload's versions do not fill the connection's 64.
    pub(in crate::app::policy) fn forget_unnamed_policy_shaders(&mut self) {
        let named = self.effect_shaders();
        self.policy.named.follow(named);
        let keep = self.shaders_drawn_with();
        self.policy.shaders.forget_unnamed(&keep);
    }

    /// The keys the declarations draw with: the effects' own and, for one whose key changed,
    /// the one it named before (as last followed, with those named now), the UI's fills, the
    /// fills painted, and the effects under way (CXR2-2).
    fn shaders_drawn_with(&self) -> HashSet<ShaderKey> {
        let mut keys: HashSet<ShaderKey> = self.policy.named.keys().collect();
        keys.extend(self.effect_shaders().into_values());
        let running = self.fx.running_shader_keys().into_iter();
        keys.extend(running.map(|(_, key)| ShaderKey(key)));
        let ui = self.policy.declarations().ui().fill_shader_keys();
        keys.extend(
            ui.into_iter()
                .chain(self.ui_paint.fill_shaders())
                .map(ShaderKey),
        );
        keys
    }

    /// The copy took a new default tier (CXM1-1): it keeps the shaders its tiers and the
    /// declarations draw with alone, and the ready ones of those are re-read into it, so that
    /// its effects draw them when no host declares them (after a give-up as after a restart:
    /// J-7335). A long hot reload's versions do not pile up in it.
    pub(crate) fn copy_took_tier(&mut self) {
        let mut needed = self.shaders_drawn_with();
        if let Some(copy) = &self.policy.declared_copy {
            needed.extend(copy.shader_keys().into_iter().map(ShaderKey));
        }
        self.policy.shaders.retain_copies(&needed);
        let mut shaders = self.copy_shaders();
        shaders.retain(|shader| needed.contains(&shader.key));
        self.policy.shaders.reread_copies(&shaders);
    }

    /// The shaders effect `id` naming `key` (an effect under way that `started` with it, or a
    /// declared one) may draw with, in the order they are tried: its own once ready, then,
    /// while its own pipeline is not built, the one the effect named before, once ready. None
    /// for its fallback (of a UI fill: no window draws one).
    fn shader_candidates(&self, id: u32, key: &ShaderKey, started: bool) -> Vec<DrawnShader> {
        let shaders = &self.policy.shaders;
        let own = shaders.ready(key, started);
        if own
            .as_ref()
            .is_some_and(|own| own.kind == ShaderKind::UiFill)
        {
            return Vec::new();
        }
        let own_built =
            (own.as_ref()).is_some_and(|own| self.policy.built.contains(&draw_key(own)));
        let before = match self.policy.named.previous(id) {
            Some(before) if !own_built && before != key => shaders.ready(before, started),
            _ => None,
        };
        let before = before.filter(|before| before.kind != ShaderKind::UiFill);
        own.into_iter().chain(before).collect()
    }

    /// How a window an effect draws with the shader `look` names is drawn by it: `None` while
    /// the effect draws its fallback (the shader is not ready, refused, of a UI fill, or has
    /// more values than its kind takes). The draw path asks [`Self::user_shader_drawn`].
    #[cfg(test)]
    pub(crate) fn shader_drawn(&self, look: &ShaderLook) -> Option<ShaderDrawn> {
        self.shader_drawing(look).map(|(_, drawn)| drawn)
    }

    /// How the shader `look` names draws, with the original key of the shader that draws (the
    /// effect's own, or the one it named before): `None` while the effect draws its fallback
    /// (the shader is not ready, refused, quarantined, of a UI fill, or has more values than its
    /// kind takes).
    fn shader_drawing(&self, look: &ShaderLook) -> Option<(ShaderKey, ShaderDrawn)> {
        let key = ShaderKey(look.key);
        let started = self.policy.running.contains(&(look.effect, key));
        let candidates = self.shader_candidates(look.effect, &key, started);
        // The first whose pipeline is built draws; until one is, the first is asked for.
        let drawn = (candidates.iter())
            .find(|drawn| self.policy.built.contains(&draw_key(drawn)))
            .or(candidates.first())?;
        let pipeline = draw_key(drawn);
        let values = UserValues::packed(&look.values, &[], pipeline.vertex)?;
        Some((drawn.key, ShaderDrawn { pipeline, values }))
    }

    /// How `output`'s scene that is being made draws a window an effect draws with the shader
    /// `look` names: its pipeline and values once its pipeline is built, the user watch did not
    /// send it back and its trial lets it (its first draw writes its marker); its submission
    /// is recorded as using it. `None`: the fallback draws.
    pub(crate) fn user_shader_drawn(
        &mut self,
        output: OutputId,
        look: &ShaderLook,
    ) -> Option<ShaderDrawn> {
        let (key, drawn) = self.shader_drawing(look)?;
        if !self.policy.built.contains(&drawn.pipeline) {
            return None;
        }
        let now = self.clock.now();
        self.admit_shader_drawn(output, key.0, drawn.pipeline, now)
            .then_some(drawn)
    }

    /// Whether effect `effect`, starting now with the shader of `key`, draws with it (A11, the
    /// start's decision): the first of its candidates whose pipeline is built in this
    /// generation (its own, or until that one is built the one it named before) is not sent
    /// back by the user watch and its trial would let it draw (no marker written).
    pub(crate) fn user_shader_draws_now(&self, effect: u32, key: [u8; 32]) -> bool {
        let key = ShaderKey(key);
        let started = self.policy.running.contains(&(effect, key));
        let candidates = self.shader_candidates(effect, &key, started);
        (candidates.iter())
            .find(|drawn| self.policy.built.contains(&draw_key(drawn)))
            .is_some_and(|drawn| self.effects.may_admit_shader(drawn.key.0))
    }

    /// The table follows the trial records' quarantine: the host is told `QUARANTINED` of
    /// each shader newly in it (a loss during its trial), and what a released one draws comes
    /// back.
    pub(crate) fn follow_shader_quarantine(&mut self) {
        let keys = self
            .effects
            .quarantined_shaders()
            .into_iter()
            .map(ShaderKey);
        let change = self.policy.shaders.follow_quarantine(keys);
        for told in change.told {
            self.tell_policy_event(Event::ShaderRejected(told));
        }
        if change.released {
            self.redraw_moved();
        }
    }

    /// The renderer's frames find `built` built now; those built for the first time on this
    /// machine let the copy hold their shaders (m7-plan 4.8), and it is written again.
    fn set_built_pipelines(&mut self, built: std::collections::HashSet<UserDrawKey>) {
        let before = self.policy.ever_built.len();
        self.policy.ever_built.extend(built.iter().copied());
        self.policy.built = built;
        if self.policy.ever_built.len() != before && self.policy_host_speaks() {
            self.declared_copy_changed();
        }
    }

    /// The copy's shaders read at the start were built once on this machine (their copy was
    /// written once their pipelines were: m7-plan 4.8).
    pub(crate) fn copied_shaders_were_built(&mut self, shaders: &[ShaderCopy]) {
        self.policy
            .ever_built
            .extend(shaders.iter().map(copy_draw_key));
    }

    /// The checked shaders the copy may hold: those whose pipelines were built once on this
    /// machine (m7-plan 4.8's default tier condition; the copy keeps those its tiers name).
    pub(crate) fn copy_shaders(&self) -> Vec<ShaderCopy> {
        let mut shaders = self.policy.shaders.copies();
        shaders.retain(|shader| self.policy.ever_built.contains(&copy_draw_key(shader)));
        shaders
    }

    /// The device was lost: no user pipeline is built until the rebuilt renderer's land, and
    /// the shaders on trial (quarantined by the loss) are refused.
    pub(crate) fn shader_draws_lost(&mut self) {
        self.policy.built.clear();
        // B4: a pipeline helper that fails across the loss is tried again.
        self.policy.pipelines.device_lost();
        self.follow_shader_quarantine();
    }

    /// Each user's shader `kokectl effects status` tells (J-7231): those the table holds with
    /// their live states (a ready one's pipeline built or pending), their trials and the user
    /// watch's sends, and those the watch sent back that the table holds no more.
    pub(crate) fn shader_rows(&self) -> Vec<ShaderRow> {
        let mut rows: Vec<ShaderRow> = self
            .policy
            .shaders
            .readout()
            .into_iter()
            .map(|row| {
                let (status, pipeline) = match row.state {
                    Readout::Checking => (ShaderStatus::Checking, None),
                    Readout::Ready(draw) => {
                        let built = self.policy.built.contains(&draw);
                        let pipeline = if built {
                            Pipeline::Built
                        } else {
                            Pipeline::Pending
                        };
                        (ShaderStatus::Ready, Some(pipeline))
                    }
                    Readout::Rejected(reason) => {
                        (ShaderStatus::Rejected(rejection_name(reason).into()), None)
                    }
                    Readout::Quarantined => (ShaderStatus::Quarantined, None),
                };
                ShaderRow {
                    key: row.key.0,
                    status,
                    trial: self.effects.shader_trial(row.key.0),
                    sent_back: self.effects.shader_sent_back(row.key.0),
                    pipeline,
                }
            })
            .collect();
        for key in self.effects.sent_back_shaders() {
            if !rows.iter().any(|row| row.key == key) {
                rows.push(ShaderRow {
                    key,
                    status: ShaderStatus::Absent,
                    trial: self.effects.shader_trial(key),
                    sent_back: true,
                    pipeline: None,
                });
            }
        }
        rows
    }

    /// Every pipeline the declared effects want is built (the tests' stand-in for the
    /// renderer's table landing them).
    #[cfg(test)]
    pub(crate) fn shader_pipelines_built(&mut self) {
        let built = self.shader_needs().into_iter().map(|need| UserDrawKey {
            shader: need.shader.output_sha256,
            vertex: need.kind.vertex(),
        });
        self.set_built_pipelines(built.collect());
    }

    /// The table of the policy's shaders.
    #[cfg(test)]
    pub(crate) fn policy_shaders(&self) -> &DeclaredShaders {
        &self.policy.shaders
    }

    /// The table of the policy's shaders is `shaders` from now on (the tests' checker).
    #[cfg(test)]
    pub(crate) fn set_policy_shaders(&mut self, shaders: DeclaredShaders) {
        self.policy.shaders = shaders;
    }

    /// The pipelines of the declared shaders are `pipelines` from now on (the GPU tests'
    /// helper queue, whose blobs are made in the test's process): a headless session draws
    /// users' shaders with them.
    #[cfg(all(test, feature = "gpu-tests"))]
    pub(crate) fn set_policy_pipelines(
        &mut self,
        pipelines: crate::app::shaders::pipelines::ShaderPipelines,
    ) {
        self.policy.pipelines = pipelines;
    }

    /// The policy host declared `shader` (the GPU tests' sessions, which have no host).
    #[cfg(test)]
    pub(crate) fn declare_policy_shader(&mut self, shader: DeclareShader) {
        self.policy_shader_declared(shader);
    }
}

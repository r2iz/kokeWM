// SPDX-License-Identifier: GPL-3.0-or-later
//! The pipelines of the declared shaders the effects draw with (m7-plan 4.7, 4.10; wave G's
//! JOIN): for each pipeline a ready shader needs, its blob, then its build in the renderer's
//! generation table, then what a frame looks up.
//!
//! The app says which pipelines are wanted ([`ShaderPipelines::set_wanted`]: the ready
//! shaders the declared effects name, each by its [`UserPipelineKey`]). Once a loop
//! ([`ShaderPipelines::follow`]) it takes what the pipeline helper's thread made, and what the
//! table's worker built, and asks for what is still missing: a blob the main thread holds
//! goes to the table (`request`); a key without one goes to the helper's queue
//! ([`BlobMaker`]), which hands back a kept blob or makes one. Nothing here touches Vulkan,
//! the blob store's lock or the disk: results come by message (J-7288 (1); CX2-4).
//!
//! - A blob the table's worker finds lacking (`NotInBlob`) is made again by the helper once;
//!   lacking again, the shader is refused as `DRIVER` (J-7274 as choice (d) settled it).
//! - The helper's refusals (`COMPILE_BUDGET`, `DRIVER`) come back with the original keys of
//!   the shaders whose words they were (J-7273): the caller tells the host and remembers
//!   them by the rules of [`super::reason`]. A transient one (the helper failed across a
//!   device loss or a generation switch this counts for it: [`ShaderPipelines::device_lost`];
//!   the user's question B4, source A) is neither told nor remembered: the pipeline is asked
//!   for again while it is wanted.
//! - A blob is held on the main thread only until the table takes it (CX16-3): the store's
//!   memory cap is what bounds the blobs in memory.
//! - A rebuilt renderer's table starts empty ([`ShaderPipelines::follow`]'s `generation`):
//!   the wanted pipelines are asked of the helper's queue again, which hands back the blobs
//!   its store keeps (in memory or in the state directory) without a helper (ADR-021, m7-plan
//!   4.10); until they land the effects draw their fallback. A blob that left the store's
//!   memory with no state directory to keep it is made again by the helper.
//! - The helper's thread starts at the first pipeline to make: a policy that declares no
//!   shader starts no helper and no worker.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use koke_gpu::{Blend, ImageFormat};
use koke_render::{BuildFailed, Finished, Requested, UserDrawKey, UserPipelineKey, ValidatedSpirv};

use super::Wake;
use super::pipeline_maker::{Made, MadeSink, MakeJob, PipelineMaker, Submitted};
use super::reason::{Rejected, Rejection};
use super::recheck::CheckedShader;
use super::source::{ABI_V1, ShaderKey, ShaderKind};

/// The helper's queue as the pipelines hand it blobs to make: kokeWM's [`PipelineMaker`],
/// or the tests' own.
pub(crate) trait BlobMaker {
    /// Queues `job` unless the queue is full; its result goes to the [`MadeInbox`].
    fn submit(&self, job: MakeJob) -> Submitted;
}

impl BlobMaker for PipelineMaker {
    fn submit(&self, job: MakeJob) -> Submitted {
        PipelineMaker::submit(self, job)
    }
}

/// A renderer generation's table of user pipelines as the pipelines use it:
/// `koke_render::UserPipelines`, or the tests' own.
pub(crate) trait GenerationTable {
    /// Asks for the pipeline of `key` made of `shader` and its `blob`.
    fn request(
        &mut self,
        key: UserPipelineKey,
        shader: ValidatedSpirv,
        blob: Arc<[u8]>,
    ) -> Requested;
    /// The builds finished since the last call.
    fn poll(&mut self) -> Vec<Finished>;
    /// Whether the pipeline of `key` is built.
    fn is_ready(&self, key: &UserPipelineKey) -> bool;
    /// Forgets `key`, built or being built.
    fn forget(&mut self, key: &UserPipelineKey);
}

impl GenerationTable for koke_render::UserPipelines {
    fn request(
        &mut self,
        key: UserPipelineKey,
        shader: ValidatedSpirv,
        blob: Arc<[u8]>,
    ) -> Requested {
        koke_render::UserPipelines::request(self, key, shader, blob)
    }

    fn poll(&mut self) -> Vec<Finished> {
        koke_render::UserPipelines::poll(self)
    }

    fn is_ready(&self, key: &UserPipelineKey) -> bool {
        self.get(key).is_some()
    }

    fn forget(&mut self, key: &UserPipelineKey) {
        koke_render::UserPipelines::forget(self, key);
    }
}

/// Where the helper's results wait for the main loop, and the losses it counts for the helper
/// ([`MadeSink::losses`]).
#[derive(Default)]
pub(crate) struct MadeInbox {
    made: Mutex<Vec<(UserPipelineKey, Made)>>,
    has_items: AtomicBool,
    wake: Mutex<Option<Wake>>,
    losses: AtomicU64,
}

impl MadeInbox {
    fn has_items(&self) -> bool {
        self.has_items.load(Ordering::Acquire)
    }

    fn take(&self) -> Vec<(UserPipelineKey, Made)> {
        let mut guard = self.made.lock().unwrap_or_else(PoisonError::into_inner);
        self.has_items.store(false, Ordering::Relaxed);
        std::mem::take(&mut *guard)
    }
}

impl MadeSink for Arc<MadeInbox> {
    fn deliver(&self, key: UserPipelineKey, made: Made) {
        {
            let mut guard = self.made.lock().unwrap_or_else(PoisonError::into_inner);
            guard.push((key, made));
            self.has_items.store(true, Ordering::Release);
        }
        let wake = self
            .wake
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        if let Some(wake) = wake {
            wake();
        }
    }

    fn losses(&self) -> u64 {
        self.losses.load(Ordering::SeqCst)
    }
}

/// What the helper's thread is started for: the device's driver and render node.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) struct MakerFor {
    pub(crate) driver: koke_gpu::CacheIdentity,
    pub(crate) node: u64,
}

/// Where the helper's thread keeps the blobs and the budget's records: the session's state
/// directory (none: memory only, nothing recorded across starts) and kokeWM's build (blobs of
/// another build are dropped).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct MakerPlace {
    pub(crate) state: Option<std::path::PathBuf>,
    pub(crate) build: String,
}

/// Starts the helper's queue for `MakerFor` at `MakerPlace`, delivering to the inbox.
pub(crate) type StartMaker =
    Box<dyn Fn(MakerFor, &MakerPlace, Arc<MadeInbox>) -> Box<dyn BlobMaker>>;

/// A ready shader an effect draws with: its original key, its kind and its checked words.
#[derive(Clone, Debug)]
pub(crate) struct Need {
    pub(crate) key: ShaderKey,
    pub(crate) kind: ShaderKind,
    pub(crate) shader: Arc<CheckedShader>,
}

/// The pipeline key of a shader of `kind` whose checked words hash to `words`: the scene's
/// format and blend (m7-plan 4.7; J-7292 maps the frame's [`UserDrawKey`] to it).
pub(crate) fn pipeline_key(words: [u8; 32], kind: ShaderKind) -> UserPipelineKey {
    UserPipelineKey {
        abi: ABI_V1,
        words,
        vertex: kind.vertex(),
        target: ImageFormat::Rgba16Float,
        blend: Blend::PremultipliedOver,
    }
}

/// The table's key of the frame's `key` (J-7292).
pub(crate) fn of_draw(key: &UserDrawKey) -> UserPipelineKey {
    debug_assert_eq!(UserDrawKey::TARGET, ImageFormat::Rgba16Float);
    UserPipelineKey {
        abi: ABI_V1,
        words: key.shader,
        vertex: key.vertex,
        target: UserDrawKey::TARGET,
        blend: UserDrawKey::BLEND,
    }
}

/// A pipeline that is wanted: the shaders (by original key) whose words it is, its kind and
/// checked words, and the checker's weighted instruction count and sample count (N and S,
/// which the common budget reads: m7-plan 4.7, J-7199).
#[derive(Clone, Debug)]
pub(crate) struct Wanted {
    pub(crate) shaders: BTreeSet<ShaderKey>,
    pub(crate) kind: ShaderKind,
    pub(crate) shader: ValidatedSpirv,
    pub(crate) instructions: u32,
    pub(crate) samples: u32,
}

/// What a loop's [`ShaderPipelines::follow`] came to.
#[derive(Debug, Default)]
pub(crate) struct Followed {
    /// Shaders refused at pipeline time, by original key (tell the host; remember).
    pub(crate) refused: Vec<(ShaderKey, Rejected)>,
    /// Whether a pipeline landed in the table or left it: the frames' lookup changes, and
    /// what draws with it is damaged.
    pub(crate) changed: bool,
}

/// The pipelines of the wanted shaders: see the module documentation.
pub(crate) struct ShaderPipelines {
    start: StartMaker,
    place: MakerPlace,
    maker: Option<(MakerFor, Box<dyn BlobMaker>)>,
    inbox: Arc<MadeInbox>,
    wanted: HashMap<UserPipelineKey, Wanted>,
    blobs: HashMap<UserPipelineKey, Arc<[u8]>>,
    making: HashSet<UserPipelineKey>,
    /// Made again by the helper once after the worker found the blob lacking (J-7274).
    remade: HashSet<UserPipelineKey>,
    /// Asked of the table of `generation` (built or being built).
    requested: HashSet<UserPipelineKey>,
    generation: Option<u64>,
    /// Left the wanted set: the table forgets them at the next loop.
    unwanted: Vec<UserPipelineKey>,
}

impl std::fmt::Debug for ShaderPipelines {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ShaderPipelines")
            .field("wanted", &self.wanted.len())
            .field("blobs", &self.blobs.len())
            .field("making", &self.making.len())
            .field("helper", &self.maker.is_some())
            .finish_non_exhaustive()
    }
}

impl ShaderPipelines {
    /// None wanted yet; the helper's queue `start` makes is started at the first blob to make.
    pub(crate) fn new(start: StartMaker) -> Self {
        Self {
            start,
            place: MakerPlace::default(),
            maker: None,
            inbox: Arc::default(),
            wanted: HashMap::new(),
            blobs: HashMap::new(),
            making: HashSet::new(),
            remade: HashSet::new(),
            requested: HashSet::new(),
            generation: None,
            unwanted: Vec::new(),
        }
    }

    /// kokeWM's: the helper is the running build (`kokewm --make-pipeline`) under kokeWM's
    /// limits, its blobs and records kept where [`Self::set_place`] says.
    #[cfg(not(test))]
    pub(crate) fn of_this_build() -> Self {
        use super::compile_budget::CompileBudget;
        use super::pipeline_helper::HELPER;
        use super::pipeline_run::SpawnedHelper;
        use super::pipeline_store::PipelineStore;
        Self::new(Box::new(|made_for, place, inbox| {
            let state = place.state.as_deref();
            let store = PipelineStore::new(state, made_for.driver, &place.build);
            Box::new(PipelineMaker::start(
                SpawnedHelper::this_build(HELPER),
                Arc::new(Mutex::new(store)),
                CompileBudget::new(state),
                made_for.driver,
                inbox,
            ))
        }))
    }

    /// Pipelines that never come (the app's tests that draw no user shader).
    #[cfg(test)]
    pub(crate) fn never() -> Self {
        struct Never;
        impl BlobMaker for Never {
            fn submit(&self, _: MakeJob) -> Submitted {
                Submitted::Queued
            }
        }
        Self::new(Box::new(|_, _, _| Box::new(Never)))
    }

    /// The helper's thread, once started, keeps its blobs and records at `place`.
    pub(crate) fn set_place(&mut self, place: MakerPlace) {
        self.place = place;
    }

    /// Wakes the loop with `wake` once the helper's thread delivered.
    pub(crate) fn set_wake(&mut self, wake: Wake) {
        *self
            .inbox
            .wake
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = Some(wake);
    }

    /// The device was lost (or the renderer's generation switched): a helper that fails
    /// meanwhile is not held against its shader (the module documentation).
    pub(crate) fn device_lost(&self) {
        self.inbox.losses.fetch_add(1, Ordering::SeqCst);
    }

    /// The losses the helper's failures are read against so far ([`MadeSink::losses`]).
    #[cfg(test)]
    pub(crate) fn losses(&self) -> u64 {
        self.inbox.losses.load(Ordering::SeqCst)
    }

    /// The pipelines `needs` want from now on; the others are forgotten (the blobs the main
    /// thread holds of them and, at the next loop, their pipelines in the table).
    pub(crate) fn set_wanted(&mut self, needs: impl IntoIterator<Item = Need>) {
        let mut wanted: HashMap<UserPipelineKey, Wanted> = HashMap::new();
        for need in needs {
            let key = pipeline_key(need.shader.output_sha256, need.kind);
            let checked = need.shader.shader.checked();
            wanted
                .entry(key)
                .or_insert_with(|| Wanted {
                    shaders: BTreeSet::new(),
                    kind: need.kind,
                    shader: need.shader.shader.clone(),
                    instructions: checked.instructions,
                    samples: checked.samples,
                })
                .shaders
                .insert(need.key);
        }
        for gone in self.wanted.keys().filter(|k| !wanted.contains_key(k)) {
            self.blobs.remove(gone);
            self.remade.remove(gone);
            if self.requested.remove(gone) {
                self.unwanted.push(*gone);
            }
        }
        self.wanted = wanted;
    }

    /// `kokectl effects reset` (no name): the records of the shaders past the helper's budget
    /// are forgotten, on a thread of their own (AU-3), so that the next start tries them again.
    pub(crate) fn forget_compile_budget(&self) -> Option<std::thread::JoinHandle<()>> {
        let budget = super::compile_budget::CompileBudget::new(Some(self.place.state.as_deref()?));
        std::thread::Builder::new()
            .name("kokewm-compile-budget".into())
            .spawn(move || budget.forget_all())
            .map_err(|e| tracing::warn!(%e, "cannot forget the pipeline budget's records"))
            .ok()
    }

    /// The wanted pipeline of the frame's `key`, if any.
    pub(crate) fn wanted(&self, key: &UserDrawKey) -> Option<&Wanted> {
        self.wanted.get(&of_draw(key))
    }

    /// Whether no work is pending for `generation` and `maker`, assuming wanted needs did
    /// not change.
    pub(crate) fn is_settled(
        &self,
        table: &koke_render::UserPipelines,
        generation: u64,
        maker: MakerFor,
    ) -> bool {
        self.generation == Some(generation)
            && self.maker.as_ref().is_none_or(|(made, _)| *made == maker)
            && self.unwanted.is_empty()
            && self.making.is_empty()
            && self.blobs.is_empty()
            && !self.inbox.has_items()
            && !table.has_pending()
            && self.wanted.len() == self.requested.len()
    }

    /// The wanted pipelines.
    pub(crate) fn wanted_keys(&self) -> impl Iterator<Item = (&UserPipelineKey, &Wanted)> {
        self.wanted.iter()
    }

    /// Once a loop, with the table of the renderer's `generation` (and the helper's thread's
    /// `maker`, if it is to start): takes the helper's and the worker's results and asks for
    /// what is missing.
    pub(crate) fn follow(
        &mut self,
        table: &mut dyn GenerationTable,
        generation: u64,
        maker: MakerFor,
    ) -> Followed {
        let mut followed = Followed::default();
        if self.maker.as_ref().is_some_and(|(made, _)| *made != maker) {
            self.another_driver();
        }
        if self.generation != Some(generation) {
            // A rebuilt renderer's table is empty: ask again from the blobs held.
            if self.generation.is_some() {
                self.device_lost();
            }
            self.generation = Some(generation);
            self.requested.clear();
            self.unwanted.clear();
            followed.changed = true;
        }
        for key in self.unwanted.drain(..) {
            table.forget(&key);
            followed.changed = true;
        }
        for (key, made) in self.inbox.take() {
            self.making.remove(&key);
            match made {
                Made::Blob(blob) if self.wanted.contains_key(&key) => {
                    self.blobs.insert(key, blob);
                }
                Made::Blob(_) => {}
                Made::Rejected(rejected) if rejected.transient => {
                    tracing::debug!(log = %rejected.log, "a pipeline's helper failed across a device loss: it is asked for again");
                }
                Made::Rejected(rejected) => self.refuse(key, rejected, &mut followed),
            }
        }
        for Finished { key, outcome } in table.poll() {
            match outcome {
                Ok(()) => followed.changed = true,
                Err(BuildFailed::NotInBlob) => {
                    self.requested.remove(&key);
                    self.blobs.remove(&key);
                    if !self.remade.insert(key) {
                        let rejected = Rejected::new(
                            Rejection::Driver,
                            "the pipeline's blob that the helper made again does not build",
                        );
                        self.refuse(key, rejected, &mut followed);
                    }
                }
                Err(BuildFailed::Lost) => {
                    self.requested.remove(&key);
                }
                Err(BuildFailed::Build(e)) => {
                    self.requested.remove(&key);
                    let rejected = Rejected::new(Rejection::Driver, e.to_string());
                    self.refuse(key, rejected, &mut followed);
                }
            }
        }
        self.ask(table, maker);
        followed
    }

    /// Asks for each wanted pipeline that is neither in the table nor on its way.
    fn ask(&mut self, table: &mut dyn GenerationTable, maker: MakerFor) {
        let keys: Vec<UserPipelineKey> = self.wanted.keys().copied().collect();
        for key in keys {
            if self.requested.contains(&key) || self.making.contains(&key) {
                continue;
            }
            if let Some(blob) = self.blobs.get(&key).cloned() {
                let shader = self.wanted[&key].shader.clone();
                match table.request(key, shader, blob) {
                    Requested::Queued | Requested::Known => {
                        self.requested.insert(key);
                        // The table holds it now: the store's memory cap bounds what is held
                        // (CX16-3).
                        self.blobs.remove(&key);
                    }
                    Requested::Busy => {}
                }
                continue;
            }
            let job = MakeJob {
                key,
                kind: self.wanted[&key].kind,
                words: self.wanted[&key].shader.words().into(),
                node: maker.node,
                fresh: self.remade.contains(&key),
            };
            if self.maker(maker).submit(job) == Submitted::Queued {
                self.making.insert(key);
            }
        }
    }

    /// The device is of another driver: its blobs are not this one's. The helper's queue is
    /// dropped (on the main thread: its helper is stopped first, J-7288 (2)) with its inbox,
    /// so that a late blob of the old driver is dropped too.
    fn another_driver(&mut self) {
        self.maker = None;
        let wake = self
            .inbox
            .wake
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        self.inbox = Arc::new(MadeInbox {
            made: Mutex::default(),
            has_items: AtomicBool::new(false),
            wake: Mutex::new(wake),
            losses: AtomicU64::new(0),
        });
        self.blobs.clear();
        self.making.clear();
        self.remade.clear();
    }

    /// The helper's queue for `wanted`, started at the first blob to make.
    fn maker(&mut self, wanted: MakerFor) -> &dyn BlobMaker {
        let (start, place, inbox) = (&self.start, &self.place, &self.inbox);
        &*self
            .maker
            .get_or_insert_with(|| {
                tracing::info!("a declared effect draws a shader: kokeWM starts making pipelines");
                (wanted, start(wanted, place, Arc::clone(inbox)))
            })
            .1
    }

    /// The pipeline of `key` is refused: each shader whose words it is.
    fn refuse(&mut self, key: UserPipelineKey, rejected: Rejected, followed: &mut Followed) {
        let Some(wanted) = self.wanted.remove(&key) else {
            return;
        };
        self.blobs.remove(&key);
        self.requested.remove(&key);
        followed.changed = true;
        followed
            .refused
            .extend(wanted.shaders.into_iter().map(|s| (s, rejected.clone())));
    }

    /// Whether the frame's `key` is built in the table of the current generation.
    pub(crate) fn is_ready(&self, table: &dyn GenerationTable, key: &UserDrawKey) -> bool {
        let key = of_draw(key);
        self.wanted.contains_key(&key) && table.is_ready(&key)
    }
}

#[cfg(test)]
mod tests;

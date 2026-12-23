// SPDX-License-Identifier: GPL-3.0-or-later
//! The pipelines of users' shaders in one renderer generation (m7-plan 4.7 and 4.10, G4).
//!
//! The main loop never creates a user's pipeline, imports a pipeline cache or queries one
//! (CX2-4): it asks for a pipeline ([`UserPipelines::request`]), which one worker thread
//! builds from the shader's pipeline-cache blob (`PipelineBuilder::build`, which fails
//! rather than compiles), takes the finished ones over without touching Vulkan
//! ([`UserPipelines::poll`]) and looks pipelines up ([`UserPipelines::get`]). Until one is
//! there the caller draws the previous generation's or its fallback.
//!
//! The table belongs to the renderer's generation: a device rebuild drops it with the
//! renderer, and the next generation builds again from the same blob on first use. Its drop
//! stops the worker after the build it runs; what the worker still builds goes back to the
//! old device, which destroys it on its thread before it is destroyed itself (ADR-021,
//! `koke_gpu::BuiltPipeline`).

use std::collections::HashMap;
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread::JoinHandle;

use koke_gpu::{
    Blend, BuildError, BuiltPipeline, Geometry, GpuDevice, ImageFormat, Pipeline, PipelineBuilder,
    PipelineDesc,
};

use crate::plan::PipelineKind;
use crate::validated_spirv::{UserVertex, ValidatedSpirv};

/// Which pipeline of a user's shader: the table's key (m7-plan 4.7).
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub struct UserPipelineKey {
    /// The shader ABI's version.
    pub abi: u32,
    /// The SHA-256 of the checked (output) words.
    pub words: [u8; 32],
    /// The built-in vertex stage it is drawn with.
    pub vertex: UserVertex,
    /// The format of its render target.
    pub target: ImageFormat,
    /// Its blending.
    pub blend: Blend,
}

impl UserPipelineKey {
    /// The pipeline description of this key with `shader` (whose checked words
    /// [`UserPipelineKey::words`] hashes): what the worker builds and the pipeline helper
    /// compiles.
    pub fn desc<'a>(&self, shader: &'a ValidatedSpirv) -> PipelineDesc<'a> {
        let (vertex, fragment) = shader.shaders();
        PipelineDesc {
            vertex,
            fragment,
            target: self.target,
            blend: self.blend,
            geometry: geometry(self.vertex),
        }
    }
}

/// The most builds waiting or running at once; past it a request is [`Requested::Busy`].
pub const MAX_PENDING: usize = 64;

/// What became of a request.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Requested {
    /// The worker builds it; [`UserPipelines::poll`] reports when it is there.
    Queued,
    /// It is there, or being built already.
    Known,
    /// Too many builds wait: ask again later.
    Busy,
}

/// A build the worker finished, as [`UserPipelines::poll`] reports it.
#[derive(Debug)]
pub struct Finished {
    /// The pipeline's key.
    pub key: UserPipelineKey,
    /// `Ok` once it is in the table; why not otherwise.
    pub outcome: Result<(), BuildFailed>,
}

/// Why a user's pipeline was not built.
#[derive(Debug, thiserror::Error)]
pub enum BuildFailed {
    /// The blob did not hold the pipeline (the main process does not compile).
    #[error("the pipeline cache blob does not hold the pipeline")]
    NotInBlob,
    /// The device was lost or replaced meanwhile.
    #[error("the device was lost before the pipeline was taken over")]
    Lost,
    /// The build failed otherwise.
    #[error(transparent)]
    Build(BuildError),
}

/// One build for the worker; `id` tells its result from a later build's of the same key.
struct Job {
    id: u64,
    key: UserPipelineKey,
    shader: ValidatedSpirv,
    blob: Arc<[u8]>,
}

/// One result of the worker, of the job `id`.
struct Done {
    id: u64,
    key: UserPipelineKey,
    built: Result<BuiltPipeline, BuildError>,
}

/// A hook the tests run on the worker after a build and before its result is sent.
#[cfg(any(test, feature = "testing"))]
pub type AfterBuild = Arc<dyn Fn() + Send + Sync>;

/// A hook the tests run on the worker once it sent a result, with the id of its job (a
/// table numbers its requests from 0, in order).
#[cfg(any(test, feature = "testing"))]
pub type AfterSend = Arc<dyn Fn(u64) + Send + Sync>;

/// The worker's test hooks.
#[cfg(any(test, feature = "testing"))]
#[derive(Clone, Default)]
struct Hooks {
    after_build: Option<AfterBuild>,
    after_send: Option<AfterSend>,
}

/// The worker thread and its two channels.
struct Worker {
    jobs: Sender<Job>,
    done: Receiver<Done>,
    thread: Option<JoinHandle<()>>,
}

impl Worker {
    fn start(
        builder: PipelineBuilder,
        #[cfg(any(test, feature = "testing"))] hooks: Hooks,
    ) -> std::io::Result<Self> {
        let (jobs, job_rx) = mpsc::channel::<Job>();
        let (done_tx, done) = mpsc::channel::<Done>();
        let thread = std::thread::Builder::new()
            .name("kokewm-pipelines".into())
            .spawn(move || {
                for job in job_rx {
                    let built = build(&builder, &job);
                    #[cfg(any(test, feature = "testing"))]
                    if let Some(hook) = &hooks.after_build {
                        hook();
                    }
                    let closed = matches!(built, Err(BuildError::Closed));
                    // A send fails once the table is gone: the result drops here and goes
                    // back to its device.
                    let sent = done_tx
                        .send(Done {
                            id: job.id,
                            key: job.key,
                            built,
                        })
                        .is_ok();
                    #[cfg(any(test, feature = "testing"))]
                    if let (true, Some(hook)) = (sent, &hooks.after_send) {
                        hook(job.id);
                    }
                    if !sent || closed {
                        // The jobs not started are cancelled with the channel.
                        break;
                    }
                }
            })?;
        Ok(Self {
            jobs,
            done,
            thread: Some(thread),
        })
    }
}

/// The geometry a user's shader is drawn with: its built-in vertex stage's.
fn geometry(vertex: UserVertex) -> Geometry {
    match vertex {
        UserVertex::Plane => PipelineKind::Plane.geometry(),
        UserVertex::Mesh => PipelineKind::Mesh.geometry(),
    }
}

/// Builds `job` on the worker.
fn build(builder: &PipelineBuilder, job: &Job) -> Result<BuiltPipeline, BuildError> {
    builder.build(&job.key.desc(&job.shader), &job.blob)
}

/// A key's place in the table: being built by the job of that id, or built.
#[derive(Debug)]
enum Slot {
    Building(u64),
    Ready(Pipeline),
}

/// The user pipelines of one renderer generation.
pub struct UserPipelines {
    gpu: GpuDevice,
    slots: HashMap<UserPipelineKey, Slot>,
    pending: usize,
    next_job: u64,
    worker: Option<Worker>,
    #[cfg(any(test, feature = "testing"))]
    hooks: Hooks,
}

impl std::fmt::Debug for UserPipelines {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("UserPipelines")
            .field("slots", &self.slots.len())
            .field("pending", &self.pending)
            .field("worker", &self.worker.is_some())
            .finish()
    }
}

impl UserPipelines {
    /// An empty table of `gpu`'s generation. Its worker starts at the first request.
    pub fn new(gpu: GpuDevice) -> Self {
        Self {
            gpu,
            slots: HashMap::new(),
            pending: 0,
            next_job: 0,
            worker: None,
            #[cfg(any(test, feature = "testing"))]
            hooks: Hooks::default(),
        }
    }

    /// Whether any pipeline build is queued or running on the worker thread.
    pub fn has_pending(&self) -> bool {
        self.pending > 0
    }

    /// The pipeline of `key`, if it is built. A lookup only.
    pub fn get(&self, key: &UserPipelineKey) -> Option<&Pipeline> {
        match self.slots.get(key) {
            Some(Slot::Ready(pipeline)) => Some(pipeline),
            _ => None,
        }
    }

    /// Asks for the pipeline of `key`, made of `shader` (the words `key.words` hashes) and
    /// its pipeline-cache `blob`, unless it is there or being built. Touches no Vulkan
    /// object; the first request starts the worker thread.
    pub fn request(
        &mut self,
        key: UserPipelineKey,
        shader: ValidatedSpirv,
        blob: Arc<[u8]>,
    ) -> Requested {
        if self.slots.contains_key(&key) {
            return Requested::Known;
        }
        if self.pending >= MAX_PENDING {
            return Requested::Busy;
        }
        if self.worker.is_none() {
            match Worker::start(
                self.gpu.pipeline_builder(),
                #[cfg(any(test, feature = "testing"))]
                self.hooks.clone(),
            ) {
                Ok(worker) => self.worker = Some(worker),
                Err(e) => {
                    tracing::warn!("cannot start the pipeline worker: {e}");
                    return Requested::Busy;
                }
            }
        }
        let worker = self.worker.as_ref().expect("started above");
        let id = self.next_job;
        if worker
            .jobs
            .send(Job {
                id,
                key,
                shader,
                blob,
            })
            .is_err()
        {
            // The worker stopped (the device was lost): nothing is built any more.
            return Requested::Busy;
        }
        self.next_job += 1;
        self.slots.insert(key, Slot::Building(id));
        self.pending += 1;
        Requested::Queued
    }

    /// Takes over what the worker finished since the last call, without blocking and
    /// without touching Vulkan (`GpuDevice::adopt`), and reports each: a pipeline now in the
    /// table (the caller damages what draws it), or why there is none (the key may be asked
    /// for again).
    pub fn poll(&mut self) -> Vec<Finished> {
        let Some(worker) = &self.worker else {
            return Vec::new();
        };
        let mut finished = Vec::new();
        while let Ok(Done { id, key, built }) = worker.done.try_recv() {
            self.pending = self.pending.saturating_sub(1);
            if !matches!(self.slots.get(&key), Some(Slot::Building(building)) if *building == id) {
                // Forgotten while it was built (J-7288 (3)), and maybe asked for again since
                // (CX16-5): the result goes back to its device unadopted, and nothing is
                // reported.
                drop(built);
                continue;
            }
            let outcome = match built.map(|b| self.gpu.adopt(b)) {
                Ok(Ok(pipeline)) => {
                    self.slots.insert(key, Slot::Ready(pipeline));
                    Ok(())
                }
                Ok(Err(_)) | Err(BuildError::Closed) => Err(BuildFailed::Lost),
                Err(BuildError::CompileRequired) => Err(BuildFailed::NotInBlob),
                Err(e) => Err(BuildFailed::Build(e)),
            };
            if outcome.is_err() {
                self.slots.remove(&key);
            }
            finished.push(Finished { key, outcome });
        }
        finished
    }

    /// Forgets the pipeline of `key` (its shader went away), built or being built: a draw
    /// that holds it keeps it, and a build's late result is discarded (J-7288 (3)).
    pub fn forget(&mut self, key: &UserPipelineKey) {
        self.slots.remove(key);
    }

    /// The pipelines built (ready to draw).
    pub fn ready(&self) -> usize {
        self.slots
            .values()
            .filter(|s| matches!(s, Slot::Ready(_)))
            .count()
    }

    /// Makes the worker (started after this) run `hook` after each build, before it sends
    /// the result.
    #[cfg(any(test, feature = "testing"))]
    pub fn set_after_build(&mut self, hook: AfterBuild) {
        self.hooks.after_build = Some(hook);
    }

    /// Makes the worker (started after this) run `hook` with a job's id each time it sent
    /// that job's result.
    #[cfg(any(test, feature = "testing"))]
    pub fn set_after_send(&mut self, hook: AfterSend) {
        self.hooks.after_send = Some(hook);
    }
}

impl Drop for UserPipelines {
    fn drop(&mut self) {
        let Some(mut worker) = self.worker.take() else {
            return;
        };
        let Worker { jobs, done, thread } = &mut worker;
        // No job is sent any more: the worker ends after the build it runs.
        drop(std::mem::replace(jobs, mpsc::channel().0));
        // What it finished goes back to the device unadopted.
        while done.try_recv().is_ok() {}
        // Not joined: a build that runs must not hold the main thread. The device's
        // destruction waits for it (up to its drain deadline).
        drop(thread.take());
    }
}

#[cfg(test)]
mod tests {
    use koke_gpu::Geometry;

    use super::{UserVertex, geometry};

    #[test]
    fn a_users_shader_is_drawn_with_its_vertex_stages_geometry() {
        assert_eq!(geometry(UserVertex::Plane), Geometry::Quad);
        assert!(matches!(
            geometry(UserVertex::Mesh),
            Geometry::Grid { cols, rows } if cols == crate::ops::MESH_CELLS && rows == crate::ops::MESH_CELLS
        ));
    }
}

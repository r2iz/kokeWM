// SPDX-License-Identifier: GPL-3.0-or-later
//! The pipelines of users' shaders (m7-plan 4.7, G4): built by the renderer's worker from a
//! pipeline-cache blob, taken over by the main thread without Vulkan, again after a device
//! rebuild, and a device loss at each point of a build (CX2-5: after it starts, before its
//! completion notice, while the main thread waits for the notice, just before adoption).
//! The blobs are compiled here, on a thread of the test: kokeWM's process never compiles a
//! user's pipeline (its helper does).

use std::num::NonZeroU32;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, Barrier};
use std::time::Duration;

use koke_gpu::spirv_bounds::Allowance;
use koke_gpu::testing::{GpuTestEnv, committed_shader, hook_builds};
use koke_gpu::{Blend, DeviceOptions, GpuDevice, ImageFormat, PipelineDesc, Validation};
use koke_render::{
    BuildFailed, Finished, Renderer, Requested, UserPipelineKey, UserPipelines, UserVertex,
    ValidatedSpirv,
};
use koke_resource::retire::GpuPoint;

/// How long a test waits for the worker before it fails.
const WAIT: Duration = Duration::from_secs(10);

fn shader(name: &str) -> ValidatedSpirv {
    let words: Arc<[u32]> = committed_shader(name).words().into();
    ValidatedSpirv::new(words, UserVertex::Plane, Allowance { demote: true }, true)
        .unwrap_or_else(|e| panic!("{name} is within the bounds: {e:?}"))
}

fn key(n: u8) -> UserPipelineKey {
    UserPipelineKey {
        abi: 1,
        words: [n; 32],
        vertex: UserVertex::Plane,
        target: ImageFormat::Rgba16Float,
        blend: Blend::PremultipliedOver,
    }
}

/// The blob of `shader`'s pipeline for `key`, compiled cold on `gpu`.
fn blob(gpu: &GpuDevice, shader: &ValidatedSpirv, key: &UserPipelineKey) -> Arc<[u8]> {
    let (vertex, fragment) = shader.shaders();
    let desc = PipelineDesc {
        vertex,
        fragment,
        target: key.target,
        blend: key.blend,
        geometry: koke_gpu::Geometry::Quad,
    };
    let builder = gpu.pipeline_builder();
    std::thread::scope(|s| s.spawn(|| builder.compile(&desc)).join())
        .expect("the compiling thread")
        .expect("a cold compile")
        .into()
}

/// Polls `table` until `n` builds have finished.
fn finish(table: &mut UserPipelines, n: usize) -> Vec<Finished> {
    let mut finished = Vec::new();
    let mut waited = Duration::ZERO;
    while finished.len() < n {
        finished.extend(table.poll());
        assert!(
            waited < WAIT,
            "the worker finished {} of {n}",
            finished.len()
        );
        std::thread::sleep(Duration::from_millis(1));
        waited += Duration::from_millis(1);
    }
    finished
}

/// A device of the test's own on the env's node, which it may lose and destroy.
fn own_device(env: &GpuTestEnv, epoch: koke_gpu::DeviceEpoch) -> GpuDevice {
    GpuDevice::open(DeviceOptions {
        node: env.device().info().render_node,
        census: env.census().clone(),
        validation: Validation::CoreAndSync,
        max_in_flight: NonZeroU32::new(2).expect("2 is not zero"),
        epoch,
        timeline_from: GpuPoint::ZERO,
    })
    .expect("a device of the test's own")
}

/// Destroys `device` and requires zero validation errors: a pipeline left alive at the
/// device's destruction is one.
fn destroy(device: GpuDevice) {
    let diagnostics = device.diagnostics();
    assert!(device.destroy().is_ok(), "the test holds the only handle");
    assert_eq!(diagnostics.error_count(), 0, "{:?}", diagnostics.messages());
}

/// CX2-3 and m7-plan 4.7: a `discard` (OpDemoteToHelperInvocation) builds on a device with
/// validation, which enables shaderDemoteToHelperInvocation.
#[test]
fn a_discard_shader_builds_with_validation() {
    let env = GpuTestEnv::new("a_discard_shader_builds_with_validation");
    let mut renderer = Renderer::new(env.device()).expect("a renderer");
    let discard = shader("user/discard.frag.spv");
    let blob = blob(env.device(), &discard, &key(1));
    let table = renderer.user_pipelines_mut();
    assert_eq!(
        table.request(key(1), discard.clone(), blob.clone()),
        Requested::Queued
    );
    assert_eq!(table.request(key(1), discard, blob), Requested::Known);
    assert!(table.get(&key(1)).is_none(), "built off the main thread");
    let finished = finish(table, 1);
    assert!(finished[0].outcome.is_ok(), "{finished:?}");
    assert!(table.get(&key(1)).is_some());
    assert_eq!(table.ready(), 1);
    drop(renderer);
    env.finish();
}

/// CX2-4: the main loop's calls (`request`, `poll`, `get`) never build, import a cache or
/// query one: every build (where the cache is made from the blob and the pipeline created)
/// runs on the worker, never on the calling thread.
#[test]
fn the_main_thread_never_builds_imports_or_queries() {
    let env = GpuTestEnv::new("the_main_thread_never_builds_imports_or_queries");
    let mut renderer = Renderer::new(env.device()).expect("a renderer");
    let discard = shader("user/discard.frag.spv");
    let blob = blob(env.device(), &discard, &key(10));
    let main = std::thread::current().id();
    let on_main = Arc::new(AtomicUsize::new(0));
    let builds = Arc::new(AtomicUsize::new(0));
    hook_builds(&env.device().pipeline_builder(), {
        let (on_main, builds) = (Arc::clone(&on_main), Arc::clone(&builds));
        Arc::new(move || {
            builds.fetch_add(1, Ordering::SeqCst);
            if std::thread::current().id() == main {
                on_main.fetch_add(1, Ordering::SeqCst);
            }
        })
    });
    let table = renderer.user_pipelines_mut();
    table.request(key(10), discard.clone(), blob.clone());
    table.request(key(11), discard, blob);
    let finished = finish(table, 2);
    assert!(finished.iter().all(|f| f.outcome.is_ok()), "{finished:?}");
    assert!(table.get(&key(10)).is_some() && table.get(&key(11)).is_some());
    assert_eq!(builds.load(Ordering::SeqCst), 2, "both built");
    assert_eq!(
        on_main.load(Ordering::SeqCst),
        0,
        "built on the main thread"
    );
    drop(renderer);
    env.finish();
}

/// After a rebuild the new generation's table is empty (its draws fall back), and builds
/// again on first use from the same CPU blob, without compiling (no helper).
#[test]
fn a_rebuilt_generation_builds_again_from_the_cpu_blob() {
    let env = GpuTestEnv::new("a_rebuilt_generation_builds_again_from_the_cpu_blob");
    let old = own_device(&env, koke_gpu::DeviceEpoch::FIRST);
    let alu = shader("user/alu1300.frag.spv");
    let blob = blob(&old, &alu, &key(2));
    let mut renderer = Renderer::new(&old).expect("a renderer");
    renderer
        .user_pipelines_mut()
        .request(key(2), alu.clone(), blob.clone());
    assert!(finish(renderer.user_pipelines_mut(), 1)[0].outcome.is_ok());
    old.mark_lost();
    drop(renderer);
    destroy(old);

    let new = own_device(&env, koke_gpu::DeviceEpoch::FIRST.next());
    let mut renderer = Renderer::new(&new).expect("the next generation's renderer");
    let table = renderer.user_pipelines_mut();
    assert!(
        table.get(&key(2)).is_none(),
        "the fallback until it is built"
    );
    table.request(key(2), alu, blob);
    let finished = finish(table, 1);
    assert!(finished[0].outcome.is_ok(), "{finished:?}");
    drop(renderer);
    destroy(new);
    env.finish();
}

/// CX2-5, "after a build starts": the build that runs ends and is refused; the job not
/// started is cancelled; the pipeline is destroyed before the device.
#[test]
fn a_loss_after_a_build_starts_cancels_the_rest_and_refuses_it() {
    let env = GpuTestEnv::new("a_loss_after_a_build_starts_cancels_the_rest_and_refuses_it");
    let device = own_device(&env, koke_gpu::DeviceEpoch::FIRST);
    let discard = shader("user/discard.frag.spv");
    let blob = blob(&device, &discard, &key(3));
    let mut renderer = Renderer::new(&device).expect("a renderer");
    let barrier = Arc::new(Barrier::new(2));
    let builds = Arc::new(AtomicUsize::new(0));
    hook_builds(&device.pipeline_builder(), {
        let (barrier, builds) = (Arc::clone(&barrier), Arc::clone(&builds));
        Arc::new(move || {
            builds.fetch_add(1, Ordering::SeqCst);
            barrier.wait();
            barrier.wait();
        })
    });
    let table = renderer.user_pipelines_mut();
    table.request(key(3), discard.clone(), blob.clone());
    table.request(key(4), discard, blob);
    barrier.wait();
    device.mark_lost();
    barrier.wait();
    let finished = finish(table, 2);
    assert!(
        finished
            .iter()
            .all(|f| matches!(f.outcome, Err(BuildFailed::Lost))),
        "{finished:?}"
    );
    assert_eq!(
        builds.load(Ordering::SeqCst),
        1,
        "the second job never started"
    );
    assert!(table.get(&key(3)).is_none());
    drop(renderer);
    destroy(device);
    env.finish();
}

/// The worker of `renderer`'s table stops after each build until the barrier is passed
/// twice (in, then on).
fn pause_after_builds(renderer: &mut Renderer) -> Arc<Barrier> {
    let barrier = Arc::new(Barrier::new(2));
    let hook = Arc::clone(&barrier);
    renderer
        .user_pipelines_mut()
        .set_after_build(Arc::new(move || {
            hook.wait();
            hook.wait();
        }));
    barrier
}

/// The ids of the jobs whose results `table`'s worker (started after this) sent, in order: the
/// table numbers its requests from 0.
fn sent_results(table: &mut UserPipelines) -> Receiver<u64> {
    let (tx, rx) = mpsc::channel();
    table.set_after_send(Arc::new(move |id| {
        let _ = tx.send(id);
    }));
    rx
}

/// CX2-5, "before its completion notice": built, then lost before the worker sends it.
#[test]
fn a_loss_before_the_completion_notice_refuses_the_pipeline() {
    let env = GpuTestEnv::new("a_loss_before_the_completion_notice_refuses_the_pipeline");
    let device = own_device(&env, koke_gpu::DeviceEpoch::FIRST);
    let discard = shader("user/discard.frag.spv");
    let blob = blob(&device, &discard, &key(5));
    let mut renderer = Renderer::new(&device).expect("a renderer");
    let barrier = pause_after_builds(&mut renderer);
    renderer.user_pipelines_mut().request(key(5), discard, blob);
    barrier.wait();
    device.mark_lost();
    barrier.wait();
    let finished = finish(renderer.user_pipelines_mut(), 1);
    assert!(
        matches!(finished[0].outcome, Err(BuildFailed::Lost)),
        "{finished:?}"
    );
    drop(renderer);
    destroy(device);
    env.finish();
}

/// CX2-5, "while waiting for the notice": the main thread is waiting when the device is
/// lost and the generation (its table) is dropped; the worker's late result goes back to
/// the device, whose destruction on the main thread waits for it and destroys it first.
#[test]
fn a_loss_while_the_main_thread_waits_destroys_the_late_result_before_the_device() {
    let env = GpuTestEnv::new(
        "a_loss_while_the_main_thread_waits_destroys_the_late_result_before_the_device",
    );
    let device = own_device(&env, koke_gpu::DeviceEpoch::FIRST);
    let discard = shader("user/discard.frag.spv");
    let blob = blob(&device, &discard, &key(6));
    let mut renderer = Renderer::new(&device).expect("a renderer");
    let barrier = pause_after_builds(&mut renderer);
    renderer.user_pipelines_mut().request(key(6), discard, blob);
    barrier.wait();
    assert!(renderer.user_pipelines_mut().poll().is_empty(), "waiting");
    device.mark_lost();
    drop(renderer);
    let release = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(100));
        barrier.wait();
    });
    destroy(device);
    release.join().expect("the releasing thread");
    env.finish();
}

/// CX2-5, "just before adoption": the result is there, and the device is lost before the
/// main thread takes it over.
#[test]
fn a_loss_just_before_adoption_refuses_the_pipeline() {
    let env = GpuTestEnv::new("a_loss_just_before_adoption_refuses_the_pipeline");
    let device = own_device(&env, koke_gpu::DeviceEpoch::FIRST);
    let discard = shader("user/discard.frag.spv");
    let blob = blob(&device, &discard, &key(7));
    let mut renderer = Renderer::new(&device).expect("a renderer");
    let barrier = pause_after_builds(&mut renderer);
    let sent = sent_results(renderer.user_pipelines_mut());
    renderer.user_pipelines_mut().request(key(7), discard, blob);
    barrier.wait();
    barrier.wait();
    assert_eq!(sent.recv_timeout(WAIT), Ok(0), "the result was sent");
    device.mark_lost();
    let finished = finish(renderer.user_pipelines_mut(), 1);
    assert!(
        matches!(finished[0].outcome, Err(BuildFailed::Lost)),
        "{finished:?}"
    );
    drop(renderer);
    destroy(device);
    env.finish();
}

/// A blob that does not hold the pipeline (another shader's) is reported, and the main
/// process does not compile it: with the driver's shader disk cache off, nothing but the blob
/// can hold it.
#[test]
fn a_blob_without_the_pipeline_is_reported_not_compiled() {
    let env = GpuTestEnv::without_driver_disk_cache(
        "a_blob_without_the_pipeline_is_reported_not_compiled",
    );
    let mut renderer = Renderer::new(env.device()).expect("a renderer");
    let discard = shader("user/discard.frag.spv");
    let mat = shader("user/mat215.frag.spv");
    let wrong = blob(env.device(), &discard, &key(8));
    let table = renderer.user_pipelines_mut();
    table.request(key(9), mat, wrong);
    let finished = finish(table, 1);
    assert!(
        matches!(finished[0].outcome, Err(BuildFailed::NotInBlob)),
        "{finished:?}"
    );
    assert!(table.get(&key(9)).is_none());
    drop(renderer);
    env.finish();
}

/// J-7288 (3): forgetting a key being built drops it too: its late result is discarded (not
/// put in the table nor reported), and the key may be asked for again.
#[test]
fn a_forgotten_key_being_built_drops_its_late_result() {
    let env = GpuTestEnv::new("a_forgotten_key_being_built_drops_its_late_result");
    let mut renderer = Renderer::new(env.device()).expect("a renderer");
    let discard = shader("user/discard.frag.spv");
    let blob = blob(env.device(), &discard, &key(20));
    let table = renderer.user_pipelines_mut();
    let gate = Arc::new(Barrier::new(2));
    table.set_after_build({
        let gate = Arc::clone(&gate);
        Arc::new(move || {
            gate.wait();
        })
    });
    let sent = sent_results(table);
    assert_eq!(
        table.request(key(20), discard.clone(), blob.clone()),
        Requested::Queued
    );
    table.forget(&key(20));
    gate.wait();
    assert_eq!(sent.recv_timeout(WAIT), Ok(0), "the late result was sent");
    assert!(table.poll().is_empty(), "the late result is discarded");
    assert!(table.get(&key(20)).is_none());
    assert_eq!(table.request(key(20), discard, blob), Requested::Queued);
    gate.wait();
    let finished = finish(table, 1);
    assert!(finished[0].outcome.is_ok(), "{finished:?}");
    drop(renderer);
    env.finish();
}

/// CX16-5: a key forgotten while build A runs and asked for again (build B) before A's
/// result is polled: A's late result is not taken for B's (nothing is reported for it), and
/// B's is.
#[test]
fn a_late_result_is_not_taken_for_a_new_request_of_its_key() {
    let env = GpuTestEnv::new("a_late_result_is_not_taken_for_a_new_request_of_its_key");
    let mut renderer = Renderer::new(env.device()).expect("a renderer");
    let discard = shader("user/discard.frag.spv");
    let blob = blob(env.device(), &discard, &key(21));
    let table = renderer.user_pipelines_mut();
    let gate = Arc::new(Barrier::new(2));
    table.set_after_build({
        let gate = Arc::clone(&gate);
        Arc::new(move || {
            gate.wait();
        })
    });
    let sent = sent_results(table);
    assert_eq!(
        table.request(key(21), discard.clone(), blob.clone()),
        Requested::Queued
    );
    table.forget(&key(21));
    assert_eq!(table.request(key(21), discard, blob), Requested::Queued);
    // A's build is done; its result is sent once the hook returns.
    gate.wait();
    let a_sent = sent.recv_timeout(WAIT);
    let early = table.poll();
    let early_ready = table.get(&key(21)).is_some();
    // B's build is released before any assertion, so that a failure does not hold the worker.
    gate.wait();
    assert_eq!(a_sent, Ok(0), "A's late result was sent");
    assert!(early.is_empty(), "A's late result is not B's: {early:?}");
    assert!(!early_ready, "B was still being built");
    let finished = finish(table, 1);
    assert_eq!(finished[0].key, key(21));
    assert!(finished[0].outcome.is_ok(), "{finished:?}");
    assert!(table.get(&key(21)).is_some());
    drop(renderer);
    env.finish();
}

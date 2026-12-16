// SPDX-License-Identifier: GPL-3.0-or-later
//! Pipelines built off the device's thread (m7-plan 4.7, G4): blobs, adoption, and a loss
//! during a build (CX2-5). Each test opens a device of its own with validation, so that a
//! pipeline left alive when the device is destroyed is a validation error.

use std::num::NonZeroU32;
use std::sync::{Arc, Barrier, Mutex};
use std::time::Duration;

use koke_resource::census::Census;
use koke_resource::retire::GpuPoint;

use crate::device::{DeviceEpoch, DeviceOptions, GpuDevice, Validation};
use crate::error::GpuError;
use crate::image::ImageFormat;
use crate::memory::census_keys;
use crate::pipeline::build::{BuildError, BuiltPipeline, PipelineBuilder};
use crate::pipeline::{Blend, Geometry, PipelineDesc};
use crate::testing::{GpuTestEnv, committed_shader};

fn desc() -> PipelineDesc<'static> {
    PipelineDesc {
        vertex: committed_shader("quad.vert.spv"),
        fragment: committed_shader("texture.frag.spv"),
        target: ImageFormat::Rgba16Float,
        blend: Blend::PremultipliedOver,
        geometry: Geometry::Quad,
    }
}

/// A device of the test's own (with a census of its own), which it may lose and destroy.
fn open(env: &GpuTestEnv) -> (GpuDevice, Census) {
    let census = Census::default();
    let device = GpuDevice::open(DeviceOptions {
        node: env.device().info().render_node,
        census: census.clone(),
        validation: Validation::CoreAndSync,
        max_in_flight: NonZeroU32::new(2).expect("2 is not zero"),
        epoch: DeviceEpoch::FIRST,
        timeline_from: GpuPoint::ZERO,
    })
    .expect("a device of the test's own");
    (device, census)
}

/// Destroys `device` and requires zero validation errors (a pipeline still alive is one).
fn destroy(device: GpuDevice) {
    let diagnostics = device.diagnostics();
    assert!(device.destroy().is_ok(), "the test holds the only handle");
    assert_eq!(diagnostics.error_count(), 0, "{:?}", diagnostics.messages());
}

fn pipelines(census: &Census) -> u64 {
    census.snapshot().count(census_keys::PIPELINE)
}

/// Makes every build of `builder` wait inside, counted as running, until the returned
/// barrier is passed twice: once when the build is in, once to let it go on.
fn pause_builds(builder: &PipelineBuilder) -> Arc<Barrier> {
    let barrier = Arc::new(Barrier::new(2));
    let inside = Arc::clone(&barrier);
    builder.0.hooks.lock().expect("hooks").in_build = Some(Arc::new(move || {
        inside.wait();
        inside.wait();
    }));
    barrier
}

/// CX15-1: the tests' GPU (kokeWM's: Arc on anv) bounds users' image accesses with
/// robustImageAccess2, per pipeline; its builder builds and compiles with it.
#[test]
fn the_gpu_bounds_users_image_accesses_with_robust_image_access_2() {
    let env = GpuTestEnv::new("the_gpu_bounds_users_image_accesses_with_robust_image_access_2");
    assert_eq!(
        env.device().0.user_images,
        Some(crate::pipeline::ImageRobustness::RobustImageAccess2)
    );
    assert_eq!(
        env.device().pipeline_builder().0.images,
        env.device().0.user_images
    );
    env.finish();
}

#[test]
fn a_compiled_blob_builds_the_pipeline_and_the_device_adopts_it() {
    let env = GpuTestEnv::new("a_compiled_blob_builds_the_pipeline_and_the_device_adopts_it");
    let (device, census) = open(&env);
    let builder = device.pipeline_builder();
    assert_eq!(builder.cache_identity(), device.cache_identity());
    assert_eq!(builder.epoch(), device.epoch());
    let blob = builder.compile(&desc()).expect("a cold compile");
    assert!(blob.len() > 32, "a cache blob with its header");
    let built = std::thread::scope(|s| {
        s.spawn(|| builder.build(&desc(), &blob))
            .join()
            .expect("the worker")
    })
    .expect("a build from the blob");
    assert_eq!(built.epoch(), device.epoch());
    let pipeline = device.adopt(built).expect("adopted");
    assert_eq!(pipelines(&census), 1);
    drop(pipeline);
    device.maintain().expect("maintained");
    assert_eq!(pipelines(&census), 0);
    drop(builder);
    destroy(device);
    env.finish();
}

/// A build from an empty blob compiles nothing: it fails (the driver's shader disk cache,
/// which could otherwise hold the shaders from an earlier run, is off).
#[test]
fn a_build_from_a_blob_without_the_pipeline_does_not_compile() {
    let env = GpuTestEnv::without_driver_disk_cache(
        "a_build_from_a_blob_without_the_pipeline_does_not_compile",
    );
    let (device, _census) = open(&env);
    let built = device.pipeline_builder().build(&desc(), &[]);
    assert!(
        matches!(built, Err(BuildError::CompileRequired)),
        "{built:?}"
    );
    destroy(device);
    env.finish();
}

/// CX2-5, "just before adoption": a pipeline built before the loss is refused, goes back
/// to the device and is destroyed on its thread before the device; no build starts after.
#[test]
fn a_loss_just_before_adoption_refuses_the_pipeline_and_destroys_it_first() {
    let env =
        GpuTestEnv::new("a_loss_just_before_adoption_refuses_the_pipeline_and_destroys_it_first");
    let (device, census) = open(&env);
    let builder = device.pipeline_builder();
    let blob = builder.compile(&desc()).expect("a cold compile");
    let built = builder.build(&desc(), &blob).expect("built");
    device.mark_lost();
    assert!(matches!(device.adopt(built), Err(GpuError::DeviceLost)));
    assert_eq!(pipelines(&census), 0, "never adopted");
    assert!(matches!(
        builder.build(&desc(), &blob),
        Err(BuildError::Closed)
    ));
    assert!(matches!(
        device.pipeline_builder().compile(&desc()),
        Err(BuildError::Closed)
    ));
    destroy(device);
    env.finish();
}

/// CX2-5, "after a build starts": a build that runs when the device is lost ends; its
/// pipeline is refused and destroyed on the device's thread before the device.
#[test]
fn a_loss_while_a_build_runs_waits_for_it_and_destroys_its_pipeline_first() {
    let env =
        GpuTestEnv::new("a_loss_while_a_build_runs_waits_for_it_and_destroys_its_pipeline_first");
    let (device, _census) = open(&env);
    let builder = device.pipeline_builder();
    let blob = builder.compile(&desc()).expect("a cold compile");
    let barrier = pause_builds(&builder);
    let worker = {
        let builder = builder.clone();
        std::thread::spawn(move || builder.build(&desc(), &blob))
    };
    barrier.wait();
    device.mark_lost();
    barrier.wait();
    let built = worker
        .join()
        .expect("the worker")
        .expect("the running build ends");
    assert!(matches!(device.adopt(built), Err(GpuError::DeviceLost)));
    drop(builder);
    destroy(device);
    env.finish();
}

/// A result dropped off the device's thread without adoption (a worker whose receiver is
/// gone) is destroyed on the device's thread: at its maintenance, or before the device.
#[test]
fn a_result_dropped_on_a_worker_is_destroyed_by_the_device() {
    let env = GpuTestEnv::new("a_result_dropped_on_a_worker_is_destroyed_by_the_device");
    let (device, _census) = open(&env);
    let builder = device.pipeline_builder();
    let blob = builder.compile(&desc()).expect("a cold compile");
    std::thread::scope(|s| {
        s.spawn(|| drop(builder.build(&desc(), &blob).expect("built")));
    });
    device.maintain().expect("maintained");
    let kept = Mutex::new(None::<BuiltPipeline>);
    std::thread::scope(|s| {
        s.spawn(|| {
            *kept.lock().expect("kept") = Some(builder.build(&desc(), &blob).expect("built"))
        });
    });
    let late = kept.lock().expect("kept").take();
    std::thread::scope(|s| {
        s.spawn(move || drop(late));
    });
    drop(builder);
    destroy(device);
    env.finish();
}

/// A pipeline of another device (an earlier generation) is stale; it goes back to the
/// device that built it.
#[test]
fn a_pipeline_of_another_device_is_stale() {
    let env = GpuTestEnv::new("a_pipeline_of_another_device_is_stale");
    let (old, _) = open(&env);
    let (new, census) = open(&env);
    let builder = old.pipeline_builder();
    let blob = builder.compile(&desc()).expect("a cold compile");
    let built = builder.build(&desc(), &blob).expect("built");
    assert!(matches!(new.adopt(built), Err(GpuError::StaleDevice)));
    assert_eq!(pipelines(&census), 0);
    drop(builder);
    destroy(new);
    destroy(old);
    env.finish();
}

/// Past the drain deadline (a build that does not end), the device is left undestroyed and
/// still counted, and its destruction reports it retained (the recovery's
/// `OldDeviceRetained`, which reads `destroy`'s answer): never a destroyed device under a
/// running build, nor a rebuild that counts as done.
#[test]
fn a_build_past_the_drain_deadline_leaves_the_device_counted() {
    let env = GpuTestEnv::new("a_build_past_the_drain_deadline_leaves_the_device_counted");
    let (device, census) = open(&env);
    let builder = device.pipeline_builder();
    let blob = builder.compile(&desc()).expect("a cold compile");
    builder.0.hooks.lock().expect("hooks").drain_deadline = Some(Duration::from_millis(100));
    let barrier = pause_builds(&builder);
    let worker = {
        let builder = builder.clone();
        std::thread::spawn(move || builder.build(&desc(), &blob))
    };
    barrier.wait();
    device.mark_lost();
    let retained = device.destroy();
    assert!(
        retained.is_err(),
        "a build past the deadline retains the device"
    );
    drop(retained);
    assert_eq!(
        census.snapshot().count(census_keys::DEVICES),
        1,
        "the device is retained"
    );
    barrier.wait();
    let built = worker.join().expect("the worker").expect("the build ends");
    drop(built);
    env.finish();
}

/// The peak resident memory of this process while `f` runs, sampled every 10 ms (as kokeWM
/// watches its pipeline helper), in KiB.
fn peak_rss_during<T>(f: impl FnOnce() -> T) -> (T, u64) {
    let rss = || {
        std::fs::read_to_string("/proc/self/status")
            .ok()
            .and_then(|s| {
                s.lines()
                    .find_map(|l| l.strip_prefix("VmRSS:"))
                    .and_then(|v| v.trim().trim_end_matches("kB").trim().parse::<u64>().ok())
            })
            .unwrap_or(0)
    };
    let done = std::sync::atomic::AtomicBool::new(false);
    std::thread::scope(|s| {
        let sampler = s.spawn(|| {
            let mut peak = rss();
            while !done.load(std::sync::atomic::Ordering::Relaxed) {
                peak = peak.max(rss());
                std::thread::sleep(Duration::from_millis(10));
            }
            peak
        });
        let out = f();
        done.store(true, std::sync::atomic::Ordering::Relaxed);
        (out, sampler.join().expect("the sampler"))
    })
}

/// G4's measurement of cold compiles of users' shaders (m7-plan 4.7: P0-3's mat800 and
/// mat990 classes, which G1's weights now refuse, the heaviest inverse chain within them,
/// and an alu chain): the time and the peak resident memory of each, which choose the pipeline
/// helper's limits, and how the driver fails under an address-space or data limit (run the
/// test binary under util-linux's prlimit). `KOKE_MEASURE_SHADERS` names the modules (comma
/// separated; default all). Run with MESA_SHADER_CACHE_DISABLE=true for cold numbers.
#[test]
#[ignore = "a measurement of cold compiles (tens of seconds and GB)"]
#[expect(
    clippy::disallowed_methods,
    reason = "a measurement of wall time; koke-gpu has no Clock to inject"
)]
fn measure_cold_compiles_of_users_shaders() {
    let env = GpuTestEnv::for_timing("measure_cold_compiles_of_users_shaders");
    let names = std::env::var("KOKE_MEASURE_SHADERS").unwrap_or_else(|_| {
        "user/alu1300.frag.spv,user/mat215.frag.spv,user/mat800.frag.spv,user/mat990.frag.spv"
            .into()
    });
    for name in names.split(',') {
        let builder = env.device().pipeline_builder();
        let desc = PipelineDesc {
            vertex: committed_shader("user/plane.vert.spv"),
            fragment: committed_shader(name),
            target: ImageFormat::Rgba16Float,
            blend: Blend::PremultipliedOver,
            geometry: Geometry::Quad,
        };
        let start = std::time::Instant::now();
        let (compiled, peak_kib) = peak_rss_during(|| builder.compile(&desc));
        println!(
            "cold: {name}: {:?} in {:?}, peak RSS {peak_kib} KiB",
            compiled.as_ref().map(Vec::len),
            start.elapsed()
        );
    }
    env.finish();
}

// SPDX-License-Identifier: GPL-3.0-or-later
//! The pipeline helper as kokeWM runs it (m7-plan 4.7, G4), on the GPU: this test binary
//! stands in for `/proc/self/exe` (it runs [`helper_entry`] alone, which becomes the helper
//! when `KOKE_TEST_PIPELINE_HELPER` is set), under the helper's limits watched by
//! `pipeline_run`. The helper's device has no validation (it compiles only); the renderer's
//! device, which builds from the blobs, has.
//!
//! L3 (m7-plan 7): a shader past the helper's limits is refused as `COMPILE_BUDGET` while
//! the main process's loop and memory do not change, and warm builds from blobs do not
//! stall the main loop. The numbers are printed for the record (run with --nocapture).

use std::ffi::OsStr;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use koke_gpu::spirv_bounds::Allowance;
use koke_gpu::testing::{GpuTestEnv, committed_shader};
use koke_gpu::{Blend, GpuDevice, ImageFormat};
use koke_render::{Renderer, UserPipelineKey, UserVertex, ValidatedSpirv};
use koke_time::Clock as _;
use sha2::{Digest as _, Sha256};

use crate::app::clock::MonotonicClock;
use crate::app::shaders::compile_budget::CompileBudget;
use crate::app::shaders::pipeline_helper::{HELPER, HelperLimits};
use crate::app::shaders::pipeline_maker::{Made, MadeSink, MakeJob, PipelineMaker};
use crate::app::shaders::pipeline_protocol::{Outcome, decode_answer, encode_request};
use crate::app::shaders::pipeline_run::{HelperRun, SpawnedHelper};
use crate::app::shaders::pipeline_store::PipelineStore;
use crate::app::shaders::reason::Rejection;
use crate::app::shaders::source::ShaderKind;
use crate::app::ui::ui_clock::{CpuTime as _, ThreadCpu};

const ENTRY: &str = "app::shaders::pipeline_helper::gpu_tests::helper_entry";
const ENTRY_VAR: &str = "KOKE_TEST_PIPELINE_HELPER";
/// ADR-031 decision 18's line: the main loop's longest iteration, on its thread's CPU (AU-T-1:
/// the wall clock also counts the preemptions of a loaded machine running the GPU tests side
/// by side).
const LOOP_LINE: Duration = Duration::from_micros(868);
/// The longest wall time of an iteration that still proves the loop never waits for a build
/// (one takes far longer than this).
const WAIT_LINE: Duration = Duration::from_millis(50);

/// The main loop's longest iteration so far, on the wall clock and on its thread's CPU.
#[derive(Copy, Clone, Debug, Default)]
struct Longest {
    wall: Duration,
    cpu: Duration,
}

impl Longest {
    /// Runs `iteration`, keeping its times if they are the longest.
    fn time<R>(&mut self, iteration: impl FnOnce() -> R) -> R {
        let (wall, cpu) = (MonotonicClock.now(), ThreadCpu.taken());
        let out = iteration();
        self.cpu = self.cpu.max(ThreadCpu.taken().saturating_sub(cpu));
        self.wall = self
            .wall
            .max(MonotonicClock.now().saturating_duration_since(wall));
        out
    }

    /// The loop did not stall: its longest iteration took under [`LOOP_LINE`] of its thread's
    /// CPU and never waited (under [`WAIT_LINE`] of the wall clock).
    #[track_caller]
    fn assert_no_stall(&self, what: &str) {
        assert!(
            self.cpu < LOOP_LINE && self.wall < WAIT_LINE,
            "{what}: the main loop stalled: {self:?}"
        );
    }
}

/// The helper, when this test binary is started as one; nothing otherwise.
#[test]
fn helper_entry() {
    if std::env::var_os(ENTRY_VAR).is_some() {
        std::process::exit(super::main());
    }
}

/// This test binary as the helper, under `limits`; `wrapper` runs before it (prlimit).
fn helper(limits: HelperLimits, wrapper: &[&str]) -> SpawnedHelper {
    let exe = std::env::current_exe().expect("the test binary");
    let exe = exe.to_str().expect("a UTF-8 path");
    let mut args: Vec<&str> = wrapper.to_vec();
    args.extend([exe, "--exact", ENTRY, "--nocapture", "--test-threads=1"]);
    let program = if wrapper.is_empty() { exe } else { wrapper[0] };
    SpawnedHelper::new(OsStr::new(program), &[], limits)
        .with_args(&args)
        .with_env(ENTRY_VAR, OsStr::new("1"))
}

fn words(name: &str) -> Arc<[u32]> {
    committed_shader(name).words().into()
}

fn key(words: &[u32]) -> UserPipelineKey {
    let bytes: Vec<u8> = words.iter().flat_map(|w| w.to_le_bytes()).collect();
    UserPipelineKey {
        abi: 1,
        words: Sha256::digest(bytes).into(),
        vertex: UserVertex::Plane,
        target: ImageFormat::Rgba16Float,
        blend: Blend::PremultipliedOver,
    }
}

fn shader(words: Arc<[u32]>) -> ValidatedSpirv {
    ValidatedSpirv::new(words, UserVertex::Plane, Allowance { demote: true }, true)
        .expect("within the bounds")
}

fn node(gpu: &GpuDevice) -> u64 {
    gpu.info().render_node.as_dev()
}

/// The process's resident memory, in KiB.
fn rss_kib() -> u64 {
    std::fs::read_to_string("/proc/self/status")
        .ok()
        .and_then(|s| {
            s.lines()
                .find_map(|l| l.strip_prefix("VmRSS:"))
                .and_then(|v| v.trim().trim_end_matches("kB").trim().parse().ok())
        })
        .unwrap_or(0)
}

struct ToChannel(Mutex<Sender<(UserPipelineKey, Made)>>);

impl MadeSink for ToChannel {
    fn deliver(&self, key: UserPipelineKey, made: Made) {
        let _ = self.0.lock().expect("the sink").send((key, made));
    }
}

/// Runs a main loop of 144 Hz frames (a poll of the table and a lookup each) until
/// `made` delivers; returns the result, the loop's longest iteration and the frames.
fn loop_until_made(
    renderer: &mut Renderer,
    made: &Receiver<(UserPipelineKey, Made)>,
    look_up: &UserPipelineKey,
) -> (Made, Longest, u32) {
    let mut longest = Longest::default();
    let mut frames = 0;
    loop {
        longest.time(|| {
            let _ = renderer.user_pipelines_mut().poll();
            let _ = renderer.user_pipelines().get(look_up);
        });
        frames += 1;
        if let Ok((_, result)) = made.recv_timeout(Duration::from_micros(6_944)) {
            return (result, longest, frames);
        }
        assert!(frames < 144 * 60, "the helper took over a minute");
    }
}

/// The product's helper compiles a blob for the device of the node it is given, and the
/// renderer's worker builds the pipeline from it without compiling.
#[test]
fn the_helper_compiles_a_blob_the_renderer_builds_from() {
    let env = GpuTestEnv::new("the_helper_compiles_a_blob_the_renderer_builds_from");
    let discard = words("user/discard.frag.spv");
    let key = key(&discard);
    let request = encode_request(
        node(env.device()),
        &key,
        ShaderKind::WindowPlane.number(),
        &discard,
    );
    let answer = helper(HELPER, &[])
        .run(&request, 32 << 20)
        .expect("the helper answers");
    let answer = decode_answer(&answer).expect("an answer");
    let Outcome::Blob(blob) = answer.outcome else {
        panic!("{answer:?}");
    };
    assert_eq!(answer.identity, env.device().cache_identity());
    println!(
        "helper: discard blob {} B, helper peak RSS {} KiB",
        blob.len(),
        answer.peak_kib
    );
    let mut renderer = Renderer::new(env.device()).expect("a renderer");
    let table = renderer.user_pipelines_mut();
    table.request(key, shader(discard), blob.into());
    let finished = loop {
        let finished = table.poll();
        if !finished.is_empty() {
            break finished;
        }
        std::thread::sleep(Duration::from_millis(1));
    };
    assert!(finished[0].outcome.is_ok(), "{finished:?}");
    drop(renderer);
    env.finish();
}

/// L3 (m7-plan 4.7 and 7): a shader whose cold compile runs past the helper's limits is
/// refused as `COMPILE_BUDGET`, recorded for the driver (the next start refuses it without
/// a helper), while the main process's loop does not stall and its memory does not grow.
/// The heaviest shader within the weighted bounds (215 inverses: 1.3 s and 133 MB cold)
/// stands for P0-3's mat990 class, which G1's weights now refuse before any helper (G4
/// measured mat800 at 11.5 s and mat990 at 16.3 s and 0.94 GB: past the 10 s); the
/// helper's CPU limit, then its memory limit, is lowered so that it runs past it.
#[test]
fn l3_a_shader_past_the_helpers_limits_is_refused_while_the_main_loop_runs() {
    let env =
        GpuTestEnv::new("l3_a_shader_past_the_helpers_limits_is_refused_while_the_main_loop_runs");
    let identity = env.device().cache_identity();
    let mut renderer = Renderer::new(env.device()).expect("a renderer");
    // NVIDIA's Vulkan driver can reach ~230 MiB RSS even for discard.frag.spv, whereas
    // mat215.frag.spv peaks above ~318 MiB; keep 96 MiB on Intel and use 256 MiB on NVIDIA.
    let rss_limit_mib = if identity.vendor_id == 0x10de {
        256
    } else {
        96
    };
    let rss_label = format!("RSS {rss_limit_mib} MiB");
    for (what, limits) in [
        (
            "CPU 1 s",
            HelperLimits {
                cpu_seconds: 1,
                ..HELPER
            },
        ),
        (
            rss_label.as_str(),
            HelperLimits {
                rss_bytes: rss_limit_mib << 20,
                ..HELPER
            },
        ),
    ] {
        past_the_limits(&env, &mut renderer, identity, what, limits);
    }
    drop(renderer);
    env.finish();
}

/// One case of the L3 above: the helper under `limits` (`what`).
fn past_the_limits(
    env: &GpuTestEnv,
    renderer: &mut Renderer,
    identity: koke_gpu::CacheIdentity,
    what: &str,
    limits: HelperLimits,
) {
    let state = tempfile::tempdir().expect("a state directory");
    let mat = words("user/mat215.frag.spv");
    let mat_key = key(&mat);
    let store = Arc::new(Mutex::new(PipelineStore::new(
        Some(state.path()),
        identity,
        "test",
    )));
    let (tx, made) = channel();
    let maker = PipelineMaker::start(
        helper(limits, &[]),
        Arc::clone(&store),
        CompileBudget::new(Some(state.path())),
        identity,
        ToChannel(Mutex::new(tx)),
    );
    // A first pipeline that the helper makes within its limits: the maker's thread and its
    // first helper's spawn are in the baseline then.
    let discard = words("user/discard.frag.spv");
    maker.submit(MakeJob {
        key: key(&discard),
        kind: ShaderKind::WindowPlane,
        words: discard,
        node: node(env.device()),
        fresh: false,
    });
    let (first, _, _) = loop_until_made(renderer, &made, &mat_key);
    assert!(matches!(first, Made::Blob(_)), "{what}: {first:?}");
    let job = MakeJob {
        key: mat_key,
        kind: ShaderKind::WindowPlane,
        words: mat,
        node: node(env.device()),
        fresh: false,
    };
    let rss_before = rss_kib();
    let start = MonotonicClock.now();
    maker.submit(job.clone());
    let (result, longest, frames) = loop_until_made(renderer, &made, &mat_key);
    let took = MonotonicClock.now().saturating_duration_since(start);
    let rss_after = rss_kib();
    println!(
        "L3: mat215 under {what}: {result:?} after {took:?}; main loop {frames} frames, \
         longest {longest:?}; main RSS {rss_before} -> {rss_after} KiB"
    );
    assert!(
        matches!(&result, Made::Rejected(r) if r.reason == Rejection::CompileBudget),
        "{what}: {result:?}"
    );
    longest.assert_no_stall(what);
    assert!(
        rss_after.saturating_sub(rss_before) < 4 << 10,
        "{what}: the main process grew: {rss_before} -> {rss_after} KiB"
    );
    drop(maker);

    let (tx, made) = channel();
    let maker = PipelineMaker::start(
        helper(limits, &[]),
        store,
        CompileBudget::new(Some(state.path())),
        identity,
        ToChannel(Mutex::new(tx)),
    );
    let start = MonotonicClock.now();
    maker.submit(job);
    let (_, again) = made.recv_timeout(Duration::from_secs(5)).expect("a result");
    assert!(
        matches!(&again, Made::Rejected(r) if r.reason == Rejection::CompileBudget),
        "{what}: {again:?}"
    );
    assert!(
        MonotonicClock.now().saturating_duration_since(start) < Duration::from_millis(500),
        "{what}: refused from the record, without a helper"
    );
}

/// G4's gate (m7-plan 4.7): warm builds from blobs (alu, and the heaviest inverse chain)
/// run on the renderer's worker and do not stall the main loop, whose iterations only
/// poll and look up. The blobs come from the product's helper.
#[test]
fn warm_builds_from_blobs_do_not_stall_the_main_loop() {
    let env = GpuTestEnv::new("warm_builds_from_blobs_do_not_stall_the_main_loop");
    let mut renderer = Renderer::new(env.device()).expect("a renderer");
    for name in ["user/alu1300.frag.spv", "user/mat215.frag.spv"] {
        let words = words(name);
        let key = key(&words);
        let request = encode_request(node(env.device()), &key, 1, &words);
        let helped = MonotonicClock.now();
        let answer = decode_answer(
            &helper(HELPER, &[])
                .run(&request, 32 << 20)
                .expect("an answer"),
        )
        .expect("an answer");
        let cold = MonotonicClock.now().saturating_duration_since(helped);
        let Outcome::Blob(blob) = answer.outcome else {
            panic!("{name}: {answer:?}");
        };
        let start = MonotonicClock.now();
        renderer
            .user_pipelines_mut()
            .request(key, shader(words), blob.clone().into());
        let mut longest = Longest::default();
        let mut frames = 0_u32;
        let finished = loop {
            let finished = longest.time(|| {
                let finished = renderer.user_pipelines_mut().poll();
                let _ = renderer.user_pipelines().get(&key);
                finished
            });
            frames += 1;
            if !finished.is_empty() {
                break finished;
            }
            std::thread::sleep(Duration::from_micros(500));
        };
        let warm = MonotonicClock.now().saturating_duration_since(start);
        println!(
            "warm: {name}: helper (cold, end to end) {cold:?}, peak RSS {} KiB, blob {} B; \
             worker build {warm:?}; main loop {frames} iterations, longest {longest:?}",
            answer.peak_kib,
            blob.len()
        );
        assert!(finished[0].outcome.is_ok(), "{name}: {finished:?}");
        longest.assert_no_stall(name);
    }
    drop(renderer);
    env.finish();
}

/// Choice (f) (m7-plan 4.7): whether anv opens its device and compiles under RLIMIT_AS or
/// RLIMIT_DATA, set by util-linux's prlimit before the helper starts (as the helper would
/// set them before it opens the device). Prints each case; the decision is the
/// judgment-log's. A measurement: run it by name with --run-ignored.
#[test]
#[ignore = "a measurement of the driver under address-space and data limits"]
fn measure_the_helper_under_address_space_and_data_limits() {
    let env = GpuTestEnv::for_timing("measure_the_helper_under_address_space_and_data_limits");
    let node = node(env.device());
    // Watched loosely: the rlimits are what is measured.
    let loose = HelperLimits {
        rss_bytes: 8 << 30,
        cpu_seconds: 60,
        wall: Duration::from_secs(120),
    };
    for name in ["user/discard.frag.spv", "user/mat215.frag.spv"] {
        let words = words(name);
        let request = encode_request(node, &key(&words), 1, &words);
        for limit in [
            "none",
            "--as=1073741824",
            "--as=2147483648",
            "--as=4294967296",
            "--as=8589934592",
            "--as=17179869184",
            "--data=268435456",
            "--data=1073741824",
            "--data=2147483648",
        ] {
            let wrapper: Vec<&str> = if limit == "none" {
                vec![]
            } else {
                vec!["/usr/bin/prlimit", limit, "--"]
            };
            let start = MonotonicClock.now();
            let ran = helper(loose, &wrapper).run(&request, 32 << 20);
            let took = MonotonicClock.now().saturating_duration_since(start);
            let what = match ran.map(|a| decode_answer(&a)) {
                Ok(Ok(answer)) => format!(
                    "{:?} peak {} KiB log {:?}",
                    match answer.outcome {
                        Outcome::Blob(b) => format!("blob {} B", b.len()),
                        other => format!("{other:?}"),
                    },
                    answer.peak_kib,
                    answer.log
                ),
                Ok(Err(e)) => format!("malformed: {e}"),
                Err(e) => format!("{e}"),
            };
            println!("limits: {name} {limit}: {what} in {took:?}");
        }
    }
    env.finish();
}

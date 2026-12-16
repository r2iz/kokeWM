// SPDX-License-Identifier: GPL-3.0-or-later
//! The S7 acceptance run's GPU hang (m3-plan 7.2; Z2): another process than kokewm keeps the
//! GPU busy with one pass of a bounded loop of about 15 s (`hang::HANG_PASS`), so that the
//! kernel's hang detection may reset the GPU while kokewm's work is queued, the realistic case
//! of a real device loss. On the A770 with GuC, the kernel resets the hung context after the
//! engine's preemption timeout (7.5 s, `hang::RESET_AFTER`), well before the pass would end.
//! The loop ends by itself even without a reset (`hang.frag`'s bound, about 26 s at the
//! nominal rate).
//!
//! Only `scripts/tty-run.sh`'s hang run starts it, after the user typed `HANG`: it refuses
//! to start without the arguments `--confirm HANG` and `KOKEWM_S7_HANG_RUN` set. The gates
//! refuse its name, and no test builds it (feature `s7-hang`). Build it for the session from
//! the subject's tree, with its build ID (the run's pre-check looks for it in the tool):
//!   KOKEWM_BUILD_ID=$(scripts/tty-run.sh --build-id) CARGO_TARGET_DIR=target/tty-subject \
//!     cargo build --offline --locked --profile session -p koke-render --features s7-hang \
//!     --example s7_hang
//!
//! It reports on standard output: its build, the device, each calibration pass, the hang
//! pass, its fence's status and time against the pass's own length, whether the device was
//! lost, and last the hang pass's outcome as `result=<name>` (`hang::HangOutcome`, written by
//! `hang::run_pass`), whose exit code it ends with: 0 only when the fence signaled (`ended`);
//! 3 when the pass was not submitted (`not-submitted`), 4 when the fence did not signal in
//! time (`not-ended`), 5 when the wait failed (`wait-failed`). An error before the hang pass
//! ends it with 1 and no `result=` line, a refusal with 2.

use std::env;
use std::error::Error;
use std::ffi::OsString;
use std::io;
use std::num::NonZeroU32;
use std::path::Path;
use std::process::ExitCode;
use std::time::{Duration, Instant};

use koke_gpu::{DeviceEpoch, DeviceOptions, DrmNodeId, GpuDevice, SyncError, Validation};
use koke_render::hang::{self, BoundedLoop, Calibration, HANG_PASS, RESET_AFTER};
use koke_resource::census::Census;
use koke_resource::retire::GpuPoint;

/// Which build this is: `KOKEWM_BUILD_ID` when it was built (`scripts/tty-run.sh --build-id`
/// makes one from the source tree), as kokewm's.
const BUILD_ID: &str = match option_env!("KOKEWM_BUILD_ID") {
    Some(id) => id,
    None => "unknown",
};
/// The render node kokewm and the GPU tests use on this machine.
const RENDER_NODE: &str = "/dev/dri/renderD128";
/// A first pass, not timed, that brings the GPU's clocks up: about 150 ms at the nominal rate.
const WARM_UP: u32 = 150 * BoundedLoop::NOMINAL_ITERATIONS_PER_MS;
/// Passes of no iterations; the shortest is the fixed cost of a submission.
const EMPTY_PASSES: usize = 3;
/// Calibration passes double their iterations until one takes this long.
const CALIBRATION_TARGET: Duration = Duration::from_millis(150);
/// The most iterations of a calibration pass: about 300 ms at the nominal rate.
const MAX_CALIBRATION: u32 = 300 * BoundedLoop::NOMINAL_ITERATIONS_PER_MS;
/// How long a calibration pass may take before the tool gives up.
const CALIBRATION_WAIT: Duration = Duration::from_secs(2);
/// How long the tool waits for the hang pass's fence: past the shader's bound at the
/// nominal rate (about 26 s) and the kernel's reset.
const HANG_WAIT: Duration = Duration::from_secs(60);

fn main() -> ExitCode {
    let args: Vec<OsString> = env::args_os().skip(1).collect();
    if let Err(refusal) = hang::consent(&args, env::var_os(hang::RUN_VAR).as_deref()) {
        eprintln!("s7-hang: {refusal}");
        return ExitCode::from(2);
    }
    match run() {
        Ok(code) => code,
        Err(e) => {
            eprintln!("s7-hang: {e}");
            ExitCode::FAILURE
        }
    }
}

/// Everything up to the hang pass, then the pass (`hang::run_pass`), whose exit code it
/// returns.
fn run() -> Result<ExitCode, Box<dyn Error>> {
    println!("s7-hang build={BUILD_ID}");
    let gpu = GpuDevice::open(DeviceOptions {
        node: DrmNodeId::from_path(Path::new(RENDER_NODE))?,
        census: Census::default(),
        validation: Validation::Off,
        max_in_flight: NonZeroU32::MIN,
        epoch: DeviceEpoch::FIRST,
        timeline_from: GpuPoint::ZERO,
    })?;
    let info = gpu.info();
    println!("device: {} ({}) at {RENDER_NODE}", info.name, info.driver);
    let pass = BoundedLoop::new(&gpu)?;

    let rate = calibrate(&pass)?;
    if rate.off_nominal() {
        println!(
            "warning: {:.0} iterations per ms is far from the nominal {} (the short passes may \
             have run at other clocks): the pass may be shorter or longer than planned",
            rate.iterations_per_ms(),
            BoundedLoop::NOMINAL_ITERATIONS_PER_MS
        );
    }
    let iterations = rate.iterations_for(HANG_PASS);
    let planned = f64::from(iterations) / rate.iterations_per_ms() / 1e3;
    println!(
        "hang pass: {iterations} iterations, about {planned:.1} s at {:.0} iterations per ms \
         (the shader's bound: {})",
        rate.iterations_per_ms(),
        BoundedLoop::MAX_ITERATIONS
    );
    let start = now();
    Ok(hang::run_pass(
        || pass.submit(iterations),
        |fence| {
            let waited = fence.wait_blocking(HANG_WAIT);
            report(&waited, start.elapsed(), planned);
            match gpu.maintain() {
                Ok(_) => println!("device: not lost"),
                Err(e) => println!("device: {e}"),
            }
            waited
        },
        &mut io::stdout(),
    ))
}

/// The hang pass's fence: how its wait ended after `took`, against the pass's own length
/// of about `planned` seconds.
fn report(waited: &Result<bool, SyncError>, took: Duration, planned: f64) {
    let secs = took.as_secs_f64();
    match waited {
        // The kernel signals the fence of a reset pass too (with an error the wait does not
        // read): a fence well before the pass's own length means a reset ended it.
        Ok(true) => {
            println!("fence: signaled after {secs:.3} s (the pass alone: about {planned:.1} s)");
            if took < RESET_AFTER {
                println!(
                    "warning: the pass ended after {secs:.3} s, before the kernel's {:.1} s: \
                     no reset could come",
                    RESET_AFTER.as_secs_f64()
                );
            }
        }
        Ok(false) => println!("fence: not signaled within {} s", HANG_WAIT.as_secs()),
        Err(e) => println!("fence: the wait failed after {secs:.3} s: {e}"),
    }
}

/// The loop's rate: a warm-up pass (not counted), passes of no iterations, then passes from
/// about a millisecond up, doubling, until one takes [`CALIBRATION_TARGET`].
fn calibrate(pass: &BoundedLoop) -> Result<Calibration, Box<dyn Error>> {
    timed(pass, WARM_UP)?;
    let mut passes = Vec::new();
    for _ in 0..EMPTY_PASSES {
        passes.push((0, timed(pass, 0)?));
    }
    let mut iterations = BoundedLoop::NOMINAL_ITERATIONS_PER_MS;
    loop {
        let took = timed(pass, iterations)?;
        println!(
            "calibration: {iterations} iterations in {:.3} ms",
            took.as_secs_f64() * 1e3
        );
        passes.push((iterations, took));
        if took >= CALIBRATION_TARGET || iterations * 2 > MAX_CALIBRATION {
            break;
        }
        iterations *= 2;
    }
    Calibration::of(&passes).ok_or_else(|| "the calibration passes took no time".into())
}

/// The time from the submission of a pass of `iterations` to its fence.
fn timed(pass: &BoundedLoop, iterations: u32) -> Result<Duration, Box<dyn Error>> {
    let start = now();
    let fence = pass.submit(iterations)?;
    if !fence.wait_blocking(CALIBRATION_WAIT)? {
        return Err(format!("a calibration pass of {iterations} iterations did not end").into());
    }
    Ok(start.elapsed())
}

#[allow(
    clippy::disallowed_methods,
    reason = "the tool times GPU work; it has no Clock to inject"
)]
fn now() -> Instant {
    Instant::now()
}

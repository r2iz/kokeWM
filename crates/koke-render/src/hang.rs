// SPDX-License-Identifier: GPL-3.0-or-later
//! The bounded loop of the S7 acceptance run's GPU hang (m3-plan 7.2; Z2): a pass whose
//! fragments each run a hash chain of a given length, on a 64x64 target of its own. The
//! loop is bounded in the shader (`hang.frag`), so that every pass ends by itself, even when
//! no GPU reset comes. Its users are the S7 tool (`examples/s7_hang.rs`, feature `s7-hang`),
//! which runs one pass of about 15 s from another process than kokewm's, and the GPU tests,
//! which run passes of about a millisecond.

use std::ffi::{OsStr, OsString};
use std::fmt::Display;
use std::io::Write;
use std::process::ExitCode;
use std::time::Duration;

use koke_gpu::{
    GpuDevice, GpuError, Image, ImageDesc, ImageFormat, ImageUsage, Load, MemoryCategory, Pipeline,
    PipelineDesc, PxRect, RenderFence, SubmitError, Target,
};

use crate::plan::{self, PipelineKind, Push};

/// The variable only `scripts/tty-run.sh` sets for the tool, after the user typed `HANG`.
pub const RUN_VAR: &str = "KOKEWM_S7_HANG_RUN";
/// The arguments the tool takes, and nothing else.
pub const CONFIRMATION: [&str; 2] = ["--confirm", "HANG"];

/// How long the tool's hang pass runs at the calibrated rate: the approved 15 s (m3-plan 7.2),
/// twice [`RESET_AFTER`], and short of the shader's bound at the nominal rate.
pub const HANG_PASS: Duration = Duration::from_secs(15);
/// The kernel's preemption timeout of the render engine here (r0-i915.md): a pass shorter
/// than this ends before any reset can come.
pub const RESET_AFTER: Duration = Duration::from_millis(7500);

/// A pipeline of the bounded loop and its target.
#[derive(Debug)]
pub struct BoundedLoop {
    gpu: GpuDevice,
    pipeline: Pipeline,
    target: Image,
}

/// Why the bounded loop's pass could not be set up or submitted.
#[derive(Debug, thiserror::Error)]
pub enum HangError {
    /// A GPU operation failed.
    #[error(transparent)]
    Gpu(#[from] GpuError),
    /// The submission failed.
    #[error(transparent)]
    Submit(#[from] SubmitError),
}

impl BoundedLoop {
    /// The width and height of the target.
    pub const SIZE: u32 = 64;
    /// The iterations that take about a millisecond on the A770 at [`Self::SIZE`] (the delay
    /// pipeline's measured rate, M1b G2; an approximation elsewhere).
    pub const NOMINAL_ITERATIONS_PER_MS: u32 = plan::DELAY_ITERATIONS_PER_MS;
    /// The shader's bound (`MAX_ITERATIONS` of `hang.frag`): about 26 s at the nominal rate.
    pub const MAX_ITERATIONS: u32 = 1 << 29;

    /// Creates the pipeline and the target on `gpu`.
    pub fn new(gpu: &GpuDevice) -> Result<Self, HangError> {
        let kind = PipelineKind::BoundedLoop;
        let format = ImageFormat::Rgba16Float;
        let (vertex, fragment) = kind.shaders();
        let pipeline = gpu.create_pipeline(&PipelineDesc {
            vertex,
            fragment,
            target: format,
            blend: kind.blend(),
            geometry: kind.geometry(),
        })?;
        let target = gpu.create_image(&ImageDesc {
            width: Self::SIZE,
            height: Self::SIZE,
            format,
            usage: ImageUsage {
                sampled: false,
                render_target: true,
                upload_dst: false,
                copy_src: false,
            },
            opaque: false,
            category: MemoryCategory::SceneBuffer,
            mip_levels: 1,
        })?;
        Ok(Self {
            gpu: gpu.clone(),
            pipeline,
            target,
        })
    }

    /// Submits one pass in which every fragment runs `iterations` steps of the loop (at most
    /// [`Self::MAX_ITERATIONS`]); its fence signals when the pass has ended.
    pub fn submit(&self, iterations: u32) -> Result<RenderFence, HangError> {
        let mut submission = self.gpu.begin_submission()?;
        let area = PxRect {
            x: 0,
            y: 0,
            width: Self::SIZE,
            height: Self::SIZE,
        };
        {
            let mut pass =
                submission.render(Target::Image(&self.target), Load::Discard, area, &[])?;
            pass.draw(&self.pipeline, &Push::Delay { iterations }.bytes(), None)?;
        }
        Ok(submission.submit()?)
    }
}

/// The loop's rate, measured by short passes.
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct Calibration {
    per_ms: f64,
}

impl Calibration {
    /// The rate from passes of `(iterations, time from submit to fence)`: the slope between
    /// the shortest of the passes of the fewest iterations and the pass of the most, so that
    /// the fixed cost of a submission drops out. `None` without two passes of different
    /// counts, or if the longer did not take longer.
    pub fn of(passes: &[(u32, Duration)]) -> Option<Self> {
        let low = passes.iter().min_by_key(|(n, took)| (*n, *took))?;
        let high = passes.iter().max_by_key(|(n, _)| *n)?;
        let ms = high.1.as_secs_f64() * 1e3 - low.1.as_secs_f64() * 1e3;
        let per_ms = f64::from(high.0 - low.0) / ms;
        (high.0 > low.0 && ms > 0.0).then_some(Self { per_ms })
    }

    /// The iterations per millisecond.
    pub fn iterations_per_ms(&self) -> f64 {
        self.per_ms
    }

    /// Whether the rate is more than 1.5 times off [`BoundedLoop::NOMINAL_ITERATIONS_PER_MS`]
    /// either way: the short passes may then have run at other clocks than a long one will.
    pub fn off_nominal(&self) -> bool {
        let ratio = self.per_ms / f64::from(BoundedLoop::NOMINAL_ITERATIONS_PER_MS);
        !(1.0 / 1.5..=1.5).contains(&ratio)
    }

    /// The iterations of a pass of about `time` at this rate, at most the shader's bound.
    pub fn iterations_for(&self, time: Duration) -> u32 {
        let iterations = (self.per_ms * time.as_secs_f64() * 1e3).round();
        iterations.clamp(0.0, f64::from(BoundedLoop::MAX_ITERATIONS)) as u32
    }
}

/// How the tool's hang pass ended, as its last line `result=<name>` and its exit code.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum HangOutcome {
    /// The pass could not be submitted: no hang.
    NotSubmitted,
    /// The pass's fence signaled, after the pass ended by itself or a reset ended it.
    Ended,
    /// The fence did not signal within the tool's wait.
    NotEnded,
    /// The wait for the fence failed.
    WaitFailed,
}

impl HangOutcome {
    /// The outcome of a submitted pass from its fence's wait: signaled, timed out or failed.
    pub fn of_wait<E>(waited: &Result<bool, E>) -> Self {
        match waited {
            Ok(true) => Self::Ended,
            Ok(false) => Self::NotEnded,
            Err(_) => Self::WaitFailed,
        }
    }

    /// The name on the tool's `result=` line.
    pub fn name(self) -> &'static str {
        match self {
            Self::NotSubmitted => "not-submitted",
            Self::Ended => "ended",
            Self::NotEnded => "not-ended",
            Self::WaitFailed => "wait-failed",
        }
    }

    /// The tool's exit code: 0 only for [`Self::Ended`]; the others keep clear of 1 (an error
    /// before the pass) and 2 (a refusal).
    pub fn exit_code(self) -> u8 {
        match self {
            Self::Ended => 0,
            Self::NotSubmitted => 3,
            Self::NotEnded => 4,
            Self::WaitFailed => 5,
        }
    }
}

/// Runs the tool's hang pass: `submit` submits it and `wait` waits for what `submit`
/// returned (its fence). Writes `submit: <error>` on `out` if the submission failed, then
/// the outcome's `result=<name>` line, and returns the tool's exit code for the outcome.
/// The exit code holds even if `out` cannot be written.
pub fn run_pass<F, S: Display, W>(
    submit: impl FnOnce() -> Result<F, S>,
    wait: impl FnOnce(F) -> Result<bool, W>,
    out: &mut impl Write,
) -> ExitCode {
    let outcome = match submit() {
        Ok(fence) => HangOutcome::of_wait(&wait(fence)),
        Err(e) => {
            let _ = writeln!(out, "submit: {e}");
            HangOutcome::NotSubmitted
        }
    };
    let _ = writeln!(out, "result={}", outcome.name());
    ExitCode::from(outcome.exit_code())
}

/// Why the tool refuses to start (m3-plan 7.2: only `scripts/tty-run.sh` runs it, after the
/// user typed `HANG`).
#[derive(Debug, PartialEq, Eq, thiserror::Error)]
pub enum Refusal {
    /// The arguments are not exactly `--confirm HANG`.
    #[error("refusing to start: the only arguments are --confirm HANG")]
    NotConfirmed,
    /// `KOKEWM_S7_HANG_RUN` is not set.
    #[error(
        "refusing to start: {RUN_VAR} is not set (only scripts/tty-run.sh's run sets it, after \
         you typed HANG)"
    )]
    NotFromTheRun,
}

/// Whether the tool may start with the arguments `args` (without the program's name) and
/// the value `run_var` of [`RUN_VAR`].
pub fn consent(args: &[OsString], run_var: Option<&OsStr>) -> Result<(), Refusal> {
    if args.len() != CONFIRMATION.len() || args.iter().zip(CONFIRMATION).any(|(a, c)| a != c) {
        return Err(Refusal::NotConfirmed);
    }
    match run_var {
        Some(value) if !value.is_empty() => Ok(()),
        _ => Err(Refusal::NotFromTheRun),
    }
}

#[cfg(test)]
mod tests {
    use std::ffi::{OsStr, OsString};
    use std::process::ExitCode;
    use std::time::Duration;

    use super::{
        BoundedLoop, Calibration, HANG_PASS, HangOutcome, RESET_AFTER, Refusal, consent, run_pass,
    };

    fn args(words: &[&str]) -> Vec<OsString> {
        words.iter().map(OsString::from).collect()
    }

    #[test]
    fn the_bound_is_the_shaders() {
        let source = include_str!("../shaders/hang.frag");
        assert!(
            source.contains("const uint MAX_ITERATIONS = 1u << 29;"),
            "hang.frag's bound differs from BoundedLoop::MAX_ITERATIONS"
        );
        assert_eq!(BoundedLoop::MAX_ITERATIONS, 1 << 29);
    }

    #[test]
    fn the_rate_is_the_slope_of_the_passes() {
        let ms = |m: f64| Duration::from_secs_f64(m / 1e3);
        let rate =
            Calibration::of(&[(40_000, ms(2.5)), (0, ms(0.5)), (20_000, ms(1.4))]).expect("a rate");
        assert!(
            (rate.iterations_per_ms() - 20_000.0).abs() < 1e-6,
            "{rate:?}"
        );
        assert_eq!(rate.iterations_for(Duration::from_secs(15)), 300_000_000);
        assert_eq!(
            rate.iterations_for(Duration::from_secs(60)),
            BoundedLoop::MAX_ITERATIONS,
            "never past the shader's bound"
        );
        // Of several passes of no iterations, the shortest is the fixed cost of a submission
        // (the first one also pays for the first submission).
        let rate =
            Calibration::of(&[(0, ms(5.0)), (40_000, ms(2.5)), (0, ms(0.5))]).expect("a rate");
        assert!(
            (rate.iterations_per_ms() - 20_000.0).abs() < 1e-6,
            "{rate:?}"
        );
        assert_eq!(Calibration::of(&[(20_000, ms(1.0))]), None);
        assert_eq!(Calibration::of(&[]), None);
        assert_eq!(Calibration::of(&[(0, ms(1.0)), (20_000, ms(1.0))]), None);
    }

    /// A rate far from the nominal one (more than 1.5 times off either way) is worth a
    /// warning: the calibration passes may have run at other clocks than the long pass.
    #[test]
    fn a_rate_far_from_the_nominal_one_is_off() {
        let nominal = f64::from(BoundedLoop::NOMINAL_ITERATIONS_PER_MS);
        let at = |per_ms: f64| {
            let ms = |m: f64| Duration::from_secs_f64(m / 1e3);
            let iterations = (per_ms * 10.0).round() as u32;
            Calibration::of(&[(0, ms(0.5)), (iterations, ms(10.5))]).expect("a rate")
        };
        assert!(!at(nominal).off_nominal());
        assert!(!at(nominal * 1.4).off_nominal());
        assert!(!at(nominal / 1.4).off_nominal());
        assert!(at(nominal * 1.6).off_nominal());
        assert!(at(nominal / 1.6).off_nominal());
    }

    #[test]
    fn the_tool_needs_the_confirmation_and_the_runs_variable() {
        let set = Some(OsStr::new("1"));
        assert_eq!(consent(&args(&["--confirm", "HANG"]), set), Ok(()));
        for refused in [
            &[][..],
            &["--confirm"],
            &["--confirm", "hang"],
            &["HANG"],
            &["--confirm", "HANG", "--confirm", "HANG"],
        ] {
            assert_eq!(
                consent(&args(refused), set),
                Err(Refusal::NotConfirmed),
                "{refused:?}"
            );
        }
        for unset in [None, Some(OsStr::new(""))] {
            assert_eq!(
                consent(&args(&["--confirm", "HANG"]), unset),
                Err(Refusal::NotFromTheRun)
            );
        }
    }

    /// Only a pass whose fence signaled ends the tool with 0; each other outcome has a code of
    /// its own, apart from the refusal's 2 and an error's 1 (C1-03).
    #[test]
    fn only_an_ended_pass_exits_with_zero() {
        assert_eq!(HangOutcome::of_wait::<()>(&Ok(true)), HangOutcome::Ended);
        assert_eq!(
            HangOutcome::of_wait::<()>(&Ok(false)),
            HangOutcome::NotEnded
        );
        assert_eq!(HangOutcome::of_wait(&Err(())), HangOutcome::WaitFailed);
        let all = [
            (HangOutcome::NotSubmitted, "not-submitted", 3),
            (HangOutcome::Ended, "ended", 0),
            (HangOutcome::NotEnded, "not-ended", 4),
            (HangOutcome::WaitFailed, "wait-failed", 5),
        ];
        for (outcome, name, code) in all {
            assert_eq!(
                (outcome.name(), outcome.exit_code()),
                (name, code),
                "{outcome:?}"
            );
        }
    }

    /// The pass is the approved 15 s (C1-04): twice the kernel's preemption timeout, and the
    /// shader's bound does not cut it short at the nominal rate.
    #[test]
    fn the_hang_pass_is_the_approved_15_s() {
        assert_eq!(HANG_PASS, Duration::from_secs(15));
        assert!(HANG_PASS >= 2 * RESET_AFTER);
        let ms = |m: f64| Duration::from_secs_f64(m / 1e3);
        let nominal = f64::from(BoundedLoop::NOMINAL_ITERATIONS_PER_MS);
        let rate = Calibration::of(&[(0, ms(0.5)), ((nominal * 10.0) as u32, ms(10.5))])
            .expect("the nominal rate");
        assert!(rate.iterations_for(HANG_PASS) < BoundedLoop::MAX_ITERATIONS);
    }

    /// The tool's last line and exit code for a submission that failed, with the wait never
    /// called (R2-03).
    #[test]
    fn a_pass_that_was_not_submitted_ends_the_tool_with_3() {
        let mut out = Vec::new();
        let code = run_pass(
            || Err::<(), _>("out of memory"),
            |()| -> Result<bool, ()> { panic!("waited for a pass that was not submitted") },
            &mut out,
        );
        assert_eq!(
            String::from_utf8(out).expect("text"),
            "submit: out of memory\nresult=not-submitted\n"
        );
        assert_eq!(code, ExitCode::from(3));
    }

    /// The tool's last line and exit code for each end of the wait for the submitted pass's
    /// fence, which the wait receives (R2-03).
    #[test]
    fn the_wait_for_the_pass_decides_the_tools_end() {
        let ends: [(Result<bool, &str>, &str, u8); 3] = [
            (Ok(true), "ended", 0),
            (Ok(false), "not-ended", 4),
            (Err("lost"), "wait-failed", 5),
        ];
        for (waited, name, code) in ends {
            let mut out = Vec::new();
            let ended = run_pass(
                || Ok::<_, &str>("the fence"),
                |fence| {
                    assert_eq!(fence, "the fence");
                    waited
                },
                &mut out,
            );
            assert_eq!(
                String::from_utf8(out).expect("text"),
                format!("result={name}\n")
            );
            assert_eq!(ended, ExitCode::from(code), "{name}");
        }
    }
}

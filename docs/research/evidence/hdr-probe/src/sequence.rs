// SPDX-License-Identifier: GPL-3.0-or-later
//! Runs the probe over a `Kms` (plan 4, steps 4–9): the blobs and test images, the baseline
//! commit, the ten TEST_ONLY checks, with --commit the SDR → HDR → SDR switch, and the
//! restore on every path. Each step is logged as it ends, so a kill keeps what was learnt.
//!
//! The probe stops early, restoring first, on a stop signal (`stop` holds its number), at
//! the overall time limit, when an awaited flip does not come, when the device fails, and
//! when the seat pauses the session (then the kernel refuses the restore: see `restore`).
//! A stop before the first commit only releases what was made: nothing is committed.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use crate::atomic::{AtomicRequest, CommitFlags, Errno};
use crate::kms::{Clock, CommitError, Kms, KmsError, Pumped};
use crate::log::Log;
use crate::plan::{ProbePlan, Variant};
use crate::restore::{Restored, SdrGuard};

/// How long the probe may take and how long it shows each image.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Limits {
    /// From the start of the process to the start of the restore.
    pub(crate) total: Duration,
    /// From a flip's commit to its event.
    pub(crate) flip: Duration,
    /// The longest single wait, between checks of the stop flag.
    pub(crate) poll: Duration,
    /// Image 1 (SDR) before the switch, so its modeset and the switch are told apart.
    pub(crate) sdr_hold: Duration,
    /// Image 2 (HDR).
    pub(crate) hdr_hold: Duration,
    /// Image 3 (back in SDR).
    pub(crate) back_hold: Duration,
}

impl Limits {
    pub(crate) const PROBE: Limits = Limits {
        total: Duration::from_secs(60),
        flip: Duration::from_secs(8),
        poll: Duration::from_millis(50),
        sdr_hold: Duration::from_secs(3),
        hdr_hold: Duration::from_secs(8),
        back_hold: Duration::from_secs(3),
    };
}

/// What the probe runs with besides the device.
pub(crate) struct Context<'a, C: Clock> {
    pub(crate) clock: &'a C,
    /// The number of the stop signal received, 0 for none.
    pub(crate) stop: &'a AtomicUsize,
    pub(crate) log: &'a Log,
    pub(crate) limits: Limits,
}

/// Why the probe ended early.
#[derive(Debug, thiserror::Error)]
pub(crate) enum Stopped {
    #[error("the blobs and images could not be made: {0}")]
    Setup(KmsError),
    #[error("signal {0}")]
    Signal(usize),
    #[error("the {0:?} limit passed")]
    TimeLimit(Duration),
    #[error("the seat paused the session")]
    SessionPaused,
    #[error("no page-flip event within {0:?}")]
    NoFlip(Duration),
    #[error("the device failed: {0}")]
    Device(KmsError),
}

/// One TEST_ONLY check.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct TestResult {
    pub(crate) variant: Variant,
    pub(crate) flags: CommitFlags,
    pub(crate) result: Result<(), CommitError>,
}

/// One real commit of the switch.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Timing {
    pub(crate) ioctl: Duration,
    pub(crate) result: Result<(), CommitError>,
    /// From the commit's start to its flip event.
    pub(crate) flip: Option<Duration>,
}

/// The --commit switch: SDR → HDR (variant e) → SDR (the restore request).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Switch {
    /// Variant (e) passed neither TEST_ONLY check.
    Skipped,
    Made {
        flags: CommitFlags,
        to_hdr: Option<Timing>,
        to_sdr: Option<Timing>,
    },
}

/// What a probe found.
#[derive(Debug, Default)]
pub(crate) struct Report {
    /// The baseline's ioctl time, or why the kernel refused it.
    pub(crate) baseline: Option<Result<Duration, CommitError>>,
    pub(crate) tests: Vec<TestResult>,
    pub(crate) switch: Option<Switch>,
    pub(crate) stopped: Option<Stopped>,
    /// None when the probe stopped before its first commit: then nothing was committed.
    pub(crate) restored: Option<Restored>,
}

impl Report {
    /// The least flags variant (e) needed to pass TEST_ONLY: none, ALLOW_MODESET, or neither passed.
    pub(crate) fn least_flags_for_e(&self) -> Option<CommitFlags> {
        let passed = |flags: CommitFlags| {
            self.tests
                .iter()
                .any(|t| t.variant == Variant::All && t.flags == flags && t.result.is_ok())
        };
        if passed(CommitFlags::TEST_ONLY) {
            Some(CommitFlags::NONE)
        } else if passed(CommitFlags::TEST_ONLY | CommitFlags::ALLOW_MODESET) {
            Some(CommitFlags::ALLOW_MODESET)
        } else {
            None
        }
    }
}

impl<C: Clock> Context<'_, C> {
    /// Stops for a signal or at the time limit.
    fn check(&self) -> Result<(), Stopped> {
        match self.stop.load(Ordering::SeqCst) {
            0 => {}
            signal => return Err(Stopped::Signal(signal)),
        }
        if self.clock.now() >= self.limits.total {
            return Err(Stopped::TimeLimit(self.limits.total));
        }
        Ok(())
    }

    fn ms(&self, since: Duration) -> u128 {
        self.clock.now().saturating_sub(since).as_millis()
    }
}

/// The probe of `plan`; with `commit`, the switch too.
pub(crate) fn run_probe<K: Kms, C: Clock>(
    kms: &mut K,
    plan: &ProbePlan,
    commit: bool,
    ctx: &Context<'_, C>,
) -> Report {
    let mut report = Report::default();
    let made = make(kms, plan, commit).map_err(Stopped::Setup);
    if let Err(stopped) = made.and_then(|()| ctx.check()) {
        ctx.log.line(format_args!(
            "stopped before the first commit: {stopped}; nothing was committed"
        ));
        kms.release();
        report.stopped = Some(stopped);
        return report;
    }
    let mut guard = SdrGuard::arm(kms, &plan.restore, ctx.log);
    if let Err(stopped) = steps(&mut guard, plan, commit, ctx, &mut report) {
        ctx.log.line(format_args!("stopped: {stopped}"));
        report.stopped = Some(stopped);
    }
    report.restored = Some(guard.finish());
    kms.release();
    report
}

/// --restore-sdr: `request` committed and read back.
pub(crate) fn run_restore_sdr<K: Kms, C: Clock>(
    kms: &mut K,
    request: &AtomicRequest,
    ctx: &Context<'_, C>,
) -> Restored {
    let mut guard = SdrGuard::arm(kms, request, ctx.log);
    if let Err(stopped) = ready(&mut guard, ctx) {
        ctx.log.line(format_args!("stopped: {stopped}"));
    }
    guard.finish()
}

/// The MODE_ID and metadata blobs and the test images the requests name.
fn make(kms: &mut impl Kms, plan: &ProbePlan, commit: bool) -> Result<(), KmsError> {
    kms.create_mode_blob(&plan.target.mode)?;
    kms.create_hdr_blob(&plan.metadata.to_blob())?;
    let (width, height) = (plan.target.mode.hdisplay, plan.target.mode.vdisplay);
    let images: &[u8] = if commit { &[1, 2, 3] } else { &[1] };
    for &step in images {
        kms.create_image(step, width, height)?;
    }
    Ok(())
}

fn steps<K: Kms, C: Clock>(
    guard: &mut SdrGuard<'_, K>,
    plan: &ProbePlan,
    commit: bool,
    ctx: &Context<'_, C>,
    report: &mut Report,
) -> Result<(), Stopped> {
    ready(guard, ctx)?;
    let started = ctx.clock.now();
    let baseline = guard
        .kms()
        .commit(&plan.baseline, CommitFlags::ALLOW_MODESET);
    ctx.log.line(format_args!(
        "baseline flags=ALLOW_MODESET {} ioctl_ms={}",
        outcome(&baseline),
        ctx.ms(started)
    ));
    report.baseline = Some(baseline.map(|()| ctx.clock.now().saturating_sub(started)));
    if baseline.is_err() {
        ctx.log
            .line("the baseline was refused, so no TEST_ONLY result would mean anything");
        return Ok(());
    }

    for flags in [
        CommitFlags::TEST_ONLY,
        CommitFlags::TEST_ONLY | CommitFlags::ALLOW_MODESET,
    ] {
        for (variant, request) in &plan.variants {
            ready(guard, ctx)?;
            let result = guard.kms().commit(request, flags);
            ctx.log.line(format_args!(
                "test {variant} flags={flags} {}",
                outcome(&result)
            ));
            if master_lost(&result) {
                return Err(Stopped::SessionPaused);
            }
            report.tests.push(TestResult {
                variant: *variant,
                flags,
                result,
            });
        }
    }
    if !commit {
        return Ok(());
    }

    let Some(least) = report.least_flags_for_e() else {
        ctx.log
            .line("switch skipped: (e) passed neither TEST_ONLY check");
        report.switch = Some(Switch::Skipped);
        return Ok(());
    };
    let flags = least | CommitFlags::NONBLOCK | CommitFlags::PAGE_FLIP_EVENT;
    report.switch = Some(Switch::Made {
        flags,
        to_hdr: None,
        to_sdr: None,
    });
    let crtc = plan.target.crtc;
    hold(guard, ctx, ctx.limits.sdr_hold, "image 1 (SDR)")?;
    if !switch(
        guard,
        ctx,
        "to_hdr",
        plan.variant(Variant::All),
        flags,
        crtc,
        report,
    )? {
        return Ok(());
    }
    show(guard, ctx, &plan.flip_to(2), crtc)?;
    hold(
        guard,
        ctx,
        ctx.limits.hdr_hold,
        "image 2 (HDR, about 203 cd/m2)",
    )?;
    if !switch(guard, ctx, "to_sdr", &plan.restore, flags, crtc, report)? {
        return Ok(());
    }
    show(guard, ctx, &plan.flip_to(3), crtc)?;
    hold(guard, ctx, ctx.limits.back_hold, "image 3 (SDR again)")
}

/// Whether KMS refused a commit because the fd is no longer the DRM master: logind drops it
/// before the seat tells of the pause (plan 1.3), so the refusal says nothing of the request.
fn master_lost(result: &Result<(), CommitError>) -> bool {
    matches!(result, Err(CommitError::Rejected(e)) if *e == Errno::EACCES)
}

fn outcome(result: &Result<(), CommitError>) -> String {
    match result {
        Ok(()) => "ok".to_owned(),
        Err(e) => format!("refused {e}"),
    }
}

/// Stops for a signal, the time limit or a paused session; the device must be usable.
fn ready<K: Kms, C: Clock>(
    guard: &mut SdrGuard<'_, K>,
    ctx: &Context<'_, C>,
) -> Result<Pumped, Stopped> {
    pump(guard, ctx, Duration::ZERO)
}

/// One wait of at most `timeout` (and never past the time limit), then the checks.
fn pump<K: Kms, C: Clock>(
    guard: &mut SdrGuard<'_, K>,
    ctx: &Context<'_, C>,
    timeout: Duration,
) -> Result<Pumped, Stopped> {
    ctx.check()?;
    let left = ctx.limits.total.saturating_sub(ctx.clock.now());
    let pumped = guard
        .kms()
        .pump(timeout.min(ctx.limits.poll).min(left))
        .map_err(Stopped::Device)?;
    if !pumped.session_active {
        return Err(Stopped::SessionPaused);
    }
    ctx.check()?;
    Ok(pumped)
}

/// Shows what is on screen for `length`.
fn hold<K: Kms, C: Clock>(
    guard: &mut SdrGuard<'_, K>,
    ctx: &Context<'_, C>,
    length: Duration,
    what: &str,
) -> Result<(), Stopped> {
    ctx.log
        .line(format_args!("showing {what} for {} ms", length.as_millis()));
    let end = ctx.clock.now() + length;
    while ctx.clock.now() < end {
        pump(guard, ctx, end.saturating_sub(ctx.clock.now()))?;
    }
    Ok(())
}

/// Waits for `crtc` to flip, at most `limits.flip` after `since`; the time since `since`.
fn wait_flip<K: Kms, C: Clock>(
    guard: &mut SdrGuard<'_, K>,
    ctx: &Context<'_, C>,
    crtc: u32,
    since: Duration,
) -> Result<Duration, Stopped> {
    let deadline = since + ctx.limits.flip;
    loop {
        let now = ctx.clock.now();
        if now >= deadline {
            return Err(Stopped::NoFlip(ctx.limits.flip));
        }
        if pump(guard, ctx, deadline - now)?.flipped.contains(&crtc) {
            return Ok(ctx.clock.now().saturating_sub(since));
        }
    }
}

/// One real commit of the switch and its flip, recorded in the report as `which`; whether
/// the kernel took it.
fn switch<K: Kms, C: Clock>(
    guard: &mut SdrGuard<'_, K>,
    ctx: &Context<'_, C>,
    which: &str,
    request: &AtomicRequest,
    flags: CommitFlags,
    crtc: u32,
    report: &mut Report,
) -> Result<bool, Stopped> {
    ready(guard, ctx)?;
    let started = ctx.clock.now();
    let result = guard.kms().commit(request, flags);
    let ioctl = ctx.clock.now().saturating_sub(started);
    ctx.log.line(format_args!(
        "switch {which} flags={flags} {} ioctl_ms={}",
        outcome(&result),
        ioctl.as_millis()
    ));
    if master_lost(&result) {
        return Err(Stopped::SessionPaused);
    }
    let slot = match &mut report.switch {
        Some(Switch::Made { to_hdr, to_sdr, .. }) => {
            if which == "to_hdr" {
                to_hdr
            } else {
                to_sdr
            }
        }
        _ => return Ok(false),
    };
    *slot = Some(Timing {
        ioctl,
        result,
        flip: None,
    });
    if result.is_err() {
        return Ok(false);
    }
    let flip = wait_flip(guard, ctx, crtc, started)?;
    ctx.log.line(format_args!(
        "switch {which} flipped flip_ms={}",
        flip.as_millis()
    ));
    if let Some(timing) = slot {
        timing.flip = Some(flip);
    }
    Ok(true)
}

/// Flips to a test image and waits for it; a refused flip only leaves the old image.
fn show<K: Kms, C: Clock>(
    guard: &mut SdrGuard<'_, K>,
    ctx: &Context<'_, C>,
    flip: &AtomicRequest,
    crtc: u32,
) -> Result<(), Stopped> {
    ready(guard, ctx)?;
    let started = ctx.clock.now();
    let flags = CommitFlags::NONBLOCK | CommitFlags::PAGE_FLIP_EVENT;
    match guard.kms().commit(flip, flags) {
        Ok(()) => {
            let took = wait_flip(guard, ctx, crtc, started)?;
            ctx.log.line(format_args!(
                "image flip flags={flags} ok flip_ms={}",
                took.as_millis()
            ));
        }
        Err(e) => ctx.log.line(format_args!(
            "image flip flags={flags} refused {e}; the old image stays"
        )),
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::panic::{AssertUnwindSafe, catch_unwind};
    use std::sync::Arc;

    use super::*;
    use crate::atomic::{Object, Value};
    use crate::facts::KmsFacts;
    use crate::hdr_metadata::StaticMetadata;
    use crate::plan::probe_plan;
    use crate::target::choose_target;
    use crate::testing::{Call, FakeKms, SharedBuf, recorded_card1};

    const DP2: Object = Object::Connector(521);
    const TEST: CommitFlags = CommitFlags::TEST_ONLY;
    const MODESET: CommitFlags = CommitFlags::ALLOW_MODESET;

    fn flip() -> CommitFlags {
        CommitFlags::NONBLOCK | CommitFlags::PAGE_FLIP_EVENT
    }

    struct Bench {
        plan: ProbePlan,
        kms: FakeKms,
        log: Log,
        text: SharedBuf,
        stop: Arc<AtomicUsize>,
    }

    impl Bench {
        fn new() -> Self {
            let facts: KmsFacts = recorded_card1();
            let plan = probe_plan(&facts, choose_target(&facts, Some("DP-2")).unwrap()).unwrap();
            let kms = FakeKms::new(151, &[(DP2, 528, 0), (DP2, 8, 0), (DP2, 527, 8)]);
            let text = SharedBuf::default();
            let log = Log::new(vec![Box::new(text.clone())]);
            Self {
                plan,
                kms,
                log,
                text,
                stop: Arc::default(),
            }
        }

        fn run(&mut self, commit: bool) -> Report {
            let clock = self.kms.clock.clone();
            let ctx = Context {
                clock: &clock,
                stop: &self.stop,
                log: &self.log,
                limits: Limits::PROBE,
            };
            run_probe(&mut self.kms, &self.plan, commit, &ctx)
        }

        /// Whether the last commit wrote the initial colorimetry blocking with ALLOW_MODESET.
        fn ended_restored(&self) -> bool {
            let commits = self.kms.commits();
            let (request, flags, result) = commits.last().expect("a commit");
            *request == &self.plan.restore
                && *flags == MODESET
                && result.is_ok()
                && self.kms.value(DP2, 528) == Some(0)
                && self.kms.value(DP2, 8) == Some(0)
                && self.kms.value(DP2, 527) == Some(8)
        }

        fn flags_of(&self) -> Vec<CommitFlags> {
            self.kms.commits().iter().map(|c| c.1).collect()
        }
    }

    /// i915 as expected: HDR changes need a modeset, max bpc alone does not.
    fn modeset_for_hdr(request: &AtomicRequest, flags: CommitFlags) -> Result<(), Errno> {
        let hdr = request.writes().iter().any(|w| {
            w.property != "max bpc"
                && w.object == DP2
                && w.value != Value::Raw(0)
                && w.property != "CRTC_ID"
        });
        if hdr && !flags.contains(MODESET) {
            Err(Errno::EINVAL)
        } else {
            Ok(())
        }
    }

    #[test]
    fn a_probe_makes_image_1_and_the_blobs_then_tests_a_to_e_without_and_with_modeset() {
        let mut bench = Bench::new();
        bench.kms.answer(modeset_for_hdr);
        let report = bench.run(false);
        assert!(bench.kms.calls.starts_with(&[
            Call::ModeBlob("3840x2160@60.000".into()),
            Call::HdrBlob(StaticMetadata::probe().to_blob()),
            Call::Image(1, 3840, 2160),
        ]));
        assert_eq!(report.baseline.map(|b| b.is_ok()), Some(true));
        let table: Vec<(char, CommitFlags, bool)> = report
            .tests
            .iter()
            .map(|t| (t.variant.letter(), t.flags, t.result.is_ok()))
            .collect();
        assert_eq!(
            table,
            [
                ('a', TEST, true),
                ('b', TEST, false),
                ('c', TEST, false),
                ('d', TEST, false),
                ('e', TEST, false),
                ('a', TEST | MODESET, true),
                ('b', TEST | MODESET, true),
                ('c', TEST | MODESET, true),
                ('d', TEST | MODESET, true),
                ('e', TEST | MODESET, true),
            ]
        );
        let mut flags = vec![MODESET];
        flags.extend([TEST; 5]);
        flags.extend([TEST | MODESET; 5]);
        flags.push(MODESET);
        assert_eq!(
            bench.flags_of(),
            flags,
            "only the baseline and the restore are real commits"
        );
        assert_eq!(bench.kms.commits()[0].0, &bench.plan.baseline);
        assert!(bench.ended_restored());
        assert!(report.restored.as_ref().is_some_and(Restored::verified));
        assert!(report.stopped.is_none());
        assert_eq!(bench.kms.calls.last(), Some(&Call::Release));
        assert!(
            bench.text.text().contains("test (e)"),
            "{}",
            bench.text.text()
        );
    }

    #[test]
    fn a_setup_failure_releases_what_was_made_and_commits_nothing() {
        let mut bench = Bench::new();
        bench.kms.fail_image(2);
        let report = bench.run(true);
        assert!(
            matches!(report.stopped, Some(Stopped::Setup(_))),
            "{:?}",
            report.stopped
        );
        assert!(report.restored.is_none(), "{:?}", report.restored);
        assert!(bench.kms.commits().is_empty());
        assert!(!bench.kms.calls.contains(&Call::Image(3, 3840, 2160)));
        assert_eq!(bench.kms.calls.last(), Some(&Call::Release));
        assert!(
            bench.text.text().contains("nothing was committed"),
            "{}",
            bench.text.text()
        );
    }

    #[test]
    fn a_refused_baseline_skips_the_tests_and_still_restores() {
        let mut bench = Bench::new();
        let mut first = true;
        bench.kms.answer(move |_, _| {
            if std::mem::take(&mut first) {
                Err(Errno::EINVAL)
            } else {
                Ok(())
            }
        });
        let report = bench.run(true);
        assert_eq!(
            report.baseline,
            Some(Err(CommitError::Rejected(Errno::EINVAL)))
        );
        assert!(report.tests.is_empty());
        assert_eq!(bench.flags_of(), [MODESET, MODESET]);
        assert!(bench.ended_restored());
    }

    #[test]
    fn commit_switches_with_the_least_flags_the_test_needed_and_holds_each_image() {
        let mut bench = Bench::new();
        bench.kms.answer(modeset_for_hdr);
        let report = bench.run(true);
        assert!(bench.kms.calls.contains(&Call::Image(2, 3840, 2160)));
        assert!(bench.kms.calls.contains(&Call::Image(3, 3840, 2160)));
        let commits = bench.kms.commits();
        let real: Vec<(&AtomicRequest, CommitFlags)> = commits
            .iter()
            .filter(|c| !c.1.contains(TEST))
            .map(|c| (c.0, c.1))
            .collect();
        let switch = MODESET | flip();
        assert_eq!(
            real,
            [
                (&bench.plan.baseline, MODESET),
                (bench.plan.variant(Variant::All), switch),
                (&bench.plan.flip_to(2), flip()),
                (&bench.plan.restore, switch),
                (&bench.plan.flip_to(3), flip()),
                (&bench.plan.restore, MODESET),
            ]
        );
        match report.switch {
            Some(Switch::Made {
                flags,
                to_hdr: Some(hdr),
                to_sdr: Some(sdr),
            }) => {
                assert_eq!(flags, switch);
                assert_eq!(
                    (hdr.result, hdr.flip),
                    (Ok(()), Some(Duration::from_millis(20)))
                );
                assert_eq!(
                    (sdr.result, sdr.flip),
                    (Ok(()), Some(Duration::from_millis(20)))
                );
            }
            other => panic!("{other:?}"),
        }
        let now = bench.kms.clock.now();
        assert!(
            now >= Duration::from_secs(14) && now < Duration::from_secs(15),
            "{now:?}"
        );
        assert!(bench.ended_restored());
    }

    #[test]
    fn a_switch_that_passed_without_modeset_is_made_without_it() {
        let mut bench = Bench::new();
        bench.run(true);
        let flags = bench.flags_of();
        assert!(flags.contains(&flip()), "{flags:?}");
        assert!(!flags.contains(&(MODESET | flip())), "{flags:?}");
    }

    #[test]
    fn no_switch_when_e_failed_both_tests() {
        let mut bench = Bench::new();
        bench.kms.answer(|r, f| {
            if f.contains(TEST) && r.writes().len() == 3 {
                Err(Errno::EINVAL)
            } else {
                Ok(())
            }
        });
        let report = bench.run(true);
        assert_eq!(report.switch, Some(Switch::Skipped));
        assert!(
            bench
                .kms
                .commits()
                .iter()
                .all(|c| c.1 == MODESET || c.1.contains(TEST))
        );
        assert!(bench.ended_restored());
    }

    #[test]
    fn a_refused_switch_commit_ends_the_switch_and_restores() {
        let mut bench = Bench::new();
        bench.kms.answer(|r, f| {
            if !f.contains(TEST) && f.contains(CommitFlags::NONBLOCK) && r.writes().len() == 3 {
                Err(Errno::EINVAL)
            } else {
                Ok(())
            }
        });
        let report = bench.run(true);
        match report.switch {
            Some(Switch::Made {
                to_hdr: Some(hdr),
                to_sdr: None,
                ..
            }) => {
                assert_eq!(hdr.result, Err(CommitError::Rejected(Errno::EINVAL)));
            }
            other => panic!("{other:?}"),
        }
        assert!(report.stopped.is_none(), "{:?}", report.stopped);
        let now = bench.kms.clock.now();
        assert!(
            now < Limits::PROBE.sdr_hold + Duration::from_secs(1),
            "no flip is awaited after a refused switch: {now:?}"
        );
        assert!(bench.ended_restored());
    }

    #[test]
    fn a_signal_while_hdr_is_shown_restores_sdr() {
        let mut bench = Bench::new();
        let flag = bench.stop.clone();
        bench.kms.signal_at(Duration::from_secs(5), 15, flag);
        let report = bench.run(true);
        assert!(
            matches!(report.stopped, Some(Stopped::Signal(15))),
            "{:?}",
            report.stopped
        );
        assert!(bench.ended_restored());
        assert!(bench.kms.clock.now() < Duration::from_secs(6));
        assert!(
            bench.text.text().contains("signal 15"),
            "{}",
            bench.text.text()
        );
    }

    #[test]
    fn a_signal_before_the_first_commit_commits_nothing() {
        let mut bench = Bench::new();
        bench.stop.store(2, Ordering::SeqCst);
        let report = bench.run(true);
        assert!(
            matches!(report.stopped, Some(Stopped::Signal(2))),
            "{:?}",
            report.stopped
        );
        assert!(report.restored.is_none(), "{:?}", report.restored);
        assert!(bench.kms.commits().is_empty());
        assert_eq!(bench.kms.calls.last(), Some(&Call::Release));
        assert!(
            bench.text.text().contains("nothing was committed"),
            "{}",
            bench.text.text()
        );
    }

    #[test]
    fn a_flip_that_never_comes_restores_sdr() {
        let mut bench = Bench::new();
        bench.kms.flip_delay = None;
        let report = bench.run(true);
        assert!(
            matches!(report.stopped, Some(Stopped::NoFlip(d)) if d == Limits::PROBE.flip),
            "{:?}",
            report.stopped
        );
        assert!(bench.ended_restored());
    }

    #[test]
    fn the_time_limit_restores_sdr() {
        let mut bench = Bench::new();
        bench.kms.clock.advance(Duration::from_secs(55));
        let report = bench.run(true);
        assert!(
            matches!(report.stopped, Some(Stopped::TimeLimit(_))),
            "{:?}",
            report.stopped
        );
        assert!(bench.ended_restored());
        assert!(bench.kms.clock.now() <= Duration::from_secs(60) + Limits::PROBE.poll);
    }

    #[test]
    fn a_panic_restores_sdr_on_the_way_out() {
        let mut bench = Bench::new();
        bench.kms.panic_on_commit(12);
        let clock = bench.kms.clock.clone();
        let ctx = Context {
            clock: &clock,
            stop: &bench.stop,
            log: &bench.log,
            limits: Limits::PROBE,
        };
        let unwound = catch_unwind(AssertUnwindSafe(|| {
            run_probe(&mut bench.kms, &bench.plan, true, &ctx)
        }));
        assert!(unwound.is_err());
        assert!(bench.ended_restored());
    }

    #[test]
    fn a_paused_session_still_tries_the_restore_which_the_kernel_refuses() {
        let mut bench = Bench::new();
        bench.kms.pause_at(Duration::from_secs(5));
        let report = bench.run(true);
        assert!(
            matches!(report.stopped, Some(Stopped::SessionPaused)),
            "{:?}",
            report.stopped
        );
        assert!(
            matches!(report.restored, Some(Restored::SessionLost)),
            "{:?}",
            report.restored
        );
        let commits = bench.kms.commits();
        let not_master = Err(CommitError::Rejected(Errno::EACCES));
        assert_eq!(
            commits.last().copied(),
            Some((&bench.plan.restore, MODESET, not_master))
        );
        assert_eq!(commits.iter().filter(|c| c.2 == not_master).count(), 1);
    }

    /// logind drops the master before the seat tells of the pause (plan 1.3): a TEST_ONLY
    /// refused in that window says nothing about its variant, so the probe stops as for a
    /// pause instead of recording it.
    #[test]
    fn a_test_refused_for_want_of_master_stops_the_probe_as_a_pause() {
        let mut bench = Bench::new();
        bench.kms.drop_master_from(3);
        let report = bench.run(false);
        assert!(
            matches!(report.stopped, Some(Stopped::SessionPaused)),
            "{:?}",
            report.stopped
        );
        let not_master = Err(CommitError::Rejected(Errno::EACCES));
        assert_eq!(
            report.tests.len(),
            2,
            "the baseline's two answered tests only"
        );
        assert!(report.tests.iter().all(|t| t.result != not_master));
    }

    /// The same window at the switch to HDR: the refused switch is no timing.
    #[test]
    fn a_switch_refused_for_want_of_master_stops_the_probe_as_a_pause() {
        let mut bench = Bench::new();
        bench.kms.answer(Box::new(modeset_for_hdr));
        bench.kms.drop_master_from(11);
        let report = bench.run(true);
        assert!(
            matches!(report.stopped, Some(Stopped::SessionPaused)),
            "{:?}",
            report.stopped
        );
        assert!(
            matches!(
                report.switch,
                Some(Switch::Made {
                    to_hdr: None,
                    to_sdr: None,
                    ..
                })
            ),
            "{:?}",
            report.switch
        );
    }

    #[test]
    fn a_failed_wait_restores_sdr() {
        let mut bench = Bench::new();
        bench.kms.fail_pump_at(Duration::from_secs(5));
        let report = bench.run(true);
        assert!(
            matches!(report.stopped, Some(Stopped::Device(_))),
            "{:?}",
            report.stopped
        );
        assert!(bench.ended_restored());
        assert!(report.restored.as_ref().is_some_and(Restored::verified));
    }

    #[test]
    fn restore_sdr_commits_the_request_and_reads_it_back() {
        let mut bench = Bench::new();
        let facts = recorded_card1();
        let request =
            crate::plan::sdr_default(facts.connectors.iter().find(|c| c.id == 521).unwrap())
                .unwrap();
        let clock = bench.kms.clock.clone();
        let ctx = Context {
            clock: &clock,
            stop: &bench.stop,
            log: &bench.log,
            limits: Limits::PROBE,
        };
        let restored = run_restore_sdr(&mut bench.kms, &request, &ctx);
        assert!(restored.verified(), "{restored:?}");
        assert_eq!(bench.flags_of(), [MODESET]);
    }

    #[test]
    fn restore_sdr_in_a_paused_session_is_refused_for_want_of_master() {
        let mut bench = Bench::new();
        bench.kms.pause_at(Duration::ZERO);
        let clock = bench.kms.clock.clone();
        let ctx = Context {
            clock: &clock,
            stop: &bench.stop,
            log: &bench.log,
            limits: Limits::PROBE,
        };
        let restored = run_restore_sdr(&mut bench.kms, &bench.plan.restore, &ctx);
        assert!(matches!(restored, Restored::SessionLost), "{restored:?}");
        assert_eq!(
            bench.kms.commits(),
            [(
                &bench.plan.restore,
                MODESET,
                Err(CommitError::Rejected(Errno::EACCES))
            )]
        );
    }
}

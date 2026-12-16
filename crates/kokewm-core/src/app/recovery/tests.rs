// SPDX-License-Identifier: GPL-3.0-or-later
//! The recovery's order, decide step, policy and watchdog with a fake backend and a fake
//! device factory (L0, no GPU).

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use koke_gpu::{DeviceEpoch, GpuError};
use koke_resource::retire::GpuPoint;
use koke_time::{Clock, ManualClock, MonoTime};

use super::{
    Installed, LostCause, LostGpu, QuiesceOutcome, RealLoss, RebuildHost, Recovery, RecoveryError,
    RecoveryLimits, RecoveryPolicy, RecoveryStep, RenderDeviceFactory, replace_scenes,
};
use crate::input::OutputId;
use crate::output::{FrameId, PresentedFrame};
use crate::vk_smithay::VkSmithayError;

/// What the fake backend and factory were asked to do, in order.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Step {
    Quiesce,
    Detach,
    Create { epoch: DeviceEpoch, from: GpuPoint },
    Outputs,
    Install,
    Redraw,
}

type Log = Rc<RefCell<Vec<Step>>>;

/// The fake device generation the factory opens.
#[derive(Debug)]
struct FakeRenderer {
    epoch: DeviceEpoch,
    formats: &'static str,
}

/// One output of the fake backend: the generation of the scene it shows.
#[derive(Debug)]
struct FakeOutput {
    name: &'static str,
    scene: DeviceEpoch,
}

/// A backend whose old device is at `epoch` and has handed out points up to `submitted`.
struct FakeHost {
    log: Log,
    epoch: DeviceEpoch,
    submitted: GpuPoint,
    formats: &'static str,
    /// What the quiesce proves; `None`: the idle wait fails.
    quiesce: Option<QuiesceOutcome>,
    /// A `vkQueueSubmit2` of the old device returned `VK_ERROR_DEVICE_LOST`.
    submit_failed: bool,
    outputs: Vec<FakeOutput>,
    /// The index of the output whose scene cannot be created.
    scene_fails_at: Option<usize>,
    /// How many devices are still alive after the install (1: the old one is gone).
    devices_after_install: u64,
    installed: Option<DeviceEpoch>,
    /// The backend's time, which its quiesce and its scenes take.
    clock: Rc<ManualClock>,
    quiesce_takes: Duration,
    outputs_take: Duration,
    /// Each output's frame queued last before the loss.
    queued: Vec<(OutputId, FrameId)>,
}

impl FakeHost {
    fn new(log: &Log) -> Self {
        Self {
            log: Rc::clone(log),
            epoch: DeviceEpoch::new(4),
            submitted: GpuPoint::new(100),
            formats: "xr24",
            quiesce: Some(QuiesceOutcome::Idle),
            submit_failed: false,
            outputs: vec![
                FakeOutput {
                    name: "fake-1",
                    scene: DeviceEpoch::new(4),
                },
                FakeOutput {
                    name: "fake-2",
                    scene: DeviceEpoch::new(4),
                },
            ],
            scene_fails_at: None,
            devices_after_install: 1,
            installed: None,
            clock: Rc::new(ManualClock::new(at(1))),
            quiesce_takes: Duration::ZERO,
            outputs_take: Duration::ZERO,
            queued: vec![(OutputId(1), FrameId(50)), (OutputId(2), FrameId(40))],
        }
    }

    fn scenes(&self) -> Vec<DeviceEpoch> {
        self.outputs.iter().map(|o| o.scene).collect()
    }
}

impl RebuildHost for FakeHost {
    type Renderer = FakeRenderer;
    /// The lost generation's handle: its epoch.
    type Remains = DeviceEpoch;

    fn quiesce(&mut self) -> Result<LostGpu<DeviceEpoch>, RecoveryError> {
        self.log.borrow_mut().push(Step::Quiesce);
        self.clock.advance(self.quiesce_takes);
        let outcome = self
            .quiesce
            .ok_or(RecoveryError::Quiesce(GpuError::Vulkan {
                op: "vkDeviceWaitIdle",
                code: -1,
            }))?;
        Ok(LostGpu {
            epoch: self.epoch,
            timeline_from: self.submitted,
            outcome,
            submit_failed: self.submit_failed,
            remains: self.epoch,
        })
    }

    fn detach_old_timeline(&mut self) {
        self.log.borrow_mut().push(Step::Detach);
    }

    fn keeps_formats(&self, new: &FakeRenderer) -> bool {
        new.formats == self.formats
    }

    fn rebuild_outputs(&mut self, new: &mut FakeRenderer) -> Result<(), RecoveryError> {
        self.log.borrow_mut().push(Step::Outputs);
        self.clock.advance(self.outputs_take);
        let fails_at = self.scene_fails_at;
        let mut index = 0;
        replace_scenes(
            &mut self.outputs,
            |output| {
                let this = index;
                index += 1;
                if fails_at == Some(this) {
                    return Err(RecoveryError::Scene {
                        output: output.name.to_owned(),
                        source: VkSmithayError::InvalidSize,
                    });
                }
                Ok(new.epoch)
            },
            |output, scene| output.scene = scene,
        )
    }

    fn install(
        &mut self,
        new: FakeRenderer,
        lost: LostGpu<DeviceEpoch>,
    ) -> Result<Installed, RecoveryError> {
        self.log.borrow_mut().push(Step::Install);
        assert_eq!(lost.remains, self.epoch, "the lost generation's handle");
        self.installed = Some(new.epoch);
        if self.devices_after_install > 1 {
            return Err(RecoveryError::OldDeviceRetained {
                devices: self.devices_after_install,
            });
        }
        Ok(Installed {
            devices: self.devices_after_install,
        })
    }

    fn queued_frames(&self) -> Vec<(OutputId, FrameId)> {
        self.queued.clone()
    }

    fn redraw_all(&mut self) {
        self.log.borrow_mut().push(Step::Redraw);
    }

    fn now(&self) -> MonoTime {
        self.clock.now()
    }
}

/// Opens fake generations, or fails, or opens one with other formats.
struct FakeFactory {
    log: Log,
    fails: bool,
    formats: &'static str,
}

impl FakeFactory {
    fn new(log: &Log) -> Self {
        Self {
            log: Rc::clone(log),
            fails: false,
            formats: "xr24",
        }
    }
}

impl RenderDeviceFactory for FakeFactory {
    type Renderer = FakeRenderer;

    fn create(
        &mut self,
        epoch: DeviceEpoch,
        timeline_from: GpuPoint,
    ) -> Result<FakeRenderer, RecoveryError> {
        self.log.borrow_mut().push(Step::Create {
            epoch,
            from: timeline_from,
        });
        if self.fails {
            return Err(RecoveryError::Create("no render node".into()));
        }
        Ok(FakeRenderer {
            epoch,
            formats: self.formats,
        })
    }
}

/// A point `secs` seconds after the origin.
fn at(secs: u64) -> MonoTime {
    MonoTime::from_since_origin(Duration::from_secs(secs))
}

/// A point `ms` milliseconds after the origin.
fn at_ms(ms: u64) -> MonoTime {
    MonoTime::from_since_origin(Duration::from_millis(ms))
}

fn production() -> Recovery {
    Recovery::new(RecoveryPolicy::default())
}

/// The steps of a whole rebuild of the fake backend at epoch 4 with points up to 100.
fn every_step() -> Vec<Step> {
    vec![
        Step::Quiesce,
        Step::Detach,
        Step::Create {
            epoch: DeviceEpoch::new(5),
            from: GpuPoint::new(100),
        },
        Step::Outputs,
        Step::Install,
        Step::Redraw,
    ]
}

/// Runs a rebuild after one detected loss at 1 s (the time of `host`'s clock), with `host`
/// and `factory`.
fn rebuild_once(
    recovery: &mut Recovery,
    host: &mut FakeHost,
    factory: &mut FakeFactory,
) -> Result<Option<super::Rebuilt>, RecoveryError> {
    assert_eq!(
        recovery.lost(LostCause::Detected, at(1)),
        RecoveryStep::Rebuild
    );
    recovery.run_pending(host, factory)
}

/// B1: quiesce, decide, detach the old timeline, create the next generation from the old
/// device's last point, rebuild every output, install, redraw.
#[test]
fn the_rebuild_runs_its_steps_in_order() {
    let log = Log::default();
    let (mut host, mut factory) = (FakeHost::new(&log), FakeFactory::new(&log));
    let mut recovery = production();

    let rebuilt = rebuild_once(&mut recovery, &mut host, &mut factory)
        .expect("rebuilt")
        .expect("a rebuild was pending");

    assert_eq!(*log.borrow(), every_step());
    assert_eq!(host.scenes(), [DeviceEpoch::new(5); 2]);
    assert_eq!(host.installed, Some(DeviceEpoch::new(5)));
    assert_eq!(rebuilt.n, 1);
    assert_eq!(rebuilt.cause, LostCause::Detected);
    assert_eq!(rebuilt.epoch, DeviceEpoch::new(5));
    assert_eq!(rebuilt.timeline_from, GpuPoint::new(100));
    assert_eq!(rebuilt.outcome, QuiesceOutcome::Idle);
    assert_eq!(rebuilt.devices, 1);
    assert!(!recovery.blocks_rendering());
    assert!(
        matches!(recovery.run_pending(&mut host, &mut factory), Ok(None)),
        "nothing pending any more"
    );
}

/// Nothing runs while no loss is pending.
#[test]
fn without_a_loss_nothing_runs() {
    let log = Log::default();
    let (mut host, mut factory) = (FakeHost::new(&log), FakeFactory::new(&log));
    let mut recovery = production();

    assert!(!recovery.blocks_rendering());
    assert!(matches!(
        recovery.run_pending(&mut host, &mut factory),
        Ok(None)
    ));
    assert!(log.borrow().is_empty());
}

/// B2: a generation that cannot be opened gives up; nothing was rebuilt.
#[test]
fn a_factory_failure_gives_up() {
    let log = Log::default();
    let (mut host, mut factory) = (FakeHost::new(&log), FakeFactory::new(&log));
    factory.fails = true;
    let mut recovery = production();

    let result = rebuild_once(&mut recovery, &mut host, &mut factory);

    assert!(
        matches!(result, Err(RecoveryError::Create(_))),
        "{result:?}"
    );
    assert_eq!(*log.borrow(), every_step()[..3]);
    assert_eq!(host.scenes(), [DeviceEpoch::new(4); 2]);
}

/// B2 (R8e): a scene that cannot be created at the second output swaps no scene, also not
/// the first output's.
#[test]
fn a_scene_failure_at_the_second_output_swaps_nothing_and_gives_up() {
    let log = Log::default();
    let (mut host, mut factory) = (FakeHost::new(&log), FakeFactory::new(&log));
    host.scene_fails_at = Some(1);
    let mut recovery = production();

    let result = rebuild_once(&mut recovery, &mut host, &mut factory);

    assert!(
        matches!(&result, Err(RecoveryError::Scene { output, .. }) if output == "fake-2"),
        "{result:?}"
    );
    assert_eq!(host.scenes(), [DeviceEpoch::new(4); 2], "nothing swapped");
    assert_eq!(*log.borrow(), every_step()[..4]);
    assert_eq!(host.installed, None);
}

/// B2: a generation with other formats than the lost one's gives up before any output is
/// touched.
#[test]
fn changed_formats_give_up() {
    let log = Log::default();
    let (mut host, mut factory) = (FakeHost::new(&log), FakeFactory::new(&log));
    factory.formats = "ab30";
    let mut recovery = production();

    let result = rebuild_once(&mut recovery, &mut host, &mut factory);

    assert!(
        matches!(result, Err(RecoveryError::FormatsChanged)),
        "{result:?}"
    );
    assert_eq!(*log.borrow(), every_step()[..3]);
    assert_eq!(host.scenes(), [DeviceEpoch::new(4); 2]);
}

/// B2 (R3): an idle wait that fails gives up before any hold is dropped or any device is
/// opened.
#[test]
fn a_failed_quiesce_gives_up_before_detaching() {
    let log = Log::default();
    let (mut host, mut factory) = (FakeHost::new(&log), FakeFactory::new(&log));
    host.quiesce = None;
    let mut recovery = production();

    let result = rebuild_once(&mut recovery, &mut host, &mut factory);

    assert!(
        matches!(result, Err(RecoveryError::Quiesce(GpuError::Vulkan { .. }))),
        "{result:?}"
    );
    assert_eq!(*log.borrow(), [Step::Quiesce]);
}

/// B2 (R2): a driver-reported loss whose latest fence did not signal gives up before any
/// hold is dropped, under either policy.
#[test]
fn an_unproven_driver_loss_gives_up_before_detaching() {
    for real_loss in [RealLoss::Exit, RealLoss::Rebuild] {
        let log = Log::default();
        let (mut host, mut factory) = (FakeHost::new(&log), FakeFactory::new(&log));
        host.quiesce = Some(QuiesceOutcome::LostUnproven);
        let mut recovery = Recovery::new(RecoveryPolicy {
            limits: RecoveryLimits::PRODUCTION,
            real_loss,
        });

        let result = rebuild_once(&mut recovery, &mut host, &mut factory);

        assert!(
            matches!(result, Err(RecoveryError::LostWorkUnproven)),
            "{real_loss:?}: {result:?}"
        );
        assert_eq!(*log.borrow(), [Step::Quiesce], "{real_loss:?}");
    }
}

/// B2 (R2, Q6): with `RealLoss::Exit` (`--debug-exit-on-real-loss`), a driver-reported loss
/// is not rebuilt, even with the kernel's proof.
#[test]
fn a_driver_loss_gives_up_when_exit_is_selected() {
    let log = Log::default();
    let (mut host, mut factory) = (FakeHost::new(&log), FakeFactory::new(&log));
    host.quiesce = Some(QuiesceOutcome::LostRetired);
    let mut recovery = Recovery::new(RecoveryPolicy {
        limits: RecoveryLimits::PRODUCTION,
        real_loss: RealLoss::Exit,
    });

    let result = rebuild_once(&mut recovery, &mut host, &mut factory);

    assert!(
        matches!(result, Err(RecoveryError::RealLossNotRebuilt)),
        "{result:?}"
    );
    assert_eq!(*log.borrow(), [Step::Quiesce]);
}

/// B2 (R2), J-12539: under the default policy (`RealLoss::Rebuild` since 2026-12-10), a
/// driver-reported loss with the kernel's proof is rebuilt like an injected one.
#[test]
fn a_retired_driver_loss_is_rebuilt_under_the_default_policy() {
    let log = Log::default();
    let (mut host, mut factory) = (FakeHost::new(&log), FakeFactory::new(&log));
    host.quiesce = Some(QuiesceOutcome::LostRetired);
    assert_eq!(RecoveryPolicy::default().real_loss, RealLoss::Rebuild);
    let mut recovery = production();

    let rebuilt = rebuild_once(&mut recovery, &mut host, &mut factory)
        .expect("rebuilt")
        .expect("a rebuild was pending");

    assert_eq!(rebuilt.outcome, QuiesceOutcome::LostRetired);
    assert_eq!(*log.borrow(), every_step());
}

/// U1210#3: with `RealLoss::Exit` (`--debug-exit-on-real-loss`), a loss the driver reported
/// is not rebuilt, also when the old device then went idle: the cause decides, not only the
/// quiesce.
#[test]
fn a_detected_loss_of_an_idle_device_gives_up_when_exit_is_selected() {
    let log = Log::default();
    let (mut host, mut factory) = (FakeHost::new(&log), FakeFactory::new(&log));
    assert_eq!(host.quiesce, Some(QuiesceOutcome::Idle));
    let mut recovery = Recovery::new(RecoveryPolicy {
        limits: RecoveryLimits::PRODUCTION,
        real_loss: RealLoss::Exit,
    });

    let result = rebuild_once(&mut recovery, &mut host, &mut factory);

    assert!(
        matches!(result, Err(RecoveryError::RealLossNotRebuilt)),
        "{result:?}"
    );
    assert_eq!(*log.borrow(), [Step::Quiesce]);
}

/// U1210#3: an idle device is rebuilt after an injected loss also with `RealLoss::Exit`, and
/// after a detected loss under the default policy.
#[test]
fn an_idle_device_is_rebuilt_after_an_injected_loss_or_by_default() {
    for (cause, real_loss) in [
        (LostCause::Injected, RealLoss::Exit),
        (LostCause::Detected, RealLoss::Rebuild),
    ] {
        let log = Log::default();
        let (mut host, mut factory) = (FakeHost::new(&log), FakeFactory::new(&log));
        let mut recovery = Recovery::new(RecoveryPolicy {
            limits: RecoveryLimits::PRODUCTION,
            real_loss,
        });

        assert_eq!(recovery.lost(cause, at(1)), RecoveryStep::Rebuild);
        let rebuilt = recovery
            .run_pending(&mut host, &mut factory)
            .expect("rebuilt")
            .expect("a rebuild was pending");

        assert_eq!(
            (rebuilt.cause, rebuilt.outcome),
            (cause, QuiesceOutcome::Idle)
        );
        assert_eq!(*log.borrow(), every_step(), "{cause:?}, {real_loss:?}");
    }
}

/// U1210#1 (ADR-021 decision 11): a `vkQueueSubmit2` that the driver failed with the loss is
/// assumed to have queued nothing, so it changes nothing of the rebuild: a retired loss
/// with one is rebuilt under the default policy, and the `gpu recovered` line says so
/// (`submit_failed=true`). Ending the session on it instead (as `LostUnproven`) is the
/// user's alternative.
#[test]
fn a_failed_submission_is_logged_and_changes_nothing() {
    use crate::testkit::log_capture::capture;

    let log = Log::default();
    let (mut host, mut factory) = (FakeHost::new(&log), FakeFactory::new(&log));
    host.quiesce = Some(QuiesceOutcome::LostRetired);
    host.submit_failed = true;
    let mut recovery = production();

    let (rebuilt, logged) = capture(|| rebuild_once(&mut recovery, &mut host, &mut factory));

    let rebuilt = rebuilt.expect("rebuilt").expect("a rebuild was pending");
    assert!(rebuilt.submit_failed);
    assert_eq!(rebuilt.outcome, QuiesceOutcome::LostRetired);
    assert_eq!(*log.borrow(), every_step());
    let [recovered] = logged.lines("gpu recovered")[..] else {
        panic!("one rebuild: {logged:?}");
    };
    assert_eq!(recovered.field("submit_failed"), Some("true"));
}

/// U1210#10: the `gpu recovered` line names how the loss was seen (`cause=`) apart from
/// what the quiesce proved (`outcome=`): a loss the driver reported, whose device then went
/// idle, is `cause=Detected` with `outcome=idle`.
#[test]
fn the_recovered_line_tells_the_cause_from_the_outcome() {
    use crate::testkit::log_capture::capture;

    let log = Log::default();
    let (mut host, mut factory) = (FakeHost::new(&log), FakeFactory::new(&log));
    let mut recovery = production();

    let (rebuilt, logged) = capture(|| rebuild_once(&mut recovery, &mut host, &mut factory));

    rebuilt.expect("rebuilt").expect("a rebuild was pending");
    let [recovered] = logged.lines("gpu recovered")[..] else {
        panic!("one rebuild: {logged:?}");
    };
    assert_eq!(
        (recovered.field("cause"), recovered.field("outcome")),
        (Some("Detected"), Some("idle"))
    );
}

/// B2 (R6): an old device that something still holds after the install gives up, and no
/// redraw follows.
#[test]
fn a_retained_old_device_gives_up() {
    let log = Log::default();
    let (mut host, mut factory) = (FakeHost::new(&log), FakeFactory::new(&log));
    host.devices_after_install = 2;
    let mut recovery = production();

    let result = rebuild_once(&mut recovery, &mut host, &mut factory);

    assert!(
        matches!(result, Err(RecoveryError::OldDeviceRetained { devices: 2 })),
        "{result:?}"
    );
    assert_eq!(*log.borrow(), every_step()[..5]);
}

/// A rebuilt recovery at `from` (the old device's last point), rebuilt at 1 s after a
/// detected loss under the default policy.
fn rebuilt_at_one_second(limits: RecoveryLimits) -> Recovery {
    let log = Log::default();
    let (mut host, mut factory) = (FakeHost::new(&log), FakeFactory::new(&log));
    let mut recovery = Recovery::new(RecoveryPolicy {
        limits,
        real_loss: RealLoss::Rebuild,
    });
    rebuild_once(&mut recovery, &mut host, &mut factory)
        .expect("rebuilt")
        .expect("a rebuild was pending");
    recovery
}

/// Output `output`'s frame `id`, drawn by the GPU.
fn drawn(id: u64) -> PresentedFrame {
    PresentedFrame {
        id: FrameId(id),
        gpu_work: Some(GpuPoint::new(100 + id)),
    }
}

/// B3 (finding 1.5), on frame ids (m5a-plan 4.10): the first vblank after a rebuild is
/// usually the flip queued before the loss; it does not stop the watchdog, and neither does
/// a frame without GPU work. A flip of a frame of the new device (queued after the rebuild,
/// which the host told of before it) does.
#[test]
fn a_flip_of_a_frame_from_before_the_loss_keeps_the_watchdog() {
    let mut recovery = rebuilt_at_one_second(RecoveryLimits::PRODUCTION);
    assert_eq!(recovery.deadline(), Some(at(11)));

    recovery.flipped(OutputId(1), drawn(50));
    recovery.flipped(
        OutputId(2),
        PresentedFrame {
            id: FrameId(41),
            gpu_work: None,
        },
    );
    assert_eq!(recovery.deadline(), Some(at(11)), "a frame from before");
    assert_eq!(recovery.tick(at(11)), Some(RecoveryStep::GiveUp));

    let mut recovery = rebuilt_at_one_second(RecoveryLimits::PRODUCTION);
    recovery.flipped(OutputId(1), drawn(50));
    recovery.flipped(OutputId(2), drawn(41));
    assert_eq!(
        recovery.deadline(),
        None,
        "a frame of the new device flipped"
    );
    assert_eq!(recovery.tick(at(30)), None);
}

/// C2-01 (ADR-021): the new device has its first flip's time from the end of the rebuild,
/// not from before the quiesce and the new scenes took theirs.
#[test]
fn the_watchdog_counts_from_the_end_of_the_rebuild() {
    let log = Log::default();
    let (mut host, mut factory) = (FakeHost::new(&log), FakeFactory::new(&log));
    host.quiesce_takes = Duration::from_secs(2);
    host.outputs_take = Duration::from_secs(3);
    let clock = Rc::clone(&host.clock);
    let mut recovery = production();

    assert_eq!(
        recovery.lost(LostCause::Detected, clock.now()),
        RecoveryStep::Rebuild
    );
    recovery
        .run_pending(&mut host, &mut factory)
        .expect("rebuilt")
        .expect("a rebuild was pending");

    assert_eq!(clock.now(), at(6), "the rebuild took 5 s");
    assert_eq!(recovery.deadline(), Some(at(16)));
    assert_eq!(recovery.tick(at(15)), None);
    assert_eq!(recovery.tick(at(16)), Some(RecoveryStep::GiveUp));
}

/// B3 (finding 1.6): while no flip can come (the session is paused, every head is off),
/// the watchdog's time starts again.
#[test]
fn the_watchdog_waits_while_no_flip_is_expected() {
    let mut recovery = rebuilt_at_one_second(RecoveryLimits::PRODUCTION);

    recovery.no_flip_expected(at(8));
    assert_eq!(recovery.deadline(), Some(at(18)));
    assert_eq!(recovery.tick(at(12)), None, "paused since 8 s");
    recovery.no_flip_expected(at(15));
    assert_eq!(recovery.tick(at(24)), None, "still paused at 15 s");
    assert_eq!(recovery.tick(at(25)), Some(RecoveryStep::GiveUp));
}

/// B3: a second detection of the same loss (another head's present, the completion poll)
/// while its rebuild is pending is not counted again; a loss after the rebuild is.
#[test]
fn a_detection_while_a_rebuild_is_pending_counts_once() {
    let log = Log::default();
    let (mut host, mut factory) = (FakeHost::new(&log), FakeFactory::new(&log));
    let mut recovery = Recovery::new(RecoveryPolicy {
        limits: RecoveryLimits {
            window: Duration::from_secs(60),
            losses: 2,
            first_flip: Duration::from_secs(10),
        },
        real_loss: RealLoss::Exit,
    });

    assert_eq!(
        recovery.lost(LostCause::Injected, at_ms(1_000)),
        RecoveryStep::Rebuild
    );
    assert!(recovery.blocks_rendering());
    for _ in 0..3 {
        assert_eq!(
            recovery.lost(LostCause::Detected, at_ms(1_004)),
            RecoveryStep::Rebuild,
            "the same loss, seen again"
        );
    }
    host.clock.set(at_ms(1_010));
    let rebuilt = recovery
        .run_pending(&mut host, &mut factory)
        .expect("rebuilt")
        .expect("pending");
    assert_eq!(rebuilt.cause, LostCause::Injected, "the first detection's");
    assert_eq!(log.borrow().len(), every_step().len(), "one rebuild");
    assert!(!recovery.blocks_rendering());

    assert_eq!(
        recovery.lost(LostCause::Detected, at(2)),
        RecoveryStep::GiveUp,
        "the second loss in the window"
    );
}

/// The debug limits ride on `--debug-allow-gpu-lost` (Q4): a 2 s window, 3 losses, 10 s for
/// the first flip; production keeps 60 s, 3 and 10 s.
#[test]
fn the_limits_are_the_planned_ones() {
    assert_eq!(
        RecoveryLimits::PRODUCTION,
        RecoveryLimits {
            window: Duration::from_secs(60),
            losses: 3,
            first_flip: Duration::from_secs(10),
        }
    );
    assert_eq!(
        RecoveryLimits::DEBUG,
        RecoveryLimits {
            window: Duration::from_secs(2),
            losses: 3,
            first_flip: Duration::from_secs(10),
        }
    );
}

/// The lines the e2e tests and tty_report read (z2-rebuild plan 3.2 step 8, C1, C2, C6): the
/// loss as a WARN `gpu lost` with its cause, each rebuild as an INFO `gpu recovered` with
/// `n`, `epoch`, `timeline_from`, `outcome` and `devices` in that order, and the give-ups as
/// ERRORs: `gpu lost too often`, a failed rebuild and a rebuild that flipped nothing.
#[cfg(feature = "testkit")]
#[test]
fn the_recovery_logs_the_lines_the_reports_read() {
    use tracing::Level;

    use crate::testkit::log_capture::capture;

    let log = Log::default();
    let (mut host, mut factory) = (FakeHost::new(&log), FakeFactory::new(&log));
    let mut recovery = production();
    let ((), logged) = capture(|| {
        recovery.lost(LostCause::Injected, at(1));
        recovery
            .run_pending(&mut host, &mut factory)
            .expect("rebuilt");
        recovery.tick(at(20));
    });

    let [lost] = logged.lines("gpu lost")[..] else {
        panic!("one loss: {logged:?}");
    };
    assert_eq!(lost.level, Level::WARN);
    assert_eq!(lost.field("cause"), Some("Injected"));
    let [recovered] = logged.lines("gpu recovered")[..] else {
        panic!("one rebuild: {logged:?}");
    };
    assert_eq!(recovered.level, Level::INFO);
    let fields: Vec<(&str, &str)> = recovered
        .fields
        .iter()
        .map(|(name, value)| (*name, value.as_str()))
        .collect();
    assert_eq!(
        fields,
        [
            ("n", "1"),
            ("epoch", "5"),
            ("timeline_from", "100"),
            ("outcome", "idle"),
            ("devices", "1"),
            ("cause", "Injected"),
            ("submit_failed", "false"),
        ]
    );
    let [gave_up] = logged.lines("gpu recovery gave up")[..] else {
        panic!("the watchdog gave up: {logged:?}");
    };
    assert_eq!(gave_up.level, Level::ERROR);

    let ((), logged) = capture(|| {
        recovery.lost(LostCause::Detected, at(30));
        host.clock.set(at(30));
        recovery
            .run_pending(&mut host, &mut factory)
            .expect("rebuilt");
        recovery.lost(LostCause::Detected, at(31));
    });
    let [too_often] = logged.lines("gpu lost too often")[..] else {
        panic!("the third loss within 60 s gives up: {logged:?}");
    };
    assert_eq!(too_often.level, Level::ERROR);

    let mut recovery = production();
    host.quiesce = None;
    let ((), logged) = capture(|| {
        recovery.lost(LostCause::Detected, at(100));
        host.clock.set(at(100));
        let failed = recovery.run_pending(&mut host, &mut factory);
        assert!(matches!(failed, Err(RecoveryError::Quiesce(_))));
    });
    let [failed] = logged.lines("gpu recovery failed")[..] else {
        panic!("the failed rebuild: {logged:?}");
    };
    assert_eq!(failed.level, Level::ERROR);
    assert!(
        failed
            .field("error")
            .is_some_and(|e| e.contains("did not go idle")),
        "{failed:?}"
    );
}

/// The lines the readers of kokewm.log rely on (`scripts/tty-run.sh`, the e2e's tty_report;
/// ADR-021, m3-plan 7.1 and 7.2), as the production log format writes them: each line's text
/// is that of the shared fixture `tests/fixtures/recovery-log.txt`, the time only by its
/// shape. An injected loss and a reported one that the kernel retired are rebuilt; the third
/// loss within 60 s gives up.
#[cfg(feature = "testkit")]
#[test]
fn the_recovery_writes_the_pinned_lines() {
    use crate::testkit::log_capture::written;

    const PINNED: &str = include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/fixtures/recovery-log.txt"
    ));
    let log = Log::default();
    let (mut host, mut factory) = (FakeHost::new(&log), FakeFactory::new(&log));
    let mut recovery = Recovery::new(RecoveryPolicy {
        limits: RecoveryLimits::PRODUCTION,
        real_loss: RealLoss::Rebuild,
    });

    let ((), text) = written(|| {
        recovery.lost(LostCause::Injected, at(10));
        host.clock.set(at(10));
        recovery
            .run_pending(&mut host, &mut factory)
            .expect("rebuilt");
        host.epoch = DeviceEpoch::new(5);
        host.submitted = GpuPoint::new(240);
        host.quiesce = Some(QuiesceOutcome::LostRetired);
        host.submit_failed = true;
        recovery.lost(LostCause::Detected, at(50));
        host.clock.set(at(50));
        recovery
            .run_pending(&mut host, &mut factory)
            .expect("rebuilt");
        recovery.lost(LostCause::Detected, at(60));
    });

    // A line's time (up to the first space) by its shape: its digits as 0.
    let shape = |line: &str| {
        let (time, rest) = line.split_once(' ').unwrap_or((line, ""));
        (
            time.replace(|c: char| c.is_ascii_digit(), "0"),
            rest.to_owned(),
        )
    };
    assert_eq!(
        text.lines().map(shape).collect::<Vec<_>>(),
        PINNED.lines().map(shape).collect::<Vec<_>>(),
        "written:\n{text}"
    );
}

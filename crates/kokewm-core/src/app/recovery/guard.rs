// SPDX-License-Identifier: GPL-3.0-or-later
//! The two guards that decide when the recovery gives up: too many losses in a window, and
//! a rebuild that does not flip in time. Pure: the caller passes the time.

use std::collections::BTreeMap;
use std::time::Duration;

use koke_time::MonoTime;

use super::RecoveryStep;
use crate::input::OutputId;
use crate::output::{FrameId, PresentedFrame};

/// The guards' thresholds.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) struct RecoveryLimits {
    /// The window the losses are counted in.
    pub(crate) window: Duration,
    /// How many losses within the window end the session instead of rebuilding again.
    pub(crate) losses: u32,
    /// How long a rebuild has to produce its first flip before it is given up.
    pub(crate) first_flip: Duration,
}

impl RecoveryLimits {
    /// A session's limits: 3 losses in 60 s, 10 s for the first flip.
    pub(crate) const PRODUCTION: Self = Self {
        window: Duration::from_secs(60),
        losses: 3,
        first_flip: Duration::from_secs(10),
    };

    /// The limits under `--debug-allow-gpu-lost`: a 2 s window, so that e2e and S7a can
    /// inject losses one after another (m3-plan 3 の 7).
    pub(crate) const DEBUG: Self = Self {
        window: Duration::from_secs(2),
        ..Self::PRODUCTION
    };
}

/// The health of the GPU as the recovery sees it.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum GpuHealth {
    /// Running normally.
    Running,
    /// Lost and not yet rebuilt.
    Lost {
        /// When the loss was recorded.
        at: MonoTime,
    },
    /// Rebuilt; the first flip of a frame of the new device is awaited.
    Rebuilding {
        /// When the watchdog's time started: the rebuild, or the last moment no flip could
        /// come.
        since: MonoTime,
    },
}

/// Decides whether the recovery rebuilds or gives up, from the losses in a window and the
/// time a rebuild takes to flip.
#[derive(Debug)]
pub(crate) struct RecoveryGuard {
    limits: RecoveryLimits,
    /// The losses within the window, oldest first.
    recent: Vec<MonoTime>,
    health: GpuHealth,
    /// While rebuilding: each output's frame queued last before the rebuild. It and the
    /// output's earlier frames are not the new device's.
    queued_before: BTreeMap<OutputId, FrameId>,
}

impl RecoveryGuard {
    /// A guard with `limits` and no loss yet.
    pub(crate) fn new(limits: RecoveryLimits) -> Self {
        Self {
            limits,
            recent: Vec::new(),
            health: GpuHealth::Running,
            queued_before: BTreeMap::new(),
        }
    }

    /// How long a rebuild has to flip its first frame.
    pub(crate) fn first_flip(&self) -> Duration {
        self.limits.first_flip
    }

    /// The health the guard last decided.
    #[cfg_attr(
        not(test),
        allow(dead_code, reason = "the tests follow the health with it")
    )]
    pub(crate) fn health(&self) -> GpuHealth {
        self.health
    }

    /// A device loss was recorded at `now`: rebuild, unless this is the `losses`th loss
    /// within the window, which gives up (exit 1). A loss after a rebuild counts too,
    /// flipped or not.
    pub(crate) fn lost(&mut self, now: MonoTime) -> RecoveryStep {
        self.recent
            .retain(|&at| now.saturating_duration_since(at) < self.limits.window);
        self.recent.push(now);
        self.health = GpuHealth::Lost { at: now };
        if self.recent.len() as u32 >= self.limits.losses {
            RecoveryStep::GiveUp
        } else {
            RecoveryStep::Rebuild
        }
    }

    /// The device was rebuilt at `now`, after each output of `queued_before` queued its
    /// frame there: the watchdog runs until a frame of the new device flips.
    pub(crate) fn rebuilt(
        &mut self,
        now: MonoTime,
        queued_before: impl IntoIterator<Item = (OutputId, FrameId)>,
    ) {
        self.health = GpuHealth::Rebuilding { since: now };
        self.queued_before = queued_before.into_iter().collect();
    }

    /// Output `output`'s `frame` flipped (or, nested, the host took it). Only a frame of the
    /// new device stops the watchdog: one the output queued after the rebuild, drawn by the
    /// GPU (the first frame after a rebuild is composited). The first vblank after a rebuild
    /// is usually the flip queued before the loss, and a frame without GPU work proves
    /// nothing of the new device.
    pub(crate) fn flipped(&mut self, output: OutputId, frame: PresentedFrame) {
        let after = self
            .queued_before
            .get(&output)
            .is_none_or(|&before| frame.id > before);
        if matches!(self.health, GpuHealth::Rebuilding { .. }) && after && frame.gpu_work.is_some()
        {
            self.health = GpuHealth::Running;
            self.queued_before.clear();
        }
    }

    /// No flip can come at `now` (the session is paused, or every head is off): the
    /// watchdog's time starts again from `now`.
    pub(crate) fn no_flip_expected(&mut self, now: MonoTime) {
        if let GpuHealth::Rebuilding { since } = &mut self.health {
            *since = now;
        }
    }

    /// When the watchdog gives up unless a frame of the new device flips; `None` unless a
    /// rebuild awaits its first flip.
    pub(crate) fn deadline(&self) -> Option<MonoTime> {
        match self.health {
            GpuHealth::Rebuilding { since } => since.checked_add(self.limits.first_flip),
            GpuHealth::Running | GpuHealth::Lost { .. } => None,
        }
    }

    /// The watchdog: `Some(GiveUp)` once a rebuild has gone `first_flip` without a flip of
    /// the new device, so the caller ends the session instead of leaving a black screen;
    /// `None` otherwise.
    pub(crate) fn tick(&mut self, now: MonoTime) -> Option<RecoveryStep> {
        self.deadline()
            .filter(|&deadline| now >= deadline)
            .map(|_| RecoveryStep::GiveUp)
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use koke_resource::retire::GpuPoint;
    use koke_time::MonoTime;

    use super::{GpuHealth, RecoveryGuard, RecoveryLimits, RecoveryStep};
    use crate::input::OutputId;
    use crate::output::{FrameId, PresentedFrame};

    /// A point `secs` seconds after the origin.
    fn at(secs: u64) -> MonoTime {
        MonoTime::from_since_origin(Duration::from_secs(secs))
    }

    const OUTPUT: OutputId = OutputId(1);
    /// The output's frames queued before the rebuild: up to 7.
    const BEFORE: [(OutputId, FrameId); 1] = [(OUTPUT, FrameId(7))];

    /// The output's frame `id`, drawn by the GPU.
    fn drawn(id: u64) -> PresentedFrame {
        PresentedFrame {
            id: FrameId(id),
            gpu_work: Some(GpuPoint::new(100 + id)),
        }
    }

    /// The output's frame `id` queued after the rebuild, drawn by the new device.
    const AFTER: PresentedFrame = PresentedFrame {
        id: FrameId(8),
        gpu_work: Some(GpuPoint::new(108)),
    };

    fn production() -> RecoveryGuard {
        RecoveryGuard::new(RecoveryLimits::PRODUCTION)
    }

    #[test]
    fn a_first_loss_rebuilds() {
        let mut guard = production();
        assert_eq!(guard.health(), GpuHealth::Running);
        assert_eq!(guard.lost(at(1)), RecoveryStep::Rebuild);
        assert_eq!(guard.health(), GpuHealth::Lost { at: at(1) });
        guard.rebuilt(at(2), BEFORE);
        assert_eq!(guard.health(), GpuHealth::Rebuilding { since: at(2) });
    }

    #[test]
    fn the_third_loss_in_the_window_gives_up() {
        let mut guard = production();
        assert_eq!(guard.lost(at(1)), RecoveryStep::Rebuild);
        guard.rebuilt(at(1), BEFORE);
        guard.flipped(OUTPUT, AFTER);
        assert_eq!(guard.lost(at(20)), RecoveryStep::Rebuild);
        guard.rebuilt(at(20), BEFORE);
        guard.flipped(OUTPUT, AFTER);
        // The third loss within 60 s of the first is fatal.
        assert_eq!(guard.lost(at(50)), RecoveryStep::GiveUp);
        assert_eq!(guard.health(), GpuHealth::Lost { at: at(50) });
    }

    #[test]
    fn losses_that_age_out_of_the_window_do_not_count() {
        let mut guard = production();
        assert_eq!(guard.lost(at(1)), RecoveryStep::Rebuild);
        assert_eq!(guard.lost(at(30)), RecoveryStep::Rebuild);
        // 62 s after the first loss and 33 s after the second: only the second is still in
        // the window, so this is the second loss in the window, not the third.
        assert_eq!(guard.lost(at(63)), RecoveryStep::Rebuild);
        // The one at 30 s has now aged out too (more than 60 s before 93 s): still a rebuild.
        assert_eq!(guard.lost(at(93)), RecoveryStep::Rebuild);
    }

    #[test]
    fn three_losses_during_rebuilds_without_a_flip_still_give_up() {
        let mut guard = production();
        // A loss while a rebuild awaits its flip counts toward the window.
        assert_eq!(guard.lost(at(1)), RecoveryStep::Rebuild);
        guard.rebuilt(at(1), BEFORE);
        assert_eq!(guard.lost(at(2)), RecoveryStep::Rebuild);
        guard.rebuilt(at(2), BEFORE);
        assert_eq!(guard.lost(at(3)), RecoveryStep::GiveUp);
    }

    #[test]
    fn a_rebuild_without_a_flip_in_ten_seconds_gives_up() {
        let mut guard = production();
        assert_eq!(guard.lost(at(1)), RecoveryStep::Rebuild);
        assert_eq!(guard.tick(at(30)), None, "not rebuilt yet");
        guard.rebuilt(at(1), BEFORE);
        assert_eq!(guard.deadline(), Some(at(11)));
        assert_eq!(guard.tick(at(5)), None, "within the 10 s window");
        assert_eq!(
            guard.tick(at(10)),
            None,
            "just under 10 s after the rebuild"
        );
        assert_eq!(
            guard.tick(at(11)),
            Some(RecoveryStep::GiveUp),
            "10 s passed without a flip"
        );
    }

    #[test]
    fn a_flip_of_the_new_device_stops_the_watchdog() {
        let mut guard = production();
        assert_eq!(guard.lost(at(1)), RecoveryStep::Rebuild);
        guard.rebuilt(at(1), BEFORE);
        guard.flipped(OUTPUT, drawn(7));
        assert!(
            matches!(guard.health(), GpuHealth::Rebuilding { .. }),
            "a frame queued before the rebuild"
        );
        guard.flipped(OUTPUT, AFTER);
        assert_eq!(guard.health(), GpuHealth::Running);
        assert_eq!(guard.deadline(), None);
        assert_eq!(guard.tick(at(100)), None, "no rebuild is in progress");
    }

    /// P0 (m5a-plan 4.10): the watch is on frame ids. A frame queued after the rebuild
    /// without GPU work keeps it (it proves nothing of the new device); an output that had
    /// queued nothing before the rebuild stops it with its first frame the GPU drew.
    #[test]
    fn only_a_frame_queued_after_the_rebuild_and_drawn_by_the_gpu_stops_the_watchdog() {
        let mut guard = production();
        assert_eq!(guard.lost(at(1)), RecoveryStep::Rebuild);
        guard.rebuilt(at(1), BEFORE);

        guard.flipped(OUTPUT, drawn(3));
        guard.flipped(
            OUTPUT,
            PresentedFrame {
                id: FrameId(9),
                gpu_work: None,
            },
        );
        assert!(matches!(guard.health(), GpuHealth::Rebuilding { .. }));
        guard.flipped(OUTPUT, drawn(10));
        assert_eq!(guard.health(), GpuHealth::Running);

        assert_eq!(guard.lost(at(2)), RecoveryStep::Rebuild);
        guard.rebuilt(at(2), BEFORE);
        let other = OutputId(2);
        guard.flipped(other, drawn(1));
        assert_eq!(
            guard.health(),
            GpuHealth::Running,
            "an output with no frame before the rebuild"
        );
    }

    /// The frames queued before a rebuild are the ones before that rebuild only.
    #[test]
    fn a_second_rebuild_forgets_the_frames_queued_before_the_first() {
        let mut guard = production();
        assert_eq!(guard.lost(at(1)), RecoveryStep::Rebuild);
        guard.rebuilt(at(1), BEFORE);
        assert_eq!(guard.lost(at(2)), RecoveryStep::Rebuild);
        guard.rebuilt(at(2), [(OUTPUT, FrameId(20))]);

        guard.flipped(OUTPUT, drawn(15));
        assert!(matches!(guard.health(), GpuHealth::Rebuilding { .. }));
        guard.flipped(OUTPUT, drawn(21));
        assert_eq!(guard.health(), GpuHealth::Running);
    }

    #[test]
    fn no_flip_expected_restarts_only_a_running_watchdog() {
        let mut guard = production();
        guard.no_flip_expected(at(3));
        assert_eq!(guard.health(), GpuHealth::Running);
        assert_eq!(guard.lost(at(4)), RecoveryStep::Rebuild);
        guard.rebuilt(at(4), BEFORE);
        guard.no_flip_expected(at(9));
        assert_eq!(guard.deadline(), Some(at(19)));
    }

    #[test]
    fn the_watchdog_is_a_no_op_while_running() {
        let mut guard = production();
        assert_eq!(guard.tick(at(1)), None);
        assert_eq!(guard.tick(at(1_000)), None);
    }

    /// The shorter limits reach the give-up paths without waiting a minute (m3-plan 3 の 7).
    #[test]
    fn shorter_limits_reach_give_up_sooner() {
        let mut guard = RecoveryGuard::new(RecoveryLimits {
            window: Duration::from_millis(300),
            losses: 2,
            first_flip: Duration::from_millis(50),
        });
        let then = |ms: u64| MonoTime::from_since_origin(Duration::from_millis(ms));
        assert_eq!(guard.lost(then(0)), RecoveryStep::Rebuild);
        guard.rebuilt(then(0), BEFORE);
        assert_eq!(
            guard.tick(then(60)),
            Some(RecoveryStep::GiveUp),
            "50 ms first-flip window passed"
        );
        guard.flipped(OUTPUT, AFTER);
        // A second loss within 300 ms of the first is the second in the window: give up.
        assert_eq!(guard.lost(then(100)), RecoveryStep::GiveUp);
    }
}

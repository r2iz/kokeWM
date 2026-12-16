// SPDX-License-Identifier: GPL-3.0-or-later
//! What a quiesce of a lost device proves about its submissions (ADR-021).

use std::cell::Cell;
use std::time::Duration;

use ash::vk;
use koke_resource::retire::GpuPoint;

use crate::sync::RenderFence;

/// What [`GpuDevice::discard_deferred`](crate::GpuDevice::discard_deferred) could prove about
/// the lost device's submissions.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum QuiesceOutcome {
    /// `vkDeviceWaitIdle` returned: every submission completed. The outcome of an injected
    /// loss, where the driver is fine.
    Idle,
    /// The driver reported the loss, and the latest submission's sync_file signalled (or
    /// the device submitted nothing): the kernel has finished or cancelled every
    /// submission, since the fences of one queue signal in order. A `vkQueueSubmit2` that
    /// returned `VK_ERROR_DEVICE_LOST` is assumed to have queued nothing (ADR-021 decision
    /// 11; Mesa's side is not verified): it got no point, so the submission before it is
    /// the latest ([`GpuDevice::submit_failed`](crate::GpuDevice::submit_failed) records it).
    LostRetired,
    /// The driver reported the loss, and the latest submission's sync_file did not signal
    /// within the wait, or there is none (its export failed): a submission may still use
    /// the buffers it touched.
    LostUnproven,
}

/// The outcome after the driver reported the loss: waits up to `retire_wait` for `latest`,
/// the device's latest fence, if it is the fence of the submission at `last_submitted`.
/// A device whose timeline never left `timeline_from` submitted nothing, so nothing is left
/// to prove.
pub(super) fn after_driver_loss(
    latest: Option<&RenderFence>,
    last_submitted: GpuPoint,
    timeline_from: GpuPoint,
    retire_wait: Duration,
) -> QuiesceOutcome {
    match latest.filter(|f| f.point() == last_submitted) {
        Some(fence) => match fence.wait_blocking(retire_wait) {
            Ok(true) => QuiesceOutcome::LostRetired,
            Ok(false) => QuiesceOutcome::LostUnproven,
            Err(e) => {
                tracing::warn!("cannot wait for the lost device's latest fence: {e}");
                QuiesceOutcome::LostUnproven
            }
        },
        None if last_submitted == timeline_from => QuiesceOutcome::LostRetired,
        None => QuiesceOutcome::LostUnproven,
    }
}

/// Whether a `vkQueueSubmit2` of the device returned `VK_ERROR_DEVICE_LOST`
/// ([`GpuDevice::submit_failed`](crate::GpuDevice::submit_failed)).
#[derive(Debug, Default)]
pub(super) struct FailedSubmit(Cell<bool>);

impl FailedSubmit {
    /// Notes a `vkQueueSubmit2` that returned `result`.
    pub(super) fn note(&self, result: vk::Result) {
        if result == vk::Result::ERROR_DEVICE_LOST {
            self.0.set(true);
        }
    }

    /// True once a `vkQueueSubmit2` returned `VK_ERROR_DEVICE_LOST`.
    pub(super) fn seen(&self) -> bool {
        self.0.get()
    }
}

#[cfg(test)]
mod tests {
    use std::io::Write;
    use std::os::fd::OwnedFd;
    use std::time::Duration;

    use ash::vk;
    use koke_resource::census::Census;
    use koke_resource::retire::GpuPoint;

    use super::{FailedSubmit, QuiesceOutcome, after_driver_loss};
    use crate::device::DeviceId;
    use crate::sync::{RenderFence, SyncFile};

    const WAIT: Duration = Duration::from_millis(20);

    /// A fence over a pipe, pending until written to.
    fn fence(point: u64, census: &Census) -> (RenderFence, std::io::PipeWriter) {
        let (reader, writer) = std::io::pipe().expect("a pipe");
        let file = SyncFile::from_fd(OwnedFd::from(reader));
        (
            RenderFence::new(DeviceId::unique(), GpuPoint::new(point), Some(file), census),
            writer,
        )
    }

    fn outcome(latest: Option<&RenderFence>, last_submitted: u64) -> QuiesceOutcome {
        after_driver_loss(
            latest,
            GpuPoint::new(last_submitted),
            GpuPoint::new(2),
            WAIT,
        )
    }

    #[test]
    fn a_signalled_latest_fence_proves_the_retirement() {
        let census = Census::default();
        let (latest, mut writer) = fence(5, &census);
        writer.write_all(b"x").expect("write to the pipe");
        assert_eq!(outcome(Some(&latest), 5), QuiesceOutcome::LostRetired);
        let exported_as_signalled =
            RenderFence::new(DeviceId::unique(), GpuPoint::new(5), None, &census);
        assert_eq!(
            outcome(Some(&exported_as_signalled), 5),
            QuiesceOutcome::LostRetired
        );
    }

    #[test]
    fn a_latest_fence_that_does_not_signal_in_time_proves_nothing() {
        let census = Census::default();
        let (latest, _writer) = fence(5, &census);
        assert_eq!(outcome(Some(&latest), 5), QuiesceOutcome::LostUnproven);
    }

    /// After a failed export the latest fence is an older submission's; its signal says
    /// nothing about the last one.
    #[test]
    fn a_fence_of_an_older_submission_proves_nothing() {
        let census = Census::default();
        let (older, mut writer) = fence(4, &census);
        writer.write_all(b"x").expect("write to the pipe");
        assert_eq!(outcome(Some(&older), 5), QuiesceOutcome::LostUnproven);
        assert_eq!(outcome(None, 5), QuiesceOutcome::LostUnproven);
    }

    #[test]
    fn a_device_that_submitted_nothing_has_nothing_to_prove() {
        assert_eq!(outcome(None, 2), QuiesceOutcome::LostRetired);
    }

    /// ADR-021 decision 11 assumes that a `vkQueueSubmit2` that returned
    /// `VK_ERROR_DEVICE_LOST` queued nothing. Such a submission returns before it is counted
    /// (`Submission::submit` in `submit.rs`: the `?` of `queue_submit2` comes before
    /// `DeviceShared::submitted` and `set_latest_fence`; checked by reading, no test pins that
    /// order), so the device is judged by the one before it. This restates the quiesce's
    /// inputs after such a submission (the calls of
    /// `a_signalled_latest_fence_proves_the_retirement` and
    /// `a_device_that_submitted_nothing_has_nothing_to_prove`): after a signalled fence at 5,
    /// a failed submission at 6 leaves the end proven; a failed first submission leaves a
    /// device that submitted nothing.
    #[test]
    fn a_submission_the_driver_failed_leaves_the_one_before_it_to_prove() {
        let census = Census::default();
        let (latest, mut writer) = fence(5, &census);
        writer.write_all(b"x").expect("write to the pipe");
        assert_eq!(outcome(Some(&latest), 5), QuiesceOutcome::LostRetired);
        assert_eq!(
            outcome(None, 2),
            QuiesceOutcome::LostRetired,
            "a failed first submission"
        );
    }

    #[test]
    fn a_submission_the_driver_failed_with_the_loss_is_recorded() {
        let record = FailedSubmit::default();
        assert!(!record.seen(), "nothing failed yet");
        record.note(vk::Result::ERROR_OUT_OF_DEVICE_MEMORY);
        assert!(!record.seen(), "a failure that is not the loss");
        record.note(vk::Result::ERROR_DEVICE_LOST);
        assert!(
            record.seen(),
            "the driver failed a submission with the loss"
        );
    }
}

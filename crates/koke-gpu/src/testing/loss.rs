// SPDX-License-Identifier: GPL-3.0-or-later
//! Device-loss injection for the tests of the recovery (ADR-021): a loss on the real
//! detection path (a refused submission), and the driver-reported outcomes of a quiesce,
//! which no test can otherwise reach short of a real GPU hang (S7).

use crate::device::GpuDevice;
pub use crate::device::{LossStage, SimulatedIdleWait};
use crate::sync::{RenderFence, SyncFile};

/// The `n`-th submission of `device` from now (1: the next) is refused as a failed
/// `vkQueueSubmit2` with `VK_ERROR_DEVICE_LOST` would be: [`Submission::submit`] marks the
/// device lost and returns [`SubmitError::DeviceLost`]. The refused submission hands out no
/// point and no fence. The driver is fine, so the quiesce of the loss is
/// [`QuiesceOutcome::Idle`]. It is refused before `vkQueueSubmit2`, so
/// [`GpuDevice::submit_failed`] stays false.
///
/// [`Submission::submit`]: crate::Submission::submit
/// [`SubmitError::DeviceLost`]: crate::SubmitError::DeviceLost
/// [`QuiesceOutcome::Idle`]: crate::QuiesceOutcome::Idle
///
/// # Panics
/// If `n` is 0.
pub fn inject_loss_at_submission(device: &GpuDevice, n: u64) {
    device.0.injection.lose_at_submission(n);
}

/// The next time `device` reaches `stage`, it is marked lost there, as a hang elsewhere would
/// lose it at that moment, and the Vulkan call that would come next reports the loss
/// ([`LossStage`] says what each stage then does). The driver is fine, so the quiesce of the
/// loss is [`QuiesceOutcome::Idle`](crate::QuiesceOutcome::Idle).
pub fn inject_loss_at(device: &GpuDevice, stage: LossStage) {
    device.0.injection.lose_at(stage);
}

/// Whether a loss armed on `device` by [`inject_loss_at_submission`] or [`inject_loss_at`]
/// has not fired yet (a test confirms that its injection, not another loss, lost the device).
pub fn loss_armed(device: &GpuDevice) -> bool {
    device.0.injection.armed()
}

/// The next [`GpuDevice::discard_deferred`] of `device` really waits for the device to go
/// idle, then acts as if `vkDeviceWaitIdle` had returned `result`.
pub fn simulate_idle_wait(device: &GpuDevice, result: SimulatedIdleWait) {
    device.0.injection.simulate_idle_wait(result);
}

/// The next dmabuf import of `device` finds the host out of memory as it asks the driver
/// which memory types the dmabuf may be imported to (`vkGetMemoryFdPropertiesKHR` returns
/// `VK_ERROR_OUT_OF_HOST_MEMORY`), once.
pub fn fail_dmabuf_memory_query(device: &GpuDevice) {
    device
        .0
        .injection
        .fail_fd_properties(ash::vk::Result::ERROR_OUT_OF_HOST_MEMORY);
}

/// Makes `fence` the sync_file of `device`'s latest submission, such as a pipe that never
/// gets ready, which stands for a submission the kernel never finishes. Counted in the
/// device's census (`fd.sync_file`) while the device keeps it.
pub fn replace_latest_fence(device: &GpuDevice, fence: SyncFile) {
    device.0.set_latest_fence(&RenderFence::new(
        device.id(),
        device.last_submitted(),
        Some(fence),
        device.census(),
    ));
}

#[cfg(all(test, feature = "gpu-tests"))]
mod gpu_tests {
    use std::num::NonZeroU32;

    use koke_resource::retire::GpuPoint;

    use super::{inject_loss_at_submission, loss_armed};
    use crate::device::{DeviceEpoch, DeviceOptions, GpuDevice, QuiesceOutcome, Validation};
    use crate::error::{GpuError, SubmitError};
    use crate::testing::{FENCE_WAIT, GpuTestEnv};

    /// A4: the injection refuses the n-th submission from now and marks the device lost;
    /// the submissions before it, and the other devices, are not touched.
    #[test]
    fn an_injected_loss_fails_the_chosen_submission_only() {
        let env = GpuTestEnv::new("an_injected_loss_fails_the_chosen_submission_only");
        let device = GpuDevice::open(DeviceOptions {
            node: env.device().info().render_node,
            census: env.census().clone(),
            validation: Validation::CoreAndSync,
            max_in_flight: NonZeroU32::new(4).expect("4 is not zero"),
            epoch: DeviceEpoch::FIRST,
            timeline_from: GpuPoint::ZERO,
        })
        .expect("a device to lose");
        let diagnostics = device.diagnostics();
        let submit = || device.begin_submission().expect("a slot").submit();

        assert!(!loss_armed(&device));
        inject_loss_at_submission(&device, 3);
        let first = submit().expect("the first submission");
        let second = submit().expect("the second submission");
        assert!(device.completed().is_ok(), "not lost before the chosen one");
        assert!(loss_armed(&device));
        let last = device.last_submitted();
        let third = submit();
        assert!(matches!(third, Err(SubmitError::DeviceLost)), "{third:?}");
        assert!(!loss_armed(&device), "used up");
        assert_eq!(
            device.last_submitted(),
            last,
            "the refused one has no point"
        );
        assert!(matches!(device.completed(), Err(GpuError::DeviceLost)));
        assert!(matches!(
            device.begin_submission(),
            Err(GpuError::DeviceLost)
        ));

        env.device()
            .begin_submission()
            .expect("a slot of another device")
            .submit()
            .expect("another device still submits");
        let outcome = device.discard_deferred(FENCE_WAIT);
        assert!(matches!(outcome, Ok(QuiesceOutcome::Idle)), "{outcome:?}");
        assert!(first.is_signaled() && second.is_signaled());
        drop((first, second));
        assert!(device.destroy().is_ok(), "the test holds the only handle");
        assert_eq!(diagnostics.error_count(), 0, "{:?}", diagnostics.messages());
        env.finish();
    }
}

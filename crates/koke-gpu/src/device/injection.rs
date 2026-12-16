// SPDX-License-Identifier: GPL-3.0-or-later
//! Injected device losses (feature `testing`): what the hooks of `crate::testing` arm, and
//! what the device consults at a submission and at a quiesce (ADR-021); and a failed query of
//! a dmabuf's memory types (CXM4-2), which a dmabuf import consults.

use std::cell::Cell;

use ash::vk;

/// What the next [`GpuDevice::discard_deferred`](crate::GpuDevice::discard_deferred) acts as
/// if `vkDeviceWaitIdle` had returned, after really waiting for idle.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum SimulatedIdleWait {
    /// `VK_ERROR_DEVICE_LOST`: the driver reported the loss.
    DeviceLost,
    /// Another error (`VK_ERROR_OUT_OF_HOST_MEMORY`).
    OtherError,
}

impl SimulatedIdleWait {
    fn result(self) -> vk::Result {
        match self {
            Self::DeviceLost => vk::Result::ERROR_DEVICE_LOST,
            Self::OtherError => vk::Result::ERROR_OUT_OF_HOST_MEMORY,
        }
    }
}

/// A stage of a device's work where a test injects a loss (m5b-plan 4.10's failure stages):
/// the device is marked lost there, as if a hang elsewhere had lost it at that moment, and
/// the Vulkan call that would come next reports it.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum LossStage {
    /// A dmabuf import, after its memory is imported and bound: the import fails with the
    /// loss and destroys what it created.
    ImportMemory,
    /// A multi-planar (YCbCr) dmabuf import, after the view of color plane `n` is created:
    /// the import fails with the loss, unless `n` is its last plane, whose import is then
    /// complete and belongs to the lost device.
    ImportPlaneView(u32),
    /// A submission's wait for a dmabuf's implicit fences, after they are exported and before
    /// the submission is queued: the submission is refused with the loss.
    FenceWait,
    /// A submission's attach of its completion fence to the dmabufs it used, after it is
    /// queued: the submission and its fence stand, and the device reports the loss after it.
    FenceAttach,
}

/// The injections armed on one device.
#[derive(Debug, Default)]
pub(crate) struct LossInjection {
    /// The submissions still to queue before the refused one (1: the next is refused).
    submissions_left: Cell<Option<u64>>,
    idle_wait: Cell<Option<SimulatedIdleWait>>,
    stage: Cell<Option<LossStage>>,
    fd_properties: Cell<Option<vk::Result>>,
}

impl LossInjection {
    /// Arms the refusal of the `n`-th submission from now (1: the next).
    ///
    /// # Panics
    /// If `n` is 0.
    pub(crate) fn lose_at_submission(&self, n: u64) {
        assert!(n > 0, "the first submission from now is 1");
        self.submissions_left.set(Some(n));
    }

    /// Counts a submission about to be queued; true if the injection refuses it. The
    /// injection fires once.
    pub(crate) fn refuses_submission(&self) -> bool {
        match self.submissions_left.get() {
            Some(1) => {
                self.submissions_left.set(None);
                true
            }
            Some(n) => {
                self.submissions_left.set(Some(n - 1));
                false
            }
            None => false,
        }
    }

    /// Arms a loss at the next time the device reaches `stage`.
    pub(crate) fn lose_at(&self, stage: LossStage) {
        self.stage.set(Some(stage));
    }

    /// True if the device reaches `stage`, at which a loss is armed: the injection fires
    /// once.
    pub(crate) fn loses_at(&self, stage: LossStage) -> bool {
        let armed = self.stage.get() == Some(stage);
        if armed {
            self.stage.set(None);
        }
        armed
    }

    /// Whether a loss is armed that has not fired yet: a submission's refusal or a stage's
    /// loss (a simulated idle wait is no loss of its own).
    pub(crate) fn armed(&self) -> bool {
        self.submissions_left.get().is_some() || self.stage.get().is_some()
    }

    /// The next `vkGetMemoryFdPropertiesKHR` of a dmabuf import returns `result`.
    pub(crate) fn fail_fd_properties(&self, result: vk::Result) {
        self.fd_properties.set(Some(result));
    }

    /// The result armed for this `vkGetMemoryFdPropertiesKHR`, once.
    pub(crate) fn fd_properties_failure(&self) -> Option<vk::Result> {
        self.fd_properties.take()
    }

    pub(crate) fn simulate_idle_wait(&self, result: SimulatedIdleWait) {
        self.idle_wait.set(Some(result));
    }

    /// The result of an idle wait that returned `waited`: the armed simulation, once, if the
    /// wait succeeded.
    pub(crate) fn idle_wait(&self, waited: Result<(), vk::Result>) -> Result<(), vk::Result> {
        match (waited, self.idle_wait.take()) {
            (Ok(()), Some(simulated)) => Err(simulated.result()),
            (waited, _) => waited,
        }
    }
}

#[cfg(test)]
mod tests {
    use ash::vk;

    use super::{LossInjection, LossStage, SimulatedIdleWait};

    #[test]
    fn the_chosen_submission_is_refused_once() {
        let injection = LossInjection::default();
        assert!(!injection.refuses_submission(), "nothing armed");
        injection.lose_at_submission(3);
        let refused: Vec<(bool, bool)> = (0..5)
            .map(|_| (injection.refuses_submission(), injection.armed()))
            .collect();
        assert_eq!(
            refused,
            [
                (false, true),
                (false, true),
                (true, false),
                (false, false),
                (false, false)
            ],
            "armed until it fired"
        );
    }

    #[test]
    fn a_loss_at_a_stage_fires_once_there() {
        let injection = LossInjection::default();
        assert!(!injection.loses_at(LossStage::FenceWait), "nothing armed");
        assert!(!injection.armed());
        injection.lose_at(LossStage::ImportPlaneView(1));
        assert!(!injection.loses_at(LossStage::ImportPlaneView(0)));
        assert!(!injection.loses_at(LossStage::ImportMemory));
        assert!(injection.armed(), "another stage leaves it armed");
        assert!(injection.loses_at(LossStage::ImportPlaneView(1)));
        assert!(!injection.armed(), "fired");
        assert!(!injection.loses_at(LossStage::ImportPlaneView(1)), "once");
    }

    #[test]
    #[should_panic(expected = "the first submission from now is 1")]
    fn the_zeroth_submission_is_no_choice() {
        LossInjection::default().lose_at_submission(0);
    }

    #[test]
    fn a_simulated_idle_wait_replaces_one_successful_wait() {
        let injection = LossInjection::default();
        assert_eq!(injection.idle_wait(Ok(())), Ok(()));
        injection.simulate_idle_wait(SimulatedIdleWait::DeviceLost);
        assert!(!injection.armed(), "no loss of its own");
        assert_eq!(
            injection.idle_wait(Ok(())),
            Err(vk::Result::ERROR_DEVICE_LOST)
        );
        assert_eq!(injection.idle_wait(Ok(())), Ok(()), "used once");
        injection.simulate_idle_wait(SimulatedIdleWait::OtherError);
        assert_eq!(
            injection.idle_wait(Err(vk::Result::ERROR_DEVICE_LOST)),
            Err(vk::Result::ERROR_DEVICE_LOST),
            "a real failure is kept"
        );
        assert_eq!(
            injection.idle_wait(Ok(())),
            Ok(()),
            "and consumed the simulation"
        );
    }
}

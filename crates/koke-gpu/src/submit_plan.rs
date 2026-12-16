// SPDX-License-Identifier: GPL-3.0-or-later
//! Describes one submission: the semaphore stages, and the resource state that is written
//! only when the submission succeeds. Pure; tested without a GPU.

use std::cell::Cell;
use std::rc::Rc;

use ash::vk;
use koke_resource::retire::GpuPoint;

use crate::barrier::ImageUse;
use crate::error::ContractError;

/// A pipeline stage mask of a semaphore wait or signal.
pub(crate) type Stage = vk::PipelineStageFlags2;

/// The state of one resource that submissions change: the use its image was left in by
/// the last successful submission (`None`: undefined or owned by a foreign queue), and the
/// point of that submission. Only [`SubmitDesc::succeeded`] writes it.
#[derive(Debug, Default)]
pub(crate) struct ResourceState {
    usage: Cell<Option<ImageUse>>,
    last_use: Cell<GpuPoint>,
}

impl ResourceState {
    /// The use of the image after the last successful submission.
    pub(crate) fn usage(&self) -> Option<ImageUse> {
        self.usage.get()
    }

    /// The point of the last successful submission that used the resource.
    pub(crate) fn last_use(&self) -> GpuPoint {
        self.last_use.get()
    }
}

/// Resource state changes collected while recording: (resource, new use) and the resources
/// used. Written to the resources after a successful submit only; dropped on failure and
/// when the submission is dropped.
#[derive(Debug, Default)]
pub(crate) struct PendingState {
    entries: Vec<Pending>,
}

#[derive(Debug)]
struct Pending {
    state: Rc<ResourceState>,
    usage: Option<Option<ImageUse>>,
}

impl PendingState {
    /// Records that the submission uses the resource.
    pub(crate) fn touch(&mut self, state: &Rc<ResourceState>) {
        self.entry(state);
    }

    /// Records that the submission leaves the image in `usage`.
    pub(crate) fn set_usage(&mut self, state: &Rc<ResourceState>, usage: Option<ImageUse>) {
        self.entry(state).usage = Some(usage);
    }

    /// The use of the image at this point of the recording.
    pub(crate) fn usage(&self, state: &Rc<ResourceState>) -> Option<ImageUse> {
        self.entries
            .iter()
            .find(|e| Rc::ptr_eq(&e.state, state))
            .and_then(|e| e.usage)
            .unwrap_or_else(|| state.usage())
    }

    fn entry(&mut self, state: &Rc<ResourceState>) -> &mut Pending {
        let index = match self
            .entries
            .iter()
            .position(|e| Rc::ptr_eq(&e.state, state))
        {
            Some(index) => index,
            None => {
                self.entries.push(Pending {
                    state: Rc::clone(state),
                    usage: None,
                });
                self.entries.len() - 1
            }
        };
        &mut self.entries[index]
    }
}

/// A step of a recording that the order of passes and uploads constrains.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum Step {
    /// A render pass marked before uploads (a snapshot of textures that the submission's
    /// uploads then overwrite).
    PassBeforeUploads,
    /// An upload.
    Upload,
    /// Any other render pass.
    Pass,
}

/// How far a recording is in the order of its steps (ADR-014 addendum M4, 4): the passes
/// marked before uploads, then the uploads, then the other passes. The barriers between
/// the steps come from the tracked image uses; the order lets koke-gpu refuse a pass that
/// would read a texture before an upload of the same submission without being marked.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub(crate) enum RecordOrder {
    /// Only passes marked before uploads, if anything, were recorded.
    #[default]
    BeforeUploads,
    /// An upload was recorded, and no unmarked pass.
    Uploads,
    /// An unmarked pass was recorded.
    Passes,
}

impl RecordOrder {
    /// Checks that `step` may be recorded now: [`ContractError::PassOrder`] for a pass
    /// marked before uploads after an upload or an unmarked pass, and
    /// [`ContractError::UploadAfterPass`] for an upload after an unmarked pass.
    pub(crate) fn admits(self, step: Step) -> Result<(), ContractError> {
        match (self, step) {
            (RecordOrder::Uploads | RecordOrder::Passes, Step::PassBeforeUploads) => {
                Err(ContractError::PassOrder)
            }
            (RecordOrder::Passes, Step::Upload) => Err(ContractError::UploadAfterPass),
            _ => Ok(()),
        }
    }

    /// The order after `step` was recorded.
    pub(crate) fn after(self, step: Step) -> Self {
        match (self, step) {
            (_, Step::Pass) | (RecordOrder::Passes, _) => RecordOrder::Passes,
            (_, Step::Upload) => RecordOrder::Uploads,
            (order, Step::PassBeforeUploads) => order,
        }
    }
}

/// The latest point of the device's own timeline that a submission waits for: the pending
/// last uses of the foreign images it acquires. An acquire from the foreign queue family has
/// no source scope, and a sampled image carries only a read fence, which a later reader does
/// not wait for; so nothing else orders the acquire after the previous submission's reads
/// and release.
#[derive(Debug, Default)]
pub(crate) struct OwnWait(Option<GpuPoint>);

impl OwnWait {
    /// Waits for `last_use` unless `completed` has reached it.
    pub(crate) fn after(&mut self, last_use: GpuPoint, completed: GpuPoint) {
        if last_use > completed {
            self.0 = Some(self.0.map_or(last_use, |p| p.max(last_use)));
        }
    }

    /// The point to wait for, if any.
    pub(crate) fn point(&self) -> Option<GpuPoint> {
        self.0
    }
}

/// The description of one submission.
#[derive(Debug)]
pub(crate) struct SubmitDesc {
    /// The stages of the binary semaphore waits.
    pub(crate) wait_stages: Vec<Stage>,
    /// The wait on the device's own timeline, and its stage.
    pub(crate) own_wait: Option<(GpuPoint, Stage)>,
    /// The timeline signal and the signal of the exportable binary semaphore.
    pub(crate) signal_stages: Vec<Stage>,
    pub(crate) point: GpuPoint,
    pub(crate) on_success: PendingState,
}

impl SubmitDesc {
    /// Writes the pending state to the resources. Call it only after the queue accepted the
    /// submission; on failure, drop the description instead.
    pub(crate) fn succeeded(self) {
        for entry in self.on_success.entries {
            if let Some(usage) = entry.usage {
                entry.state.usage.set(usage);
            }
            entry.state.last_use.set(self.point);
        }
    }
}

/// Describes a submission with `waits` binary semaphore waits and the wait on its own
/// timeline that signals `point`. Every wait and signal stage is ALL_COMMANDS: acquires from
/// and releases to the foreign queue family happen at no defined stage, so only
/// ALL_COMMANDS orders them against the semaphores.
pub(crate) fn describe(
    waits: usize,
    own_wait: &OwnWait,
    point: GpuPoint,
    pending: PendingState,
) -> SubmitDesc {
    SubmitDesc {
        wait_stages: vec![vk::PipelineStageFlags2::ALL_COMMANDS; waits],
        own_wait: own_wait
            .point()
            .map(|p| (p, vk::PipelineStageFlags2::ALL_COMMANDS)),
        signal_stages: vec![vk::PipelineStageFlags2::ALL_COMMANDS; 2],
        point,
        on_success: pending,
    }
}

#[cfg(test)]
mod tests {
    use std::rc::Rc;

    use ash::vk;
    use koke_resource::retire::GpuPoint;

    use super::{OwnWait, PendingState, RecordOrder, ResourceState, Step, describe};
    use crate::barrier::ImageUse;
    use crate::error::ContractError;

    /// ADR-014 addendum M4, 4: a submission records the passes marked before uploads, then
    /// its uploads, then its other passes. Each step is checked against the steps before it.
    #[test]
    fn record_order_table() {
        use RecordOrder::{BeforeUploads, Passes, Uploads};
        use Step::{Pass, PassBeforeUploads, Upload};
        let cases = [
            (BeforeUploads, PassBeforeUploads, Ok(BeforeUploads)),
            (BeforeUploads, Upload, Ok(Uploads)),
            (BeforeUploads, Pass, Ok(Passes)),
            (Uploads, PassBeforeUploads, Err("PassOrder")),
            (Uploads, Upload, Ok(Uploads)),
            (Uploads, Pass, Ok(Passes)),
            (Passes, PassBeforeUploads, Err("PassOrder")),
            (Passes, Upload, Err("UploadAfterPass")),
            (Passes, Pass, Ok(Passes)),
        ];
        for (order, step, expected) in cases {
            let got = order.admits(step).map(|()| order.after(step));
            match (got, expected) {
                (Ok(next), Ok(want)) => assert_eq!(next, want, "{order:?} then {step:?}"),
                (Err(ContractError::PassOrder), Err("PassOrder"))
                | (Err(ContractError::UploadAfterPass), Err("UploadAfterPass")) => {}
                (got, want) => panic!("{order:?} then {step:?}: {got:?}, expected {want:?}"),
            }
        }
        assert_eq!(RecordOrder::default(), BeforeUploads);
    }

    /// Two images, one rendered and one sampled, in a recording.
    fn recording() -> (Rc<ResourceState>, Rc<ResourceState>, PendingState) {
        let target = Rc::new(ResourceState::default());
        let input = Rc::new(ResourceState::default());
        let mut pending = PendingState::default();
        pending.set_usage(&target, Some(ImageUse::ColorAttachment));
        pending.set_usage(&input, Some(ImageUse::Sampled));
        pending.touch(&input);
        (target, input, pending)
    }

    #[test]
    fn submit_waits_use_all_commands() {
        for waits in 0..5 {
            let desc = describe(
                waits,
                &OwnWait::default(),
                GpuPoint::new(1),
                PendingState::default(),
            );
            assert_eq!(desc.wait_stages.len(), waits);
            assert!(
                desc.wait_stages
                    .iter()
                    .all(|&s| s == vk::PipelineStageFlags2::ALL_COMMANDS),
                "{:?}",
                desc.wait_stages
            );
        }
    }

    #[test]
    fn submit_signals_use_all_commands() {
        let desc = describe(
            2,
            &OwnWait::default(),
            GpuPoint::new(7),
            PendingState::default(),
        );
        assert_eq!(
            desc.signal_stages,
            [vk::PipelineStageFlags2::ALL_COMMANDS; 2],
            "the timeline and the exportable binary semaphore"
        );
        assert_eq!(desc.point, GpuPoint::new(7));
    }

    #[test]
    fn recording_sees_its_own_pending_uses() {
        let (target, input, mut pending) = recording();
        assert_eq!(pending.usage(&target), Some(ImageUse::ColorAttachment));
        pending.set_usage(&target, Some(ImageUse::Sampled));
        assert_eq!(pending.usage(&target), Some(ImageUse::Sampled));
        assert_eq!(pending.usage(&input), Some(ImageUse::Sampled));
        assert_eq!(target.usage(), None, "nothing is written while recording");
        let untouched = Rc::new(ResourceState::default());
        assert_eq!(pending.usage(&untouched), None);
    }

    #[test]
    fn dropped_submission_keeps_tracked_layouts() {
        let (target, input, pending) = recording();
        drop(pending);
        assert_eq!(target.usage(), None);
        assert_eq!(input.usage(), None);
        assert_eq!(target.last_use(), GpuPoint::ZERO);
        assert_eq!(input.last_use(), GpuPoint::ZERO);
    }

    #[test]
    fn failed_submit_keeps_tracked_layouts_and_last_use() {
        let (target, input, pending) = recording();
        let first = describe(0, &OwnWait::default(), GpuPoint::new(1), pending);
        first.succeeded();

        let mut pending = PendingState::default();
        pending.set_usage(&target, Some(ImageUse::CopySrc));
        pending.touch(&input);
        let failed = describe(1, &OwnWait::default(), GpuPoint::new(2), pending);
        drop(failed);

        assert_eq!(target.usage(), Some(ImageUse::ColorAttachment));
        assert_eq!(input.usage(), Some(ImageUse::Sampled));
        assert_eq!(target.last_use(), GpuPoint::new(1));
        assert_eq!(input.last_use(), GpuPoint::new(1));
    }

    #[test]
    fn successful_submit_writes_uses_and_points() {
        let (target, input, pending) = recording();
        let untouched = Rc::new(ResourceState::default());
        describe(0, &OwnWait::default(), GpuPoint::new(4), pending).succeeded();
        assert_eq!(target.usage(), Some(ImageUse::ColorAttachment));
        assert_eq!(input.usage(), Some(ImageUse::Sampled));
        assert_eq!(target.last_use(), GpuPoint::new(4));
        assert_eq!(input.last_use(), GpuPoint::new(4));
        assert_eq!(untouched.last_use(), GpuPoint::ZERO);
    }

    #[test]
    fn touching_keeps_the_committed_use() {
        let image = Rc::new(ResourceState::default());
        let mut pending = PendingState::default();
        pending.set_usage(&image, Some(ImageUse::Sampled));
        describe(0, &OwnWait::default(), GpuPoint::new(1), pending).succeeded();

        let mut pending = PendingState::default();
        pending.touch(&image);
        assert_eq!(pending.usage(&image), Some(ImageUse::Sampled));
        describe(0, &OwnWait::default(), GpuPoint::new(2), pending).succeeded();
        assert_eq!(image.usage(), Some(ImageUse::Sampled));
        assert_eq!(image.last_use(), GpuPoint::new(2));
    }

    #[test]
    fn own_wait_is_the_latest_pending_last_use() {
        let mut wait = OwnWait::default();
        assert_eq!(wait.point(), None);
        wait.after(GpuPoint::new(3), GpuPoint::new(3));
        assert_eq!(wait.point(), None, "a completed last use needs no wait");
        wait.after(GpuPoint::ZERO, GpuPoint::ZERO);
        assert_eq!(wait.point(), None, "a never used image needs no wait");
        wait.after(GpuPoint::new(5), GpuPoint::new(3));
        assert_eq!(wait.point(), Some(GpuPoint::new(5)));
        wait.after(GpuPoint::new(4), GpuPoint::new(3));
        assert_eq!(
            wait.point(),
            Some(GpuPoint::new(5)),
            "the timeline is monotonic"
        );
        wait.after(GpuPoint::new(7), GpuPoint::new(3));
        assert_eq!(wait.point(), Some(GpuPoint::new(7)));
    }

    #[test]
    fn own_wait_uses_all_commands() {
        let mut wait = OwnWait::default();
        wait.after(GpuPoint::new(5), GpuPoint::new(1));
        let desc = describe(1, &wait, GpuPoint::new(6), PendingState::default());
        assert_eq!(
            desc.own_wait,
            Some((GpuPoint::new(5), vk::PipelineStageFlags2::ALL_COMMANDS))
        );
        assert_eq!(desc.wait_stages.len(), 1, "the binary waits are separate");
        let none = describe(
            1,
            &OwnWait::default(),
            GpuPoint::new(6),
            PendingState::default(),
        );
        assert_eq!(none.own_wait, None);
    }

    #[test]
    fn a_foreign_release_forgets_the_use() {
        let foreign = Rc::new(ResourceState::default());
        let mut pending = PendingState::default();
        pending.set_usage(&foreign, Some(ImageUse::ColorAttachment));
        pending.set_usage(&foreign, None);
        describe(0, &OwnWait::default(), GpuPoint::new(1), pending).succeeded();
        assert_eq!(foreign.usage(), None);
        assert_eq!(foreign.last_use(), GpuPoint::new(1));
    }
}

// SPDX-License-Identifier: GPL-3.0-or-later
//! A fake GPU device's timeline for tests without a GPU: the points it was given and
//! completed, its completion fence, and its loss flag.
//!
//! A [`RecordingRenderer`](super::recording::RecordingRenderer) made with `on_gpu` submits
//! its frames to it, and can lose it at a chosen frame; the completion watch reads it as its
//! `GpuTimeline`. Every clone is the same device.

use std::cell::{Cell, RefCell};
use std::os::fd::OwnedFd;
use std::rc::Rc;

use koke_gpu::{GpuError, SyncFile};
use koke_resource::retire::GpuPoint;

use crate::app::completion::GpuTimeline;

/// A fake device's timeline, advanced by hand.
#[derive(Clone, Debug, Default)]
pub struct FakeGpu(Rc<FakeGpuState>);

#[derive(Debug, Default)]
struct FakeGpuState {
    completed: Cell<GpuPoint>,
    submitted: Cell<GpuPoint>,
    /// The read end of the pipe that stands for the completion fence, once exported.
    fence: RefCell<Option<OwnedFd>>,
    lost: Cell<bool>,
    maintains: Cell<usize>,
}

impl FakeGpu {
    /// A device that was given no work yet.
    pub fn new() -> Self {
        Self::default()
    }

    /// The device of the next generation after a loss: its timeline starts at `from`, the
    /// lost device's last point, so every earlier point counts as complete.
    pub fn starting_at(from: GpuPoint) -> Self {
        let gpu = Self::new();
        gpu.0.completed.set(from);
        gpu.0.submitted.set(from);
        gpu
    }

    /// Work up to `point` was submitted.
    pub fn submit(&self, point: GpuPoint) {
        self.0.submitted.set(point);
    }

    /// The work up to `point` completed.
    pub fn complete(&self, point: GpuPoint) {
        self.0.completed.set(point);
    }

    /// The device is lost: its timeline and its maintenance fail from now on.
    pub fn lose(&self) {
        self.0.lost.set(true);
    }

    /// Whether the device was lost.
    pub fn is_lost(&self) -> bool {
        self.0.lost.get()
    }

    /// Gives the device a completion fence; writing to the returned fd signals it. Until
    /// then, there is none to watch (as when its export fails).
    pub fn export_fences(&self) -> OwnedFd {
        let (read, write) = rustix::pipe::pipe().expect("a pipe");
        *self.0.fence.borrow_mut() = Some(read);
        write
    }

    /// How many times the device was asked to destroy what completed work used.
    pub fn maintains(&self) -> usize {
        self.0.maintains.get()
    }

    /// Drops this handle if it is the device's last one, as `GpuDevice::destroy`; hands it
    /// back if anything else still holds the device.
    pub fn destroy(self) -> Result<(), Self> {
        match Rc::try_unwrap(self.0) {
            Ok(_) => Ok(()),
            Err(shared) => Err(Self(shared)),
        }
    }
}

impl GpuTimeline for FakeGpu {
    fn completed(&self) -> Result<GpuPoint, GpuError> {
        if self.0.lost.get() {
            return Err(GpuError::DeviceLost);
        }
        Ok(self.0.completed.get())
    }

    fn last_submitted(&self) -> GpuPoint {
        self.0.submitted.get()
    }

    fn completion_fence(&self) -> Option<SyncFile> {
        if self.0.completed.get() >= self.0.submitted.get() {
            return None;
        }
        let fence = self.0.fence.borrow();
        let fd = fence.as_ref()?.try_clone().expect("a duplicate");
        Some(SyncFile::from_fd(fd))
    }

    fn maintain(&self) -> Result<usize, GpuError> {
        self.0.maintains.set(self.0.maintains.get() + 1);
        if self.0.lost.get() {
            return Err(GpuError::DeviceLost);
        }
        Ok(0)
    }
}

#[cfg(test)]
mod tests {
    use koke_gpu::GpuError;
    use koke_resource::retire::GpuPoint;

    use super::FakeGpu;
    use crate::app::completion::GpuTimeline;

    #[test]
    fn a_successor_completes_every_point_of_the_lost_device() {
        let old = FakeGpu::new();
        old.submit(GpuPoint::new(9));
        old.complete(GpuPoint::new(4));
        old.lose();
        assert!(matches!(old.completed(), Err(GpuError::DeviceLost)));

        let new = FakeGpu::starting_at(old.last_submitted());
        assert_eq!(new.completed().ok(), Some(GpuPoint::new(9)));
        assert_eq!(new.last_submitted(), GpuPoint::new(9));
        assert!(new.completion_fence().is_none(), "nothing pending");
    }

    #[test]
    fn destroy_succeeds_only_for_the_last_handle() {
        let gpu = FakeGpu::new();
        let held = gpu.clone();
        let gpu = gpu.destroy().expect_err("still held");
        drop(held);
        assert!(gpu.destroy().is_ok());
    }
}

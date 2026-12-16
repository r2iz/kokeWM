// SPDX-License-Identifier: GPL-3.0-or-later
//! The completion fence of a frame as a Smithay `Fence`, and the fences frames wait for.

use std::os::fd::OwnedFd;
use std::time::Duration;

use koke_gpu::{DeviceId, RenderFence, SyncFile};
use koke_resource::retire::GpuPoint;
use smithay::backend::renderer::sync::{Fence, Interrupted, SyncPoint};

use super::error::VkSmithayError;

/// A frame's fence. Always exportable; holds neither `Rc` nor the device, only its id.
///
/// **Export can fail while the frame is pending**: [`Fence::export`] returns `None` both
/// when the frame had already completed at its submit (there is no sync_file) and when the
/// sync_file cannot be duplicated (such as `EMFILE`; logged by koke-gpu). The nested
/// presenter never exports the fence: the host reads its buffers through implicit sync.
/// `DrmCompositor` exports it at the commit as the IN_FENCE_FD, -1 for `None`. The DRM
/// presenter therefore classifies each frame's fence before it queues the frame
/// (`output::drm::InFence`: pending, signaled, or implicit when the export fails while the
/// frame is pending) and queues the implicit case too, with a warning. The display still
/// waits for such a frame: koke-gpu attaches the frame's fence to the scanout buffer as its
/// implicit write fence (or the submit fails and the frame is not presented), and for a
/// plane without an IN_FENCE the kernel waits for the buffer's write fences before the flip
/// (`drm_gem_plane_helper_prepare_fb`, which i915 calls; checked in the kernel source, not
/// measured).
#[derive(Debug)]
pub(crate) struct VkFence(RenderFence);

impl VkFence {
    /// The GPU point of the frame.
    pub(crate) fn point(&self) -> GpuPoint {
        self.0.point()
    }

    /// The device that submitted the frame.
    pub(crate) fn device(&self) -> DeviceId {
        self.0.device()
    }
}

impl From<RenderFence> for VkFence {
    fn from(f: RenderFence) -> Self {
        Self(f)
    }
}

impl Fence for VkFence {
    fn is_signaled(&self) -> bool {
        self.0.is_signaled()
    }

    /// Blocks until the frame completes. Only for tests and threads other than the main
    /// thread.
    fn wait(&self) -> Result<(), Interrupted> {
        loop {
            match self.0.wait_blocking(Duration::from_secs(1)) {
                Ok(true) => return Ok(()),
                Ok(false) => continue,
                Err(e) => {
                    tracing::warn!("waiting for a render fence failed: {e}");
                    return Err(Interrupted);
                }
            }
        }
    }

    fn is_exportable(&self) -> bool {
        true
    }

    /// A new fd each time, also once the frame has completed; `None` if the frame had
    /// completed at its submit (an IN_FENCE_FD of -1), and also when the fd cannot be
    /// duplicated while the frame is pending (see [`VkFence`]).
    fn export(&self) -> Option<OwnedFd> {
        self.0.export()
    }
}

/// The sync_file a frame of the device `own` must wait for before it samples what `sync`
/// guards; `None` if there is nothing to wait for.
///
/// A reached point needs no wait, and neither does a frame of `own` (a [`VkFence`] that
/// names it): its submission is ordered before later ones on that device's one queue, and
/// koke-gpu orders their resource accesses. Any other fence, a frame of another device
/// included (M-FENCE-DEVICE), must export a sync_file (checked with `SYNC_IOC_FILE_INFO`);
/// one that cannot is [`VkSmithayError::NonExportableSync`]. The CPU never waits.
pub(crate) fn fence_to_wait(
    sync: &SyncPoint,
    own: DeviceId,
) -> Result<Option<SyncFile>, VkSmithayError> {
    let own_frame = sync.get::<VkFence>().is_some_and(|f| f.device() == own);
    if sync.is_reached() || own_frame {
        return Ok(None);
    }
    if !sync.is_exportable() {
        return Err(VkSmithayError::NonExportableSync);
    }
    match sync.export() {
        Some(fd) => Ok(Some(SyncFile::try_from_fd(fd)?)),
        None if sync.is_reached() => Ok(None),
        None => Err(VkSmithayError::NonExportableSync),
    }
}

#[cfg(test)]
mod tests {
    use std::os::fd::{AsRawFd, OwnedFd};

    use koke_gpu::{DeviceId, RenderFence, SyncFile, census_keys};
    use koke_resource::census::Census;
    use koke_resource::retire::GpuPoint;
    use rustix::fs::fstat;
    use smithay::backend::renderer::sync::{Fence, Interrupted, SyncPoint};

    use super::{VkFence, fence_to_wait};
    use crate::vk_smithay::VkSmithayError;

    /// A fence of another renderer: pending while the pipe is empty; exportable (as a dup
    /// of the pipe) if `exportable`.
    #[derive(Debug)]
    struct PipeFence {
        read: OwnedFd,
        exportable: bool,
    }

    impl Fence for PipeFence {
        fn is_signaled(&self) -> bool {
            SyncFile::from_fd(self.read.try_clone().expect("dup")).is_signaled()
        }

        fn wait(&self) -> Result<(), Interrupted> {
            Err(Interrupted)
        }

        fn is_exportable(&self) -> bool {
            self.exportable
        }

        fn export(&self) -> Option<OwnedFd> {
            self.exportable.then(|| self.read.try_clone().expect("dup"))
        }
    }

    fn pending_pipe_fence(exportable: bool) -> (SyncPoint, OwnedFd) {
        let (read, write) = rustix::pipe::pipe().expect("pipe");
        (SyncPoint::from(PipeFence { read, exportable }), write)
    }

    /// A pending frame of `device`, over a pipe (not a sync_file).
    fn pending_frame_of(device: DeviceId, census: &Census) -> (SyncPoint, OwnedFd) {
        let (read, write) = rustix::pipe::pipe().expect("pipe");
        let frame = SyncPoint::from(VkFence::from(RenderFence::from_sync_file(
            device,
            GpuPoint::new(1),
            Some(SyncFile::from_fd(read)),
            census,
        )));
        (frame, write)
    }

    #[test]
    fn reached_points_and_own_frames_need_no_wait() {
        let census = Census::default();
        let ours = DeviceId::for_testing();
        let (own, _write) = pending_frame_of(ours, &census);
        assert!(!own.is_reached(), "the own frame is pending");

        assert!(matches!(
            fence_to_wait(&SyncPoint::signaled(), ours),
            Ok(None)
        ));
        assert!(matches!(fence_to_wait(&own, ours), Ok(None)));
        let (reached, write) = pending_pipe_fence(false);
        rustix::io::write(&write, &[1]).expect("write");
        assert!(matches!(fence_to_wait(&reached, ours), Ok(None)));
    }

    /// M-FENCE-DEVICE: a pending frame of another device is waited for like any other
    /// fence: its export is checked as a sync_file (a pipe is refused), not skipped as a
    /// frame of this renderer's queue would be.
    #[test]
    fn a_frame_of_another_device_is_waited_for() {
        let census = Census::default();
        let (ours, theirs) = (DeviceId::for_testing(), DeviceId::for_testing());
        let (frame, _write) = pending_frame_of(theirs, &census);

        assert!(
            matches!(fence_to_wait(&frame, ours), Err(VkSmithayError::Sync(_))),
            "the other device's frame goes through the export check"
        );
        assert!(matches!(fence_to_wait(&frame, theirs), Ok(None)));
    }

    #[test]
    fn pending_foreign_fence_must_export_a_sync_file() {
        let (not_exportable, _w1) = pending_pipe_fence(false);
        let (not_a_sync_file, _w2) = pending_pipe_fence(true);

        let ours = DeviceId::for_testing();
        assert!(matches!(
            fence_to_wait(&not_exportable, ours),
            Err(VkSmithayError::NonExportableSync)
        ));
        assert!(
            matches!(
                fence_to_wait(&not_a_sync_file, ours),
                Err(VkSmithayError::Sync(_))
            ),
            "a pipe is not a sync_file"
        );
    }

    /// A pipe's read end behaves like a sync_file for poll: readable once written to.
    #[test]
    fn vk_fence_over_pipe() {
        let census = Census::default();
        let (read, write) = rustix::pipe::pipe().expect("pipe");
        let fence = VkFence::from(RenderFence::from_sync_file(
            DeviceId::for_testing(),
            GpuPoint::new(7),
            Some(SyncFile::from_fd(read)),
            &census,
        ));
        assert_eq!(census.snapshot().count(census_keys::FD_SYNC_FILE), 1);
        assert_eq!(fence.point(), GpuPoint::new(7));
        assert!(fence.is_exportable());
        assert!(!fence.is_signaled());

        let first = fence.export().expect("a pending fence exports an fd");
        let second = fence.export().expect("every export returns an fd");
        assert_ne!(
            first.as_raw_fd(),
            second.as_raw_fd(),
            "each export is a new fd"
        );
        let (a, b) = (
            fstat(&first).expect("fstat"),
            fstat(&second).expect("fstat"),
        );
        assert_eq!(
            (a.st_dev, a.st_ino),
            (b.st_dev, b.st_ino),
            "exports duplicate one file"
        );
        drop((first, second));

        rustix::io::write(&write, &[1]).expect("write");
        assert!(fence.is_signaled());
        assert_eq!(fence.wait(), Ok(()));

        drop(fence);
        assert_eq!(census.snapshot().count(census_keys::FD_SYNC_FILE), 0);
    }

    /// A fence the driver exported as already signaled has no fd: nothing to wait for and
    /// an IN_FENCE_FD of -1.
    #[test]
    fn vk_fence_without_file_is_signaled_and_exports_none() {
        let census = Census::default();
        let fence = VkFence::from(RenderFence::from_sync_file(
            DeviceId::for_testing(),
            GpuPoint::new(3),
            None,
            &census,
        ));
        assert!(fence.is_exportable());
        assert!(fence.is_signaled());
        assert!(fence.export().is_none());
        assert_eq!(fence.wait(), Ok(()));
        assert_eq!(census.snapshot().count(census_keys::FD_SYNC_FILE), 0);
    }
}

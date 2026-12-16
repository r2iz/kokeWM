// SPDX-License-Identifier: GPL-3.0-or-later
//! sync_files and the completion fence of a submission.

use std::fmt;
use std::io;
use std::os::fd::{AsFd, AsRawFd, BorrowedFd, FromRawFd, IntoRawFd, OwnedFd};
use std::sync::Arc;
use std::time::Duration;

use ash::vk;
use koke_resource::census::{Census, Tracked};
use koke_resource::retire::GpuPoint;
use rustix::ioctl::{Opcode, Updater, opcode};

use crate::device::{DeviceId, DeviceShared};
use crate::error::{GpuError, SyncError};
use crate::memory::census_keys;

/// A Linux sync_file.
///
/// The sync_files that koke-gpu hands out ([`RenderFence::try_export`],
/// `GpuDevice::completion_fence`) are counted in the census (`fd.sync_file`), and so are
/// their clones, until they are dropped or become plain fds ([`SyncFile::into_fd`]).
pub struct SyncFile {
    fd: OwnedFd,
    counted: Option<Counted>,
}

/// The census entry of a counted sync_file, and the census its clones are counted in.
struct Counted {
    census: Census,
    _tracked: Tracked,
}

impl Counted {
    fn new(census: &Census) -> Self {
        Self {
            census: census.clone(),
            _tracked: census.track(census_keys::FD_SYNC_FILE),
        }
    }
}

impl SyncFile {
    /// Wraps an fd without checking it. Waiting for it on the GPU
    /// (`Submission::wait_for`) checks that it is a sync_file first; polling works on any
    /// fd.
    pub fn from_fd(fd: OwnedFd) -> Self {
        Self { fd, counted: None }
    }

    /// Wraps `fd` if it is a sync_file (the `SYNC_IOC_FILE_INFO` ioctl accepts it).
    pub fn try_from_fd(fd: OwnedFd) -> Result<Self, SyncError> {
        check_sync_file(fd.as_fd())?;
        Ok(Self::from_fd(fd))
    }

    /// A sync_file counted in `census` while it and its clones live.
    pub(crate) fn counted(fd: OwnedFd, census: &Census) -> Self {
        Self {
            fd,
            counted: Some(Counted::new(census)),
        }
    }

    /// A duplicate of the fd, counted like this one.
    pub fn try_clone(&self) -> io::Result<Self> {
        Ok(Self {
            fd: self.fd.try_clone()?,
            counted: self.counted.as_ref().map(|c| Counted::new(&c.census)),
        })
    }

    /// True if the fence has signaled (a poll with zero timeout).
    pub fn is_signaled(&self) -> bool {
        self.wait(Some(Duration::ZERO)).unwrap_or(false)
    }

    /// Borrows the fd.
    pub fn as_fd(&self) -> BorrowedFd<'_> {
        self.fd.as_fd()
    }

    /// Returns the fd, which is no longer counted.
    pub fn into_fd(self) -> OwnedFd {
        self.fd
    }

    /// Waits up to `timeout` (forever for `None`) for the fence; true if it signaled. A
    /// signal that interrupts the wait does not extend it.
    #[expect(
        clippy::disallowed_methods,
        reason = "a poll's timeout runs on the monotonic clock, as Instant does; this is no \
                  compositor time to inject, and `poll_until` takes the clock as a closure"
    )]
    pub(crate) fn wait(&self, timeout: Option<Duration>) -> Result<bool, SyncError> {
        let started = std::time::Instant::now();
        let mut fds = [rustix::event::PollFd::new(
            &self.fd,
            rustix::event::PollFlags::IN,
        )];
        poll_until(
            timeout,
            || started.elapsed(),
            |timeout| {
                let timeout = timeout
                    .map(rustix::event::Timespec::try_from)
                    .transpose()
                    .map_err(|_| rustix::io::Errno::INVAL)?;
                rustix::event::poll(&mut fds, timeout.as_ref())?;
                Ok(fds[0].revents().contains(rustix::event::PollFlags::IN))
            },
        )
    }
}

/// Calls `poll_once` with what is left of `timeout` (`None` for no limit) by `elapsed`, the
/// time since the wait began, until it returns other than `EINTR`: after an interrupt it
/// polls again for the rest of the timeout, so signals cannot extend the wait. Past the
/// deadline it polls with a zero timeout, which does not block.
fn poll_until(
    timeout: Option<Duration>,
    elapsed: impl Fn() -> Duration,
    mut poll_once: impl FnMut(Option<Duration>) -> Result<bool, rustix::io::Errno>,
) -> Result<bool, SyncError> {
    loop {
        let left = timeout.map(|t| t.saturating_sub(elapsed()));
        match poll_once(left) {
            Err(rustix::io::Errno::INTR) => continue,
            result => return result.map_err(|e| SyncError::Poll(e.into())),
        }
    }
}

impl AsFd for SyncFile {
    fn as_fd(&self) -> BorrowedFd<'_> {
        SyncFile::as_fd(self)
    }
}

impl fmt::Debug for SyncFile {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SyncFile")
            .field("fd", &self.fd)
            .field("counted", &self.counted.is_some())
            .finish()
    }
}

/// Succeeds if `fd` is a sync_file: `SYNC_IOC_FILE_INFO` without fence details, which only
/// sync_files accept (Mesa's `sync_valid_fd` makes the same check).
pub(crate) fn check_sync_file(fd: BorrowedFd<'_>) -> Result<(), SyncError> {
    let mut info = SyncFileInfo {
        name: [0; 32],
        status: 0,
        flags: 0,
        num_fences: 0,
        pad: 0,
        sync_fence_info: 0,
    };
    // SAFETY: SYNC_IOC_FILE_INFO reads and writes exactly this struct
    // (`/usr/include/linux/sync_file.h`); with `num_fences` 0 the kernel writes no fence
    // details through `sync_fence_info`.
    let op = unsafe { Updater::<SYNC_IOC_FILE_INFO, _>::new(&mut info) };
    // SAFETY: the opcode matches the argument (above).
    unsafe { rustix::ioctl::ioctl(fd, op) }.map_err(|e| SyncError::Ioctl(e.into()))
}

/// `struct sync_file_info` (`/usr/include/linux/sync_file.h`).
#[repr(C)]
struct SyncFileInfo {
    name: [u8; 32],
    status: i32,
    flags: u32,
    num_fences: u32,
    pad: u32,
    sync_fence_info: u64,
}

/// `_IOWR(SYNC_IOC_MAGIC, 4, struct sync_file_info)` with `SYNC_IOC_MAGIC` `'>'`.
const SYNC_IOC_FILE_INFO: Opcode = opcode::read_write::<SyncFileInfo>(b'>', 4);

/// The completion of one submission. `Send + Sync`; holds no reference to the device, only
/// its id.
#[derive(Clone, Debug)]
pub struct RenderFence {
    device: DeviceId,
    point: GpuPoint,
    /// `None` if the driver reported the fence as already signaled. Counted in the census
    /// while any clone of the fence lives.
    file: Option<Arc<SyncFile>>,
}

impl RenderFence {
    /// The fence of `device`'s submission at `point`; `file` is `None` when the driver
    /// exported an already signaled fence (-1). The file and its exports are counted in
    /// `census`.
    pub(crate) fn new(
        device: DeviceId,
        point: GpuPoint,
        file: Option<SyncFile>,
        census: &Census,
    ) -> Self {
        let file = file.map(|file| Arc::new(SyncFile::counted(file.into_fd(), census)));
        Self {
            device,
            point,
            file,
        }
    }

    /// A fence over any pollable fd, for testing fence consumers without a GPU; `device` is
    /// usually `DeviceId::for_testing`.
    #[cfg(feature = "testing")]
    pub fn from_sync_file(
        device: DeviceId,
        point: GpuPoint,
        file: Option<SyncFile>,
        census: &Census,
    ) -> Self {
        Self::new(device, point, file, census)
    }

    /// The device that submitted the fence's work. Its submissions are ordered by its queue;
    /// another device's fence must be waited for.
    pub fn device(&self) -> DeviceId {
        self.device
    }

    /// The timeline point of the submission.
    pub fn point(&self) -> GpuPoint {
        self.point
    }

    /// A duplicate of the sync_file, counted in the census like the fence's own. `Ok(None)`
    /// if the submission has already completed; an error if the fd cannot be duplicated
    /// (such as `EMFILE`). Never blocks.
    pub fn try_export(&self) -> io::Result<Option<SyncFile>> {
        self.file.as_deref().map(SyncFile::try_clone).transpose()
    }

    /// A duplicate of the sync_file fd, as a plain fd that is not counted. `None` if the
    /// submission has already completed, or if the fd cannot be duplicated (logged; then
    /// wait for the fence another way). Never blocks; [`RenderFence::try_export`] tells the
    /// two cases apart.
    pub fn export(&self) -> Option<OwnedFd> {
        match self.try_export() {
            Ok(file) => file.map(SyncFile::into_fd),
            Err(e) => {
                tracing::warn!("cannot duplicate a render fence: {e}");
                None
            }
        }
    }

    /// The fence's own sync_file; `None` if the submission has already completed.
    pub(crate) fn file(&self) -> Option<&SyncFile> {
        self.file.as_deref()
    }

    /// True if the submission has completed.
    pub fn is_signaled(&self) -> bool {
        self.file.as_ref().is_none_or(|f| f.is_signaled())
    }

    /// Waits up to `timeout` for completion; true if it completed. Only for tests and
    /// threads other than the main thread.
    pub fn wait_blocking(&self, timeout: Duration) -> Result<bool, SyncError> {
        match &self.file {
            Some(f) => f.wait(Some(timeout)),
            None => Ok(true),
        }
    }
}

/// Exports the payload of `semaphore`, which has a submitted signal operation
/// (VUID-VkSemaphoreGetFdInfoKHR-handleType-03254), as a sync_file. The copy transference
/// acts like a wait on the semaphore, so each signal is exported once. `None` if the driver
/// reports the fence as already signaled (-1).
pub(crate) fn export_semaphore(
    shared: &DeviceShared,
    semaphore: vk::Semaphore,
) -> Result<Option<SyncFile>, GpuError> {
    let info = vk::SemaphoreGetFdInfoKHR::default()
        .semaphore(semaphore)
        .handle_type(vk::ExternalSemaphoreHandleTypeFlags::SYNC_FD);
    // SAFETY: the semaphore was created exportable as SYNC_FD and has a pending signal.
    let fd = unsafe { shared.semaphore_fd.get_semaphore_fd(&info) }
        .map_err(|e| shared.error("vkGetSemaphoreFdKHR(SYNC_FD)", e))?;
    if fd < 0 {
        return Ok(None);
    }
    // SAFETY: vkGetSemaphoreFdKHR returned a new fd that nothing else owns.
    Ok(Some(SyncFile::from_fd(unsafe { OwnedFd::from_raw_fd(fd) })))
}

/// A binary semaphore that waits for `f`: a temporary SYNC_FD import
/// (VUID-VkImportSemaphoreFdInfoKHR-handleType-07307) after checking that `f` is a
/// sync_file. On failure, `f` is returned.
pub(crate) fn import_wait_semaphore(
    shared: &DeviceShared,
    f: SyncFile,
) -> Result<vk::Semaphore, (GpuError, SyncFile)> {
    // A SYNC_FD import of any other fd is invalid usage, which the driver need not detect.
    // The caller logs the error once.
    if let Err(e) = check_sync_file(f.as_fd()) {
        tracing::debug!("a fence to wait for is not a sync_file: {e}");
        return Err((GpuError::Sync(e), f));
    }
    // SAFETY: plain creation on a live device.
    let semaphore = match unsafe {
        shared
            .device
            .create_semaphore(&vk::SemaphoreCreateInfo::default(), None)
    } {
        Ok(semaphore) => semaphore,
        Err(e) => return Err((shared.error("vkCreateSemaphore(wait)", e), f)),
    };
    let info = vk::ImportSemaphoreFdInfoKHR::default()
        .semaphore(semaphore)
        .flags(vk::SemaphoreImportFlags::TEMPORARY)
        .handle_type(vk::ExternalSemaphoreHandleTypeFlags::SYNC_FD)
        .fd(f.as_fd().as_raw_fd());
    // SAFETY: the semaphore is new and unused; the fd is a valid sync_file.
    match unsafe { shared.semaphore_fd.import_semaphore_fd(&info) } {
        Ok(()) => {
            // The import took ownership of the fd.
            let _owned_by_vulkan = f.into_fd().into_raw_fd();
            Ok(semaphore)
        }
        Err(e) => {
            // SAFETY: the semaphore was never used.
            unsafe { shared.device.destroy_semaphore(semaphore, None) };
            Err((shared.error("vkImportSemaphoreFdKHR(SYNC_FD)", e), f))
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::io::Write;
    use std::os::fd::{AsRawFd, OwnedFd};
    use std::time::Duration;

    use koke_resource::census::Census;
    use koke_resource::retire::GpuPoint;
    use rustix::io::Errno;

    use super::{RenderFence, SyncFile, poll_until};
    use crate::device::DeviceId;
    use crate::error::SyncError;
    use crate::memory::census_keys;

    /// A pipe's read end stands in for a sync_file: both are readable once "signaled".
    fn pipe() -> (SyncFile, std::io::PipeWriter) {
        let (reader, writer) = std::io::pipe().expect("a pipe");
        (SyncFile::from_fd(OwnedFd::from(reader)), writer)
    }

    #[test]
    fn render_fence_without_file_is_signaled_and_not_exported() {
        let census = Census::default();
        let fence = RenderFence::new(DeviceId::unique(), GpuPoint::new(3), None, &census);
        assert_eq!(fence.point(), GpuPoint::new(3));
        assert!(fence.is_signaled());
        assert!(fence.export().is_none());
        assert_eq!(fence.wait_blocking(Duration::ZERO).ok(), Some(true));
        assert_eq!(census.snapshot().count(census_keys::FD_SYNC_FILE), 0);
    }

    #[test]
    fn sync_file_is_signaled_follows_pipe_readability() {
        let (file, mut writer) = pipe();
        assert!(!file.is_signaled());
        writer.write_all(b"x").expect("write to the pipe");
        assert!(file.is_signaled());
    }

    #[test]
    fn render_fence_follows_its_file_and_exports_duplicates() {
        let census = Census::default();
        let (file, mut writer) = pipe();
        let raw = file.as_fd().as_raw_fd();
        let fence = RenderFence::new(DeviceId::unique(), GpuPoint::new(1), Some(file), &census);
        assert_eq!(census.snapshot().count(census_keys::FD_SYNC_FILE), 1);
        assert!(!fence.is_signaled());
        assert_eq!(
            fence.wait_blocking(Duration::from_millis(10)).ok(),
            Some(false)
        );

        let exported = fence.export().expect("a pending fence exports its file");
        assert_ne!(
            exported.as_raw_fd(),
            raw,
            "a duplicate, not the fence's own fd"
        );

        writer.write_all(b"x").expect("write to the pipe");
        assert!(fence.is_signaled());
        assert_eq!(fence.wait_blocking(Duration::from_secs(1)).ok(), Some(true));
        let clone = fence.clone();
        drop(fence);
        assert_eq!(census.snapshot().count(census_keys::FD_SYNC_FILE), 1);
        drop(clone);
        assert_eq!(census.snapshot().count(census_keys::FD_SYNC_FILE), 0);
    }

    #[test]
    fn render_fence_exports_are_counted_until_they_become_fds() {
        let census = Census::default();
        let count = || census.snapshot().count(census_keys::FD_SYNC_FILE);
        let (file, mut writer) = pipe();
        let fence = RenderFence::new(DeviceId::unique(), GpuPoint::new(1), Some(file), &census);
        assert_eq!(count(), 1);
        let exported = fence
            .try_export()
            .expect("a duplicate")
            .expect("a pending fence has a file");
        assert_eq!(count(), 2, "an exported duplicate is counted");
        let clone = exported.try_clone().expect("a duplicate");
        assert_eq!(count(), 3, "a clone of a counted file is counted");
        let fd = clone.into_fd();
        assert_eq!(count(), 2, "a plain fd is not counted");
        let plain = fence.export().expect("a pending fence exports an fd");
        assert_eq!(count(), 2, "export() hands out a plain fd");
        drop((fd, plain, exported));
        assert_eq!(count(), 1);
        writer.write_all(b"x").expect("write to the pipe");
        drop(fence);
        assert_eq!(count(), 0);
    }

    /// M-FENCE-DEVICE: a fence names the device that submitted it, and so do its clones.
    #[test]
    fn a_render_fence_names_the_device_that_submitted_it() {
        let census = Census::default();
        let (ours, theirs) = (DeviceId::unique(), DeviceId::unique());
        assert_ne!(ours, theirs, "every device has an id of its own");
        let fence = RenderFence::new(ours, GpuPoint::new(1), None, &census);
        assert_eq!(fence.device(), ours);
        assert_eq!(fence.clone().device(), ours);
    }

    #[test]
    fn signaled_render_fence_exports_nothing() {
        let census = Census::default();
        let fence = RenderFence::new(DeviceId::unique(), GpuPoint::new(2), None, &census);
        assert!(matches!(fence.try_export(), Ok(None)));
        assert!(fence.file().is_none());
    }

    #[test]
    fn checked_constructor_rejects_fds_that_are_not_sync_files() {
        let (reader, _writer) = std::io::pipe().expect("a pipe");
        assert!(matches!(
            SyncFile::try_from_fd(OwnedFd::from(reader)),
            Err(SyncError::Ioctl(_))
        ));
        let memfd = rustix::fs::memfd_create("koke-gpu-sync-test", rustix::fs::MemfdFlags::CLOEXEC)
            .expect("memfd_create");
        assert!(SyncFile::try_from_fd(memfd).is_err());
    }

    #[test]
    fn sync_file_clone_and_into_fd_keep_the_file() {
        let (file, mut writer) = pipe();
        let clone = file.try_clone().expect("dup");
        assert_ne!(clone.as_fd().as_raw_fd(), file.as_fd().as_raw_fd());
        let raw = file.as_fd().as_raw_fd();
        let fd = file.into_fd();
        assert_eq!(fd.as_raw_fd(), raw);
        writer.write_all(b"x").expect("write to the pipe");
        assert!(clone.is_signaled());
    }

    fn ms(n: u64) -> Duration {
        Duration::from_millis(n)
    }

    /// The timeouts that `poll_until(timeout, ..)` passes to its polls, which return
    /// `results` in turn, each `step` of time after it began; and what it returned.
    fn polls(
        timeout: Option<Duration>,
        step: Duration,
        results: &[Result<bool, Errno>],
    ) -> (Vec<Option<Duration>>, Result<bool, SyncError>) {
        let elapsed = Cell::new(Duration::ZERO);
        let mut results = results.iter().copied();
        let mut timeouts = Vec::new();
        let returned = poll_until(
            timeout,
            || elapsed.get(),
            |timeout| {
                timeouts.push(timeout);
                elapsed.set(elapsed.get() + step);
                results.next().expect("no more polls than results")
            },
        );
        (timeouts, returned)
    }

    /// B1-08: a poll interrupted by a signal is retried for what is left of the timeout,
    /// not for all of it again, so a handler that runs more often than the timeout cannot
    /// keep the wait from ending.
    #[test]
    fn interrupted_polls_keep_the_original_deadline() {
        let (timeouts, returned) = polls(
            Some(ms(100)),
            ms(40),
            &[Err(Errno::INTR), Err(Errno::INTR), Ok(true)],
        );
        assert_eq!(timeouts, [Some(ms(100)), Some(ms(60)), Some(ms(20))]);
        assert_eq!(returned.ok(), Some(true));
    }

    /// Past the deadline an interrupted poll is retried once more without blocking (a zero
    /// timeout), which a zero timeout's caller relies on: it is no failure.
    #[test]
    fn an_interrupt_past_the_deadline_retries_once_without_blocking() {
        let (timeouts, returned) = polls(Some(ms(100)), ms(150), &[Err(Errno::INTR), Ok(false)]);
        assert_eq!(timeouts, [Some(ms(100)), Some(Duration::ZERO)]);
        assert_eq!(returned.ok(), Some(false));
    }

    #[test]
    fn an_interrupted_wait_without_a_timeout_waits_again_without_one() {
        let (timeouts, returned) = polls(None, ms(40), &[Err(Errno::INTR), Ok(true)]);
        assert_eq!(timeouts, [None, None]);
        assert_eq!(returned.ok(), Some(true));
        let (_, failed) = polls(None, ms(40), &[Err(Errno::BADF)]);
        assert!(matches!(failed, Err(SyncError::Poll(_))), "{failed:?}");
    }
}

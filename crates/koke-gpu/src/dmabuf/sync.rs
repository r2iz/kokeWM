// SPDX-License-Identifier: GPL-3.0-or-later
//! The dma-buf implicit sync ioctls (`DMA_BUF_IOCTL_EXPORT_SYNC_FILE` and
//! `DMA_BUF_IOCTL_IMPORT_SYNC_FILE`). The only ioctls of the workspace.
//!
//! One import uses one BO, so each operation is one ioctl on one fd; sync_files are never
//! merged.

use std::os::fd::{AsRawFd, BorrowedFd, FromRawFd, OwnedFd};
use std::time::Duration;

use rustix::ioctl::{Opcode, Setter, Updater, opcode};

use crate::error::SyncError;
use crate::sync::SyncFile;

/// The access of an implicit fence.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum Access {
    /// Export: the writers' fences (what a reader waits for). Import: a reader's fence.
    Read,
    /// Export: every fence (what a writer waits for). Import: a writer's fence.
    Write,
}

/// The fences that an access of the dmabuf `fd` must wait for, as one sync_file.
pub(crate) fn export_sync_file(fd: BorrowedFd<'_>, access: Access) -> Result<SyncFile, SyncError> {
    let mut arg = DmaBufSyncFile {
        flags: access.flags(),
        fd: -1,
    };
    // SAFETY: DMA_BUF_IOCTL_EXPORT_SYNC_FILE reads and writes exactly this struct
    // (`/usr/include/linux/dma-buf.h`).
    let op = unsafe { Updater::<EXPORT_SYNC_FILE, _>::new(&mut arg) };
    // SAFETY: the opcode matches the argument (above).
    unsafe { rustix::ioctl::ioctl(fd, op) }.map_err(|e| SyncError::Ioctl(e.into()))?;
    // SAFETY: on success the kernel stored a new sync_file fd, which nothing else owns.
    let file = unsafe { OwnedFd::from_raw_fd(arg.fd) };
    Ok(SyncFile::from_fd(file))
}

/// Attaches `f` to the dmabuf `fd` as a fence of `access`.
pub(crate) fn import_sync_file(
    fd: BorrowedFd<'_>,
    access: Access,
    f: &SyncFile,
) -> Result<(), SyncError> {
    let arg = DmaBufSyncFile {
        flags: access.flags(),
        fd: f.as_fd().as_raw_fd(),
    };
    // SAFETY: DMA_BUF_IOCTL_IMPORT_SYNC_FILE reads exactly this struct and does not keep
    // the fd, which `f` keeps open for the call.
    let op = unsafe { Setter::<IMPORT_SYNC_FILE, _>::new(arg) };
    // SAFETY: the opcode matches the argument (above).
    unsafe { rustix::ioctl::ioctl(fd, op) }.map_err(|e| SyncError::Ioctl(e.into()))
}

/// True if the buffer object of the dma-buf `dmabuf` has a write fence that has not
/// signalled: a reader of the buffer would wait. Never blocks: the writers' fences are
/// exported as one sync_file (`EXPORT_SYNC_FILE(READ)`), polled with a zero timeout and
/// closed. An fd that is not a dma-buf is refused before any ioctl.
///
/// The planes of one buffer object share its fences, so any of its plane fds answers for
/// all of them; a dmabuf whose planes lie in several buffer objects needs one query per
/// object. For diagnostics: the answer may be stale as soon as it is returned.
pub fn write_fence_pending(dmabuf: BorrowedFd<'_>) -> Result<bool, SyncError> {
    if !super::is_dmabuf(dmabuf) {
        return Err(SyncError::NotDmabuf);
    }
    let writers = export_sync_file(dmabuf, Access::Read)?;
    Ok(!writers.wait(Some(Duration::ZERO))?)
}

/// What a writer of the dma-buf `dmabuf` must wait for: the fences of its buffer object's
/// pending readers and writers, as one sync_file (`EXPORT_SYNC_FILE(WRITE)`), which a caller
/// can poll for readability instead of waiting on the GPU. A snapshot: a fence attached
/// later is not in it. An fd that is not a dma-buf is refused before any ioctl.
///
/// The planes of one buffer object share its fences, so any of its plane fds answers for
/// all of them; a dmabuf whose planes lie in several buffer objects needs one per object.
pub fn pending_users(dmabuf: BorrowedFd<'_>) -> Result<SyncFile, SyncError> {
    if !super::is_dmabuf(dmabuf) {
        return Err(SyncError::NotDmabuf);
    }
    export_sync_file(dmabuf, Access::Write)
}

/// True if the running kernel has the sync_file ioctls (Linux 5.20, released as 6.0).
/// There is no better probe than the version (wlroots `render/dmabuf_linux.c`).
pub(crate) fn kernel_has_sync_file_ioctls() -> bool {
    std::fs::read_to_string("/proc/sys/kernel/osrelease")
        .is_ok_and(|release| release_has_sync_file_ioctls(release.trim()))
}

/// True if a kernel `release` string (`/proc/sys/kernel/osrelease`) is 5.20 or later.
fn release_has_sync_file_ioctls(release: &str) -> bool {
    let numeric = release
        .split(|c: char| !c.is_ascii_digit() && c != '.')
        .next()
        .unwrap_or_default();
    let mut parts = numeric.split('.').map(str::parse::<u32>);
    let major = match parts.next() {
        Some(Ok(major)) => major,
        _ => return false,
    };
    let minor = parts.next().and_then(Result::ok).unwrap_or(0);
    (major, minor) >= (5, 20)
}

impl Access {
    /// `DMA_BUF_SYNC_READ` or `DMA_BUF_SYNC_WRITE`.
    fn flags(self) -> u32 {
        match self {
            Access::Read => 1,
            Access::Write => 2,
        }
    }
}

/// `struct dma_buf_export_sync_file` and `struct dma_buf_import_sync_file`, which have the
/// same layout (`/usr/include/linux/dma-buf.h`).
#[repr(C)]
struct DmaBufSyncFile {
    flags: u32,
    fd: i32,
}

/// `_IOWR('b', 2, struct dma_buf_export_sync_file)`.
const EXPORT_SYNC_FILE: Opcode = opcode::read_write::<DmaBufSyncFile>(b'b', 2);
/// `_IOW('b', 3, struct dma_buf_import_sync_file)`.
const IMPORT_SYNC_FILE: Opcode = opcode::write::<DmaBufSyncFile>(b'b', 3);

#[cfg(test)]
mod tests {
    use std::os::fd::{AsFd, OwnedFd};

    use super::{
        Access, export_sync_file, import_sync_file, release_has_sync_file_ioctls,
        write_fence_pending,
    };
    use crate::error::SyncError;
    use crate::sync::SyncFile;

    #[test]
    fn write_fence_queries_refuse_fds_that_are_not_dmabufs() {
        let (reader, _writer) = std::io::pipe().expect("a pipe");
        let memfd =
            rustix::fs::memfd_create("koke-gpu-not-a-dmabuf", rustix::fs::MemfdFlags::CLOEXEC)
                .expect("memfd_create");
        for fd in [OwnedFd::from(reader), memfd] {
            assert!(matches!(
                write_fence_pending(fd.as_fd()),
                Err(SyncError::NotDmabuf)
            ));
        }
    }

    #[test]
    fn sync_ioctls_reject_non_dmabuf_fd() {
        let (reader, _writer) = std::io::pipe().expect("a pipe");
        let not_a_dmabuf = OwnedFd::from(reader);
        for access in [Access::Read, Access::Write] {
            assert!(matches!(
                export_sync_file(not_a_dmabuf.as_fd(), access),
                Err(SyncError::Ioctl(_))
            ));
        }
        let (fence, _fence_writer) = std::io::pipe().expect("a pipe");
        let fence = SyncFile::from_fd(OwnedFd::from(fence));
        assert!(matches!(
            import_sync_file(not_a_dmabuf.as_fd(), Access::Write, &fence),
            Err(SyncError::Ioctl(_))
        ));
    }

    #[test]
    fn kernel_version_gates_the_ioctls() {
        for (release, has) in [
            ("7.2.2-1-cachyos-bore", true),
            ("6.0.0", true),
            ("5.20", true),
            ("5.19.17-arch1-1", false),
            ("4.19.0", false),
            ("6", true),
            ("", false),
            ("bogus", false),
        ] {
            assert_eq!(release_has_sync_file_ioctls(release), has, "{release:?}");
        }
    }
}

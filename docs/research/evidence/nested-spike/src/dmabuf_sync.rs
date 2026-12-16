// SPDX-License-Identifier: GPL-3.0-or-later
//! Implicit sync on a dmabuf: attach fences, take the fence a writer must wait for, bracket CPU
//! access, and observe when sync_files signal.

use std::os::fd::{AsRawFd, BorrowedFd, FromRawFd, OwnedFd};
use std::time::{Duration, Instant};

#[repr(C)]
struct DmaBufSyncFile {
    flags: u32,
    fd: i32,
}

#[repr(C)]
struct DmaBufSync {
    flags: u64,
}

const DMA_BUF_SYNC_READ: u32 = 1;
const DMA_BUF_SYNC_WRITE: u32 = 2;
const DMA_BUF_SYNC_END: u64 = 4;
const CPU_ACCESS_SYNC: rustix::ioctl::Opcode = rustix::ioctl::opcode::write::<DmaBufSync>(b'b', 0);
const EXPORT_SYNC_FILE: rustix::ioctl::Opcode =
    rustix::ioctl::opcode::read_write::<DmaBufSyncFile>(b'b', 2);
const IMPORT_SYNC_FILE: rustix::ioctl::Opcode =
    rustix::ioctl::opcode::write::<DmaBufSyncFile>(b'b', 3);

/// `DMA_BUF_IOCTL_EXPORT_SYNC_FILE(WRITE)`: a sync_file of every fence (readers and writers)
/// that must signal before the buffer may be written again.
pub fn fence_before_write(dmabuf: BorrowedFd<'_>) -> rustix::io::Result<OwnedFd> {
    let mut arg = DmaBufSyncFile {
        flags: DMA_BUF_SYNC_WRITE,
        fd: -1,
    };
    // SAFETY: the ioctl reads and writes exactly one `DmaBufSyncFile`; on success `fd` is a new fd we own.
    unsafe {
        rustix::ioctl::ioctl(
            dmabuf,
            rustix::ioctl::Updater::<EXPORT_SYNC_FILE, _>::new(&mut arg),
        )?;
        Ok(OwnedFd::from_raw_fd(arg.fd))
    }
}

/// `DMA_BUF_IOCTL_IMPORT_SYNC_FILE(WRITE)`: makes `fence` the dmabuf's write fence for implicit-sync readers.
pub fn attach_write_fence(dmabuf: BorrowedFd<'_>, fence: BorrowedFd<'_>) -> rustix::io::Result<()> {
    import_sync_file(dmabuf, fence, DMA_BUF_SYNC_WRITE)
}

/// `DMA_BUF_IOCTL_IMPORT_SYNC_FILE(READ)`: adds `fence` as a reader that later writers must wait for.
pub fn attach_read_fence(dmabuf: BorrowedFd<'_>, fence: BorrowedFd<'_>) -> rustix::io::Result<()> {
    import_sync_file(dmabuf, fence, DMA_BUF_SYNC_READ)
}

fn import_sync_file(
    dmabuf: BorrowedFd<'_>,
    fence: BorrowedFd<'_>,
    flags: u32,
) -> rustix::io::Result<()> {
    let arg = DmaBufSyncFile {
        flags,
        fd: fence.as_raw_fd(),
    };
    // SAFETY: the ioctl only reads one `DmaBufSyncFile`; the kernel takes its own reference to the fence.
    unsafe {
        rustix::ioctl::ioctl(
            dmabuf,
            rustix::ioctl::Setter::<IMPORT_SYNC_FILE, _>::new(arg),
        )
    }
}

/// `DMA_BUF_IOCTL_SYNC(START|WRITE)`: must precede CPU writes through an mmap of the dmabuf.
pub fn cpu_write_begin(dmabuf: BorrowedFd<'_>) -> rustix::io::Result<()> {
    cpu_access_sync(dmabuf, u64::from(DMA_BUF_SYNC_WRITE))
}

/// `DMA_BUF_IOCTL_SYNC(END|WRITE)`: ends the CPU write access opened by [`cpu_write_begin`].
pub fn cpu_write_end(dmabuf: BorrowedFd<'_>) -> rustix::io::Result<()> {
    cpu_access_sync(dmabuf, DMA_BUF_SYNC_END | u64::from(DMA_BUF_SYNC_WRITE))
}

fn cpu_access_sync(dmabuf: BorrowedFd<'_>, flags: u64) -> rustix::io::Result<()> {
    // SAFETY: the ioctl only reads one `DmaBufSync`.
    unsafe {
        rustix::ioctl::ioctl(
            dmabuf,
            rustix::ioctl::Setter::<CPU_ACCESS_SYNC, _>::new(DmaBufSync { flags }),
        )
    }
}

/// Blocks until every fd (sync_files) is readable, returning when each was first seen signaled.
/// Fails with `TIMEDOUT` if they have not all signaled within `timeout`.
pub fn signal_times(fds: &[BorrowedFd<'_>], timeout: Duration) -> rustix::io::Result<Vec<Instant>> {
    let deadline = Instant::now() + timeout;
    let mut seen: Vec<Option<Instant>> = vec![None; fds.len()];
    while seen.iter().any(Option::is_none) {
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Err(rustix::io::Errno::TIMEDOUT);
        }
        let open: Vec<usize> = (0..fds.len()).filter(|&i| seen[i].is_none()).collect();
        let mut pfds: Vec<_> = open
            .iter()
            .map(|&i| rustix::event::PollFd::new(&fds[i], rustix::event::PollFlags::IN))
            .collect();
        let ts = rustix::event::Timespec {
            tv_sec: left.as_secs() as i64,
            tv_nsec: left.subsec_nanos() as i64,
        };
        match rustix::event::poll(&mut pfds, Some(&ts)) {
            Ok(_) | Err(rustix::io::Errno::INTR) => {}
            Err(e) => return Err(e),
        }
        let now = Instant::now();
        for (p, &i) in pfds.iter().zip(&open) {
            if !p.revents().is_empty() {
                seen[i] = Some(now);
            }
        }
    }
    Ok(seen.into_iter().map(Option::unwrap).collect())
}

/// Whether a sync_file (or a dmabuf's implicit fences) has signaled, without blocking.
pub fn signaled(fd: BorrowedFd<'_>) -> bool {
    let mut fds = [rustix::event::PollFd::new(
        &fd,
        rustix::event::PollFlags::IN,
    )];
    let zero = rustix::event::Timespec {
        tv_sec: 0,
        tv_nsec: 0,
    };
    rustix::event::poll(&mut fds, Some(&zero))
        .map(|n| n == 1)
        .unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use std::os::fd::AsFd;

    // Values from <linux/dma-buf.h> as compiled by the kernel's _IOW/_IOWR.
    #[test]
    fn opcodes_match_the_kernel_uapi() {
        assert_eq!(CPU_ACCESS_SYNC, 0x4008_6200);
        assert_eq!(EXPORT_SYNC_FILE, 0xc008_6202);
        assert_eq!(IMPORT_SYNC_FILE, 0x4008_6203);
    }

    #[test]
    fn signal_times_reports_when_each_fd_became_ready() {
        let (r1, mut w1) = std::io::pipe().unwrap();
        let (r2, mut w2) = std::io::pipe().unwrap();
        let t0 = Instant::now();
        let writer = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(40));
            w2.write_all(b"x").unwrap();
            std::thread::sleep(Duration::from_millis(40));
            w1.write_all(b"x").unwrap();
        });
        let fd1: OwnedFd = r1.into();
        let fd2: OwnedFd = r2.into();
        let t = signal_times(&[fd1.as_fd(), fd2.as_fd()], Duration::from_secs(5)).unwrap();
        writer.join().unwrap();
        assert!(t[1] - t0 >= Duration::from_millis(35));
        assert!(t[0] - t[1] >= Duration::from_millis(35));
    }

    #[test]
    fn signal_times_times_out() {
        let (r, _w) = std::io::pipe().unwrap();
        let fd: OwnedFd = r.into();
        assert!(signal_times(&[fd.as_fd()], Duration::from_millis(30)).is_err());
    }
}

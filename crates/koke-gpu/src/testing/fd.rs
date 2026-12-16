// SPDX-License-Identifier: GPL-3.0-or-later
//! Counts the open fds of this process by kind, to detect fd leaks.

/// The number of open sync_file, dmabuf and memfd fds of this process.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FdHistogram {
    /// Open sync_files.
    pub sync_file: usize,
    /// Open dmabufs.
    pub dmabuf: usize,
    /// Open memfds.
    pub memfd: usize,
}

impl FdHistogram {
    /// Counts the fds open now (the targets of `/proc/self/fd`).
    ///
    /// # Panics
    /// If `/proc/self/fd` cannot be read.
    pub fn capture() -> Self {
        let mut histogram = Self::default();
        let entries = std::fs::read_dir("/proc/self/fd").expect("/proc/self/fd is readable");
        for entry in entries.flatten() {
            // An fd may close between listing and reading its link.
            let Ok(target) = std::fs::read_link(entry.path()) else {
                continue;
            };
            histogram.count(&target.to_string_lossy());
        }
        histogram
    }

    fn count(&mut self, target: &str) {
        if target == "anon_inode:sync_file" {
            self.sync_file += 1;
        } else if target.starts_with("/dmabuf:") || target == "anon_inode:dmabuf" {
            self.dmabuf += 1;
        } else if target.starts_with("/memfd:") {
            self.memfd += 1;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::FdHistogram;

    #[test]
    fn classifies_fd_link_targets() {
        let mut h = FdHistogram::default();
        for target in [
            "anon_inode:sync_file",
            "/dmabuf:",
            "anon_inode:dmabuf",
            "/memfd:kokewm-shm (deleted)",
            "/dev/dri/renderD128",
            "socket:[1234]",
        ] {
            h.count(target);
        }
        assert_eq!(
            h,
            FdHistogram {
                sync_file: 1,
                dmabuf: 2,
                memfd: 1
            }
        );
    }

    #[test]
    fn capture_sees_a_new_memfd() {
        let before = FdHistogram::capture();
        let memfd = rustix::fs::memfd_create("koke-gpu-fd-test", rustix::fs::MemfdFlags::CLOEXEC)
            .expect("memfd_create");
        let during = FdHistogram::capture();
        drop(memfd);
        assert_eq!(during.memfd, before.memfd + 1);
        assert_eq!(FdHistogram::capture(), before);
    }
}

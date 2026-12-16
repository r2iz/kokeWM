// SPDX-License-Identifier: GPL-3.0-or-later
//! A full fd table, for the tests of what happens at the open-file limit (EMFILE; judgment-log
//! 135, F4): the soft `RLIMIT_NOFILE` lowered just above the highest open fd, and every free
//! slot under it taken by a copy of /dev/null, so that the next fd the process would get (a
//! `dup`, an `open`, an fd a message carries in) fails. Only a test run alone in a process of
//! its own may fill its table (`own_process`); it makes every socket, memfd and epoll it needs
//! first. The limit and the slots are given back when the table is dropped.

use std::fs::File;
use std::os::fd::{AsFd, OwnedFd};

use rustix::io::Errno;
use rustix::process::{Resource, Rlimit, getrlimit, setrlimit};

use super::own_process;

/// The room the lowered soft limit leaves above the highest open fd, which the fill takes.
const ROOM: u64 = 64;

/// The process's fd table, full (see the module's doc).
pub(crate) struct FullFdTable {
    saved: Rlimit,
    fillers: Vec<OwnedFd>,
}

impl FullFdTable {
    /// Fills the table.
    ///
    /// # Panics
    /// Outside a test run alone in a process of its own, or if the table is not full after.
    pub(crate) fn fill() -> Self {
        assert!(
            own_process::alone_now(),
            "only a test run alone in a process of its own fills its fd table"
        );
        let saved = getrlimit(Resource::Nofile);
        let soft = highest_open_fd() + ROOM;
        setrlimit(
            Resource::Nofile,
            Rlimit {
                current: Some(soft),
                maximum: saved.maximum,
            },
        )
        .expect("the soft open-file limit lowered");
        let null = File::open("/dev/null").expect("/dev/null");
        let mut fillers = Vec::new();
        for _ in 0..soft {
            match null.as_fd().try_clone_to_owned() {
                Ok(fd) => fillers.push(fd),
                Err(e) if e.raw_os_error() == Some(Errno::MFILE.raw_os_error()) => break,
                Err(e) => panic!("a copy of /dev/null: {e}"),
            }
        }
        fillers.push(null.into());
        let table = Self { saved, fillers };
        assert_eq!(
            File::open("/dev/null")
                .map(drop)
                .map_err(|e| e.raw_os_error()),
            Err(Some(Errno::MFILE.raw_os_error())),
            "the fd table is full"
        );
        table
    }

    /// Gives `n` slots back, the limit staying lowered.
    ///
    /// # Panics
    /// If fewer than `n` slots were taken.
    pub(crate) fn free(&mut self, n: usize) {
        for _ in 0..n {
            self.fillers.pop().expect("a slot the fill took");
        }
    }
}

impl Drop for FullFdTable {
    fn drop(&mut self) {
        self.fillers.clear();
        if let Err(e) = setrlimit(Resource::Nofile, self.saved) {
            // A drop on a panic's way must not panic again.
            eprintln!("the soft open-file limit could not be given back: {e}");
        }
    }
}

/// The highest fd the process has open (the listing's own among them).
fn highest_open_fd() -> u64 {
    std::fs::read_dir("/proc/self/fd")
        .expect("/proc/self/fd")
        .filter_map(|entry| entry.ok()?.file_name().to_str()?.parse::<u64>().ok())
        .max()
        .expect("an open fd")
}

// SPDX-License-Identifier: GPL-3.0-or-later
//! A directory only the user can enter, held open so that what it names cannot be swapped.

use std::fs::{DirBuilder, File, OpenOptions};
use std::io::ErrorKind;
use std::os::fd::AsRawFd as _;
use std::os::unix::fs::{DirBuilderExt as _, MetadataExt as _, OpenOptionsExt as _};
use std::path::{Path, PathBuf};

use anyhow::{Context as _, ensure};

const O_NOFOLLOW_DIRECTORY: i32 = (rustix::fs::OFlags::NOFOLLOW
    .union(rustix::fs::OFlags::DIRECTORY)
    .bits()) as i32;

#[derive(Debug)]
pub(crate) struct PrivateDir(File);

impl PrivateDir {
    /// The directory at `path`, made if there is none.
    pub(crate) fn create(path: &Path) -> anyhow::Result<Self> {
        match DirBuilder::new().mode(0o700).create(path) {
            Err(e) if e.kind() != ErrorKind::AlreadyExists => {
                Err(e).with_context(|| format!("cannot make {}", path.display()))
            }
            _ => Self::open(path),
        }
    }

    /// The directory at `path`, refused if it is a symbolic link, another user's, or open to
    /// a group or others.
    pub(crate) fn open(path: &Path) -> anyhow::Result<Self> {
        let dir = OpenOptions::new()
            .read(true)
            .custom_flags(O_NOFOLLOW_DIRECTORY)
            .open(path)
            .with_context(|| format!("cannot open {}", path.display()))?;
        let found = dir.metadata()?;
        ensure!(
            found.uid() == rustix::process::geteuid().as_raw() && found.mode() & 0o077 == 0,
            "{} is not a private directory of this user's",
            path.display()
        );
        Ok(Self(dir))
    }

    /// The path of `name` in it, for as long as `self` lives. It is short whatever the
    /// directory's own path is, as a socket's address must be.
    pub(crate) fn entry(&self, name: &str) -> PathBuf {
        format!("/proc/self/fd/{}/{name}", self.0.as_raw_fd()).into()
    }
}

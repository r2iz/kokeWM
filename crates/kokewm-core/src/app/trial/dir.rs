// SPDX-License-Identifier: GPL-3.0-or-later
//! The trial directory (`<state>/trial`, ADR-027 decision 13): held by one process at a time
//! (`flock`, for as long as the process holds it), its files replaced whole and durably.
//!
//! The directories made for it (`trial/`, and the state directory if it was not there) are
//! made durably: each one's parent is synced after it is made.
//!
//! A write goes to a temporary file (`.<name>.tmp`), which is synced, renamed over the
//! file, and then the directory is synced: a crash leaves the old file or the new one, and
//! the new one survives a power cut once the write returned. A removal syncs the directory
//! too. A temporary file a crash left behind is removed when the directory is opened.

use std::fs::{self, DirBuilder, OpenOptions};
use std::io::{self, Write as _};
use std::os::fd::OwnedFd;
use std::os::unix::fs::{DirBuilderExt as _, OpenOptionsExt as _};
use std::path::{Path, PathBuf};

use rustix::fs::{FlockOperation, Mode, OFlags};

/// The directory's name in the state directory.
pub(super) const DIR: &str = "trial";

/// What a file operation did, in order (the tests read it).
#[cfg(test)]
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum FsOp {
    /// The temporary file of this file was written,
    Write(String),
    /// then synced,
    SyncFile(String),
    /// then renamed over this file.
    Rename(String),
    /// This file was removed.
    Remove(String),
    /// The directory was synced.
    SyncDir,
    /// The parent of this directory, which was made, was synced.
    SyncParent(String),
}

/// The directory cannot be held.
#[derive(Debug, thiserror::Error)]
pub(super) enum OpenError {
    #[error("cannot make the trial directory: {0}")]
    Create(io::Error),
    #[error("cannot open the trial directory: {0}")]
    Open(io::Error),
    #[error("another kokeWM holds the trial directory")]
    Held,
}

/// The trial directory, held: see the module documentation.
#[derive(Debug)]
pub(super) struct TrialDir {
    path: PathBuf,
    /// Holds the lock while it lives.
    dir: OwnedFd,
    /// What was done to the files.
    #[cfg(test)]
    ops: std::cell::RefCell<Vec<FsOp>>,
}

/// The temporary file of `name`.
fn temporary(name: &str) -> String {
    format!(".{name}.tmp")
}

/// Syncs the directory that holds `dir` (the current one for a relative name alone).
fn sync_parent(dir: &Path) -> io::Result<()> {
    let parent = match dir.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => parent,
        _ => Path::new("."),
    };
    let fd = rustix::fs::open(
        parent,
        OFlags::RDONLY | OFlags::DIRECTORY | OFlags::CLOEXEC,
        Mode::empty(),
    )?;
    rustix::fs::fsync(&fd)?;
    Ok(())
}

impl TrialDir {
    /// Makes (`0700`, with its parents) and holds `state`'s trial directory, and removes the
    /// temporary files a crash left there.
    pub(super) fn open(state: &Path) -> Result<Self, OpenError> {
        let path = state.join(DIR);
        let made: Vec<PathBuf> = path
            .ancestors()
            .take_while(|dir| !dir.as_os_str().is_empty() && !dir.exists())
            .map(Path::to_path_buf)
            .collect();
        DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(&path)
            .map_err(OpenError::Create)?;
        // What was made survives a power cut once its parent is synced, from the top down
        // (CP-M4-2 K3-02).
        for dir in made.iter().rev() {
            sync_parent(dir).map_err(OpenError::Create)?;
        }
        let dir = rustix::fs::open(
            &path,
            OFlags::RDONLY | OFlags::DIRECTORY | OFlags::CLOEXEC,
            Mode::empty(),
        )
        .map_err(|e| OpenError::Open(e.into()))?;
        match rustix::fs::flock(&dir, FlockOperation::NonBlockingLockExclusive) {
            Ok(()) => {}
            Err(rustix::io::Errno::WOULDBLOCK) => return Err(OpenError::Held),
            Err(e) => return Err(OpenError::Open(e.into())),
        }
        let held = Self {
            path,
            dir,
            #[cfg(test)]
            ops: std::cell::RefCell::new(
                made.iter()
                    .rev()
                    .map(|dir| {
                        FsOp::SyncParent(
                            dir.file_name()
                                .map(|name| name.to_string_lossy().into_owned())
                                .unwrap_or_default(),
                        )
                    })
                    .collect(),
            ),
        };
        for name in held.names().map_err(OpenError::Open)? {
            if name.starts_with('.') && name.ends_with(".tmp") {
                held.unlink(&name).map_err(OpenError::Open)?;
            }
        }
        Ok(held)
    }

    /// The names of the files in the directory (those that are no UTF-8 are not kokeWM's).
    pub(super) fn names(&self) -> io::Result<Vec<String>> {
        let mut names = Vec::new();
        for entry in fs::read_dir(&self.path)? {
            if let Ok(name) = entry?.file_name().into_string() {
                names.push(name);
            }
        }
        names.sort();
        Ok(names)
    }

    /// The content of file `name`, or `None` if there is none.
    pub(super) fn read(&self, name: &str) -> io::Result<Option<Vec<u8>>> {
        match fs::read(self.path.join(name)) {
            Ok(bytes) => Ok(Some(bytes)),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e),
        }
    }

    /// Replaces file `name` with `text`, durably (see the module documentation).
    pub(super) fn write(&self, name: &str, text: &str) -> io::Result<()> {
        let tmp = temporary(name);
        let tmp_path = self.path.join(&tmp);
        let written = (|| -> io::Result<()> {
            let mut file = OpenOptions::new()
                .write(true)
                .create(true)
                .truncate(true)
                .mode(0o600)
                // Never written through a symbolic link.
                .custom_flags(OFlags::NOFOLLOW.bits() as i32)
                .open(&tmp_path)?;
            file.write_all(text.as_bytes())?;
            #[cfg(test)]
            self.op(FsOp::Write(name.into()));
            file.sync_all()?;
            #[cfg(test)]
            self.op(FsOp::SyncFile(name.into()));
            fs::rename(&tmp_path, self.path.join(name))?;
            #[cfg(test)]
            self.op(FsOp::Rename(name.into()));
            Ok(())
        })();
        if written.is_err() {
            let _ = fs::remove_file(&tmp_path);
        }
        written?;
        self.sync()
    }

    /// Removes file `name` (none is no error), durably.
    pub(super) fn remove(&self, name: &str) -> io::Result<()> {
        self.unlink(name)?;
        self.sync()
    }

    /// What was done to the files since the last call.
    #[cfg(test)]
    pub(super) fn take_ops(&self) -> Vec<FsOp> {
        self.ops.take()
    }

    /// Another descriptor of the held directory's open file, which holds its lock as long as
    /// it lives: what a child forked by another thread has until it execs.
    #[cfg(test)]
    pub(super) fn lock_copy(&self) -> OwnedFd {
        self.dir
            .try_clone()
            .expect("a copy of the directory's descriptor")
    }

    fn unlink(&self, name: &str) -> io::Result<()> {
        match fs::remove_file(self.path.join(name)) {
            Ok(()) => {
                #[cfg(test)]
                self.op(FsOp::Remove(name.into()));
                Ok(())
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(e),
        }
    }

    fn sync(&self) -> io::Result<()> {
        rustix::fs::fsync(&self.dir)?;
        #[cfg(test)]
        self.op(FsOp::SyncDir);
        Ok(())
    }

    #[cfg(test)]
    fn op(&self, op: FsOp) {
        self.ops.borrow_mut().push(op);
    }
}

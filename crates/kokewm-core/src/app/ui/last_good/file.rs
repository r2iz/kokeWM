// SPDX-License-Identifier: GPL-3.0-or-later
//! The copy's file, `<state>/ui/last-good.bin` (ADR-031 decision 42), replaced whole and
//! durably, as the trial directory's files are (ADR-027 decision 13). The declared copy of
//! version 4 is another such file, `<state>/declared/last-good.bin` (m7-plan 4.8:
//! [`CopyFile::open_at`]).
//!
//! | Step | |
//! |---|---|
//! | open | makes `<state>/ui` (`0700`, with its parents; each one made, its parent synced), checks that kokeWM may write in it, and removes the temporary files of processes that are gone |
//! | write | a temporary file of this process (`.last-good.bin.<pid>.tmp`, `0600`, never through a symbolic link), synced, renamed over the copy, then the directory synced: a crash leaves the old copy or the new one, and the new one survives a power cut once the write returned |
//! | read | the copy, or none; one over the cap is not read |
//!
//! Two kokeWM processes of the same state directory each write a temporary file of their
//! own; the copy is the last one renamed.

use std::fs::{self, DirBuilder, OpenOptions};
use std::io::{self, Read as _, Write as _};
use std::os::fd::OwnedFd;
use std::os::unix::fs::{DirBuilderExt as _, OpenOptionsExt as _};
use std::path::{Path, PathBuf};

use rustix::fs::{Access, Mode, OFlags};

/// The directory's name in the state directory.
const DIR: &str = "ui";
/// The copy's name in it.
pub(crate) const NAME: &str = "last-good.bin";

/// Where a copy is: its directory in the state directory and its name in that.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) struct CopyPlace {
    /// The directory's name in the state directory.
    pub(crate) dir: &'static str,
    /// The file's name in it.
    pub(crate) name: &'static str,
}

impl CopyPlace {
    /// The UI's copy (M6's, the contract's stage 3).
    pub(crate) const UI: Self = Self {
        dir: DIR,
        name: NAME,
    };
}

/// What a file operation did, in order (the tests read it).
#[cfg(test)]
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum FsOp {
    /// The temporary file was written,
    Write,
    /// then synced,
    SyncFile,
    /// then renamed over the copy.
    Rename,
    /// The directory was synced.
    SyncDir,
    /// The parent of this directory, which was made, was synced.
    SyncParent(String),
}

/// The copy's directory, writable: see the module documentation.
#[derive(Debug)]
pub(crate) struct CopyFile {
    path: PathBuf,
    name: &'static str,
    dir: OwnedFd,
    #[cfg(test)]
    ops: std::sync::Mutex<Vec<FsOp>>,
    /// What the next write does before its rename (the tests stop it there: I3-2).
    #[cfg(test)]
    before_rename: std::sync::Mutex<BeforeRename>,
}

/// What a write does before its rename (see [`CopyFile::before_the_next_rename`]).
#[cfg(test)]
#[derive(Default)]
struct BeforeRename(Option<Box<dyn FnOnce() + Send>>);

#[cfg(test)]
impl std::fmt::Debug for BeforeRename {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(if self.0.is_some() { "a stop" } else { "none" })
    }
}

/// The temporary file of process `pid` for the copy `copy`.
fn temporary(copy: &str, pid: u32) -> String {
    format!(".{copy}.{pid}.tmp")
}

/// The process whose temporary file of the copy `copy` `name` is, if it is one.
fn temporary_of(copy: &str, name: &str) -> Option<u32> {
    name.strip_prefix(&format!(".{copy}."))?
        .strip_suffix(".tmp")?
        .parse()
        .ok()
}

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

impl CopyFile {
    /// Makes and opens `state`'s copy directory, if kokeWM may write in it.
    pub(crate) fn open(state: &Path) -> io::Result<Self> {
        Self::open_at(state, CopyPlace::UI)
    }

    /// Makes and opens the directory of the copy at `place` in `state`, if kokeWM may write in
    /// it.
    pub(crate) fn open_at(state: &Path, place: CopyPlace) -> io::Result<Self> {
        let path = state.join(place.dir);
        let made: Vec<PathBuf> = path
            .ancestors()
            .take_while(|dir| !dir.as_os_str().is_empty() && !dir.exists())
            .map(Path::to_path_buf)
            .collect();
        DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(&path)?;
        for dir in made.iter().rev() {
            sync_parent(dir)?;
        }
        rustix::fs::access(&path, Access::WRITE_OK | Access::EXEC_OK)?;
        let dir = rustix::fs::open(
            &path,
            OFlags::RDONLY | OFlags::DIRECTORY | OFlags::CLOEXEC,
            Mode::empty(),
        )?;
        let file = Self {
            path,
            name: place.name,
            dir,
            #[cfg(test)]
            ops: std::sync::Mutex::new(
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
            #[cfg(test)]
            before_rename: std::sync::Mutex::default(),
        };
        for entry in fs::read_dir(&file.path)? {
            let Ok(name) = entry?.file_name().into_string() else {
                continue;
            };
            if let Some(pid) = temporary_of(place.name, &name)
                && (pid == std::process::id() || !Path::new("/proc").join(pid.to_string()).exists())
            {
                let _ = fs::remove_file(file.path.join(&name));
            }
        }
        Ok(file)
    }

    /// The copy, or `None` if there is none; one of more than `max` bytes is an error.
    pub(crate) fn read(&self, max: u64) -> io::Result<Option<Vec<u8>>> {
        let file = match OpenOptions::new()
            .read(true)
            // A FIFO in its place is not waited for.
            .custom_flags((OFlags::NOFOLLOW | OFlags::NONBLOCK).bits() as i32)
            .open(self.path.join(self.name))
        {
            Ok(file) => file,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(e),
        };
        let mut bytes = Vec::new();
        file.take(max + 1).read_to_end(&mut bytes)?;
        if bytes.len() as u64 > max {
            return Err(io::Error::other(format!("a copy of more than {max} bytes")));
        }
        Ok(Some(bytes))
    }

    /// Replaces the copy with `bytes`, durably (the module's table).
    pub(crate) fn write(&self, bytes: &[u8]) -> io::Result<()> {
        let tmp_path = self.path.join(temporary(self.name, std::process::id()));
        let written = (|| -> io::Result<()> {
            let mut file = OpenOptions::new()
                .write(true)
                .create(true)
                .truncate(true)
                .mode(0o600)
                .custom_flags(OFlags::NOFOLLOW.bits() as i32)
                .open(&tmp_path)?;
            file.write_all(bytes)?;
            self.op_write();
            file.sync_all()?;
            self.op_sync_file();
            self.before_rename();
            fs::rename(&tmp_path, self.path.join(self.name))?;
            self.op_rename();
            Ok(())
        })();
        if written.is_err() {
            let _ = fs::remove_file(&tmp_path);
        }
        written?;
        rustix::fs::fsync(&self.dir)?;
        self.op_sync_dir();
        Ok(())
    }

    /// The next write runs `stop` after it synced its temporary file, before the rename (a
    /// panic there is kokeWM gone in the middle of the write).
    #[cfg(test)]
    pub(crate) fn before_the_next_rename(&self, stop: impl FnOnce() + Send + 'static) {
        self.before_rename.lock().expect("not poisoned").0 = Some(Box::new(stop));
    }

    /// What was done to the files since the last call.
    #[cfg(test)]
    pub(crate) fn take_ops(&self) -> Vec<FsOp> {
        std::mem::take(&mut *self.ops.lock().expect("not poisoned"))
    }

    #[cfg(test)]
    fn op(&self, op: FsOp) {
        self.ops.lock().expect("not poisoned").push(op);
    }

    fn op_write(&self) {
        #[cfg(test)]
        self.op(FsOp::Write);
    }

    fn op_sync_file(&self) {
        #[cfg(test)]
        self.op(FsOp::SyncFile);
    }

    fn op_rename(&self) {
        #[cfg(test)]
        self.op(FsOp::Rename);
    }

    fn before_rename(&self) {
        #[cfg(test)]
        {
            let stop = self.before_rename.lock().expect("not poisoned").0.take();
            if let Some(stop) = stop {
                stop();
            }
        }
    }

    fn op_sync_dir(&self) {
        #[cfg(test)]
        self.op(FsOp::SyncDir);
    }
}

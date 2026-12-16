// SPDX-License-Identifier: GPL-3.0-or-later
//! Copying a module into a hidden directory beside its place, and putting it there at once
//! (`renameat2(RENAME_NOREPLACE)`): a module is never seen half copied, and never replaces
//! what appeared in its place meanwhile.

use std::collections::BTreeMap;
use std::fs::{self, DirBuilder, File, OpenOptions};
use std::io::{self, Read as _, Write as _};
use std::os::unix::fs::{DirBuilderExt as _, OpenOptionsExt as _};
use std::path::{Path, PathBuf};

use rustix::fs::{CWD, OFlags, RenameFlags, renameat_with};
use sha2::{Digest as _, Sha256};

use super::{DefaultsError, io_error};

/// How many names a hidden directory is tried under before giving up.
const TRIES: u32 = 64;

/// A module copied into a hidden directory of the directory it goes in, not yet in place.
/// Dropping it removes the hidden directory (and the copy, unless it was placed).
#[derive(Debug)]
pub(super) struct Staged {
    /// The hidden directory.
    tmp: PathBuf,
    /// The directory the module goes in, and its name there.
    dir: PathBuf,
    name: String,
    files: BTreeMap<String, String>,
}

/// Copies `src` (a regular file, or a directory of regular files and directories) into a
/// new hidden directory of `dir`, as `name`. Fails on anything else in `src` (a FIFO, a
/// socket, a device, a link), and when `dir` cannot be written.
pub(super) fn stage(src: &Path, dir: &Path, name: &str) -> Result<Staged, DefaultsError> {
    let tmp = hidden_dir(dir, name)?;
    let mut staged = Staged {
        tmp,
        dir: dir.to_owned(),
        name: name.to_owned(),
        files: BTreeMap::new(),
    };
    let to = staged.tmp.join(name);
    copy_entry(src, &to, Path::new(name), &mut staged.files)?;
    Ok(staged)
}

impl Staged {
    /// Puts the copy in its place: `false` (and the copy dropped) when something of its
    /// name is there, whatever it is.
    pub(super) fn place(self) -> Result<bool, DefaultsError> {
        let to = self.dir.join(&self.name);
        match renameat_with(
            CWD,
            self.tmp.join(&self.name),
            CWD,
            &to,
            RenameFlags::NOREPLACE,
        ) {
            Ok(()) => {}
            Err(rustix::io::Errno::EXIST) => return Ok(false),
            Err(e) => return Err(io_error(&to, e.into())),
        }
        File::open(&self.dir)
            .and_then(|dir| dir.sync_all())
            .map_err(|e| io_error(&self.dir, e))?;
        Ok(true)
    }

    /// The copy, until it is placed.
    pub(super) fn path(&self) -> PathBuf {
        self.tmp.join(&self.name)
    }

    /// The files copied: their paths under the directory the module goes in, and the
    /// sha256 of each (lowercase hex).
    pub(super) fn files(&self) -> &BTreeMap<String, String> {
        &self.files
    }
}

impl Drop for Staged {
    fn drop(&mut self) {
        if let Err(e) = fs::remove_dir_all(&self.tmp) {
            tracing::warn!(dir = %self.tmp.display(), %e, "cannot remove a copy left over");
        }
    }
}

/// A new directory of `dir` for a copy of `name`, hidden and of the owner's only.
fn hidden_dir(dir: &Path, name: &str) -> Result<PathBuf, DefaultsError> {
    let pid = std::process::id();
    for n in 0..TRIES {
        let tmp = dir.join(format!(".{name}.kokewm-{pid}-{n}"));
        match DirBuilder::new().mode(0o700).create(&tmp) {
            Ok(()) => return Ok(tmp),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(io_error(&tmp, e)),
        }
    }
    Err(io_error(
        dir,
        io::Error::new(io::ErrorKind::AlreadyExists, "no free name for a copy"),
    ))
}

/// Copies the entry `src` to `to` (which is not there), whose path under the destination is
/// `rel`, noting each file's sha256 in `files`.
fn copy_entry(
    src: &Path,
    to: &Path,
    rel: &Path,
    files: &mut BTreeMap<String, String>,
) -> Result<(), DefaultsError> {
    let kind = fs::symlink_metadata(src)
        .map_err(|e| io_error(src, e))?
        .file_type();
    if kind.is_file() {
        let key = rel.to_str().ok_or_else(|| DefaultsError::Unsupported {
            path: src.to_owned(),
        })?;
        files.insert(key.to_owned(), copy_file(src, to)?);
        Ok(())
    } else if kind.is_dir() {
        fs::create_dir(to).map_err(|e| io_error(to, e))?;
        let mut names = Vec::new();
        for entry in fs::read_dir(src).map_err(|e| io_error(src, e))? {
            names.push(entry.map_err(|e| io_error(src, e))?.file_name());
        }
        names.sort();
        for name in names {
            copy_entry(&src.join(&name), &to.join(&name), &rel.join(&name), files)?;
        }
        Ok(())
    } else {
        Err(DefaultsError::Unsupported {
            path: src.to_owned(),
        })
    }
}

/// Copies the regular file `src` to the new file `to` (made as the umask says, whatever the
/// original's mode), synced: its sha256.
fn copy_file(src: &Path, to: &Path) -> Result<String, DefaultsError> {
    // Not followed, and without blocking: what was a regular file a moment ago may not be.
    let mut from = OpenOptions::new()
        .read(true)
        .custom_flags((OFlags::NOFOLLOW | OFlags::NONBLOCK).bits().cast_signed())
        .open(src)
        .map_err(|e| match e.raw_os_error() {
            Some(code) if code == rustix::io::Errno::LOOP.raw_os_error() => {
                DefaultsError::Unsupported {
                    path: src.to_owned(),
                }
            }
            _ => io_error(src, e),
        })?;
    if !from.metadata().map_err(|e| io_error(src, e))?.is_file() {
        return Err(DefaultsError::Unsupported {
            path: src.to_owned(),
        });
    }
    let mut out = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o666)
        .custom_flags(OFlags::NOFOLLOW.bits().cast_signed())
        .open(to)
        .map_err(|e| io_error(to, e))?;
    let mut sha = Sha256::new();
    let mut buf = vec![0; 64 * 1024];
    loop {
        let n = match from.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => n,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(io_error(src, e)),
        };
        sha.update(&buf[..n]);
        out.write_all(&buf[..n]).map_err(|e| io_error(to, e))?;
    }
    out.sync_all().map_err(|e| io_error(to, e))?;
    Ok(sha.finalize().iter().map(|b| format!("{b:02x}")).collect())
}

// SPDX-License-Identifier: GPL-3.0-or-later
//! The sessions' directories, `$XDG_RUNTIME_DIR/kokewm-agent-sessions/<ID>/`.
//!
//! A session lives as long as its supervisor holds the lock file in its directory, so that
//! no recorded process number is ever trusted. Making, listing and clearing directories
//! happens under the lock of the directory above them.

use std::fmt;
use std::fs::{self, DirBuilder, File, OpenOptions, TryLockError};
use std::io;
use std::os::unix::fs::{DirBuilderExt as _, MetadataExt as _, OpenOptionsExt as _};
use std::path::{Path, PathBuf};

use rustix::process::getuid;
use rustix::rand::{GetRandomFlags, getrandom};

use super::{Result, SessionError};

const BASE: &str = "kokewm-agent-sessions";
const LOCK: &str = "lock";
/// The socket of the agent protocol, and the supervisor's own.
pub(super) const AGENT: &str = "agent.sock";
pub(super) const CONTROL: &str = "control.sock";
const MAX_SESSIONS: usize = 4;

/// A session's name: 128 random bits in lowercase hexadecimal. It tells sessions apart; it
/// is no secret from the user's other processes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct SessionId(String);

impl SessionId {
    pub(super) fn parse(text: &str) -> Option<Self> {
        (text.len() == 32 && text.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')))
            .then(|| Self(text.to_owned()))
    }

    fn random() -> io::Result<Self> {
        let mut bytes = [0_u8; 16];
        if getrandom(&mut bytes, GetRandomFlags::empty())? != bytes.len() {
            return Err(io::Error::other("no random bytes"));
        }
        Ok(Self(bytes.iter().map(|b| format!("{b:02x}")).collect()))
    }
}

impl fmt::Display for SessionId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// A live session's directory; dropping it removes the directory and lets go of its lock.
#[derive(Debug)]
pub(super) struct SessionDir {
    pub(super) id: SessionId,
    pub(super) path: PathBuf,
    _lock: File,
}

impl Drop for SessionDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

/// The directory of the session `id`, whether it is there or not.
pub(super) fn path(id: &SessionId) -> Result<PathBuf> {
    Ok(base()?.join(&id.0))
}

fn base() -> Result<PathBuf> {
    std::env::var_os("XDG_RUNTIME_DIR")
        .map(PathBuf::from)
        .filter(|dir| dir.is_absolute())
        .map(|dir| dir.join(BASE))
        .ok_or_else(|| SessionError::start("XDG_RUNTIME_DIR is not an absolute path"))
}

/// Makes a new session's directory, unless enough sessions are live.
pub(super) fn create() -> Result<SessionDir> {
    create_in(&base()?)
}

/// The live sessions. The directories of dead ones are removed.
pub(super) fn live() -> Result<Vec<SessionId>> {
    live_in(&base()?)
}

pub(super) fn live_in(base: &Path) -> Result<Vec<SessionId>> {
    if !base.exists() {
        return Ok(Vec::new());
    }
    let _held = hold(base).map_err(SessionError::start)?;
    sweep(base).map_err(SessionError::start)
}

pub(super) fn create_in(base: &Path) -> Result<SessionDir> {
    let _held = hold(base).map_err(|e| {
        SessionError::start(format!("cannot use {} for sessions: {e}", base.display()))
    })?;
    if sweep(base).map_err(SessionError::start)?.len() >= MAX_SESSIONS {
        return Err(SessionError::new(
            "limit",
            format!("{MAX_SESSIONS} sessions are running already"),
        ));
    }
    let made = (|| {
        let id = SessionId::random()?;
        let path = base.join(&id.0);
        private_dir(&path)?;
        let lock = lock_file(&path)?;
        lock.lock()?;
        Ok::<_, io::Error>(SessionDir {
            id,
            path,
            _lock: lock,
        })
    })();
    made.map_err(SessionError::start)
}

/// The lock over all sessions, in `base`, which is made if it is not there.
fn hold(base: &Path) -> io::Result<File> {
    match private_dir(base) {
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
        made => made?,
    }
    let meta = fs::symlink_metadata(base)?;
    if !meta.is_dir() || meta.uid() != getuid().as_raw() || meta.mode() & 0o077 != 0 {
        return Err(io::Error::other(
            "it is not a private directory of this user's",
        ));
    }
    let lock = lock_file(base)?;
    lock.lock()?;
    Ok(lock)
}

pub(super) fn private_dir(path: &Path) -> io::Result<()> {
    DirBuilder::new().mode(0o700).create(path)
}

fn lock_file(dir: &Path) -> io::Result<File> {
    OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(false)
        .mode(0o600)
        .custom_flags(rustix::fs::OFlags::NOFOLLOW.bits() as i32)
        .open(dir.join(LOCK))
}

/// With the lock over all sessions held: removes the dead ones' directories and returns the
/// live ones. Anything else in the directory is left alone.
fn sweep(base: &Path) -> io::Result<Vec<SessionId>> {
    let mut live = Vec::new();
    for entry in fs::read_dir(base)? {
        let entry = entry?;
        let Some(id) = entry.file_name().to_str().and_then(SessionId::parse) else {
            continue;
        };
        let path = entry.path();
        let Ok(meta) = fs::symlink_metadata(&path) else {
            continue;
        };
        if !meta.is_dir() || meta.uid() != getuid().as_raw() {
            continue;
        }
        match lock_file(&path).map(|lock| lock.try_lock()) {
            Ok(Err(TryLockError::WouldBlock)) => live.push(id),
            Ok(Ok(())) => {
                let _ = fs::remove_dir_all(&path);
            }
            // One that is going away, or whose lock is not a file: neither ours to use.
            Ok(Err(TryLockError::Error(_))) | Err(_) => {}
        }
    }
    Ok(live)
}

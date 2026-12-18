// SPDX-License-Identifier: GPL-3.0-or-later AND MIT
//
// Ported from Smithay (commit 928d4a9, src/xwayland/x11_sockets.rs) and changed as m2-plan
// 3.37 rules. Smithay's notice:
//
// MIT License
//
// Copyright (c) 2017 Victor Berger and Victoria Brekenfeld
//
// Permission is hereby granted, free of charge, to any person obtaining a copy
// of this software and associated documentation files (the "Software"), to deal
// in the Software without restriction, including without limitation the rights
// to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
// copies of the Software, and to permit persons to whom the Software is
// furnished to do so, subject to the following conditions:
//
// The above copyright notice and this permission notice shall be included in all
// copies or substantial portions of the Software.
//
// THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
// IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
// FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
// AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
// LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
// OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
// SOFTWARE.

//! The listening sockets of an X display (m2-plan 3.37): for the first free number of a
//! range, a lock file `.X<n>-lock`, an abstract socket `@<base>/.X11-unix/X<n>` and a socket
//! file `.X11-unix/X<n>`, each listening, close-on-exec and non-blocking.
//!
//! What belongs to another X server is left alone (where Smithay's original removed the
//! socket file unconditionally):
//! - the abstract name is bound first, and a number whose name is taken is skipped;
//! - a lock file whose process lives (or that cannot be read) skips the number; one whose
//!   process is gone is removed and taken;
//! - a socket file is removed only when `connect()` to it is refused (nothing listens); one
//!   that answers skips the number.
//!
//! A file is removed only while it is the file that was judged, known by its inode (a lock
//! by the fd it was read through): one another X server put in its place since stays, and
//! the number is skipped then. (Between that check and the unlink a short window stays, as
//! in every X server's take-over; the abstract name is what decides.)
//!
//! Dropping the sockets removes the socket file and the lock file they created, each only
//! while it is still the file they created.

use std::fs::{self, DirBuilder, File, OpenOptions};
use std::io::{self, Read as _, Write as _};
use std::ops::RangeInclusive;
use std::os::fd::{AsFd, BorrowedFd, OwnedFd};
use std::os::unix::fs::{DirBuilderExt as _, FileTypeExt as _, MetadataExt as _};
use std::os::unix::fs::{OpenOptionsExt as _, PermissionsExt as _};
use std::path::{Path, PathBuf};

use rustix::io::Errno;
use rustix::net::{AddressFamily, SocketAddrUnix, SocketFlags, SocketType};

use super::XwaylandError;

/// The directory of the socket files, in [`XSocketPlace::dir`].
const SOCKET_DIR: &str = ".X11-unix";
/// The mode of a socket directory this creates: X's, sticky and open to every user.
const SOCKET_DIR_MODE: u32 = 0o1777;
/// The mode of a lock file (Xorg's).
const LOCK_MODE: u32 = 0o444;
/// The length of a lock file's content: the pid, right-aligned in 10 columns, and `\n`.
const LOCK_LEN: usize = 11;
/// The connections that may wait on a socket before the satellite accepts them.
const BACKLOG: i32 = 128;

/// Where an X display's sockets and lock file are, and which display numbers may be taken.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct XSocketPlace {
    /// The directory of the socket directory `.X11-unix` and of the lock files
    /// `.X<n>-lock`: `/tmp`.
    pub(crate) dir: PathBuf,
    /// The base of the abstract names `@<base>/.X11-unix/X<n>`: `/tmp`, where X clients
    /// look first.
    pub(crate) abstract_base: PathBuf,
    /// The display numbers tried, in order.
    pub(crate) displays: RangeInclusive<u32>,
}

impl XSocketPlace {
    /// The display numbers tried unless told otherwise (Smithay's).
    pub(crate) const STANDARD_DISPLAYS: RangeInclusive<u32> = 0..=32;
    /// Where X servers put them.
    const STANDARD_DIR: &str = "/tmp";

    fn lock_path(&self, display: u32) -> PathBuf {
        self.dir.join(format!(".X{display}-lock"))
    }

    fn socket_path(&self, display: u32) -> PathBuf {
        self.dir.join(SOCKET_DIR).join(format!("X{display}"))
    }

    fn abstract_name(&self, display: u32) -> PathBuf {
        self.abstract_base
            .join(SOCKET_DIR)
            .join(format!("X{display}"))
    }
}

impl Default for XSocketPlace {
    /// Where X servers put them, with the [standard](Self::STANDARD_DISPLAYS) numbers.
    fn default() -> Self {
        Self {
            dir: Self::STANDARD_DIR.into(),
            abstract_base: Self::STANDARD_DIR.into(),
            displays: Self::STANDARD_DISPLAYS,
        }
    }
}

/// The listening sockets of an X display: see the module documentation.
#[derive(Debug)]
pub(crate) struct X11Sockets {
    display: u32,
    abstract_socket: OwnedFd,
    file_socket: OwnedFd,
    /// The socket file and the lock file, as created.
    created: [KnownFile; 2],
}

impl X11Sockets {
    /// Takes the first free display number of `place`, creating its socket directory if
    /// there is none.
    pub(crate) fn open(place: &XSocketPlace) -> Result<Self, XwaylandError> {
        let socket_dir = place.dir.join(SOCKET_DIR);
        create_socket_dir(&socket_dir).map_err(|source| XwaylandError::SocketDir {
            path: socket_dir,
            source,
        })?;
        for number in place.displays.clone() {
            match Self::open_display(place, number) {
                Ok(sockets) => return Ok(sockets),
                Err(taken) => tracing::debug!(number, %taken, "skipping an X display"),
            }
        }
        Err(XwaylandError::NoFreeDisplay {
            first: *place.displays.start(),
            last: *place.displays.end(),
        })
    }

    /// Takes `display`: its abstract name first, then its lock, then its socket file.
    fn open_display(place: &XSocketPlace, display: u32) -> Result<Self, Taken> {
        let abstract_socket = listen_abstract(&place.abstract_name(display))?;
        let lock = take_lock(&place.lock_path(display))?;
        let (file_socket, socket_file) = match listen_file(&place.socket_path(display)) {
            Ok(listening) => listening,
            Err(taken) => {
                lock.remove();
                return Err(taken);
            }
        };
        Ok(Self {
            display,
            abstract_socket,
            file_socket,
            created: [socket_file, lock],
        })
    }

    /// The display number.
    pub(crate) fn display(&self) -> u32 {
        self.display
    }

    /// The listening sockets: the abstract one, then the file's.
    pub(crate) fn listeners(&self) -> [BorrowedFd<'_>; 2] {
        [self.abstract_socket.as_fd(), self.file_socket.as_fd()]
    }
}

impl Drop for X11Sockets {
    fn drop(&mut self) {
        for file in &self.created {
            file.remove();
        }
    }
}

/// Why a display number was skipped.
#[derive(Debug, thiserror::Error)]
enum Taken {
    #[error("its abstract name is taken")]
    AbstractName,
    #[error("its lock file belongs to a live process or cannot be read")]
    Locked,
    #[error("an X server listens on its socket file")]
    Listening,
    #[error("its socket path holds a file that is no socket")]
    NoSocket,
    #[error(transparent)]
    Io(#[from] io::Error),
}

impl From<Errno> for Taken {
    fn from(errno: Errno) -> Self {
        Self::Io(errno.into())
    }
}

/// A file at a path, known by its inode: one this created, or one it judged.
#[derive(Debug)]
struct KnownFile {
    path: PathBuf,
    dev: u64,
    ino: u64,
    // Keep the inode from being reused after unlink. The listener pins its own socket.
    _lock: Option<File>,
}

impl KnownFile {
    fn lock(path: &Path, file: File) -> io::Result<Self> {
        let meta = file.metadata()?;
        Ok(Self {
            _lock: Some(file),
            ..Self::of(path, &meta)
        })
    }

    /// The file now at `path`.
    fn at(path: &Path) -> io::Result<Self> {
        Ok(Self::of(path, &fs::symlink_metadata(path)?))
    }

    /// The file at `path` that `meta` describes (read through an fd of it, say).
    fn of(path: &Path, meta: &fs::Metadata) -> Self {
        Self {
            path: path.to_owned(),
            dev: meta.dev(),
            ino: meta.ino(),
            _lock: None,
        }
    }

    /// Removes the file if it is still the one at its path.
    fn remove(&self) {
        let same = fs::symlink_metadata(&self.path)
            .is_ok_and(|meta| meta.dev() == self.dev && meta.ino() == self.ino);
        if !same {
            tracing::debug!(
                path = %self.path.display(),
                "not removing a file that replaced the one known"
            );
            return;
        }
        if let Err(e) = fs::remove_file(&self.path) {
            tracing::warn!(path = %self.path.display(), %e, "cannot remove an X display's file");
        }
    }
}

/// Creates `dir` as X does (sticky, open to every user) unless it exists.
fn create_socket_dir(dir: &Path) -> io::Result<()> {
    match DirBuilder::new().mode(SOCKET_DIR_MODE).create(dir) {
        // The mode was masked by the umask.
        Ok(()) => fs::set_permissions(dir, fs::Permissions::from_mode(SOCKET_DIR_MODE)),
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => Ok(()),
        Err(e) => Err(e),
    }
}

/// A Unix stream socket as the listeners are: close-on-exec and non-blocking.
fn new_socket() -> Result<OwnedFd, Errno> {
    rustix::net::socket_with(
        AddressFamily::UNIX,
        SocketType::STREAM,
        SocketFlags::CLOEXEC | SocketFlags::NONBLOCK,
        None,
    )
}

/// Listens on the abstract name `name`, unless another socket has it.
fn listen_abstract(name: &Path) -> Result<OwnedFd, Taken> {
    let addr = SocketAddrUnix::new_abstract_name(name.as_os_str().as_encoded_bytes())?;
    let socket = new_socket()?;
    match rustix::net::bind(&socket, &addr) {
        Ok(()) => {}
        Err(Errno::ADDRINUSE) => return Err(Taken::AbstractName),
        Err(e) => return Err(e.into()),
    }
    rustix::net::listen(&socket, BACKLOG)?;
    Ok(socket)
}

/// Creates the lock file `path` with kokeWM's pid. A lock file whose process is gone is
/// removed first, unless another replaced it since; any other one is left alone.
fn take_lock(path: &Path) -> Result<KnownFile, Taken> {
    match create_lock(path) {
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
        created => return Ok(created?),
    }
    let Some(stale) = stale_lock(path) else {
        return Err(Taken::Locked);
    };
    tracing::info!(path = %path.display(), "removing the lock file of an X server that is gone");
    stale.remove();
    match create_lock(path) {
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => Err(Taken::Locked),
        created => Ok(created?),
    }
}

fn create_lock(path: &Path) -> io::Result<KnownFile> {
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(LOCK_MODE)
        .open(path)?;
    let pid = std::process::id();
    let written = file.write_all(format!("{pid:>10}\n").as_bytes());
    let created = KnownFile::lock(path, file)?;
    if let Err(error) = written {
        created.remove();
        return Err(error);
    }
    Ok(created)
}

/// The lock file `path`, known by the fd it was read through, if it names a process that
/// does not exist.
fn stale_lock(path: &Path) -> Option<KnownFile> {
    let mut file = File::open(path).ok()?;
    let mut text = [0; LOCK_LEN];
    file.read_exact(&mut text).ok()?;
    let pid = std::str::from_utf8(&text).ok()?.trim().parse().ok()?;
    let pid = rustix::process::Pid::from_raw(pid)?;
    if rustix::process::test_kill_process(pid) != Err(Errno::SRCH) {
        return None;
    }
    KnownFile::lock(path, file).ok()
}

/// Listens on the socket file `path`. A socket file nothing listens on (`connect()` is
/// refused) is replaced, unless another replaced it since (the bind fails then); one that
/// answers, or a file that is no socket, is left alone.
fn listen_file(path: &Path) -> Result<(OwnedFd, KnownFile), Taken> {
    let addr = SocketAddrUnix::new(path)?;
    let socket = new_socket()?;
    match rustix::net::bind(&socket, &addr) {
        Ok(()) => {}
        Err(Errno::ADDRINUSE) => {
            let meta = fs::symlink_metadata(path)?;
            if !meta.file_type().is_socket() {
                return Err(Taken::NoSocket);
            }
            let found = KnownFile::of(path, &meta);
            let probe = new_socket()?;
            match rustix::net::connect(&probe, &addr) {
                Err(Errno::CONNREFUSED) => {}
                Ok(()) | Err(Errno::AGAIN) => return Err(Taken::Listening),
                Err(e) => return Err(e.into()),
            }
            tracing::info!(path = %path.display(), "replacing a socket file nothing listens on");
            found.remove();
            rustix::net::bind(&socket, &addr)?;
        }
        Err(e) => return Err(e.into()),
    }
    let created = KnownFile::at(path)?;
    if let Err(e) = rustix::net::listen(&socket, BACKLOG) {
        created.remove();
        return Err(e.into());
    }
    Ok((socket, created))
}

#[cfg(test)]
mod tests;

// SPDX-License-Identifier: GPL-3.0-or-later
//! Where kokeWM's PipeWire is (m3-plan 3 の 47): the app names the socket; koke-pipewire
//! never falls back to PipeWire's default remote (`$XDG_RUNTIME_DIR/pipewire-0`), which
//! outside a sandbox would be the user's own.

use std::path::{Path, PathBuf};

/// The socket of a PipeWire daemon, named by its absolute path.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PipeWireRemote(PathBuf);

/// Why a path cannot name a PipeWire socket.
#[derive(Debug, PartialEq, Eq, thiserror::Error)]
pub enum RemoteError {
    /// A relative path or a bare name (`pipewire-0`), which PipeWire would look up in a
    /// runtime directory of its choosing.
    #[error("the PipeWire socket must be an absolute path: {0}")]
    NotAbsolute(PathBuf),
}

impl PipeWireRemote {
    /// The socket at `path`, which must be absolute.
    ///
    /// # Errors
    /// [`RemoteError::NotAbsolute`] for any other path.
    pub fn new(path: impl Into<PathBuf>) -> Result<Self, RemoteError> {
        let path = path.into();
        if path.is_absolute() {
            Ok(Self(path))
        } else {
            Err(RemoteError::NotAbsolute(path))
        }
    }

    /// The socket's path.
    pub fn path(&self) -> &Path {
        &self.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// m3-plan 3 の 47: a bare name or a relative path would let PipeWire pick the runtime
    /// directory (the user's): only an absolute path names a remote.
    #[test]
    fn only_an_absolute_path_names_a_remote() {
        let remote = PipeWireRemote::new("/run/test/pipewire-0").unwrap();
        assert_eq!(remote.path(), Path::new("/run/test/pipewire-0"));
        for refused in ["pipewire-0", "run/pipewire-0", ""] {
            assert_eq!(
                PipeWireRemote::new(refused),
                Err(RemoteError::NotAbsolute(refused.into())),
                "{refused:?}"
            );
        }
    }
}

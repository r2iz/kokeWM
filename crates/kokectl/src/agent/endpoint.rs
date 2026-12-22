// SPDX-License-Identifier: GPL-3.0-or-later
//! Which kokeWM an agent command is for. The one named is the only one ever connected to.

use std::os::unix::net::UnixStream;

use super::session;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Endpoint {
    /// The kokeWM of the user's session, as every other command finds it.
    Host,
    /// The dedicated session of this identifier.
    Session(String),
}

impl Endpoint {
    /// The dedicated session `id`: 32 lowercase hexadecimal digits.
    pub(crate) fn session(id: &str) -> Option<Self> {
        is_token(id).then(|| Self::Session(id.into()))
    }

    /// What its kokeWM must call itself.
    pub(crate) fn environment(&self) -> &'static str {
        match self {
            Self::Host => "host",
            Self::Session(_) => "dedicated",
        }
    }

    /// A new connection to its agent socket, on which nothing was sent.
    pub(crate) fn connect(&self) -> anyhow::Result<UnixStream> {
        match self {
            Self::Host => crate::client::agent(&crate::socket_path()?, crate::TIMEOUT),
            Self::Session(id) => session::connect(id),
        }
    }
}

/// Whether `text` is 128 bits as lowercase hexadecimal digits: a session's identifier or a
/// broker's handle. It is then safe as a file's name.
pub(crate) fn is_token(text: &str) -> bool {
    text.len() == 32
        && text
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

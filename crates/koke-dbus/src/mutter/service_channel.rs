// SPDX-License-Identifier: GPL-3.0-or-later
//! `org.gnome.Mutter.ServiceChannel` (m3-plan P4, 3 の 13): a Wayland connection of the
//! compositor's own for the portal backend's dialogs, which the compositor serves with the
//! privileges of a portal dialog. xdg-desktop-portal-gnome 50 opens it once, at its start,
//! with `OpenWaylandServiceConnection(1)`, and opens its dialogs on it (X5,
//! docs/research/evidence/m3-x5/README.md 1, 2).
//!
//! It is answered to any caller: the backend opens it before it owns its well-known name
//! (its dialogs then fall back to `WAYLAND_DISPLAY`), so the owner check of the faces that
//! show the screen (`caller`) would refuse it. What it gives is a connection with no
//! privileged global (the compositor serves it as a portal dialog's only: its windows may
//! stay above the others), so a caller gains nothing the listening socket would not give;
//! a sandboxed application reaches the bus through its sandbox's proxy, which does not let
//! it call this name.
//!
//! `OpenWaylandConnection(a{sv})`, Mutter's newer method, is not offered (the backend does
//! not call it).

use std::sync::Arc;
use std::time::Duration;

use zbus::fdo;
use zbus::zvariant::OwnedFd;

use super::{MutterBackend, call_error};

/// Mutter's client type of a portal backend, the only one served.
const PORTAL_BACKEND_CLIENT: u32 = 1;

/// The `ServiceChannel` face's object.
pub(crate) struct ServiceChannelFace {
    backend: Arc<dyn MutterBackend>,
    deadline: Duration,
}

impl ServiceChannelFace {
    /// The face of `backend`'s connections, waiting `deadline` for each.
    pub(crate) fn new(backend: Arc<dyn MutterBackend>, deadline: Duration) -> Self {
        Self { backend, deadline }
    }
}

#[zbus::interface(name = "org.gnome.Mutter.ServiceChannel")]
impl ServiceChannelFace {
    /// A new Wayland connection for a client of `service_client_type` (1: a portal
    /// backend; any other is refused).
    async fn open_wayland_service_connection(
        &self,
        service_client_type: u32,
    ) -> fdo::Result<OwnedFd> {
        if service_client_type != PORTAL_BACKEND_CLIENT {
            return Err(fdo::Error::InvalidArgs(format!(
                "only a portal backend (client type {PORTAL_BACKEND_CLIENT}) is served"
            )));
        }
        let fd = self
            .backend
            .open_service_connection()
            .wait(self.deadline)
            .await
            .map_err(call_error)?;
        Ok(OwnedFd::from(fd))
    }
}

#[cfg(test)]
mod tests {
    use std::io::{Read, Write};
    use std::os::unix::net::UnixStream;

    use super::*;
    use crate::mutter::{DisplayState, FakeAnswers, FakeMutterBackend};

    fn face(answers: FakeAnswers) -> (ServiceChannelFace, Arc<FakeMutterBackend>) {
        let backend = Arc::new(FakeMutterBackend::new(DisplayState::default(), answers));
        let face = ServiceChannelFace::new(
            Arc::clone(&backend) as Arc<dyn MutterBackend>,
            Duration::from_secs(5),
        );
        (face, backend)
    }

    /// The portal backend gets the client's end of a connection the compositor serves.
    #[test]
    fn a_portal_backend_gets_a_connection_to_the_compositor() {
        let (face, backend) = face(FakeAnswers::Answer);
        let fd = async_io::block_on(face.open_wayland_service_connection(1)).expect("a fd");

        let mut client = UnixStream::from(std::os::fd::OwnedFd::from(fd));
        client.write_all(b"hi").unwrap();
        let mut served = backend.served_connections().pop().expect("one served");
        let mut got = [0; 2];
        served.read_exact(&mut got).unwrap();
        assert_eq!(&got, b"hi");
    }

    #[test]
    fn another_client_type_is_refused() {
        let (face, backend) = face(FakeAnswers::Answer);
        for client_type in [0, 2, u32::MAX] {
            let e = async_io::block_on(face.open_wayland_service_connection(client_type))
                .expect_err("refused");
            assert!(matches!(e, fdo::Error::InvalidArgs(_)), "{e:?}");
        }
        assert!(backend.served_connections().is_empty(), "none was asked");
    }

    /// A compositor that refuses (drops the question) fails the call at once.
    #[test]
    fn a_refused_connection_fails_the_call() {
        let (face, _) = face(FakeAnswers::Drop);
        let e = async_io::block_on(face.open_wayland_service_connection(1)).expect_err("failed");
        assert!(matches!(e, fdo::Error::Failed(_)), "{e:?}");
    }
}

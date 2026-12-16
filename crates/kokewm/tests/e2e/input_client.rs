// SPDX-License-Identifier: GPL-3.0-or-later
//! The client of the input tests: a test client of kokewm with white toplevels, which
//! records what its seat receives, and waits for it with deadlines (round trips to kokewm,
//! never fixed sleeps).

use std::time::Duration;

use kokewm_core::testkit::client::{ClientToplevel, ShmContents, TestClient};

use crate::deadline::poll;
use crate::kokewm::Kokewm;

/// How long kokewm may take to configure a window, or to pass the input on.
pub(crate) const INPUT_TIMEOUT: Duration = Duration::from_secs(10);
const POLL: Duration = Duration::from_millis(10);

/// A test client of kokewm.
pub(crate) struct InputClient {
    client: TestClient,
}

impl InputClient {
    /// Connects to `kokewm`.
    pub(crate) fn connect(kokewm: &Kokewm) -> Self {
        Self {
            client: kokewm.connect(),
        }
    }

    /// The client, for its requests and what it received.
    pub(crate) fn client(&mut self) -> &mut TestClient {
        &mut self.client
    }

    /// Maps a toplevel showing a white `width` x `height` buffer: commits it, waits for its
    /// configure, acknowledges it with the buffer, and waits for a frame callback (kokewm
    /// then has it on the screen, or puts it there next).
    ///
    /// # Panics
    /// If kokewm does not configure the toplevel or answer the frame within 10 s.
    pub(crate) fn map(&mut self, size: (i32, i32)) -> ClientToplevel {
        self.map_with(size, |_, _| {})
    }

    /// Like [`Self::map`], with `before_commit` run on the toplevel before its first commit
    /// (a decoration request, say).
    pub(crate) fn map_with(
        &mut self,
        (width, height): (i32, i32),
        before_commit: impl FnOnce(&mut TestClient, ClientToplevel),
    ) -> ClientToplevel {
        let toplevel = self
            .client
            .create_toplevel_without_commit()
            .expect("a toplevel");
        before_commit(&mut self.client, toplevel);
        self.client.commit(toplevel).expect("the initial commit");
        self.until("the toplevel is configured", |c| c.is_configured(toplevel));
        self.client
            .ack_configure_and_attach_shm(toplevel, ShmContents::White { width, height })
            .expect("the buffer commit");
        let frames = self.client.frames_done(toplevel);
        self.client
            .request_frame(toplevel)
            .expect("a frame request");
        self.until("a frame callback of the toplevel", |c| {
            c.frames_done(toplevel) > frames
        });
        toplevel
    }

    /// Waits (round trips to kokewm) until `done` holds of what the client received.
    ///
    /// # Panics
    /// If it does not within 10 s, or the connection fails.
    pub(crate) fn until(&mut self, what: &str, mut done: impl FnMut(&TestClient) -> bool) {
        let client = &mut self.client;
        let reached = poll(INPUT_TIMEOUT, POLL, || {
            client
                .roundtrip_blocking()
                .unwrap_or_else(|e| panic!("{what}: the connection to kokewm failed: {e:?}"));
            done(client).then_some(())
        });
        assert!(
            reached.is_some(),
            "{what}: not within {INPUT_TIMEOUT:?}; the seat received {:?}",
            self.client.seat_events()
        );
    }
}

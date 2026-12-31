// SPDX-License-Identifier: GPL-3.0-or-later
//! A client that locks the fixture's session (ext-session-lock-v1) and unlocks it, for the
//! tests of what a lock stops.

use super::client::TestClient;
use super::fixture::Fixture;

/// The lock client.
pub(crate) struct Locker(TestClient);

impl Locker {
    /// A client that may lock `fixture`'s session, which stays unlocked.
    pub(crate) fn connect(fixture: &mut Fixture) -> Self {
        Self(fixture.connect().expect("a lock client"))
    }

    /// Asks to lock: the desktop is hidden from now on, though no output showed the lock yet.
    pub(crate) fn lock(&mut self, fixture: &mut Fixture) {
        self.0.lock_session().expect("a lock");
        fixture.roundtrip(&mut self.0).expect("a roundtrip");
    }

    /// Every output shows the lock, as the backend's next frames do: the lock holds.
    pub(crate) fn hold(&mut self, fixture: &mut Fixture) {
        for id in fixture.output_ids() {
            assert!(fixture.state_mut().scene_lock(id).is_some(), "locked");
            fixture.state_mut().lock_frame_shown(id);
        }
        fixture.roundtrip(&mut self.0).expect("a roundtrip");
        assert!(self.0.is_locked());
    }

    /// Unlocks the session, whose lock holds ([`Self::hold`]).
    pub(crate) fn unlock(&mut self, fixture: &mut Fixture) {
        self.0.unlock_session().expect("an unlock");
        fixture.roundtrip(&mut self.0).expect("a roundtrip");
    }

    /// The client goes without unlocking: the session stays locked.
    pub(crate) fn die(self, fixture: &mut Fixture) {
        fixture.disconnect(self.0).expect("a disconnection");
    }
}

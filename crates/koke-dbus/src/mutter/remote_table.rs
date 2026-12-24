// SPDX-License-Identifier: GPL-3.0-or-later
//! The RemoteDesktop face's sessions (ADR-042): who owns each, whether it started, the
//! screen cast session that goes with it, and whether it takes part in the clipboard. Pure:
//! the face's objects ask it and act on the bus.

use super::RemoteId;

/// What a session's id is made of, before its number.
const ID_PREFIX: &str = "remote-desktop-";

/// The sessions of the RemoteDesktop face.
#[derive(Debug, Default)]
pub(crate) struct RemoteTable {
    /// The number of the next session (never used twice).
    next: u64,
    sessions: Vec<Session>,
    /// No session is made any more.
    shut: bool,
}

#[derive(Debug)]
struct Session {
    id: RemoteId,
    /// The unique bus name that made it, the only one it answers.
    owner: String,
    started: bool,
    /// The number of the screen cast session that goes with it.
    casts: Option<u64>,
    clipboard: bool,
}

/// Why the table refused a step.
#[derive(Debug, PartialEq, Eq, thiserror::Error)]
pub(crate) enum RemoteError {
    #[error("no such remote desktop session")]
    NoSession,
    #[error("kokeWM cannot tell when a caller leaves the bus")]
    Shut,
    #[error("the remote desktop session belongs to another caller")]
    NotOwner,
    #[error("the remote desktop session has started")]
    Started,
    #[error("the remote desktop session has not started")]
    NotStarted,
    #[error("the remote desktop session has a screen cast session already")]
    HasCasts,
    #[error("the clipboard is not enabled")]
    NoClipboard,
}

/// A session that was closed: what is left to end.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct ClosedRemote {
    /// The compositor was asked to start it.
    pub(crate) started: bool,
    /// Its screen cast session.
    pub(crate) casts: Option<u64>,
}

/// What a caller names the session `id` by to have a screen cast session go with it
/// (`SessionId`).
pub(crate) fn session_id(id: RemoteId) -> String {
    format!("{ID_PREFIX}{}", id.get())
}

impl RemoteTable {
    /// A new session of `owner`.
    pub(crate) fn create(&mut self, owner: &str) -> Result<RemoteId, RemoteError> {
        if self.shut {
            return Err(RemoteError::Shut);
        }
        let id = RemoteId(self.next);
        self.next += 1;
        self.sessions.push(Session {
            id,
            owner: owner.to_owned(),
            started: false,
            casts: None,
            clipboard: false,
        });
        Ok(id)
    }

    /// Makes no session any more: those there are.
    pub(crate) fn shut(&mut self) -> Vec<RemoteId> {
        self.shut = true;
        self.sessions.iter().map(|s| s.id).collect()
    }

    fn session(&mut self, id: RemoteId, caller: Option<&str>) -> Result<&mut Session, RemoteError> {
        let session = self
            .sessions
            .iter_mut()
            .find(|s| s.id == id)
            .ok_or(RemoteError::NoSession)?;
        if caller != Some(session.owner.as_str()) {
            return Err(RemoteError::NotOwner);
        }
        Ok(session)
    }

    /// Checks that `caller` owns the session `id`.
    pub(crate) fn check(&mut self, id: RemoteId, caller: Option<&str>) -> Result<(), RemoteError> {
        self.session(id, caller).map(|_| ())
    }

    /// Checks that `caller` owns the session `id` and that it started.
    pub(crate) fn check_started(
        &mut self,
        id: RemoteId,
        caller: Option<&str>,
    ) -> Result<(), RemoteError> {
        match self.session(id, caller)?.started {
            true => Ok(()),
            false => Err(RemoteError::NotStarted),
        }
    }

    /// Has the screen cast session `casts` of `caller` go with the session it names by its
    /// [`session_id`]: one only, and not once that started.
    pub(crate) fn link(
        &mut self,
        named: &str,
        caller: Option<&str>,
        casts: u64,
    ) -> Result<(), RemoteError> {
        let id = self
            .sessions
            .iter()
            .map(|s| s.id)
            .find(|id| session_id(*id) == named)
            .ok_or(RemoteError::NoSession)?;
        let session = self.session(id, caller)?;
        if session.started {
            return Err(RemoteError::Started);
        }
        if session.casts.is_some() {
            return Err(RemoteError::HasCasts);
        }
        session.casts = Some(casts);
        Ok(())
    }

    /// Checks that `caller` may start the session `id` now (once only): its screen cast
    /// session, if it has one.
    pub(crate) fn startable(
        &mut self,
        id: RemoteId,
        caller: Option<&str>,
    ) -> Result<Option<u64>, RemoteError> {
        let session = self.session(id, caller)?;
        match session.started {
            true => Err(RemoteError::Started),
            false => Ok(session.casts),
        }
    }

    /// The session `id` starts.
    pub(crate) fn start(&mut self, id: RemoteId) {
        if let Some(session) = self.sessions.iter_mut().find(|s| s.id == id) {
            session.started = true;
        }
    }

    /// The started session `id` of `caller` takes part in the clipboard from now on, or no
    /// more: whether that changed.
    pub(crate) fn set_clipboard(
        &mut self,
        id: RemoteId,
        caller: Option<&str>,
        on: bool,
    ) -> Result<bool, RemoteError> {
        self.check_started(id, caller)?;
        let session = self.session(id, caller)?;
        Ok(std::mem::replace(&mut session.clipboard, on) != on)
    }

    /// Checks that the session `id` of `caller` takes part in the clipboard.
    pub(crate) fn check_clipboard(
        &mut self,
        id: RemoteId,
        caller: Option<&str>,
    ) -> Result<(), RemoteError> {
        match self.session(id, caller)?.clipboard {
            true => Ok(()),
            false => Err(RemoteError::NoClipboard),
        }
    }

    /// Who owns the session `id`, if it takes part in the clipboard: whom to tell of it.
    pub(crate) fn clipboard_owner(&self, id: RemoteId) -> Option<String> {
        self.sessions
            .iter()
            .find(|s| s.id == id && s.clipboard)
            .map(|s| s.owner.clone())
    }

    /// The screen cast session that goes with the session `id`.
    pub(crate) fn casts_of(&self, id: RemoteId) -> Option<u64> {
        self.sessions.iter().find(|s| s.id == id)?.casts
    }

    /// The session the screen cast session `casts` goes with.
    pub(crate) fn session_of(&self, casts: u64) -> Option<RemoteId> {
        self.sessions
            .iter()
            .find(|s| s.casts == Some(casts))
            .map(|s| s.id)
    }

    /// Every session and its owner.
    pub(crate) fn all(&self) -> Vec<(RemoteId, String)> {
        self.sessions
            .iter()
            .map(|s| (s.id, s.owner.clone()))
            .collect()
    }

    /// The sessions `owner` made.
    pub(crate) fn owned_by(&self, owner: &str) -> Vec<RemoteId> {
        self.sessions
            .iter()
            .filter(|s| s.owner == owner)
            .map(|s| s.id)
            .collect()
    }

    /// Closes the session `id`, if it is there.
    pub(crate) fn close(&mut self, id: RemoteId) -> Option<ClosedRemote> {
        let index = self.sessions.iter().position(|s| s.id == id)?;
        let session = self.sessions.remove(index);
        Some(ClosedRemote {
            started: session.started,
            casts: session.casts,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const OWNER: Option<&str> = Some(":1.4");
    const OTHER: Option<&str> = Some(":1.5");

    /// Every step answers the caller that made the session, no other and no nameless one.
    #[test]
    fn a_session_answers_its_owner_only() {
        let mut t = RemoteTable::default();
        let id = t.create(":1.4").unwrap();
        for caller in [OTHER, None] {
            assert_eq!(t.check(id, caller), Err(RemoteError::NotOwner));
            assert_eq!(t.check_started(id, caller), Err(RemoteError::NotOwner));
            assert_eq!(t.startable(id, caller), Err(RemoteError::NotOwner));
            assert_eq!(
                t.set_clipboard(id, caller, true),
                Err(RemoteError::NotOwner)
            );
            assert_eq!(t.check_clipboard(id, caller), Err(RemoteError::NotOwner));
            assert_eq!(
                t.link(&session_id(id), caller, 3),
                Err(RemoteError::NotOwner)
            );
        }
        assert_eq!(t.check(id, OWNER), Ok(()));
        assert_eq!(
            t.check(RemoteId(id.get() + 1), OWNER),
            Err(RemoteError::NoSession)
        );
    }

    #[test]
    fn a_session_starts_once() {
        let mut t = RemoteTable::default();
        let id = t.create(":1.4").unwrap();
        assert_eq!(t.check_started(id, OWNER), Err(RemoteError::NotStarted));
        assert_eq!(t.startable(id, OWNER), Ok(None));
        t.start(id);
        assert_eq!(t.check_started(id, OWNER), Ok(()));
        assert_eq!(t.startable(id, OWNER), Err(RemoteError::Started));
    }

    /// One screen cast session goes with a session, named by its id before it starts.
    #[test]
    fn one_screen_cast_session_goes_with_a_session_before_it_starts() {
        let mut t = RemoteTable::default();
        let (a, b) = (t.create(":1.4").unwrap(), t.create(":1.4").unwrap());
        assert_ne!(session_id(a), session_id(b));
        assert_eq!(t.link("no such id", OWNER, 7), Err(RemoteError::NoSession));
        assert_eq!(t.link(&session_id(b), OWNER, 7), Ok(()));
        assert_eq!(t.link(&session_id(b), OWNER, 8), Err(RemoteError::HasCasts));
        assert_eq!(t.casts_of(b), Some(7));
        assert_eq!(t.casts_of(a), None);
        assert_eq!(t.session_of(7), Some(b));
        assert_eq!(t.session_of(8), None);
        assert_eq!(t.startable(b, OWNER), Ok(Some(7)));
        t.start(a);
        assert_eq!(t.link(&session_id(a), OWNER, 9), Err(RemoteError::Started));
    }

    /// Only a started session takes part in the clipboard; what it does with it is refused
    /// before and after.
    #[test]
    fn a_started_session_takes_part_in_the_clipboard() {
        let mut t = RemoteTable::default();
        let id = t.create(":1.4").unwrap();
        assert_eq!(
            t.set_clipboard(id, OWNER, true),
            Err(RemoteError::NotStarted)
        );
        t.start(id);
        assert_eq!(t.check_clipboard(id, OWNER), Err(RemoteError::NoClipboard));
        assert_eq!(t.clipboard_owner(id), None);
        assert_eq!(t.set_clipboard(id, OWNER, true), Ok(true));
        assert_eq!(t.set_clipboard(id, OWNER, true), Ok(false));
        assert_eq!(t.check_clipboard(id, OWNER), Ok(()));
        assert_eq!(t.clipboard_owner(id).as_deref(), OWNER);
        assert_eq!(t.set_clipboard(id, OWNER, false), Ok(true));
        assert_eq!(t.check_clipboard(id, OWNER), Err(RemoteError::NoClipboard));
    }

    /// A session closes once, leaving what the compositor started for it and its screen
    /// casts to end.
    #[test]
    fn a_session_closes_once() {
        let mut t = RemoteTable::default();
        let (a, b) = (t.create(":1.4").unwrap(), t.create(":1.4").unwrap());
        let other = t.create(":1.9").unwrap();
        t.link(&session_id(a), OWNER, 7).unwrap();
        t.start(a);
        assert_eq!(t.owned_by(":1.4"), [a, b]);
        assert_eq!(
            t.close(a),
            Some(ClosedRemote {
                started: true,
                casts: Some(7),
            })
        );
        assert_eq!(t.close(a), None);
        assert_eq!(t.session_of(7), None);
        assert_eq!(t.check(a, OWNER), Err(RemoteError::NoSession));
        assert_eq!(
            t.close(b),
            Some(ClosedRemote {
                started: false,
                casts: None,
            })
        );
        assert!(t.owned_by(":1.4").is_empty());
        assert_eq!(t.all(), [(other, ":1.9".to_owned())]);
        assert_ne!(t.create(":1.4").unwrap(), a, "a number is never used twice");
    }
}

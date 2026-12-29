// SPDX-License-Identifier: GPL-3.0-or-later
//! The ScreenCast face's sessions and streams (m3-plan P5): who owns each session, the
//! streams recorded in it, which casts the compositor started for them, and what a closed
//! session leaves to stop. Pure: the face's objects ask it and act on the bus.

use super::{CastId, CastRequest, CastSource, CursorMode};

/// How many sessions a caller may have. The portal's backend calls for every application: far
/// more shares at once than anyone sets up.
const PER_CALLER: usize = 64;
/// How many streams a session may have: a person picks each in a dialog.
const PER_SESSION: usize = 16;

/// The sessions of the ScreenCast face.
#[derive(Debug, Default)]
pub(crate) struct CastTable {
    /// The number of the next session, stream and cast (never used twice).
    next: u64,
    sessions: Vec<Session>,
}

#[derive(Debug)]
struct Session {
    n: u64,
    /// The unique bus name that made it, the only one it answers.
    owner: String,
    streams: Vec<Stream>,
    started: bool,
    /// It goes with a remote desktop session, which starts and stops it.
    remote: bool,
}

#[derive(Debug)]
struct Stream {
    n: u64,
    cast: CastId,
    source: CastSource,
    cursor: CursorMode,
    /// The compositor started its cast.
    started: bool,
}

/// Why the table refused a step.
#[derive(Debug, PartialEq, Eq, thiserror::Error)]
pub(crate) enum TableError {
    #[error("no such session")]
    NoSession,
    #[error("the session belongs to another caller")]
    NotOwner,
    #[error("the session has started")]
    Started,
    #[error("the session records nothing")]
    Empty,
    #[error("the session starts and stops with its remote desktop session")]
    Remote,
    #[error("the caller has {PER_CALLER} sessions")]
    TooManySessions,
    #[error("the session has {PER_SESSION} streams")]
    TooManyStreams,
}

/// A session that was closed: the casts the compositor started for it, and the numbers of
/// its streams (whose objects go).
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Closed {
    pub(crate) n: u64,
    pub(crate) casts: Vec<CastId>,
    pub(crate) streams: Vec<u64>,
}

impl CastTable {
    fn take_n(&mut self) -> u64 {
        let n = self.next;
        self.next += 1;
        n
    }

    /// A new session of `owner`: its number.
    pub(crate) fn create(&mut self, owner: &str) -> Result<u64, TableError> {
        if self.owned_by(owner).len() >= PER_CALLER {
            return Err(TableError::TooManySessions);
        }
        let n = self.take_n();
        self.sessions.push(Session {
            n,
            owner: owner.to_owned(),
            streams: Vec::new(),
            started: false,
            remote: false,
        });
        Ok(n)
    }

    /// The session `n` goes with a remote desktop session from now on.
    pub(crate) fn set_remote(&mut self, n: u64) {
        if let Some(session) = self.sessions.iter_mut().find(|s| s.n == n) {
            session.remote = true;
        }
    }

    fn session(&mut self, n: u64, caller: Option<&str>) -> Result<&mut Session, TableError> {
        let session = self
            .sessions
            .iter_mut()
            .find(|s| s.n == n)
            .ok_or(TableError::NoSession)?;
        if caller != Some(session.owner.as_str()) {
            return Err(TableError::NotOwner);
        }
        Ok(session)
    }

    /// Checks that `caller` owns the session `n`.
    pub(crate) fn check(&mut self, n: u64, caller: Option<&str>) -> Result<(), TableError> {
        self.session(n, caller).map(|_| ())
    }

    /// Checks that `caller` owns the session `n` and may start and stop it itself.
    pub(crate) fn check_alone(&mut self, n: u64, caller: Option<&str>) -> Result<(), TableError> {
        match self.session(n, caller)?.remote {
            true => Err(TableError::Remote),
            false => Ok(()),
        }
    }

    /// Records `source` in the session `n` of `caller`: the stream's number. Not once the
    /// session started.
    pub(crate) fn record(
        &mut self,
        n: u64,
        caller: Option<&str>,
        source: CastSource,
        cursor: CursorMode,
    ) -> Result<u64, TableError> {
        let (stream, cast) = (self.take_n(), CastId(self.take_n()));
        let session = self.session(n, caller)?;
        if session.started {
            return Err(TableError::Started);
        }
        if session.streams.len() >= PER_SESSION {
            return Err(TableError::TooManyStreams);
        }
        session.streams.push(Stream {
            n: stream,
            cast,
            source,
            cursor,
            started: false,
        });
        Ok(stream)
    }

    /// Starts the session `n` of `caller`: the casts to ask the compositor for, each with
    /// its stream's number. Once only, not without a stream, and not one of a remote desktop
    /// session.
    pub(crate) fn start(
        &mut self,
        n: u64,
        caller: Option<&str>,
    ) -> Result<Vec<(u64, CastRequest)>, TableError> {
        self.check_alone(n, caller)?;
        self.start_with_remote(n)
    }

    /// Starts the session `n` as [`Self::start`] does, for the remote desktop session it goes
    /// with.
    pub(crate) fn start_with_remote(
        &mut self,
        n: u64,
    ) -> Result<Vec<(u64, CastRequest)>, TableError> {
        let session = self
            .sessions
            .iter_mut()
            .find(|s| s.n == n)
            .ok_or(TableError::NoSession)?;
        if session.started {
            return Err(TableError::Started);
        }
        if session.streams.is_empty() {
            return Err(TableError::Empty);
        }
        session.started = true;
        Ok(session
            .streams
            .iter()
            .map(|s| {
                (
                    s.n,
                    CastRequest {
                        id: s.cast,
                        source: s.source.clone(),
                        cursor: s.cursor,
                    },
                )
            })
            .collect())
    }

    /// The compositor started `cast`; false if its session is gone (it must be stopped).
    pub(crate) fn cast_started(&mut self, cast: CastId) -> bool {
        self.sessions
            .iter_mut()
            .flat_map(|s| s.streams.iter_mut())
            .find(|s| s.cast == cast)
            .map(|s| s.started = true)
            .is_some()
    }

    /// Closes the session `n`, if it is there.
    pub(crate) fn close(&mut self, n: u64) -> Option<Closed> {
        let index = self.sessions.iter().position(|s| s.n == n)?;
        let session = self.sessions.remove(index);
        Some(Closed {
            n,
            casts: session
                .streams
                .iter()
                .filter(|s| s.started)
                .map(|s| s.cast)
                .collect(),
            streams: session.streams.iter().map(|s| s.n).collect(),
        })
    }

    /// The cast of the stream numbered `stream` in the session `n`.
    pub(crate) fn cast_of(&self, n: u64, stream: u64) -> Option<CastId> {
        let session = self.sessions.iter().find(|s| s.n == n)?;
        let stream = session.streams.iter().find(|s| s.n == stream)?;
        Some(stream.cast)
    }

    /// The session `cast` belongs to.
    pub(crate) fn session_of(&self, cast: CastId) -> Option<u64> {
        self.sessions
            .iter()
            .find(|s| s.streams.iter().any(|st| st.cast == cast))
            .map(|s| s.n)
    }

    /// Every session.
    pub(crate) fn all(&self) -> Vec<u64> {
        self.sessions.iter().map(|s| s.n).collect()
    }

    /// The sessions `owner` made.
    pub(crate) fn owned_by(&self, owner: &str) -> Vec<u64> {
        self.sessions
            .iter()
            .filter(|s| s.owner == owner)
            .map(|s| s.n)
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn monitor() -> CastSource {
        CastSource::Monitor {
            connector: "DP-2".into(),
            instance: 1,
        }
    }

    /// The portal's backend calls for every application: what one of them piles up is refused,
    /// and there is room again once a session closed.
    #[test]
    fn a_caller_has_so_many_sessions_and_a_session_so_many_streams() {
        let mut t = CastTable::default();
        let sessions: Vec<_> = (0..PER_CALLER).map(|_| t.create(":1.4").unwrap()).collect();
        assert_eq!(t.create(":1.4"), Err(TableError::TooManySessions));
        t.create(":1.5").unwrap();
        t.close(sessions[0]).unwrap();
        let n = t.create(":1.4").unwrap();

        let mut record = || t.record(n, Some(":1.4"), monitor(), CursorMode::Hidden);
        for _ in 0..PER_SESSION {
            record().unwrap();
        }
        assert_eq!(record(), Err(TableError::TooManyStreams));
    }

    /// m3-plan 3 の 46: a session answers the caller that made it, no other.
    #[test]
    fn a_session_answers_its_owner_only() {
        let mut t = CastTable::default();
        let n = t.create(":1.4").unwrap();
        assert_eq!(t.check(n, Some(":1.4")), Ok(()));
        assert_eq!(t.check(n, Some(":1.5")), Err(TableError::NotOwner));
        assert_eq!(t.check(n, None), Err(TableError::NotOwner));
        assert_eq!(
            t.record(n, Some(":1.5"), monitor(), CursorMode::Hidden),
            Err(TableError::NotOwner)
        );
        assert_eq!(t.check(n + 100, Some(":1.4")), Err(TableError::NoSession));
        t.record(n, Some(":1.4"), monitor(), CursorMode::Hidden)
            .unwrap();
        assert_eq!(t.start(n, Some(":1.5")), Err(TableError::NotOwner));
        assert_eq!(t.start(n, None), Err(TableError::NotOwner));
        t.close(n).unwrap();
        assert_eq!(t.start(n, Some(":1.4")), Err(TableError::NoSession));
    }

    /// Mutter's order: record, then start once; nothing is recorded after the start, and a
    /// session without a stream does not start.
    #[test]
    fn a_session_starts_once_with_what_it_recorded() {
        let mut t = CastTable::default();
        let n = t.create(":1.4").unwrap();
        assert_eq!(t.start(n, Some(":1.4")), Err(TableError::Empty));
        let stream = t
            .record(n, Some(":1.4"), monitor(), CursorMode::Embedded)
            .unwrap();
        let casts = t.start(n, Some(":1.4")).unwrap();
        let [(s, request)] = &casts[..] else {
            panic!("one cast: {casts:?}");
        };
        assert_eq!(*s, stream);
        assert_eq!(request.source, monitor());
        assert_eq!(request.cursor, CursorMode::Embedded);
        assert_eq!(t.start(n, Some(":1.4")), Err(TableError::Started));
        assert_eq!(
            t.record(n, Some(":1.4"), monitor(), CursorMode::Hidden),
            Err(TableError::Started)
        );
    }

    /// ADR-042: a session that goes with a remote desktop session is started and stopped by
    /// that one only.
    #[test]
    fn a_session_of_a_remote_desktop_session_starts_with_that_one() {
        let mut t = CastTable::default();
        let n = t.create(":1.4").unwrap();
        assert_eq!(t.check_alone(n, Some(":1.4")), Ok(()));
        t.set_remote(n);
        assert_eq!(t.check(n, Some(":1.4")), Ok(()));
        assert_eq!(t.check_alone(n, Some(":1.4")), Err(TableError::Remote));
        assert_eq!(t.check_alone(n, Some(":1.5")), Err(TableError::NotOwner));
        assert_eq!(t.start_with_remote(n), Err(TableError::Empty));
        let stream = t
            .record(n, Some(":1.4"), monitor(), CursorMode::Hidden)
            .unwrap();
        assert_eq!(t.start(n, Some(":1.4")), Err(TableError::Remote));
        let casts = t.start_with_remote(n).unwrap();
        assert_eq!(casts[0].0, stream);
        assert_eq!(t.cast_of(n, stream), Some(casts[0].1.id));
        assert_eq!(t.cast_of(n, stream + 100), None);
        assert_eq!(t.cast_of(n + 100, stream), None);
        assert_eq!(t.start_with_remote(n), Err(TableError::Started));
    }

    /// A closed session leaves the casts the compositor started to stop, and its streams'
    /// objects to remove; its casts and owner no longer find it.
    #[test]
    fn closing_a_session_stops_the_casts_that_started() {
        let mut t = CastTable::default();
        let n = t.create(":1.4").unwrap();
        let a = t
            .record(n, Some(":1.4"), monitor(), CursorMode::Hidden)
            .unwrap();
        let b = t
            .record(
                n,
                Some(":1.4"),
                CastSource::Window { id: 7 },
                CursorMode::Hidden,
            )
            .unwrap();
        let casts = t.start(n, Some(":1.4")).unwrap();
        let (first, second) = (casts[0].1.id, casts[1].1.id);
        assert_ne!(first, second);
        assert!(t.cast_started(first));
        assert_eq!(t.session_of(second), Some(n));
        assert_eq!(t.owned_by(":1.4"), [n]);
        assert_eq!(
            t.close(n),
            Some(Closed {
                n,
                casts: vec![first],
                streams: vec![a, b],
            })
        );
        assert_eq!(t.close(n), None);
        assert!(!t.cast_started(second), "its session is gone");
        assert_eq!(t.session_of(first), None);
        assert!(t.owned_by(":1.4").is_empty());
    }
}

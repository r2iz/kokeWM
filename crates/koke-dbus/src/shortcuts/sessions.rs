// SPDX-License-Identifier: GPL-3.0-or-later
//! The sessions of the GlobalShortcuts portal: whose each is (the frontend that made it and
//! its application) and where its object is. Pure: the face asks it and acts on the bus.

use super::SessionId;

/// How many sessions there are at most.
pub(crate) const MAX_SESSIONS: usize = 128;
/// How many sessions an application has at most, so that one does not take them all.
pub(crate) const MAX_SESSIONS_PER_APP: usize = 16;
/// The longest path of a session's object, in bytes: the application chose its end.
const MAX_PATH: usize = 512;
/// Where the frontend puts its sessions.
const SESSION_ROOT: &str = "/org/freedesktop/portal/desktop/session/";

/// The sessions.
#[derive(Debug, Default)]
pub(crate) struct SessionTable {
    /// The number of the next session (never used twice).
    next: u64,
    sessions: Vec<Session>,
    /// [`Self::end`] was called.
    ended: bool,
}

/// One session.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Session {
    pub(crate) id: SessionId,
    /// Its object's path, which the frontend chose.
    pub(crate) path: String,
    /// The unique name of the frontend that made it, the only one it answers.
    pub(crate) owner: String,
    pub(crate) app_id: String,
    /// Its application bound shortcuts to it, or tried to.
    pub(crate) used: bool,
}

/// Why no session was made.
#[derive(Debug, PartialEq, Eq, thiserror::Error)]
pub(crate) enum RefusedSession {
    #[error("the path is none of the frontend's sessions'")]
    BadPath,
    #[error("the path has a session already")]
    PathTaken,
    #[error("there are too many sessions")]
    TooMany,
    #[error("the portal is served no longer")]
    Ended,
}

/// The node above that of `path`, if it is one below the root of the sessions.
pub(crate) fn node_above(path: &str) -> Option<&str> {
    let (above, _) = path.rsplit_once('/')?;
    (above.len() > SESSION_ROOT.len()).then_some(above)
}

impl SessionTable {
    /// A new session at `path`, made by `owner` for `app_id`.
    pub(crate) fn create(
        &mut self,
        path: &str,
        owner: &str,
        app_id: &str,
    ) -> Result<SessionId, RefusedSession> {
        if self.ended {
            return Err(RefusedSession::Ended);
        }
        if !path.starts_with(SESSION_ROOT) || path.len() > MAX_PATH {
            return Err(RefusedSession::BadPath);
        }
        if self.at(path).is_some() {
            return Err(RefusedSession::PathTaken);
        }
        let of_app = self.sessions.iter().filter(|s| s.app_id == app_id).count();
        if self.sessions.len() >= MAX_SESSIONS || of_app >= MAX_SESSIONS_PER_APP {
            return Err(RefusedSession::TooMany);
        }
        let id = SessionId(self.next);
        self.next += 1;
        self.sessions.push(Session {
            id,
            path: path.to_owned(),
            owner: owner.to_owned(),
            app_id: app_id.to_owned(),
            used: false,
        });
        Ok(id)
    }

    /// Takes the oldest session out that `app_id` never used, if it has as many as it may:
    /// one that its application left before it was made is never closed (its `Close` found
    /// no object yet), and those would add up.
    pub(crate) fn make_room(&mut self, app_id: &str) -> Option<Session> {
        let of_app = self.sessions.iter().filter(|s| s.app_id == app_id).count();
        if of_app < MAX_SESSIONS_PER_APP {
            return None;
        }
        let unused = (self.sessions.iter()).position(|s| s.app_id == app_id && !s.used)?;
        Some(self.sessions.remove(unused))
    }

    /// The application of `id` uses it.
    pub(crate) fn mark_used(&mut self, id: SessionId) {
        if let Some(session) = self.sessions.iter_mut().find(|s| s.id == id) {
            session.used = true;
        }
    }

    /// The paths of the sessions at `path` and below it.
    pub(crate) fn within(&self, path: &str) -> Vec<String> {
        let below = |s: &&Session| {
            let rest = s.path.strip_prefix(path);
            rest.is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
        };
        let within = self.sessions.iter().filter(below);
        within.map(|s| s.path.clone()).collect()
    }

    /// The session at `path`.
    pub(crate) fn at(&self, path: &str) -> Option<&Session> {
        self.sessions.iter().find(|s| s.path == path)
    }

    /// The session at `path` if `caller` made it.
    pub(crate) fn owned(&self, path: &str, caller: &str) -> Option<&Session> {
        self.at(path).filter(|s| s.owner == caller)
    }

    /// The session `id`.
    pub(crate) fn get(&self, id: SessionId) -> Option<&Session> {
        self.sessions.iter().find(|s| s.id == id)
    }

    /// Takes the session at `path` out, if `caller` made it.
    pub(crate) fn close(&mut self, path: &str, caller: &str) -> Option<Session> {
        let at = (self.sessions.iter()).position(|s| s.path == path && s.owner == caller)?;
        Some(self.sessions.remove(at))
    }

    /// Takes the sessions out that another than `frontend` (the owner of the frontend's
    /// name now, if any) made.
    pub(crate) fn close_all_but(&mut self, frontend: Option<&str>) -> Vec<Session> {
        self.sessions
            .extract_if(.., |s| Some(s.owner.as_str()) != frontend)
            .collect()
    }

    /// Takes every session out, and makes no more.
    pub(crate) fn end(&mut self) -> Vec<Session> {
        self.ended = true;
        std::mem::take(&mut self.sessions)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn path(name: &str) -> String {
        format!("{SESSION_ROOT}1_7/{name}")
    }

    #[test]
    fn a_session_answers_only_the_frontend_that_made_it() {
        let mut table = SessionTable::default();
        let id = table.create(&path("a"), ":1.7", "app").expect("a session");
        assert_eq!(table.owned(&path("a"), ":1.7").map(|s| s.id), Some(id));
        assert_eq!(table.owned(&path("a"), ":1.8"), None);
        assert_eq!(table.close(&path("a"), ":1.8"), None);
        assert_eq!(table.get(id).map(|s| s.app_id.as_str()), Some("app"));
        assert_eq!(table.close(&path("a"), ":1.7").map(|s| s.id), Some(id));
        assert_eq!(table.get(id), None);
    }

    #[test]
    fn a_path_has_one_session_at_a_time_and_an_id_is_never_used_again() {
        let mut table = SessionTable::default();
        let first = table.create(&path("a"), ":1.7", "app").expect("a session");
        assert_eq!(
            table.create(&path("a"), ":1.7", "other"),
            Err(RefusedSession::PathTaken)
        );
        table.close(&path("a"), ":1.7").expect("closed");
        let second = table.create(&path("a"), ":1.7", "app").expect("a session");
        assert_ne!(first, second);
    }

    #[test]
    fn a_session_is_only_where_the_frontend_puts_its_sessions() {
        let mut table = SessionTable::default();
        let long = path(&"a".repeat(MAX_PATH));
        for elsewhere in [
            "/org/freedesktop/portal/desktop",
            "/org/gnome/Shell",
            "/",
            &long,
        ] {
            assert_eq!(
                table.create(elsewhere, ":1.7", "app"),
                Err(RefusedSession::BadPath),
                "{elsewhere}"
            );
        }
    }

    #[test]
    fn one_application_cannot_take_every_session() {
        let mut table = SessionTable::default();
        for n in 0..MAX_SESSIONS_PER_APP {
            let made = table.create(&path(&format!("a{n}")), ":1.7", "greedy");
            assert!(made.is_ok());
        }
        assert_eq!(
            table.create(&path("more"), ":1.7", "greedy"),
            Err(RefusedSession::TooMany)
        );
        assert!(table.create(&path("b"), ":1.7", "other").is_ok());

        for n in table.sessions.len()..MAX_SESSIONS {
            let made = table.create(&path(&format!("c{n}")), ":1.7", &n.to_string());
            assert!(made.is_ok());
        }
        assert_eq!(
            table.create(&path("last"), ":1.7", "late"),
            Err(RefusedSession::TooMany)
        );
    }

    /// An application that comes and goes faster than its sessions are made leaves unused
    /// ones behind, which do not shut it out.
    #[test]
    fn the_sessions_an_application_never_used_make_room() {
        let mut table = SessionTable::default();
        let ids: Vec<_> = (0..MAX_SESSIONS_PER_APP)
            .map(|n| table.create(&path(&n.to_string()), ":1.7", "app"))
            .map(|made| made.expect("a session"))
            .collect();
        assert_eq!(table.make_room("other"), None);
        table.mark_used(ids[0]);
        assert_eq!(table.make_room("app").map(|s| s.id), Some(ids[1]));
        assert_eq!(table.make_room("app"), None, "there is room");
        let last = table.create(&path("last"), ":1.7", "app").expect("room");
        for id in ids.into_iter().chain([last]) {
            table.mark_used(id);
        }
        assert_eq!(table.make_room("app"), None, "all are used");
    }

    #[test]
    fn the_sessions_below_a_path_are_its_own_and_those_of_its_nodes() {
        let mut table = SessionTable::default();
        for name in ["tok", "tok/99", "token"] {
            table.create(&path(name), ":1.7", "app").expect("a session");
        }
        assert_eq!(table.within(&path("tok")), [path("tok"), path("tok/99")]);
        assert_eq!(table.within(&path("tok/99")), [path("tok/99")]);
        assert_eq!(table.within(&path("to")), [] as [String; 0]);

        let nested = path("tok/99");
        let above = node_above(&nested).expect("the first session's");
        assert_eq!(above, path("tok"));
        let sender = node_above(above).expect("the application's");
        assert_eq!(sender, format!("{SESSION_ROOT}1_7"));
        assert_eq!(node_above(sender), None);
    }

    #[test]
    fn no_session_is_made_after_the_end() {
        let mut table = SessionTable::default();
        let id = table.create(&path("a"), ":1.7", "app").expect("a session");
        assert_eq!(table.end().iter().map(|s| s.id).collect::<Vec<_>>(), [id]);
        assert_eq!(
            table.create(&path("b"), ":1.7", "app"),
            Err(RefusedSession::Ended)
        );
    }

    #[test]
    fn the_sessions_of_a_frontend_that_went_or_was_replaced_close() {
        let mut table = SessionTable::default();
        let old = table.create(&path("a"), ":1.7", "app").expect("a session");
        let new = table.create(&path("b"), ":1.9", "app").expect("a session");
        let closed = table.close_all_but(Some(":1.9"));
        assert_eq!(closed.iter().map(|s| s.id).collect::<Vec<_>>(), [old]);
        assert_eq!(
            (table.close_all_but(None).iter())
                .map(|s| s.id)
                .collect::<Vec<_>>(),
            [new]
        );
    }
}

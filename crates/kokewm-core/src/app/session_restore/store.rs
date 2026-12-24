// SPDX-License-Identifier: GPL-3.0-or-later
//! The sessions kokeWM remembers, within bounds (ADR-038). Pure: the caller gives the time,
//! the new ids and which sessions are in use.
//!
//! | Bound ([`Limits`]) | What goes |
//! |---|---|
//! | sessions | the one used longest ago of those not in use, one that remembers no toplevel first, then a sandboxed application's; if all are in use, the new session is not remembered. A sandboxed application's new session takes the place of another of a sandbox, never of one of the user's |
//! | the sessions of one sandboxed application | the same, of its own |
//! | toplevels of a session | the one used longest ago of those that are not open; if all are open, the new one is not remembered |
//! | the length of a toplevel's name | a longer one is not remembered |
//! | how far a window reaches ([`Remembered::is_within_bounds`]) | one past it is not remembered; what was remembered stays |
//! | age | a session, and a toplevel of one, used that long before the session used last goes as the store is read |
//! | the file's bytes | `format` leaves sessions out of it |
//!
//! A session that is not remembered works for its client all the same: what is asked of it
//! here does nothing.
//!
//! A session belongs to whom it was made for ([`Owner`]): asked for by anyone else, its id is
//! unknown, so that a sandboxed application neither reads nor takes another's.
//!
//! The file follows the store ([`Store::take_changed`]): what goes here goes there too.

use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use super::remembered::Remembered;
use crate::protocols::xdg_session_management::SessionId;

/// How much the store remembers.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) struct Limits {
    pub(crate) sessions: usize,
    /// The sessions of one sandboxed application.
    pub(crate) sandbox_sessions: usize,
    /// The toplevels of one session.
    pub(crate) toplevels: usize,
    /// The bytes of a toplevel's name.
    pub(crate) name_bytes: usize,
    /// The bytes of the file.
    pub(crate) file_bytes: usize,
    /// In seconds.
    pub(crate) age: u64,
}

impl Limits {
    /// What a session of kokeWM keeps (ADR-038 decision 5).
    pub(crate) const SESSION: Self = Self {
        sessions: 256,
        sandbox_sessions: 32,
        toplevels: 128,
        name_bytes: 512,
        file_bytes: 1 << 20,
        age: 180 * 24 * 60 * 60,
    };
}

/// Whom a session belongs to.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Owner {
    /// The user's programs outside any sandbox.
    User,
    /// An application of a sandbox (`wp_security_context_v1`).
    Sandboxed { engine: String, app_id: String },
}

/// A session as it is remembered.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Session {
    pub(crate) owner: Owner,
    /// When it was used last, in seconds since the epoch ([`Store::stamp`]).
    pub(crate) used: u64,
    pub(crate) toplevels: BTreeMap<String, Toplevel>,
}

/// A toplevel of a session as it is remembered.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Toplevel {
    pub(crate) used: u64,
    pub(crate) window: Remembered,
}

/// The sessions by their ids. A copy of all of them is cheap: it shares them.
pub(crate) type Sessions = BTreeMap<SessionId, Arc<Session>>;

/// The sessions remembered.
#[derive(Debug)]
pub(crate) struct Store {
    limits: Limits,
    sessions: Sessions,
    /// What the file holds of them changed since [`Self::take_changed`].
    changed: bool,
}

impl Store {
    /// The store of `sessions` as they were read at `now`, without what is past the limits.
    pub(crate) fn new(limits: Limits, sessions: BTreeMap<SessionId, Session>, now: u64) -> Self {
        // Ages are counted to the last use, not to a clock that is far ahead as the machine
        // starts: everything would be too old.
        let last = sessions.values().map(|session| session.used).max();
        let now = last.map_or(now, |last| last.min(now));
        let kept = |used: u64| now.saturating_sub(used) <= limits.age;
        let mut newest: Vec<(SessionId, Session)> = sessions.into_iter().collect();
        newest.sort_by_key(|(_, session)| Reverse(session.used));
        let mut of_sandboxes: BTreeMap<Owner, usize> = BTreeMap::new();
        let before = newest.len();
        newest.retain(|(_, session)| {
            let sandboxed = session.owner != Owner::User;
            let theirs = of_sandboxes.entry(session.owner.clone()).or_default();
            *theirs += 1;
            kept(session.used) && !(sandboxed && *theirs > limits.sandbox_sessions)
        });
        newest.truncate(limits.sessions);
        let mut changed = newest.len() != before;
        for (_, session) in &mut newest {
            let before = session.toplevels.len();
            session
                .toplevels
                .retain(|name, toplevel| kept(toplevel.used) && name.len() <= limits.name_bytes);
            while session.toplevels.len() > limits.toplevels {
                session.forget_oldest(|_| false);
            }
            changed |= session.toplevels.len() != before;
        }
        let sessions = newest.into_iter().map(|(id, one)| (id, Arc::new(one)));
        Self {
            limits,
            sessions: sessions.collect(),
            changed,
        }
    }

    /// All sessions, if what the file holds of them changed since the last call.
    pub(crate) fn take_changed(&mut self) -> Option<Sessions> {
        std::mem::take(&mut self.changed).then(|| self.sessions.clone())
    }

    /// Whether session `id` is remembered, and `owner`'s.
    pub(crate) fn is_of(&self, id: &SessionId, owner: &Owner) -> bool {
        let session = self.sessions.get(id);
        session.is_some_and(|session| session.owner == *owner)
    }

    /// Remembers the new session `id` of `owner` from `now` on, if there is room for it;
    /// `in_use` tells the sessions that must stay.
    pub(crate) fn add(
        &mut self,
        id: SessionId,
        owner: Owner,
        now: u64,
        in_use: impl Fn(&SessionId) -> bool,
    ) {
        let used = self.stamp(now);
        if self.make_room(&owner, in_use) {
            let session = Session {
                owner,
                used,
                toplevels: BTreeMap::new(),
            };
            self.sessions.insert(id, Arc::new(session));
        }
    }

    /// What is remembered of the toplevel `name` of session `id`.
    pub(crate) fn window(&self, id: &SessionId, name: &str) -> Option<&Remembered> {
        Some(&self.sessions.get(id)?.toplevels.get(name)?.window)
    }

    /// The toplevel `name` of session `id` is as `window` says; `open` tells the session's
    /// toplevels that are open. Returns whether what is remembered changed.
    pub(crate) fn remember(
        &mut self,
        id: &SessionId,
        name: &str,
        window: Remembered,
        now: u64,
        open: impl Fn(&str) -> bool,
    ) -> bool {
        let used = self.stamp(now);
        let limits = self.limits;
        let Some(session) = self.sessions.get_mut(id) else {
            return false;
        };
        let known = session.toplevels.get(name);
        if known.is_some_and(|known| known.window == window)
            || name.len() > limits.name_bytes
            || !window.is_within_bounds()
        {
            return false;
        }
        let is_new = known.is_none();
        let session = Arc::make_mut(session);
        if is_new && session.toplevels.len() >= limits.toplevels && !session.forget_oldest(open) {
            return false;
        }
        session.used = used;
        let toplevel = Toplevel { used, window };
        let _before = session.toplevels.insert(name.to_owned(), toplevel);
        self.changed = true;
        true
    }

    /// The toplevels of session `id` that are open are as `windows` says (`None`: what is
    /// remembered of that one stays).
    pub(crate) fn remember_all(
        &mut self,
        id: &SessionId,
        windows: Vec<(String, Option<Remembered>)>,
        now: u64,
    ) {
        let open: BTreeSet<String> = windows.iter().map(|(name, _)| name.clone()).collect();
        let Some(session) = self.sessions.get(id) else {
            return;
        };
        let closed = session
            .toplevels
            .keys()
            .filter(|name| !open.contains(*name));
        let left = self
            .limits
            .toplevels
            .saturating_sub(session.toplevels.len());
        // A client may open far more windows than are remembered: past them each costs nothing.
        let mut room = left + closed.count();
        for (name, window) in windows {
            let is_new = self.window(id, &name).is_none();
            if let Some(window) = window.filter(|_| !is_new || room > 0)
                && self.remember(id, &name, window, now, |name| open.contains(name))
                && is_new
            {
                room -= 1;
            }
        }
    }

    /// Session `id` was used at `now`, and its toplevels `open`.
    pub(crate) fn touch<'a>(
        &mut self,
        id: &SessionId,
        open: impl IntoIterator<Item = &'a str>,
        now: u64,
    ) {
        let now = self.stamp(now);
        let Some(session) = self.sessions.get_mut(id) else {
            return;
        };
        let session = Arc::make_mut(session);
        session.used = now;
        for name in open {
            if let Some(toplevel) = session.toplevels.get_mut(name) {
                toplevel.used = now;
            }
        }
        self.changed |= !session.toplevels.is_empty();
    }

    /// What is remembered of the toplevel `name` of session `id` is forgotten.
    pub(crate) fn forget(&mut self, id: &SessionId, name: &str) {
        if let Some(session) = self.sessions.get_mut(id)
            && session.toplevels.contains_key(name)
        {
            Arc::make_mut(session).toplevels.remove(name);
            self.changed = true;
        }
    }

    /// What is remembered as `from` in session `id` is `to`'s.
    pub(crate) fn rename(&mut self, id: &SessionId, from: &str, to: &str) {
        self.forget(id, to);
        let limit = self.limits.name_bytes;
        if let Some(session) = self.sessions.get_mut(id)
            && session.toplevels.contains_key(from)
        {
            let toplevels = &mut Arc::make_mut(session).toplevels;
            if let Some(toplevel) = toplevels.remove(from).filter(|_| to.len() <= limit) {
                toplevels.insert(to.to_owned(), toplevel);
            }
            self.changed = true;
        }
    }

    /// Session `id` is forgotten.
    pub(crate) fn remove(&mut self, id: &SessionId) {
        if let Some(session) = self.sessions.remove(id) {
            self.changed |= !session.toplevels.is_empty();
        }
    }

    /// What a use at `now` is noted as: later than every use before it, though the clock may
    /// have been set back, so that what was used last is known.
    fn stamp(&self, now: u64) -> u64 {
        let last = self.sessions.values().map(|session| session.used).max();
        last.map_or(now, |last| now.max(last.saturating_add(1)))
    }

    /// Makes room for one more session of `owner`. Returns whether there is.
    fn make_room(&mut self, owner: &Owner, in_use: impl Fn(&SessionId) -> bool) -> bool {
        let theirs = |session: &Session| session.owner == *owner;
        let is_user = *owner == Owner::User;
        let count = self.sessions.values().filter(|one| theirs(one)).count();
        if !is_user && count >= self.limits.sandbox_sessions {
            return self.evict(|id, session| theirs(session) && !in_use(id));
        }
        self.sessions.len() < self.limits.sessions
            || self.evict(|id, session| (is_user || session.owner != Owner::User) && !in_use(id))
    }

    /// Forgets the session used longest ago of those `may` lets go: first one that remembers
    /// no toplevel, then a sandboxed application's. Returns whether one went.
    fn evict(&mut self, may: impl Fn(&SessionId, &Session) -> bool) -> bool {
        let oldest = self
            .sessions
            .iter()
            .filter(|(id, session)| may(id, session))
            .min_by_key(|(_, session)| {
                let is_users = session.owner == Owner::User;
                (!session.toplevels.is_empty(), is_users, session.used)
            })
            .map(|(id, _)| id.clone());
        if let Some(oldest) = &oldest {
            self.remove(oldest);
        }
        oldest.is_some()
    }
}

impl Session {
    /// Forgets the toplevel used longest ago of those that are not `open`. Returns whether
    /// one went.
    fn forget_oldest(&mut self, open: impl Fn(&str) -> bool) -> bool {
        let oldest = self
            .toplevels
            .iter()
            .filter(|(name, _)| !open(name))
            .min_by_key(|(_, toplevel)| toplevel.used)
            .map(|(name, _)| name.clone());
        oldest.is_some_and(|oldest| self.toplevels.remove(&oldest).is_some())
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::{Limits, Owner, Remembered, Session, Store};
    use crate::app::session_restore::remembered::testing::window_at;
    use crate::protocols::xdg_session_management::SessionId;

    const FEW: Limits = Limits {
        sessions: 3,
        sandbox_sessions: 2,
        toplevels: 2,
        name_bytes: 8,
        file_bytes: 1 << 20,
        age: 100,
    };

    fn id(id: &str) -> SessionId {
        SessionId(id.into())
    }

    fn flatpak(app_id: &str) -> Owner {
        Owner::Sandboxed {
            engine: "flatpak".into(),
            app_id: app_id.into(),
        }
    }

    fn empty() -> Store {
        Store::new(FEW, BTreeMap::new(), 0)
    }

    /// Adds the session `new` of `owner` at `now`, with none in use.
    fn new_session(store: &mut Store, owner: &Owner, new: &str, now: u64) {
        store.add(id(new), owner.clone(), now, |_| false);
    }

    fn known(store: &Store) -> Vec<&str> {
        store.sessions.keys().map(|id| id.0.as_str()).collect()
    }

    #[test]
    fn a_session_is_known_to_its_owner_alone() {
        let owners = [Owner::User, flatpak("org.a"), flatpak("org.b")];
        for owner in &owners {
            let mut store = empty();
            new_session(&mut store, owner, "one", 0);
            for asker in &owners {
                let is_of = store.is_of(&id("one"), asker);
                assert_eq!(is_of, asker == owner, "{asker:?} asks {owner:?}'s");
            }
            assert!(!store.is_of(&id("two"), owner));
        }
    }

    #[test]
    fn nothing_is_remembered_of_a_session_that_is_not() {
        let mut store = empty();
        assert!(!store.remember(&id("one"), "w", window_at(0.0), 0, |_| true));
        store.touch(&id("one"), ["w"], 1);
        store.rename(&id("one"), "w", "v");
        assert_eq!(known(&store), Vec::<&str>::new());
        assert!(store.take_changed().is_none());
    }

    #[test]
    fn the_session_used_longest_ago_makes_room() {
        let mut store = empty();
        for (n, name) in ["a", "b", "c"].into_iter().enumerate() {
            new_session(&mut store, &Owner::User, name, n as u64);
            assert!(store.remember(&id(name), "w", window_at(0.0), n as u64, |_| true));
        }
        store.touch(&id("a"), ["w"], 5);
        new_session(&mut store, &Owner::User, "d", 6);
        assert_eq!(known(&store), ["a", "c", "d"]);
        // One that remembers nothing goes first, though it was used last.
        new_session(&mut store, &Owner::User, "e", 7);
        assert_eq!(known(&store), ["a", "c", "e"]);
    }

    #[test]
    fn a_session_in_use_is_not_forgotten_for_another() {
        let mut store = empty();
        for name in ["a", "b", "c"] {
            new_session(&mut store, &Owner::User, name, 0);
        }
        store.add(id("d"), Owner::User, 1, |used| used.0 != "b");
        assert_eq!(known(&store), ["a", "c", "d"]);
        store.add(id("e"), Owner::User, 2, |_| true);
        assert_eq!(
            known(&store),
            ["a", "c", "d"],
            "the new one is not remembered"
        );
    }

    /// A sandboxed application that asks for sessions without end forgets its own alone.
    #[test]
    fn a_sandboxed_application_has_so_many_sessions() {
        let mut store = empty();
        new_session(&mut store, &Owner::User, "user", 0);
        for (n, name) in ["a", "b", "c", "d"].into_iter().enumerate() {
            new_session(&mut store, &flatpak("org.a"), name, 1 + n as u64);
        }
        assert_eq!(known(&store), ["c", "d", "user"]);
    }

    #[test]
    fn the_toplevel_used_longest_ago_makes_room() {
        let mut store = empty();
        new_session(&mut store, &Owner::User, "s", 0);
        let names = |store: &Store| -> Vec<String> {
            let session = store.sessions.get(&id("s")).expect("known");
            session.toplevels.keys().cloned().collect()
        };
        let s = id("s");
        assert!(store.remember(&s, "a", window_at(0.0), 1, |_| true));
        assert!(store.remember(&s, "b", window_at(0.0), 2, |_| true));
        assert!(
            !store.remember(&s, "c", window_at(0.0), 3, |_| true),
            "all are open"
        );
        assert!(store.remember(&s, "c", window_at(0.0), 3, |name| name == "a"));
        assert_eq!(names(&store), ["a", "c"]);
        assert!(
            !store.remember(&s, "nine_long", window_at(0.0), 4, |_| false),
            "a name past the limit"
        );
        assert_eq!(names(&store), ["a", "c"]);
    }

    /// Of more windows than are remembered, as many as there is room for are: those that are
    /// remembered already first of all, and one that is closed makes room.
    #[test]
    fn of_many_open_toplevels_those_there_is_room_for_are_remembered() {
        let mut store = empty();
        new_session(&mut store, &Owner::User, "s", 0);
        let all = |names: &[&str], x: f64| -> Vec<(String, Option<Remembered>)> {
            let windows = names.iter().map(|name| (*name).to_owned());
            windows.map(|name| (name, Some(window_at(x)))).collect()
        };
        let names = |store: &Store| -> Vec<String> {
            let session = store.sessions.get(&id("s")).expect("known");
            session.toplevels.keys().cloned().collect()
        };
        store.remember_all(&id("s"), all(&["b", "c", "d"], 0.0), 1);
        assert_eq!(names(&store), ["b", "c"]);
        store.remember_all(&id("s"), all(&["a", "b", "c", "d"], 1.0), 2);
        assert_eq!(names(&store), ["b", "c"], "they are open still");
        assert_eq!(store.window(&id("s"), "c"), Some(&window_at(1.0)));
        store.remember_all(&id("s"), all(&["a", "c", "d"], 1.0), 3);
        assert_eq!(names(&store), ["a", "c"], "b is closed");
        // What cannot be told of a window now takes no room.
        let mut windows = all(&["a", "d"], 2.0);
        windows.insert(0, ("b".to_owned(), None));
        store.remember_all(&id("s"), windows, 4);
        assert_eq!(names(&store), ["a", "d"]);
    }

    #[test]
    fn the_same_window_again_is_no_change() {
        let mut store = empty();
        new_session(&mut store, &Owner::User, "s", 0);
        assert!(store.remember(&id("s"), "w", window_at(1.0), 1, |_| true));
        assert!(!store.remember(&id("s"), "w", window_at(1.0), 2, |_| true));
        assert!(store.remember(&id("s"), "w", window_at(2.0), 3, |_| true));
        assert_eq!(store.window(&id("s"), "w"), Some(&window_at(2.0)));
    }

    #[test]
    fn a_renamed_toplevel_keeps_what_is_remembered() {
        let mut store = empty();
        new_session(&mut store, &Owner::User, "s", 0);
        let s = id("s");
        store.remember(&s, "a", window_at(1.0), 1, |_| true);
        store.remember(&s, "b", window_at(2.0), 1, |_| true);
        store.rename(&s, "a", "b");
        assert_eq!(store.window(&s, "a"), None);
        assert_eq!(
            store.window(&s, "b"),
            Some(&window_at(1.0)),
            "over one only remembered"
        );
        store.rename(&s, "b", "nine_long");
        assert_eq!(store.window(&s, "nine_long"), None, "past the limit");
        assert!(store.take_changed().is_some());
        store.rename(&s, "nothing", "a");
        assert!(store.take_changed().is_none());
    }

    /// The sessions of `store` as they are read again.
    fn read(store: &Store) -> BTreeMap<SessionId, Session> {
        let sessions = store.sessions.iter();
        sessions
            .map(|(id, session)| (id.clone(), Session::clone(session)))
            .collect()
    }

    #[test]
    fn what_is_too_old_goes_as_the_store_is_read() {
        let mut store = empty();
        new_session(&mut store, &Owner::User, "old", 10);
        new_session(&mut store, &Owner::User, "new", 20);
        store.remember(&id("old"), "w", window_at(0.0), 30, |_| true);
        store.remember(&id("new"), "old", window_at(0.0), 40, |_| true);
        store.remember(&id("new"), "new", window_at(0.0), 150, |_| true);
        let sessions = read(&store);
        let mut store = Store::new(FEW, sessions.clone(), 150);
        assert_eq!(known(&store), ["new"]);
        assert_eq!(store.window(&id("new"), "old"), None);
        assert!(store.window(&id("new"), "new").is_some());
        assert!(store.take_changed().is_some(), "the file forgets them too");
        // The clock is far ahead as the machine starts, or was set back.
        for wrong in [1_000_000, 0] {
            let store = Store::new(FEW, sessions.clone(), wrong);
            assert!(store.window(&id("new"), "new").is_some(), "at {wrong}");
            assert_eq!(known(&store).contains(&"old"), wrong == 0);
        }
    }

    #[test]
    fn what_is_read_is_within_the_limits() {
        let mut much = Store::new(
            Limits {
                sessions: 100,
                sandbox_sessions: 100,
                toplevels: 100,
                name_bytes: 100,
                ..FEW
            },
            BTreeMap::new(),
            0,
        );
        for (n, name) in ["a", "b", "c", "d", "e"].into_iter().enumerate() {
            let owner = if n < 3 { flatpak("org.a") } else { Owner::User };
            new_session(&mut much, &owner, name, n as u64);
        }
        for name in ["one", "two", "three", "nine_long"] {
            much.remember(&id("e"), name, window_at(0.0), 9, |_| true);
        }
        let mut store = Store::new(FEW, read(&much), 9);
        assert_eq!(known(&store), ["c", "d", "e"]);
        let toplevels = &store.sessions[&id("e")].toplevels;
        assert_eq!(toplevels.keys().collect::<Vec<_>>(), ["three", "two"]);
        assert!(store.take_changed().is_some());
        let again = read(&store);
        assert!(Store::new(FEW, again, 9).take_changed().is_none());
    }

    /// What was used last is known though the clock was set back.
    #[test]
    fn what_is_used_after_the_clock_went_back_is_newest() {
        let mut store = empty();
        new_session(&mut store, &Owner::User, "z", 1_000);
        new_session(&mut store, &Owner::User, "y", 5);
        new_session(&mut store, &Owner::User, "x", 6);
        new_session(&mut store, &Owner::User, "w", 7);
        assert_eq!(known(&store), ["w", "x", "y"]);
    }

    /// The file is written again for what is in it alone.
    #[test]
    fn only_what_the_file_holds_is_a_change() {
        let mut store = empty();
        new_session(&mut store, &Owner::User, "s", 0);
        store.touch(&id("s"), [], 1);
        store.forget(&id("s"), "w");
        store.remove(&id("s"));
        assert!(store.take_changed().is_none(), "it remembers nothing");
        new_session(&mut store, &Owner::User, "s", 0);
        store.remember(&id("s"), "w", window_at(0.0), 1, |_| true);
        let all = store.take_changed().expect("changed");
        assert_eq!(all[&id("s")].toplevels["w"].window, window_at(0.0));
        assert!(store.take_changed().is_none());
        let changes: [fn(&mut Store); 5] = [
            |store| store.touch(&id("s"), ["w"], 1),
            |store| store.touch(&id("s"), [], 1),
            |store| store.rename(&id("s"), "w", "v"),
            |store| store.forget(&id("s"), "v"),
            |store| {
                store.remember(&id("s"), "w", window_at(0.0), 1, |_| true);
                store.take_changed();
                store.remove(&id("s"));
            },
        ];
        for (n, change) in changes.into_iter().enumerate() {
            change(&mut store);
            assert!(store.take_changed().is_some(), "change {n}");
        }
    }

    /// A session that makes room for another goes from the file too.
    #[test]
    fn what_makes_room_is_a_change() {
        let mut store = empty();
        for name in ["a", "b", "c"] {
            new_session(&mut store, &Owner::User, name, 0);
            store.remember(&id(name), "w", window_at(0.0), 0, |_| true);
        }
        store.take_changed();
        new_session(&mut store, &Owner::User, "d", 1);
        let all = store.take_changed().expect("changed");
        assert!(!all.contains_key(&id("a")));
    }

    /// A sandboxed application never pushes out a session of the user's.
    #[test]
    fn a_sandboxed_application_takes_no_place_of_the_users() {
        let mut store = empty();
        new_session(&mut store, &Owner::User, "a", 0);
        new_session(&mut store, &Owner::User, "b", 0);
        new_session(&mut store, &flatpak("org.a"), "c", 0);
        new_session(&mut store, &flatpak("org.b"), "d", 0);
        assert_eq!(known(&store), ["a", "b", "d"]);
        // Nor does the user's own while there is one of a sandbox, used later as it is.
        new_session(&mut store, &Owner::User, "e", 0);
        assert_eq!(known(&store), ["a", "b", "e"]);
        let mut store = empty();
        for name in ["a", "b", "c"] {
            new_session(&mut store, &Owner::User, name, 0);
        }
        new_session(&mut store, &flatpak("org.a"), "d", 0);
        assert_eq!(
            known(&store),
            ["a", "b", "c"],
            "the new one is not remembered"
        );
    }

    /// A client may give its window any size: one no file takes is not remembered.
    #[test]
    fn a_window_past_every_bound_is_not_remembered() {
        let mut store = empty();
        new_session(&mut store, &Owner::User, "s", 0);
        assert!(store.remember(&id("s"), "w", window_at(1.0), 1, |_| true));
        assert!(!store.remember(&id("s"), "w", window_at(2_000_000.0), 2, |_| true));
        assert_eq!(store.window(&id("s"), "w"), Some(&window_at(1.0)));
    }

    #[test]
    fn a_removed_session_is_unknown() {
        let mut store = empty();
        new_session(&mut store, &Owner::User, "s", 0);
        store.remove(&id("s"));
        assert!(!store.is_of(&id("s"), &Owner::User));
    }
}

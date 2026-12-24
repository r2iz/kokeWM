// SPDX-License-Identifier: GPL-3.0-or-later
//! The applications' sessions and their shortcuts, each with its number for the key router
//! and the keys it has, and the applications asked of this run (so that `kokectl shortcuts
//! list` still shows the ids of one that ended). Pure.

use koke_dbus::shortcuts::{AskedShortcut, BindRequest, BoundShortcut, SessionId};

use super::assign::{Assignment, assign, configured};
use crate::config::GlobalShortcutsConfig;
use crate::input::shortcut_keys::{ShortcutKey, ShortcutNumber};
use crate::input::table::BindingTable;

/// How many applications are remembered at most.
const MAX_KNOWN: usize = 64;

/// The sessions and their shortcuts.
#[derive(Debug, Default)]
pub(super) struct Registry {
    /// The number of the next shortcut (never used twice).
    next: u64,
    sessions: Vec<Session>,
    /// The shortcuts gone since the last [`Self::forget_retired`]: those held down are
    /// still to be told released.
    retired: Vec<(ShortcutNumber, SessionId, String)>,
    /// What each application asked for last, the latest one last.
    known: Vec<Known>,
    /// The reasons told ([`Changes::problems`]) that still hold.
    told: Vec<String>,
}

/// An application that bound shortcuts this run.
#[derive(Debug)]
pub(super) struct Known {
    pub(super) app_id: String,
    pub(super) shortcuts: Vec<AskedShortcut>,
    /// It asked that its keys be chosen ([`Registry::first_configure`]).
    configured: bool,
}

/// What an assignment of the keys changed.
#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct Changes {
    /// The sessions in which a shortcut has other keys now.
    pub(super) sessions: Vec<SessionId>,
    /// Why shortcuts do not get the keys the user gave them: each reason once for as long as
    /// the configuration and the bindings give it, however often an application binds.
    pub(super) problems: Vec<String>,
}

/// A session that bound shortcuts.
#[derive(Debug)]
pub(super) struct Session {
    id: SessionId,
    pub(super) app_id: String,
    pub(super) shortcuts: Vec<Shortcut>,
}

/// A shortcut of a session.
#[derive(Debug)]
pub(super) struct Shortcut {
    number: ShortcutNumber,
    pub(super) asked: AskedShortcut,
    pub(super) assignment: Assignment,
}

impl Registry {
    /// Binds `request`'s shortcuts to its session in place of those it had, without keys
    /// until [`Self::assign`]. True for an application not known yet.
    pub(super) fn bind(&mut self, request: BindRequest) -> bool {
        let BindRequest {
            session: id,
            app_id,
            shortcuts,
        } = request;
        let known = self.known.iter().position(|known| known.app_id == app_id);
        let known = known.map(|at| self.known.remove(at));
        if self.known.len() >= MAX_KNOWN {
            self.known.remove(0);
        }
        let new = known.is_none();
        self.known.push(Known {
            app_id: app_id.clone(),
            shortcuts: shortcuts.clone(),
            configured: known.is_some_and(|known| known.configured),
        });

        // A session that binds again keeps its place, and so its turn for keys.
        let at = match self.sessions.iter().position(|s| s.id == id) {
            Some(at) => at,
            None => {
                self.sessions.push(Session {
                    id,
                    app_id,
                    shortcuts: Vec::new(),
                });
                self.sessions.len() - 1
            }
        };
        let mut before = std::mem::take(&mut self.sessions[at].shortcuts);
        let shortcuts = shortcuts
            .into_iter()
            .map(|asked| {
                let kept = before.iter().position(|s| s.asked.id == asked.id);
                if let Some(at) = kept {
                    let shortcut = before.remove(at);
                    return Shortcut { asked, ..shortcut };
                }
                let number = ShortcutNumber(self.next);
                self.next += 1;
                Shortcut {
                    number,
                    asked,
                    assignment: Assignment::default(),
                }
            })
            .collect();
        self.retired
            .extend(before.into_iter().map(|s| (s.number, id, s.asked.id)));
        self.sessions[at].shortcuts = shortcuts;
        new
    }

    /// `session` has no shortcuts any longer (it closed, or its application was told that
    /// they are not bound).
    pub(super) fn close(&mut self, session: SessionId) {
        for closed in self.sessions.extract_if(.., |s| s.id == session) {
            let gone = closed.shortcuts.into_iter();
            self.retired
                .extend(gone.map(|s| (s.number, session, s.asked.id)));
        }
    }

    /// Whether the application of `session` asks for the first time that its keys be chosen
    /// (false also for a session that bound nothing).
    pub(super) fn first_configure(&mut self, session: SessionId) -> bool {
        let Some(session) = self.sessions.iter().find(|s| s.id == session) else {
            return false;
        };
        let known = (self.known.iter_mut()).find(|known| known.app_id == session.app_id);
        known.is_some_and(|known| !std::mem::replace(&mut known.configured, true))
    }

    /// Gives every shortcut its keys under `config` and `table`.
    pub(super) fn assign(
        &mut self,
        config: &GlobalShortcutsConfig,
        table: &BindingTable,
    ) -> Changes {
        let asked: Vec<(&str, &AskedShortcut)> = self
            .sessions
            .iter()
            .flat_map(|s| s.shortcuts.iter().map(|c| (s.app_id.as_str(), &c.asked)))
            .collect();
        let mut assigned = assign(config, table, &asked).into_iter();
        let holding: Vec<_> = (config.settings())
            .filter_map(|(app_id, id)| configured(config, table, app_id, id)?.problem)
            .collect();
        self.told.retain(|told| holding.contains(told));
        let mut changes = Changes::default();
        for session in &mut self.sessions {
            for shortcut in &mut session.shortcuts {
                let assignment = assigned.next().expect("one for each shortcut");
                if assignment.text() != shortcut.assignment.text()
                    && changes.sessions.last() != Some(&session.id)
                {
                    changes.sessions.push(session.id);
                }
                if let Some(problem) = &assignment.problem
                    && !self.told.contains(problem)
                {
                    self.told.push(problem.clone());
                    changes.problems.push(problem.clone());
                }
                shortcut.assignment = assignment;
            }
        }
        changes
    }

    /// The keys of the shortcuts that have any, for the key router.
    pub(super) fn keys(&self) -> Vec<ShortcutKey> {
        self.sessions
            .iter()
            .flat_map(|session| &session.shortcuts)
            .filter_map(|shortcut| {
                let given = shortcut.assignment.keys.as_ref()?;
                Some(ShortcutKey {
                    number: shortcut.number,
                    spec: given.spec,
                    consume: given.consume,
                    configured: given.configured,
                })
            })
            .collect()
    }

    /// The shortcuts of `session` as its application is told them.
    pub(super) fn bound(&self, session: SessionId) -> Vec<BoundShortcut> {
        self.sessions
            .iter()
            .filter(|s| s.id == session)
            .flat_map(|s| &s.shortcuts)
            .map(|shortcut| BoundShortcut {
                id: shortcut.asked.id.clone(),
                description: shortcut.asked.description.clone(),
                trigger: shortcut.assignment.text(),
            })
            .collect()
    }

    /// Whose the shortcut `number` is: its session and its id there.
    pub(super) fn name(&self, number: ShortcutNumber) -> Option<(SessionId, &str)> {
        let bound = self.sessions.iter().find_map(|session| {
            let shortcut = session.shortcuts.iter().find(|s| s.number == number)?;
            Some((session.id, shortcut.asked.id.as_str()))
        });
        bound.or_else(|| {
            let (_, session, id) = self.retired.iter().find(|(n, ..)| *n == number)?;
            Some((*session, id.as_str()))
        })
    }

    /// The shortcuts no longer bound were told released.
    pub(super) fn forget_retired(&mut self) {
        self.retired.clear();
    }

    /// The sessions, in the order they bound their shortcuts.
    pub(super) fn sessions(&self) -> &[Session] {
        &self.sessions
    }

    /// What each application asked for last, whether it still runs or not.
    pub(super) fn known(&self) -> &[Known] {
        &self.known
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::parse;
    use crate::input::binding::ModKey;

    fn request(session: u64, app_id: &str, ids: &[&str]) -> BindRequest {
        BindRequest {
            session: SessionId::from_raw(session),
            app_id: app_id.into(),
            shortcuts: ids
                .iter()
                .map(|id| AskedShortcut {
                    id: (*id).into(),
                    description: format!("{id}'s description"),
                    preferred_trigger: None,
                })
                .collect(),
        }
    }

    fn assign_with(registry: &mut Registry, text: &str) -> Vec<SessionId> {
        let config = parse(text).expect("a configuration").global_shortcuts;
        let changes = registry.assign(&config, &BindingTable::new(ModKey::Super));
        assert!(changes.problems.is_empty(), "{changes:?}");
        changes.sessions
    }

    fn triggers(registry: &Registry, session: u64) -> Vec<(String, String)> {
        registry
            .bound(SessionId::from_raw(session))
            .into_iter()
            .map(|s| (s.id, s.trigger))
            .collect()
    }

    fn own(id: &str, keys: &str) -> (String, String) {
        (id.into(), keys.into())
    }

    const TALK: &str = "[global_shortcuts.app]\ntalk = 'F13'";

    #[test]
    fn a_session_has_the_shortcuts_it_bound_last() {
        let mut registry = Registry::default();
        registry.bind(request(1, "app", &["talk", "mute"]));
        assert_eq!(assign_with(&mut registry, TALK), [SessionId::from_raw(1)]);
        assert_eq!(
            triggers(&registry, 1),
            [own("talk", "F13"), own("mute", "")]
        );
        let talk = registry.keys()[0].number;

        registry.bind(request(1, "app", &["deafen", "talk"]));
        assert_eq!(assign_with(&mut registry, TALK), [], "talk kept its keys");
        assert_eq!(
            triggers(&registry, 1),
            [own("deafen", ""), own("talk", "F13")]
        );
        assert_eq!(registry.keys()[0].number, talk, "still the same shortcut");
        assert_eq!(triggers(&registry, 2), []);
    }

    #[test]
    fn a_shortcut_no_longer_bound_has_its_name_until_its_release_was_told() {
        let mut registry = Registry::default();
        registry.bind(request(1, "app", &["talk"]));
        assign_with(&mut registry, TALK);
        let talk = registry.keys()[0].number;
        registry.bind(request(1, "app", &["mute"]));
        assert_eq!(registry.name(talk), Some((SessionId::from_raw(1), "talk")));
        registry.forget_retired();
        assert_eq!(registry.name(talk), None);
    }

    #[test]
    fn only_the_sessions_whose_keys_changed_are_told() {
        let mut registry = Registry::default();
        registry.bind(request(1, "app", &["talk"]));
        registry.bind(request(2, "other", &["talk"]));
        registry.bind(request(3, "app", &["talk", "mute"]));
        let ids = [1, 3].map(SessionId::from_raw);
        assert_eq!(assign_with(&mut registry, TALK), ids);
        assert_eq!(assign_with(&mut registry, TALK), []);
        assert_eq!(assign_with(&mut registry, ""), ids);
    }

    #[test]
    fn a_reason_for_keys_not_given_is_told_once() {
        let mut registry = Registry::default();
        registry.bind(request(1, "app", &["talk"]));
        registry.bind(request(2, "app", &["talk"]));
        let refused = parse("[global_shortcuts.app]\ntalk = 'Ctrl+Alt+F1'")
            .expect("a configuration")
            .global_shortcuts;
        let table = BindingTable::new(ModKey::Super);
        assert_eq!(registry.assign(&refused, &table).problems.len(), 1);
        assert_eq!(registry.assign(&refused, &table), Changes::default());

        registry.close(SessionId::from_raw(1));
        registry.bind(request(3, "app", &["talk"]));
        let again = registry.assign(&refused, &table);
        assert_eq!(again, Changes::default(), "the application asks on and on");

        assign_with(&mut registry, TALK);
        let broken_again = registry.assign(&refused, &table);
        assert_eq!(broken_again.problems.len(), 1);
    }

    #[test]
    fn a_closed_session_is_gone_but_its_application_is_remembered() {
        let mut registry = Registry::default();
        registry.bind(request(1, "app", &["talk"]));
        assign_with(&mut registry, TALK);
        let talk = registry.keys()[0].number;
        registry.close(SessionId::from_raw(1));
        assert!(registry.sessions().is_empty() && registry.keys().is_empty());
        assert!(registry.name(talk).is_some(), "its release may be told yet");
        registry.forget_retired();
        assert_eq!(registry.name(talk), None);
        let known = &registry.known()[0];
        assert_eq!(known.app_id, "app");
        assert_eq!(known.shortcuts[0].id, "talk");
    }

    /// `auto_assign` gives keys to the first that asks: binding again is no new turn.
    #[test]
    fn a_session_that_binds_again_keeps_its_turn_for_keys() {
        let wanting = |session, app_id: &str| {
            let mut request = request(session, app_id, &["a"]);
            request.shortcuts[0].preferred_trigger = Some("LOGO+F2".into());
            request
        };
        let mut registry = Registry::default();
        registry.bind(wanting(1, "first"));
        registry.bind(wanting(2, "second"));
        registry.bind(wanting(1, "first"));
        assign_with(&mut registry, "[global_shortcuts]\nauto_assign = true");
        assert_eq!(triggers(&registry, 1), [own("a", "Super+F2")]);
        assert_eq!(triggers(&registry, 2), [own("a", "")]);
    }

    /// What is written to the log once for each application, however often it asks.
    #[test]
    fn an_application_is_new_once_and_asks_for_its_keys_to_be_chosen_once() {
        let mut registry = Registry::default();
        let first = SessionId::from_raw(1);
        assert!(!registry.first_configure(first), "nothing is bound");
        assert!(registry.bind(request(1, "app", &["talk"])));
        assert!(registry.first_configure(first));
        assert!(!registry.first_configure(first));
        registry.close(first);
        assert!(!registry.bind(request(2, "app", &["mute"])));
        assert!(!registry.first_configure(SessionId::from_raw(2)));
        assert!(registry.bind(request(3, "other", &["talk"])));
    }

    #[test]
    fn a_bounded_number_of_applications_is_remembered_the_latest_ones() {
        let mut registry = Registry::default();
        for n in 0..MAX_KNOWN + 3 {
            registry.bind(request(1, &format!("app{n}"), &["a"]));
        }
        registry.bind(request(1, "app3", &["b"]));
        assert_eq!(registry.known().len(), MAX_KNOWN);
        assert_eq!(registry.known()[0].app_id, "app4");
        let last = registry.known().last().expect("an application");
        assert_eq!(last.app_id, "app3");
        assert_eq!(last.shortcuts[0].id, "b");
    }
}

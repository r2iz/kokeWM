// SPDX-License-Identifier: GPL-3.0-or-later
//! The applications' global shortcuts (ADR-037): the compositor's side of the
//! GlobalShortcuts portal, which koke-dbus serves on the session bus.
//!
//! An application binds shortcuts by ids of its own; the user gives them keys in
//! `[global_shortcuts]` (`assign`). The key router takes or watches those keys (`input::
//! shortcut_keys`), a physical keyboard's alone: no virtual keyboard and no agent sets a
//! shortcut off. This module keeps whose shortcut is whose (`registry`), gives the router
//! the keys again when the shortcuts, the configuration or the policy's bindings change,
//! and tells the portal each press and its release. The release always follows: it comes
//! with the key's own, or before it when the screen locks, the VT leaves, the input goes to
//! another machine (`input_capture`), or the shortcut is bound no longer or has other keys.

mod assign;
#[cfg(all(test, feature = "testkit"))]
mod face_tests;
mod list;
#[cfg(all(test, feature = "testkit"))]
mod portal_app;
mod registry;
#[cfg(all(test, feature = "testkit"))]
mod tests;

use koke_dbus::shortcuts::{
    BindRequest, BoundShortcut, SessionId, ShortcutsBackend, ShortcutsHandle,
};
use koke_dbus::{Answer, Reply};
use koke_time::Clock as _;

use super::State;
use super::portal::{PortalBackend, PortalQuery};
use crate::input::shortcut_keys::Edge;
use registry::Registry;

/// The applications' shortcuts and the portal they are told through.
#[derive(Default)]
pub(super) struct GlobalShortcuts {
    /// `None` before the D-Bus thread starts: no application is there then.
    portal: Option<ShortcutsHandle>,
    registry: Registry,
}

/// What the portal asks.
#[derive(Debug)]
pub(crate) enum ShortcutsQuery {
    /// Bind an application's shortcuts to its session.
    Bind(BindRequest, Answer<Vec<BoundShortcut>>),
    /// The shortcuts a session has.
    Bound(SessionId, Answer<Vec<BoundShortcut>>),
    /// An application asks that the user be let choose its keys.
    Configure(SessionId),
    /// A session closed.
    Closed(SessionId),
}

impl ShortcutsBackend for PortalBackend {
    fn bind(&self, request: BindRequest) -> Reply<Vec<BoundShortcut>> {
        let (answer, reply) = Reply::channel();
        self.ask(PortalQuery::Shortcuts(ShortcutsQuery::Bind(
            request, answer,
        )));
        reply
    }

    fn shortcuts(&self, session: SessionId) -> Reply<Vec<BoundShortcut>> {
        let (answer, reply) = Reply::channel();
        self.ask(PortalQuery::Shortcuts(ShortcutsQuery::Bound(
            session, answer,
        )));
        reply
    }

    fn configure(&self, session: SessionId) {
        self.ask(PortalQuery::Shortcuts(ShortcutsQuery::Configure(session)));
    }

    fn closed(&self, session: SessionId) {
        self.ask(PortalQuery::Shortcuts(ShortcutsQuery::Closed(session)));
    }
}

impl State {
    /// Tells the portal behind `handle` of the shortcuts from now on.
    pub(crate) fn link_shortcuts(&mut self, handle: ShortcutsHandle) {
        self.global_shortcuts.portal = Some(handle);
    }

    /// Answers the portal's `query`.
    pub(super) fn answer_shortcuts(&mut self, query: ShortcutsQuery) {
        match query {
            ShortcutsQuery::Bind(request, answer) => {
                let session = request.session;
                let new = self.global_shortcuts.registry.bind(request);
                // The answer tells the session its keys.
                self.reassign_shortcuts(Some(session));
                let bound = self.global_shortcuts.registry.bound(session);
                if new {
                    tracing::info!(
                        shortcuts = bound.len(),
                        without_keys = bound.iter().filter(|s| s.trigger.is_empty()).count(),
                        "an application binds global shortcuts (kokectl shortcuts list)"
                    );
                }
                answer.send(bound);
            }
            ShortcutsQuery::Bound(session, answer) => {
                answer.send(self.global_shortcuts.registry.bound(session));
            }
            ShortcutsQuery::Configure(session) => {
                if self.global_shortcuts.registry.first_configure(session) {
                    tracing::info!(
                        "an application asks for the keys of its global shortcuts to be \
                         chosen: [global_shortcuts] in config.toml has them (kokectl \
                         shortcuts list)"
                    );
                }
            }
            ShortcutsQuery::Closed(session) => {
                self.global_shortcuts.registry.close(session);
                self.reassign_shortcuts(None);
            }
        }
    }

    /// The configuration or the bindings changed: the shortcuts' keys follow them.
    pub(super) fn assign_global_shortcuts(&mut self) {
        self.reassign_shortcuts(None);
    }

    /// Gives every shortcut its keys anew, and tells the sessions whose keys changed but
    /// `answered`. A shortcut held down whose keys changed is told released first.
    fn reassign_shortcuts(&mut self, answered: Option<SessionId>) {
        let config = self.config().global_shortcuts.clone();
        let registry = &mut self.global_shortcuts.registry;
        let changes = registry.assign(&config, self.input.bindings());
        for problem in &changes.problems {
            tracing::warn!(
                problem,
                "a global shortcut does not get its configured keys"
            );
        }
        self.input.shortcut_keys().set(registry.keys());
        let now = super::input::micros(self.clock.now());
        self.tell_shortcut_edges(now);
        let Some(portal) = &self.global_shortcuts.portal else {
            return;
        };
        for session in (changes.sessions.into_iter()).filter(|s| Some(*s) != answered) {
            portal.changed(session, self.global_shortcuts.registry.bound(session));
        }
    }

    /// No global shortcut is held any longer: the screen locks, or the VT leaves.
    pub(super) fn release_global_shortcuts(&mut self) {
        self.input.shortcut_keys().release_all();
        let now = super::input::micros(self.clock.now());
        self.tell_shortcut_edges(now);
    }

    /// Tells the portal the shortcuts that went down and those held no longer, at `time_us`.
    pub(super) fn tell_shortcut_edges(&mut self, time_us: u64) {
        let edges = self.input.shortcut_keys().take_edges();
        let GlobalShortcuts { portal, registry } = &mut self.global_shortcuts;
        if let Some(portal) = portal {
            for edge in edges {
                let (Edge::Down(number) | Edge::Up(number)) = edge;
                let Some((session, id)) = registry.name(number) else {
                    continue;
                };
                let (id, time_ms) = (id.to_owned(), time_us / 1000);
                match edge {
                    Edge::Down(_) => portal.activated(session, id, time_ms),
                    Edge::Up(_) => portal.deactivated(session, id, time_ms),
                }
            }
        }
        registry.forget_retired();
    }
}

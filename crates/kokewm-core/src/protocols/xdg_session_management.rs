// SPDX-License-Identifier: GPL-3.0-or-later
//! xdg-session-management-v1, version 1, as kokeWM serves it (ADR-038): a client asks for a
//! session by the id it kept from an earlier run, and names the toplevels whose places it
//! wants back. This module only speaks the protocol: which sessions are in use
//! ([`XdgSessions`]), by whom, under which names their toplevels are, and the objects' lives.
//! What is remembered of a session, and what restoring one does, are the
//! [`SessionManagementHandler`]'s.
//!
//! Lives:
//! - A session is in use from its `get_session` until its object goes (`destroy`, `remove`,
//!   its client's end) or another client that may use it asks for it: the first is then told
//!   `replaced`. The same client asking for one it uses is the error `in_use`.
//! - Of one client so many sessions are in use at once ([`MOST_IN_USE`]); it gets the ones past
//!   that as new ones that are never in use.
//! - A session's object that is not in use any more is inert, as are the toplevel sessions
//!   made from it: their requests do nothing, and the toplevels added through it are inert
//!   from the start.
//! - A name is taken from its `add_toplevel` or `restore_toplevel` until its toplevel goes or
//!   is removed. A name the session only remembers is not taken (`add_toplevel` then forgets
//!   what was remembered): a client that opens a window again under its name is not ended.
//! - A toplevel session's object that goes leaves its toplevel in the session, as the
//!   protocol says; one whose toplevel went or was removed is inert.
//!
//! Strings: the bindings decode them, a byte that is not UTF-8 becoming U+FFFD, so that a
//! string that holds U+FFFD is taken as one that was not UTF-8 (`invalid_session_id`,
//! `invalid_name`).
//!
//! Every object the protocol makes is counted in the census under the key the caller gives.

#[cfg(test)]
mod tests;
pub(crate) mod wire;

use koke_resource::census::{Census, CensusKey, Tracked};
use smithay::reexports::wayland_server::backend::{ClientId, GlobalId};
use smithay::reexports::wayland_server::{
    Client, DataInit, Dispatch, DisplayHandle, GlobalDispatch, New, Resource, WEnum,
};
use smithay::wayland::{Dispatch2, GlobalDispatch2};
use wayland_protocols::xdg::shell::server::xdg_toplevel::XdgToplevel;

use wire::server::xdg_session_manager_v1::{self, XdgSessionManagerV1};
use wire::server::xdg_session_v1::{self, XdgSessionV1};
use wire::server::xdg_toplevel_session_v1::{self, XdgToplevelSessionV1};

pub(crate) use wire::server::xdg_session_manager_v1::Reason;

/// The version of the global (the protocol has one).
pub(crate) const VERSION: u32 = 1;

/// How many sessions one client uses at once: an application has one, and kokeWM goes through
/// all of them.
const MOST_IN_USE: usize = 64;

/// A session's id: what its client keeps to ask for it again.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) struct SessionId(pub(crate) String);

/// The session a client got for a `get_session`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct OpenedSession {
    pub(crate) id: SessionId,
    /// It is the one the client asked for (it is told `restored`), not a new one (`created`).
    pub(crate) known: bool,
}

/// What the compositor does with what the sessions' clients ask.
pub(crate) trait SessionManagementHandler {
    /// The sessions in use.
    fn xdg_sessions(&mut self) -> &mut XdgSessions;

    /// `client` asks for the session `asked` (`None`: a new one) for `reason`: the one it
    /// asks for if it is remembered and `client` may use it, else a new one. A session it
    /// returns that is in use is taken from the client that uses it.
    fn session_opened(
        &mut self,
        client: &Client,
        reason: Reason,
        asked: Option<&SessionId>,
    ) -> OpenedSession;

    /// The id of a session a client gets past the ones it may use at once: nothing is
    /// remembered of it, whoever asks for it.
    fn spare_session(&mut self) -> SessionId;

    /// Session `id` is not in use any more, or (`taken_over`) used from now on by the client it
    /// was just opened for: what is remembered of it stays as it is. [`Self::xdg_sessions`]
    /// still holds the use that ends.
    fn session_closed(&mut self, id: &SessionId, taken_over: bool);

    /// The client of session `id`, which is not in use any more, has it forgotten.
    fn session_removed(&mut self, id: &SessionId);

    /// Whether `toplevel`'s surface had its first commit, after which it is not restored.
    fn is_committed(&self, toplevel: &XdgToplevel) -> bool;

    /// `toplevel` joined session `id` as `name`: `anew`, or to be restored to what is
    /// remembered under that name.
    fn toplevel_added(&mut self, id: &SessionId, name: &str, toplevel: &XdgToplevel, anew: bool);

    /// What is remembered as `name` in session `id` is to be forgotten; its toplevel, if it
    /// is there, has left the session.
    fn toplevel_removed(&mut self, id: &SessionId, name: &str);

    /// What session `id` remembers as `from` is `to`'s from now on.
    fn toplevel_renamed(&mut self, id: &SessionId, from: &str, to: &str);
}

/// Creates the `xdg_session_manager_v1` global on `display`, for the clients `can_view` lets
/// see it.
pub(crate) fn create_global<D>(
    display: &DisplayHandle,
    can_view: impl Fn(&Client) -> bool + Send + Sync + 'static,
) -> GlobalId
where
    D: GlobalDispatch<XdgSessionManagerV1, ManagerGlobal> + 'static,
{
    display.create_global::<D, XdgSessionManagerV1, _>(
        VERSION,
        ManagerGlobal {
            can_view: Box::new(can_view),
        },
    )
}

/// The global's data: who may see it.
pub(crate) struct ManagerGlobal {
    can_view: Box<dyn Fn(&Client) -> bool + Send + Sync>,
}

/// Identifies one use of a session, never reused: a session that is taken over and one that
/// is asked for again are other uses of the same id.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
struct Use(u64);

/// The sessions in use.
#[derive(Debug)]
pub(crate) struct XdgSessions {
    census: Census,
    key: CensusKey,
    next: u64,
    in_use: Vec<InUse>,
}

/// A session in use.
#[derive(Debug)]
struct InUse {
    by: Use,
    id: SessionId,
    client: ClientId,
    object: XdgSessionV1,
    toplevels: Vec<Named>,
}

/// A toplevel of a session in use, and its name there.
#[derive(Debug)]
struct Named {
    name: String,
    toplevel: XdgToplevel,
    /// `None`: its client let go of it, and the toplevel is in the session all the same.
    object: Option<XdgToplevelSessionV1>,
}

impl XdgSessions {
    /// No session in use; every object the protocol makes is counted in `census` as `key`.
    pub(crate) fn new(census: Census, key: CensusKey) -> Self {
        Self {
            census,
            key,
            next: 0,
            in_use: Vec::new(),
        }
    }

    /// The session `toplevel` is in, and its name there.
    pub(crate) fn name_of(&self, toplevel: &XdgToplevel) -> Option<(&SessionId, &str)> {
        self.in_use.iter().find_map(|session| {
            let named = session.toplevels.iter().find(|t| t.toplevel == *toplevel)?;
            Some((&session.id, named.name.as_str()))
        })
    }

    /// The toplevels of session `id`, by their names, while it is in use.
    pub(crate) fn toplevels_of(
        &self,
        id: &SessionId,
    ) -> impl Iterator<Item = (&str, &XdgToplevel)> {
        self.in_use
            .iter()
            .find(|session| session.id == *id)
            .into_iter()
            .flat_map(|session| &session.toplevels)
            .map(|named| (named.name.as_str(), &named.toplevel))
    }

    /// The sessions in use.
    pub(crate) fn ids(&self) -> impl Iterator<Item = &SessionId> {
        self.in_use.iter().map(|session| &session.id)
    }

    /// The toplevels of the sessions in use, each with its session and its name there.
    pub(crate) fn toplevels(&self) -> impl Iterator<Item = (&SessionId, &str, &XdgToplevel)> {
        self.in_use.iter().flat_map(|session| {
            let named = session.toplevels.iter();
            named.map(|named| (&session.id, named.name.as_str(), &named.toplevel))
        })
    }

    /// Tells the client of `toplevel` that it is restored with the configure that follows.
    pub(crate) fn tell_restored(&self, toplevel: &XdgToplevel) {
        let object = self
            .in_use
            .iter()
            .flat_map(|session| &session.toplevels)
            .find(|named| named.toplevel == *toplevel)
            .and_then(|named| named.object.as_ref());
        if let Some(object) = object {
            object.restored();
        }
    }

    /// `toplevel` is gone: its name is free, and its toplevel session inert.
    pub(crate) fn toplevel_gone(&mut self, toplevel: &XdgToplevel) {
        for session in &mut self.in_use {
            session
                .toplevels
                .retain(|named| named.toplevel != *toplevel);
        }
    }

    fn of(&self, by: Use) -> Option<&InUse> {
        self.in_use.iter().find(|session| session.by == by)
    }

    fn of_mut(&mut self, by: Use) -> Option<&mut InUse> {
        self.in_use.iter_mut().find(|session| session.by == by)
    }

    fn next_use(&mut self) -> Use {
        self.next += 1;
        Use(self.next)
    }

    fn track(&self) -> Tracked {
        self.census.track(self.key)
    }
}

/// The data of a bound manager.
#[derive(Debug)]
pub(crate) struct ManagerData {
    _tracked: Tracked,
}

/// The data of a session's object.
#[derive(Debug)]
pub(crate) struct SessionData {
    by: Use,
    _tracked: Tracked,
}

/// The data of a toplevel session's object.
#[derive(Debug)]
pub(crate) struct ToplevelSessionData {
    by: Use,
    _tracked: Tracked,
}

/// Ends the use `by` of a session, which it returns; `taken_over`: another client uses it.
fn close<D: SessionManagementHandler>(state: &mut D, by: Use, taken_over: bool) -> Option<InUse> {
    let id = state.xdg_sessions().of(by)?.id.clone();
    state.session_closed(&id, taken_over);
    let sessions = state.xdg_sessions();
    let at = sessions.in_use.iter().position(|s| s.by == by)?;
    Some(sessions.in_use.remove(at))
}

/// Whether the bindings decoded `text` from bytes that were UTF-8 (the module's
/// documentation).
fn is_utf8(text: &str) -> bool {
    !text.contains(char::REPLACEMENT_CHARACTER)
}

impl<D> GlobalDispatch2<XdgSessionManagerV1, D> for ManagerGlobal
where
    D: Dispatch<XdgSessionManagerV1, ManagerData> + SessionManagementHandler + 'static,
{
    fn bind(
        &self,
        state: &mut D,
        _display: &DisplayHandle,
        _client: &Client,
        resource: New<XdgSessionManagerV1>,
        data_init: &mut DataInit<'_, D>,
    ) {
        let _tracked = state.xdg_sessions().track();
        data_init.init(resource, ManagerData { _tracked });
    }

    fn can_view(&self, client: &Client) -> bool {
        (self.can_view)(client)
    }
}

impl<D> Dispatch2<XdgSessionManagerV1, D> for ManagerData
where
    D: Dispatch<XdgSessionV1, SessionData> + SessionManagementHandler + 'static,
{
    fn request(
        &self,
        state: &mut D,
        client: &Client,
        manager: &XdgSessionManagerV1,
        request: xdg_session_manager_v1::Request,
        _display: &DisplayHandle,
        data_init: &mut DataInit<'_, D>,
    ) {
        use xdg_session_manager_v1::Error;
        let (new, reason, asked) = match request {
            xdg_session_manager_v1::Request::GetSession {
                id,
                reason,
                session_id,
            } => (id, reason, session_id.map(SessionId)),
            // The destructor does the rest; the sessions stay.
            xdg_session_manager_v1::Request::Destroy => return,
        };
        let WEnum::Value(reason) = reason else {
            manager.post_error(Error::InvalidReason, "the reason is not one of the enum's");
            return;
        };
        if asked.as_ref().is_some_and(|asked| !is_utf8(&asked.0)) {
            manager.post_error(Error::InvalidSessionId, "the session id is not UTF-8");
            return;
        }
        let used_by_it = |asked: &SessionId, state: &mut D| {
            state
                .xdg_sessions()
                .in_use
                .iter()
                .any(|session| session.id == *asked && session.client == client.id())
        };
        if asked.as_ref().is_some_and(|asked| used_by_it(asked, state)) {
            manager.post_error(Error::InUse, "this client already uses the session");
            return;
        }
        let theirs = state.xdg_sessions().in_use.iter();
        if theirs.filter(|one| one.client == client.id()).count() >= MOST_IN_USE {
            let id = state.spare_session();
            let sessions = state.xdg_sessions();
            let by = sessions.next_use();
            let _tracked = sessions.track();
            let object = data_init.init(new, SessionData { by, _tracked });
            object.created(id.0);
            return;
        }
        let opened = state.session_opened(client, reason, asked.as_ref());
        let before = state
            .xdg_sessions()
            .in_use
            .iter()
            .find(|session| session.id == opened.id)
            .map(|session| session.by);
        if let Some(replaced) = before.and_then(|by| close(state, by, true)) {
            replaced.object.replaced();
        }
        let sessions = state.xdg_sessions();
        let by = sessions.next_use();
        let _tracked = sessions.track();
        let object = data_init.init(new, SessionData { by, _tracked });
        if opened.known {
            object.restored();
        } else {
            object.created(opened.id.0.clone());
        }
        sessions.in_use.push(InUse {
            by,
            id: opened.id,
            client: client.id(),
            object,
            toplevels: Vec::new(),
        });
    }
}

impl<D> Dispatch2<XdgSessionV1, D> for SessionData
where
    D: Dispatch<XdgToplevelSessionV1, ToplevelSessionData> + SessionManagementHandler + 'static,
{
    fn request(
        &self,
        state: &mut D,
        _client: &Client,
        session: &XdgSessionV1,
        request: xdg_session_v1::Request,
        _display: &DisplayHandle,
        data_init: &mut DataInit<'_, D>,
    ) {
        match request {
            // The destructor ends its use (`destroyed`).
            xdg_session_v1::Request::Destroy => {}
            xdg_session_v1::Request::Remove => {
                if let Some(removed) = close(state, self.by, false) {
                    state.session_removed(&removed.id);
                }
            }
            xdg_session_v1::Request::AddToplevel { id, toplevel, name } => {
                self.add(state, session, (id, &toplevel, name), false, data_init);
            }
            xdg_session_v1::Request::RestoreToplevel { id, toplevel, name } => {
                self.add(state, session, (id, &toplevel, name), true, data_init);
            }
            xdg_session_v1::Request::RemoveToplevel { name } => {
                let Some(used) = state.xdg_sessions().of_mut(self.by) else {
                    return;
                };
                used.toplevels.retain(|named| named.name != name);
                let id = used.id.clone();
                state.toplevel_removed(&id, &name);
            }
        }
    }

    fn destroyed(&self, state: &mut D, _client: ClientId, _session: &XdgSessionV1) {
        let _closed = close(state, self.by, false);
    }
}

impl SessionData {
    /// `add_toplevel` or, with `restore`, `restore_toplevel` of `(id, toplevel, name)`.
    fn add<D>(
        &self,
        state: &mut D,
        session: &XdgSessionV1,
        (id, toplevel, name): (New<XdgToplevelSessionV1>, &XdgToplevel, String),
        restore: bool,
        data_init: &mut DataInit<'_, D>,
    ) where
        D: Dispatch<XdgToplevelSessionV1, ToplevelSessionData> + SessionManagementHandler + 'static,
    {
        use xdg_session_v1::Error;
        let committed = restore && state.is_committed(toplevel);
        let sessions = state.xdg_sessions();
        let _tracked = sessions.track();
        let data = ToplevelSessionData {
            by: self.by,
            _tracked,
        };
        let Some(used) = sessions.of(self.by) else {
            data_init.init(id, data);
            return;
        };
        let error = if !is_utf8(&name) {
            Some((Error::InvalidName, "the name is not UTF-8"))
        } else if sessions.name_of(toplevel).is_some() {
            Some((Error::AlreadyAdded, "the toplevel is in a session already"))
        } else if used.toplevels.iter().any(|named| named.name == name) {
            Some((Error::NameInUse, "another toplevel has the name"))
        } else if committed {
            Some((Error::AlreadyMapped, "the toplevel had its first commit"))
        } else {
            None
        };
        if let Some((error, why)) = error {
            session.post_error(error, why);
            return;
        }
        let session_id = used.id.clone();
        let object = data_init.init(id, data);
        if let Some(used) = sessions.of_mut(self.by) {
            used.toplevels.push(Named {
                name: name.clone(),
                toplevel: toplevel.clone(),
                object: Some(object),
            });
        }
        state.toplevel_added(&session_id, &name, toplevel, !restore);
    }
}

impl<D> Dispatch2<XdgToplevelSessionV1, D> for ToplevelSessionData
where
    D: SessionManagementHandler + 'static,
{
    fn request(
        &self,
        state: &mut D,
        _client: &Client,
        object: &XdgToplevelSessionV1,
        request: xdg_toplevel_session_v1::Request,
        _display: &DisplayHandle,
        _data_init: &mut DataInit<'_, D>,
    ) {
        let to = match request {
            xdg_toplevel_session_v1::Request::Rename { name } => name,
            xdg_toplevel_session_v1::Request::Destroy => return,
        };
        let Some(used) = state.xdg_sessions().of_mut(self.by) else {
            return;
        };
        let of_object = |named: &Named| named.object.as_ref() == Some(object);
        let Some(at) = used.toplevels.iter().position(of_object) else {
            return;
        };
        let from = used.toplevels[at].name.clone();
        if from == to {
            return;
        }
        // The interface has no errors of its own: the session's are meant.
        let error = if !is_utf8(&to) {
            Some((xdg_session_v1::Error::InvalidName, "the name is not UTF-8"))
        } else if used.toplevels.iter().any(|named| named.name == to) {
            Some((
                xdg_session_v1::Error::NameInUse,
                "another toplevel has the name",
            ))
        } else {
            None
        };
        if let Some((error, why)) = error {
            used.object.post_error(error, why);
            return;
        }
        used.toplevels[at].name.clone_from(&to);
        let id = used.id.clone();
        state.toplevel_renamed(&id, &from, &to);
    }

    fn destroyed(&self, state: &mut D, _client: ClientId, object: &XdgToplevelSessionV1) {
        let used = state.xdg_sessions().of_mut(self.by);
        for named in used.into_iter().flat_map(|used| &mut used.toplevels) {
            if named.object.as_ref() == Some(object) {
                named.object = None;
            }
        }
    }
}

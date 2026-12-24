// SPDX-License-Identifier: GPL-3.0-or-later
//! xdg-session-management-v1 as a [`TestClient`] uses it: an application asks for its session
//! (a new one, or by the id it kept) and adds its toplevels to it, by name, anew or to be
//! restored. What the compositor tells each session and toplevel session is kept in the order
//! it came; a toplevel session's `restored` with how many configures its toplevel had got by
//! then.

use std::ffi::CStr;

use wayland_client::backend::protocol::{Argument, Message};
use wayland_client::protocol::wl_registry::WlRegistry;
use wayland_client::{Connection, Dispatch, Proxy, QueueHandle, WEnum, delegate_noop};

use super::{ClientError, ClientToplevel, Events, TestClient};
use crate::protocols::xdg_session_management::wire::client::xdg_session_manager_v1::{
    self, Reason, XdgSessionManagerV1,
};
use crate::protocols::xdg_session_management::wire::client::xdg_session_v1::{self, XdgSessionV1};
use crate::protocols::xdg_session_management::wire::client::xdg_toplevel_session_v1::{
    self, XdgToplevelSessionV1,
};

/// A session a [`TestClient`] asked for.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct ClientSession(usize);

/// A toplevel session a [`TestClient`] made.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct ClientToplevelSession(usize);

/// Why a client asks for its session.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum SessionReason {
    Launch,
    Recover,
    SessionRestore,
}

/// What a session was told.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SessionEvent {
    /// `created`, with the session's id.
    Created(String),
    Restored,
    Replaced,
}

/// The global, the sessions asked for and what they were told.
#[derive(Default)]
pub(super) struct Sessions {
    global: Option<(WlRegistry, u32)>,
    manager: Option<XdgSessionManagerV1>,
    sessions: Vec<(XdgSessionV1, Vec<SessionEvent>)>,
    toplevels: Vec<ToplevelSession>,
}

struct ToplevelSession {
    object: XdgToplevelSessionV1,
    toplevel: ClientToplevel,
    /// For each `restored`: the configures its toplevel had got before it.
    restored: Vec<usize>,
}

impl Sessions {
    /// The registry announced the global as `name`.
    pub(super) fn announced(&mut self, registry: &WlRegistry, name: u32) {
        self.global = Some((registry.clone(), name));
    }
}

impl From<SessionReason> for Reason {
    fn from(reason: SessionReason) -> Self {
        match reason {
            SessionReason::Launch => Self::Launch,
            SessionReason::Recover => Self::Recover,
            SessionReason::SessionRestore => Self::SessionRestore,
        }
    }
}

impl TestClient {
    /// The session manager, bound the first time.
    fn session_manager(&mut self) -> Result<XdgSessionManagerV1, ClientError> {
        let sessions = &mut self.events.sessions;
        if let Some(manager) = &sessions.manager {
            return Ok(manager.clone());
        }
        let (registry, name) = sessions
            .global
            .as_ref()
            .ok_or(ClientError::MissingGlobal("xdg_session_manager_v1"))?;
        let manager: XdgSessionManagerV1 = registry.bind(*name, 1, &self.queue.handle(), ());
        sessions.manager = Some(manager.clone());
        Ok(manager)
    }

    /// Asks for the session `id` (`None`: a new one).
    pub fn get_session(
        &mut self,
        reason: SessionReason,
        id: Option<&str>,
    ) -> Result<ClientSession, ClientError> {
        self.get_session_as(WEnum::Value(reason.into()), id)
    }

    /// Asks for a new session for a reason the protocol does not have.
    pub fn get_session_for_no_reason(&mut self) -> Result<ClientSession, ClientError> {
        self.get_session_as(WEnum::Unknown(9), None)
    }

    fn get_session_as(
        &mut self,
        reason: WEnum<Reason>,
        id: Option<&str>,
    ) -> Result<ClientSession, ClientError> {
        let manager = self.session_manager()?;
        let key = self.events.sessions.sessions.len();
        let request = xdg_session_manager_v1::Request::GetSession {
            reason,
            session_id: id.map(str::to_owned),
        };
        let data = self.queue.handle().make_data::<XdgSessionV1, usize>(key);
        let session: XdgSessionV1 = manager
            .send_constructor(request, data)
            .expect("a live manager");
        self.events.sessions.sessions.push((session, Vec::new()));
        Ok(ClientSession(key))
    }

    /// Destroys the manager; the next session binds another.
    pub fn destroy_session_manager(&mut self) {
        if let Some(manager) = self.events.sessions.manager.take() {
            manager.destroy();
        }
    }

    fn session(&self, session: ClientSession) -> &XdgSessionV1 {
        &self.events.sessions.sessions[session.0].0
    }

    /// Adds `toplevel` to `session` as `name`, anew.
    pub fn add_to_session(
        &mut self,
        session: ClientSession,
        toplevel: ClientToplevel,
        name: &str,
    ) -> Result<ClientToplevelSession, ClientError> {
        self.name_in_session(session, toplevel, name, false)
    }

    /// Adds `toplevel` to `session` as `name`, to be restored.
    pub fn restore_in_session(
        &mut self,
        session: ClientSession,
        toplevel: ClientToplevel,
        name: &str,
    ) -> Result<ClientToplevelSession, ClientError> {
        self.name_in_session(session, toplevel, name, true)
    }

    fn name_in_session(
        &mut self,
        session: ClientSession,
        toplevel: ClientToplevel,
        name: &str,
        restore: bool,
    ) -> Result<ClientToplevelSession, ClientError> {
        let xdg_toplevel = self.xdg_toplevel(toplevel)?.clone();
        let qh = self.queue.handle();
        let key = self.events.sessions.toplevels.len();
        let session = self.session(session);
        let object = if restore {
            session.restore_toplevel(&xdg_toplevel, name.into(), &qh, key)
        } else {
            session.add_toplevel(&xdg_toplevel, name.into(), &qh, key)
        };
        self.events.sessions.toplevels.push(ToplevelSession {
            object,
            toplevel,
            restored: Vec::new(),
        });
        Ok(ClientToplevelSession(key))
    }

    /// Destroys the wl_surface of `toplevel`, whose role stays: out of the order the protocol
    /// wants.
    pub fn destroy_surface_alone(&mut self, toplevel: ClientToplevel) -> Result<(), ClientError> {
        self.events.wl_surface(toplevel.into())?.destroy();
        Ok(())
    }

    /// Has the toplevel `name` of `session` forgotten.
    pub fn remove_from_session(&self, session: ClientSession, name: &str) {
        self.session(session).remove_toplevel(name.into());
    }

    /// Destroys `session`, which stays remembered.
    pub fn destroy_session(&self, session: ClientSession) {
        self.session(session).destroy();
    }

    /// Has `session` forgotten.
    pub fn remove_session(&self, session: ClientSession) {
        self.session(session).remove();
    }

    /// Renames the toplevel of `toplevel` in its session.
    pub fn rename_in_session(&self, toplevel: ClientToplevelSession, name: &str) {
        self.events.sessions.toplevels[toplevel.0]
            .object
            .rename(name.into());
    }

    /// Renames the toplevel of `toplevel` to `name`, whatever its bytes are.
    pub fn rename_in_session_to_bytes(&self, toplevel: ClientToplevelSession, name: &CStr) {
        let object = &self.events.sessions.toplevels[toplevel.0].object;
        let rename = Message {
            sender_id: object.id(),
            opcode: xdg_toplevel_session_v1::REQ_RENAME_OPCODE,
            args: [Argument::Str(Some(Box::new(name.to_owned())))]
                .into_iter()
                .collect(),
        };
        let backend = object.backend().upgrade();
        // A request on a closed connection does nothing.
        if let Some(backend) = backend {
            let _ = backend.send_request(rename, None, None);
        }
    }

    /// Destroys the object of `toplevel`, which stays in its session.
    pub fn destroy_toplevel_session(&self, toplevel: ClientToplevelSession) {
        self.events.sessions.toplevels[toplevel.0].object.destroy();
    }

    /// What `session` was told, in order.
    pub fn session_events(&self, session: ClientSession) -> &[SessionEvent] {
        &self.events.sessions.sessions[session.0].1
    }

    /// The id `session` was given as it was created.
    pub fn session_id(&self, session: ClientSession) -> Option<String> {
        self.session_events(session).iter().find_map(|event| {
            let SessionEvent::Created(id) = event else {
                return None;
            };
            Some(id.clone())
        })
    }

    /// For each `restored` `toplevel` was told: the configures it had got before.
    pub fn restored_after(&self, toplevel: ClientToplevelSession) -> &[usize] {
        &self.events.sessions.toplevels[toplevel.0].restored
    }
}

impl Dispatch<XdgSessionV1, usize> for Events {
    fn event(
        events: &mut Self,
        _: &XdgSessionV1,
        event: xdg_session_v1::Event,
        key: &usize,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        events.sessions.sessions[*key].1.push(match event {
            xdg_session_v1::Event::Created { session_id } => SessionEvent::Created(session_id),
            xdg_session_v1::Event::Restored => SessionEvent::Restored,
            xdg_session_v1::Event::Replaced => SessionEvent::Replaced,
        });
    }
}

impl Dispatch<XdgToplevelSessionV1, usize> for Events {
    fn event(
        events: &mut Self,
        _: &XdgToplevelSessionV1,
        event: xdg_toplevel_session_v1::Event,
        key: &usize,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let xdg_toplevel_session_v1::Event::Restored = event;
        let toplevel = events.sessions.toplevels[*key].toplevel;
        let configures = events.toplevel(toplevel).map_or(0, |t| t.configures.len());
        events.sessions.toplevels[*key].restored.push(configures);
    }
}

delegate_noop!(Events: ignore XdgSessionManagerV1);

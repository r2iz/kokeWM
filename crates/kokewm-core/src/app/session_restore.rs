// SPDX-License-Identifier: GPL-3.0-or-later
//! The applications' sessions (xdg-session-management-v1, ADR-038): an application that asks
//! for its session again after a restart, its own or kokeWM's, gets its windows back where
//! they were. The protocol is `protocols::xdg_session_management`'s; here is what kokeWM
//! remembers and what it does with it.
//!
//! | Module | Its part |
//! |---|---|
//! | [`remembered`] | what is remembered of a window, and where that puts it on the outputs there are |
//! | [`store`] | the sessions remembered: whose they are, and how many |
//! | [`format`], [`disk`] | their file in the state directory, which a thread of its own writes |
//! | [`windows`] | reads the windows into the store, and puts the restored ones back |
//! | [`workspaces`] | takes them into their workspaces once those are there |
//!
//! Whose a session is: the user's programs' outside any sandbox, together, or one sandboxed
//! application's ([`store::Owner`]). A session asked for by anyone else is unknown to them: they
//! get a new one, and whoever uses it is not told `replaced`.
//!
//! `[session] restore = false` (followed as the configuration is reloaded): the global goes
//! (a client that saw it may still bind it), and nothing is remembered or restored. What is
//! remembered already stays, but for what its clients have forgotten, and so does the session
//! of a client that asks for it meanwhile.
//!
//! The exit ends the remembering before it lets the clients go ([`State::end_session_restore`]):
//! what the windows of clients that lose their connection do then is not how the user left them.

mod disk;
mod format;
mod remembered;
mod store;
#[cfg(all(test, feature = "testkit"))]
mod tests;
mod windows;
mod workspaces;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

use koke_resource::census::Census;
use koke_time::{Clock, MonoTime};
use rustix::rand::{GetRandomFlags, getrandom};
use smithay::reexports::wayland_protocols::xdg::shell::server::xdg_toplevel::XdgToplevel;
use smithay::reexports::wayland_server::backend::GlobalId;
use smithay::reexports::wayland_server::{Client, DisplayHandle, Resource};

use super::State;
use super::census_keys::SESSION_HANDLES;
use super::client::{ClientSandbox, ClientState};
use super::clock::seconds_since_epoch;
use crate::protocols::xdg_session_management::{
    self, OpenedSession, Reason, SessionId, SessionManagementHandler, XdgSessions,
};
use crate::wm::WindowId;
use disk::{Disk, DiskError, Pace};
use store::{Limits, Owner, Store};
pub(super) use workspaces::RestoredGroup;

/// How long an application takes at most to open again the windows it had: from its asking for
/// its session, or, at login, from kokeWM's start. One it opens later is one the user asks for
/// ([`windows::Scope`]).
const RESTART: Duration = Duration::from_secs(60);

/// The sessions, and the windows being restored.
#[derive(Debug)]
pub(crate) struct SessionRestore {
    display: DisplayHandle,
    /// `[session] restore` is on.
    global: Option<GlobalId>,
    sessions: XdgSessions,
    /// Why each session in use was asked for, and when.
    asked: BTreeMap<SessionId, (Reason, MonoTime)>,
    store: Store,
    /// Their file; `None`: they are remembered in memory alone.
    disk: Option<Disk>,
    /// The state directory whose sessions are not read yet.
    unread: Option<PathBuf>,
    /// When the session started, until when nothing is a client of its start.
    started: Option<MonoTime>,
    /// The exit began: nothing is remembered any more.
    ended: bool,
    /// How many ids were made for sessions nothing is remembered of.
    spare: u64,
    windows: windows::Restoring,
}

impl SessionRestore {
    /// Creates the global on `display`; the sessions are remembered in memory until
    /// [`State::start_session_restore`]. Every object of the protocol is counted in `census`.
    pub(super) fn new(display: &DisplayHandle, census: &Census) -> Self {
        Self {
            display: display.clone(),
            global: Some(create_global(display)),
            sessions: XdgSessions::new(census.clone(), SESSION_HANDLES),
            asked: BTreeMap::new(),
            store: Store::new(Limits::SESSION, BTreeMap::new(), 0),
            disk: None,
            unread: None,
            started: None,
            ended: false,
            spare: 0,
            windows: windows::Restoring::default(),
        }
    }

    /// Whether windows are remembered and restored.
    fn is_on(&self) -> bool {
        self.global.is_some() && !self.ended
    }

    /// Reads the sessions of the state directory, if there is one not read yet, and writes them
    /// from now on.
    fn open_store(&mut self) {
        let Some(state) = self.unread.take() else {
            return;
        };
        let sessions = match Disk::open(&state, Limits::SESSION.file_bytes, Pace::SESSION) {
            Ok((disk, sessions)) => {
                tracing::info!(
                    sessions = sessions.len(),
                    "the applications' sessions are read"
                );
                self.disk = Some(disk);
                sessions
            }
            Err(DiskError::InUse) => {
                tracing::info!(
                    "another kokeWM keeps the applications' sessions: this one forgets its own \
                     as it ends"
                );
                return;
            }
            Err(DiskError::Io(e)) => {
                tracing::warn!(%e, "cannot keep the applications' sessions: they are forgotten as kokeWM ends");
                return;
            }
        };
        self.store = Store::new(Limits::SESSION, sessions, seconds_since_epoch());
    }

    /// Has what changed in the store written to its file, until the exit began.
    fn save(&mut self) {
        if !self.ended
            && let Some(disk) = &self.disk
            && let Some(sessions) = self.store.take_changed()
        {
            disk.changed(sessions);
        }
    }

    /// The windows of session `id` were in use until now.
    fn touch(&mut self, id: &SessionId) {
        let open = self.sessions.toplevels_of(id).map(|(name, _)| name);
        self.store.touch(id, open, seconds_since_epoch());
    }

    /// Makes a session for `owner` (`None`: one kokeWM cannot tell from others) at `now`, and
    /// returns its id. It is remembered while sessions are, if there is room and an owner.
    fn new_session(&mut self, owner: Option<Owner>, now: u64) -> SessionId {
        let id = match new_id() {
            Ok(id) => id,
            Err(e) => {
                tracing::warn!(%e, "no randomness for a session's id: it is not remembered");
                return self.spare_id();
            }
        };
        if let Some(owner) = owner.filter(|_| self.is_on()) {
            let sessions = &self.sessions;
            let in_use = |id: &SessionId| sessions.ids().any(|used| used == id);
            self.store.add(id.clone(), owner, now, in_use);
        }
        id
    }

    /// An id for a session nothing is remembered of.
    fn spare_id(&mut self) -> SessionId {
        self.spare += 1;
        SessionId(format!("not-remembered-{}", self.spare))
    }
}

/// The global, which every client sees: a client is told of it before it binds it, and one
/// refused then would be ended.
fn create_global(display: &DisplayHandle) -> GlobalId {
    xdg_session_management::create_global::<State>(display, |_| true)
}

impl State {
    /// The session starts with the state directory `state`: the applications' sessions in it
    /// are the ones remembered, unless `[session] restore` is off.
    pub(super) fn start_session_restore(&mut self, state: Option<&Path>) {
        let restore = &mut self.session_restore;
        restore.started = Some(self.clock.now());
        restore.unread = state.map(Path::to_path_buf);
        if restore.is_on() {
            restore.open_store();
        }
    }

    /// Follows `[session] restore` of the configuration that applies now.
    pub(super) fn session_restore_configured(&mut self) {
        let on = self.config().session.restore;
        let restore = &mut self.session_restore;
        if restore.global.is_some() == on || restore.ended {
            return;
        }
        tracing::info!(
            restore = on,
            by = "configuration",
            "the applications' sessions"
        );
        if on {
            restore.global = Some(create_global(&restore.display));
            restore.open_store();
            restore.windows.look_again();
        } else {
            if let Some(global) = restore.global.take() {
                restore.display.disable_global::<Self>(global);
            }
            restore.windows = windows::Restoring::default();
        }
    }

    /// The exit begins: the windows are remembered as they are now, and nothing after.
    pub(super) fn end_session_restore(&mut self) {
        self.follow_windows();
        let restore = &mut self.session_restore;
        if restore.is_on() {
            let in_use: Vec<SessionId> = restore.sessions.ids().cloned().collect();
            for id in &in_use {
                restore.touch(id);
            }
        }
        restore.save();
        restore.ended = true;
        if let Some(disk) = &mut restore.disk {
            disk.close();
        }
    }

    /// Whether the session just started, its `[[startup]]` programs with it.
    pub(super) fn is_login(&self) -> bool {
        self.session_restore
            .started
            .is_some_and(|started| self.clock.now().saturating_duration_since(started) < RESTART)
    }

    /// How much of a window comes back that the client of `toplevel` restores in session `id`.
    fn restored_scope(&self, id: &SessionId, toplevel: &XdgToplevel) -> windows::Scope {
        let Some(&(reason, asked)) = self.session_restore.asked.get(id) else {
            return windows::Scope::Shown;
        };
        let of_login = || {
            let client = toplevel.client();
            let data = client.as_ref().and_then(Client::get_data::<ClientState>);
            self.is_login() && data.is_some_and(ClientState::is_of_login)
        };
        let restarts = match reason {
            Reason::Launch => of_login(),
            _ => self.clock.now().saturating_duration_since(asked) < RESTART,
        };
        if restarts {
            windows::Scope::Whole
        } else {
            windows::Scope::Shown
        }
    }

    /// The window of `toplevel`.
    fn window_of_toplevel(&self, toplevel: &XdgToplevel) -> Option<WindowId> {
        let toplevel = self.globals.shell.xdg_shell.get_toplevel(toplevel)?;
        self.window_of(toplevel.wl_surface())
    }
}

impl SessionManagementHandler for State {
    fn xdg_sessions(&mut self) -> &mut XdgSessions {
        &mut self.session_restore.sessions
    }

    fn session_opened(
        &mut self,
        client: &Client,
        reason: Reason,
        asked: Option<&SessionId>,
    ) -> OpenedSession {
        let (now, epoch) = (self.clock.now(), seconds_since_epoch());
        let owner = owner_of(client);
        let sandboxed = owner != Some(Owner::User);
        let restore = &mut self.session_restore;
        let is_theirs = |asked: &&SessionId| {
            let owner = owner.as_ref();
            owner.is_some_and(|owner| restore.store.is_of(asked, owner))
        };
        let known = asked.filter(is_theirs).cloned();
        let opened = OpenedSession {
            known: known.is_some(),
            id: known.unwrap_or_else(|| restore.new_session(owner, epoch)),
        };
        restore.store.touch(&opened.id, [], epoch);
        // The id is a secret between the client and kokeWM.
        tracing::debug!(
            ?reason,
            asked = asked.is_some(),
            known = opened.known,
            sandboxed,
            "an application opens its session"
        );
        restore.asked.insert(opened.id.clone(), (reason, now));
        opened
    }

    fn spare_session(&mut self) -> SessionId {
        self.session_restore.spare_id()
    }

    fn session_closed(&mut self, id: &SessionId, taken_over: bool) {
        if self.session_restore.is_on() {
            self.follow_windows();
            self.session_restore.touch(id);
        }
        if !taken_over {
            self.session_restore.asked.remove(id);
        }
    }

    fn session_removed(&mut self, id: &SessionId) {
        self.session_restore.store.remove(id);
    }

    fn is_committed(&self, toplevel: &XdgToplevel) -> bool {
        self.window_of_toplevel(toplevel)
            .and_then(|id| self.windows.get(id))
            .is_some_and(super::windows::WindowRecord::is_committed)
    }

    fn toplevel_added(&mut self, id: &SessionId, name: &str, toplevel: &XdgToplevel, anew: bool) {
        let window = self.window_of_toplevel(toplevel);
        if let Some(window) = window {
            self.session_restore.windows.forget(window);
        }
        if anew {
            self.session_restore.store.forget(id, name);
        } else if let Some(window) = window
            && self.session_restore.is_on()
        {
            let scope = self.restored_scope(id, toplevel);
            self.expect_restored(window, (id, name), scope);
        }
        self.session_restore.windows.look_again();
    }

    fn toplevel_removed(&mut self, id: &SessionId, name: &str) {
        self.session_restore.store.forget(id, name);
    }

    fn toplevel_renamed(&mut self, id: &SessionId, from: &str, to: &str) {
        self.session_restore.store.rename(id, from, to);
        self.session_restore.windows.look_again();
    }
}

/// Whose the sessions of `client` are; `None`: a sandboxed one that does not say what it is.
fn owner_of(client: &Client) -> Option<Owner> {
    match client.get_data::<ClientState>()?.sandbox() {
        None => Some(Owner::User),
        Some(ClientSandbox { engine, app_id, .. }) => Some(Owner::Sandboxed {
            engine: engine.clone()?,
            app_id: app_id.clone()?,
        }),
    }
}

/// A new session's id, which nobody else can guess: whoever knows it may ask for the session.
fn new_id() -> rustix::io::Result<SessionId> {
    let mut bytes = [0u8; 16];
    getrandom(&mut bytes, GetRandomFlags::empty())?;
    Ok(SessionId(
        bytes.iter().map(|b| format!("{b:02x}")).collect(),
    ))
}

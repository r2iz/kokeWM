// SPDX-License-Identifier: GPL-3.0-or-later
//! The GlobalShortcuts portal's backend (ADR-037): kokeWM itself answers xdg-desktop-portal
//! for `org.freedesktop.impl.portal.GlobalShortcuts`, under a backend name of its own.
//!
//! The compositor implements [`ShortcutsBackend`] (which keys the user gave an application's
//! shortcuts) and tells the presses and releases through a [`ShortcutsHandle`]. Both name a
//! session by its [`SessionId`]; the bus paths, the frontend and its sessions stay here.
//! Only the frontend (the owner of `org.freedesktop.portal.Desktop`) is answered, and only
//! it is sent the signals: no other client of the bus learns when a key is pressed. What an
//! application writes is bounded and cleaned before the compositor sees it (`intake`).

mod face;
#[cfg(feature = "testing")]
mod fake;
mod intake;
mod sessions;

use std::sync::Arc;

pub(crate) use face::{GlobalShortcutsFace, Portal};
#[cfg(feature = "testing")]
pub use fake::{FakeShortcutsBackend, ShortcutsRecorder, ToldShortcuts};

use crate::Reply;

/// The compositor's side of the GlobalShortcuts portal. Called on the D-Bus thread: each
/// method only sends the question on and returns at once.
pub trait ShortcutsBackend: Send + Sync {
    /// Binds `request`'s shortcuts to its session, in place of those it had: every one of
    /// them, each with the keys that set it off now. Dropping the answer refuses the call.
    fn bind(&self, request: BindRequest) -> Reply<Vec<BoundShortcut>>;

    /// The shortcuts `session` has bound (none before its first [`Self::bind`]).
    fn shortcuts(&self, session: SessionId) -> Reply<Vec<BoundShortcut>>;

    /// The application of `session` asks that the user be let choose its keys.
    fn configure(&self, session: SessionId);

    /// `session` closed: its shortcuts are bound no longer. One that bound nothing is no
    /// error.
    fn closed(&self, session: SessionId);
}

/// A session of an application with the portal: never the same for two sessions of one
/// service.
#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SessionId(pub(crate) u64);

impl SessionId {
    /// The session numbered `n` (a test's).
    #[cfg(feature = "testing")]
    pub fn from_raw(n: u64) -> Self {
        Self(n)
    }
}

/// The shortcuts an application binds to its session.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BindRequest {
    /// Its session.
    pub session: SessionId,
    /// The application, as the frontend names it (empty when it cannot tell).
    pub app_id: String,
    /// The shortcuts, each id once.
    pub shortcuts: Vec<AskedShortcut>,
}

/// A shortcut as an application asks for it. Its strings are bounded and hold no control
/// character.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AskedShortcut {
    /// Names it within the application (never empty).
    pub id: String,
    /// What it does, for people.
    pub description: String,
    /// The keys the application would like, in the shortcuts specification's syntax
    /// (`CTRL+ALT+a`).
    pub preferred_trigger: Option<String>,
}

/// A shortcut of a session, as the application is told it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BoundShortcut {
    /// Names it within the application.
    pub id: String,
    /// What it does, for people.
    pub description: String,
    /// The keys that set it off, for people; empty when it has none.
    pub trigger: String,
}

/// The compositor's shortcuts, to be served by
/// [`DbusService::start_with_shortcuts`](crate::DbusService::start_with_shortcuts).
pub struct GlobalShortcuts {
    pub(crate) backend: Arc<dyn ShortcutsBackend>,
    pub(crate) handle: ShortcutsHandle,
    pub(crate) notices: async_channel::Receiver<Notice>,
}

impl GlobalShortcuts {
    /// The shortcuts of `backend`, and the handle the compositor tells their presses and
    /// changes through.
    pub fn new(backend: Arc<dyn ShortcutsBackend>) -> (Self, ShortcutsHandle) {
        let (tx, notices) = async_channel::unbounded();
        let handle = ShortcutsHandle(tx);
        let shortcuts = Self {
            backend,
            handle: handle.clone(),
            notices,
        };
        (shortcuts, handle)
    }
}

/// What the compositor tells the portal. Sending never blocks the compositor, and nothing
/// happens for a session that is not there any more.
#[derive(Clone, Debug)]
pub struct ShortcutsHandle(async_channel::Sender<Notice>);

/// What the portal is told.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Notice {
    Activated(Press),
    Deactivated(Press),
    Changed(SessionId, Vec<BoundShortcut>),
    /// The session at this path closed: its object goes, now that its `Close` returned.
    Closed(String),
}

/// A press or a release of a shortcut.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Press {
    pub(crate) session: SessionId,
    pub(crate) id: String,
    pub(crate) time_ms: u64,
}

impl ShortcutsHandle {
    /// The keys of `session`'s shortcut `id` went down at `time_ms` (`Activated`).
    pub fn activated(&self, session: SessionId, id: String, time_ms: u64) {
        let press = Press {
            session,
            id,
            time_ms,
        };
        let _ = self.0.try_send(Notice::Activated(press));
    }

    /// `session`'s shortcut `id` is held no longer, since `time_ms` (`Deactivated`).
    pub fn deactivated(&self, session: SessionId, id: String, time_ms: u64) {
        let press = Press {
            session,
            id,
            time_ms,
        };
        let _ = self.0.try_send(Notice::Deactivated(press));
    }

    /// The keys of `session`'s shortcuts changed: all of them as they are now
    /// (`ShortcutsChanged`).
    pub fn changed(&self, session: SessionId, shortcuts: Vec<BoundShortcut>) {
        let _ = self.0.try_send(Notice::Changed(session, shortcuts));
    }

    /// Whether the portal is served, or may be yet: false once it is known that nobody asks
    /// through it (its face is not published, or the connection to the bus closed).
    pub fn is_served(&self) -> bool {
        !self.0.is_closed()
    }

    /// The object of the session at `path` goes once the call under way returned.
    pub(crate) fn closed(&self, path: String) {
        let _ = self.0.try_send(Notice::Closed(path));
    }

    /// The portal is served no longer.
    pub(crate) fn ended(&self) {
        self.0.close();
    }
}

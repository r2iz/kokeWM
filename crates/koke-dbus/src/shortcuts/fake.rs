// SPDX-License-Identifier: GPL-3.0-or-later
//! Test support (feature `testing`): a fake compositor behind the GlobalShortcuts portal, and
//! a portal without a bus that records what a compositor tells it.

use std::sync::{Mutex, PoisonError};

use super::{BindRequest, BoundShortcut, Notice, SessionId, ShortcutsBackend, ShortcutsHandle};
use crate::Reply;

/// What a compositor told the portal, with the session.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ToldShortcuts {
    /// The shortcut went down, at the time in ms.
    Activated(SessionId, String, u64),
    /// The shortcut is held no longer, since the time in ms.
    Deactivated(SessionId, String, u64),
    /// The session's shortcuts as they are now.
    Changed(SessionId, Vec<BoundShortcut>),
}

/// Records what is told through its [`ShortcutsHandle`].
#[derive(Debug)]
pub struct ShortcutsRecorder(async_channel::Receiver<Notice>);

impl ShortcutsRecorder {
    /// The handle a compositor tells through, and the recorder.
    pub fn new() -> (ShortcutsHandle, Self) {
        let (tx, notices) = async_channel::unbounded();
        (ShortcutsHandle(tx), Self(notices))
    }

    /// What was told since the last call, in order.
    pub fn take(&self) -> Vec<ToldShortcuts> {
        std::iter::from_fn(|| self.0.try_recv().ok())
            .filter_map(|notice| match notice {
                Notice::Activated(p) => Some(ToldShortcuts::Activated(p.session, p.id, p.time_ms)),
                Notice::Deactivated(p) => {
                    Some(ToldShortcuts::Deactivated(p.session, p.id, p.time_ms))
                }
                Notice::Changed(session, shortcuts) => {
                    Some(ToldShortcuts::Changed(session, shortcuts))
                }
                Notice::Closed(_) => None,
            })
            .collect()
    }
}

/// A compositor that gives every shortcut the keys its application would like, and records
/// what it is asked.
#[derive(Debug, Default)]
pub struct FakeShortcutsBackend {
    asked: Mutex<Asked>,
}

#[derive(Debug, Default)]
struct Asked {
    bound: Vec<BindRequest>,
    configured: Vec<SessionId>,
    closed: Vec<SessionId>,
}

impl FakeShortcutsBackend {
    /// The sessions' bindings in the order they were asked for.
    pub fn bound(&self) -> Vec<BindRequest> {
        self.asked().bound.clone()
    }

    /// The sessions whose configuration was asked for.
    pub fn configured(&self) -> Vec<SessionId> {
        self.asked().configured.clone()
    }

    /// The sessions that closed.
    pub fn closed_sessions(&self) -> Vec<SessionId> {
        self.asked().closed.clone()
    }

    fn asked(&self) -> std::sync::MutexGuard<'_, Asked> {
        self.asked.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

fn as_asked(request: &BindRequest) -> Vec<BoundShortcut> {
    request
        .shortcuts
        .iter()
        .map(|shortcut| BoundShortcut {
            id: shortcut.id.clone(),
            description: shortcut.description.clone(),
            trigger: shortcut.preferred_trigger.clone().unwrap_or_default(),
        })
        .collect()
}

impl ShortcutsBackend for FakeShortcutsBackend {
    fn bind(&self, request: BindRequest) -> Reply<Vec<BoundShortcut>> {
        let bound = as_asked(&request);
        self.asked().bound.push(request);
        Reply::ready(bound)
    }

    fn shortcuts(&self, session: SessionId) -> Reply<Vec<BoundShortcut>> {
        let asked = self.asked();
        let request = asked.bound.iter().rev().find(|r| r.session == session);
        Reply::ready(request.map(as_asked).unwrap_or_default())
    }

    fn configure(&self, session: SessionId) {
        self.asked().configured.push(session);
    }

    fn closed(&self, session: SessionId) {
        self.asked().closed.push(session);
    }
}

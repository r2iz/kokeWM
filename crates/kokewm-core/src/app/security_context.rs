// SPDX-License-Identifier: GPL-3.0-or-later
//! security-context (`wp_security_context_manager_v1`; m3-plan R4, ADR-020 addendum M3 R4):
//! a sandbox's launcher (flatpak) makes a listening socket for the application it starts,
//! and every client that connects to it is sandboxed. A sandboxed client holds no privilege
//! ([`ClientCaps::SANDBOXED`]): it sees neither the capture globals, the toplevel list, nor
//! the other privileged globals, nor the manager itself (which Smithay asks its filter to
//! hide from such clients), and its keyboard shortcuts inhibitors are never made active
//! (their global cannot be hidden: `app::input::shortcuts`). Its sandbox's application id is
//! what the D-Bus faces show of its windows (`app::portal`).
//!
//! A context made in a dispatch waits for the loop ([`State::take_security_contexts`]),
//! which serves its listener ([`serve`]) until the launcher closes the context's close fd;
//! the clients connected by then stay. Any ordinary client may make one: Smithay refuses a
//! listen fd that is no listening Unix stream socket (`invalid_listen_fd`, kokeWM's patch
//! 12), and a listener that fails later ends its own context, never the loop
//! ([`SandboxListener`]). kokeWM serves [`LISTENERS`] at most (judgment-log 145): each holds
//! two fds of kokeWM's and outlives the connection that made it until its launcher closes
//! it, so a context past them is not served (a WARN once until one is served again, DEBUG
//! for the others).

#[cfg(all(test, feature = "testkit"))]
mod tests;

use std::convert::Infallible;
use std::fmt;
use std::os::unix::net::UnixStream;

use calloop::{EventSource, LoopHandle, Poll, PostAction, Readiness, Token, TokenFactory};
use koke_resource::census::Tracked;
use smithay::reexports::wayland_server::DisplayHandle;
use smithay::wayland::security_context::{
    SecurityContext, SecurityContextHandler, SecurityContextListenerSource, SecurityContextState,
};

use super::census_keys::SANDBOX_LISTENERS;
use super::client::{AddedClient, ClientCaps, ClientSandbox, ClientState};
use super::{InsertClientError, State};

/// How many sandbox listeners kokeWM serves at most, those made and not served yet
/// included: a sandbox's launcher makes one for each application it starts, and closes it
/// when that one ends.
const LISTENERS: u64 = 1024;

/// The security-context global and the contexts made since the loop last took them.
pub(crate) struct SecurityContexts {
    #[expect(
        dead_code,
        reason = "held for its global: its handler needs none of its state"
    )]
    protocol: SecurityContextState,
    made: Vec<NewContext>,
    /// A test's cap in place of [`LISTENERS`].
    listeners_cap: Option<u64>,
    /// Whether a context past the cap was told since one was last served.
    refusal_told: bool,
}

/// A context a launcher made: its listener and the sandbox of the clients that connect to
/// it.
pub(crate) struct NewContext {
    listener: SecurityContextListenerSource,
    sandbox: ClientSandbox,
    tracked: Tracked,
}

impl SecurityContexts {
    /// The global on `display`, for the clients that hold the security_context cap.
    pub(crate) fn new(display: &DisplayHandle) -> Self {
        Self {
            protocol: SecurityContextState::new::<State, _>(
                display,
                ClientCaps::filter(ClientCaps::SECURITY_CONTEXT),
            ),
            made: Vec::new(),
            listeners_cap: None,
            refusal_told: false,
        }
    }
}

impl SecurityContextHandler for State {
    fn context_created(
        &mut self,
        listener: SecurityContextListenerSource,
        context: SecurityContext,
    ) {
        let served = self.census.snapshot().count(SANDBOX_LISTENERS);
        let cap = self.security_contexts.listeners_cap.unwrap_or(LISTENERS);
        if served >= cap {
            if std::mem::replace(&mut self.security_contexts.refusal_told, true) {
                tracing::debug!(
                    served,
                    cap,
                    "a sandbox's listening socket is not served: kokeWM serves as many as it may"
                );
            } else {
                tracing::warn!(
                    served,
                    cap,
                    "a sandbox's listening socket is not served: kokeWM serves as many as it may"
                );
            }
            return;
        }
        self.security_contexts.refusal_told = false;
        tracing::info!(
            engine = context.sandbox_engine.as_deref().unwrap_or(""),
            app_id = context.app_id.as_deref().unwrap_or(""),
            "a sandbox's listening socket is served"
        );
        self.security_contexts.made.push(NewContext {
            listener,
            sandbox: ClientSandbox {
                engine: context.sandbox_engine,
                app_id: context.app_id,
                instance_id: context.instance_id,
            },
            tracked: self.census.track(SANDBOX_LISTENERS),
        });
    }
}

impl State {
    /// A test's cap of the sandbox listeners served.
    #[cfg(test)]
    pub(crate) fn set_sandbox_listeners_cap(&mut self, cap: u64) {
        self.security_contexts.listeners_cap = Some(cap);
    }

    /// Takes the contexts made since the last take: the loop serves them ([`serve`]).
    pub(crate) fn take_security_contexts(&mut self) -> Vec<NewContext> {
        std::mem::take(&mut self.security_contexts.made)
    }

    /// Adds a client connected over `stream` to a listener made for `sandbox`; it is
    /// (`of_login`) one of those the user's session starts with.
    pub(crate) fn insert_sandboxed_client(
        &mut self,
        stream: UnixStream,
        sandbox: ClientSandbox,
        of_login: bool,
    ) -> Result<AddedClient, InsertClientError> {
        let data = ClientState::new(&self.census)?
            .sandboxed(sandbox)
            .of_login(of_login);
        self.insert_client_data(stream, data)
    }
}

/// Serves each of `contexts` in `handle`'s loop: each client that connects to its listener
/// is given to `add` with the context's sandbox, until the launcher closes the context or
/// the listener fails ([`SandboxListener`]). A listener the loop cannot watch (a close fd
/// epoll refuses) is dropped (a WARN): its clients cannot connect.
pub(crate) fn serve<D: 'static>(
    contexts: Vec<NewContext>,
    handle: &LoopHandle<'static, D>,
    add: impl Fn(&mut D, UnixStream, ClientSandbox) + Clone + 'static,
) {
    for NewContext {
        listener,
        sandbox,
        tracked,
    } in contexts
    {
        let add = add.clone();
        let listener = SandboxListener::new(listener, tracked);
        let served = handle.insert_source(listener, move |stream, (), data| {
            add(data, stream, sandbox.clone());
        });
        if let Err(e) = served {
            tracing::warn!(error = %e.error, "cannot serve a sandbox's listening socket");
        }
    }
}

/// How many times in a row a sandbox's listener may wake the loop with nothing to accept
/// before it is no longer served: a listening socket its launcher shut down stays ready to
/// read with nothing to accept (Linux), and would wake the loop at once, forever.
const IDLE_WAKES: u32 = 16;

/// A sandbox's listener as the loop serves it, counted (`app.sandbox_listeners`) while it
/// is. It ends its own context, never the loop: a listener whose accept fails (an fd that
/// turned out to be no listening socket, or the compositor out of fds) or that keeps waking
/// the loop with nothing to accept is no longer served (a WARN). The clients connected by
/// then stay.
pub(crate) struct SandboxListener<S> {
    inner: S,
    idle_wakes: u32,
    _tracked: Tracked,
}

impl<S> SandboxListener<S> {
    /// Serves `inner`, counted by `tracked` until it is no longer served.
    pub(crate) fn new(inner: S, tracked: Tracked) -> Self {
        Self {
            inner,
            idle_wakes: 0,
            _tracked: tracked,
        }
    }
}

impl<S> EventSource for SandboxListener<S>
where
    S: EventSource<Event = UnixStream, Metadata = (), Ret = ()>,
    S::Error: fmt::Display,
{
    type Event = UnixStream;
    type Metadata = ();
    type Ret = ();
    type Error = Infallible;

    fn process_events<F: FnMut(UnixStream, &mut ())>(
        &mut self,
        readiness: Readiness,
        token: Token,
        mut callback: F,
    ) -> Result<PostAction, Infallible> {
        let mut accepted = false;
        let processed = self.inner.process_events(readiness, token, |stream, meta| {
            accepted = true;
            callback(stream, meta);
        });
        match processed {
            Err(e) => {
                tracing::warn!(
                    error = %e,
                    "a sandbox's listening socket failed: its context is closed"
                );
                Ok(PostAction::Remove)
            }
            Ok(PostAction::Continue) if !accepted => {
                self.idle_wakes += 1;
                if self.idle_wakes < IDLE_WAKES {
                    return Ok(PostAction::Continue);
                }
                tracing::warn!(
                    "a sandbox's listening socket is ready with nothing to accept: its \
                     context is closed"
                );
                Ok(PostAction::Remove)
            }
            Ok(action) => {
                self.idle_wakes = 0;
                Ok(action)
            }
        }
    }

    fn register(&mut self, poll: &mut Poll, factory: &mut TokenFactory) -> calloop::Result<()> {
        self.inner.register(poll, factory)
    }

    fn reregister(&mut self, poll: &mut Poll, factory: &mut TokenFactory) -> calloop::Result<()> {
        self.inner.reregister(poll, factory)
    }

    fn unregister(&mut self, poll: &mut Poll) -> calloop::Result<()> {
        self.inner.unregister(poll)
    }
}

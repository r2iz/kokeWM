// SPDX-License-Identifier: GPL-3.0-or-later
//! The lock of the logind session the app runs in (ADR-024): logind's `Lock` and `Unlock`
//! signals to that session go to the app as [`DbusEvent::LockAsked`] and
//! [`DbusEvent::UnlockAsked`], and the app's word whether the session is locked goes to logind
//! as the session's `LockedHint`, which other programs read. logind locks nothing itself, and
//! what the app does about an ask is its own.

use std::fmt::Display;
use std::future::poll_fn;
use std::pin::Pin;

use zbus::Connection;
use zbus::export::futures_core::Stream;
use zbus::proxy::{CacheProperties, SignalStream};
use zbus::zvariant::OwnedObjectPath;

use super::{LOGIND, LOGIND_PATH, MANAGER};
use crate::{DbusEvent, deadline};

/// The interface of logind's session objects.
const SESSION: &str = "org.freedesktop.login1.Session";
/// logind's name for the session of the process that asks (its user's display session when it
/// is in none).
const OWN_SESSION: &str = "auto";

/// The app's logind session as the D-Bus thread asks it.
pub(crate) trait LoginSession {
    /// What the bus reported.
    type Error: Display;

    /// Tells logind whether the session is locked.
    async fn set_locked_hint(&self, locked: bool) -> Result<(), Self::Error>;

    /// logind's next ask: true to lock, false to unlock; `None` once they end (the connection
    /// closed).
    async fn next_ask(&mut self) -> Option<bool>;
}

/// The app's session on a system bus connection.
pub(crate) struct BusSession<'c> {
    proxy: zbus::Proxy<'c>,
    signals: SignalStream<'c>,
}

impl<'c> BusSession<'c> {
    /// The session logind on `conn` has this process in, its signals followed from now on.
    pub(crate) async fn follow(conn: &'c Connection) -> zbus::Result<Self> {
        let reply = conn
            .call_method(
                Some(LOGIND),
                LOGIND_PATH,
                Some(MANAGER),
                "GetSession",
                &(OWN_SESSION,),
            )
            .await?;
        let path: OwnedObjectPath = reply.body().deserialize()?;
        tracing::debug!(%path, "the session's lock is followed at logind");
        let proxy: zbus::Proxy<'c> = zbus::proxy::Builder::new(conn)
            .destination(LOGIND)?
            .path(path)?
            .interface(SESSION)?
            .cache_properties(CacheProperties::No)
            .build()
            .await?;
        // One stream of both signals keeps their order.
        let signals = proxy.receive_all_signals().await?;
        Ok(Self { proxy, signals })
    }
}

impl LoginSession for BusSession<'_> {
    type Error = zbus::Error;

    async fn set_locked_hint(&self, locked: bool) -> zbus::Result<()> {
        self.proxy
            .call_method("SetLockedHint", &(locked,))
            .await
            .map(drop)
    }

    async fn next_ask(&mut self) -> Option<bool> {
        loop {
            let message = poll_fn(|cx| Pin::new(&mut self.signals).poll_next(cx)).await?;
            match message.header().member().map(|name| name.as_str()) {
                Some("Lock") => return Some(true),
                Some("Unlock") => return Some(false),
                _ => {}
            }
        }
    }
}

/// Tells `events` of each ask of `session`'s, and `session` of each of `hints` (whether it is
/// locked), until logind's signals or `hints` end.
pub(crate) async fn watch_lock(
    session: &mut impl LoginSession,
    hints: async_channel::Receiver<bool>,
    events: &dyn Fn(DbusEvent),
) {
    enum Next {
        Ask(Option<bool>),
        Hint(Option<bool>),
    }
    loop {
        let ask = async { Next::Ask(session.next_ask().await) };
        let hint = async { Next::Hint(hints.recv().await.ok()) };
        match deadline::first(ask, hint).await {
            Next::Ask(Some(true)) => {
                tracing::info!("logind asks the session to lock");
                events(DbusEvent::LockAsked);
            }
            Next::Ask(Some(false)) => events(DbusEvent::UnlockAsked),
            Next::Ask(None) => {
                tracing::warn!("logind's signals to the session ended: its asks are not heard");
                return;
            }
            Next::Hint(Some(locked)) => match session.set_locked_hint(locked).await {
                Ok(()) => tracing::debug!(locked, "logind knows whether the session is locked"),
                Err(e) => {
                    tracing::warn!(%e, locked, "logind does not take the session's locked hint");
                }
            },
            Next::Hint(None) => return,
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::collections::VecDeque;
    use std::future::pending;

    use super::*;

    /// A session whose asks are a script, after which it ends, or stays silent.
    struct FakeSession {
        asks: VecDeque<bool>,
        ends: bool,
        refuse: bool,
        hinted: RefCell<Vec<bool>>,
    }

    impl FakeSession {
        fn new(asks: &[bool], ends: bool) -> Self {
            Self {
                asks: asks.iter().copied().collect(),
                ends,
                refuse: false,
                hinted: RefCell::new(Vec::new()),
            }
        }
    }

    impl LoginSession for FakeSession {
        type Error = &'static str;

        async fn set_locked_hint(&self, locked: bool) -> Result<(), Self::Error> {
            self.hinted.borrow_mut().push(locked);
            if self.refuse { Err("refused") } else { Ok(()) }
        }

        async fn next_ask(&mut self) -> Option<bool> {
            match self.asks.pop_front() {
                None if !self.ends => pending().await,
                ask => ask,
            }
        }
    }

    /// Runs the watch over `session`'s script with `hints` waiting: what the app is told.
    fn run(session: &mut FakeSession, hints: &[bool]) -> Vec<DbusEvent> {
        let (sender, receiver) = async_channel::unbounded();
        for hint in hints {
            sender.try_send(*hint).unwrap();
        }
        drop(sender);
        let events = RefCell::new(Vec::new());
        async_io::block_on(watch_lock(session, receiver, &|event| {
            events.borrow_mut().push(event);
        }));
        events.into_inner()
    }

    #[test]
    fn loginds_asks_go_to_the_app_in_order() {
        let mut session = FakeSession::new(&[true, false, true], true);
        assert_eq!(
            run(&mut session, &[]),
            [
                DbusEvent::LockAsked,
                DbusEvent::UnlockAsked,
                DbusEvent::LockAsked
            ]
        );
    }

    /// Each word of the app's goes to logind while its asks are waited for, one it refuses
    /// (a WARN) ending nothing.
    #[test]
    fn the_apps_word_goes_to_logind_as_the_hint() {
        for refuse in [false, true] {
            let mut session = FakeSession::new(&[], false);
            session.refuse = refuse;
            assert_eq!(run(&mut session, &[false, true, false]), []);
            assert_eq!(*session.hinted.borrow(), [false, true, false]);
        }
    }
}

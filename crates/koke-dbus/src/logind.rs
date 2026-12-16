// SPDX-License-Identifier: GPL-3.0-or-later
//! logind's sleep (m3-plan R3, 4.4; ADR-024): koke-dbus holds a delay inhibitor of sleep
//! (`org.freedesktop.login1.Manager.Inhibit("sleep", …, "delay")`) on the system bus, so
//! that the machine waits, up to logind's `InhibitDelayMaxSec`, for the compositor to get
//! ready before it sleeps (its outputs off, no flip left pending across the suspend).
//!
//! The order, for each sleep:
//! 1. While awake, the D-Bus thread holds the inhibitor.
//! 2. logind's `PrepareForSleep(true)`: the app hears [`SleepEvent::Preparing`] with the
//!    inhibitor ([`SleepDelay`]); the D-Bus thread no longer holds it. The machine sleeps
//!    once the app releases it (or logind's delay ends).
//! 3. logind's `PrepareForSleep(false)` (the machine woke): the app hears
//!    [`SleepEvent::Resumed`], then the D-Bus thread takes a new inhibitor for the next
//!    sleep.
//!
//! The signal is followed before the first inhibitor is taken, so that no sleep between the
//! two goes unheard. An inhibitor logind refuses (or no logind) is a WARN: the app still
//! hears each sleep, with a [`SleepDelay`] that holds nothing, and the next resume tries
//! again. The app's own look-out for a wake (the time slept) stays its way back when logind
//! says nothing.

use std::fmt::Display;
use std::future::poll_fn;
use std::os::fd::OwnedFd;
use std::pin::Pin;

use zbus::Connection;
use zbus::export::futures_core::Stream;
use zbus::proxy::{CacheProperties, SignalStream};

/// A sleep, as logind announces it.
#[derive(Debug)]
pub enum SleepEvent {
    /// The machine is about to sleep: it waits for this delay to be released.
    Preparing(SleepDelay),
    /// The machine woke.
    Resumed,
}

/// The machine's wait before it sleeps: logind's delay inhibitor, released when this is
/// dropped (or by [`Self::release`]).
#[derive(Debug)]
pub struct SleepDelay(Option<OwnedFd>);

impl SleepDelay {
    /// A delay that holds `inhibitor` (an inhibitor fd logind gave).
    pub(crate) fn new(inhibitor: Option<OwnedFd>) -> Self {
        Self(inhibitor)
    }

    /// A delay that holds `inhibitor` (tests: one end of a pipe or socket, whose other end
    /// tells when it is released).
    #[cfg(any(test, feature = "testing"))]
    pub fn holding(inhibitor: OwnedFd) -> Self {
        Self(Some(inhibitor))
    }

    /// A delay that holds nothing (tests: no inhibitor could be taken).
    #[cfg(any(test, feature = "testing"))]
    pub fn empty() -> Self {
        Self(None)
    }

    /// Whether it holds an inhibitor: false when none could be taken, so the machine does
    /// not wait.
    pub fn holds(&self) -> bool {
        self.0.is_some()
    }

    /// Lets the machine sleep (the same as dropping it).
    pub fn release(self) {
        drop(self);
    }
}

/// logind as the D-Bus thread asks it.
pub(crate) trait LoginManager {
    /// What the bus reported.
    type Error: Display;

    /// Takes a delay inhibitor of sleep.
    async fn inhibit_sleep(&self) -> Result<OwnedFd, Self::Error>;

    /// logind's next `PrepareForSleep`: true before a sleep, false after it; `None` once
    /// they end (the connection closed).
    async fn next_prepare_for_sleep(&mut self) -> Option<bool>;
}

/// logind's name, object and interface on the system bus.
const LOGIND: &str = "org.freedesktop.login1";
const LOGIND_PATH: &str = "/org/freedesktop/login1";
const MANAGER: &str = "org.freedesktop.login1.Manager";
/// Who holds the inhibitor and why, as `systemd-inhibit --list` shows them.
const WHO: &str = "kokeWM";
const WHY: &str = "Turns the outputs off and lets their flips finish before the machine sleeps";

/// logind on a system bus connection.
pub(crate) struct BusLogind<'c> {
    proxy: zbus::Proxy<'c>,
    signals: SignalStream<'c>,
}

impl<'c> BusLogind<'c> {
    /// logind on `conn`, its `PrepareForSleep` followed from now on.
    pub(crate) async fn follow(conn: &'c Connection) -> zbus::Result<Self> {
        let proxy: zbus::Proxy<'c> = zbus::proxy::Builder::new(conn)
            .destination(LOGIND)?
            .path(LOGIND_PATH)?
            .interface(MANAGER)?
            .cache_properties(CacheProperties::No)
            .build()
            .await?;
        let signals = proxy.receive_signal("PrepareForSleep").await?;
        Ok(Self { proxy, signals })
    }
}

impl LoginManager for BusLogind<'_> {
    type Error = zbus::Error;

    async fn inhibit_sleep(&self) -> zbus::Result<OwnedFd> {
        let reply = self
            .proxy
            .call_method("Inhibit", &("sleep", WHO, WHY, "delay"))
            .await?;
        let fd: zbus::zvariant::OwnedFd = reply.body().deserialize()?;
        Ok(fd.into())
    }

    async fn next_prepare_for_sleep(&mut self) -> Option<bool> {
        loop {
            let message = poll_fn(|cx| Pin::new(&mut self.signals).poll_next(cx)).await?;
            match message.body().deserialize::<bool>() {
                Ok(start) => return Some(start),
                Err(e) => tracing::debug!(%e, "a PrepareForSleep without its argument"),
            }
        }
    }
}

/// Holds a delay inhibitor of `logind` and tells `sleep` of each sleep (the order is the
/// module's), until logind's signals end.
pub(crate) async fn watch_sleep(logind: &mut impl LoginManager, sleep: &dyn Fn(SleepEvent)) {
    let mut held = inhibit(logind).await;
    while let Some(start) = logind.next_prepare_for_sleep().await {
        if start {
            tracing::info!(delayed = held.is_some(), "the machine is about to sleep");
            sleep(SleepEvent::Preparing(SleepDelay::new(held.take())));
        } else {
            tracing::info!("the machine woke");
            sleep(SleepEvent::Resumed);
            if held.is_none() {
                held = inhibit(logind).await;
            }
        }
    }
    tracing::warn!("logind's signals ended: no sleep is delayed any more");
}

/// A delay inhibitor, or `None` (a WARN) when logind gives none.
async fn inhibit(logind: &impl LoginManager) -> Option<OwnedFd> {
    match logind.inhibit_sleep().await {
        Ok(fd) => Some(fd),
        Err(e) => {
            tracing::warn!(%e, "logind gives no delay inhibitor: sleeps are not delayed");
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::collections::VecDeque;
    use std::io::Read;
    use std::os::unix::net::UnixStream;
    use std::rc::Rc;

    use super::*;

    type Log = Rc<RefCell<Vec<String>>>;

    /// A logind whose signals are a script, and whose inhibitors are socket pairs: logind
    /// keeps one end of each, which reads end-of-file once the other is closed. What is
    /// asked of it goes to `log`, which the test's app writes to as well.
    struct FakeLogind {
        signals: VecDeque<bool>,
        refuse: bool,
        kept: RefCell<Vec<UnixStream>>,
        log: Log,
    }

    impl FakeLogind {
        fn new(signals: &[bool], log: &Log) -> Self {
            Self {
                signals: signals.iter().copied().collect(),
                refuse: false,
                kept: RefCell::new(Vec::new()),
                log: Rc::clone(log),
            }
        }

        /// Whether inhibitor `n` (counting from 0) is released.
        fn released(&self, n: usize) -> bool {
            let kept = self.kept.borrow();
            let mut end = &kept[n];
            end.set_nonblocking(true).unwrap();
            matches!(end.read(&mut [0]), Ok(0))
        }
    }

    impl LoginManager for FakeLogind {
        type Error = &'static str;

        async fn inhibit_sleep(&self) -> Result<OwnedFd, Self::Error> {
            self.log.borrow_mut().push("inhibit".into());
            if self.refuse {
                return Err("refused");
            }
            let (kept, given) = UnixStream::pair().unwrap();
            self.kept.borrow_mut().push(kept);
            Ok(OwnedFd::from(given))
        }

        async fn next_prepare_for_sleep(&mut self) -> Option<bool> {
            let next = self.signals.pop_front();
            if let Some(start) = next {
                self.log
                    .borrow_mut()
                    .push(format!("PrepareForSleep({start})"));
            }
            next
        }
    }

    /// Runs the watch over `logind`'s script: what the app is told goes to `log` too, and
    /// is returned.
    fn run(logind: &mut FakeLogind, log: &Log) -> Vec<SleepEvent> {
        let events = RefCell::new(Vec::new());
        async_io::block_on(watch_sleep(logind, &|event| {
            log.borrow_mut().push(match &event {
                SleepEvent::Preparing(delay) => format!("app: Preparing({})", delay.holds()),
                SleepEvent::Resumed => "app: Resumed".into(),
            });
            events.borrow_mut().push(event);
        }));
        events.into_inner()
    }

    /// m3-plan R3: the inhibitor is held before the first sleep; the app gets it with
    /// Preparing and the machine sleeps only once the app lets it go; after the wake the app
    /// hears Resumed, then a new inhibitor is taken for the next sleep.
    #[test]
    fn each_sleep_waits_for_the_app_and_a_new_delay_is_taken_after_the_wake() {
        let log = Log::default();
        let mut logind = FakeLogind::new(&[true, false, true, false], &log);
        let mut events = run(&mut logind, &log).into_iter();

        assert_eq!(
            *log.borrow(),
            [
                "inhibit",
                "PrepareForSleep(true)",
                "app: Preparing(true)",
                "PrepareForSleep(false)",
                "app: Resumed",
                "inhibit",
                "PrepareForSleep(true)",
                "app: Preparing(true)",
                "PrepareForSleep(false)",
                "app: Resumed",
                "inhibit",
            ]
        );
        let Some(SleepEvent::Preparing(first)) = events.next() else {
            panic!("Preparing first");
        };
        assert!(!logind.released(0), "the app holds the first sleep");
        first.release();
        assert!(logind.released(0), "released by the app");
        assert!(matches!(events.next(), Some(SleepEvent::Resumed)));
        let Some(SleepEvent::Preparing(second)) = events.next() else {
            panic!("Preparing again");
        };
        assert!(!logind.released(1));
        drop(second);
        assert!(logind.released(1));
    }

    /// Without an inhibitor the app still hears each sleep (with nothing to release), and
    /// the wake tries again.
    #[test]
    fn a_refused_inhibitor_still_tells_the_app_of_each_sleep() {
        let log = Log::default();
        let mut logind = FakeLogind::new(&[true, false], &log);
        logind.refuse = true;
        let events = run(&mut logind, &log);

        assert!(matches!(&events[0], SleepEvent::Preparing(delay) if !delay.holds()));
        assert!(matches!(events[1], SleepEvent::Resumed));
        assert_eq!(
            *log.borrow(),
            [
                "inhibit",
                "PrepareForSleep(true)",
                "app: Preparing(false)",
                "PrepareForSleep(false)",
                "app: Resumed",
                "inhibit",
            ]
        );
    }

    /// A second announcement without a wake between finds the inhibitor given away: the
    /// app hears it with nothing to release, and no inhibitor is taken before the wake.
    #[test]
    fn a_repeated_announcement_gives_nothing_more() {
        let log = Log::default();
        let mut logind = FakeLogind::new(&[true, true, false], &log);
        let events = run(&mut logind, &log);

        assert!(matches!(&events[0], SleepEvent::Preparing(delay) if delay.holds()));
        assert!(matches!(&events[1], SleepEvent::Preparing(delay) if !delay.holds()));
        assert_eq!(
            log.borrow()
                .iter()
                .filter(|line| *line == "inhibit")
                .count(),
            2,
            "at the start and after the wake"
        );
    }
}

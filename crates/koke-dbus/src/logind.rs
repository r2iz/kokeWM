// SPDX-License-Identifier: GPL-3.0-or-later
//! logind's sleep (m3-plan R3, 4.4; ADR-024): koke-dbus holds a delay inhibitor of sleep
//! (`org.freedesktop.login1.Manager.Inhibit("sleep", …, "delay")`) on the system bus, so
//! that the machine waits, up to logind's `InhibitDelayMaxSec`, for the compositor to get
//! ready before it sleeps (its session locked if it is asked to, its outputs off, no flip
//! left pending across the suspend).
//!
//! The order, for each sleep:
//! 1. While awake, the D-Bus thread holds the inhibitor.
//! 2. logind's `PrepareForSleep(true)`: the app hears [`SleepEvent::Preparing`] with the
//!    inhibitor ([`SleepDelay`]); the D-Bus thread no longer holds it. The machine sleeps
//!    once the app releases it (or logind's delay ends).
//! 3. logind's `PrepareForSleep(false)` (the machine woke): the app hears
//!    [`SleepEvent::Resumed`], then the D-Bus thread takes a new inhibitor for the next
//!    sleep. Should the signals end first (the connection closed), the app hears it then:
//!    nothing would tell it of the wake any more.
//!
//! The signal is followed before the first inhibitor is taken, so that no sleep between the
//! two goes unheard. An inhibitor logind refuses (or no logind) is a WARN: the app still
//! hears each sleep, with a [`SleepDelay`] that holds nothing, and the next resume tries
//! again. The app's own look-out for a wake (the time slept) stays its way back when logind
//! says nothing. How long logind waits at most is read before each inhibitor is taken, and
//! comes with it ([`SleepDelay::longest`]).
//!
//! The lock of the app's own session (logind's `Lock` and `Unlock` signals, and the hint
//! that it is locked) is [`session`]'s.

use std::fmt::Display;
use std::future::poll_fn;
use std::os::fd::OwnedFd;
use std::pin::Pin;
use std::time::Duration;

use zbus::Connection;
use zbus::export::futures_core::Stream;
use zbus::proxy::{CacheProperties, SignalStream};

pub(crate) mod session;

/// How long logind waits for a delay inhibitor unless its configuration says otherwise
/// (logind.conf(5), `InhibitDelayMaxSec`).
pub const DEFAULT_LONGEST_DELAY: Duration = Duration::from_secs(5);

/// A sleep, as logind announces it.
#[derive(Debug)]
pub enum SleepEvent {
    /// The machine is about to sleep: it waits for this delay to be released.
    Preparing(SleepDelay),
    /// The machine woke, or logind can no longer tell when it does.
    Resumed,
}

/// The machine's wait before it sleeps: logind's delay inhibitor, released when this is
/// dropped (or by [`Self::release`]).
#[derive(Debug)]
pub struct SleepDelay {
    inhibitor: Option<OwnedFd>,
    longest: Duration,
}

impl SleepDelay {
    /// A delay that holds `inhibitor` (tests: one end of a pipe or socket, whose other end
    /// tells when it is released), of a logind that waits [`DEFAULT_LONGEST_DELAY`].
    #[cfg(any(test, feature = "testing"))]
    pub fn holding(inhibitor: OwnedFd) -> Self {
        Self {
            inhibitor: Some(inhibitor),
            longest: DEFAULT_LONGEST_DELAY,
        }
    }

    /// The same delay, of a logind that waits `longest` (tests).
    #[cfg(any(test, feature = "testing"))]
    #[must_use]
    pub fn with_longest(self, longest: Duration) -> Self {
        Self { longest, ..self }
    }

    /// A delay that holds nothing: no inhibitor could be taken, or it was given away.
    pub fn empty() -> Self {
        Self {
            inhibitor: None,
            longest: DEFAULT_LONGEST_DELAY,
        }
    }

    /// Whether it holds an inhibitor: false when none could be taken, so the machine does
    /// not wait.
    pub fn holds(&self) -> bool {
        self.inhibitor.is_some()
    }

    /// How long after its announcement logind lets the machine sleep even if this is still
    /// held (its `InhibitDelayMaxSec`).
    pub fn longest(&self) -> Duration {
        self.longest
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

    /// How long logind waits for a delay inhibitor at most.
    async fn longest_delay(&self) -> Result<Duration, Self::Error>;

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
const WHY: &str = "Gets the session ready (its lock, the outputs off) before the machine sleeps";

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

    async fn longest_delay(&self) -> zbus::Result<Duration> {
        self.proxy
            .get_property("InhibitDelayMaxUSec")
            .await
            .map(Duration::from_micros)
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
    let mut held = take_delay(logind).await;
    let mut asleep = false;
    while let Some(start) = logind.next_prepare_for_sleep().await {
        asleep = start;
        if start {
            tracing::info!(delayed = held.holds(), "the machine is about to sleep");
            sleep(SleepEvent::Preparing(std::mem::replace(
                &mut held,
                SleepDelay::empty(),
            )));
        } else {
            tracing::info!("the machine woke");
            sleep(SleepEvent::Resumed);
            if !held.holds() {
                held = take_delay(logind).await;
            }
        }
    }
    tracing::warn!(
        asleep,
        "logind's signals ended: no sleep is delayed any more"
    );
    if asleep {
        sleep(SleepEvent::Resumed);
    }
}

/// A delay inhibitor with how long logind waits for it, or an empty delay (a WARN) when
/// logind gives none.
async fn take_delay(logind: &impl LoginManager) -> SleepDelay {
    let longest = logind.longest_delay().await.unwrap_or_else(|e| {
        tracing::info!(%e, assumed = ?DEFAULT_LONGEST_DELAY, "logind does not say how long it waits");
        DEFAULT_LONGEST_DELAY
    });
    match logind.inhibit_sleep().await {
        Ok(fd) => SleepDelay {
            inhibitor: Some(fd),
            longest,
        },
        Err(e) => {
            tracing::warn!(%e, "logind gives no delay inhibitor: sleeps are not delayed");
            SleepDelay::empty()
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
        longest: Result<Duration, &'static str>,
        kept: RefCell<Vec<UnixStream>>,
        log: Log,
    }

    impl FakeLogind {
        fn new(signals: &[bool], log: &Log) -> Self {
            Self {
                signals: signals.iter().copied().collect(),
                refuse: false,
                longest: Ok(Duration::from_secs(30)),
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

        /// Whether inhibitor `n` comes to be released. A process another test starts holds a
        /// copy of every fd from its fork to its exec, so that the release is awaited (10 000
        /// tries a millisecond apart: 10 s at least).
        fn comes_released(&self, n: usize) -> bool {
            (0..10_000).any(|_| {
                let released = self.released(n);
                if !released {
                    std::thread::sleep(Duration::from_millis(1));
                }
                released
            })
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

        async fn longest_delay(&self) -> Result<Duration, Self::Error> {
            self.longest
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
        assert!(logind.comes_released(0), "released by the app");
        assert!(matches!(events.next(), Some(SleepEvent::Resumed)));
        let Some(SleepEvent::Preparing(second)) = events.next() else {
            panic!("Preparing again");
        };
        assert!(!logind.released(1));
        drop(second);
        assert!(logind.comes_released(1));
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

    /// Signals that end between a sleep's announcement and its wake (the bus went) never tell
    /// of the wake: the app is told that the sleep is over, once. After a wake their end tells
    /// it nothing.
    #[test]
    fn signals_that_end_during_a_sleep_end_the_sleep_for_the_app() {
        for (signals, resumed) in [
            (&[true][..], 1),
            (&[true, false, true], 2),
            (&[true, false], 1),
            (&[], 0),
        ] {
            let log = Log::default();
            let mut logind = FakeLogind::new(signals, &log);
            let events = run(&mut logind, &log);
            let told = events
                .iter()
                .filter(|event| matches!(event, SleepEvent::Resumed))
                .count();
            assert_eq!(told, resumed, "{signals:?}");
            assert!(
                !matches!(events.last(), Some(SleepEvent::Preparing(_))),
                "{signals:?}"
            );
        }
    }

    /// The delay comes with how long logind waits for it, which the app stays below; a logind
    /// that does not say is taken to have the default.
    #[test]
    fn the_delay_tells_how_long_logind_waits() {
        for (told, expected) in [
            (Ok(Duration::from_secs(30)), Duration::from_secs(30)),
            (Err("no such property"), DEFAULT_LONGEST_DELAY),
        ] {
            let log = Log::default();
            let mut logind = FakeLogind::new(&[true], &log);
            logind.longest = told;
            let events = run(&mut logind, &log);
            let [SleepEvent::Preparing(delay), SleepEvent::Resumed] = &events[..] else {
                panic!("one announcement, and its end with the signals': {events:?}");
            };
            assert!(delay.holds());
            assert_eq!(delay.longest(), expected, "{told:?}");
        }
    }
}

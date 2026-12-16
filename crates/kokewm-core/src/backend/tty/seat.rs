// SPDX-License-Identifier: GPL-3.0-or-later
//! The seat session (libseat): opening it, waiting until it is active, and switching
//! virtual terminals.

use std::error::Error;
use std::time::Duration;

use calloop::timer::{TimeoutAction, Timer};
use calloop::{Dispatcher, EventLoop, EventSource};
use koke_time::Clock;
use smithay::backend::session::libseat::{
    Error as SeatError, LibSeatSession, LibSeatSessionNotifier,
};
use smithay::backend::session::{Event as SessionEvent, Session};
use smithay::reexports::rustix::io::Errno;

use super::error::TtyError;

/// How long [`open_seat`] waits for the seat to become active.
const SEAT_WAIT: Duration = Duration::from_secs(5);

/// Asks the seat to switch virtual terminals (logind SwitchTo through libseat).
pub(crate) trait VtSwitch {
    /// Switches to VT `vt`. The session is paused once the switch happens.
    fn switch_vt(&mut self, vt: u32) -> Result<(), TtyError>;
}

/// Any libseat session, such as [`LibSeatSession`] (`Session::change_vt`).
impl<S: Session<Error = SeatError>> VtSwitch for S {
    fn switch_vt(&mut self, vt: u32) -> Result<(), TtyError> {
        let refused = |source| TtyError::SwitchVt { vt, source };
        let number =
            i32::try_from(vt).map_err(|_| refused(SeatError::FailedToChangeVt(Errno::INVAL)))?;
        self.change_vt(number).map_err(refused)
    }
}

/// Opens the seat; if it is not active yet, dispatches its notifier on a temporary loop
/// for up to 5 s, then hands the notifier back. Returns the time waited, by `clock`.
pub(crate) fn open_seat(
    clock: &impl Clock,
) -> Result<(LibSeatSession, LibSeatSessionNotifier, Duration), TtyError> {
    let (session, notifier) = LibSeatSession::new().map_err(TtyError::Session)?;
    let (notifier, waited) = wait_until_active(notifier, session.is_active(), SEAT_WAIT, clock)?;
    Ok((session, notifier, waited))
}

/// What the seat's events have shown while [`wait_until_active`] waits.
#[derive(Default)]
struct Wait {
    /// The last session event was an activation.
    active: bool,
    /// The limit has passed.
    timed_out: bool,
}

/// Dispatches `notifier` on a temporary event loop until the last session event it
/// delivered is an activation, for up to `limit` of real time (a loop timer); `active`
/// tells whether the session already is. Hands the notifier back with the time waited, by
/// `clock`.
fn wait_until_active<N>(
    notifier: N,
    active: bool,
    limit: Duration,
    clock: &impl Clock,
) -> Result<(N, Duration), TtyError>
where
    N: EventSource<Event = SessionEvent, Metadata = (), Ret = ()> + 'static,
    N::Error: Into<Box<dyn Error + Send + Sync>>,
{
    if active {
        return Ok((notifier, Duration::ZERO));
    }
    let start = clock.now();
    let mut event_loop = EventLoop::<Wait>::try_new().map_err(TtyError::SeatWait)?;
    let handle = event_loop.handle();
    let dispatcher = Dispatcher::new(notifier, |event, _, wait: &mut Wait| {
        wait.active = matches!(event, SessionEvent::ActivateSession);
    });
    let token = handle
        .register_dispatcher(dispatcher.clone())
        .map_err(TtyError::SeatWait)?;
    handle
        .insert_source(Timer::from_duration(limit), |_, _, wait| {
            wait.timed_out = true;
            TimeoutAction::Drop
        })
        .map_err(|e| TtyError::SeatWait(e.error))?;
    let mut wait = Wait::default();
    while !wait.active {
        if wait.timed_out {
            return Err(TtyError::SeatInactive(limit));
        }
        event_loop
            .dispatch(None, &mut wait)
            .map_err(TtyError::SeatWait)?;
    }
    handle.remove(token);
    let waited = clock.now().saturating_duration_since(start);
    Ok((dispatcher.into_source_inner(), waited))
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::thread;

    use calloop::channel::{self, Channel, ChannelError, Sender};
    use calloop::{Poll, PostAction, Readiness, Token, TokenFactory};
    use koke_time::{ManualClock, MonoTime};

    use super::*;
    use crate::testkit::fake_tty::FakeSeat;

    /// A session notifier that delivers the events a test sends it, or fails when it is
    /// told to.
    struct FakeNotifier {
        events: Channel<Option<SessionEvent>>,
    }

    /// Sends `FakeNotifier` its events; `None` makes it fail.
    type Events = Sender<Option<SessionEvent>>;

    impl FakeNotifier {
        fn new() -> (Events, Self) {
            let (tx, events) = channel::channel();
            (tx, Self { events })
        }
    }

    #[derive(Debug, thiserror::Error)]
    #[error("the fake notifier failed")]
    struct NotifierFailed;

    impl EventSource for FakeNotifier {
        type Event = SessionEvent;
        type Metadata = ();
        type Ret = ();
        type Error = NotifierFailed;

        fn process_events<F>(
            &mut self,
            readiness: Readiness,
            token: Token,
            mut callback: F,
        ) -> Result<PostAction, NotifierFailed>
        where
            F: FnMut(SessionEvent, &mut ()),
        {
            let mut failed = false;
            self.events
                .process_events(readiness, token, |event, _| match event {
                    channel::Event::Msg(Some(event)) => callback(event, &mut ()),
                    channel::Event::Msg(None) => failed = true,
                    channel::Event::Closed => {}
                })
                .map_err(|_: ChannelError| NotifierFailed)?;
            if failed {
                return Err(NotifierFailed);
            }
            Ok(PostAction::Continue)
        }

        fn register(&mut self, poll: &mut Poll, factory: &mut TokenFactory) -> calloop::Result<()> {
            self.events.register(poll, factory)
        }

        fn reregister(
            &mut self,
            poll: &mut Poll,
            factory: &mut TokenFactory,
        ) -> calloop::Result<()> {
            self.events.reregister(poll, factory)
        }

        fn unregister(&mut self, poll: &mut Poll) -> calloop::Result<()> {
            self.events.unregister(poll)
        }
    }

    /// The events `notifier` delivers on a new loop within one dispatch of up to 1 s.
    fn delivered(notifier: FakeNotifier) -> Vec<&'static str> {
        let mut event_loop = EventLoop::<Vec<&'static str>>::try_new().unwrap();
        event_loop
            .handle()
            .insert_source(notifier, |event, _, seen| {
                seen.push(match event {
                    SessionEvent::ActivateSession => "activate",
                    SessionEvent::PauseSession => "pause",
                })
            })
            .map_err(|e| e.error)
            .unwrap();
        let mut seen = Vec::new();
        event_loop
            .dispatch(Some(Duration::from_secs(1)), &mut seen)
            .unwrap();
        seen
    }

    const SHORT: Duration = Duration::from_millis(40);

    fn clock() -> Arc<ManualClock> {
        Arc::new(ManualClock::new(MonoTime::from_since_origin(
            Duration::from_secs(100),
        )))
    }

    #[test]
    fn an_active_seat_is_handed_back_at_once() {
        let (tx, notifier) = FakeNotifier::new();

        let (notifier, waited) = wait_until_active(notifier, true, SHORT, &clock()).unwrap();

        assert_eq!(waited, Duration::ZERO);
        tx.send(Some(SessionEvent::PauseSession)).unwrap();
        assert_eq!(
            delivered(notifier),
            ["pause"],
            "the app's loop gets the notifier's later events"
        );
    }

    #[test]
    fn the_wait_ends_when_the_seat_activates() {
        let (tx, notifier) = FakeNotifier::new();
        let clock = clock();
        let seat_clock = Arc::clone(&clock);
        let activation = thread::spawn(move || {
            thread::sleep(Duration::from_millis(20));
            seat_clock.advance(Duration::from_millis(1234));
            tx.send(Some(SessionEvent::ActivateSession)).unwrap();
            tx
        });

        let (notifier, waited) = wait_until_active(notifier, false, SEAT_WAIT, &clock).unwrap();

        assert_eq!(
            waited,
            Duration::from_millis(1234),
            "the injected clock's time"
        );
        let tx = activation.join().unwrap();
        tx.send(Some(SessionEvent::PauseSession)).unwrap();
        assert_eq!(
            delivered(notifier),
            ["pause"],
            "the notifier handed back delivers the events after the activation"
        );
    }

    #[test]
    fn a_pause_before_the_activation_keeps_the_wait_going() {
        let (tx, notifier) = FakeNotifier::new();
        tx.send(Some(SessionEvent::PauseSession)).unwrap();
        tx.send(Some(SessionEvent::ActivateSession)).unwrap();

        let result = wait_until_active(notifier, false, SEAT_WAIT, &clock());

        assert!(result.is_ok(), "{:?}", result.err());
    }

    #[test]
    fn a_seat_paused_again_after_its_activation_is_waited_for() {
        let (tx, notifier) = FakeNotifier::new();
        tx.send(Some(SessionEvent::ActivateSession)).unwrap();
        tx.send(Some(SessionEvent::PauseSession)).unwrap();

        let result = wait_until_active(notifier, false, SHORT, &clock());

        assert!(
            matches!(result, Err(TtyError::SeatInactive(limit)) if limit == SHORT),
            "{:?}",
            result.err()
        );
    }

    /// The limit is real time, whatever the injected clock says: a clock that stands still
    /// does not keep the wait going.
    #[test]
    fn a_seat_that_never_activates_ends_the_wait_at_the_limit() {
        let (_tx, notifier) = FakeNotifier::new();

        let result = wait_until_active(notifier, false, SHORT, &clock());

        assert!(
            matches!(result, Err(TtyError::SeatInactive(limit)) if limit == SHORT),
            "{:?}",
            result.err()
        );
    }

    #[test]
    fn a_failing_notifier_ends_the_wait_with_its_error() {
        let (tx, notifier) = FakeNotifier::new();
        tx.send(None).unwrap();

        let result = wait_until_active(notifier, false, SEAT_WAIT, &clock());

        let Err(TtyError::SeatWait(e)) = result else {
            panic!("{:?}", result.err());
        };
        assert!(e.to_string().contains("the fake notifier failed"), "{e}");
    }

    #[test]
    fn a_vt_switch_asks_the_seat_for_that_vt() {
        let mut seat = FakeSeat::new();

        seat.switch_vt(2).unwrap();

        assert_eq!(seat.switches(), [2]);
    }

    #[test]
    fn a_refused_vt_switch_names_the_vt_and_the_cause() {
        let mut seat = FakeSeat::new();
        seat.refuse_switches(Errno::ACCESS);

        let refused = seat.switch_vt(4).unwrap_err();

        assert!(
            matches!(
                &refused,
                TtyError::SwitchVt {
                    vt: 4,
                    source: SeatError::FailedToChangeVt(Errno::ACCESS)
                }
            ),
            "{refused:?}"
        );
        assert!(refused.to_string().starts_with("cannot switch to VT 4: "));
    }

    #[test]
    fn a_vt_beyond_the_seat_api_is_refused_without_asking_the_seat() {
        let mut seat = FakeSeat::new();
        let vt = u32::try_from(i32::MAX).unwrap() + 1;

        let refused = seat.switch_vt(vt).unwrap_err();

        assert!(
            matches!(
                &refused,
                TtyError::SwitchVt { vt: v, source: SeatError::FailedToChangeVt(Errno::INVAL) } if *v == vt
            ),
            "{refused:?}"
        );
        assert!(seat.switches().is_empty());
    }
}

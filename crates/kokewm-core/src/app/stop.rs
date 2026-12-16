// SPDX-License-Identifier: GPL-3.0-or-later
//! Why and when a session stops, and how its end is reported. Shared by the nested and the
//! TTY modes.

use std::time::Duration;

use calloop::signals::{Event, Signal, SignalError, Signals};
use calloop::timer::{TimeoutAction, Timer};
use calloop::{
    EventSource, LoopHandle, LoopSignal, Poll, PostAction, Readiness, Token, TokenFactory,
};
use nix::sys::signal::SigSet;
use nix::sys::signalfd::{SfdFlags, SignalFd};

use super::cli::{LaunchConfig, ValidationMode};
use super::completion::SettleError;
use super::entry::{LaunchError, LaunchErrorKind};
use super::runtime::ExitChecks;
use super::selfcheck::{ExitStatus, FailedChecks};

/// The signals a session handles: SIGINT, SIGTERM and SIGHUP stop it as asked (a hangup of
/// its terminal, such as the end of the VT login kokewm runs from, still goes through the
/// exit), SIGCHLD reaps the started clients. `app::run` creates their source before any
/// thread exists.
pub(crate) const SIGNALS: [Signal; 4] = [
    Signal::SIGINT,
    Signal::SIGTERM,
    Signal::SIGHUP,
    Signal::SIGCHLD,
];

/// The signals of [`SIGNALS`] that end the process by default (SIGCHLD's default is to
/// ignore it), as the thread masks hold them.
pub(crate) const STOP_SIGNALS: [nix::sys::signal::Signal; 3] = {
    use nix::sys::signal::Signal::{SIGHUP, SIGINT, SIGTERM};
    [SIGINT, SIGTERM, SIGHUP]
};

/// The session's signal source, made by `entry::prepare_process` (first in `app::run`):
/// calloop's [`Signals`], whose own drop would unblock its signals, so that a stop signal
/// pending then (a logout's SIGHUP after the SIGTERM that stopped the session, or Ctrl+C
/// during a start that fails) or coming later would end the process at once, without the
/// exit's log lines and code. This drop, in the session's loop or before it joined one,
/// does not release `signals` when a stop signal was blocked on the thread as the source was
/// made, whatever `signals` holds, and then reads and logs the pending stop signals (twice
/// [`STOP_SIGNALS`] at most: one sent again and again stays pending): the
/// stop signals then stay blocked until the process exits, and one that comes later, or
/// that cannot be read, stays pending. The cost is what `signals` holds, kept until the
/// process exits: its signalfd and, once in a loop, the loop's poller (about 4 fds); SIGCHLD
/// stays blocked too (clients are started with an empty mask). A source made while no stop
/// signal was blocked on the thread (a test's) is released, and keeps nothing.
pub(crate) struct SessionSignals {
    /// Taken only by the drop.
    signals: Option<Signals>,
    /// Whether a stop signal was blocked on the thread when the source was made: the drop
    /// then does not release `signals`.
    stop_signals_blocked: bool,
    /// Reads those pending; made with the source, so the drop needs no new fd. None when it
    /// could not be made (no fd left): a stop signal pending at the drop then stays pending,
    /// unlogged, until the process exits.
    pending: Option<SignalFd>,
}

impl SessionSignals {
    /// The source of `signals`, whose drop reads the stop signals blocked on this thread now
    /// and keeps them blocked; when the mask cannot be read, the stop signals are taken as
    /// blocked (`signals` has just blocked them). What it cannot set up for the drop is
    /// logged; the source is made all the same, so that a session does not fail to start on
    /// it.
    pub(crate) fn new(signals: Signals) -> Self {
        let blocked: SigSet = match SigSet::thread_get_mask() {
            Ok(mask) => STOP_SIGNALS
                .into_iter()
                .filter(|s| mask.contains(*s))
                .collect(),
            Err(e) => {
                tracing::warn!(%e, "cannot read the signal mask; the stop signals are taken as blocked");
                STOP_SIGNALS.into_iter().collect()
            }
        };
        let pending =
            SignalFd::with_flags(&blocked, SfdFlags::SFD_NONBLOCK | SfdFlags::SFD_CLOEXEC)
                .inspect_err(|e| {
                    tracing::warn!(%e, "cannot make the reader of the pending stop signals; one at the session's end stays pending, unlogged");
                })
                .ok();
        Self {
            signals: Some(signals),
            stop_signals_blocked: blocked.iter().next().is_some(),
            pending,
        }
    }

    fn signals(&mut self) -> &mut Signals {
        self.signals
            .as_mut()
            .expect("the signals are taken only by the drop")
    }
}

impl Drop for SessionSignals {
    fn drop(&mut self) {
        // The source is let go of (or kept) before anything is logged: a panic in a log
        // subscriber then cannot unblock the stop signals (W11#5).
        let signals = self.signals.take();
        let release = if self.stop_signals_blocked {
            std::mem::forget(signals);
            None
        } else {
            signals
        };
        if let Some(pending) = &self.pending {
            log_pending_stop_signals(|| {
                pending
                    .read_signal()?
                    .map(|info| nix::sys::signal::Signal::try_from(info.ssi_signo as i32))
                    .transpose()
            });
        }
        drop(release);
    }
}

/// Logs each stop signal still pending as the session's signal source drops, as `read` gives
/// them (`Ok(None)` once none is left), until none is left, a read fails, or twice
/// [`STOP_SIGNALS`] were read (each can be pending for the thread and for the process; one
/// sent again and again is pending again after each read, and stays pending, blocked: W11#4).
fn log_pending_stop_signals(
    mut read: impl FnMut() -> nix::Result<Option<nix::sys::signal::Signal>>,
) {
    for _ in 0..2 * STOP_SIGNALS.len() {
        match read() {
            Ok(Some(signal)) => {
                tracing::info!(
                    %signal,
                    "a stop signal came as the session ended; the exit goes on"
                );
            }
            Ok(None) => break,
            Err(e) => {
                tracing::warn!(%e, "cannot read the pending stop signals");
                break;
            }
        }
    }
}

impl EventSource for SessionSignals {
    type Event = Event;
    type Metadata = ();
    type Ret = ();
    type Error = SignalError;

    fn process_events<C>(
        &mut self,
        readiness: Readiness,
        token: Token,
        callback: C,
    ) -> Result<PostAction, SignalError>
    where
        C: FnMut(Self::Event, &mut Self::Metadata) -> Self::Ret,
    {
        self.signals().process_events(readiness, token, callback)
    }

    fn register(
        &mut self,
        poll: &mut Poll,
        token_factory: &mut TokenFactory,
    ) -> calloop::Result<()> {
        self.signals().register(poll, token_factory)
    }

    fn reregister(
        &mut self,
        poll: &mut Poll,
        token_factory: &mut TokenFactory,
    ) -> calloop::Result<()> {
        self.signals().reregister(poll, token_factory)
    }

    fn unregister(&mut self, poll: &mut Poll) -> calloop::Result<()> {
        self.signals().unregister(poll)
    }
}

/// Why the loop stops.
#[derive(Debug)]
pub(crate) enum Stop {
    /// A signal, the host closing the window, `--exit-after*`, `--exit-when-clients-exit`
    /// or the end of the VT round trips.
    Requested,
    /// The host connection failed (nested only).
    HostLost,
    /// Presents kept failing.
    PresentFailed,
    /// An error that ends kokewm with it (a lost GPU, a lost seat or DRM device).
    Fatal(LaunchError),
}

/// The stop reason (the first one wins), the stop triggers (SIGINT, SIGTERM, SIGHUP;
/// `--exit-after`; `--exit-after-frames`; `--exit-when-clients-exit`) and the exit report.
pub(crate) struct SessionStop {
    stop: Option<Stop>,
    frames: u64,
    exit_after_frames: Option<u64>,
    exit_when_clients_exit: bool,
    signal: LoopSignal,
}

impl SessionStop {
    /// The triggers of `cfg`; stopping stops the loop through `signal`.
    pub(crate) fn new(cfg: &LaunchConfig, signal: LoopSignal) -> Self {
        Self {
            stop: None,
            frames: 0,
            exit_after_frames: cfg.exit_after_frames,
            exit_when_clients_exit: cfg.exit_when_clients_exit,
            signal,
        }
    }

    /// Stops the loop; the first reason is kept.
    pub(crate) fn stop(&mut self, why: Stop) {
        if self.stop.is_none() {
            self.stop = Some(why);
        }
        self.signal.stop();
    }

    /// Whether the session is stopping.
    pub(crate) fn is_stopping(&self) -> bool {
        self.stop.is_some()
    }

    /// Whether the session stops in order: as asked ([`Stop::Requested`]: SIGTERM, SIGINT or
    /// SIGHUP, the exit binding, `--exit-after*`), not for a failure.
    pub(crate) fn is_orderly(&self) -> bool {
        matches!(self.stop, Some(Stop::Requested))
    }

    /// A frame was submitted (`--exit-after-frames`).
    pub(crate) fn frame_submitted(&mut self) {
        self.frames += 1;
        if self.exit_after_frames.is_some_and(|n| self.frames >= n) {
            tracing::info!(frames = self.frames, "presented the requested frames");
            self.stop(Stop::Requested);
        }
    }

    /// After each loop iteration: `--exit-when-clients-exit` (asking `clients_are_gone`
    /// only then), and the loop is stopped again if the session is stopping, since running
    /// the loop clears a stop signalled before it ran.
    pub(crate) fn after_iteration(&mut self, clients_are_gone: impl FnOnce() -> bool) {
        if self.exit_when_clients_exit && clients_are_gone() {
            tracing::info!("every client is gone");
            self.stop(Stop::Requested);
        }
        if self.is_stopping() {
            self.signal.stop();
        }
    }

    /// Frames submitted so far.
    #[cfg(test)]
    pub(crate) fn frames(&self) -> u64 {
        self.frames
    }

    /// Why the session stops, once it does.
    #[cfg(test)]
    pub(crate) fn reason(&self) -> Option<&Stop> {
        self.stop.as_ref()
    }

    /// The reason the session stopped with, if it did.
    pub(crate) fn into_reason(self) -> Option<Stop> {
        self.stop
    }

    /// Inserts the source of `signals` ([`SIGNALS`]: SIGCHLD calls `reap`, the others stop
    /// the session as asked) and, for `--exit-after`, a timer that stops it. `of` gives the
    /// loop data's session stop. When the loop drops the source, a stop signal still pending
    /// is logged rather than ending the process, and the [`STOP_SIGNALS`] blocked as the
    /// source was made stay blocked until the process exits (`SessionSignals`).
    pub(crate) fn insert_sources<D: 'static>(
        handle: &LoopHandle<'static, D>,
        signals: SessionSignals,
        exit_after: Option<Duration>,
        of: fn(&mut D) -> &mut SessionStop,
        reap: fn(&mut D),
    ) -> Result<(), LaunchError> {
        handle
            .insert_source(signals, move |event, _, data| match event.signal() {
                Signal::SIGCHLD => reap(data),
                signal => {
                    tracing::info!(?signal, "exiting on a signal");
                    of(data).stop(Stop::Requested);
                }
            })
            .map_err(|e| LaunchErrorKind::EventLoop(e.error))?;
        if let Some(after) = exit_after {
            handle
                .insert_source(Timer::from_duration(after), move |_, _, data| {
                    tracing::info!("exiting after the requested time");
                    of(data).stop(Stop::Requested);
                    TimeoutAction::Drop
                })
                .map_err(|e| LaunchErrorKind::EventLoop(e.error))?;
        }
        Ok(())
    }

    /// Logs the failed checks and the summary line, and returns how kokewm ends. Every
    /// failed check is logged, whether it counts (`census_check`, `validation`) or not.
    pub(crate) fn conclude(
        stop: Option<Stop>,
        checks: &ExitChecks,
        census_check: bool,
        validation: ValidationMode,
    ) -> Result<ExitStatus, LaunchError> {
        if let Some(e) = &checks.gpu {
            tracing::error!("{e}");
        }
        for failure in &checks.census {
            tracing::error!("{failure}");
        }
        if checks.validation_errors > 0 {
            tracing::error!(
                validation_errors = checks.validation_errors,
                "the GPU reported validation errors"
            );
        }
        if checks.device_kept {
            tracing::error!("the GPU device outlived the exit: something still holds it");
        }
        let status = exit_status(
            stop,
            FailedChecks {
                gpu: checks.gpu.is_some(),
                validation: validation == ValidationMode::Fatal && checks.validation_errors > 0,
                census: census_check && !checks.census.is_empty(),
                device: census_check && checks.device_kept,
            },
        );
        ExitReport::new(&status, checks, census_check).log();
        status
    }
}

/// The summary line of a session's end, from the log alone: the exit code and what each
/// exit check found.
struct ExitReport {
    status: i32,
    /// `idle`, `timed_out` or `failed`.
    gpu: &'static str,
    /// `ok`, `failed`, or `unchecked` without `--census-check`.
    census: &'static str,
    validation_errors: u64,
    clients_terminated: usize,
    /// `destroyed`, or `kept` when something still held the GPU device.
    device: &'static str,
}

impl ExitReport {
    fn new(
        status: &Result<ExitStatus, LaunchError>,
        checks: &ExitChecks,
        census_check: bool,
    ) -> Self {
        Self {
            status: match status {
                Ok(status) => status.code(),
                Err(e) => e.exit_code(),
            },
            gpu: match checks.gpu {
                None => "idle",
                Some(SettleError::TimedOut(_)) => "timed_out",
                Some(SettleError::Failed(_)) => "failed",
            },
            census: match (census_check, checks.census.is_empty()) {
                (false, _) => "unchecked",
                (true, true) => "ok",
                (true, false) => "failed",
            },
            validation_errors: checks.validation_errors,
            clients_terminated: checks.clients_terminated,
            device: if checks.device_kept {
                "kept"
            } else {
                "destroyed"
            },
        }
    }

    /// `exit status=0 gpu=idle census=ok validation_errors=0 clients_terminated=4
    /// device=destroyed` (the words as `%` values, which the log writes without quotes).
    fn log(&self) {
        tracing::info!(
            status = self.status,
            gpu = %self.gpu,
            census = %self.census,
            validation_errors = self.validation_errors,
            clients_terminated = self.clients_terminated,
            device = %self.device,
            "exit"
        );
    }
}

/// How a session that stopped for `stop` ends kokewm, given which exit checks `failed`. A
/// fatal error is returned; see [`ExitStatus::after_checks`] for the rest.
fn exit_status(stop: Option<Stop>, failed: FailedChecks) -> Result<ExitStatus, LaunchError> {
    let stopped = match stop {
        None | Some(Stop::Requested) => ExitStatus::Success,
        Some(Stop::HostLost) => ExitStatus::HostLost,
        Some(Stop::PresentFailed) => ExitStatus::PresentFailed,
        Some(Stop::Fatal(e)) => return Err(e),
    };
    Ok(stopped.after_checks(failed))
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::ffi::OsString;
    use std::time::Duration;

    use calloop::EventLoop;
    use calloop::signals::Signals;
    use koke_gpu::GpuError;
    use koke_resource::census::Census;
    use nix::errno::Errno;
    use nix::sys::signal::{SigSet, Signal, raise};
    use nix::sys::signalfd::{SfdFlags, SignalFd};
    use tracing::Level;

    use super::{
        SIGNALS, SessionSignals, SessionStop, Stop, exit_status, log_pending_stop_signals,
    };
    use crate::app::census_keys::SURFACES;
    use crate::app::cli::{LaunchConfig, ValidationMode};
    use crate::app::completion::SettleError;
    use crate::app::entry::LaunchErrorKind;
    use crate::app::runtime::ExitChecks;
    use crate::app::selfcheck::{ExitStatus, FailedChecks, check_clients_gone};
    use crate::testkit::log_capture::capture;
    use crate::testkit::own_process::run_alone;

    /// The signals that end the process by default, as the thread masks hold them.
    const STOP: [Signal; 3] = [Signal::SIGINT, Signal::SIGTERM, Signal::SIGHUP];

    /// Those of [`STOP`] blocked on this thread.
    fn blocked_stop_signals() -> Vec<Signal> {
        let mask = SigSet::thread_get_mask().expect("the thread's signal mask");
        STOP.into_iter().filter(|s| mask.contains(*s)).collect()
    }

    fn config(args: &[&str]) -> LaunchConfig {
        let args = ["kokewm", "--backend", "nested"].iter().chain(args);
        LaunchConfig::parse(args.map(OsString::from)).expect("a valid command line")
    }

    /// Loop data with a session stop and the clients it reaped.
    struct Session {
        stop: SessionStop,
        reaped: u32,
        iterations: u32,
    }

    fn session(args: &[&str]) -> (EventLoop<'static, Session>, Session) {
        let event_loop = EventLoop::try_new().expect("an event loop");
        let stop = SessionStop::new(&config(args), event_loop.get_signal());
        let session = Session {
            stop,
            reaped: 0,
            iterations: 0,
        };
        (event_loop, session)
    }

    fn insert_sources(
        event_loop: &EventLoop<'static, Session>,
        signals: Signals,
        exit_after: Option<Duration>,
    ) {
        SessionStop::insert_sources(
            &event_loop.handle(),
            SessionSignals::new(signals),
            exit_after,
            |s| &mut s.stop,
            |s| s.reaped += 1,
        )
        .expect("the sources");
    }

    /// How each stop ends kokewm: a fatal error is returned whatever the checks found, a
    /// lost host or failing presents mask the checks, and a requested stop (or none) is
    /// changed by a failed check.
    #[test]
    fn each_stop_has_its_exit_status() {
        let none = FailedChecks::default();
        let all = FailedChecks {
            gpu: true,
            validation: true,
            census: true,
            device: true,
        };
        let validation = FailedChecks {
            validation: true,
            ..none
        };
        let fatal = || Some(Stop::Fatal(LaunchErrorKind::DeviceLost.into()));
        let table = [
            (None, none, Some(ExitStatus::Success)),
            (None, validation, Some(ExitStatus::ValidationFailed)),
            (Some(Stop::Requested), none, Some(ExitStatus::Success)),
            (
                Some(Stop::Requested),
                validation,
                Some(ExitStatus::ValidationFailed),
            ),
            (Some(Stop::Requested), all, Some(ExitStatus::GpuFailed)),
            (Some(Stop::HostLost), all, Some(ExitStatus::HostLost)),
            (
                Some(Stop::PresentFailed),
                all,
                Some(ExitStatus::PresentFailed),
            ),
            (fatal(), none, None),
            (fatal(), all, None),
        ];
        for (stop, failed, expected) in table {
            let what = format!("{stop:?} with {failed:?}");
            let status = exit_status(stop, failed);
            assert_eq!(status.ok(), expected, "{what}");
        }
    }

    #[test]
    fn the_first_stop_reason_wins() {
        let (_event_loop, mut s) = session(&[]);
        assert!(!s.stop.is_stopping());
        s.stop.stop(Stop::PresentFailed);
        s.stop.stop(Stop::Requested);
        assert!(s.stop.is_stopping());
        assert!(matches!(s.stop.reason(), Some(Stop::PresentFailed)));
    }

    /// B5 (source A): only a requested stop is orderly (the exit then ends the trials no shown
    /// frame used); a stop for a failure is not, nor is a request that comes after one.
    #[test]
    fn only_a_requested_stop_is_orderly() {
        let fatal = || Stop::Fatal(LaunchErrorKind::DeviceLost.into());
        for (first, orderly) in [
            (Stop::Requested, true),
            (Stop::HostLost, false),
            (Stop::PresentFailed, false),
            (fatal(), false),
        ] {
            let what = format!("{first:?}");
            let (_event_loop, mut s) = session(&[]);
            assert!(!s.stop.is_orderly(), "not stopping");
            s.stop.stop(first);
            s.stop.stop(Stop::Requested);
            assert_eq!(s.stop.is_orderly(), orderly, "{what}");
        }
    }

    #[test]
    fn exit_after_frames_stops_once_the_frames_are_submitted() {
        let (_event_loop, mut s) = session(&["--exit-after-frames", "2"]);
        s.stop.frame_submitted();
        assert_eq!(s.stop.frames(), 1);
        assert!(!s.stop.is_stopping(), "one frame of two");
        s.stop.frame_submitted();
        assert!(matches!(s.stop.reason(), Some(Stop::Requested)));

        let (_event_loop, mut s) = session(&[]);
        for _ in 0..100 {
            s.stop.frame_submitted();
        }
        assert!(!s.stop.is_stopping(), "without --exit-after-frames");
    }

    /// `--exit-when-clients-exit` asks whether the clients are gone after each iteration;
    /// without it, the question (a census snapshot) is never asked.
    #[test]
    fn exit_when_clients_exit_stops_once_they_are_gone() {
        let (_event_loop, mut s) = session(&["--exit-when-clients-exit"]);
        s.stop.after_iteration(|| false);
        assert!(!s.stop.is_stopping());
        s.stop.after_iteration(|| true);
        assert!(matches!(s.stop.reason(), Some(Stop::Requested)));

        let (_event_loop, mut s) = session(&[]);
        let asked = Cell::new(false);
        s.stop.after_iteration(|| {
            asked.set(true);
            true
        });
        assert!(!s.stop.is_stopping());
        assert!(!asked.get(), "the clients are not looked at");
    }

    /// Running the loop clears its stop signal: a stop from before the loop ran (a failed
    /// start of the clients, say) is signalled again after the first iteration.
    #[test]
    fn a_stop_before_the_loop_runs_ends_its_first_iteration() {
        let (mut event_loop, mut s) = session(&[]);
        s.stop.stop(Stop::Requested);
        let signal = event_loop.get_signal();
        event_loop
            .run(Some(Duration::from_millis(1)), &mut s, |s| {
                s.iterations += 1;
                if s.iterations > 50 {
                    signal.stop();
                }
                s.stop.after_iteration(|| false);
            })
            .expect("the loop runs");
        assert_eq!(s.iterations, 1);
    }

    /// SIGINT, SIGTERM and SIGHUP (a hangup of kokewm's terminal, such as the end of its VT
    /// login) stop the session as asked; SIGCHLD reaps the started clients. Each signal is
    /// raised on this thread only, which blocks them all first: one the source misses stays
    /// pending until it is drained, instead of ending the test process.
    #[test]
    fn sigint_sigterm_and_sighup_stop_the_session_and_sigchld_reaps() {
        let handled = [
            Signal::SIGINT,
            Signal::SIGTERM,
            Signal::SIGHUP,
            Signal::SIGCHLD,
        ];
        let all: SigSet = handled.into_iter().collect();
        for signal in handled {
            all.thread_block().expect("the signals are blocked");
            let (mut event_loop, mut s) = session(&[]);
            insert_sources(
                &event_loop,
                Signals::new(&SIGNALS).expect("a signal source"),
                None,
            );
            raise(signal).expect("the signal is raised");
            event_loop
                .dispatch(Some(Duration::from_millis(200)), &mut s)
                .expect("a dispatch");
            let pending = SignalFd::with_flags(&all, SfdFlags::SFD_NONBLOCK).expect("a signalfd");
            while let Ok(Some(_)) = pending.read_signal() {}
            drop(event_loop);

            if signal == Signal::SIGCHLD {
                assert!(s.reaped >= 1, "{signal}");
                assert!(!s.stop.is_stopping(), "{signal}");
            } else {
                assert!(
                    matches!(s.stop.reason(), Some(Stop::Requested)),
                    "{signal}: {:?}",
                    s.stop.reason()
                );
            }
        }
    }

    /// A stop signal still pending when the session's loop drops its signal source (a
    /// logout's SIGHUP right after the SIGTERM that stopped the session) is read and logged
    /// by the drop, which keeps the stop signals blocked, instead of ending the process with
    /// its default action and losing the exit's log lines and code. Run alone: it sets its
    /// thread's signal mask, and on a failure SIGHUP ends its process.
    #[test]
    fn a_stop_signal_pending_as_the_session_loop_drops_its_signal_source_does_not_end_the_process()
    {
        run_alone(
            module_path!(),
            "a_stop_signal_pending_as_the_session_loop_drops_its_signal_source_does_not_end_the_process",
            || {
                let (mut event_loop, mut s) = session(&[]);
                insert_sources(
                    &event_loop,
                    Signals::new(&SIGNALS).expect("a signal source"),
                    None,
                );
                raise(Signal::SIGTERM).expect("SIGTERM is raised on this thread");
                event_loop
                    .dispatch(Some(Duration::ZERO), &mut s)
                    .expect("a dispatch");
                assert!(
                    matches!(s.stop.reason(), Some(Stop::Requested)),
                    "the premise: SIGTERM stops the session: {:?}",
                    s.stop.reason()
                );
                raise(Signal::SIGHUP).expect("SIGHUP is raised on this thread");

                let ((), log) = capture(|| drop(event_loop));

                assert_eq!(blocked_stop_signals(), STOP, "still blocked after the drop");
                let pending =
                    SignalFd::with_flags(&STOP.into_iter().collect(), SfdFlags::SFD_NONBLOCK)
                        .expect("a signalfd");
                assert!(
                    matches!(pending.read_signal(), Ok(None)),
                    "the drop read the pending SIGHUP"
                );
                let lines = log.lines("a stop signal came as the session ended; the exit goes on");
                let [line] = lines[..] else {
                    panic!("one line for the pending SIGHUP, not {lines:?}");
                };
                assert_eq!(line.level, Level::INFO);
                assert_eq!(line.field("signal"), Some("SIGHUP"));
            },
        );
    }

    /// The stop signals stay blocked as the session's loop drops its signal source (whose
    /// calloop source would unblock them): one that comes after the drop stays pending. Run
    /// alone: it sets its thread's signal mask.
    #[test]
    fn the_stop_signals_stay_blocked_when_the_session_loop_drops_its_signal_source() {
        run_alone(
            module_path!(),
            "the_stop_signals_stay_blocked_when_the_session_loop_drops_its_signal_source",
            || {
                let (event_loop, _s) = session(&[]);
                insert_sources(
                    &event_loop,
                    Signals::new(&SIGNALS).expect("a signal source"),
                    None,
                );
                assert_eq!(
                    blocked_stop_signals(),
                    STOP,
                    "the premise: the source blocks them"
                );

                drop(event_loop);

                assert_eq!(
                    blocked_stop_signals(),
                    STOP,
                    "still blocked as the loop drops the source"
                );
            },
        );
    }

    /// Runs `f` with no fd left (the open-file limit lowered to the lowest free fd), then puts
    /// the limit back. Only for a test run alone.
    fn with_no_fd_left<R>(f: impl FnOnce() -> R) -> R {
        use std::os::fd::AsRawFd as _;

        use rustix::process::{Resource, Rlimit, getrlimit, setrlimit};

        let limit = getrlimit(Resource::Nofile);
        let lowest_free = std::fs::File::open("/dev/null")
            .expect("a free fd")
            .as_raw_fd();
        setrlimit(
            Resource::Nofile,
            Rlimit {
                current: Some(u64::try_from(lowest_free).expect("an fd")),
                maximum: limit.maximum,
            },
        )
        .expect("no fd left");
        let done = f();
        setrlimit(Resource::Nofile, limit).expect("the limit back");
        done
    }

    /// A stop signal that the drop of the session's signal source cannot read (no fd was
    /// left for its reader) stays pending as the loop drops the source, rather than ending the
    /// process with its default action and losing the exit's log lines and code: calloop's
    /// source, whose own drop would unblock the stop signals, is not released while they are
    /// blocked. Run alone: it lowers its open-file limit and sets its thread's signal mask, and
    /// on a failure SIGHUP ends its process.
    #[test]
    fn a_stop_signal_the_drop_cannot_read_stays_pending_instead_of_ending_the_process() {
        run_alone(
            module_path!(),
            "a_stop_signal_the_drop_cannot_read_stays_pending_instead_of_ending_the_process",
            || {
                let (mut event_loop, mut s) = session(&[]);
                let signals = Signals::new(&SIGNALS).expect("a signal source");
                let (signals, log) = capture(|| with_no_fd_left(|| SessionSignals::new(signals)));
                let warned = log.at_or_above(Level::WARN);
                assert_eq!(warned.len(), 1, "the premise: no reader: {warned:?}");
                SessionStop::insert_sources(
                    &event_loop.handle(),
                    signals,
                    None,
                    |s| &mut s.stop,
                    |s| s.reaped += 1,
                )
                .expect("the sources");
                raise(Signal::SIGTERM).expect("SIGTERM is raised on this thread");
                event_loop
                    .dispatch(Some(Duration::ZERO), &mut s)
                    .expect("a dispatch");
                assert!(
                    matches!(s.stop.reason(), Some(Stop::Requested)),
                    "the premise: SIGTERM stops the session: {:?}",
                    s.stop.reason()
                );
                raise(Signal::SIGHUP).expect("SIGHUP is raised on this thread");

                drop(event_loop);

                assert_eq!(blocked_stop_signals(), STOP, "still blocked after the drop");
                let pending =
                    SignalFd::with_flags(&STOP.into_iter().collect(), SfdFlags::SFD_NONBLOCK)
                        .expect("a signalfd");
                let read = |pending: &SignalFd| {
                    pending
                        .read_signal()
                        .expect("a read of the pending stop signals")
                        .map(|info| info.ssi_signo)
                };
                assert_eq!(
                    read(&pending),
                    Some(Signal::SIGHUP as u32),
                    "SIGHUP still pending"
                );
                assert_eq!(read(&pending), None, "nothing else pending");
            },
        );
    }

    /// A signal source of no stop signal (a test's SIGWINCH source, on a thread that blocks
    /// none) is released as the loop drops it: its signal is unblocked again. Run alone: it
    /// sets its thread's signal mask.
    #[test]
    fn a_source_of_no_stop_signal_is_released_at_the_drop() {
        run_alone(
            module_path!(),
            "a_source_of_no_stop_signal_is_released_at_the_drop",
            || {
                let winch_blocked = || {
                    SigSet::thread_get_mask()
                        .expect("the thread's signal mask")
                        .contains(Signal::SIGWINCH)
                };
                SigSet::from_iter(STOP)
                    .thread_unblock()
                    .expect("the premise: no stop signal is blocked");
                let (event_loop, _s) = session(&[]);
                insert_sources(
                    &event_loop,
                    Signals::new(&[calloop::signals::Signal::SIGWINCH]).expect("a signal source"),
                    None,
                );
                assert!(winch_blocked(), "the premise: the source blocks SIGWINCH");

                drop(event_loop);

                assert!(!winch_blocked(), "SIGWINCH unblocked as the loop drops it");
                let blocked = blocked_stop_signals();
                assert!(blocked.is_empty(), "no stop signal blocked: {blocked:?}");
            },
        );
    }

    /// The signal source joins the session's loop even when no fd was left for the reader of
    /// the stop signals pending at its drop: the start does not fail on that reader. It says
    /// so, the source stops the session as asked, and the loop's drop keeps the stop signals
    /// blocked. Run alone: it lowers its open-file limit and sets its thread's signal mask.
    #[test]
    fn the_signal_source_joins_the_loop_when_no_fd_is_left_for_the_pending_signals_reader() {
        run_alone(
            module_path!(),
            "the_signal_source_joins_the_loop_when_no_fd_is_left_for_the_pending_signals_reader",
            || {
                let (mut event_loop, mut s) = session(&[]);
                let signals = Signals::new(&SIGNALS).expect("a signal source");
                let (inserted, log) = capture(|| {
                    let signals = with_no_fd_left(|| SessionSignals::new(signals));
                    SessionStop::insert_sources(
                        &event_loop.handle(),
                        signals,
                        None,
                        |s| &mut s.stop,
                        |s| s.reaped += 1,
                    )
                });

                inserted.expect("the sources, with no fd left for the reader");
                let warned = log.at_or_above(Level::WARN);
                let [line] = warned[..] else {
                    panic!("one WARN line for the reader, not {warned:?}");
                };
                assert!(line.message.contains("stop signals"), "{line:?}");
                assert_eq!(
                    blocked_stop_signals(),
                    STOP,
                    "still blocked after the start"
                );
                raise(Signal::SIGTERM).expect("SIGTERM is raised on this thread");
                event_loop
                    .dispatch(Some(Duration::ZERO), &mut s)
                    .expect("a dispatch");
                assert!(
                    matches!(s.stop.reason(), Some(Stop::Requested)),
                    "SIGTERM stops the session: {:?}",
                    s.stop.reason()
                );

                drop(event_loop);

                assert_eq!(
                    blocked_stop_signals(),
                    STOP,
                    "still blocked as the loop drops the source"
                );
            },
        );
    }

    /// The stop signals still pending at the source's drop are read until a read fails: that
    /// read is warned of, and nothing is read after it.
    #[test]
    fn a_pending_stop_signal_that_cannot_be_read_is_warned_and_ends_the_reading() {
        let mut reads = vec![
            Ok(Some(Signal::SIGHUP)),
            Err(Errno::EIO),
            Ok(Some(Signal::SIGINT)),
        ]
        .into_iter();
        let mut read = 0;

        let ((), log) = capture(|| {
            log_pending_stop_signals(|| {
                read += 1;
                reads.next().unwrap_or(Ok(None))
            });
        });

        assert_eq!(read, 2, "no read after the failed one");
        let lines = log.lines("a stop signal came as the session ended; the exit goes on");
        let [line] = lines[..] else {
            panic!("one line for the SIGHUP read, not {lines:?}");
        };
        assert_eq!(line.level, Level::INFO);
        assert_eq!(line.field("signal"), Some("SIGHUP"));
        let warned = log.at_or_above(Level::WARN);
        let [line] = warned[..] else {
            panic!("one WARN line for the failed read, not {warned:?}");
        };
        assert_eq!(line.message, "cannot read the pending stop signals");
    }

    /// W11#4 (W10#8): a stop signal sent again and again as the source drops is pending again
    /// after each read, so the reading has a bound: twice the stop signals (each can be pending
    /// for the thread and for the process), each logged; what comes after stays pending, blocked.
    #[test]
    fn the_signal_drain_reads_at_most_twice_the_stop_signals() {
        let mut read = 0;

        let ((), log) = capture(|| {
            log_pending_stop_signals(|| {
                read += 1;
                Ok((read <= 1000).then_some(Signal::SIGHUP))
            });
        });

        assert_eq!(read, 2 * super::STOP_SIGNALS.len(), "six reads");
        let lines = log.lines("a stop signal came as the session ended; the exit goes on");
        assert_eq!(lines.len(), 6, "one INFO line a read: {lines:?}");
        assert!(lines.iter().all(|line| line.level == Level::INFO));
    }

    #[test]
    fn exit_after_stops_the_session_as_asked() {
        let (mut event_loop, mut s) = session(&[]);
        insert_sources(
            &event_loop,
            Signals::new(&[]).expect("a signal source"),
            Some(Duration::from_millis(5)),
        );
        for _ in 0..100 {
            if s.stop.is_stopping() {
                break;
            }
            event_loop
                .dispatch(Some(Duration::from_millis(20)), &mut s)
                .expect("a dispatch");
        }
        assert!(matches!(s.stop.reason(), Some(Stop::Requested)));
    }

    /// The exit line reports the code kokewm ends with and what each exit check found: the
    /// GPU (idle, timed_out, failed), the census (ok, failed, or unchecked without
    /// `--census-check`), the validation messages and the client groups sent SIGTERM.
    #[test]
    fn the_summary_line_names_each_check() {
        use ValidationMode::{Fatal, Off, On};
        let census = Census::default();
        let _leaked = census.track(SURFACES);
        let leak = || vec![check_clients_gone(&census.snapshot()).expect_err("a leak")];
        let checks = |gpu, census, validation_errors| ExitChecks {
            gpu,
            census,
            validation_errors,
            clients_terminated: 4,
            device_kept: false,
        };
        let kept = |checks: ExitChecks| ExitChecks {
            device_kept: true,
            ..checks
        };
        let timed_out = || Some(SettleError::TimedOut(Duration::from_secs(10)));
        let lost = || Some(SettleError::Failed(GpuError::DeviceLost));
        let fatal = || Some(Stop::Fatal(LaunchErrorKind::DeviceLost.into()));
        let requested = || Some(Stop::Requested);
        let table = [
            (
                None,
                checks(None, vec![], 0),
                true,
                Fatal,
                (0, "idle", "ok", 0),
            ),
            (
                requested(),
                checks(timed_out(), vec![], 0),
                false,
                Off,
                (1, "timed_out", "unchecked", 0),
            ),
            (
                requested(),
                checks(lost(), vec![], 0),
                true,
                On,
                (1, "failed", "ok", 0),
            ),
            (
                requested(),
                checks(None, leak(), 0),
                true,
                On,
                (3, "idle", "failed", 0),
            ),
            (
                requested(),
                checks(None, leak(), 0),
                false,
                On,
                (0, "idle", "unchecked", 0),
            ),
            (
                requested(),
                checks(None, vec![], 2),
                true,
                Fatal,
                (2, "idle", "ok", 2),
            ),
            (
                requested(),
                checks(None, vec![], 2),
                true,
                On,
                (0, "idle", "ok", 2),
            ),
            (
                Some(Stop::HostLost),
                checks(None, leak(), 2),
                true,
                Fatal,
                (5, "idle", "failed", 2),
            ),
            (
                Some(Stop::PresentFailed),
                checks(None, vec![], 0),
                true,
                On,
                (4, "idle", "ok", 0),
            ),
            (
                fatal(),
                checks(lost(), vec![], 0),
                true,
                On,
                (1, "failed", "ok", 0),
            ),
            (
                requested(),
                kept(checks(None, vec![], 0)),
                true,
                Fatal,
                (3, "idle", "ok", 0),
            ),
            (
                requested(),
                kept(checks(None, vec![], 0)),
                false,
                Fatal,
                (0, "idle", "unchecked", 0),
            ),
        ];
        for (stop, checks, census_check, validation, expected) in table {
            let what = format!("{stop:?} with {checks:?}, census check {census_check}");
            let (result, log) =
                capture(|| SessionStop::conclude(stop, &checks, census_check, validation));
            let code = result.as_ref().map_or_else(|e| e.exit_code(), |s| s.code());
            let lines = log.lines("exit");
            let [line] = lines[..] else {
                panic!("{what}: one exit line, not {lines:?}");
            };
            assert_eq!(line.level, Level::INFO, "{what}");
            let field = |name| {
                line.field(name)
                    .unwrap_or_else(|| panic!("{what}: no {name}"))
            };
            let (status, gpu, census, validation_errors) = expected;
            assert_eq!(field("status"), status.to_string(), "{what}");
            assert_eq!(code, status, "{what}: the line's status is the exit code");
            assert_eq!(field("gpu"), gpu, "{what}");
            assert_eq!(field("census"), census, "{what}");
            assert_eq!(
                field("validation_errors"),
                validation_errors.to_string(),
                "{what}"
            );
            assert_eq!(field("clients_terminated"), "4", "{what}");
            let device = if checks.device_kept {
                "kept"
            } else {
                "destroyed"
            };
            assert_eq!(field("device"), device, "{what}");
        }
    }

    /// Whatever counts, every failed check is logged as an error before the summary.
    #[test]
    fn failed_checks_are_logged_before_the_summary() {
        let census = Census::default();
        let _leaked = census.track(SURFACES);
        let failure = check_clients_gone(&census.snapshot()).expect_err("a leak");
        let census_message = failure.to_string();
        let checks = ExitChecks {
            gpu: Some(SettleError::TimedOut(Duration::from_secs(10))),
            census: vec![failure],
            validation_errors: 1,
            clients_terminated: 0,
            device_kept: true,
        };
        let (_, log) = capture(|| {
            SessionStop::conclude(Some(Stop::HostLost), &checks, false, ValidationMode::Off)
        });
        for message in [
            "the GPU did not finish within 10s",
            census_message.as_str(),
            "the GPU reported validation errors",
            "the GPU device outlived the exit: something still holds it",
        ] {
            let lines = log.lines(message);
            assert_eq!(lines.len(), 1, "{message:?}");
            assert_eq!(lines[0].level, Level::ERROR, "{message:?}");
        }
    }
}

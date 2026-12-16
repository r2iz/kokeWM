// SPDX-License-Identifier: GPL-3.0-or-later
//! L0: the supervisor's rules, on a manual clock.

use std::time::Duration;

use koke_time::{Clock, ManualClock, MonoTime};

use super::{ExitKind, RestartMode, ServiceId, Supervisor, SupervisorAction, SupervisorError};

const IM: ServiceId = ServiceId::InputMethod;
const POLICY: ServiceId = ServiceId::PolicyHost;
const SATELLITE: ServiceId = ServiceId::Satellite;
const STARTUP: ServiceId = ServiceId::Startup(0);

fn ms(n: u64) -> Duration {
    Duration::from_millis(n)
}

fn clock() -> ManualClock {
    ManualClock::new(MonoTime::from_since_origin(Duration::from_secs(100)))
}

fn after(clock: &ManualClock, d: Duration) -> MonoTime {
    clock.now().checked_add(d).unwrap()
}

/// A supervisor with `svc` added and started (if its mode starts it at once).
fn with(svc: ServiceId, mode: RestartMode, awaits_departure: bool) -> Supervisor {
    let mut sup = Supervisor::default();
    sup.add(svc, mode, awaits_departure).unwrap();
    sup
}

/// Ends the running instance of `svc` by itself: its process exits as `how`, then its
/// connection departs.
fn ends(sup: &mut Supervisor, svc: ServiceId, how: ExitKind, now: MonoTime) -> SupervisorAction {
    assert_eq!(sup.exited(svc, how, now), SupervisorAction::None);
    sup.departed(svc, now)
}

#[test]
fn eager_and_never_services_start_at_once_on_demand_ones_wait() {
    let mut sup = Supervisor::default();
    assert_eq!(
        sup.add(IM, RestartMode::Eager, true),
        Ok(SupervisorAction::Start(IM))
    );
    assert_eq!(
        sup.add(STARTUP, RestartMode::Never, false),
        Ok(SupervisorAction::Start(STARTUP))
    );
    assert_eq!(
        sup.add(SATELLITE, RestartMode::OnDemand, true),
        Ok(SupervisorAction::None)
    );
    assert!(sup.is_running(IM));
    assert!(sup.is_running(STARTUP));
    assert!(!sup.is_running(SATELLITE));
}

#[test]
fn a_service_is_added_once() {
    let mut sup = with(IM, RestartMode::Eager, true);
    assert_eq!(
        sup.add(IM, RestartMode::Never, false),
        Err(SupervisorError::Duplicate(IM))
    );
}

#[test]
fn restarting_an_unknown_service_is_an_error() {
    let mut sup = Supervisor::default();
    let now = clock().now();
    assert_eq!(
        sup.restart_requested(POLICY),
        Err(SupervisorError::Unknown(POLICY))
    );
    assert_eq!(
        sup.demanded(SATELLITE, now),
        Err(SupervisorError::Unknown(SATELLITE))
    );
}

/// A failed eager service starts again after 0.5 s, not before.
#[test]
fn a_failed_eager_service_starts_again_after_the_backoff() {
    let clock = clock();
    let mut sup = with(IM, RestartMode::Eager, true);
    let at = after(&clock, ms(500));
    assert_eq!(
        ends(&mut sup, IM, ExitKind::Failed, clock.now()),
        SupervisorAction::StartAt(IM, at)
    );
    assert!(!sup.is_running(IM));
    clock.advance(ms(499));
    assert_eq!(
        sup.due(IM, clock.now()),
        SupervisorAction::StartAt(IM, at),
        "too early: the timer is armed again"
    );
    clock.advance(ms(1));
    assert_eq!(sup.due(IM, clock.now()), SupervisorAction::Start(IM));
    assert!(sup.is_running(IM));
    assert_eq!(
        sup.due(IM, clock.now()),
        SupervisorAction::None,
        "a second firing starts nothing"
    );
}

/// 0.5, 1, 2, 4 s: four restarts, and the fifth failure within 20 s gives up (KWin's
/// rule).
#[test]
fn the_backoff_doubles_and_five_failures_in_20_s_give_up() {
    let clock = clock();
    let mut sup = with(IM, RestartMode::Eager, true);
    for delay in [500, 1000, 2000, 4000] {
        let at = after(&clock, ms(delay));
        assert_eq!(
            ends(&mut sup, IM, ExitKind::Failed, clock.now()),
            SupervisorAction::StartAt(IM, at),
            "delay {delay} ms"
        );
        clock.set(at);
        assert_eq!(sup.due(IM, clock.now()), SupervisorAction::Start(IM));
    }
    assert_eq!(
        ends(&mut sup, IM, ExitKind::Failed, clock.now()),
        SupervisorAction::GiveUp(IM)
    );
    assert!(!sup.is_running(IM));
    clock.advance(Duration::from_secs(60));
    assert_eq!(sup.due(IM, clock.now()), SupervisorAction::None);
}

/// Failures more than 20 s apart never add up.
#[test]
fn failures_older_than_20_s_are_forgotten() {
    let clock = clock();
    let mut sup = with(IM, RestartMode::Eager, true);
    for _ in 0..10 {
        let at = after(&clock, ms(500));
        assert_eq!(
            ends(&mut sup, IM, ExitKind::Failed, clock.now()),
            SupervisorAction::StartAt(IM, at)
        );
        clock.set(at);
        assert_eq!(sup.due(IM, clock.now()), SupervisorAction::Start(IM));
        clock.advance(Duration::from_secs(20));
    }
}

/// An eager service that ends cleanly chose to stop; a service run once is not run again.
#[test]
fn clean_exits_and_run_once_services_are_not_restarted() {
    let clock = clock();
    let mut sup = with(IM, RestartMode::Eager, true);
    assert_eq!(
        ends(&mut sup, IM, ExitKind::Clean, clock.now()),
        SupervisorAction::None
    );
    assert!(!sup.is_running(IM));

    let mut sup = with(STARTUP, RestartMode::Never, false);
    assert_eq!(
        sup.exited(STARTUP, ExitKind::Failed, clock.now()),
        SupervisorAction::None
    );
    assert!(!sup.is_running(STARTUP));
}

/// A service without a connection of its own is over when its process exits.
#[test]
fn a_service_without_a_connection_ends_with_its_process() {
    let clock = clock();
    let mut sup = with(STARTUP, RestartMode::Eager, false);
    assert_eq!(
        sup.exited(STARTUP, ExitKind::Failed, clock.now()),
        SupervisorAction::StartAt(STARTUP, after(&clock, ms(500)))
    );
}

/// 3.36: a restart ends the instance (SIGTERM), and the next one starts only once the old
/// process has exited and its connection has departed, in either order.
#[test]
fn a_restart_waits_for_the_exit_and_the_departure() {
    let clock = clock();
    let now = clock.now();
    let mut sup = with(IM, RestartMode::Eager, true);
    assert_eq!(
        sup.restart_requested(IM),
        Ok(SupervisorAction::Terminate(IM))
    );
    assert_eq!(
        sup.restart_requested(IM),
        Ok(SupervisorAction::None),
        "asked twice: one SIGTERM"
    );
    assert_eq!(sup.exited(IM, ExitKind::Clean, now), SupervisorAction::None);
    assert_eq!(sup.departed(IM, now), SupervisorAction::Start(IM));

    assert_eq!(
        sup.restart_requested(IM),
        Ok(SupervisorAction::Terminate(IM))
    );
    assert_eq!(
        sup.departed(IM, now),
        SupervisorAction::None,
        "already being terminated"
    );
    assert_eq!(
        sup.exited(IM, ExitKind::Failed, now),
        SupervisorAction::Start(IM),
        "a requested restart has no backoff, however the old one ended"
    );
}

/// The fast reconnect of 3.36: the old process is long gone, but its connection is not; the
/// new instance (which connects at once) is not started until the connection departs.
#[test]
fn a_new_instance_waits_for_a_lingering_connection() {
    let clock = clock();
    let mut sup = with(IM, RestartMode::Eager, true);
    assert_eq!(
        sup.restart_requested(IM),
        Ok(SupervisorAction::Terminate(IM))
    );
    assert_eq!(
        sup.exited(IM, ExitKind::Failed, clock.now()),
        SupervisorAction::None
    );
    clock.advance(Duration::from_secs(30));
    assert_eq!(sup.due(IM, clock.now()), SupervisorAction::None);
    assert_eq!(
        sup.restart_requested(IM),
        Ok(SupervisorAction::None),
        "no second SIGTERM for an exited process"
    );
    assert!(sup.is_running(IM), "the instance is not over");
    assert_eq!(sup.departed(IM, clock.now()), SupervisorAction::Start(IM));
}

/// A failure's restart also waits for the departure, and the backoff counts from the end.
#[test]
fn a_failure_restart_waits_for_the_departure_too() {
    let clock = clock();
    let mut sup = with(IM, RestartMode::Eager, true);
    assert_eq!(
        sup.exited(IM, ExitKind::Failed, clock.now()),
        SupervisorAction::None
    );
    clock.advance(ms(300));
    assert_eq!(
        sup.departed(IM, clock.now()),
        SupervisorAction::StartAt(IM, after(&clock, ms(500)))
    );
}

/// A running service whose connection departed is of no use: it is ended, and started
/// again as after a failure, however its process exits.
#[test]
fn a_service_that_lost_its_connection_is_ended_and_restarted() {
    let clock = clock();
    let mut sup = with(IM, RestartMode::Eager, true);
    assert_eq!(
        sup.departed(IM, clock.now()),
        SupervisorAction::Terminate(IM)
    );
    assert_eq!(
        sup.exited(IM, ExitKind::Clean, clock.now()),
        SupervisorAction::StartAt(IM, after(&clock, ms(500)))
    );
}

/// A restart asked for during the backoff starts at once and clears the failures; the
/// backoff's timer then starts nothing.
#[test]
fn a_restart_request_cuts_the_backoff_short() {
    let clock = clock();
    let mut sup = with(IM, RestartMode::Eager, true);
    let at = after(&clock, ms(500));
    assert_eq!(
        ends(&mut sup, IM, ExitKind::Failed, clock.now()),
        SupervisorAction::StartAt(IM, at)
    );
    assert_eq!(sup.restart_requested(IM), Ok(SupervisorAction::Start(IM)));
    clock.set(at);
    assert_eq!(sup.due(IM, clock.now()), SupervisorAction::None);
    assert_eq!(
        ends(&mut sup, IM, ExitKind::Failed, clock.now()),
        SupervisorAction::StartAt(IM, after(&clock, ms(500))),
        "the failures before the request are forgotten"
    );
}

/// A service that gave up starts again when asked, with a clean slate.
#[test]
fn a_restart_request_revives_a_service_that_gave_up() {
    let clock = clock();
    let mut sup = with(POLICY, RestartMode::Eager, true);
    for _ in 0..4 {
        let SupervisorAction::StartAt(_, at) =
            ends(&mut sup, POLICY, ExitKind::Failed, clock.now())
        else {
            panic!("a restart");
        };
        clock.set(at);
        assert_eq!(
            sup.due(POLICY, clock.now()),
            SupervisorAction::Start(POLICY)
        );
    }
    assert_eq!(
        ends(&mut sup, POLICY, ExitKind::Failed, clock.now()),
        SupervisorAction::GiveUp(POLICY)
    );
    assert_eq!(
        sup.restart_requested(POLICY),
        Ok(SupervisorAction::Start(POLICY))
    );
    assert_eq!(
        ends(&mut sup, POLICY, ExitKind::Failed, clock.now()),
        SupervisorAction::StartAt(POLICY, after(&clock, ms(500)))
    );
}

#[test]
fn a_service_that_cannot_be_started_is_retried_as_after_a_failure() {
    let clock = clock();
    let mut sup = with(IM, RestartMode::Eager, true);
    assert_eq!(
        sup.start_failed(IM, clock.now()),
        SupervisorAction::StartAt(IM, after(&clock, ms(500)))
    );
    let mut sup = with(STARTUP, RestartMode::Never, false);
    assert_eq!(
        sup.start_failed(STARTUP, clock.now()),
        SupervisorAction::None
    );
    assert!(!sup.is_running(STARTUP));
}

/// An on-demand service (the satellite) starts on demand only, not after it ends; after a
/// failure, a demand within the backoff starts it when the backoff is over.
#[test]
fn an_on_demand_service_starts_when_wanted_within_the_backoff() {
    let clock = clock();
    let mut sup = with(SATELLITE, RestartMode::OnDemand, true);
    assert_eq!(
        sup.demanded(SATELLITE, clock.now()),
        Ok(SupervisorAction::Start(SATELLITE))
    );
    assert_eq!(
        sup.demanded(SATELLITE, clock.now()),
        Ok(SupervisorAction::None),
        "running already"
    );
    assert_eq!(
        ends(&mut sup, SATELLITE, ExitKind::Clean, clock.now()),
        SupervisorAction::None
    );
    assert_eq!(
        sup.demanded(SATELLITE, clock.now()),
        Ok(SupervisorAction::Start(SATELLITE)),
        "a clean end has no backoff"
    );

    let at = after(&clock, ms(500));
    assert_eq!(
        ends(&mut sup, SATELLITE, ExitKind::Failed, clock.now()),
        SupervisorAction::None,
        "not started again until wanted"
    );
    clock.advance(ms(100));
    assert_eq!(
        sup.demanded(SATELLITE, clock.now()),
        Ok(SupervisorAction::StartAt(SATELLITE, at))
    );
    clock.set(at);
    assert_eq!(
        sup.due(SATELLITE, clock.now()),
        SupervisorAction::Start(SATELLITE)
    );

    clock.advance(Duration::from_secs(1));
    assert_eq!(
        ends(&mut sup, SATELLITE, ExitKind::Failed, clock.now()),
        SupervisorAction::None
    );
    clock.advance(Duration::from_secs(5));
    assert_eq!(
        sup.demanded(SATELLITE, clock.now()),
        Ok(SupervisorAction::Start(SATELLITE)),
        "the backoff is over"
    );
}

/// Wants `svc` at once, and starts it when its backoff allows.
fn start_when_wanted(sup: &mut Supervisor, svc: ServiceId, clock: &ManualClock) {
    match sup.demanded(svc, clock.now()) {
        Ok(SupervisorAction::Start(started)) => assert_eq!(started, svc),
        Ok(SupervisorAction::StartAt(started, at)) => {
            assert_eq!(started, svc);
            clock.set(at);
            assert_eq!(sup.due(svc, clock.now()), SupervisorAction::Start(svc));
        }
        other => panic!("{svc:?} was not started: {other:?}"),
    }
}

#[test]
fn an_on_demand_service_that_keeps_failing_gives_up() {
    let clock = clock();
    let mut sup = with(SATELLITE, RestartMode::OnDemand, true);
    for _ in 0..4 {
        start_when_wanted(&mut sup, SATELLITE, &clock);
        assert_eq!(
            ends(&mut sup, SATELLITE, ExitKind::Failed, clock.now()),
            SupervisorAction::None
        );
    }
    start_when_wanted(&mut sup, SATELLITE, &clock);
    assert_eq!(
        ends(&mut sup, SATELLITE, ExitKind::Failed, clock.now()),
        SupervisorAction::GiveUp(SATELLITE)
    );
    assert_eq!(
        sup.demanded(SATELLITE, clock.now()),
        Ok(SupervisorAction::None)
    );
}

/// Events that do not belong to a running instance change nothing.
#[test]
fn events_without_a_running_instance_are_ignored() {
    let clock = clock();
    let now = clock.now();
    let mut sup = with(SATELLITE, RestartMode::OnDemand, true);
    assert_eq!(
        sup.exited(SATELLITE, ExitKind::Failed, now),
        SupervisorAction::None
    );
    assert_eq!(sup.departed(SATELLITE, now), SupervisorAction::None);
    assert_eq!(sup.start_failed(SATELLITE, now), SupervisorAction::None);
    assert_eq!(sup.due(SATELLITE, now), SupervisorAction::None);
    assert_eq!(
        sup.exited(POLICY, ExitKind::Failed, now),
        SupervisorAction::None
    );
    assert_eq!(
        sup.demanded(SATELLITE, now),
        Ok(SupervisorAction::Start(SATELLITE)),
        "nothing was counted"
    );
}

/// One service failing does not count against another.
#[test]
fn services_are_supervised_apart() {
    let clock = clock();
    let mut sup = with(IM, RestartMode::Eager, true);
    sup.add(POLICY, RestartMode::Eager, true).unwrap();
    for _ in 0..3 {
        let SupervisorAction::StartAt(_, at) = ends(&mut sup, IM, ExitKind::Failed, clock.now())
        else {
            panic!("a restart");
        };
        clock.set(at);
        assert_eq!(sup.due(IM, clock.now()), SupervisorAction::Start(IM));
    }
    assert_eq!(
        ends(&mut sup, POLICY, ExitKind::Failed, clock.now()),
        SupervisorAction::StartAt(POLICY, after(&clock, ms(500)))
    );
}

/// At kokeWM's exit nothing is started again, whatever happens.
#[test]
fn nothing_starts_after_the_shutdown() {
    let clock = clock();
    let now = clock.now();
    let mut sup = with(IM, RestartMode::Eager, true);
    sup.add(SATELLITE, RestartMode::OnDemand, true).unwrap();
    sup.add(POLICY, RestartMode::Eager, true).unwrap();
    assert_eq!(
        sup.restart_requested(POLICY),
        Ok(SupervisorAction::Terminate(POLICY))
    );
    sup.shut_down();
    assert_eq!(
        ends(&mut sup, IM, ExitKind::Failed, now),
        SupervisorAction::None
    );
    assert_eq!(
        ends(&mut sup, POLICY, ExitKind::Clean, now),
        SupervisorAction::None
    );
    assert_eq!(sup.demanded(SATELLITE, now), Ok(SupervisorAction::None));
    assert_eq!(sup.restart_requested(IM), Ok(SupervisorAction::None));
    assert_eq!(
        sup.add(STARTUP, RestartMode::Never, false),
        Ok(SupervisorAction::None)
    );
}

/// D8: an on-demand service will run (so its sockets are handed over) while an instance
/// runs or is due after the backoff; not while it waits to be wanted, after it gave up, or
/// once kokeWM exits.
#[test]
fn an_on_demand_service_will_run_while_it_runs_or_is_due() {
    let clock = clock();
    let mut sup = with(SATELLITE, RestartMode::OnDemand, true);
    assert!(!sup.will_run(SATELLITE), "before it is wanted");
    assert!(!sup.will_run(IM), "a service that was not added");

    assert_eq!(
        sup.demanded(SATELLITE, clock.now()),
        Ok(SupervisorAction::Start(SATELLITE))
    );
    assert!(sup.will_run(SATELLITE), "while it runs");
    assert_eq!(
        sup.exited(SATELLITE, ExitKind::Failed, clock.now()),
        SupervisorAction::None
    );
    assert!(sup.will_run(SATELLITE), "until its connection departed too");
    assert_eq!(sup.departed(SATELLITE, clock.now()), SupervisorAction::None);
    assert!(
        !sup.will_run(SATELLITE),
        "after it failed, until it is wanted"
    );

    let Ok(SupervisorAction::StartAt(_, at)) = sup.demanded(SATELLITE, clock.now()) else {
        panic!("a start after the backoff");
    };
    assert!(sup.will_run(SATELLITE), "while its start is due");
    clock.set(at);
    assert_eq!(
        sup.due(SATELLITE, clock.now()),
        SupervisorAction::Start(SATELLITE)
    );
    assert!(sup.will_run(SATELLITE));

    for _ in 0..3 {
        ends(&mut sup, SATELLITE, ExitKind::Failed, clock.now());
        start_when_wanted(&mut sup, SATELLITE, &clock);
    }
    assert_eq!(
        ends(&mut sup, SATELLITE, ExitKind::Failed, clock.now()),
        SupervisorAction::GiveUp(SATELLITE)
    );
    assert!(!sup.will_run(SATELLITE), "after it gave up");

    let mut sup = with(SATELLITE, RestartMode::OnDemand, true);
    start_when_wanted(&mut sup, SATELLITE, &clock);
    sup.shut_down();
    assert!(!sup.will_run(SATELLITE), "once kokeWM exits");
}

/// I5: a start that something outside kokeWM stands in the way of (another fcitx5 owns its
/// bus name) is refused, which is no failure: the service stays stopped, with no backoff,
/// until a restart is asked for; an on-demand one starts again when it is wanted.
#[test]
fn a_refused_start_stops_the_service_until_a_restart() {
    let clock = clock();
    let mut sup = with(IM, RestartMode::Eager, true);
    sup.refused(IM);
    assert!(!sup.is_running(IM));
    assert!(!sup.will_run(IM));
    assert_eq!(
        sup.exited(IM, ExitKind::Failed, clock.now()),
        SupervisorAction::None,
        "no instance runs"
    );
    clock.advance(Duration::from_secs(10));
    assert_eq!(sup.due(IM, clock.now()), SupervisorAction::None);

    assert_eq!(sup.restart_requested(IM), Ok(SupervisorAction::Start(IM)));
    assert!(sup.is_running(IM));
    for n in 1..=4 {
        sup.refused(IM);
        assert_eq!(
            sup.restart_requested(IM),
            Ok(SupervisorAction::Start(IM)),
            "refusal {n} counts as no failure"
        );
    }
    assert_eq!(
        ends(&mut sup, IM, ExitKind::Failed, clock.now()),
        SupervisorAction::StartAt(IM, after(&clock, ms(500))),
        "the first failure"
    );

    let mut sup = with(SATELLITE, RestartMode::OnDemand, true);
    start_when_wanted(&mut sup, SATELLITE, &clock);
    sup.refused(SATELLITE);
    assert!(!sup.will_run(SATELLITE));
    assert_eq!(
        sup.demanded(SATELLITE, clock.now()),
        Ok(SupervisorAction::Start(SATELLITE))
    );
}

/// A service that asks to be started again (the policy host's exit code 75: it outgrew its
/// memory, m3-plan 4.5) starts again at once, and the asking is no failure: four failures
/// before it are still four, and the fifth gives up.
#[test]
fn a_wanted_restart_starts_at_once_and_is_no_failure() {
    let clock = clock();
    let mut sup = with(POLICY, RestartMode::Eager, true);
    for delay in [500, 1000, 2000, 4000] {
        let at = after(&clock, ms(delay));
        assert_eq!(
            ends(&mut sup, POLICY, ExitKind::Failed, clock.now()),
            SupervisorAction::StartAt(POLICY, at)
        );
        clock.set(at);
        assert_eq!(
            sup.due(POLICY, clock.now()),
            SupervisorAction::Start(POLICY)
        );
    }
    assert_eq!(
        ends(&mut sup, POLICY, ExitKind::RestartWanted, clock.now()),
        SupervisorAction::Start(POLICY)
    );
    assert!(sup.is_running(POLICY));
    assert_eq!(
        ends(&mut sup, POLICY, ExitKind::Failed, clock.now()),
        SupervisorAction::GiveUp(POLICY),
        "the failures before the wanted restart still count"
    );
}

/// More than three wanted restarts within 10 min count as failures (m3-plan 4.5's table):
/// a service that asks over and over is failing.
#[test]
fn more_than_three_wanted_restarts_in_10_min_are_failures() {
    let clock = clock();
    let mut sup = with(POLICY, RestartMode::Eager, true);
    for _ in 0..3 {
        assert_eq!(
            ends(&mut sup, POLICY, ExitKind::RestartWanted, clock.now()),
            SupervisorAction::Start(POLICY)
        );
        clock.advance(Duration::from_secs(60));
    }
    let at = after(&clock, ms(500));
    assert_eq!(
        ends(&mut sup, POLICY, ExitKind::RestartWanted, clock.now()),
        SupervisorAction::StartAt(POLICY, at),
        "the fourth within 10 min is a failure"
    );
    clock.set(at);
    assert_eq!(
        sup.due(POLICY, clock.now()),
        SupervisorAction::Start(POLICY)
    );

    // 10 min after the first: it is forgotten, and asking is no failure again.
    clock.advance(Duration::from_secs(420));
    assert_eq!(
        ends(&mut sup, POLICY, ExitKind::RestartWanted, clock.now()),
        SupervisorAction::Start(POLICY)
    );
}

/// The process that asks to be started again closes its connection as it exits, so kokeWM
/// may hear of the departure first (and end the instance, as if its connection were lost):
/// the exit's code still tells that it asked, which is no failure.
#[test]
fn a_wanted_restart_whose_connection_departed_first_is_no_failure() {
    let clock = clock();
    let mut sup = with(POLICY, RestartMode::Eager, true);
    assert_eq!(
        sup.departed(POLICY, clock.now()),
        SupervisorAction::Terminate(POLICY)
    );
    assert_eq!(
        sup.exited(POLICY, ExitKind::RestartWanted, clock.now()),
        SupervisorAction::Start(POLICY)
    );
}

/// A wanted restart starts again only what starts by itself: an on-demand service waits to
/// be wanted (with no backoff), and a service run once is not run again.
#[test]
fn a_wanted_restart_of_an_on_demand_or_run_once_service_starts_nothing() {
    let clock = clock();
    let mut sup = with(SATELLITE, RestartMode::OnDemand, true);
    start_when_wanted(&mut sup, SATELLITE, &clock);
    assert_eq!(
        ends(&mut sup, SATELLITE, ExitKind::RestartWanted, clock.now()),
        SupervisorAction::None
    );
    assert_eq!(
        sup.demanded(SATELLITE, clock.now()),
        Ok(SupervisorAction::Start(SATELLITE)),
        "no backoff"
    );

    let mut sup = with(STARTUP, RestartMode::Never, false);
    assert_eq!(
        sup.exited(STARTUP, ExitKind::RestartWanted, clock.now()),
        SupervisorAction::None
    );
    assert!(!sup.is_running(STARTUP));
}

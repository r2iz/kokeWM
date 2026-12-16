// SPDX-License-Identifier: GPL-3.0-or-later
//! Which supervised services run, and when each is started again (m2-plan 3.36). Pure: the
//! app tells it what happened to a service's process and connection, and carries out the
//! [`SupervisorAction`] it answers.
//!
//! An instance of a service is over once its process has exited and, for a service with a
//! connection of its own, that connection has departed, in either order. Only then does the
//! next instance start, so a new instance (which connects at once) never meets the old
//! one's connection: an input method restarted that way is not refused as a second one.
//! (The app tells it of the exit once what the process left in its process group is over,
//! when that group is ended: `app::services`, ADR-026.)
//!
//! A restart that was not asked for follows a failure: a non-zero exit, a signal, or a
//! connection that departed while the process ran on (the process is then ended). It waits
//! 0.5, 1, 2, then 4 s, and the fifth failure within 20 s gives up (KWin's rule) until a
//! restart is asked for.
//!
//! A service may ask to be started again (its exit says so: the policy host's exit code 75,
//! as the app's exit policy reads it, m3-plan 4.5): the next instance starts at once, and
//! the asking is no failure, unless the service asked more than three times within 10 min
//! (then it is one).
//!
//! A start that something outside kokeWM stands in the way of (another fcitx5 owns the
//! input method's bus name) is refused: no failure, and the service stays stopped until a
//! restart is asked for (an on-demand one, until it is wanted).

use std::collections::{BTreeMap, VecDeque};
use std::time::Duration;

use koke_time::MonoTime;

#[cfg(test)]
mod tests;

/// The first delay before a failed service starts again; each failure within
/// [`FAILURE_WINDOW`] doubles it, up to [`MAX_BACKOFF`].
const FIRST_BACKOFF: Duration = Duration::from_millis(500);
const MAX_BACKOFF: Duration = Duration::from_secs(4);
/// How long a failure counts.
const FAILURE_WINDOW: Duration = Duration::from_secs(20);
/// The failures within [`FAILURE_WINDOW`] that give up.
const MAX_FAILURES: usize = 5;
/// How long a wanted restart counts.
const WANTED_WINDOW: Duration = Duration::from_secs(600);
/// The wanted restarts within [`WANTED_WINDOW`] that are no failure.
const MAX_WANTED: usize = 3;

/// When a service is started again.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum RestartMode {
    /// Started at once, and again after each failure (fcitx5, the C# policy host, and the
    /// `[[startup]]` entries with `restart = "on-failure"`). A clean exit is the service's
    /// choice and is not undone.
    Eager,
    /// Started when wanted ([`Supervisor::demanded`]: the satellite on the first X
    /// connection), never on its own; after a failure the next start waits out the backoff.
    OnDemand,
    /// Started once (the `[[startup]]` entries by default).
    Never,
}

/// A supervised service.
#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) enum ServiceId {
    /// xwayland-satellite (M2 stage 3, D8).
    Satellite,
    /// fcitx5 (M2 stage 7, I5).
    InputMethod,
    /// The policy host (the C# policy's process; M2 stage 6, W2).
    PolicyHost,
    /// The `[[startup]]` entry of this index.
    Startup(usize),
}

/// How a service's process ended, as the service's exit policy reads its exit (the app's
/// knowledge: `ServiceSpec::exit`).
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum ExitKind {
    /// The service chose to end (exit status 0, for most).
    Clean,
    /// It failed (a non-zero exit status, a signal).
    Failed,
    /// It asks to be started again: see the module documentation.
    RestartWanted,
}

/// What the app does for the supervisor.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum SupervisorAction {
    /// Nothing.
    None,
    /// Start a new instance of the service now.
    Start(ServiceId),
    /// Call [`Supervisor::due`] for the service at this time, which starts it unless
    /// something came first.
    StartAt(ServiceId, MonoTime),
    /// End the running instance: SIGTERM to its process group (SIGKILL after the grace).
    Terminate(ServiceId),
    /// The service failed too often and is not started again until a restart is asked for.
    GiveUp(ServiceId),
}

/// A request the supervisor cannot carry out.
#[derive(Debug, PartialEq, Eq, thiserror::Error)]
pub(crate) enum SupervisorError {
    /// No such service was added.
    #[error("there is no service {0:?}")]
    Unknown(ServiceId),
    /// The service was added before.
    #[error("the service {0:?} exists already")]
    Duplicate(ServiceId),
}

/// One `[[startup]]` entry of `config.toml` (parsed by the config, M2 A8): a program to
/// run once the session listens, with its arguments, and whether it is started again after
/// a failure (`restart = "on-failure"` is [`RestartMode::Eager`], `"never"` the default).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct StartupEntry {
    /// The program (searched in `PATH`) and its arguments.
    pub(crate) argv: Vec<String>,
    /// When it is started again.
    pub(crate) restart: RestartMode,
}

/// The supervised services and where each stands: see the module documentation.
#[derive(Debug, Default)]
pub(crate) struct Supervisor {
    services: BTreeMap<ServiceId, Service>,
    shut_down: bool,
}

#[derive(Debug)]
struct Service {
    mode: RestartMode,
    /// The service has a connection of its own, whose departure ends an instance too.
    awaits_departure: bool,
    phase: Phase,
    /// When it failed, within [`FAILURE_WINDOW`] of the latest failure.
    failures: VecDeque<MonoTime>,
    /// When it asked to be started again (and was, as no failure), within
    /// [`WANTED_WINDOW`] of the latest.
    wanted: VecDeque<MonoTime>,
}

#[derive(Debug)]
enum Phase {
    /// Not running; an on-demand service that failed is not started before `not_before`.
    Stopped { not_before: Option<MonoTime> },
    /// An instance runs, or has not both exited and departed yet.
    Running(Instance),
    /// The next instance starts at this time.
    Scheduled(MonoTime),
    /// Failed too often.
    GaveUp,
}

#[derive(Debug)]
struct Instance {
    exited: Option<ExitKind>,
    /// True from the start for a service without a connection of its own.
    departed: bool,
    /// SIGTERM was asked for.
    terminating: bool,
    /// Why the instance is ending, if not by itself.
    ending: Ending,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum Ending {
    /// By itself (so far).
    Own,
    /// A restart was asked for: the next instance starts at once.
    Restart,
    /// Its connection departed while its process ran: a failure.
    LostConnection,
}

impl Supervisor {
    /// Adds `svc`, started as `mode` says; `awaits_departure` if it gets a connection of
    /// its own. Nothing is added or started after [`shut_down`](Self::shut_down).
    pub(crate) fn add(
        &mut self,
        svc: ServiceId,
        mode: RestartMode,
        awaits_departure: bool,
    ) -> Result<SupervisorAction, SupervisorError> {
        if self.shut_down {
            return Ok(SupervisorAction::None);
        }
        if self.services.contains_key(&svc) {
            return Err(SupervisorError::Duplicate(svc));
        }
        let mut service = Service {
            mode,
            awaits_departure,
            phase: Phase::Stopped { not_before: None },
            failures: VecDeque::new(),
            wanted: VecDeque::new(),
        };
        let action = match mode {
            RestartMode::Eager | RestartMode::Never => service.start(svc),
            RestartMode::OnDemand => SupervisorAction::None,
        };
        self.services.insert(svc, service);
        Ok(action)
    }

    /// The process of `svc`'s running instance exited.
    pub(crate) fn exited(
        &mut self,
        svc: ServiceId,
        how: ExitKind,
        now: MonoTime,
    ) -> SupervisorAction {
        self.on_instance(svc, now, |instance| {
            if instance.exited.is_none() {
                instance.exited = Some(how);
            }
            SupervisorAction::None
        })
    }

    /// The connection of `svc`'s running instance departed.
    pub(crate) fn departed(&mut self, svc: ServiceId, now: MonoTime) -> SupervisorAction {
        self.on_instance(svc, now, |instance| {
            if instance.departed {
                return SupervisorAction::None;
            }
            instance.departed = true;
            if instance.exited.is_some() || instance.terminating {
                return SupervisorAction::None;
            }
            instance.terminating = true;
            instance.ending = Ending::LostConnection;
            SupervisorAction::Terminate(svc)
        })
    }

    /// The app could not start the instance [`Start`](SupervisorAction::Start) asked for (it
    /// has neither a process nor a connection): a failure.
    pub(crate) fn start_failed(&mut self, svc: ServiceId, now: MonoTime) -> SupervisorAction {
        self.on_instance(svc, now, |instance| {
            instance.exited = Some(ExitKind::Failed);
            instance.departed = true;
            SupervisorAction::None
        })
    }

    /// The app did not start the instance [`Start`](SupervisorAction::Start) asked for, as
    /// its start check refused (another process owns the input method's bus name): no
    /// failure; the service stays stopped until a restart is asked for or, on demand, it
    /// is wanted.
    pub(crate) fn refused(&mut self, svc: ServiceId) {
        if let Some(service) = self.services.get_mut(&svc)
            && matches!(service.phase, Phase::Running(_))
        {
            service.phase = Phase::Stopped { not_before: None };
        }
    }

    /// A restart of `svc` was asked for (kokectl, a binding): the running instance is
    /// ended and the next starts once it is over, at once if none runs. Clears the
    /// failures, also of a service that gave up.
    pub(crate) fn restart_requested(
        &mut self,
        svc: ServiceId,
    ) -> Result<SupervisorAction, SupervisorError> {
        let shut_down = self.shut_down;
        let service = self
            .services
            .get_mut(&svc)
            .ok_or(SupervisorError::Unknown(svc))?;
        if shut_down {
            return Ok(SupervisorAction::None);
        }
        let Phase::Running(instance) = &mut service.phase else {
            service.failures.clear();
            return Ok(service.start(svc));
        };
        instance.ending = Ending::Restart;
        if instance.exited.is_some() || instance.terminating {
            return Ok(SupervisorAction::None);
        }
        instance.terminating = true;
        Ok(SupervisorAction::Terminate(svc))
    }

    /// `svc` is wanted (the satellite: an X client connected): it starts if it is
    /// stopped, once its backoff allows.
    pub(crate) fn demanded(
        &mut self,
        svc: ServiceId,
        now: MonoTime,
    ) -> Result<SupervisorAction, SupervisorError> {
        let shut_down = self.shut_down;
        let service = self
            .services
            .get_mut(&svc)
            .ok_or(SupervisorError::Unknown(svc))?;
        if shut_down {
            return Ok(SupervisorAction::None);
        }
        Ok(match service.phase {
            Phase::Stopped { not_before } => match not_before.filter(|&t| t > now) {
                Some(at) => {
                    service.phase = Phase::Scheduled(at);
                    SupervisorAction::StartAt(svc, at)
                }
                None => service.start(svc),
            },
            Phase::Running(_) | Phase::Scheduled(_) | Phase::GaveUp => SupervisorAction::None,
        })
    }

    /// The time a [`StartAt`](SupervisorAction::StartAt) named has come (or not quite: the
    /// answer is then the same `StartAt`).
    pub(crate) fn due(&mut self, svc: ServiceId, now: MonoTime) -> SupervisorAction {
        if self.shut_down {
            return SupervisorAction::None;
        }
        let Some(service) = self.services.get_mut(&svc) else {
            return SupervisorAction::None;
        };
        match service.phase {
            Phase::Scheduled(at) if at > now => SupervisorAction::StartAt(svc, at),
            Phase::Scheduled(_) => service.start(svc),
            Phase::Stopped { .. } | Phase::Running(_) | Phase::GaveUp => SupervisorAction::None,
        }
    }

    /// kokeWM is exiting: nothing starts any more.
    pub(crate) fn shut_down(&mut self) {
        self.shut_down = true;
    }

    /// Whether [`shut_down`](Self::shut_down) was called.
    pub(crate) fn is_shut_down(&self) -> bool {
        self.shut_down
    }

    /// Whether an instance of `svc` runs (or has not both exited and departed yet), or is
    /// due to start after the backoff; false once kokeWM exits.
    pub(crate) fn will_run(&self, svc: ServiceId) -> bool {
        !self.shut_down
            && self
                .services
                .get(&svc)
                .is_some_and(|s| matches!(s.phase, Phase::Running(_) | Phase::Scheduled(_)))
    }

    /// The failures of `svc` within [`FAILURE_WINDOW`] of its latest, which count towards
    /// giving up.
    #[cfg(test)]
    pub(crate) fn failures(&self, svc: ServiceId) -> usize {
        self.services.get(&svc).map_or(0, |s| s.failures.len())
    }

    /// Whether an instance of `svc` runs (or has not both exited and departed yet).
    #[cfg(test)]
    pub(crate) fn is_running(&self, svc: ServiceId) -> bool {
        self.services
            .get(&svc)
            .is_some_and(|s| matches!(s.phase, Phase::Running(_)))
    }

    /// Applies `event` to the running instance of `svc` (if any), then ends the instance if
    /// it is over.
    fn on_instance(
        &mut self,
        svc: ServiceId,
        now: MonoTime,
        event: impl FnOnce(&mut Instance) -> SupervisorAction,
    ) -> SupervisorAction {
        let shut_down = self.shut_down;
        let Some(service) = self.services.get_mut(&svc) else {
            return SupervisorAction::None;
        };
        let Phase::Running(instance) = &mut service.phase else {
            return SupervisorAction::None;
        };
        let action = event(instance);
        if instance.exited.is_none() || !instance.departed {
            return if shut_down {
                SupervisorAction::None
            } else {
                action
            };
        }
        let ending = instance.ending;
        let exited = instance.exited;
        service.phase = Phase::Stopped { not_before: None };
        if shut_down {
            return SupervisorAction::None;
        }
        if ending == Ending::Restart {
            service.failures.clear();
            return service.start(svc);
        }
        // A process that asked to be started again did not run on after its connection
        // departed: it closed that connection as it exited.
        match exited {
            Some(ExitKind::RestartWanted) => service.restart_wanted(svc, now),
            Some(ExitKind::Failed) => service.failed(svc, now),
            _ if ending == Ending::LostConnection => service.failed(svc, now),
            _ => SupervisorAction::None,
        }
    }
}

impl Service {
    /// A new instance starts now.
    fn start(&mut self, svc: ServiceId) -> SupervisorAction {
        self.phase = Phase::Running(Instance {
            exited: None,
            departed: !self.awaits_departure,
            terminating: false,
            ending: Ending::Own,
        });
        SupervisorAction::Start(svc)
    }

    /// The instance that just ended asked at `now` to be started again: started at once
    /// (an eager service; an on-demand one when it is wanted), unless it asked too often,
    /// which is a failure.
    fn restart_wanted(&mut self, svc: ServiceId, now: MonoTime) -> SupervisorAction {
        self.wanted
            .retain(|&t| now.saturating_duration_since(t) < WANTED_WINDOW);
        if self.wanted.len() >= MAX_WANTED {
            return self.failed(svc, now);
        }
        self.wanted.push_back(now);
        match self.mode {
            RestartMode::Eager => self.start(svc),
            RestartMode::OnDemand | RestartMode::Never => SupervisorAction::None,
        }
    }

    /// The instance that just ended failed at `now`.
    fn failed(&mut self, svc: ServiceId, now: MonoTime) -> SupervisorAction {
        if self.mode == RestartMode::Never {
            return SupervisorAction::None;
        }
        self.failures
            .retain(|&t| now.saturating_duration_since(t) < FAILURE_WINDOW);
        self.failures.push_back(now);
        let failures = self.failures.len();
        if failures >= MAX_FAILURES {
            self.phase = Phase::GaveUp;
            return SupervisorAction::GiveUp(svc);
        }
        let doublings = u32::try_from(failures - 1).unwrap_or(u32::MAX);
        let backoff = FIRST_BACKOFF
            .saturating_mul(2_u32.saturating_pow(doublings))
            .min(MAX_BACKOFF);
        let at = now.checked_add(backoff).unwrap_or(now);
        match self.mode {
            RestartMode::Eager => {
                self.phase = Phase::Scheduled(at);
                SupervisorAction::StartAt(svc, at)
            }
            RestartMode::OnDemand | RestartMode::Never => {
                self.phase = Phase::Stopped {
                    not_before: Some(at),
                };
                SupervisorAction::None
            }
        }
    }
}

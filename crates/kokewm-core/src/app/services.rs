// SPDX-License-Identifier: GPL-3.0-or-later
//! The supervised services as processes (m2-plan 3.35–3.37): the pure [`Supervisor`]
//! decides, and this module carries its decisions out. It starts a service with
//! `app::launch` (with a connection of its own that holds the service's [`ClientCaps`], or
//! through the listening socket, and with a channel to kokeWM besides: the policy host's),
//! hears of its process's exit through a pidfd and of its connection's departure through
//! the client's departure pipe (or its channel's closing), and arms the backoff timers
//! (ADR-026). It ends an instance (asked to restart, cut, or left by its connection) with
//! SIGTERM to its process group (the only processes it signals), then SIGKILL to the group
//! if it is not over [`KILL_AFTER`] later (one that ignores SIGTERM would hold its restart
//! up for ever).
//!
//! An instance that kokeWM asked to end, or whose process ended otherwise than cleanly and
//! that is started again, is over only once its process group is (B5-04): what its process
//! left in the group gets SIGTERM, and SIGKILL after the grace, before the supervisor hears
//! of the exit, so that the next instance never runs beside it. A clean exit, and a service
//! that runs once, keep what they started (`sh -c 'waybar &'`). The timer of the SIGKILL
//! goes once the process is reaped and its group over, so that it never meets a later
//! process with the same pid. At kokeWM's exit the instances' groups get SIGTERM, and what
//! is left of them once the grace is over SIGKILL, and their processes are reaped
//! ([`Services::shut_down`], [`EndingGroups::settle`], B5-03).
//!
//! A started process whose exit cannot be watched (kokeWM is out of fds, say) is sent
//! SIGKILL to its process group at once, so that it never runs beside the next instance,
//! and is reaped on SIGCHLD ([`Services::reap_unwatched`]): the loop's thread never waits
//! for it.
//!
//! The processes of the running instances and of their process groups are kokeWM's helpers
//! ([`Services::serves`]): `--exit-when-clients-exit` waits for no connection of theirs.
//!
//! A channel is watched for its host ([`ServiceHost::service_channel_ready`]): to be read
//! (level-triggered) and to be written once more fits (edge-triggered). The channel is over
//! when the host says so (the host's end closed it, or the peer did); the process's exit
//! closes it (a process the service started may hold the other end open).
//!
//! A service may have a start check, asked before each instance starts (the input method's:
//! no other process owns fcitx5's bus name). A check that refuses is no failure: the
//! service stays stopped until a restart is asked for, and the restart says why.
//!
//! An on-demand service with listening sockets is socket-activated (the satellite, D8): its
//! sockets are watched while it neither runs nor is due to start, and a connection waiting
//! on one wants it ([`Supervisor::demanded`]); while it runs they are not watched, so that
//! it accepts. A connection that no instance will serve (the service gave up, or could not
//! be started) is closed at once rather than left waiting.
//!
//! The programs of bindings (`Action::Spawn`) start here too, once each with the services'
//! environment through the listening socket: they are reaped the same way, never started
//! again, and sent SIGTERM at the exit (SIGTERM only: their groups are the user's). So does
//! the bell's command, one at a time ([`ServiceLoop::start_bell_command`]).
//!
//! The services live in the loop data ([`ServiceHost`]); the event sources reach them
//! through a [`ServiceLoop`].

#[cfg(test)]
mod tests;

use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsString;
use std::fmt;
use std::os::fd::{AsFd as _, BorrowedFd, OwnedFd};
use std::os::unix::net::UnixStream;
use std::time::Duration;

use calloop::generic::Generic;
use calloop::timer::{TimeoutAction, Timer};
use calloop::{Interest, LoopHandle, Mode, PostAction, RegistrationToken};
use koke_time::{Clock, MonoTime};
use nix::sys::signal::{Signal, killpg};
use nix::sys::wait::{WaitPidFlag, WaitStatus, waitpid};
use nix::unistd::Pid;
use rustix::event::{PollFd, PollFlags, Timespec};
use rustix::net::SocketFlags;
use rustix::process::{PidfdFlags, pidfd_open};

use super::InsertClientError;
use super::client::ClientCaps;
use super::clock::MonotonicClock;
use super::launch::{self, ClientEnv, Link, Started};
use super::supervisor::{
    ExitKind, RestartMode, ServiceId, Supervisor, SupervisorAction, SupervisorError,
};

/// How long an instance has to exit after its SIGTERM before it gets SIGKILL.
pub(crate) const KILL_AFTER: Duration = Duration::from_secs(5);
/// How often a draining instance's process group is looked at.
const DRAIN_POLL: Duration = Duration::from_millis(50);
/// How often the exit looks whether the services' groups are over.
const SETTLE_POLL: Duration = Duration::from_millis(10);
/// How long the exit waits for the services' processes after their SIGKILL.
const REAP_AFTER_KILL: Duration = Duration::from_secs(1);

/// How a service reaches the compositor.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum ServiceLink {
    /// Through the listening socket, as any client (the `[[startup]]` entries).
    Display,
    /// Through a connection of its own (`WAYLAND_SOCKET`), whose client holds these caps;
    /// an instance is over only once that connection has departed too.
    Socket(ClientCaps),
    /// Through the listening socket, with a channel to kokeWM besides (the policy host's):
    /// the process finds its end at the fd the variable `env` names. An instance is over
    /// only once its channel has closed too.
    Channel { env: &'static str },
}

/// Identifies one channel of a service, among all the channels its host was given.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) struct ChannelId(pub(crate) u64);

/// What a channel's watch saw.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum ChannelReady {
    /// It can be read (or has closed).
    Read,
    /// More can be written to it.
    Write,
}

/// A channel the host does not take.
#[derive(Debug, thiserror::Error)]
pub(crate) enum ChannelError {
    /// The service has no channel to take.
    #[error("the service {0:?} has no channel")]
    NoChannel(ServiceId),
    /// The host refused it.
    #[error("the channel is refused: {0}")]
    Refused(#[source] Box<dyn std::error::Error + Send + Sync>),
}

/// What may stand in the way of a service's start, asked before each of its instances
/// starts.
pub(crate) trait StartCheck: fmt::Debug {
    /// Whether an instance may start now, with `env` (the services' environment); `Err`
    /// says why not. A refused start is no failure: the service stays stopped until a
    /// restart is asked for.
    fn check(&self, env: &ClientEnv) -> Result<(), String>;
}

/// Why a restart did not start the service.
#[derive(Debug, thiserror::Error)]
pub(crate) enum RestartError {
    /// There is no such service (the input method with `[ime]` off), or no services yet.
    #[error(transparent)]
    Supervisor(#[from] SupervisorError),
    /// The service's start check refused the start: why.
    #[error("{0}")]
    Refused(String),
}

/// How a service's process ended, as its exit policy ([`ServiceSpec::exit`]) reads it.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) struct ProcessEnd {
    /// Its exit status; `None` when a signal ended it.
    pub(crate) status: Option<i32>,
    /// kokeWM had asked it to end before it exited: SIGTERM to its process group, for a
    /// restart, for its connection's departure (kokeWM cut it, say), or at kokeWM's exit.
    pub(crate) asked: bool,
}

/// The exit policy of a service that says nothing more by its exit: status 0 is clean,
/// anything else a failure.
pub(crate) fn plain_exit(end: ProcessEnd) -> ExitKind {
    match end.status {
        Some(0) => ExitKind::Clean,
        _ => ExitKind::Failed,
    }
}

/// A service to supervise.
#[derive(Debug)]
pub(crate) struct ServiceSpec {
    /// The program (searched in `PATH`) and its arguments.
    pub(crate) argv: Vec<String>,
    /// When it is started again.
    pub(crate) restart: RestartMode,
    /// How it reaches the compositor.
    pub(crate) link: ServiceLink,
    /// Listening sockets each instance inherits, at the fds `launch::passed_fd` names in
    /// this order. A connection waiting on one starts an on-demand service (socket
    /// activation).
    pub(crate) sockets: Vec<OwnedFd>,
    /// Asked before each instance starts, if there is one.
    pub(crate) check: Option<Box<dyn StartCheck>>,
    /// Variables of its own, over the services' environment (the policy host's places,
    /// m3-plan 3.32).
    pub(crate) vars: Vec<(OsString, OsString)>,
    /// Variables besides, over `vars`, for the instance that a restart someone asked for starts
    /// ([`ServiceLoop::restart`]), and for no other: not for one started again after a failure.
    pub(crate) restart_vars: Vec<(OsString, OsString)>,
    /// What the exit of an instance's process means to the supervisor ([`plain_exit`],
    /// unless the service's exits say more: the policy host's).
    pub(crate) exit: fn(ProcessEnd) -> ExitKind,
}

/// The running instance of a service.
#[derive(Debug)]
struct Instance {
    pid: Pid,
    /// The source that hears of the process's exit, until it has.
    exit_watch: Option<RegistrationToken>,
    /// The source that hears of the connection's departure (or of the channel's closing),
    /// until it has (none without a connection of its own).
    departure_watch: Option<RegistrationToken>,
    /// The instance's channel, and the source that hears that more can be written to it.
    channel: Option<(ChannelId, RegistrationToken)>,
    /// It was sent SIGTERM ([`ProcessEnd::asked`]).
    asked_to_end: bool,
    /// Its process exited, and what it left in its process group is being ended before the
    /// supervisor hears of the exit (B5-04).
    draining: Option<Draining>,
}

/// An instance whose process exited and was reaped while its process group lives on: the
/// group is ended (SIGTERM, then SIGKILL [`KILL_AFTER`] later) before the supervisor hears
/// of the exit, so that the next instance never runs beside it (B5-04).
#[derive(Debug)]
struct Draining {
    /// How the process ended, for the supervisor once the group is over.
    how: ExitKind,
    /// The instance's connection departed meanwhile: the supervisor hears of it after the
    /// exit.
    departed: bool,
    /// The timer that looks whether the group is over.
    watch: RegistrationToken,
    /// When the process was reaped.
    since: MonoTime,
}

/// The supervised services of a session, their running instances and their timers.
pub(crate) struct Services {
    supervisor: Supervisor,
    /// The environment of every service.
    env: ClientEnv,
    specs: BTreeMap<ServiceId, ServiceSpec>,
    running: BTreeMap<ServiceId, Instance>,
    /// The backoff timer of a service, while one is armed.
    timers: BTreeMap<ServiceId, RegistrationToken>,
    /// The services whose next instance starts for a restart someone asked for
    /// ([`ServiceSpec::restart_vars`]), until its process has started.
    restarts_asked: BTreeSet<ServiceId>,
    /// The timer that kills an instance that was sent SIGTERM, while one is armed.
    kills: BTreeMap<ServiceId, RegistrationToken>,
    /// From an instance's SIGTERM to its SIGKILL.
    kill_after: Duration,
    /// The programs started for bindings that have not exited, with the source that hears
    /// of their exit.
    programs: BTreeMap<Pid, RegistrationToken>,
    /// The bell's command among them, while it runs.
    bell: Option<Pid>,
    /// The watches of the socket-activated services' sockets.
    activations: BTreeMap<ServiceId, Activation>,
    /// The started processes whose exits could not be watched, sent SIGKILL and not reaped
    /// yet.
    unwatched: Vec<Pid>,
    /// The process groups the instances that are over left (`sh -c 'waybar &'`), while there
    /// are processes in them.
    left: Vec<Pid>,
    /// Tests: how many of the next watches of a started process's exit fail.
    #[cfg(test)]
    exit_watches_to_fail: usize,
}

/// A socket-activated service's listening sockets, and their watches: there while the
/// service neither runs nor is due to start, none otherwise.
#[derive(Debug)]
struct Activation {
    sockets: Vec<OwnedFd>,
    watches: Vec<RegistrationToken>,
}

impl Services {
    /// No services yet; those added run with `env`.
    pub(crate) fn new(env: ClientEnv) -> Self {
        Self {
            supervisor: Supervisor::default(),
            env,
            specs: BTreeMap::new(),
            running: BTreeMap::new(),
            timers: BTreeMap::new(),
            restarts_asked: BTreeSet::new(),
            kills: BTreeMap::new(),
            kill_after: KILL_AFTER,
            programs: BTreeMap::new(),
            bell: None,
            activations: BTreeMap::new(),
            unwatched: Vec::new(),
            left: Vec::new(),
            #[cfg(test)]
            exit_watches_to_fail: 0,
        }
    }

    /// Kills the instances that were sent SIGTERM `grace` later from now on.
    #[cfg(test)]
    pub(crate) fn kill_after(&mut self, grace: Duration) {
        self.kill_after = grace;
    }

    /// Makes the next `n` watches of a started process's exit fail, as when kokeWM is out
    /// of fds.
    #[cfg(test)]
    pub(crate) fn fail_exit_watches(&mut self, n: usize) {
        self.exit_watches_to_fail = n;
    }

    /// The failure a test asked of this watch of a started process's exit, if any: EMFILE.
    fn exit_watch_fault(&mut self) -> Option<WatchError> {
        #[cfg(test)]
        if self.exit_watches_to_fail > 0 {
            self.exit_watches_to_fail -= 1;
            return Some(WatchError::Fd(rustix::io::Errno::MFILE.into()));
        }
        None
    }

    /// Reaps the started processes whose exits could not be watched that have exited,
    /// without blocking (call on SIGCHLD).
    pub(crate) fn reap_unwatched(&mut self) {
        self.unwatched.retain(|&pid| !reaped(pid));
    }

    /// Lets go of the started process `pid`, whose exit cannot be watched: SIGKILL to its
    /// process group at once, and it is reaped now or on SIGCHLD.
    fn abandon(&mut self, pid: Pid) {
        if let Err(e) = killpg(pid, Signal::SIGKILL) {
            tracing::debug!(pid = pid.as_raw(), %e, "cannot kill a process");
        }
        if !reaped(pid) {
            self.unwatched.push(pid);
        }
    }

    /// kokeWM is exiting: nothing starts any more, the event sources go, and the process
    /// groups of the running instances and programs are sent SIGTERM. Returns the services'
    /// groups, which [`EndingGroups::settle`] sees ended (B5-03): the programs' get SIGTERM
    /// only.
    pub(crate) fn shut_down<D>(&mut self, handle: &LoopHandle<'static, D>) -> EndingGroups {
        self.supervisor.shut_down();
        for (_, token) in std::mem::take(&mut self.timers)
            .into_iter()
            .chain(std::mem::take(&mut self.kills))
        {
            handle.remove(token);
        }
        for (_, activation) in std::mem::take(&mut self.activations) {
            for token in activation.watches {
                handle.remove(token);
            }
        }
        let mut ending = EndingGroups {
            sent: 0,
            groups: Vec::new(),
            grace: self.kill_after,
        };
        for (svc, instance) in std::mem::take(&mut self.running) {
            let watches = [
                instance.exit_watch,
                instance.departure_watch,
                instance.channel.map(|(_, writes)| writes),
                instance.draining.as_ref().map(|draining| draining.watch),
            ];
            for token in watches.into_iter().flatten() {
                handle.remove(token);
            }
            let leader = instance.exit_watch.map(|_| instance.pid);
            if (leader.is_some() || instance.draining.is_some()) && terminate(svc, instance.pid) {
                ending.sent += 1;
                ending.groups.push(EndingGroup {
                    svc,
                    pgid: instance.pid,
                    leader,
                });
            }
        }
        for (pid, exit_watch) in std::mem::take(&mut self.programs) {
            handle.remove(exit_watch);
            if end_program(pid) {
                ending.sent += 1;
            }
        }
        ending
    }

    /// The program `pid` exited as `status`.
    fn program_exited(&mut self, pid: Pid, status: WaitStatus) {
        if self.programs.remove(&pid).is_some() {
            tracing::info!(pid = pid.as_raw(), ?status, "program exited");
        }
        self.bell = self.bell.filter(|&bell| bell != pid);
    }

    /// The process of the instance `pid` of `svc` exited as `status`, and was reaped.
    /// Returns how it ended (its spec's exit policy), and whether its process group is
    /// ended before the supervisor hears of it (B5-04): the group of an instance kokeWM
    /// asked to end, and of one that ended otherwise than cleanly and is started again.
    /// A clean exit and a service that runs once keep what they started (`sh -c 'waybar &'`).
    fn reaped(&mut self, svc: ServiceId, pid: Pid, status: WaitStatus) -> Option<(ExitKind, bool)> {
        let instance = self.running.get_mut(&svc).filter(|i| i.pid == pid)?;
        instance.exit_watch = None;
        let asked = instance.asked_to_end;
        let end = ProcessEnd {
            status: match status {
                WaitStatus::Exited(_, code) => Some(code),
                _ => None,
            },
            asked,
        };
        let spec = self.specs.get(&svc);
        let how = spec.map_or(ExitKind::Failed, |spec| (spec.exit)(end));
        let restarts = spec.is_some_and(|spec| spec.restart != RestartMode::Never);
        tracing::info!(pid = pid.as_raw(), service = ?svc, ?status, "service exited");
        Some((how, asked || (restarts && how != ExitKind::Clean)))
    }

    /// The instance `pid` of `svc` is over as far as its process goes (exited and reaped,
    /// its process group ended if it had to be): the timer of its SIGKILL goes (the pid may
    /// be another process's from now on), and the supervisor hears that it ended as `how`,
    /// then of its connection's departure if that was held back meanwhile. Returns what to
    /// do.
    fn process_over(
        &mut self,
        svc: ServiceId,
        how: ExitKind,
        departed: bool,
    ) -> (Vec<SupervisorAction>, Option<RegistrationToken>) {
        let kill = self.kills.remove(&svc);
        self.forget_if_over(svc);
        let now = MonotonicClock.now();
        let mut actions = vec![self.supervisor.exited(svc, how, now)];
        if departed {
            actions.push(self.supervisor.departed(svc, now));
        }
        (actions, kill)
    }

    /// The connection of the instance `pid` of `svc` departed.
    fn departed(&mut self, svc: ServiceId, pid: Pid) -> SupervisorAction {
        let Some(instance) = self.running.get_mut(&svc).filter(|i| i.pid == pid) else {
            return SupervisorAction::None;
        };
        instance.departure_watch = None;
        tracing::debug!(pid = pid.as_raw(), service = ?svc, "service connection departed");
        if let Some(draining) = &mut instance.draining {
            draining.departed = true;
            return SupervisorAction::None;
        }
        self.forget_if_over(svc);
        self.supervisor.departed(svc, MonotonicClock.now())
    }

    /// The channel of the instance `pid` of `svc`, if it has one.
    fn channel(&self, svc: ServiceId, pid: Pid) -> Option<ChannelId> {
        self.running
            .get(&svc)
            .filter(|i| i.pid == pid)
            .and_then(|i| i.channel)
            .map(|(id, _)| id)
    }

    /// The channel of the instance `pid` of `svc` closed: returns the source that watched
    /// it for writes, to remove.
    fn channel_closed(&mut self, svc: ServiceId, pid: Pid) -> Option<RegistrationToken> {
        let instance = self.running.get_mut(&svc).filter(|i| i.pid == pid)?;
        instance.channel.take().map(|(_, writes)| writes)
    }

    /// Forgets the instance of `svc` once neither its exit nor its departure is awaited.
    fn forget_if_over(&mut self, svc: ServiceId) {
        if self.running.get(&svc).is_some_and(|i| {
            i.exit_watch.is_none() && i.departure_watch.is_none() && i.draining.is_none()
        }) {
            let over = self.running.remove(&svc);
            self.left.extend(over.map(|instance| instance.pid));
            self.left.retain(|&group| !group_is_gone(group));
        }
    }

    /// Whether the process `pid` is a running instance of a service, or in the process group
    /// of one (a client a `[[startup]]` shell started): one of kokeWM's helpers. A binding's
    /// program is not.
    pub(crate) fn serves(&self, pid: Pid) -> bool {
        let group = nix::unistd::getpgid(Some(pid)).ok();
        self.running
            .values()
            .any(|instance| instance.pid == pid || group == Some(instance.pid))
    }

    /// Whether a service started the process `pid`: [`Self::serves`], or what an instance that
    /// is over left in its process group.
    pub(crate) fn has_started(&self, pid: Pid) -> bool {
        let group = nix::unistd::getpgid(Some(pid));
        self.serves(pid) || group.is_ok_and(|group| self.left.contains(&group))
    }

    /// The service whose running instance is the process `pid` itself (not one of its
    /// group: a client the instance started is not it).
    pub(crate) fn service_of(&self, pid: Pid) -> Option<ServiceId> {
        self.running
            .iter()
            .find(|(_, instance)| instance.pid == pid)
            .map(|(&svc, _)| svc)
    }

    /// The failures of `svc` that count towards giving up.
    #[cfg(test)]
    pub(crate) fn failures(&self, svc: ServiceId) -> usize {
        self.supervisor.failures(svc)
    }

    /// The pid of the running instance of `svc`.
    #[cfg(test)]
    pub(crate) fn pid(&self, svc: ServiceId) -> Option<Pid> {
        self.running.get(&svc).map(|i| i.pid)
    }

    /// Whether `pid`, a program [`ServiceLoop::start_program`] started, has not exited.
    pub(crate) fn runs_program(&self, pid: Pid) -> bool {
        self.programs.contains_key(&pid)
    }

    /// The pids of the programs that have not exited.
    #[cfg(test)]
    pub(crate) fn program_pids(&self) -> Vec<Pid> {
        self.programs.keys().copied().collect()
    }
}

/// The loop data the services live in.
pub(crate) trait ServiceHost {
    /// The services, once there are.
    fn services(&mut self) -> Option<&mut Services>;

    /// Adds `stream`, the compositor's end of a service's connection, as a client that
    /// holds `caps`. Returns a fd that becomes readable once the client has departed.
    fn add_service_client(
        &mut self,
        stream: UnixStream,
        caps: ClientCaps,
    ) -> Result<OwnedFd, InsertClientError>;

    /// Takes `stream`, kokeWM's end of the channel of a new instance of `svc`.
    fn add_service_channel(
        &mut self,
        svc: ServiceId,
        stream: UnixStream,
    ) -> Result<ChannelId, ChannelError>;

    /// The channel `id` of `svc` is `ready`: the host reads or writes it. Returns whether
    /// the channel is still open.
    fn service_channel_ready(&mut self, svc: ServiceId, id: ChannelId, ready: ChannelReady)
    -> bool;

    /// The process of `svc` whose channel is `id` exited: the channel closes.
    fn close_service_channel(&mut self, svc: ServiceId, id: ChannelId);

    /// The supervisor gave up on `svc` (it failed too often): it is not started again until
    /// a restart is asked for.
    fn service_given_up(&mut self, _svc: ServiceId) {}
}

/// The event loop the services run in, and the way from its data to their host.
pub(crate) struct ServiceLoop<D: 'static, H> {
    handle: LoopHandle<'static, D>,
    host: fn(&mut D) -> &mut H,
}

impl<D, H> Clone for ServiceLoop<D, H> {
    fn clone(&self) -> Self {
        Self {
            handle: self.handle.clone(),
            host: self.host,
        }
    }
}

impl<D: 'static, H: ServiceHost + 'static> ServiceLoop<D, H> {
    /// Runs the services of `host(data)` on the loop of `handle`, whose data is `data`.
    pub(crate) fn new(handle: LoopHandle<'static, D>, host: fn(&mut D) -> &mut H) -> Self {
        Self { handle, host }
    }

    /// Adds `svc` to the services of `host`, and starts it if its mode says so. Without
    /// services yet (before the session listens) it is not added.
    pub(crate) fn add(
        &self,
        host: &mut H,
        svc: ServiceId,
        spec: ServiceSpec,
    ) -> Result<(), SupervisorError> {
        let Some(services) = host.services() else {
            tracing::warn!(service = ?svc, "no services before the session listens");
            return Ok(());
        };
        let awaits_departure = matches!(
            spec.link,
            ServiceLink::Socket(_) | ServiceLink::Channel { .. }
        );
        let action = services
            .supervisor
            .add(svc, spec.restart, awaits_departure)?;
        if spec.restart == RestartMode::OnDemand && !spec.sockets.is_empty() {
            let sockets = spec.sockets.iter().map(OwnedFd::try_clone).collect();
            match sockets {
                Ok(sockets) => {
                    let activation = Activation {
                        sockets,
                        watches: Vec::new(),
                    };
                    services.activations.insert(svc, activation);
                }
                Err(e) => tracing::error!(
                    service = ?svc,
                    %e,
                    "cannot watch a service's sockets; it never starts"
                ),
            }
        }
        services.specs.insert(svc, spec);
        self.act(host, action);
        Ok(())
    }

    /// Restarts `svc` (kokectl, a binding): see [`Supervisor::restart_requested`]. A running
    /// instance is ended first, and the next starts once it is over; without one, the next
    /// starts at once, unless its start check refuses (the error says why).
    pub(crate) fn restart(&self, host: &mut H, svc: ServiceId) -> Result<(), RestartError> {
        let Some(services) = host.services() else {
            return Err(SupervisorError::Unknown(svc).into());
        };
        let action = services.supervisor.restart_requested(svc)?;
        services.restarts_asked.insert(svc);
        match self.act(host, action) {
            Some(reason) => Err(RestartError::Refused(reason)),
            None => Ok(()),
        }
    }

    /// Starts `argv` (a binding's program) once with the services' environment, through the
    /// listening socket, and reaps it when it exits. Returns its pid, or `None` when nothing
    /// started: before the session listens, once it is exiting, or when the program cannot
    /// be started (logged).
    pub(crate) fn start_program(&self, host: &mut H, argv: &[String]) -> Option<Pid> {
        let Some(services) = host.services().filter(|s| !s.supervisor.is_shut_down()) else {
            tracing::warn!("no program starts before the session listens or once it exits");
            return None;
        };
        let program = argv.first().map_or("", String::as_str);
        let Started { pid, .. } = match launch::start(argv, &services.env, Link::Display) {
            Ok(started) => started,
            Err(e) => {
                tracing::warn!(program, %e, "cannot start a program");
                return None;
            }
        };
        tracing::info!(pid = pid.as_raw(), program, "started client");
        let exit_watch = match services.exit_watch_fault() {
            Some(fault) => Err(fault),
            None => self.watch_exit(pid, move |_, host, status| {
                if let Some(services) = host.services() {
                    services.program_exited(pid, status);
                }
            }),
        };
        match exit_watch {
            Ok(token) => {
                services.programs.insert(pid, token);
                Some(pid)
            }
            Err(e) => {
                tracing::error!(
                    pid = pid.as_raw(),
                    %e,
                    "cannot watch a program's process; killing it"
                );
                services.abandon(pid);
                None
            }
        }
    }

    /// Starts `argv`, the bell's command, as [`Self::start_program`] does, unless the last one
    /// still runs: clients ring at will, and a command that hangs would pile up.
    pub(crate) fn start_bell_command(&self, host: &mut H, argv: &[String]) -> Option<Pid> {
        if let Some(running) = host.services()?.bell {
            tracing::debug!(pid = running.as_raw(), "the bell's last command still runs");
            return None;
        }
        let pid = self.start_program(host, argv)?;
        host.services()?.bell = Some(pid);
        Some(pid)
    }

    /// Carries out `action`. Returns why the start it asked for was refused, if it was (see
    /// [`StartCheck`]).
    fn act(&self, host: &mut H, action: SupervisorAction) -> Option<String> {
        let services = host.services()?;
        let mut refused = None;
        match action {
            SupervisorAction::None => {}
            SupervisorAction::Start(svc) => refused = self.start(host, svc),
            SupervisorAction::StartAt(svc, at) => self.schedule(services, svc, at),
            SupervisorAction::Terminate(svc) => {
                if let Some(instance) = services.running.get_mut(&svc)
                    && terminate(svc, instance.pid)
                {
                    instance.asked_to_end = true;
                    let pid = instance.pid;
                    self.arm_kill(services, svc, pid);
                }
            }
            SupervisorAction::GiveUp(svc) => {
                tracing::warn!(
                    service = ?svc,
                    "a service keeps failing; it is not started again until a restart is asked for"
                );
                host.service_given_up(svc);
            }
        }
        if let Some(services) = host.services() {
            self.sync_activations(services);
        }
        refused
    }

    /// Watches `sockets`, the listening sockets of the socket-activated `svc`: a connection
    /// waiting on one wants it. Returns the watches.
    fn watch_sockets(
        &self,
        svc: ServiceId,
        sockets: &[OwnedFd],
    ) -> Result<Vec<RegistrationToken>, WatchError> {
        let mut watches = Vec::new();
        for socket in sockets {
            let this = self.clone();
            let watch = socket
                .try_clone()
                .map_err(WatchError::from)
                .and_then(|socket| {
                    self.handle
                        .insert_source(
                            Generic::new(socket, Interest::READ, Mode::Level),
                            move |_, socket, data| {
                                let host = (this.host)(data);
                                if !this.demand(host, svc) {
                                    refuse_waiting(socket.as_fd(), svc);
                                }
                                Ok(PostAction::Continue)
                            },
                        )
                        .map_err(|e| WatchError::Loop(e.error))
                });
            match watch {
                Ok(token) => watches.push(token),
                Err(e) => {
                    for token in watches {
                        self.handle.remove(token);
                    }
                    return Err(e);
                }
            }
        }
        Ok(watches)
    }

    /// A connection waits on a socket of `svc`: it is wanted. Returns whether an instance
    /// runs or is due to start, which will serve the connection.
    fn demand(&self, host: &mut H, svc: ServiceId) -> bool {
        let Some(services) = host.services() else {
            return false;
        };
        match services.supervisor.demanded(svc, MonotonicClock.now()) {
            Ok(action) => {
                self.act(host, action);
            }
            Err(e) => tracing::warn!(service = ?svc, %e, "cannot start a service on demand"),
        }
        host.services()
            .is_some_and(|services| services.supervisor.will_run(svc))
    }

    /// Watches the sockets of each socket-activated service while it neither runs nor is due
    /// to start (it is wanted then), and not otherwise (it accepts on them then).
    fn sync_activations(&self, services: &mut Services) {
        let Services {
            supervisor,
            activations,
            ..
        } = services;
        for (&svc, activation) in activations.iter_mut() {
            let watch = !supervisor.will_run(svc);
            if watch == !activation.watches.is_empty() {
                continue;
            }
            if !watch {
                for token in activation.watches.drain(..) {
                    self.handle.remove(token);
                }
                continue;
            }
            match self.watch_sockets(svc, &activation.sockets) {
                Ok(watches) => activation.watches = watches,
                Err(e) => tracing::error!(
                    service = ?svc,
                    %e,
                    "cannot watch a service's sockets; it is not started again"
                ),
            }
        }
    }

    /// Starts an instance of `svc` unless its start check refuses (returns why), and watches
    /// its exit and the departure of its connection. What fails on the way is a failure of
    /// the instance.
    fn start(&self, host: &mut H, svc: ServiceId) -> Option<String> {
        let services = host.services()?;
        if let Some(token) = services.timers.remove(&svc) {
            self.handle.remove(token);
        }
        let spec = services.specs.get(&svc)?;
        if let Some(Err(reason)) = spec.check.as_ref().map(|check| check.check(&services.env)) {
            tracing::warn!(
                service = ?svc,
                %reason,
                "not starting a service; a restart asks again"
            );
            services.supervisor.refused(svc);
            services.restarts_asked.remove(&svc);
            return Some(reason);
        }
        let service_link = spec.link;
        let (link, caps) = match service_link {
            ServiceLink::Display => (Link::Display, ClientCaps::NONE),
            ServiceLink::Socket(caps) => (Link::Socket, caps),
            ServiceLink::Channel { env } => (Link::Channel(env), ClientCaps::NONE),
        };
        let passed: Vec<BorrowedFd<'_>> = spec.sockets.iter().map(|fd| fd.as_fd()).collect();
        let own_env;
        let restart_vars: &[_] = if services.restarts_asked.contains(&svc) {
            &spec.restart_vars
        } else {
            &[]
        };
        let env = if spec.vars.is_empty() && restart_vars.is_empty() {
            &services.env
        } else {
            let mut env = services.env.clone();
            for (key, value) in spec.vars.iter().chain(restart_vars) {
                env.set(key, value);
            }
            own_env = env;
            &own_env
        };
        let started = launch::start_passing(&spec.argv, env, link, &passed);
        let Started { pid, socket } = match started {
            Ok(started) => started,
            Err(e) => {
                tracing::warn!(service = ?svc, %e, "cannot start a service");
                let action = services.supervisor.start_failed(svc, MonotonicClock.now());
                self.act(host, action);
                return None;
            }
        };
        services.restarts_asked.remove(&svc);
        tracing::info!(pid = pid.as_raw(), service = ?svc, "started client");
        let exit_watch = match services.exit_watch_fault() {
            Some(fault) => Err(fault),
            None => self.watch_exit(pid, move |this, host, status| {
                if let Some(channel) = host.services().and_then(|s| s.channel(svc, pid)) {
                    host.close_service_channel(svc, channel);
                }
                this.exited(host, svc, pid, status);
            }),
        };
        let exit_watch = match exit_watch {
            Ok(token) => token,
            Err(e) => {
                tracing::error!(
                    pid = pid.as_raw(),
                    service = ?svc,
                    %e,
                    "cannot watch a service's process; killing it"
                );
                services.abandon(pid);
                let action = services.supervisor.start_failed(svc, MonotonicClock.now());
                self.act(host, action);
                return None;
            }
        };
        let watches = socket.map(|stream| match service_link {
            ServiceLink::Channel { .. } => self
                .watch_channel(host, svc, pid, stream)
                .map(|(departure, channel)| (departure, Some(channel))),
            ServiceLink::Socket(_) | ServiceLink::Display => host
                .add_service_client(stream, caps)
                .map_err(WatchError::from)
                .and_then(|departure| self.watch_departure(svc, pid, departure))
                .map(|departure| (departure, None)),
        });
        let (departure_watch, channel, lost) = match watches {
            None => (None, None, None),
            Some(Ok((departure, channel))) => (Some(departure), channel, None),
            Some(Err(e)) => (None, None, Some(e)),
        };
        let services = host.services()?;
        services.running.insert(
            svc,
            Instance {
                pid,
                exit_watch: Some(exit_watch),
                departure_watch,
                channel,
                asked_to_end: false,
                draining: None,
            },
        );
        if let Some(e) = lost {
            // As good as departed: the instance is ended, and started again as after a
            // failure.
            tracing::warn!(service = ?svc, %e, "cannot add a service's connection");
            let action = services.supervisor.departed(svc, MonotonicClock.now());
            self.act(host, action);
        }
        None
    }

    /// The source that hears of the exit of the process `pid`, reaps it, and tells
    /// `exited` its status.
    fn watch_exit(
        &self,
        pid: Pid,
        exited: impl Fn(&Self, &mut H, WaitStatus) + 'static,
    ) -> Result<RegistrationToken, WatchError> {
        let raw = rustix::process::Pid::from_raw(pid.as_raw()).ok_or(WatchError::Pid)?;
        let pidfd = pidfd_open(raw, PidfdFlags::empty()).map_err(|e| WatchError::Fd(e.into()))?;
        let this = self.clone();
        self.handle
            .insert_source(
                Generic::new(pidfd, Interest::READ, Mode::Level),
                move |_, _, data| {
                    let status = match waitpid(pid, Some(WaitPidFlag::WNOHANG)) {
                        Ok(WaitStatus::StillAlive) => return Ok(PostAction::Continue),
                        Ok(status) => status,
                        Err(e) => {
                            tracing::warn!(pid = pid.as_raw(), %e, "cannot reap a process");
                            WaitStatus::Exited(pid, -1)
                        }
                    };
                    exited(&this, (this.host)(data), status);
                    Ok(PostAction::Remove)
                },
            )
            .map_err(|e| WatchError::Loop(e.error))
    }

    /// The source that hears of the departure of the connection of the instance `pid` of
    /// `svc`: `departure` becomes readable.
    fn watch_departure(
        &self,
        svc: ServiceId,
        pid: Pid,
        departure: OwnedFd,
    ) -> Result<RegistrationToken, WatchError> {
        let this = self.clone();
        self.handle
            .insert_source(
                Generic::new(departure, Interest::READ, Mode::Level),
                move |_, _, data| {
                    let host = (this.host)(data);
                    if let Some(services) = host.services() {
                        let action = services.departed(svc, pid);
                        this.act(host, action);
                    }
                    Ok(PostAction::Remove)
                },
            )
            .map_err(|e| WatchError::Loop(e.error))
    }

    /// Hands `stream`, kokeWM's end of the channel of the instance `pid` of `svc`, to the
    /// host, and watches it: returns the source that hears of its closing (the departure)
    /// and the channel with the source that hears that more can be written.
    fn watch_channel(
        &self,
        host: &mut H,
        svc: ServiceId,
        pid: Pid,
        stream: UnixStream,
    ) -> Result<(RegistrationToken, (ChannelId, RegistrationToken)), WatchError> {
        let reads = OwnedFd::from(stream.try_clone()?);
        let writes = OwnedFd::from(stream.try_clone()?);
        let id = host.add_service_channel(svc, stream)?;
        let this = self.clone();
        let read_watch = self.handle.insert_source(
            Generic::new(reads, Interest::READ, Mode::Level),
            move |_, _, data| {
                let host = (this.host)(data);
                if host.service_channel_ready(svc, id, ChannelReady::Read) {
                    return Ok(PostAction::Continue);
                }
                let Some(services) = host.services() else {
                    return Ok(PostAction::Remove);
                };
                if let Some(writes) = services.channel_closed(svc, pid) {
                    this.handle.remove(writes);
                }
                let action = services.departed(svc, pid);
                this.act(host, action);
                Ok(PostAction::Remove)
            },
        );
        let read_watch = match read_watch {
            Ok(token) => token,
            Err(e) => {
                host.close_service_channel(svc, id);
                return Err(WatchError::Loop(e.error));
            }
        };
        let this = self.clone();
        // Removed with the read watch (or at the exit), never by itself.
        let write_watch = self.handle.insert_source(
            Generic::new(writes, Interest::WRITE, Mode::Edge),
            move |_, _, data| {
                (this.host)(data).service_channel_ready(svc, id, ChannelReady::Write);
                Ok(PostAction::Continue)
            },
        );
        match write_watch {
            Ok(token) => Ok((read_watch, (id, token))),
            Err(e) => {
                self.handle.remove(read_watch);
                host.close_service_channel(svc, id);
                Err(WatchError::Loop(e.error))
            }
        }
    }

    /// The process of the instance `pid` of `svc` exited as `status`, and was reaped: the
    /// supervisor hears of it now, or once what the instance left in its process group is
    /// ended ([`Self::drain`]).
    fn exited(&self, host: &mut H, svc: ServiceId, pid: Pid, status: WaitStatus) {
        let Some(services) = host.services() else {
            return;
        };
        let Some((how, ends_group)) = services.reaped(svc, pid, status) else {
            return;
        };
        if ends_group && !group_is_gone(pid) && self.drain(services, svc, pid, how) {
            return;
        }
        let (actions, kill) = services.process_over(svc, how, false);
        // Before the actions, which may arm the next instance's.
        if let Some(kill) = kill {
            self.handle.remove(kill);
        }
        for action in actions {
            self.act(host, action);
        }
    }

    /// Ends the process group the exited instance `pid` of `svc` left (B5-04): SIGTERM
    /// unless kokeWM sent it one already, SIGKILL once the grace is over, and a timer that
    /// looks every [`DRAIN_POLL`] whether the group is over. Returns false when the timer
    /// cannot be armed: the supervisor hears of the exit at once then.
    fn drain(&self, services: &mut Services, svc: ServiceId, pid: Pid, how: ExitKind) -> bool {
        let Some(instance) = services.running.get(&svc).filter(|i| i.pid == pid) else {
            return false;
        };
        if !instance.asked_to_end {
            end_group(svc, pid);
        }
        let this = self.clone();
        let watch =
            self.handle
                .insert_source(Timer::from_duration(DRAIN_POLL), move |_, _, data| {
                    if this.drained(svc, pid, data) {
                        TimeoutAction::Drop
                    } else {
                        TimeoutAction::ToDuration(DRAIN_POLL)
                    }
                });
        let watch = match watch {
            Ok(token) => token,
            Err(e) => {
                tracing::error!(
                    service = ?svc,
                    error = %e.error,
                    "cannot wait for a service's process group; the next instance may meet it"
                );
                return false;
            }
        };
        if !services.kills.contains_key(&svc) {
            self.arm_kill(services, svc, pid);
        }
        if let Some(instance) = services.running.get_mut(&svc) {
            instance.draining = Some(Draining {
                how,
                departed: false,
                watch,
                since: MonotonicClock.now(),
            });
        }
        true
    }

    /// The timer of the draining instance `pid` of `svc` (see [`Self::drain`]): once its
    /// process group is over, or has outlived its SIGKILL by another grace (a member kokeWM
    /// may not signal, say), the supervisor hears of the instance's end. Returns whether
    /// the timer is done.
    fn drained(&self, svc: ServiceId, pid: Pid, data: &mut D) -> bool {
        let host = (self.host)(data);
        let Some(services) = host.services() else {
            return true;
        };
        let grace = services.kill_after;
        let Some(instance) = services.running.get_mut(&svc).filter(|i| i.pid == pid) else {
            return true;
        };
        let Some(draining) = &instance.draining else {
            return true;
        };
        let over = group_is_gone(pid);
        if !over
            && MonotonicClock
                .now()
                .saturating_duration_since(draining.since)
                < grace.saturating_mul(2)
        {
            return false;
        }
        if !over {
            tracing::warn!(
                pid = pid.as_raw(),
                service = ?svc,
                "a service's process group outlives its SIGKILL; starting the next instance anyway"
            );
        }
        let Some(Draining { how, departed, .. }) = instance.draining.take() else {
            return true;
        };
        let (actions, kill) = services.process_over(svc, how, departed);
        if let Some(kill) = kill {
            self.handle.remove(kill);
        }
        for action in actions {
            self.act(host, action);
        }
        true
    }

    /// Arms the timer that kills the instance `pid` of `svc`, just sent SIGTERM, unless its
    /// process has exited by then.
    fn arm_kill(&self, services: &mut Services, svc: ServiceId, pid: Pid) {
        if let Some(token) = services.kills.remove(&svc) {
            self.handle.remove(token);
        }
        let this = self.clone();
        let timer = self.handle.insert_source(
            Timer::from_duration(services.kill_after),
            move |_, _, data| {
                let host = (this.host)(data);
                if let Some(services) = host.services() {
                    services.kills.remove(&svc);
                    // The timer is removed once the instance's process is reaped and its
                    // process group over (`Services::process_over`): until then the pid,
                    // or the group's id, is still the instance's.
                    let running = services.running.get(&svc).is_some_and(|i| {
                        i.pid == pid && (i.exit_watch.is_some() || i.draining.is_some())
                    });
                    if running {
                        kill(svc, pid);
                    }
                }
                TimeoutAction::Drop
            },
        );
        match timer {
            Ok(token) => {
                services.kills.insert(svc, token);
            }
            Err(e) => tracing::error!(
                service = ?svc,
                error = %e.error,
                "cannot arm a service's kill; one that ignores SIGTERM stays"
            ),
        }
    }

    /// Arms the backoff timer of `svc` for `at`.
    fn schedule(&self, services: &mut Services, svc: ServiceId, at: MonoTime) {
        if let Some(token) = services.timers.remove(&svc) {
            self.handle.remove(token);
        }
        let delay = at.saturating_duration_since(MonotonicClock.now());
        let this = self.clone();
        let timer = self
            .handle
            .insert_source(Timer::from_duration(delay), move |_, _, data| {
                let host = (this.host)(data);
                if let Some(services) = host.services() {
                    services.timers.remove(&svc);
                    let action = services.supervisor.due(svc, MonotonicClock.now());
                    this.act(host, action);
                }
                TimeoutAction::Drop
            });
        match timer {
            Ok(token) => {
                services.timers.insert(svc, token);
            }
            Err(e) => tracing::error!(
                service = ?svc,
                error = %e.error,
                "cannot arm a service's restart; it is not started again"
            ),
        }
    }
}

/// The process groups of the services that kokeWM's exit sent SIGTERM (B5-03).
#[derive(Debug)]
#[must_use = "the groups are ended only once settled"]
pub(crate) struct EndingGroups {
    /// How many process groups were sent SIGTERM, the programs' among them.
    sent: usize,
    groups: Vec<EndingGroup>,
    /// From the SIGTERM to the SIGKILL.
    grace: Duration,
}

/// The process group of an instance that kokeWM's exit sent SIGTERM.
#[derive(Debug)]
struct EndingGroup {
    svc: ServiceId,
    pgid: Pid,
    /// The instance's process, until it is reaped (none when it was before the exit).
    leader: Option<Pid>,
}

impl EndingGroup {
    /// Whether the group is over: its leader reaped (now, if it exited), and nothing left
    /// in it.
    fn over(&mut self) -> bool {
        if let Some(leader) = self.leader {
            if !reaped(leader) {
                return false;
            }
            self.leader = None;
        }
        group_is_gone(self.pgid)
    }
}

impl EndingGroups {
    /// How many process groups were sent SIGTERM, the programs' among them.
    pub(crate) fn sent(&self) -> usize {
        self.sent
    }

    /// Waits until the services' process groups are over, their processes reaped, the
    /// services' grace ([`KILL_AFTER`]) at most; then kills what is left (SIGKILL to the
    /// groups), and waits [`REAP_AFTER_KILL`] more for it. The thread waits: call it last
    /// at the exit, once the session let go of everything else.
    pub(crate) fn settle(mut self) {
        if self.wait(self.grace) {
            return;
        }
        for group in &self.groups {
            kill(group.svc, group.pgid);
        }
        if !self.wait(REAP_AFTER_KILL) {
            for group in &self.groups {
                tracing::warn!(
                    pid = group.pgid.as_raw(),
                    service = ?group.svc,
                    "a service's processes outlive their SIGKILL"
                );
            }
        }
    }

    /// Waits `within` at most for the groups to be over. Returns whether they are.
    fn wait(&mut self, within: Duration) -> bool {
        let clock = MonotonicClock;
        let start = clock.now();
        loop {
            self.groups.retain_mut(|group| !group.over());
            if self.groups.is_empty() {
                return true;
            }
            if clock.now().saturating_duration_since(start) >= within {
                return false;
            }
            std::thread::sleep(SETTLE_POLL);
        }
    }
}

/// An event source of a service could not be set up.
#[derive(Debug, thiserror::Error)]
enum WatchError {
    #[error("the pid is not valid")]
    Pid,
    #[error(transparent)]
    Fd(#[from] std::io::Error),
    #[error(transparent)]
    Insert(#[from] InsertClientError),
    #[error(transparent)]
    Channel(#[from] ChannelError),
    #[error("the event loop refused the source: {0}")]
    Loop(calloop::Error),
}

/// Closes the connections waiting on `socket`, the listening socket of `svc`, which no
/// instance will serve.
fn refuse_waiting(socket: BorrowedFd<'_>, svc: ServiceId) {
    let mut refused = 0_u32;
    loop {
        let mut waiting = [PollFd::new(&socket, PollFlags::IN)];
        if !matches!(
            rustix::event::poll(&mut waiting, Some(&Timespec::default())),
            Ok(1)
        ) {
            break;
        }
        match rustix::net::accept_with(socket, SocketFlags::CLOEXEC) {
            Ok(connection) => {
                drop(connection);
                refused += 1;
            }
            Err(e) => {
                tracing::warn!(service = ?svc, %e, "cannot close a connection on a service's socket");
                break;
            }
        }
    }
    if refused > 0 {
        tracing::info!(service = ?svc, refused, "closed connections no instance will serve");
    }
}

/// Reaps the started process `pid` if it has exited, without blocking. Returns whether it is
/// gone (also when it cannot be waited for).
fn reaped(pid: Pid) -> bool {
    match waitpid(pid, Some(WaitPidFlag::WNOHANG)) {
        Ok(WaitStatus::StillAlive) => false,
        Ok(status) => {
            tracing::info!(pid = pid.as_raw(), ?status, "process exited");
            true
        }
        Err(e) => {
            tracing::warn!(pid = pid.as_raw(), %e, "cannot wait for a process");
            true
        }
    }
}

/// Sends SIGTERM to the process group of the program `pid`. Returns whether it was sent.
fn end_program(pid: Pid) -> bool {
    match killpg(pid, Signal::SIGTERM) {
        Ok(()) => {
            tracing::info!(pid = pid.as_raw(), "ending a program");
            true
        }
        Err(e) => {
            tracing::debug!(pid = pid.as_raw(), %e, "cannot end a program");
            false
        }
    }
}

/// Sends SIGKILL to the process group of the instance `pid` of `svc`, which did not exit
/// after its SIGTERM.
fn kill(svc: ServiceId, pid: Pid) {
    match killpg(pid, Signal::SIGKILL) {
        Ok(()) => tracing::warn!(
            pid = pid.as_raw(),
            service = ?svc,
            "a service did not exit after SIGTERM; killing it"
        ),
        Err(e) => {
            tracing::debug!(pid = pid.as_raw(), service = ?svc, %e, "cannot kill a service");
        }
    }
}

/// Sends SIGTERM to the process group of the instance `pid` of `svc`. Returns whether it
/// was sent.
fn terminate(svc: ServiceId, pid: Pid) -> bool {
    match killpg(pid, Signal::SIGTERM) {
        Ok(()) => {
            tracing::info!(pid = pid.as_raw(), service = ?svc, "ending a service");
            true
        }
        Err(e) => {
            tracing::debug!(pid = pid.as_raw(), service = ?svc, %e, "cannot end a service");
            false
        }
    }
}

/// Sends SIGTERM to what the exited instance `pid` of `svc` left in its process group.
fn end_group(svc: ServiceId, pid: Pid) {
    match killpg(pid, Signal::SIGTERM) {
        Ok(()) => tracing::info!(
            pid = pid.as_raw(),
            service = ?svc,
            "ending what a service left in its process group"
        ),
        Err(e) => {
            tracing::debug!(pid = pid.as_raw(), service = ?svc, %e, "cannot end a process group");
        }
    }
}

/// Whether nothing is left in the process group `pgid`. Its leader must be reaped: a zombie
/// still holds the group.
fn group_is_gone(pgid: Pid) -> bool {
    matches!(killpg(pgid, None), Err(nix::errno::Errno::ESRCH))
}

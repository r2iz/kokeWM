// SPDX-License-Identifier: GPL-3.0-or-later
//! The services kokewm supervises in an M2 TTY run (m2-plan 3.36; D7, W2, I5), from its
//! lines: when each was started and its process exited, the restarts asked for over IPC
//! (kokectl's `ime restart`, `policy restart`), the services it gave up on, and the policy
//! host's connections: its hello, its process's exit, the cuts, its late answers (with
//! `kokewm_core::app::policy` at debug) and the handovers to FloatingPolicy; and what W7
//! logs at info: the requests FloatingPolicy answered at their deadline in the host's
//! stead, the times it began to decide in the host's stead, and the key bindings of the
//! host's declarations that kokeWM refused (W4's `BindingsRefused` tells the host the same).

use super::kokewm_log::LogEvent;

/// The supervisor's module and lines (`service=` names the service as `ServiceId` debugs it).
pub(crate) const SERVICES: &str = "kokewm_core::app::services";
const STARTED: &str = "started client";
const EXITED: &str = "service exited";
pub(crate) const KEEPS_FAILING: &str =
    "a service keeps failing; it is not started again until a restart is asked for";
/// The IPC's answer to a restart.
pub(crate) const IPC: &str = "kokewm_core::app::ipc";
pub(crate) const RESTART_ASKED: &str = "a restart was asked for over IPC";
/// The policy's modules and the policy host's lines.
pub(crate) const POLICY: &str = "kokewm_core::app::policy";
pub(crate) const HELLO: &str = "the policy host said hello";
const PROCESS_EXITED: &str = "the policy host's process exited";
const CUT: &str = "cutting the policy host";
const LATE: &str = "dropping a late answer of the policy";
const HANDOVER: &str = "handing the policy over to FloatingPolicy";
const MISSED: &str = "the policy did not answer a request in time";
const STEAD: &str = "FloatingPolicy decides in the policy host's stead";
const DECLARED: &str = "the policy declared its key bindings";

/// The service of fcitx5, as the log names it (I5).
pub(crate) const INPUT_METHOD: &str = "InputMethod";
/// The service of the C# policy's host (W2).
pub(crate) const POLICY_HOST: &str = "PolicyHost";

/// What happened to a service.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum ServiceEvent {
    Started,
    Exited,
    /// A restart was asked for over IPC.
    RestartAsked,
    /// It kept failing, and is not started again until a restart is asked for.
    GaveUp,
}

/// The policy host's connections.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct PolicyHostEvents {
    pub(crate) hellos: usize,
    pub(crate) process_exits: usize,
    /// The lines of the hosts kokewm cut (late answers, no pong, a protocol error).
    pub(crate) cuts: Vec<String>,
    /// The answers that came after their deadline (logged at debug).
    pub(crate) late_answers: usize,
    /// The handovers between the primary and FloatingPolicy, the user's included.
    pub(crate) handovers: usize,
    /// The requests FloatingPolicy answered at their deadline (or at once, once the host was
    /// gone) in the host's stead.
    pub(crate) missed: usize,
    /// How many times FloatingPolicy began to decide in the host's stead.
    pub(crate) stead: usize,
    /// The bindings kokeWM refused, over all the host's declarations.
    pub(crate) refused_bindings: usize,
}

/// The service events of a run.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct ServiceEvents {
    /// Each event of each service, in order, by the service's name in the log.
    pub(crate) events: Vec<(String, ServiceEvent)>,
    pub(crate) policy_host: PolicyHostEvents,
}

/// The service events among `events`.
pub(crate) fn service_events(events: &[LogEvent<'_>]) -> ServiceEvents {
    let mut read = ServiceEvents::default();
    for event in events {
        let service = || event.field("service").unwrap_or("?").to_owned();
        if event.logged_in(SERVICES) {
            let what = if event.says(STARTED) && event.field("service").is_some() {
                ServiceEvent::Started
            } else if event.says(EXITED) {
                ServiceEvent::Exited
            } else if event.says(KEEPS_FAILING) {
                ServiceEvent::GaveUp
            } else {
                continue;
            };
            read.events.push((service(), what));
        } else if event.logged_in(IPC) && event.says(RESTART_ASKED) {
            read.events.push((service(), ServiceEvent::RestartAsked));
        } else if event.logged_in(POLICY) {
            let host = &mut read.policy_host;
            if event.says(HELLO) {
                host.hellos += 1;
            } else if event.says(PROCESS_EXITED) {
                host.process_exits += 1;
            } else if event.says(CUT) {
                host.cuts.push(event.line.to_owned());
            } else if event.says(LATE) {
                host.late_answers += 1;
            } else if event.says(HANDOVER) {
                host.handovers += 1;
            } else if event.says(MISSED) {
                host.missed += 1;
            } else if event.says(STEAD) {
                host.stead += 1;
            } else if event.says(DECLARED) {
                host.refused_bindings += event
                    .field("refused")
                    .and_then(|n| n.parse::<usize>().ok())
                    .unwrap_or(0);
            }
        }
    }
    read
}

impl ServiceEvents {
    /// The events of `service`, in order.
    pub(crate) fn of(&self, service: &str) -> Vec<ServiceEvent> {
        self.events
            .iter()
            .filter(|(s, _)| s == service)
            .map(|&(_, what)| what)
            .collect()
    }

    /// Whether each restart of `service` asked over IPC, and each exit of its process, was
    /// followed by a start of it again (before the next restart asked for, or the end).
    pub(crate) fn came_back_each_time(&self, service: &str) -> bool {
        let mut awaiting_start = false;
        for what in self.of(service) {
            match what {
                ServiceEvent::Started => awaiting_start = false,
                ServiceEvent::Exited | ServiceEvent::RestartAsked => awaiting_start = true,
                ServiceEvent::GaveUp => return false,
            }
        }
        !awaiting_start
    }
}

#[cfg(test)]
mod tests {
    use super::{INPUT_METHOD, POLICY_HOST, PolicyHostEvents, ServiceEvent, service_events};
    use crate::tty_report::kokewm_log::events;

    /// fcitx5 started, restarted by `kokectl ime restart`; the policy host started, killed
    /// (its process exited), started again; xwayland-satellite, which is no service checked.
    const LOG: &str = "\
2026-10-05T01:15:01.000000Z  INFO kokewm_core::app::services: started client pid=4100 \
service=InputMethod
2026-10-05T01:15:01.100000Z  INFO kokewm_core::app::services: started client pid=4101 \
service=PolicyHost
2026-10-05T01:15:01.200000Z  INFO kokewm_core::app::policy::remote: a policy host connected \
connection=1
2026-10-05T01:15:01.300000Z  INFO kokewm_core::app::policy::remote: the policy host said \
hello host=\"Koke.Policy.Default\"
2026-10-05T01:15:01.400000Z  INFO kokewm_core::app::services: started client pid=4102 \
service=Satellite
2026-10-05T01:16:00.000000Z  INFO kokewm_core::app::ipc::answer: a restart was asked for over \
IPC service=InputMethod
2026-10-05T01:16:00.100000Z  INFO kokewm_core::app::services: ending a service pid=4100 \
service=InputMethod
2026-10-05T01:16:00.200000Z  INFO kokewm_core::app::services: service exited pid=4100 \
service=InputMethod status=Signaled(Pid(4100), SIGTERM, false)
2026-10-05T01:16:00.300000Z  INFO kokewm_core::app::services: started client pid=4200 \
service=InputMethod
2026-10-05T01:15:01.350000Z  INFO kokewm_core::app::policy: the policy declared its key \
bindings count=11 refused=0
2026-10-05T01:17:00.000000Z  INFO kokewm_core::app::policy::remote: the policy host's process \
exited connection=1
2026-10-05T01:17:00.001000Z  INFO kokewm_core::app::policy::failover: FloatingPolicy decides in \
the policy host's stead
2026-10-05T01:17:00.002000Z  INFO kokewm_core::app::policy::failover: the policy did not \
answer a request in time request=41
2026-10-05T01:17:00.010000Z  INFO kokewm_core::app::services: service exited pid=4101 \
service=PolicyHost status=Signaled(Pid(4101), SIGKILL, false)
2026-10-05T01:17:00.020000Z  INFO kokewm_core::app::policy: handing the policy over to \
FloatingPolicy handed_over=true
2026-10-05T01:17:00.600000Z  INFO kokewm_core::app::services: started client pid=4300 \
service=PolicyHost
2026-10-05T01:17:00.700000Z  INFO kokewm_core::app::policy::remote: a policy host connected \
connection=2
2026-10-05T01:17:00.800000Z  INFO kokewm_core::app::policy::remote: the policy host said \
hello host=\"Koke.Policy.Default\"
2026-10-05T01:17:00.810000Z  INFO kokewm_core::app::policy: handing the policy over to \
FloatingPolicy handed_over=true
2026-10-05T01:17:00.820000Z  INFO kokewm_core::app::policy: the policy declared its key \
bindings count=11 refused=2
2026-10-05T01:17:30.000000Z DEBUG kokewm_core::app::policy::remote: dropping a late answer of \
the policy
";

    #[test]
    fn each_service_is_read_with_its_starts_exits_and_restarts() {
        let read = service_events(&events(LOG));
        assert_eq!(
            read.of(INPUT_METHOD),
            [
                ServiceEvent::Started,
                ServiceEvent::RestartAsked,
                ServiceEvent::Exited,
                ServiceEvent::Started,
            ]
        );
        assert_eq!(
            read.of(POLICY_HOST),
            [
                ServiceEvent::Started,
                ServiceEvent::Exited,
                ServiceEvent::Started
            ]
        );
        assert_eq!(read.of("Satellite"), [ServiceEvent::Started]);
        assert_eq!(
            read.policy_host,
            PolicyHostEvents {
                hellos: 2,
                process_exits: 1,
                cuts: vec![],
                late_answers: 1,
                handovers: 2,
                missed: 1,
                stead: 1,
                refused_bindings: 2,
            }
        );
        assert!(read.came_back_each_time(INPUT_METHOD));
        assert!(read.came_back_each_time(POLICY_HOST));
    }

    /// A service that exited, or whose restart was asked, and was not started again (the
    /// run ended first, or the supervisor gave up) did not come back.
    #[test]
    fn a_service_not_started_again_did_not_come_back() {
        let exited_last = "\
2026-10-05T01:15:01.000000Z  INFO kokewm_core::app::services: started client pid=4100 \
service=InputMethod
2026-10-05T01:16:00.000000Z  INFO kokewm_core::app::ipc::answer: a restart was asked for over \
IPC service=InputMethod
2026-10-05T01:16:00.200000Z  INFO kokewm_core::app::services: service exited pid=4100 \
service=InputMethod status=Exited(Pid(4100), 1)
";
        let read = service_events(&events(exited_last));
        assert!(!read.came_back_each_time(INPUT_METHOD));
        let gave_up = format!(
            "{exited_last}2026-10-05T01:16:05.000000Z  WARN kokewm_core::app::services: a \
             service keeps failing; it is not started again until a restart is asked for \
             service=InputMethod\n"
        );
        let read = service_events(&events(&gave_up));
        assert_eq!(read.of(INPUT_METHOD).last(), Some(&ServiceEvent::GaveUp));
        assert!(!read.came_back_each_time(INPUT_METHOD));
        assert!(
            read.came_back_each_time(POLICY_HOST),
            "a service that never ran came back each time"
        );
    }

    #[test]
    fn a_cut_of_the_policy_host_is_kept_with_its_line() {
        let log = "\
2026-10-05T01:17:00.000000Z  WARN kokewm_core::app::policy::remote: cutting the policy host \
connection=1 why=the policy host missed 3 deadlines in a row
";
        let read = service_events(&events(log));
        assert_eq!(read.policy_host.cuts, [log.trim_end()]);
    }
}
